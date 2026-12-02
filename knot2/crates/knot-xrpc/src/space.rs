use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use http::{HeaderMap, StatusCode, header};
use jacquard_common::types::tid::Tid;
use knot_acl::Member;
use knot_git::Repo;
use knot_index::Resolved;
use knot_record::chain;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, RepoDid, UnixMicros, UnixSeconds};
use serde::{Deserialize, Serialize};

use crate::atproto::EXPORT_FRAME_WINDOW;
use crate::error::XrpcError;
use crate::firehose::{RepoAction, RepoOp, commit_message};
use crate::out::datetime_of;
use crate::query::{Limit, Since, ValidatedQuery};
use crate::reads::json;
use crate::{Method, XrpcState, run_blocking};

pub(crate) const LIST_REPO_OPS_ROUTE: &str = "/xrpc/org.tangled.space.listRepoOps";
pub(crate) const LIST_SPACES_ROUTE: &str = "/xrpc/org.tangled.space.listSpaces";

const OPS_DEFAULT: usize = 100;
const OPS_MAX: usize = 1000;
const SPACES_DEFAULT: usize = 50;
const SPACES_MAX: usize = 100;

// don't put the did in the message, or missing and hidden would read differently
fn space_not_found() -> XrpcError {
    XrpcError::named(
        StatusCode::BAD_REQUEST,
        "SpaceNotFound",
        "no such space, or you can't read it",
    )
}

fn since_too_old() -> XrpcError {
    XrpcError::named(
        StatusCode::BAD_REQUEST,
        "SinceTooOld",
        "this knot no longer holds operations back to `since`, fetch the whole repo instead",
    )
}

#[derive(Deserialize)]
pub(crate) struct ListRepoOpsParams {
    space: RepoDid,
    since: Option<Since>,
    #[serde(default)]
    limit: Limit<OPS_DEFAULT, OPS_MAX>,
    cursor: Option<Tid>,
}

#[derive(Serialize)]
struct OpEntry {
    rev: String,
    action: RepoAction,
    collection: String,
    rkey: String,
    cid: Option<String>,
    prev: Option<String>,
}

#[derive(Serialize)]
struct OpsPage {
    ops: Vec<OpEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
}

pub(crate) async fn list_repo_ops<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<ListRepoOpsParams>,
) -> Result<Response, XrpcError> {
    let viewer = state.reader(&headers, &method, &params.space).await?;
    let grant = state.read_grant(params.space, &viewer, Some(&method), space_not_found)?;
    let repo = state.repos.open(&grant)?;
    let after = params
        .cursor
        .or_else(|| params.since.map(|since| since.tid().clone()));
    let limit = params.limit.get();
    let page = run_blocking(move || ops_after(&repo, after, limit)).await?;
    json(page, state.byte_limits.response)
}

fn ops_after(repo: &Repo, after: Option<Tid>, limit: usize) -> Result<OpsPage, XrpcError> {
    let Some(tip) = chain::tip(repo)? else {
        return Ok(OpsPage {
            ops: Vec::new(),
            cursor: None,
        });
    };
    let after = after.map_or(UnixMicros::new(0), |tid| UnixMicros::new(tid.timestamp()));
    let traversed = chain::frames_after(repo, tip.git, after, EXPORT_FRAME_WINDOW);
    if traversed.end != chain::TraversalEnd::Exhausted {
        return Err(since_too_old());
    }
    let mut ops = Vec::new();
    let mut cursor = None;
    let mut frames = traversed.found.iter().rev();
    for (rev, frame) in frames.by_ref() {
        let (_, message) = commit_message(frame).ok_or_else(|| {
            XrpcError::internal(format!(
                "a stored frame at {rev} wouldn't parse as a commit"
            ))
        })?;
        for op in message.ops {
            ops.push(entry(rev.to_string(), op)?);
        }
        // a page can go past `limit` because the cursor is a rev and pages hold whole commits
        if ops.len() >= limit {
            cursor = Some(rev.to_string());
            break;
        }
    }
    Ok(OpsPage {
        ops,
        cursor: cursor.filter(|_| frames.len() > 0),
    })
}

