use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Query, Request, State};
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};
use sha2::{Digest, Sha256};
use tokio::time::timeout;
use tower::ServiceExt;
use tower_http::services::ServeFile;

use knot_acl::{ReadGrant, Repos, Viewer};
use knot_git::{
    ArchiveFormat, BinaryBudget, BinaryDiff, BranchInfo, BranchTip, Commit, CommitOid, EntryKind,
    FilePatch, GitError, Identity, LineOp, LogLimit, LogSkip, ObjectStore, ObjectType, PatchBody,
    PatchStatus, ReadLimit, RefClass, Repo, SizedEntry, TagInfo,
};
use knot_index::Resolved;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{
    AuthorName, BranchName, Email, Oid, RefName, RepoDid, RepoPath, TagName, UnixSeconds,
    Visibility,
};

use crate::error::XrpcError;
use crate::out::{fold_subject, rfc3339};
use crate::query::{
    BranchArg, Limit, Offset, RepoArg, Revspec, TagArg, Total, TreePath, ValidatedQuery,
    next_cursor,
};
use crate::{Method, ResponseLimit, XrpcState, run_blocking};

pub(crate) const TREE_ROUTE: &str = "/xrpc/org.tangled.git.getTree";
pub(crate) const LOG_ROUTE: &str = "/xrpc/org.tangled.git.listCommits";
pub(crate) const BRANCHES_ROUTE: &str = "/xrpc/org.tangled.git.listBranches";
pub(crate) const BRANCH_ROUTE: &str = "/xrpc/org.tangled.git.getBranch";
pub(crate) const TAGS_ROUTE: &str = "/xrpc/org.tangled.git.listTags";
pub(crate) const TAG_ROUTE: &str = "/xrpc/org.tangled.git.getTag";
pub(crate) const BLOB_ROUTE: &str = "/xrpc/org.tangled.git.getBlob";
pub(crate) const ENTRY_ROUTE: &str = "/xrpc/org.tangled.git.getEntry";
pub(crate) const BLAME_ROUTE: &str = "/xrpc/org.tangled.git.getBlame";
pub(crate) const DIFF_ROUTE: &str = "/xrpc/org.tangled.git.getDiff";
pub(crate) const ARCHIVE_ROUTE: &str = "/xrpc/org.tangled.git.getArchive";
pub(crate) const LANGUAGES_ROUTE: &str = "/xrpc/org.tangled.git.listLanguages";
pub(crate) const LIST_REFS_ROUTE: &str = "/xrpc/org.tangled.git.listRefs";

const DEFAULT_PAGE: usize = 50;
const MAX_PAGE: usize = 100;
const LIST_REFS_DEFAULT: usize = 100;
const LIST_REFS_MAX: usize = 1000;
const MAX_BLOB_BYTES: u64 = 25 * 1024 * 1024;
const MAX_BLAME_OBJECT_BYTES: u64 = 1024 * 1024;
const MAX_BLAME_RUNS: usize = 50_000;
const BLAME_TIMEOUT: Duration = Duration::from_secs(5);
const RAW_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

pub(crate) fn repo_not_found() -> XrpcError {
    XrpcError::named(
        StatusCode::NOT_FOUND,
        XrpcError::REPO_NOT_FOUND,
        "repository not found on this knot",
    )
}

fn ref_not_found() -> XrpcError {
    XrpcError::named(
        StatusCode::NOT_FOUND,
        "RefNotFound",
        "git reference not found",
    )
}

fn blob_too_large() -> XrpcError {
    XrpcError::named(
        StatusCode::PAYLOAD_TOO_LARGE,
        "BlobTooLarge",
        "file is too large to serve",
    )
}

fn blame_runs_too_large(runs: usize) -> bool {
    runs > MAX_BLAME_RUNS
}

fn blame_too_large() -> XrpcError {
    XrpcError::named(
        StatusCode::PAYLOAD_TOO_LARGE,
        "BlameTooLarge",
        "blame exceeds resource limits",
    )
}

fn blame_timeout() -> XrpcError {
    XrpcError::named(
        StatusCode::SERVICE_UNAVAILABLE,
        "BlameTimeout",
        "blame exceeded its computation time budget",
    )
}

fn names_reserved(refspec: &str) -> bool {
    match RefClass::of_revspec(refspec) {
        RefClass::Cob | RefClass::Checkpoint | RefClass::Atproto | RefClass::Tngl => true,
        RefClass::Public | RefClass::Hidden => false,
    }
}

pub(crate) fn warming_for(projection: &str) -> XrpcError {
    XrpcError::warming(format!(
        "{projection} projection is still warming, please retry shortly"
    ))
}

pub(crate) fn warming() -> XrpcError {
    warming_for("registry")
}

pub(crate) fn require_hosted<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: RepoDid,
    viewer: &Viewer,
) -> Result<ReadGrant, XrpcError> {
    match knot_acl::read_grant(&state.index, repo, viewer) {
        Resolved::Ready(Some(grant)) => Ok(grant),
        Resolved::Ready(None) => Err(repo_not_found()),
        Resolved::Warming => Err(warming()),
    }
}

pub(crate) async fn require_readable<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    headers: &HeaderMap,
    method: &Method,
    repo: RepoDid,
) -> Result<ReadGrant, XrpcError> {
    let viewer = state.reader(headers, method, &repo).await?;
    require_hosted(state, repo, &viewer)
}

pub(crate) fn resolve_repo<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoArg,
    viewer: &Viewer,
) -> Result<ReadGrant, XrpcError> {
    match repo {
        RepoArg::Did(did) => require_hosted(state, did.clone(), viewer),
        RepoArg::OwnerRkey { owner, rkey } => match state.index.resolve_repo(owner, rkey) {
            Resolved::Ready(Some(did)) => require_hosted(state, did, viewer),
            Resolved::Ready(None) => Err(repo_not_found()),
            Resolved::Warming => Err(warming()),
        },
    }
}

pub(crate) fn open(repos: &Repos, grant: &ReadGrant) -> Result<Repo, XrpcError> {
    repos
        .open(grant)
        .map_err(|error| XrpcError::internal(format!("cannot open repository: {error}")))
}

fn commit_for(repo: &Repo, refspec: &Revspec) -> Result<CommitOid, XrpcError> {
    let refspec = refspec.as_str();
    if names_reserved(refspec) {
        return Err(ref_not_found());
    }
    let oid = match refspec.is_empty() {
        true => repo.head().map(|head| head.target),
        false => repo.resolve_revision(refspec),
    }
    .ok_or_else(ref_not_found)?;
    let commit = repo.peel_to_commit(oid).map_err(|_| ref_not_found())?;
    match repo.reachable_from_public(commit) {
        Ok(true) => Ok(commit),
        Ok(false) => Err(ref_not_found()),
        Err(error) => Err(error.into()),
    }
}

