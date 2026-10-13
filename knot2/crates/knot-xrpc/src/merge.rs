use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use serde::{Deserialize, Serialize};

use knot_git::Repo;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{
    AuthorName, BranchName, Email, Oid, OwnerDid, RecordRkey, RefName, RepoDid, RepoName, RepoPath,
    RepoRkey,
};

use crate::XrpcState;
use crate::decode;
use crate::error::XrpcError;
use crate::query::RepoArg;
use crate::reads::{HostedRepo, repo_not_found, require_hosted, resolve_repo};
pub(crate) const MERGE_CHECK_ROUTE: &str = "/xrpc/org.tangled.git.mergeCheck";
pub(crate) const CONFLICT_MESSAGE: &str = "patch can't be applied cleanly";

const REPLAY_CONFLICT: &str = "changed on the target branch too";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committer {
    pub name: AuthorName,
    pub email: Email,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MergeCheckInput {
    repo: RepoDid,
    patch: RecordRkey,
    #[serde(default)]
    branch: Option<BranchName>,
}

#[derive(Serialize)]
struct ConflictOut {
    filename: RepoPath,
    reason: String,
}

#[derive(Serialize)]
struct MergeCheckOutput {
    #[serde(rename = "isConflicted")]
    is_conflicted: bool,
    conflicts: Vec<ConflictOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

impl MergeCheckOutput {
    fn clean() -> Self {
        Self {
            is_conflicted: false,
            conflicts: Vec::new(),
            message: None,
        }
    }

    fn conflicted(path: RepoPath) -> Self {
        Self {
            is_conflicted: true,
            conflicts: vec![ConflictOut {
                filename: path,
                reason: REPLAY_CONFLICT.to_string(),
            }],
            message: Some(CONFLICT_MESSAGE.to_string()),
        }
    }
}

pub(crate) fn resolve_by_name<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    owner: &OwnerDid,
    name: &RepoName,
) -> Result<HostedRepo, XrpcError> {
    let rkey = RepoRkey::new(name.as_str()).map_err(|_| repo_not_found())?;
    let owner = owner.clone();
    resolve_repo(state, &RepoArg::OwnerRkey { owner, rkey })
}

pub(crate) fn branch_tip(repo: &Repo, refname: &RefName) -> Result<Oid, XrpcError> {
    repo.find_ref(refname)?
        .ok_or_else(|| XrpcError::invalid_request("No such branch to merge into"))
}

pub(crate) async fn merge_check<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let input: MergeCheckInput = decode(&body)?;
    require_hosted(&state, input.repo.clone())?;
    let checked =
        crate::social::check_patch_merge(&state, &input.repo, &input.patch, input.branch).await?;
    Ok(check_response(match checked {
        crate::social::PatchMerge::Clean => MergeCheckOutput::clean(),
        crate::social::PatchMerge::Conflict { path } => MergeCheckOutput::conflicted(path),
    }))
}

fn check_response(output: MergeCheckOutput) -> Response {
    (StatusCode::OK, Json(output)).into_response()
}
