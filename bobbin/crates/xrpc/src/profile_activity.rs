use std::collections::{BTreeMap, HashMap};

use axum::{extract::State, response::Json};
use bobbin_edge_index::{EdgeItem, EdgeStore, PageCursor, PageLimit, SortDir};
use bobbin_types::edges::{
    TICKET_ISSUE_BY_KIND, TICKET_PULL_BY_KIND, TICKET_PULL_KIND, ticket_kind,
};
use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static, owner_did_from_aturi};
use bobbin_types::org_tangled::actor::get_profile_activity::{
    ActivityDay, ActivityMonth, GetProfileActivityOutput, IssueActivity, PullActivity,
    RepoActivity, RepoActivityKind, RepoRef,
};
use bobbin_types::org_tangled::repo::manifest::{Manifest, ManifestRecord};
use bobbin_types::org_tangled::track::ticket::{Ticket, TicketRecord};
use chrono::{DateTime, Datelike, TimeZone, Utc};
use futures::{StreamExt, stream};
use jacquard_common::DefaultStr;
use jacquard_common::types::string::{AtUri, Datetime, Did};
use jacquard_common::xrpc::XrpcResp;
use serde::Deserialize;

use crate::{
    AppState, XrpcError, XrpcQuery,
    commit_stats::{CommitCounts, month_number},
    fetch, source_authority_did,
    view::{build_profile_basic, manifest_uri},
};

const DEFAULT_MONTHS: u32 = 7;
const MAX_MONTHS: u32 = 12;
const PAGE_SIZE: u32 = 1_000;
const MAX_ACTIVITY_ITEMS: usize = 1_000;
const HYDRATE_CONCURRENCY: usize = 8;

#[derive(Debug, Deserialize)]
pub(crate) struct GetProfileActivityQuery {
    actor: Did<DefaultStr>,
    months: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    months_ago: usize,
    day: u32,
}

#[derive(Clone, Debug)]
struct SkeletonItem {
    edge: EdgeItem,
    slot: Slot,
}

#[derive(Default)]
struct DayTally {
    commits: i64,
    repos: i64,
    issues: i64,
    pulls: i64,
}

