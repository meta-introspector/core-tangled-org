use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use http::HeaderMap;
use knot_acl::Repos;
use knot_git::Repo;
use knot_index::{Index, LeaseRecord, Resolved};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{KnotId, RefName, RepoDid, ServiceDid, UnixSeconds, Visibility};
use serde::{Deserialize, Serialize};

use crate::error::XrpcError;
use crate::out::datetime_of;
use crate::reads::{json, repo_not_found, warming};
use crate::{XrpcState, decode, plc};

pub(crate) const REFRESH_ROUTE: &str = "/xrpc/org.tangled.space.refreshLease";

pub const LEASES_REF: &str = "refs/knot/leases";

fn leases_ref() -> RefName {
    RefName::new(LEASES_REF).expect("the leases ref name parses")
}

#[derive(Serialize, Deserialize)]
struct Blob {
    leases: Vec<Stored>,
}

// a blob with `expires_at` in it doesn't parse and reads as no lease
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    repo: RepoDid,
    indexer: ServiceDid,
    renewed_at: UnixSeconds,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RefreshInput {
    repo: RepoDid,
    #[serde(default)]
    indexer: Option<ServiceDid>,
}

#[derive(Serialize)]
struct Refreshed {
    leases: Vec<LeaseView>,
}

#[derive(Serialize)]
struct LeaseView {
    indexer: ServiceDid,
    #[serde(rename = "expiresAt")]
    expires_at: jacquard_common::types::string::Datetime,
}

pub(crate) async fn refresh_lease<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let RefreshInput { repo, indexer } = decode::<RefreshInput>(&body)?;
    let actor = state
        .authenticate_naming_repo(&headers, &method, &repo)
        .await?;
    let now = actor.verified_at();
    reads_as_member(&state, &repo, actor.did())?;
    let listed = match state.index.indexers_of(&repo) {
        Resolved::Ready(listed) => listed,
        Resolved::Warming => return Err(crate::reads::warming_for("indexer list")),
    };
    let chosen: Vec<ServiceDid> = match indexer {
        None => listed.iter().map(|entry| entry.did().clone()).collect(),
        Some(indexer) if listed.get(&indexer.clone().into()).is_some() => vec![indexer],
        Some(indexer) => {
            return Err(XrpcError::invalid_request(format!(
                "{indexer} isn't an indexer this repo allows"
            )));
        }
    };
    let leases = chosen
        .into_iter()
        .filter_map(|indexer| {
            let held = state.index.lease_expiry(&repo, &indexer, now).is_some();
            let expiry = state.index.refresh_lease(&repo, &indexer, now)?;
            if !held {
                state
                    .notify
                    .lease_granted_now(indexer.clone(), repo.clone(), expiry);
            }
            Some(LeaseView {
                indexer,
                expires_at: datetime_of(expiry),
            })
        })
        .collect();
    json(Refreshed { leases }, state.byte_limits.response)
}

fn reads_as_member<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
    who: &knot_types::AccountDid,
) -> Result<(), XrpcError> {
    match state.index.visibility_of(repo) {
        Resolved::Warming => return Err(warming()),
        Resolved::Ready(None) => return Err(repo_not_found()),
        Resolved::Ready(Some(Visibility::Public)) => {
            return Err(XrpcError::invalid_request(
                "public repos don't have leases because every indexer can read them",
            ));
        }
        Resolved::Ready(Some(Visibility::Private)) => {}
    }
    let spindle = match state.index.spindle_of(repo) {
        Resolved::Warming => return Err(repo_not_found()),
        Resolved::Ready(named) => named.is_some_and(|named| named.is(who)),
    };
    // warming access must 404 because 503 leaks the private repo exists
    let access = matches!(state.index.can_access(repo, who), Resolved::Ready(true));
    if access && !spindle {
        Ok(())
    } else {
        Err(repo_not_found())
    }
}

pub fn load_leases(index: &Index, repos: &Repos, knot: &KnotId, now: UnixSeconds) {
    let meta = match repos.open_meta(knot) {
        Ok(meta) => meta,
        Err(error) => {
            tracing::error!(%error, "the read leases couldn't load, the meta repo won't open");
            return;
        }
    };
    match read_leases(&meta) {
        Ok(Some(records)) => index.load_leases(records, now),
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "the read leases wouldn't read, so none are held"),
    }
}

pub fn persist_leases(index: &Index, repos: &Repos, knot: &KnotId, now: UnixSeconds) {
    let Some(records) = index.take_unsaved_leases(now) else {
        return;
    };
    if let Err(error) = write_leases(repos, knot, &records) {
        tracing::warn!(%error, "the read leases wouldn't persist, will retry");
        index.mark_leases_unsaved();
    }
}

fn write_leases(repos: &Repos, knot: &KnotId, records: &[LeaseRecord]) -> Result<(), XrpcError> {
    let blob = Blob {
        leases: records
            .iter()
            .map(|record| Stored {
                repo: record.repo.clone(),
                indexer: record.indexer.clone(),
                renewed_at: record.renewed_at,
            })
            .collect(),
    };
    plc::store(&repos.open_meta(knot)?, &leases_ref(), Some(&blob))
}

fn read_leases(meta: &Repo) -> Result<Option<Vec<LeaseRecord>>, XrpcError> {
    let Some(stored) = plc::load::<serde_json::Value>(meta, &leases_ref())? else {
        return Ok(None);
    };
    let blob = serde_json::from_value::<Blob>(stored).unwrap_or_else(|error| {
        tracing::warn!(%error, "the stored read leases are in an old shape, so none are held");
        Blob { leases: Vec::new() }
    });
    Ok(Some(
        blob.leases
            .into_iter()
            .map(|stored| LeaseRecord {
                repo: stored.repo,
                indexer: stored.indexer,
                renewed_at: stored.renewed_at,
            })
            .collect(),
    ))
}
