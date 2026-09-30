use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
#[cfg(test)]
use http::HeaderMap;
use http::StatusCode;
use serde::{Deserialize, Serialize};

use knot_git::{
    ApplyError, ApplyOutcome, Conflict, ParsedFile, PatchApplier, PatchParseError, Repo,
    StagedChange, is_format_patch, parse_mailbox_bounded, parse_patch_bounded,
};
#[cfg(test)]
use knot_git::{Identity, NewCommit, RefUpdate, Staging};
use knot_runtime::{Clock, HttpTransport};
#[cfg(test)]
use knot_types::UnixSeconds;
use knot_types::{
    AuthorName, BranchName, Email, Oid, OwnerDid, RefName, RepoDid, RepoName, RepoRkey,
};

use crate::body::Patch;
#[cfg(test)]
use crate::body::{CommitBody, CommitMessage};
use crate::error::XrpcError;
#[cfg(test)]
use crate::ok_empty;
use crate::query::RepoArg;
use crate::reads::{HostedRepo, open, repo_not_found, require_hosted, resolve_repo};
use crate::{XrpcState, decode, run_blocking};

pub(crate) const MERGE_CHECK_ROUTE: &str = "/xrpc/sh.tangled.repo.mergeCheck";
pub(crate) const CONFLICT_MESSAGE: &str = "patch can't be applied cleanly";

#[cfg(test)]
const MERGE_RETRIES: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committer {
    pub name: AuthorName,
    pub email: Email,
}

#[cfg(test)]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MergeInput {
    repo: RepoDid,
    patch: Patch,
    branch: BranchName,
    author_name: Option<AuthorName>,
    author_email: Option<Email>,
    commit_message: Option<CommitMessage>,
    commit_body: Option<CommitBody>,
}

#[derive(Deserialize)]
struct MergeCheckInput {
    repo: RepoDid,
    patch: Patch,
    branch: BranchName,
}

#[derive(Serialize)]
struct ConflictWire {
    filename: String,
    reason: String,
}