enum RawActivity {
    Repo {
        repo: RepoRef<DefaultStr>,
        kind: RepoActivityKind<DefaultStr>,
    },
    Issue {
        uri: AtUri<DefaultStr>,
        title: DefaultStr,
        state: DefaultStr,
        repo_did: Did<DefaultStr>,
    },
    Pull {
        uri: AtUri<DefaultStr>,
        title: DefaultStr,
        state: DefaultStr,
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
        .get(state.mirror.clone(), &query.actor);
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
                slot: Slot {
                    months_ago: (current_month - event_month) as usize,
                    day: at.day(),
                },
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
) -> Result<(Slot, RawActivity), (AtUri<DefaultStr>, XrpcError)> {
    let uri = item.edge.uri;
    let collection = uri.collection();
    let result: Result<RawActivity, XrpcError> = async {
        match collection.as_ref().map(|value| value.as_ref()) {
            Some(ManifestRecord::NSID) => {
                let (_, record) =
                    fetch::<ManifestRecord, Manifest<DefaultStr>>(state, &uri).await?;
                let kind = if record.source.is_some() {
                    RepoActivityKind::Forked
                } else {
                    RepoActivityKind::Created
                };
                let repo = repo_ref_from_record(state, &uri, &record).await?;
                Ok(RawActivity::Repo { repo, kind })
            }
            Some(TicketRecord::NSID) => {
                let (_, record) = fetch::<TicketRecord, Ticket<DefaultStr>>(state, &uri).await?;
                let repo_did = source_authority_did(&uri).ok_or_else(|| {
                    XrpcError::InvalidRecord("ticket uri has no did authority".into())
                })?;
                let title = record.title.text.clone();
                Ok(if ticket_kind(&record) == TICKET_PULL_KIND {
                    RawActivity::Pull {
                        uri: uri.clone(),
                        title,
                        state: record.state.clone(),
                        repo_did,
                    }
                } else {
                    RawActivity::Issue {
                        uri: uri.clone(),
                        title,
                        state: record.state.clone(),
                        repo_did,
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
    result
        .map(|activity| (item.slot, activity))
        .map_err(|error| (uri, error))
}

async fn assemble_months(
    state: &AppState,
    activity: Vec<(Slot, RawActivity)>,
    commit_counts: &CommitCounts,
    now: DateTime<Utc>,
    count: u32,
) -> Vec<ActivityMonth<DefaultStr>> {
    let mut refs = HashMap::<String, RepoRef<DefaultStr>>::new();
    let mut targets = BTreeMap::<String, Did<DefaultStr>>::new();
    for (_, item) in &activity {
        if let RawActivity::Repo { repo, .. } = item
            && let Some(did) = &repo.did
        {
            refs.insert(did.to_string(), repo.clone());
        }
    }
    for (_, item) in &activity {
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
                commits: commit_counts.months.get(&month).copied().unwrap_or(0),
                repos: Vec::new(),
                issues: Vec::new(),
                pulls: Vec::new(),
                days: None,
                extra_data: None,
            }
        })
        .collect::<Vec<_>>();
    let mut days = (0..count)
        .map(|_| BTreeMap::<u32, DayTally>::new())
        .collect::<Vec<_>>();

    for (&date, &commits) in &commit_counts.days {
        if let Ok(months_ago) = usize::try_from(current_month - month_number(date))
            && let Some(month) = days.get_mut(months_ago)
        {
            month.entry(date.day()).or_default().commits += commits;
        }
    }

    for (slot, item) in activity {
        let month = &mut months[slot.months_ago];
        let tally = days[slot.months_ago].entry(slot.day).or_default();
        match item {
            RawActivity::Repo { repo, kind } => {
                month.repos.push(RepoActivity {
                    repo,
                    kind,
                    extra_data: None,
                });
                tally.repos += 1;
            }
            RawActivity::Issue {
                uri,
                title,
                state,
                repo_did,
            } => {
                let Some(repo) = refs.get(repo_did.as_ref()) else {
                    continue;
                };
                month.issues.push(IssueActivity {
                    uri,
                    title,
                    state,
                    repo: repo.clone(),
                    extra_data: None,
                });
                tally.issues += 1;
            }
            RawActivity::Pull {
                uri,
                title,
                state,
                repo_did,
            } => {
                let Some(repo) = refs.get(repo_did.as_ref()) else {
                    continue;
                };
                month.pulls.push(PullActivity {
                    uri,
                    title,
                    state,
                    repo: repo.clone(),
                    extra_data: None,
                });
                tally.pulls += 1;
            }
        }
    }

    for (months_ago, (month, tallies)) in months.iter_mut().zip(days).enumerate() {
        let start = month_start(current_month - months_ago as i32);
        month.days = Some(
            tallies
                .into_iter()
                .rev()
                .filter(|(_, tally)| tally.commits + tally.repos + tally.issues + tally.pulls > 0)
                .filter_map(|(day, tally)| {
                    Some(ActivityDay {
                        start: Datetime::from(start.with_day(day)?.fixed_offset()),
                        commits: tally.commits,
                        repos: tally.repos,
                        issues: tally.issues,
                        pulls: tally.pulls,
                        extra_data: None,
                    })
                })
                .collect(),
        );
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
    let uri = manifest_uri(did);
    let (_, record) = fetch::<ManifestRecord, Manifest<DefaultStr>>(state, &uri).await?;
    repo_ref_from_record(state, &uri, &record).await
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
            (
                ManifestRecord::NSID,
                ManifestRecord::NSID,
                "2026-09-14T23:59:59Z",
            ),
            (
                TICKET_ISSUE_BY_KIND,
                "org.tangled.track.ticket",
                "2026-08-31T00:00:00Z",
            ),
            (
                TICKET_PULL_BY_KIND,
                "org.tangled.track.ticket",
                "2026-03-03T12:00:00Z",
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

        let (items, truncated) = collect_skeleton(&store, &actor, now, 7);
        assert!(!truncated);
        assert_eq!(
            items
                .iter()
                .map(|item| (item.slot.months_ago, item.slot.day))
                .collect::<Vec<_>>(),
            vec![(0, 14), (1, 31), (6, 3)],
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
                    kind: nsid_static(ManifestRecord::NSID),
                    subject: SubjectRef::Did(actor.clone()),
                    source: AtUri::new_owned(format!(
                        "at://did:plc:owner/org.tangled.repo.manifest/item{index}",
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