fn entry(rev: String, op: RepoOp) -> Result<OpEntry, XrpcError> {
    let (collection, rkey) = op
        .path
        .split_once('/')
        .ok_or_else(|| XrpcError::internal(format!("a stored op path {} has no rkey", op.path)))?;
    Ok(OpEntry {
        rev,
        action: op.action,
        collection: collection.to_owned(),
        rkey: rkey.to_owned(),
        cid: op.cid.map(|cid| cid.to_string()),
        prev: op.prev.map(|cid| cid.to_string()),
    })
}

#[derive(Deserialize)]
pub(crate) struct ListSpacesParams {
    #[serde(default)]
    limit: Limit<SPACES_DEFAULT, SPACES_MAX>,
    cursor: Option<RepoDid>,
}

#[derive(Serialize)]
struct SpaceView {
    uri: RepoDid,
    #[serde(rename = "expiresAt", skip_serializing_if = "Option::is_none")]
    expires_at: Option<jacquard_common::types::string::Datetime>,
}

#[derive(Serialize)]
struct SpacesPage {
    spaces: Vec<SpaceView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<RepoDid>,
}

pub(crate) async fn list_spaces<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<ListSpacesParams>,
) -> Result<Response, XrpcError> {
    if !headers.contains_key(header::AUTHORIZATION) {
        return Err(XrpcError::auth_required("listing spaces needs a login"));
    }
    // no repo is given so any audience the knot accepts works
    let proof = state
        .reader_proof(&headers, &method, &state.knot_repo)
        .await?;
    let spaces = match Member::admit(proof.clone(), &state.indexers) {
        Ok(member) => {
            let Resolved::Ready(repos) = state.index.private_repos_of(member.did()) else {
                return Err(crate::reads::warming());
            };
            repos.into_iter().map(|repo| (repo, None)).collect()
        }
        Err(_) => indexer_spaces(&state, proof.did(), &method)?,
    };
    json(
        spaces_page(spaces, params.cursor, params.limit.get()),
        state.byte_limits.response,
    )
}

// an indexer with no live entry for this method gets an empty list, like one listed nowhere
fn indexer_spaces<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    indexer: &AccountDid,
    method: &Method,
) -> Result<Vec<(RepoDid, Option<UnixSeconds>)>, XrpcError> {
    let configured = state.indexers.get(indexer).is_some();
    if configured && !state.index.indexer_lists_ready() {
        return Err(crate::reads::warming());
    }
    let service = indexer.into();
    let mut spaces = Vec::new();
    let mut private = false;
    for (repo, expiry) in state.index.leases_of(&service, state.now()) {
        match state.index.indexer_on(&repo, indexer) {
            Resolved::Ready(Some(entry)) if state.indexers.allows(&entry, method.nsid()) => {
                private = private || knot_acl::privately_hosted(&state.index, &repo);
                spaces.push((repo, Some(expiry)));
            }
            Resolved::Warming if configured => return Err(crate::reads::warming()),
            _ => (),
        }
    }
    if private {
        state.charge_leased_read(method, &service);
    }
    Ok(spaces)
}

fn spaces_page(
    spaces: Vec<(RepoDid, Option<UnixSeconds>)>,
    cursor: Option<RepoDid>,
    limit: usize,
) -> SpacesPage {
    let mut rest = spaces
        .into_iter()
        .filter(|(repo, _)| cursor.as_ref().is_none_or(|last| repo > last));
    let page: Vec<SpaceView> = rest
        .by_ref()
        .take(limit)
        .map(|(repo, expiry)| SpaceView {
            uri: repo,
            expires_at: expiry.map(datetime_of),
        })
        .collect();
    let cursor = rest
        .next()
        .and_then(|_| page.last().map(|view| view.uri.clone()));
    SpacesPage {
        spaces: page,
        cursor,
    }
}
