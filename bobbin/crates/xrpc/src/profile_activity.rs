use std::collections::{BTreeMap, HashMap};

use axum::{extract::State, response::Json};
use bobbin_edge_index::{EdgeItem, EdgeStore, PageCursor, PageLimit, SortDir};
use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static, owner_did_from_aturi};
use bobbin_types::sh_tangled::actor::get_profile_activity::{
    ActivityMonth, GetProfileActivityOutput, IssueActivity, IssueActivityState, PullActivity,
    PullActivityState, RepoActivity, RepoActivityKind, RepoRef,
};
use bobbin_types::sh_tangled::repo::issue::{Issue, IssueRecord};
use bobbin_types::sh_tangled::repo::pull::{Pull, PullRecord};
use bobbin_types::sh_tangled::repo::{Repo, RepoRecord};
use chrono::{DateTime, TimeZone, Utc};
use futures::{StreamExt, stream};
use jacquard_common::DefaultStr;
use jacquard_common::types::string::{AtUri, Datetime, Did};
use jacquard_common::xrpc::XrpcResp;
use serde::Deserialize;

use crate::{
    AppState, XrpcError, XrpcQuery, accept_state_source, commit_stats::month_number, fetch,
    source_authority_did, view::build_profile_basic,
};

const DEFAULT_MONTHS: u32 = 7;
const MAX_MONTHS: u32 = 12;
const PAGE_SIZE: u32 = 1_000;
const MAX_ACTIVITY_ITEMS: usize = 1_000;
const HYDRATE_CONCURRENCY: usize = 8;

const ISSUE_BY_NSID: &str = "sh.tangled.repo.issue.by";
const PULL_BY_NSID: &str = "sh.tangled.repo.pull.by";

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
        kind: RepoActivityKind<DefaultStr>,
    },
    Issue {
        months_ago: usize,
        uri: AtUri<DefaultStr>,
        title: DefaultStr,
        state: IssueActivityState<DefaultStr>,
        repo_did: Did<DefaultStr>,
    },
    Pull {
        months_ago: usize,
        uri: AtUri<DefaultStr>,
        title: DefaultStr,
        state: PullActivityState<DefaultStr>,
        repo_did: Did<DefaultStr>,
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
    let commit_counts = state
        .commit_stats_cache
        .get(state.mirror_v2.clone(), &query.actor);
    let (skeleton, truncated) = collect_skeleton(&state.edges, &query.actor, now, months);
    let hydration = stream::iter(
        skeleton
            .into_iter()
            .map(|item| hydrate_activity(&state, item)),
    )
    .buffered(HYDRATE_CONCURRENCY)
    .collect::<Vec<_>>();
    let (commit_counts, hydrated) = tokio::join!(commit_counts, hydration);

    let mut activity = Vec::with_capacity(hydrated.len());
    for item in hydrated {
        match item {
            Ok(item) => activity.push(item),
            Err((uri, error)) => {
                tracing::warn!(%uri, %error, "skipping profile activity item, hydration failed")
            }
        }
    }

    let months = assemble_months(&state, activity, &commit_counts, now, months).await;
    Ok(Json(GetProfileActivityOutput {
        months,
        truncated,
        extra_data: None,
    }))
}

fn activity_keys(subject: &Did<DefaultStr>) -> [EdgeKey; 3] {
    [
        EdgeKey::new(
            nsid_static(RepoRecord::NSID),
            SubjectRef::Did(subject.clone()),
        ),
        EdgeKey::new(nsid_static(ISSUE_BY_NSID), SubjectRef::Did(subject.clone())),
        EdgeKey::new(nsid_static(PULL_BY_NSID), SubjectRef::Did(subject.clone())),
    ]
}