struct LimitWriter {
    buf: Vec<u8>,
    limit: usize,
}

impl std::io::Write for LimitWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.buf.len() + data.len() > self.limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "response exceeds configured maximum size",
            ));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(crate) fn json(value: impl Serialize, limit: ResponseLimit) -> Result<Response, XrpcError> {
    let mut writer = LimitWriter {
        buf: Vec::new(),
        limit: limit.get(),
    };
    match serde_json::to_writer(&mut writer, &value) {
        Ok(()) => Ok((
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            writer.buf,
        )
            .into_response()),
        Err(error) if error.is_io() => Err(XrpcError::request_too_large(
            "response exceeds configured maximum size",
        )),
        Err(error) => Err(XrpcError::internal(format!(
            "failed to serialize response: {error}"
        ))),
    }
}

#[derive(Serialize)]
struct SignatureOut {
    name: AuthorName,
    email: Email,
    when: String,
}

impl SignatureOut {
    fn of(identity: &Identity) -> Self {
        Self {
            name: identity.name.clone(),
            email: identity.email.clone(),
            when: rfc3339(identity.time, identity.offset_seconds),
        }
    }

    fn zero() -> Self {
        Self {
            name: AuthorName::new(""),
            email: Email::new(""),
            when: rfc3339(UnixSeconds::new(0), 0),
        }
    }
}

// org.tangled.git.defs#commit
#[derive(Serialize)]
struct CommitOut {
    hash: Oid,
    author: SignatureOut,
    committer: SignatureOut,
    message: String,
    tree: Oid,
}

impl CommitOut {
    fn of(commit: &Commit) -> Self {
        Self {
            hash: commit.id.oid(),
            author: SignatureOut::of(&commit.author),
            committer: SignatureOut::of(&commit.committer),
            message: commit.message.clone(),
            tree: commit.tree.oid(),
        }
    }
}

fn commit_out_of(repo: &Repo, id: CommitOid) -> Option<CommitOut> {
    repo.find_commit(id)
        .ok()
        .map(|commit| CommitOut::of(&commit))
}

#[derive(Deserialize)]
pub(crate) struct TreeParams {
    repo: RepoDid,
    #[serde(rename = "ref", default)]
    refspec: Revspec,
    #[serde(default)]
    path: TreePath,
}

#[derive(Serialize)]
struct TreeEntryOut {
    name: String,
    mode: String,
    size: i64,
    #[serde(rename = "lastCommit", skip_serializing_if = "Option::is_none")]
    last_commit: Option<CommitOut>,
}

#[derive(Serialize)]
struct TreeOut {
    entries: Vec<TreeEntryOut>,
    #[serde(rename = "lastCommit", skip_serializing_if = "Option::is_none")]
    last_commit: Option<CommitOut>,
}

