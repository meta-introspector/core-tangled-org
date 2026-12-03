use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::HeaderMap;
use serde::{Deserialize, Serialize};

use knot_git::{RefUpdate, RepoRefs, is_branch};
use knot_record::git_refs;
use knot_runtime::{Clock, HttpTransport};
use knot_storage::{RefStore, RefUpdateError};
use knot_types::{AtUri, BranchName, RecordAddress, RecordRkey, RepoDid};

use crate::error::XrpcError;
use crate::out::CidString;
use crate::reads::require_hosted;
use crate::{XrpcState, decode, ok_empty, run_blocking};

pub(crate) const DELETE_ROUTE: &str = "/xrpc/org.tangled.git.deleteBranch";
pub(crate) const SET_DEFAULT_ROUTE: &str = "/xrpc/org.tangled.git.setDefaultBranch";

#[derive(Deserialize)]
struct SetDefaultBranchInput {
    repo: RepoDid,
    branch: BranchName,
}

#[derive(Serialize)]
struct SetDefaultBranchOutput {
    uri: AtUri<String>,
    cid: CidString,
}

#[derive(Deserialize)]
struct DeleteBranchInput {
    repo: RepoDid,
    branch: BranchName,
}

const BRANCH_DENIED: &str = "only repository owner or a collaborator may change its branches";

pub(crate) fn set_default_head(
    refs: &RepoRefs,
    default_branch: &BranchName,
) -> Result<(), XrpcError> {
    let store: &dyn RefStore = refs;
    let target_exists = store.find(&default_branch.head_ref())?.is_some();
    let has_branches = store.list()?.iter().any(|record| is_branch(&record.name));
    if !target_exists && has_branches {
        return Err(XrpcError::not_found("no such branch to set as default"));
    }
    store.set_head(default_branch).map_err(XrpcError::from)
}

pub(crate) async fn set_default_branch<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let input: SetDefaultBranchInput = decode(&body)?;
    let (actor, viewer) = crate::actor_and_viewer(
        state
            .authenticate_write_for_repo(&headers, &method, &input.repo)
            .await?,
    );
    let grant = require_hosted(&state, input.repo, &viewer)?;
    crate::authorize_settings(&state, &actor, &grant).await?;
    let worker = Arc::clone(&state);
    let output = run_blocking(move || {
        let repo_did = grant.repo();
        let refs = RepoRefs::shared(worker.repos.open(&grant)?);
        // TODO: ensure `git.refs/self` record exists after the move.
        set_default_head(&refs, &input.branch)?;
        let rkey = RecordRkey::new(git_refs::SELF_RKEY).expect("the refs self key is a valid rkey");
        let record = refs.with_repo(|repo| {
            crate::refrecords::sync_refs(&worker, repo, repo_did, &[]);
            git_refs::desired_record(repo)
        })?;
        Ok(SetDefaultBranchOutput {
            uri: RecordAddress::new(git_refs::git_refs_collection(), rkey).at_uri(repo_did),
            cid: record
                .into_values()
                .next()
                .ok_or_else(|| XrpcError::internal("the refs record went missing after the move"))?
                .cid()
                .into(),
        })
    })
    .await?;
    Ok(Json(output).into_response())
}

pub(crate) async fn delete_branch<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let input: DeleteBranchInput = decode(&body)?;
    let (actor, viewer) = crate::actor_and_viewer(
        state
            .authenticate_write_naming_repo(&headers, &method, &input.repo)
            .await?,
    );
    let hosted = require_hosted(&state, input.repo, &viewer)?;
    let pushing = crate::authorize_push(&state, &actor, &hosted, BRANCH_DENIED).await?;
    let refname = input.branch.head_ref();

    let repos = state.repos.clone();
    let target = pushing.read().clone();
    let update = run_blocking(move || {
        let refs = RepoRefs::shared(repos.open(&target)?);
        let store: &dyn RefStore = &refs;
        if store.default_branch()?.head_ref() == refname {
            return Err(XrpcError::invalid_request(
                "default branch cannot be deleted until a different default is set",
            ));
        }
        let old = store
            .find(&refname)?
            .ok_or_else(|| XrpcError::not_found("no such branch"))?;
        let update = RefUpdate::Delete { name: refname, old };
        store
            .update(std::slice::from_ref(&update))
            .map_err(|error| match error {
                RefUpdateError::CasConflict { .. } | RefUpdateError::Rejected { .. } => {
                    XrpcError::conflict("branch changed during deletion, retry")
                }
                RefUpdateError::Storage(error) => XrpcError::internal(error.to_string()),
            })?;
        Ok(update)
    })
    .await?;

    crate::refrecords::sync_after(&state, pushing.read(), update).await;

    Ok(ok_empty())
}
