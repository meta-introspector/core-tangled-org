use std::collections::{BTreeMap, HashMap};

use axum::{extract::State, response::Json};
use bobbin_edge_index::{EdgeItem, PageCursor, PageLimit, SortDir};
use bobbin_types::edges::{
    TICKET_ISSUE_BY_KIND, TICKET_PULL_BY_KIND, TICKET_PULL_KIND, ticket_kind,
};
use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static, owner_did_from_aturi};
use bobbin_types::org_tangled::actor::get_profile_activity::{
    ActivityMonth, CommitActivity, CommitRepoActivity, GetProfileActivityOutput, IssueActivity,
    PullActivity, RepoActivity, RepoActivityKind, RepoRef,
};
use bobbin_types::org_tangled::repo::manifest::{Manifest, ManifestRecord, ManifestSource};
use bobbin_types::org_tangled::track::ticket::{Ticket, TicketRecord, TicketTitle};
use chrono::{DateTime, TimeZone, Utc};
use futures::{StreamExt, stream};
use jacquard_common::DefaultStr;
use jacquard_common::types::string::{AtUri, Datetime, Did};
use jacquard_common::xrpc::XrpcResp;
use serde::Deserialize;

use crate::{
    AppState, Edges, XrpcError, XrpcQuery, authority_did,
    commit_stats::{Commit, CommitGroup, CommitStats, month_number},
    fetch,
    view::{build_profile_basic, manifest_uri},
};

const DEFAULT_MONTHS: u32 = 7;
const MAX_MONTHS: u32 = 12;
const PAGE_SIZE: u32 = 1_000;
const MAX_ACTIVITY_ITEMS: usize = 1_000;
const HYDRATE_CONCURRENCY: usize = 8;
const REPOS_PER_MONTH: usize = 10;
const RECENT_PER_REPO: usize = 5;

#[derive(Debug, Deserialize)]
pub(crate) struct GetProfileActivityQuery {
    actor: Did<DefaultStr>,
    months: Option<u32>,
}

#[derive(Clone, Debug)]
struct SkeletonItem {
    edge: EdgeItem,
    months_ago: usize,
}

enum RawActivity {
    Repo {
        months_ago: usize,
        repo: RepoRef<DefaultStr>,
        source: Option<Did<DefaultStr>>,
        kind: RepoActivityKind<DefaultStr>,
        description: Option<DefaultStr>,
    },
    Issue {
        months_ago: usize,
        uri: AtUri<DefaultStr>,
        title: DefaultStr,
        state: DefaultStr,
        repo_did: Did<DefaultStr>,
        comment_count: i64,
        created_at: Datetime,
    },
    Pull {
        months_ago: usize,
        uri: AtUri<DefaultStr>,
        title: DefaultStr,
        state: DefaultStr,
        repo_did: Did<DefaultStr>,
        comment_count: i64,
        created_at: Datetime,
    },
}

pub(crate) async fn get_profile_activity(
    State(state): State<AppState>,
    XrpcQuery(query): XrpcQuery<GetProfileActivityQuery>,
) -> Result<Json<GetProfileActivityOutput<DefaultStr>>, XrpcError> {
    let months = query.months.unwrap_or(DEFAULT_MONTHS);
    if !(1..=MAX_MONTHS).contains(&months) {
        return Err(XrpcError::InvalidParams(format!(
            "months must be between 1 and {MAX_MONTHS}",
        )));
    }
    let _permit = state.heavy_permit()?;
    let now = Utc::now();
    let commit_stats = state
        .commit_stats_cache
        .get(state.mirror.clone(), &query.actor);
    let (skeleton, truncated) = collect_skeleton(&state.edges, &query.actor, now, months);
    let hydration = stream::iter(
        skeleton
            .into_iter()
            .map(|item| hydrate_activity(&state, item)),
    )
    .buffered(HYDRATE_CONCURRENCY)
    .collect::<Vec<_>>();
    let (commit_stats, hydrated) = tokio::join!(commit_stats, hydration);

    let mut activity = Vec::with_capacity(hydrated.len());
    for item in hydrated {
        match item {
            Ok(item) => activity.push(item),
            Err((uri, error)) => {
                tracing::warn!(%uri, %error, "skipping profile activity item, hydration failed")
            }
        }
    }

    let months = assemble_months(&state, activity, &commit_stats, now, months).await;
    Ok(Json(GetProfileActivityOutput {
        months,
        truncated,
        extra_data: None,
    }))
}