pub(crate) async fn repo_tree<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<TreeParams>,
) -> Result<Response, XrpcError> {
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    let repos = state.repos.clone();
    let limit = state.byte_limits.response;
    let tree_deadline = state.budgets.tree_last_commit.get().deadline();
    run_blocking(move || {
        let repo = open(&repos, &grant)?;
        let commit = commit_for(&repo, &params.refspec)?;
        let path_not_found = || {
            XrpcError::named(
                StatusCode::NOT_FOUND,
                "PathNotFound",
                "path not found in repository tree",
            )
        };
        let dir = params.path.dir().ok_or_else(path_not_found)?;
        let entries = repo
            .tree_entries_at(commit, dir)?
            .ok_or_else(path_not_found)?;
        let names: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
        let attributed = repo
            .last_commits(commit, dir, &names, tree_deadline)
            .unwrap_or_default();
        let mut decoded: HashMap<CommitOid, Option<Commit>> = HashMap::new();
        let mut commit_at = |repo: &Repo, id: CommitOid| -> Option<CommitOut> {
            decoded
                .entry(id)
                .or_insert_with(|| repo.find_commit(id).ok())
                .as_ref()
                .map(CommitOut::of)
        };
        let files: Vec<TreeEntryOut> = entries
            .iter()
            .map(|entry| TreeEntryOut {
                name: entry.name.clone(),
                mode: entry.kind.mode_octal().to_string(),
                size: entry.size as i64,
                last_commit: attributed
                    .get(&entry.name)
                    .and_then(|last| commit_at(&repo, last.id)),
            })
            .collect();
        let newest = attributed.values().max_by_key(|last| (last.time, last.id));
        let last_commit = newest.and_then(|last| commit_at(&repo, last.id));
        json(
            TreeOut {
                entries: files,
                last_commit,
            },
            limit,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct LogParams {
    repo: RepoDid,
    #[serde(rename = "ref", default)]
    refspec: Revspec,
    #[serde(default)]
    path: TreePath,
    #[serde(default)]
    limit: Limit<DEFAULT_PAGE, MAX_PAGE>,
    #[serde(default)]
    cursor: CommitCursor,
}

// the listCommits cursor is the commit id of the last commit of the
// previous page, so pages resume right after it instead of counting
// offsets that drift while history moves
#[derive(Default)]
struct CommitCursor(Option<Oid>);

impl<'de> Deserialize<'de> for CommitCursor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)? {
            raw if raw.is_empty() => Ok(Self(None)),
            raw => Oid::from_hex(&raw)
                .map(Some)
                .map(Self)
                .map_err(|_| de::Error::custom("cursor must be a commit id of this repository")),
        }
    }
}

#[derive(Serialize)]
struct LogOut {
    commits: Vec<CommitOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<Oid>,
}

// does this commit change anything under `path` (a file or a directory)?
// merge commits compare against their first parent only, which matches
// how single-commit patches get rendered
fn commit_touches(repo: &Repo, commit: &Commit, path: &TreePath) -> Result<bool, XrpcError> {
    let path = match path {
        TreePath::Root => return Ok(true),
        TreePath::Outside(_) => return Ok(false),
        TreePath::At(path) => path,
    };
    let patches = repo.commit_patches(
        knot_git::PatchRange {
            base: commit.parents.first().copied(),
            head: commit.id,
        },
        &mut BinaryBudget::Omit,
    )?;
    Ok(patches.iter().any(|patch| {
        patch.path.as_str() == path.as_str()
            || patch
                .path
                .as_str()
                .strip_prefix(path.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    }))
}

pub(crate) async fn repo_log<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<LogParams>,
) -> Result<Response, XrpcError> {
    if params.refspec.as_str().is_empty() {
        return Err(XrpcError::invalid_request("missing ref parameter"));
    }
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    let limit = params.limit.get();
    let repos = state.repos.clone();
    let response_limit = state.byte_limits.response;
    run_blocking(move || {
        let repo = open(&repos, &grant)?;
        let start = commit_for(&repo, &params.refspec)?;
        // one candidate beyond the page tells whether a cursor is due
        let candidates: Vec<Commit> = match params.cursor.0 {
            None => repo.log_window_bounded(
                start,
                LogSkip::new(0),
                LogLimit::new(limit.saturating_add(1)),
            )?,
            Some(cursor) => {
                let resume = repo.peel_to_commit(cursor).map_err(|_| {
                    XrpcError::invalid_request("cursor must be a commit id of this repository")
                })?;
                repo.log_past_bounded(start, resume, LogLimit::new(limit.saturating_add(1)))?
                    .ok_or_else(|| {
                        XrpcError::invalid_request(
                            "cursor must sit in the ref's history, not beside it",
                        )
                    })?
            }
        };
        let mut commits: Vec<CommitOut> = Vec::new();
        for commit in candidates.iter().take(limit) {
            if commit_touches(&repo, commit, &params.path)? {
                commits.push(CommitOut::of(commit));
            }
        }
        let cursor = (candidates.len() > limit)
            .then(|| {
                commits
                    .last()
                    .map(|last| last.hash)
                    .or_else(|| candidates.get(limit - 1).map(|commit| commit.id.oid()))
            })
            .flatten();
        json(LogOut { commits, cursor }, response_limit)
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct BranchesParams {
    repo: RepoDid,
    #[serde(default)]
    limit: Limit<DEFAULT_PAGE, MAX_PAGE>,
    #[serde(default)]
    cursor: Offset,
}

#[derive(Serialize)]
struct BranchInfoOut {
    name: BranchName,
    oid: Oid,
    message: String,
    author: SignatureOut,
    committer: SignatureOut,
}

impl BranchInfoOut {
    fn of(branch: &BranchInfo) -> Self {
        match &branch.tip {
            BranchTip::Commit(commit) => Self {
                name: branch.name.clone(),
                oid: commit.id.oid(),
                message: commit.message.clone(),
                author: SignatureOut::of(&commit.author),
                committer: SignatureOut::of(&commit.committer),
            },
            // a ref pointing past a commit has no identities to cite,
            // and listing it at all is already a courtesy
            BranchTip::Opaque { id, message, .. } => Self {
                name: branch.name.clone(),
                oid: *id,
                message: message.trim_end().to_owned(),
                author: SignatureOut::zero(),
                committer: SignatureOut::zero(),
            },
        }
    }
}

#[derive(Serialize)]
struct BranchesOut {
    branches: Vec<BranchInfoOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<crate::query::Cursor>,
    total: usize,
    #[serde(rename = "defaultBranch", skip_serializing_if = "Option::is_none")]
    default_branch: Option<BranchName>,
}

pub(crate) async fn repo_branches<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<BranchesParams>,
) -> Result<Response, XrpcError> {
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    let offset = params.cursor;
    let limit = params.limit;
    let repos = state.repos.clone();
    let response_limit = state.byte_limits.response;
    run_blocking(move || {
        let repo = open(&repos, &grant)?;
        let mut branches = repo.branch_list()?;
        branches.sort_by(|a, b| {
            b.tip
                .created_at()
                .cmp(&a.tip.created_at())
                .then_with(|| a.name.cmp(&b.name))
        });
        let total = branches.len();
        let default = repo.default_branch().ok();
        let window: Vec<BranchInfoOut> = branches
            .iter()
            .skip(offset.get())
            .take(limit.get())
            .map(BranchInfoOut::of)
            .collect();
        json(
            BranchesOut {
                branches: window,
                cursor: next_cursor(offset, limit, Total::new(total)),
                total,
                default_branch: default,
            },
            response_limit,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct BranchParams {
    repo: RepoDid,
    #[serde(default)]
    name: BranchArg,
}

#[derive(Serialize)]
struct BranchOut {
    name: BranchName,
    hash: Oid,
    message: String,
    author: SignatureOut,
    #[serde(rename = "totalCommits")]
    total_commits: usize,
}

pub(crate) async fn repo_branch<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<BranchParams>,
) -> Result<Response, XrpcError> {
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    let Some(name) = params.name.get().cloned() else {
        return Err(XrpcError::invalid_request("missing name parameter"));
    };
    let repos = state.repos.clone();
    let limit = state.byte_limits.response;
    run_blocking(move || {
        let repo = open(&repos, &grant)?;
        let branch_not_found =
            || XrpcError::named(StatusCode::NOT_FOUND, "BranchNotFound", "branch not found");
        let target = repo
            .find_ref(&name.head_ref())
            .ok()
            .flatten()
            .ok_or_else(branch_not_found)?;
        let tip = repo
            .peel_to_commit(target)
            .map_err(|_| branch_not_found())?;
        let commit = repo.find_commit(tip).map_err(|_| branch_not_found())?;
        // a zero-width window still walks the graph once and returns
        // the full count, without decoding a single commit
        let (_, total_commits) = repo.log_window(tip, LogSkip::new(0), LogLimit::new(0))?;
        json(
            BranchOut {
                name,
                hash: target,
                message: commit.message.clone(),
                author: SignatureOut::of(&commit.author),
                total_commits,
            },
            limit,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct TagsParams {
    repo: RepoDid,
    #[serde(default)]
    limit: Limit<DEFAULT_PAGE, MAX_PAGE>,
    #[serde(default)]
    cursor: Offset,
}

// org.tangled.git.listTags#annotation
#[derive(Serialize)]
struct AnnotationOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    tagger: Option<SignatureOut>,
    message: String,
}

#[derive(Serialize)]
struct TagInfoOut {
    name: TagName,
    oid: Oid,
    message: String,
    author: SignatureOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    annotation: Option<AnnotationOut>,
}

impl TagInfoOut {
    fn of(repo: &Repo, info: &TagInfo) -> Result<Self, XrpcError> {
        let annotation = info.annotated.as_ref().map(|annotated| AnnotationOut {
            tagger: annotated.tagger.as_ref().map(SignatureOut::of),
            message: info.message.trim_end().to_owned(),
        });
        // the lexicon's oid and message are the peeled commit's; only
        // a tag pointing somewhere stranger falls back to the ref itself
        let target = match &info.annotated {
            Some(annotated) => annotated.target,
            None => info.id,
        };
        let (oid, message, author) = match repo
            .peel_to_commit(target)
            .ok()
            .and_then(|oid| repo.find_commit(oid).ok())
        {
            Some(commit) => (
                commit.id.oid(),
                commit.message,
                SignatureOut::of(&commit.author),
            ),
            None => (info.id, info.message.clone(), SignatureOut::zero()),
        };
        Ok(Self {
            name: info.name.clone(),
            oid,
            message,
            author,
            annotation,
        })
    }
}

#[derive(Serialize)]
struct TagsOut {
    tags: Vec<TagInfoOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<crate::query::Cursor>,
    total: usize,
}

pub(crate) async fn repo_tags<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<TagsParams>,
) -> Result<Response, XrpcError> {
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    let offset = params.cursor;
    let limit = params.limit;
    let repos = state.repos.clone();
    let response_limit = state.byte_limits.response;
    run_blocking(move || {
        let repo = open(&repos, &grant)?;
        let mut tags = repo.tag_list()?;
        tags.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.name.cmp(&b.name))
        });
        let total = tags.len();
        let window: Vec<TagInfoOut> = tags
            .iter()
            .skip(offset.get())
            .take(limit.get())
            .map(|info| TagInfoOut::of(&repo, info))
            .collect::<Result<Vec<_>, _>>()?;
        json(
            TagsOut {
                tags: window,
                cursor: next_cursor(offset, limit, Total::new(total)),
                total,
            },
            response_limit,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct TagParams {
    repo: RepoDid,
    #[serde(default)]
    tag: TagArg,
}

pub(crate) async fn repo_tag<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<TagParams>,
) -> Result<Response, XrpcError> {
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    let Some(name) = params.tag.get().cloned() else {
        return Err(XrpcError::invalid_request("missing tag parameter"));
    };
    let repos = state.repos.clone();
    let limit = state.byte_limits.response;
    run_blocking(move || {
        let repo = open(&repos, &grant)?;
        let info = repo
            .tag_list()?
            .into_iter()
            .find(|tag| tag.name == name)
            .ok_or_else(ref_not_found)?;
        json(TagInfoOut::of(&repo, &info)?, limit)
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct BlobParams {
    repo: RepoDid,
    #[serde(rename = "ref", default)]
    refspec: Revspec,
    #[serde(default)]
    path: TreePath,
}

pub(crate) fn etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|candidate| {
            candidate == "*" || candidate.strip_prefix("W/").unwrap_or(candidate) == etag
        })
}

fn quoted_etag(digest: &[u8]) -> String {
    format!("\"{}\"", knot_types::lowercase_hex(digest))
}

fn file_cache_control(index: &knot_index::Index, grant: &ReadGrant) -> &'static str {
    match index.visibility_of(grant.repo()) {
        Resolved::Ready(Some(Visibility::Public)) => "no-cache",
        _ => "no-store",
    }
}

// the lexicon pins this query to raw bytes, so every blob rides
// application/octet-stream behind nosniff and a sandbox, whatever
// the content sniffs as
fn serve_blob(headers: &HeaderMap, contents: Vec<u8>, cache: &str) -> Response {
    let etag = quoted_etag(&Sha256::digest(&contents));
    if etag_matches(headers, &etag) {
        let mut response = StatusCode::NOT_MODIFIED.into_response();
        if cache == "no-store" {
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        }
        return response;
    }
    (
        StatusCode::OK,
        [
            (header::ETAG, etag),
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (header::CACHE_CONTROL, cache.to_owned()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CONTENT_SECURITY_POLICY, RAW_CSP.to_string()),
        ],
        contents,
    )
        .into_response()
}

pub(crate) async fn repo_blob<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<BlobParams>,
    headers: HeaderMap,
) -> Result<Response, XrpcError> {
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    if params.path.as_str().is_empty() {
        return Err(XrpcError::invalid_request("missing path parameter"));
    }
    let cache = file_cache_control(&state.index, &grant);
    let repos = state.repos.clone();
    run_blocking(move || {
        let repo = open(&repos, &grant)?;
        let commit = commit_for(&repo, &params.refspec)?;
        let store = repo.object_store();
        let file_not_found = || {
            XrpcError::named(
                StatusCode::NOT_FOUND,
                "FileNotFound",
                "file not found at specified path",
            )
        };
        let file_path = params.path.file().ok_or_else(file_not_found)?;
        let entry = repo
            .entry_at(commit, file_path)?
            .filter(|entry| {
                matches!(
                    entry.kind,
                    EntryKind::Blob | EntryKind::BlobExecutable | EntryKind::Link
                )
            })
            .ok_or_else(file_not_found)?;
        let size = blob_size(&store, &entry.oid).ok_or_else(file_not_found)?;
        if size > MAX_BLOB_BYTES {
            return Err(blob_too_large());
        }
        let contents = store
            .read(&entry.oid, ReadLimit::ENTIRE)
            .ok()
            .flatten()
            .ok_or_else(file_not_found)?;
        Ok(serve_blob(&headers, contents, cache))
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct EntryParams {
    repo: RepoDid,
    #[serde(rename = "ref", default)]
    refspec: Revspec,
    #[serde(default)]
    path: TreePath,
}

// org.tangled.git.defs#submodule
#[derive(Serialize)]
struct SubmoduleOut {
    name: String,
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    branch: Option<BranchName>,
}

#[derive(Serialize)]
struct EntryOut {
    name: String,
    mode: String,
    oid: Oid,
    size: i64,
    #[serde(rename = "lastCommit", skip_serializing_if = "Option::is_none")]
    last_commit: Option<CommitOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    submodule: Option<SubmoduleOut>,
}

fn entry_not_found() -> XrpcError {
    XrpcError::named(
        StatusCode::NOT_FOUND,
        "EntryNotFound",
        "entry not found at specified path",
    )
}

pub(crate) async fn repo_entry<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<EntryParams>,
) -> Result<Response, XrpcError> {
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    if params.path.as_str().is_empty() {
        return Err(XrpcError::invalid_request("missing path parameter"));
    }
    let repos = state.repos.clone();
    let limit = state.byte_limits.response;
    let entry_deadline = state.budgets.blob_last_commit.get().deadline();
    run_blocking(move || {
        let repo = open(&repos, &grant)?;
        let commit = commit_for(&repo, &params.refspec)?;
        let file_path = params.path.file().ok_or_else(entry_not_found)?;
        let dir = file_path.parent();
        let name = file_path.file_name().to_string();
        let submodule = repo
            .submodules(commit)
            .unwrap_or_default()
            .into_iter()
            .find(|submodule| submodule.path.as_str() == file_path.as_str());
        let (entry, submodule_out) = match submodule {
            Some(submodule) => {
                let entry = repo
                    .entry_at(commit, file_path)?
                    .filter(|entry| entry.kind == EntryKind::Commit)
                    .ok_or_else(entry_not_found)?;
                (
                    SizedEntry {
                        name: name.clone(),
                        oid: entry.oid,
                        kind: EntryKind::Commit,
                        size: 0,
                    },
                    Some(SubmoduleOut {
                        name: submodule.name,
                        url: submodule.url.to_string(),
                        branch: submodule.branch,
                    }),
                )
            }
            None => {
                let entries = repo
                    .tree_entries_at(commit, dir.as_ref())?
                    .ok_or_else(entry_not_found)?;
                let entry = entries
                    .into_iter()
                    .find(|entry| entry.name == name)
                    .ok_or_else(entry_not_found)?;
                (entry, None)
            }
        };
        let last_commit = repo
            .last_commits(
                commit,
                dir.as_ref(),
                std::slice::from_ref(&name),
                entry_deadline,
            )
            .ok()
            .and_then(|attributed| attributed.get(&name).cloned())
            .and_then(|last| commit_out_of(&repo, last.id));
        json(
            EntryOut {
                name: entry.name.clone(),
                mode: entry.kind.mode_octal().to_string(),
                oid: entry.oid,
                size: entry.size as i64,
                last_commit,
                submodule: submodule_out,
            },
            limit,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct BlameParams {
    repo: RepoDid,
    #[serde(rename = "ref", default)]
    refspec: Revspec,
    #[serde(default)]
    path: TreePath,
}

#[derive(Serialize)]
struct BlameAuthorOut {
    name: AuthorName,
    email: Email,
}

#[derive(Serialize)]
struct BlameCommitOut {
    sha: Oid,
    subject: String,
    #[serde(rename = "authoredAt")]
    authored_at: String,
    author: BlameAuthorOut,
}

#[derive(Serialize)]
struct BlameRunOut {
    start: u32,
    count: u32,
    commit: Oid,
}

#[derive(Serialize)]
struct BlameOut {
    commit: Oid,
    commits: Vec<BlameCommitOut>,
    runs: Vec<BlameRunOut>,
}

pub(crate) async fn repo_blame<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<BlameParams>,
) -> Result<Response, XrpcError> {
    if params.refspec.as_str().is_empty() {
        return Err(XrpcError::invalid_request("missing ref parameter"));
    }
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    if params.path.as_str().is_empty() {
        return Err(XrpcError::invalid_request("missing path parameter"));
    }
    let repos = state.repos.clone();
    let limit = state.byte_limits.response;
    let blame_slots = state.slots.blame.clone();
    let deadline = Instant::now() + BLAME_TIMEOUT;
    let task = async move {
        let permit = blame_slots.acquire().await;
        run_blocking(move || {
            let _permit = permit;
            let file_not_found = || {
                XrpcError::named(
                    StatusCode::NOT_FOUND,
                    "FileNotFound",
                    "file not found at specified path",
                )
            };
            let repo = open(&repos, &grant)?;
            let target = commit_for(&repo, &params.refspec)?;
            let path = params.path.file().ok_or_else(file_not_found)?;
            let entry = repo
                .entry_at(target, path)?
                .filter(|entry| {
                    matches!(
                        entry.kind,
                        EntryKind::Blob | EntryKind::BlobExecutable | EntryKind::Link
                    )
                })
                .ok_or_else(file_not_found)?;
            let blame_size =
                blob_size(&repo.object_store(), &entry.oid).ok_or_else(file_not_found)?;
            if blame_size > MAX_BLAME_OBJECT_BYTES {
                return Err(blame_too_large());
            }

            let hunks =
                match repo.blame_file_bounded(target.oid(), path, MAX_BLAME_OBJECT_BYTES, deadline)
                {
                    Ok(hunks) => hunks,
                    Err(GitError::BlameObjectTooLarge { .. }) => return Err(blame_too_large()),
                    Err(GitError::BlameTimedOut) => return Err(blame_timeout()),
                    Err(error) => return Err(error.into()),
                };
            if blame_runs_too_large(hunks.len()) {
                return Err(blame_too_large());
            }
            let commits = hunks
                .iter()
                .map(|hunk| hunk.commit)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .map(|id| -> Result<BlameCommitOut, XrpcError> {
                    if Instant::now() >= deadline {
                        return Err(blame_timeout());
                    }
                    let found = repo.peel_to_commit(id).map_err(XrpcError::from)?;
                    let commit = repo.find_commit(found)?;
                    Ok(BlameCommitOut {
                        sha: commit.id.oid(),
                        subject: fold_subject(&commit.message),
                        authored_at: rfc3339(commit.author.time, commit.author.offset_seconds),
                        author: BlameAuthorOut {
                            name: commit.author.name,
                            email: commit.author.email,
                        },
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let runs = hunks
                .into_iter()
                .map(|hunk| BlameRunOut {
                    start: hunk.start,
                    count: hunk.lines,
                    commit: hunk.commit,
                })
                .collect();
            json(
                BlameOut {
                    commit: target.oid(),
                    commits,
                    runs,
                },
                limit,
            )
        })
        .await
    };
    timeout(BLAME_TIMEOUT, task)
        .await
        .map_err(|_| blame_timeout())?
}

#[derive(Deserialize)]
pub(crate) struct DiffParams {
    repo: RepoDid,
    #[serde(default)]
    base: Revspec,
    #[serde(default)]
    head: Revspec,
    #[serde(default)]
    paths: PathsArg,
}

// the query extractor's urlencoded deserializer can't surface repeated
// keys as a sequence, so the lexicon's `paths` array rides one
// comma-separated parameter
#[derive(Default)]
struct PathsArg(Vec<String>);

impl<'de> Deserialize<'de> for PathsArg {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(Self(
            raw.split(',')
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(str::to_string)
                .collect(),
        ))
    }
}

// org.tangled.git.defs#diffSrc
#[derive(Serialize)]
struct DiffSrcOut {
    #[serde(serialize_with = "serialize_diff_path")]
    path: Option<RepoPath>,
    oid: Oid,
    size: i64,
    #[serde(rename = "isBinary")]
    is_binary: bool,
    #[serde(rename = "isSubmodule")]
    is_submodule: bool,
}

fn serialize_diff_path<S: Serializer>(
    path: &Option<RepoPath>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(path.as_ref().map(RepoPath::as_str).unwrap_or(""))
}

fn blob_size(store: &dyn ObjectStore, oid: &Oid) -> Option<u64> {
    match store.header(oid) {
        Ok(Some((ObjectType::Blob, size))) => Some(size),
        Ok(_) => None,
        Err(error) => {
            tracing::warn!(
                %oid,
                %error,
                "couldn't read blob header, marking as missing"
            );
            None
        }
    }
}

fn diff_src(
    store: &dyn ObjectStore,
    path: Option<&RepoPath>,
    oid: Oid,
    kind: Option<EntryKind>,
    is_binary: bool,
) -> DiffSrcOut {
    DiffSrcOut {
        path: path.cloned(),
        oid,
        size: kind
            .filter(|kind| {
                matches!(
                    kind,
                    EntryKind::Blob | EntryKind::BlobExecutable | EntryKind::Link
                )
            })
            .and_then(|_| blob_size(store, &oid))
            .map(|size| i64::try_from(size).unwrap_or(i64::MAX))
            .unwrap_or(0),
        is_binary,
        is_submodule: kind == Some(EntryKind::Commit),
    }
}

// org.tangled.git.defs#linePair, 0-based on both sides
#[derive(Serialize)]
struct LinePairOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    lhs: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rhs: Option<u32>,
}

// org.tangled.git.defs#diffHunk
#[derive(Serialize)]
struct DiffHunkOut {
    #[serde(rename = "novelLhs")]
    novel_lhs: Vec<u32>,
    #[serde(rename = "novelRhs")]
    novel_rhs: Vec<u32>,
    lines: Vec<LinePairOut>,
}

fn diff_hunk(hunk: &knot_git::Hunk) -> DiffHunkOut {
    let mut novel_lhs = Vec::new();
    let mut novel_rhs = Vec::new();
    let mut lines = Vec::new();
    let mut lhs = hunk.old_start.get().saturating_sub(1);
    let mut rhs = hunk.new_start.get().saturating_sub(1);
    for line in &hunk.lines {
        match line.op {
            LineOp::Context => {
                lines.push(LinePairOut {
                    lhs: Some(lhs),
                    rhs: Some(rhs),
                });
                lhs += 1;
                rhs += 1;
            }
            LineOp::Delete => {
                novel_lhs.push(lhs);
                lines.push(LinePairOut {
                    lhs: Some(lhs),
                    rhs: None,
                });
                lhs += 1;
            }
            LineOp::Add => {
                novel_rhs.push(rhs);
                lines.push(LinePairOut {
                    lhs: None,
                    rhs: Some(rhs),
                });
                rhs += 1;
            }
        }
    }
    DiffHunkOut {
        novel_lhs,
        novel_rhs,
        lines,
    }
}

// org.tangled.git.defs#byteChanges
#[derive(Serialize)]
struct ByteChangesOut {
    lhs: u64,
    rhs: u64,
}

// org.tangled.git.defs#fileDiff
#[derive(Serialize)]
struct FileDiffOut {
    #[serde(rename = "lhsSrc")]
    lhs_src: DiffSrcOut,
    #[serde(rename = "rhsSrc")]
    rhs_src: DiffSrcOut,
    hunks: Vec<DiffHunkOut>,
    #[serde(rename = "hasByteChanges", skip_serializing_if = "Option::is_none")]
    has_byte_changes: Option<ByteChangesOut>,
    #[serde(rename = "hasSyntacticChanges")]
    has_syntactic_changes: bool,
}

fn file_diff(store: &dyn ObjectStore, patch: &FilePatch) -> FileDiffOut {
    let old_path = match patch.status {
        PatchStatus::Added => None,
        _ => Some(&patch.path),
    };
    let new_path = match patch.status {
        PatchStatus::Deleted => None,
        _ => Some(&patch.path),
    };
    let is_binary = patch.is_binary();
    FileDiffOut {
        lhs_src: diff_src(store, old_path, patch.old_oid, patch.old_kind, is_binary),
        rhs_src: diff_src(store, new_path, patch.new_oid, patch.new_kind, is_binary),
        hunks: patch.hunks().iter().map(diff_hunk).collect(),
        has_byte_changes: match &patch.body {
            PatchBody::Binary(BinaryDiff::Encoded { sizes, .. })
            | PatchBody::Binary(BinaryDiff::Omitted(sizes)) => Some(ByteChangesOut {
                lhs: sizes.old,
                rhs: sizes.new,
            }),
            PatchBody::Binary(BinaryDiff::Unchanged(_)) | PatchBody::Text(_) => None,
        },
        has_syntactic_changes: patch
            .hunks()
            .iter()
            .any(|hunk| hunk.added().get() > 0 || hunk.deleted().get() > 0),
    }
}

// org.tangled.git.defs#diffStat
#[derive(Serialize)]
struct DiffStatOut {
    insertions: i64,
    deletions: i64,
    #[serde(rename = "filesChanged")]
    files_changed: i64,
}

#[derive(Serialize)]
struct DiffOut {
    diffs: Vec<FileDiffOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stats: Option<DiffStatOut>,
}

pub(crate) async fn repo_diff<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<DiffParams>,
) -> Result<Response, XrpcError> {
    if params.base.as_str().is_empty() {
        return Err(XrpcError::invalid_request("missing base parameter"));
    }
    if params.head.as_str().is_empty() {
        return Err(XrpcError::invalid_request("missing head parameter"));
    }
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    let repos = state.repos.clone();
    let limit = state.byte_limits.response;
    run_blocking(move || {
        let repo = open(&repos, &grant)?;
        let base = commit_for(&repo, &params.base)?;
        let head = commit_for(&repo, &params.head)?;
        let objects = repo.object_store();
        let mut patches = repo.commit_patches(
            knot_git::PatchRange {
                base: Some(base),
                head,
            },
            &mut BinaryBudget::Omit,
        )?;
        if !params.paths.0.is_empty() {
            patches.retain(|patch| {
                params.paths.0.iter().any(|filter| {
                    patch.path.as_str() == filter
                        || patch
                            .path
                            .as_str()
                            .strip_prefix(filter)
                            .is_some_and(|rest| rest.starts_with('/'))
                })
            });
        }
        let stats = DiffStatOut {
            insertions: patches
                .iter()
                .flat_map(|patch| patch.hunks().iter())
                .map(|hunk| hunk.added().get() as i64)
                .sum(),
            deletions: patches
                .iter()
                .flat_map(|patch| patch.hunks().iter())
                .map(|hunk| hunk.deleted().get() as i64)
                .sum(),
            files_changed: patches.len() as i64,
        };
        let diffs: Vec<FileDiffOut> = patches
            .iter()
            .map(|patch| file_diff(&objects, patch))
            .collect();
        json(
            DiffOut {
                diffs,
                stats: Some(stats),
            },
            limit,
        )
    })
    .await
}

#[derive(Clone, Copy)]
struct ArchiveFormatArg(ArchiveFormat);

impl Default for ArchiveFormatArg {
    fn default() -> Self {
        ArchiveFormatArg(ArchiveFormat::TarGz)
    }
}

impl ArchiveFormatArg {
    fn format(self) -> ArchiveFormat {
        self.0
    }

    fn name(self) -> &'static str {
        match self.0 {
            ArchiveFormat::Zip => "zip",
            _ => "tar.gz",
        }
    }

    fn content_type(self) -> &'static str {
        match self.0 {
            ArchiveFormat::Zip => "application/zip",
            _ => "application/gzip",
        }
    }
}

impl<'de> Deserialize<'de> for ArchiveFormatArg {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)?.as_str() {
            "tar.gz" => Ok(ArchiveFormatArg(ArchiveFormat::TarGz)),
            "zip" => Ok(ArchiveFormatArg(ArchiveFormat::Zip)),
            _ => Err(de::Error::custom(
                "only tar.gz and zip formats are supported",
            )),
        }
    }
}

// the lexicon makes prefix a required parameter, so a missing or
// cleaning-to-empty value is rejected instead of falling back to a
// derived name
struct ArchivePrefixArg(knot_git::ArchivePrefix);

impl<'de> Deserialize<'de> for ArchivePrefixArg {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        let cleaned = raw
            .split('/')
            .filter(|component| !component.is_empty() && *component != ".")
            .collect::<Vec<_>>()
            .join("/");
        match cleaned.is_empty() {
            true => Err(de::Error::custom("archive prefix mustn't be empty")),
            false => knot_git::ArchivePrefix::new(cleaned)
                .ok()
                .filter(|prefix| {
                    !prefix.as_str().contains('\\') && !prefix.as_str().contains(char::is_control)
                })
                .map(ArchivePrefixArg)
                .ok_or_else(|| {
                    de::Error::custom(format!(
                        "archive prefix must stay inside the archive root within {} bytes, and mustn't contain a backslash or a control character",
                        knot_git::ArchivePrefix::MAX_BYTES
                    ))
                }),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct ArchiveParams {
    repo: RepoDid,
    #[serde(rename = "ref", default)]
    refspec: Revspec,
    #[serde(default)]
    format: ArchiveFormatArg,
    prefix: ArchivePrefixArg,
}

fn sanitize_filename(name: &str) -> String {
    name.replace(
        |c: char| c.is_ascii_control() || matches!(c, '"' | '\'' | '/' | '\\'),
        "-",
    )
}

fn rfc5987_encode(name: &str) -> String {
    name.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'!'
            | b'#'
            | b'$'
            | b'&'
            | b'+'
            | b'-'
            | b'.'
            | b'^'
            | b'_'
            | b'`'
            | b'|'
            | b'~' => String::from(byte as char),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub(crate) fn content_disposition(filename: &str) -> String {
    let safe = sanitize_filename(filename);
    let ascii: String = safe
        .chars()
        .map(|c| match c.is_ascii() {
            true => c,
            false => '-',
        })
        .collect();
    match safe == ascii {
        true => format!("attachment; filename=\"{ascii}\""),
        false => format!(
            "attachment; filename=\"{ascii}\"; filename*=UTF-8''{}",
            rfc5987_encode(&safe)
        ),
    }
}

fn archive_etag(did: &RepoDid, commit: Oid, format: ArchiveFormat, prefix: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(did.as_str().as_bytes());
    hasher.update(b"\0");
    hasher.update(commit.to_hex().as_bytes());
    hasher.update(b"\0");
    hasher.update(ArchiveFormatArg(format).name().as_bytes());
    hasher.update(b"\0");
    hasher.update(prefix.as_bytes());
    quoted_etag(&hasher.finalize())
}

fn pinned_modified(modified_secs: i64) -> std::time::SystemTime {
    std::time::UNIX_EPOCH + std::time::Duration::from_secs(modified_secs.max(0) as u64)
}

pub(crate) fn reconcile_if_range(request: &mut Request, etag: &str, modified_secs: Option<i64>) {
    let Some(value) = request
        .headers()
        .get(header::IF_RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .map(str::to_string)
    else {
        return;
    };
    let resumes = match (
        value.starts_with('"') || value.starts_with("W/"),
        modified_secs,
    ) {
        (true, _) => value.starts_with('"') && value == etag,
        (false, Some(secs)) => {
            httpdate::parse_http_date(&value).is_ok_and(|client| client == pinned_modified(secs))
        }
        (false, None) => false,
    };
    let headers = request.headers_mut();
    headers.remove(header::IF_RANGE);
    if !resumes {
        headers.remove(header::RANGE);
    }
}

pub(crate) async fn repo_archive<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    mut request: Request,
) -> Result<Response, XrpcError> {
    let params = Query::<ArchiveParams>::try_from_uri(request.uri())
        .map_err(|rejection| XrpcError::invalid_request(rejection.body_text()))?
        .0;
    if params.refspec.as_str().is_empty() {
        return Err(XrpcError::invalid_request("missing ref parameter"));
    }
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    let cache = file_cache_control(&state.index, &grant);
    let format = params.format;
    let format_name = format.name();
    let archive_prefix = params.prefix.0.clone();

    let (resolved, modified_secs) = run_blocking({
        let repos = state.repos.clone();
        let grant = grant.clone();
        let refspec = params.refspec.clone();
        move || {
            let repo = open(&repos, &grant)?;
            let commit = commit_for(&repo, &refspec)?;
            let modified_secs = repo
                .find_commit(commit)
                .map(|commit| commit.committer.time.get())
                .unwrap_or(0);
            Ok((commit, modified_secs))
        }
    })
    .await?;

    let link = {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("format", format_name);
        query.append_pair("prefix", archive_prefix.as_str());
        query.append_pair("ref", &resolved.to_hex());
        query.append_pair("repo", grant.repo().as_str());
        format!(
            "<{}/xrpc/org.tangled.git.getArchive?{}>; rel=\"immutable\"",
            state.knot_service_url.as_str(),
            query.finish()
        )
    };

    let etag = archive_etag(
        grant.repo(),
        resolved.oid(),
        format.format(),
        archive_prefix.as_str(),
    );
    let disposition = content_disposition(&format!("{}.{format_name}", archive_prefix.as_str()));
    if etag_matches(request.headers(), &etag) {
        return Ok((
            StatusCode::NOT_MODIFIED,
            [
                (header::ETAG, etag),
                (header::LINK, link),
                (header::CACHE_CONTROL, cache.to_owned()),
            ],
        )
            .into_response());
    }

    let temp = run_blocking({
        let repos = state.repos.clone();
        let grant = grant.clone();
        let archive_limit = state.byte_limits.archive;
        let tree_prefix = archive_prefix.into_tree_prefix();
        move || {
            let repo = open(&repos, &grant)?;
            let tree = repo.peel_to_tree(resolved.oid())?;
            let temp = tempfile::NamedTempFile::new()
                .map_err(|error| XrpcError::internal(format!("cannot spool archive: {error}")))?;
            let mut file = temp
                .reopen()
                .map_err(|error| XrpcError::internal(format!("cannot spool archive: {error}")))?;
            repo.write_archive(
                tree,
                format.format(),
                Some(&tree_prefix),
                archive_limit,
                &mut file,
            )
            .map_err(|error| {
                match matches!(error, knot_git::GitError::ArchiveTooLarge { .. }) {
                    true => XrpcError::named(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "ArchiveTooLarge",
                        format!("archive exceeds the size limit: {error}"),
                    ),
                    false => XrpcError::named(
                        StatusCode::BAD_REQUEST,
                        "ArchiveError",
                        format!("failed to create archive: {error}"),
                    ),
                }
            })?;
            temp.as_file()
                .set_modified(pinned_modified(modified_secs))
                .map_err(|error| XrpcError::internal(error.to_string()))?;
            Ok(temp)
        }
    })
    .await?;

    let content_type = format.content_type();

    reconcile_if_range(&mut request, &etag, Some(modified_secs));
    let serve_response = ServeFile::new(temp.path())
        .oneshot(request)
        .await
        .unwrap_or_else(|error| match error {});
    drop(temp);

    let mut response = serve_response.map(Body::new);
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    let header_value = |value: &str| {
        HeaderValue::from_str(value).map_err(|error| XrpcError::internal(error.to_string()))
    };
    headers.insert(header::CONTENT_DISPOSITION, header_value(&disposition)?);
    headers.insert(header::LINK, header_value(&link)?);
    headers.insert(header::ETAG, header_value(&etag)?);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    Ok(response)
}

#[derive(Deserialize)]
pub(crate) struct LanguagesParams {
    repo: RepoDid,
    #[serde(rename = "ref", default)]
    refspec: Revspec,
}

#[derive(Serialize)]
struct LanguageOut {
    name: knot_types::LanguageName,
    size: knot_types::LanguageBytes,
    percentage: i64,
}

#[derive(Serialize)]
struct LanguagesOut {
    #[serde(rename = "ref")]
    refspec: String,
    languages: Vec<LanguageOut>,
    #[serde(rename = "totalSize", skip_serializing_if = "Option::is_none")]
    total_size: Option<u64>,
    #[serde(rename = "totalFiles", skip_serializing_if = "Option::is_none")]
    total_files: Option<i64>,
}

pub(crate) async fn repo_languages<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<LanguagesParams>,
) -> Result<Response, XrpcError> {
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    let repos = state.repos.clone();
    let limit = state.byte_limits.response;
    let languages_deadline = state.budgets.languages.get().deadline();
    run_blocking(move || {
        let repo = open(&repos, &grant)?;
        let commit = commit_for(&repo, &params.refspec)?;
        let sizes = knot_langs::analyze(repo.reads(), commit.oid(), languages_deadline)?;
        let total: u64 = sizes.values().map(|size| size.get()).sum();
        let mut languages: Vec<LanguageOut> = sizes
            .iter()
            .filter(|(_, size)| size.get() > 0)
            .map(|(name, size)| LanguageOut {
                name: *name,
                size: *size,
                percentage: ((size.get() as f64) / (total as f64) * 100.0).round() as i64,
            })
            .collect();
        languages.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        let count = languages.len() as i64;
        json(
            LanguagesOut {
                refspec: params.refspec.as_str().to_string(),
                languages,
                total_size: (total > 0).then_some(total),
                total_files: (total > 0).then_some(count),
            },
            limit,
        )
    })
    .await
}

#[derive(Serialize)]
struct DefaultBranchWire {
    #[serde(rename = "ref")]
    name: RefName,
    #[serde(skip_serializing_if = "Option::is_none")]
    head: Option<Oid>,
}

#[derive(Deserialize)]
pub(crate) struct ListRefsParams {
    repo: RepoDid,
    #[serde(default)]
    limit: Limit<LIST_REFS_DEFAULT, LIST_REFS_MAX>,
    #[serde(default)]
    cursor: Offset,
}

#[derive(Serialize)]
struct RefWire {
    #[serde(rename = "ref")]
    name: RefName,
    sha: Oid,
}

#[derive(Serialize)]
struct ListRefsOut {
    refs: Vec<RefWire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<crate::query::Cursor>,
    #[serde(rename = "defaultBranch", skip_serializing_if = "Option::is_none")]
    default_branch: Option<DefaultBranchWire>,
}

pub(crate) async fn git_list_refs<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<ListRefsParams>,
) -> Result<Response, XrpcError> {
    let offset = params.cursor;
    let limit = params.limit;
    let grant = require_readable(&state, &headers, &method, params.repo).await?;
    let repos = state.repos.clone();
    let response_limit = state.byte_limits.response;
    run_blocking(move || {
        let repo = open(&repos, &grant)?;
        let mut refs: Vec<_> = repo
            .references()?
            .into_iter()
            .filter(|record| RefClass::of(&record.name).is_public())
            .collect();
        refs.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
        let total = refs.len();
        let window: Vec<RefWire> = refs
            .iter()
            .skip(offset.get())
            .take(limit.get())
            .map(|record| RefWire {
                name: record.name.clone(),
                sha: record.target,
            })
            .collect();
        let cursor = next_cursor(offset, limit, Total::new(total));
        let default_branch = repo.head().map(|head| DefaultBranchWire {
            name: head.name.head_ref(),
            head: Some(head.target),
        });
        json(
            ListRefsOut {
                refs: window,
                cursor,
                default_branch,
            },
            response_limit,
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::{MAX_BLAME_RUNS, blame_runs_too_large, content_disposition, rfc5987_encode};

    #[test]
    fn blame_run_limit_is_inclusive() {
        assert!(!blame_runs_too_large(MAX_BLAME_RUNS));
        assert!(blame_runs_too_large(MAX_BLAME_RUNS + 1));
    }

    #[test]
    fn content_disposition_quotes_dashes_quotes_and_adds_an_encoded_form_for_non_ascii() {
        let cases: &[(&str, &str)] = &[
            (
                "squid-main.tar.gz",
                "attachment; filename=\"squid-main.tar.gz\"",
            ),
            (
                "squid-a\"b.tar.gz",
                "attachment; filename=\"squid-a-b.tar.gz\"",
            ),
            ("squid\\", "attachment; filename=\"squid-\""),
            (
                "squid-café.zip",
                "attachment; filename=\"squid-caf-.zip\"; filename*=UTF-8''squid-caf%C3%A9.zip",
            ),
        ];
        cases.iter().for_each(|(name, expected)| {
            assert_eq!(content_disposition(name), *expected);
        });
    }

    #[test]
    fn rfc5987_percent_encodes_outside_the_attr_char_set() {
        assert_eq!(rfc5987_encode("a b:c"), "a%20b%3Ac");
        assert_eq!(rfc5987_encode("plain-._~"), "plain-._~");
    }
}