fn collect_skeleton(
    edges: &EdgeStore,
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
            Some(RepoRecord::NSID) => {
                let (_, record) = fetch::<RepoRecord, Repo<DefaultStr>>(state, &uri).await?;
                let kind = if record.source.is_some() {
                    RepoActivityKind::Forked
                } else {
                    RepoActivityKind::Created
                };
                let repo = repo_ref_from_record(state, &uri, &record).await?;
                Ok(RawActivity::Repo {
                    months_ago: item.months_ago,
                    repo,
                    kind,
                })
            }
            Some(IssueRecord::NSID) => {
                let (_, record) = fetch::<IssueRecord, Issue<DefaultStr>>(state, &uri).await?;
                let state_value = issue_state(state, &uri, &record);
                Ok(RawActivity::Issue {
                    months_ago: item.months_ago,
                    uri: uri.clone(),
                    title: record.title,
                    state: state_value,
                    repo_did: record.repo,
                })
            }
            Some(PullRecord::NSID) => {
                let (_, record) = fetch::<PullRecord, Pull<DefaultStr>>(state, &uri).await?;
                let state_value = pull_state(state, &uri, &record);
                Ok(RawActivity::Pull {
                    months_ago: item.months_ago,
                    uri: uri.clone(),
                    title: record.title,
                    state: state_value,
                    repo_did: record.target.repo,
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
    commit_counts: &BTreeMap<i32, i64>,
    now: DateTime<Utc>,
    count: u32,
) -> Vec<ActivityMonth<DefaultStr>> {
    let mut refs = HashMap::<String, RepoRef<DefaultStr>>::new();
    let mut targets = BTreeMap::<String, Did<DefaultStr>>::new();
    for item in &activity {
        if let RawActivity::Repo { repo, .. } = item
            && let Some(did) = &repo.did
        {
            refs.insert(did.to_string(), repo.clone());
        }
    }
    for item in &activity {
        if let RawActivity::Issue { repo_did, .. } | RawActivity::Pull { repo_did, .. } = item
            && !refs.contains_key(repo_did.as_ref())
        {
            targets.insert(repo_did.to_string(), repo_did.clone());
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
            Ok(repo) => {
                refs.insert(did.to_string(), repo);
            }
            Err(error) => {
                tracing::warn!(repo = %did, %error, "skipping unresolved profile activity repo")
            }
        }
    }

    let current_month = month_number(now);
    let mut months = (0..count)
        .map(|months_ago| {
            let month = current_month - months_ago as i32;
            ActivityMonth {
                start: Datetime::from(month_start(month).fixed_offset()),
                commits: commit_counts.get(&month).copied().unwrap_or(0),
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
            } => months[months_ago].repos.push(RepoActivity {
                repo,
                kind,
                extra_data: None,
            }),
            RawActivity::Issue {
                months_ago,
                uri,
                title,
                state,
                repo_did,
            } => {
                let Some(repo) = refs.get(repo_did.as_ref()) else {
                    continue;
                };
                months[months_ago].issues.push(IssueActivity {
                    uri,
                    title,
                    state,
                    repo: repo.clone(),
                    extra_data: None,
                });
            }
            RawActivity::Pull {
                months_ago,
                uri,
                title,
                state,
                repo_did,
            } => {
                let Some(repo) = refs.get(repo_did.as_ref()) else {
                    continue;
                };
                months[months_ago].pulls.push(PullActivity {
                    uri,
                    title,
                    state,
                    repo: repo.clone(),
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

async fn repo_ref_by_did(
    state: &AppState,
    did: &Did<DefaultStr>,
) -> Result<RepoRef<DefaultStr>, XrpcError> {
    let ident = state
        .resolver
        .lookup_by_repo_did(did)
        .await
        .ok_or(XrpcError::NotFound)?;
    let uri = AtUri::from_parts_owned(ident.owner.as_str(), RepoRecord::NSID, ident.rkey.as_str())
        .map_err(|error| XrpcError::InvalidRecord(format!("repo uri assembly: {error}")))?;
    let (_, record) = fetch::<RepoRecord, Repo<DefaultStr>>(state, &uri).await?;
    repo_ref_from_record(state, &uri, &record).await
}

async fn repo_ref_from_record(
    state: &AppState,
    uri: &AtUri<DefaultStr>,
    record: &Repo<DefaultStr>,
) -> Result<RepoRef<DefaultStr>, XrpcError> {
    let owner_did = owner_did_from_aturi(uri)
        .ok_or_else(|| XrpcError::InvalidRecord("repo uri authority must be a did".into()))?;
    let owner = build_profile_basic(state, None, &owner_did).await;
    let name = record.name.clone().unwrap_or_else(|| {
        uri.rkey()
            .map(|rkey| DefaultStr::from(rkey.as_ref()))
            .unwrap_or_default()
    });
    Ok(RepoRef {
        uri: uri.clone(),
        did: record.repo_did.clone(),
        owner_did: owner.did,
        owner_handle: owner.handle,
        name,
        extra_data: None,
    })
}

fn issue_state(
    state: &AppState,
    uri: &AtUri<DefaultStr>,
    issue: &Issue<DefaultStr>,
) -> IssueActivityState<DefaultStr> {
    let author = source_authority_did(uri);
    state
        .issue_states
        .latest_by(uri, |source| {
            accept_state_source(source, author.as_ref(), &issue.repo)
        })
        .map_or(IssueActivityState::Open, |(kind, _)| match kind {
            bobbin_edge_index::IssueStateKind::Open => IssueActivityState::Open,
            bobbin_edge_index::IssueStateKind::Closed => IssueActivityState::Closed,
        })
}

fn pull_state(
    state: &AppState,
    uri: &AtUri<DefaultStr>,
    pull: &Pull<DefaultStr>,
) -> PullActivityState<DefaultStr> {
    let author = source_authority_did(uri);
    state
        .pull_statuses
        .latest_by(uri, |source| {
            accept_state_source(source, author.as_ref(), &pull.target.repo)
        })
        .map_or(PullActivityState::Open, |(kind, _)| match kind {
            bobbin_edge_index::PullStatusKind::Open => PullActivityState::Open,
            bobbin_edge_index::PullStatusKind::Closed => PullActivityState::Closed,
            bobbin_edge_index::PullStatusKind::Merged => PullActivityState::Merged,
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
    use bobbin_runtime::RuntimeHasher;
    use bobbin_types::edges::Edge;

    fn did(value: &str) -> Did<DefaultStr> {
        Did::new_owned(value).expect("valid did")
    }

    #[test]
    fn skeleton_merges_kinds_and_stops_at_month_cutoff() {
        let store = EdgeStore::new(RuntimeHasher::default());
        let actor = did("did:plc:profileactor");
        let now = Utc.with_ymd_and_hms(2026, 9, 15, 0, 0, 0).single().unwrap();
        let samples = [
            ("sh.tangled.repo", "sh.tangled.repo", "2026-09-01T00:00:00Z"),
            (
                ISSUE_BY_NSID,
                "sh.tangled.repo.issue",
                "2026-08-01T00:00:00Z",
            ),
            (PULL_BY_NSID, "sh.tangled.repo.pull", "2026-03-01T00:00:00Z"),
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

        let (items, truncated) = collect_skeleton(&store, &actor, now, 7);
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
            let store = EdgeStore::new(RuntimeHasher::default());
            for index in 0..item_count {
                store.add(Edge {
                    kind: nsid_static("sh.tangled.repo"),
                    subject: SubjectRef::Did(actor.clone()),
                    source: AtUri::new_owned(format!(
                        "at://did:plc:owner/sh.tangled.repo/item{index}",
                    ))
                    .unwrap(),
                    sort_micros: base + index as u64,
                });
            }

            let (items, truncated) = collect_skeleton(&store, &actor, now, 7);
            assert_eq!(truncated, expected_truncated, "item count {item_count}");
            assert_eq!(items.len(), MAX_ACTIVITY_ITEMS);
        }
    }
}