fn activity_keys(subject: &Did<DefaultStr>) -> [EdgeKey; 3] {
    [
        EdgeKey::new(
            nsid_static(ManifestRecord::NSID),
            SubjectRef::Did(subject.clone()),
        ),
        EdgeKey::new(
            nsid_static(TICKET_ISSUE_BY_KIND),
            SubjectRef::Did(subject.clone()),
        ),
        EdgeKey::new(
            nsid_static(TICKET_PULL_BY_KIND),
            SubjectRef::Did(subject.clone()),
        ),
    ]
}

fn collect_skeleton(
    edges: &Edges,
    subject: &Did<DefaultStr>,
    now: DateTime<Utc>,
    months: u32,
) -> (Vec<SkeletonItem>, bool) {
    let keys = activity_keys(subject);
    let limit = PageLimit::new(PAGE_SIZE).expect("profile activity page size is valid");
    let current_month = month_number(now);
    let earliest_month = current_month - (months as i32 - 1);
    let now_micros = now.timestamp_micros();
    let mut cursor = PageCursor::Start;
    let mut items = Vec::new();
    let mut truncated = false;

    'pages: loop {
        let page = edges.list_multi(&keys, cursor, limit, SortDir::Desc);
        for edge in page.items {
            let Ok(micros) = i64::try_from(edge.sort_micros) else {
                continue;
            };
            if micros > now_micros {
                continue;
            }
            let Some(at) = DateTime::<Utc>::from_timestamp_micros(micros) else {
                continue;
            };
            let event_month = month_number(at);
            if event_month < earliest_month {
                break 'pages;
            }
            if event_month > current_month {
                continue;
            }
            if items.len() == MAX_ACTIVITY_ITEMS {
                truncated = true;
                break 'pages;
            }
            items.push(SkeletonItem {
                edge,
                months_ago: (current_month - event_month) as usize,
            });
        }
        let Some(next) = page.next else {
            break;
        };
        cursor = PageCursor::After(next);
    }
    (items, truncated)
}

async fn hydrate_activity(
    state: &AppState,
    item: SkeletonItem,
) -> Result<RawActivity, (AtUri<DefaultStr>, XrpcError)> {
    let uri = item.edge.uri;
    let collection = uri.collection();
    let result: Result<RawActivity, XrpcError> = async {
        match collection.as_ref().map(|value| value.as_ref()) {
            Some(ManifestRecord::NSID) => {
                let (_, record) =
                    fetch::<ManifestRecord, Manifest<DefaultStr>>(&state.anonymous(), &uri).await?;
                let kind = if record.source.is_some() {
                    RepoActivityKind::Forked
                } else {
                    RepoActivityKind::Created
                };
                let repo = repo_ref_from_record(state, &uri, &record).await?;
                Ok(RawActivity::Repo {
                    months_ago: item.months_ago,
                    repo,
                    source: fork_source(&record),
                    kind,
                    description: record.description.clone(),
                })
            }
            Some(TicketRecord::NSID) => {
                let (_, record) =
                    fetch::<TicketRecord, Ticket<DefaultStr>>(&state.anonymous(), &uri).await?;
                let repo_did = authority_did(&uri).ok_or_else(|| {
                    XrpcError::InvalidRecord("ticket uri has no did authority".into())
                })?;
                let TicketTitle::MarkdownInline(title) = &record.title else {
                    return Err(XrpcError::InvalidRecord(
                        "ticket title has an unknown $type".into(),
                    ));
                };
                let title = title.text.clone();
                let comment_count = state.edges.count(&EdgeKey::new(
                    nsid_static("org.tangled.feed.comment"),
                    SubjectRef::Uri(uri.clone()),
                )) as i64;
                let created_at = record.created_at.clone();
                Ok(if ticket_kind(&record) == TICKET_PULL_KIND {
                    RawActivity::Pull {
                        months_ago: item.months_ago,
                        uri: uri.clone(),
                        title,
                        state: record.state.clone(),
                        repo_did,
                        comment_count,
                        created_at,
                    }
                } else {
                    RawActivity::Issue {
                        months_ago: item.months_ago,
                        uri: uri.clone(),
                        title,
                        state: record.state.clone(),
                        repo_did,
                        comment_count,
                        created_at,
                    }
                })
            }
            Some(other) => Err(XrpcError::InvalidRecord(format!(
                "unexpected profile activity collection: {other}",
            ))),
            None => Err(XrpcError::InvalidRecord(
                "profile activity uri has no collection".into(),
            )),
        }
    }
    .await;
    result.map_err(|error| (uri, error))
}