#[derive(Serialize)]
struct MergeCheckOutput {
    is_conflicted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    conflicts: Option<Vec<ConflictWire>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl MergeCheckOutput {
    fn clean() -> Self {
        Self {
            is_conflicted: false,
            conflicts: None,
            message: None,
            error: None,
        }
    }

    fn conflicted(conflicts: Vec<Conflict>) -> Self {
        Self {
            is_conflicted: true,
            conflicts: Some(
                conflicts
                    .into_iter()
                    .map(|conflict| ConflictWire {
                        filename: conflict.path,
                        reason: conflict.reason.as_str().to_string(),
                    })
                    .collect(),
            ),
            message: Some(CONFLICT_MESSAGE.to_string()),
            error: None,
        }
    }

    fn broken(error: String) -> Self {
        Self {
            is_conflicted: true,
            conflicts: None,
            message: None,
            error: Some(error),
        }
    }
}

#[cfg(test)]
struct CommitSpec {
    files: Vec<ParsedFile>,
    author: Option<MailAuthor>,
    message: String,
    change_id: Option<knot_git::CommitChangeId>,
}

#[cfg(test)]
struct MailAuthor {
    name: AuthorName,
    email: Email,
    date: String,
}

fn parse_patches(patch: &str, max_bytes: u64) -> Result<Vec<Vec<ParsedFile>>, PatchParseError> {
    if is_format_patch(patch) {
        Ok(parse_mailbox_bounded(patch, max_bytes)?
            .into_iter()
            .map(|mail| mail.files)
            .collect())
    } else {
        Ok(vec![parse_patch_bounded(patch, max_bytes)?])
    }
}

#[cfg(test)]
fn parse_specs(
    patch: &str,
    message: String,
    author: Option<MailAuthor>,
    max_bytes: u64,
) -> Result<Vec<CommitSpec>, PatchParseError> {
    match is_format_patch(patch) {
        true => Ok(parse_mailbox_bounded(patch, max_bytes)?
            .into_iter()
            .map(|mail| CommitSpec {
                message: mail.commit_message(),
                author: Some(MailAuthor {
                    name: mail.author_name,
                    email: mail.author_email,
                    date: mail.date,
                }),
                change_id: mail.change_id,
                files: mail.files,
            })
            .collect()),
        false => Ok(vec![CommitSpec {
            files: parse_patch_bounded(patch, max_bytes)?,
            author,
            message,
            change_id: None,
        }]),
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

#[cfg(test)]
fn mail_time(date: &str, now: UnixSeconds) -> (UnixSeconds, i32) {
    let trimmed = date.trim();
    chrono::DateTime::parse_from_rfc2822(trimmed)
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(trimmed))
        .map(|parsed| {
            (
                UnixSeconds::new(parsed.timestamp()),
                parsed.offset().local_minus_utc(),
            )
        })
        .unwrap_or((now, 0))
}

#[cfg(test)]
fn spec_identities(
    spec: &CommitSpec,
    fallback: &Identity,
    now: UnixSeconds,
) -> (Identity, Vec<(String, Vec<u8>)>) {
    let author = match &spec.author {
        Some(mail) => {
            let (time, offset_seconds) = mail_time(&mail.date, now);
            Identity {
                name: mail.name.clone(),
                email: mail.email.clone(),
                time,
                offset_seconds,
            }
        }
        None => fallback.clone(),
    };
    let extra_headers = spec
        .change_id
        .iter()
        .map(|change_id| {
            (
                "change-id".to_string(),
                change_id.as_str().as_bytes().to_vec(),
            )
        })
        .collect();
    (author, extra_headers)
}

enum StageStop {
    Conflict(Vec<Conflict>),
    Apply(ApplyError),
}

fn stage_all(
    repo: &Repo,
    tip: Oid,
    files: &[Vec<ParsedFile>],
) -> Result<Result<Vec<Vec<StagedChange>>, Vec<Conflict>>, ApplyError> {
    let mut applier = PatchApplier::new(repo, tip);
    let staged = files
        .iter()
        .try_fold(Vec::new(), |mut clean, files| match applier.step(files) {
            Ok(ApplyOutcome::Clean(staged)) => {
                clean.push(staged);
                Ok(clean)
            }
            Ok(ApplyOutcome::Conflicted(conflicts)) => Err(StageStop::Conflict(conflicts)),
            Err(error) => Err(StageStop::Apply(error)),
        });
    match staged {
        Ok(clean) => Ok(Ok(clean)),
        Err(StageStop::Conflict(conflicts)) => Ok(Err(conflicts)),
        Err(StageStop::Apply(error)) => Err(error),
    }
}

#[cfg(test)]
enum MergeAttempt {
    Done { old: Oid, new: Oid },
    Conflicted(Vec<Conflict>),
    Raced,
}

#[cfg(test)]
enum Merged {
    Done { old: Oid, new: Oid },
    Conflicted(Vec<Conflict>),
}

#[cfg(test)]
fn attempt_merge(
    repo: &Repo,
    refname: &RefName,
    specs: &[CommitSpec],
    committer: &Committer,
    now: UnixSeconds,
) -> Result<MergeAttempt, XrpcError> {
    if specs.iter().any(|spec| spec.message.trim().is_empty()) {
        return Err(XrpcError::invalid_request("Commit message is required"));
    }
    let tip = branch_tip(repo, refname)?;
    let files: Vec<Vec<ParsedFile>> = specs.iter().map(|spec| spec.files.clone()).collect();
    let staged = match stage_all(repo, tip, &files).map_err(XrpcError::from)? {
        Ok(staged) => staged,
        Err(conflicts) => return Ok(MergeAttempt::Conflicted(conflicts)),
    };
    let committer_identity = Identity {
        name: committer.name.clone(),
        email: committer.email.clone(),
        time: now,
        offset_seconds: 0,
    };
    let staging = Staging::new(repo).map_err(XrpcError::from)?;
    let work = staging.repo();
    let base_tree = work.find_commit(tip).map_err(XrpcError::from)?.tree;
    let new_tip = specs.iter().zip(staged).try_fold(
        (base_tree, tip),
        |(tree, parent), (spec, staged)| -> Result<(Oid, Oid), XrpcError> {
            let next_tree = work
                .write_staged_tree(tree, &staged)
                .map_err(XrpcError::from)?;
            let (author, extra_headers) = spec_identities(spec, &committer_identity, now);
            let commit = work
                .write_commit(&NewCommit {
                    tree: next_tree,
                    parents: vec![parent],
                    author,
                    committer: committer_identity.clone(),
                    message: spec.message.clone(),
                    extra_headers,
                })
                .map_err(XrpcError::from)?;
            Ok((next_tree, commit))
        },
    )?;
    match repo.find_ref(refname).map_err(XrpcError::from)? {
        Some(current) if current == tip => {}
        _ => return Ok(MergeAttempt::Raced),
    }
    staging.migrate_into(repo).map_err(XrpcError::from)?;
    match repo.update_ref(&RefUpdate::Update {
        name: refname.clone(),
        old: tip,
        new: new_tip.1,
    }) {
        Ok(()) => Ok(MergeAttempt::Done {
            old: tip,
            new: new_tip.1,
        }),
        Err(error) => match repo.find_ref(refname) {
            Ok(Some(current)) if current != tip => Ok(MergeAttempt::Raced),
            _ => Err(error.into()),
        },
    }
}

#[cfg(test)]
fn merge_with_retry(
    repo: &Repo,
    refname: &RefName,
    specs: &[CommitSpec],
    committer: &Committer,
    now: UnixSeconds,
    attempts: u32,
) -> Result<Merged, XrpcError> {
    match attempt_merge(repo, refname, specs, committer, now)? {
        MergeAttempt::Done { old, new } => Ok(Merged::Done { old, new }),
        MergeAttempt::Conflicted(conflicts) => Ok(Merged::Conflicted(conflicts)),
        MergeAttempt::Raced if attempts > 1 => {
            merge_with_retry(repo, refname, specs, committer, now, attempts - 1)
        }
        MergeAttempt::Raced => Err(XrpcError::conflict("branch moved during the merge, retry")),
    }
}

#[cfg(test)]
fn merge_conflict(conflicts: &[Conflict]) -> XrpcError {
    let detail = conflicts
        .first()
        .map(|conflict| {
            format!(
                "{CONFLICT_MESSAGE}: {} {}",
                conflict.path,
                conflict.reason.as_str()
            )
        })
        .unwrap_or_else(|| CONFLICT_MESSAGE.to_string());
    XrpcError::named(
        StatusCode::CONFLICT,
        "MergeConflict",
        format!("Merge failed due to conflicts: {detail}"),
    )
}

#[cfg(test)]
pub(crate) async fn merge<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    let input: MergeInput = decode(&body)?;
    let repo_did = require_hosted(&state, input.repo.clone())?;
    crate::authorize_push(
        &state,
        &actor,
        &repo_did,
        "Only repository owner or a collaborator may merge",
    )
    .await?;
    let refname = input.branch.head_ref();
    let committer = state.committer.clone();
    let now = state.now();
    let layout = state.layout.clone();
    let max_patch_bytes = state.byte_limits.patch_decompressed.get();
    let event_repo = repo_did.clone();
    let event_ref = refname.clone();

    let outcome = run_blocking(move || {
        let specs = parse_specs(
            input.patch.as_str(),
            unified_message(&input),
            unified_author(&input),
            max_patch_bytes,
        )
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
        let repo = open(&layout, &repo_did)?;
        merge_with_retry(&repo, &refname, &specs, &committer, now, MERGE_RETRIES)
    })
    .await?;

    match outcome {
        Merged::Conflicted(conflicts) => Err(merge_conflict(&conflicts)),
        Merged::Done { old, new } => {
            let repo_label = event_repo.as_str().to_string();
            if let Err(error) = crate::refrecords::seal_ref_move(
                &state,
                event_repo.into_did(),
                event_ref,
                Some(old),
                new,
                actor,
            )
            .await
            {
                tracing::warn!(repo = %repo_label, %error, "Post-receive after merge failed");
            }
            Ok(ok_empty())
        }
    }
}

#[cfg(test)]
fn unified_message(input: &MergeInput) -> String {
    let message = input
        .commit_message
        .as_ref()
        .map(|message| message.as_str().to_string())
        .unwrap_or_default();
    match input
        .commit_body
        .as_ref()
        .map(|body| body.as_str())
        .filter(|body| !body.is_empty())
    {
        Some(body) => format!("{message}\n\n{body}"),
        None => message,
    }
}

#[cfg(test)]
fn unified_author(input: &MergeInput) -> Option<MailAuthor> {
    match (input.author_name.as_ref(), input.author_email.as_ref()) {
        (Some(name), Some(email)) if !name.as_str().is_empty() && !email.as_str().is_empty() => {
            Some(MailAuthor {
                name: name.clone(),
                email: email.clone(),
                date: String::new(),
            })
        }
        _ => None,
    }
}

pub(crate) async fn merge_check<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let input: MergeCheckInput = decode(&body)?;
    let repo_did = require_hosted(&state, input.repo)?;
    let refname = input.branch.head_ref();
    let layout = state.layout.clone();
    let max_patch_bytes = state.byte_limits.patch_decompressed.get();

    let output = run_blocking(move || {
        let files = match parse_patches(input.patch.as_str(), max_patch_bytes) {
            Ok(files) => files,
            Err(error) => return Ok(MergeCheckOutput::broken(error.to_string())),
        };
        let repo = open(&layout, &repo_did)?;
        let tip = branch_tip(&repo, &refname)?;
        match stage_all(&repo, tip, &files) {
            Ok(Ok(_)) => Ok(MergeCheckOutput::clean()),
            Ok(Err(conflicts)) => Ok(MergeCheckOutput::conflicted(conflicts)),
            Err(ApplyError::TooLarge) => {
                Ok(MergeCheckOutput::broken(ApplyError::TooLarge.to_string()))
            }
            Err(ApplyError::Git(error)) => Err(error.into()),
        }
    })
    .await?;

    Ok(check_response(output))
}

fn check_response(output: MergeCheckOutput) -> Response {
    (StatusCode::OK, Json(output)).into_response()
}