async fn assemble_months(
    state: &AppState,
    activity: Vec<RawActivity>,
    commit_stats: &CommitStats,
    now: DateTime<Utc>,
    count: u32,
) -> Vec<ActivityMonth<DefaultStr>> {
    let current_month = month_number(now);
    let window = (current_month - (count as i32 - 1))..=current_month;
    let mut refs = HashMap::<String, RepoRef<DefaultStr>>::new();
    let mut sources = HashMap::<String, Option<Did<DefaultStr>>>::new();
    let mut targets = BTreeMap::<String, Did<DefaultStr>>::new();
    for item in &activity {
        if let RawActivity::Repo { repo, source, .. } = item
            && let Some(did) = &repo.did
        {
            refs.insert(did.to_string(), repo.clone());
            sources.insert(did.to_string(), source.clone());
        }
    }
    for item in &activity {
        if let RawActivity::Issue { repo_did, .. } | RawActivity::Pull { repo_did, .. } = item
            && !refs.contains_key(repo_did.as_ref())
        {
            targets.insert(repo_did.to_string(), repo_did.clone());
        }
    }
    for (_, month) in commit_stats.range(window) {
        for repo in month.groups.iter().flat_map(|group| &group.repos) {
            if !refs.contains_key(repo.as_ref()) {
                targets.insert(repo.to_string(), repo.clone());
            }
        }
    }

    let hydrated = stream::iter(targets.into_values().map(|did| async move {
        let result = repo_ref_by_did(state, &did).await;
        (did, result)
    }))
    .buffered(HYDRATE_CONCURRENCY)
    .collect::<Vec<_>>()
    .await;
    for (did, result) in hydrated {
        match result {
            Ok((repo, source)) => {
                refs.insert(did.to_string(), repo);
                sources.insert(did.to_string(), source);
            }
            Err(error) => {
                tracing::warn!(repo = %did, %error, "skipping unresolved profile activity repo")
            }
        }
    }

    let mut months = (0..count)
        .map(|months_ago| {
            let month = current_month - months_ago as i32;
            let stats = commit_stats.get(&month);
            let (commit_repo_count, commit_repos) = stats.map_or_else(Default::default, |stats| {
                commit_repos(&stats.groups, &refs, &sources)
            });
            ActivityMonth {
                start: Datetime::from(month_start(month).fixed_offset()),
                commits: stats.map_or(0, |stats| stats.commits),
                commit_repo_count,
                commit_repos,
                repos: Vec::new(),
                issues: Vec::new(),
                pulls: Vec::new(),
                extra_data: None,
            }
        })
        .collect::<Vec<_>>();

    for item in activity {
        match item {
            RawActivity::Repo {
                months_ago,
                repo,
                kind,
                description,
                ..
            } => months[months_ago].repos.push(RepoActivity {
                repo,
                kind,
                description,
                extra_data: None,
            }),
            RawActivity::Issue {
                months_ago,
                uri,
                title,
                state,
                repo_did,
                comment_count,
                created_at,
            } => {
                let Some(repo) = refs.get(repo_did.as_ref()) else {
                    continue;
                };
                months[months_ago].issues.push(IssueActivity {
                    uri,
                    title,
                    state,
                    repo: repo.clone(),
                    comment_count,
                    created_at,
                    extra_data: None,
                });
            }
            RawActivity::Pull {
                months_ago,
                uri,
                title,
                state,
                repo_did,
                comment_count,
                created_at,
            } => {
                let Some(repo) = refs.get(repo_did.as_ref()) else {
                    continue;
                };
                months[months_ago].pulls.push(PullActivity {
                    uri,
                    title,
                    state,
                    repo: repo.clone(),
                    comment_count,
                    created_at,
                    extra_data: None,
                });
            }
        }
    }

    months.retain(|month| {
        month.commits > 0
            || !month.repos.is_empty()
            || !month.issues.is_empty()
            || !month.pulls.is_empty()
    });
    months
}

fn commit_repos(
    groups: &[CommitGroup],
    refs: &HashMap<String, RepoRef<DefaultStr>>,
    sources: &HashMap<String, Option<Did<DefaultStr>>>,
) -> (i64, Vec<CommitRepoActivity<DefaultStr>>) {
    let mut merged = HashMap::<&str, (i64, Vec<&Commit>)>::new();
    for group in groups {
        let Some(repo) = original_repo(&group.repos, sources) else {
            continue;
        };
        let (commits, recent) = merged.entry(repo.as_ref()).or_default();
        *commits += group.commits;
        recent.extend(&group.recent);
    }
    let repo_count = merged.len() as i64;
    let mut merged = merged.into_iter().collect::<Vec<_>>();
    merged.sort_by(|(a, (a_commits, _)), (b, (b_commits, _))| {
        b_commits.cmp(a_commits).then_with(|| a.cmp(b))
    });
    let repos = merged
        .into_iter()
        .filter_map(|(did, (commits, mut recent))| {
            let repo = refs.get(did)?.clone();
            recent.sort_by(|a, b| {
                b.authored_at
                    .cmp(&a.authored_at)
                    .then_with(|| a.sha.cmp(&b.sha))
            });
            Some(CommitRepoActivity {
                repo,
                commits,
                recent: recent
                    .into_iter()
                    .take(RECENT_PER_REPO)
                    .map(|commit| CommitActivity {
                        sha: DefaultStr::from(commit.sha.as_str()),
                        subject: DefaultStr::from(commit.subject.as_str()),
                        extra_data: None,
                    })
                    .collect(),
                extra_data: None,
            })
        })
        .take(REPOS_PER_MONTH)
        .collect();
    (repo_count, repos)
}

fn original_repo<'a>(
    repos: &'a [Did<DefaultStr>],
    sources: &HashMap<String, Option<Did<DefaultStr>>>,
) -> Option<&'a Did<DefaultStr>> {
    let resolved = repos
        .iter()
        .filter_map(|repo| Some((repo, sources.get(repo.as_ref())?.as_ref())))
        .collect::<Vec<_>>();
    resolved
        .iter()
        .filter(|(_, source)| {
            source.is_none_or(|source| !resolved.iter().any(|(repo, _)| *repo == source))
        })
        .min_by_key(|(_, source)| source.is_some())
        .map(|(repo, _)| *repo)
        .or_else(|| repos.first())
}

fn fork_source(record: &Manifest<DefaultStr>) -> Option<Did<DefaultStr>> {
    match &record.source {
        Some(ManifestSource::SourceTangled(upstream)) => Some(upstream.did.clone()),
        _ => None,
    }
}

async fn repo_ref_by_did(
    state: &AppState,
    did: &Did<DefaultStr>,
) -> Result<(RepoRef<DefaultStr>, Option<Did<DefaultStr>>), XrpcError> {
    let uri = manifest_uri(did);
    let (_, record) =
        fetch::<ManifestRecord, Manifest<DefaultStr>>(&state.anonymous(), &uri).await?;
    let repo = repo_ref_from_record(state, &uri, &record).await?;
    Ok((repo, fork_source(&record)))
}

async fn repo_ref_from_record(
    state: &AppState,
    uri: &AtUri<DefaultStr>,
    record: &Manifest<DefaultStr>,
) -> Result<RepoRef<DefaultStr>, XrpcError> {
    let owner = build_profile_basic(state, None, &record.declaration.owner).await;
    Ok(RepoRef {
        uri: uri.clone(),
        did: owner_did_from_aturi(uri),
        owner_did: owner.did,
        owner_handle: owner.handle,
        name: DefaultStr::from(record.declaration.name.0.as_str()),
        extra_data: None,
    })
}

fn month_start(value: i32) -> DateTime<Utc> {
    let year = value.div_euclid(12);
    let month = value.rem_euclid(12) as u32 + 1;
    Utc.with_ymd_and_hms(year, month, 1, 0, 0, 0)
        .single()
        .expect("calendar month start is valid")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use bobbin_edge_index::EdgeStore;
    use bobbin_runtime::RuntimeHasher;
    use bobbin_testkit::did;
    use bobbin_types::edges::Edge;

    #[test]
    fn shared_commits_go_to_the_repo_the_others_were_forked_from() {
        let core = did("did:plc:core");
        let fork = did("did:plc:fork");
        let nested = did("did:plc:nested");
        let gone = did("did:plc:gone");
        let sources = HashMap::from([
            (core.to_string(), None),
            (fork.to_string(), Some(core.clone())),
            (nested.to_string(), Some(fork.clone())),
        ]);
        let original = |repos: &[&Did<DefaultStr>]| {
            let repos = repos.iter().map(|&repo| repo.clone()).collect::<Vec<_>>();
            original_repo(&repos, &sources).cloned()
        };
        assert_eq!(original(&[&fork, &core, &nested]), Some(core.clone()));
        assert_eq!(original(&[&nested, &fork]), Some(fork.clone()));
        assert_eq!(original(&[&nested]), Some(nested.clone()));
        assert_eq!(original(&[&gone, &fork]), Some(fork.clone()));
        assert_eq!(original(&[&gone]), Some(gone.clone()));
    }

    #[test]
    fn skeleton_merges_kinds_and_stops_at_month_cutoff() {
        let edges = Edges::new(Arc::new(EdgeStore::new(RuntimeHasher::default())));
        let store = edges.unchecked_for_seeding();
        let actor = did("did:plc:profileactor");
        let now = Utc.with_ymd_and_hms(2026, 9, 15, 0, 0, 0).single().unwrap();
        let samples = [
            (
                ManifestRecord::NSID,
                ManifestRecord::NSID,
                "2026-09-01T00:00:00Z",
            ),
            (
                TICKET_ISSUE_BY_KIND,
                "org.tangled.track.ticket",
                "2026-08-01T00:00:00Z",
            ),
            (
                TICKET_PULL_BY_KIND,
                "org.tangled.track.ticket",
                "2026-03-01T00:00:00Z",
            ),
        ];
        for (index, (kind, collection, at)) in samples.into_iter().enumerate() {
            let timestamp = DateTime::parse_from_rfc3339(at).unwrap().timestamp_micros() as u64;
            store.add(Edge {
                kind: nsid_static(kind),
                subject: SubjectRef::Did(actor.clone()),
                source: AtUri::new_owned(format!("at://did:plc:owner/{collection}/item{index}",))
                    .unwrap(),
                sort_micros: timestamp,
            });
        }

        let (items, truncated) = collect_skeleton(&edges, &actor, now, 7);
        assert!(!truncated);
        assert_eq!(
            items.iter().map(|item| item.months_ago).collect::<Vec<_>>(),
            vec![0, 1, 6],
        );
    }
    #[test]
    fn skeleton_reports_only_omitted_activity_as_truncated() {
        let actor = did("did:plc:profileactor");
        let now = Utc.with_ymd_and_hms(2026, 9, 15, 0, 0, 0).single().unwrap();
        let base = Utc
            .with_ymd_and_hms(2026, 9, 1, 0, 0, 0)
            .single()
            .unwrap()
            .timestamp_micros() as u64;

        for (item_count, expected_truncated) in
            [(MAX_ACTIVITY_ITEMS, false), (MAX_ACTIVITY_ITEMS + 1, true)]
        {
            let edges = Edges::new(Arc::new(EdgeStore::new(RuntimeHasher::default())));
            let store = edges.unchecked_for_seeding();
            for index in 0..item_count {
                store.add(Edge {
                    kind: nsid_static(ManifestRecord::NSID),
                    subject: SubjectRef::Did(actor.clone()),
                    source: AtUri::new_owned(format!(
                        "at://did:plc:owner/org.tangled.repo.manifest/item{index}",
                    ))
                    .unwrap(),
                    sort_micros: base + index as u64,
                });
            }

            let (items, truncated) = collect_skeleton(&edges, &actor, now, 7);
            assert_eq!(truncated, expected_truncated, "item count {item_count}");
            assert_eq!(items.len(), MAX_ACTIVITY_ITEMS);
        }
    }
}
