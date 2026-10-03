use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use serde::Serialize;
use tower::ServiceExt;
use tower_http::services::ServeFile;

use knot_cobs::RepoRef;
use knot_git::{BinaryBudget, CommitRange, EntryKind, Layout, LogLimit, LogSkip, Repo};
use knot_index::{Coverage, Resolved};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{Oid, RepoDid, RepoPath};
use knot_wire::reads::{
    self as wire_reads, ArchiveParams, BlobParams, BranchParams, BranchesParams, CompareParams,
    DefaultBranchParams, DescribeRepoOut, DescribeRepoParams, DiffParams, LanguagesParams,
    ListRefsParams, ListReposOut, ListReposParams, LogParams, MAX_COMPARE_COMMITS, ReadmeOut,
    TagParams, TagsParams, TreeParams,
};

use crate::error::XrpcError;
use crate::query::{RepoArg, Revspec, ValidatedQuery};
use crate::{XrpcState, run_blocking};

pub(crate) const TREE_ROUTE: &str = "/xrpc/sh.tangled.repo.tree";
pub(crate) const LOG_ROUTE: &str = "/xrpc/sh.tangled.repo.log";
pub(crate) const BRANCHES_ROUTE: &str = "/xrpc/sh.tangled.repo.branches";
pub(crate) const BRANCH_ROUTE: &str = "/xrpc/sh.tangled.repo.branch";
pub(crate) const TAGS_ROUTE: &str = "/xrpc/sh.tangled.repo.tags";
pub(crate) const TAG_ROUTE: &str = "/xrpc/sh.tangled.repo.tag";
pub(crate) const BLOB_ROUTE: &str = "/xrpc/sh.tangled.repo.blob";
pub(crate) const DIFF_ROUTE: &str = "/xrpc/sh.tangled.repo.diff";
pub(crate) const COMPARE_ROUTE: &str = "/xrpc/sh.tangled.repo.compare";
pub(crate) const ARCHIVE_ROUTE: &str = "/xrpc/sh.tangled.repo.archive";
pub(crate) const LANGUAGES_ROUTE: &str = "/xrpc/sh.tangled.repo.languages";
pub(crate) const GET_DEFAULT_BRANCH_ROUTE: &str = "/xrpc/sh.tangled.repo.getDefaultBranch";
pub(crate) const DESCRIBE_REPO_ROUTE: &str = "/xrpc/sh.tangled.repo.describeRepo";
pub(crate) const LIST_REFS_ROUTE: &str = "/xrpc/sh.tangled.git.listRefs";
pub(crate) const LIST_REPOS_ROUTE: &str = "/xrpc/sh.tangled.sync.listRepos";

pub(crate) fn repo_not_found() -> XrpcError {
    wire_reads::repo_not_found().into()
}

fn ref_not_found() -> XrpcError {
    wire_reads::ref_not_found().into()
}

pub(crate) fn warming() -> XrpcError {
    wire_reads::warming().into()
}

#[derive(Clone)]
pub(crate) struct HostedRepo(RepoDid);

impl HostedRepo {
    fn registered(did: RepoDid) -> Self {
        Self(did)
    }

    pub(crate) fn into_did(self) -> RepoDid {
        self.0
    }
}

impl std::ops::Deref for HostedRepo {
    type Target = RepoDid;

    fn deref(&self) -> &RepoDid {
        &self.0
    }
}

pub(crate) fn require_hosted<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: RepoDid,
) -> Result<HostedRepo, XrpcError> {
    match state.index.owner_of(&repo) {
        Resolved::Ready(Some(_)) => Ok(HostedRepo::registered(repo)),
        Resolved::Ready(None) => Err(repo_not_found()),
        Resolved::Warming => Err(warming()),
    }
}

pub(crate) fn resolve_repo<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoArg,
) -> Result<HostedRepo, XrpcError> {
    match repo {
        RepoArg::Did(did) => require_hosted(state, did.clone()),
        RepoArg::OwnerRkey { owner, rkey } => match state.index.resolve_repo(owner, rkey) {
            Resolved::Ready(Some(did)) => Ok(HostedRepo::registered(did)),
            Resolved::Ready(None) => Err(repo_not_found()),
            Resolved::Warming => Err(warming()),
        },
    }
}

pub(crate) fn open(layout: &Layout, did: &RepoDid) -> Result<Repo, XrpcError> {
    layout
        .open(did)
        .map_err(|error| XrpcError::internal(format!("cannot open repository: {error}")))
}

fn commit_for(repo: &Repo, refspec: &Revspec) -> Result<Oid, XrpcError> {
    let refspec = refspec.as_str();
    if wire_reads::names_reserved(refspec) {
        return Err(ref_not_found());
    }
    let oid = match refspec.is_empty() {
        true => repo.head().map(|head| head.target),
        false => repo.resolve_revision(refspec),
    }
    .ok_or_else(ref_not_found)?;
    let commit = repo.peel_to_commit(oid).map_err(|_| ref_not_found())?;
    if hidden_staging_commit(repo, refspec) == Some(commit) {
        return Ok(commit);
    }
    match repo.reachable_from_public(commit) {
        Ok(true) => Ok(commit),
        Ok(false) => Err(ref_not_found()),
        Err(error) => Err(error.into()),
    }
}

fn hidden_staging_commit(repo: &Repo, refspec: &str) -> Option<Oid> {
    repo.hidden_ref_commit(refspec)
        .and_then(|oid| repo.peel_to_commit(oid).ok())
}

fn json(value: impl Serialize, limit: usize) -> Result<Response, XrpcError> {
    wire_reads::json(value, limit).map(|body| {
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            body,
        )
            .into_response()
    })
    .map_err(XrpcError::from)
}

fn readme_of(
    repo: &Repo,
    commit: Oid,
    dir: Option<&RepoPath>,
    entries: &[knot_git::SizedEntry],
    response_limit: usize,
) -> ReadmeOut {
    entries
        .iter()
        .filter(|entry| wire_reads::is_readme(entry))
        .find_map(|entry| {
            let path = match dir {
                None => RepoPath::new(entry.name.as_str()).ok()?,
                Some(dir) => RepoPath::new(format!("{dir}/{}", entry.name)).ok()?,
            };
            let target = repo.entry_at(commit, &path).ok().flatten()?;
            if repo.blob_size(target.oid).ok()? > wire_reads::readme_serving_limit(response_limit)
            {
                return None;
            }
            let contents = repo.read_blob(target.oid).ok()?;
            String::from_utf8(contents).ok().map(|contents| ReadmeOut {
                filename: entry.name.clone(),
                contents,
            })
        })
        .unwrap_or_else(ReadmeOut::empty)
}

pub(crate) async fn repo_tree<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<TreeParams>,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    let layout = state.layout.clone();
    let limit = state.byte_limits.response.get();
    let tree_deadline = state.budgets.tree_last_commit.get().deadline();
    run_blocking(move || {
        let repo = open(&layout, &did)?;
        let commit = commit_for(&repo, &params.refspec)?;
        let dir = params.path.dir().ok_or_else(wire_reads::path_not_found)?;
        let entries = repo
            .tree_entries_at(commit, dir)?
            .ok_or_else(wire_reads::path_not_found)?;
        let names: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
        let attributed = repo
            .last_commits(commit, dir, &names, tree_deadline)
            .unwrap_or_default();
        let newest_commit = wire_reads::newest(&attributed)
            .and_then(|last| repo.find_commit(last.id).ok());
        let readme = readme_of(&repo, commit, dir, &entries, limit);
        json(
            wire_reads::tree_out(
                &params.refspec,
                &params.path,
                &entries,
                &attributed,
                newest_commit.as_ref(),
                readme,
            ),
            limit,
        )
    })
    .await
}

pub(crate) async fn repo_log<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<LogParams>,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    let layout = state.layout.clone();
    let response_limit = state.byte_limits.response.get();
    run_blocking(move || {
        let repo = open(&layout, &did)?;
        let start = commit_for(&repo, &params.refspec)?;
        let (commits, total) = repo.log_window(
            start,
            LogSkip::new(params.cursor.get()),
            LogLimit::new(params.limit.get()),
        )?;
        json(
            wire_reads::log_out(&params, &commits, total),
            response_limit,
        )
    })
    .await
}

pub(crate) async fn repo_branches<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<BranchesParams>,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    let layout = state.layout.clone();
    let response_limit = state.byte_limits.response.get();
    run_blocking(move || {
        let repo = open(&layout, &did)?;
        let branches = repo.branch_list()?;
        let default = repo.default_branch();
        json(
            wire_reads::branches_out(
                &params,
                branches,
                default.as_ref().map(|name| name.as_str()),
                repo.object_format().null_oid(),
            ),
            response_limit,
        )
    })
    .await
}

pub(crate) async fn repo_branch<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<BranchParams>,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    let Some(name) = params.name.get().cloned() else {
        return Err(wire_reads::missing_name().into());
    };
    let layout = state.layout.clone();
    let limit = state.byte_limits.response.get();
    run_blocking(move || {
        let repo = open(&layout, &did)?;
        let target = repo
            .find_ref(&name.head_ref())
            .ok()
            .flatten()
            .ok_or_else(wire_reads::branch_not_found)?;
        let commit = repo
            .find_commit(target)
            .map_err(|_| wire_reads::branch_not_found())?;
        let default = repo.default_branch();
        json(
            wire_reads::branch_out(
                &name,
                target,
                &commit,
                default.as_ref().map(|name| name.as_str()),
            ),
            limit,
        )
    })
    .await
}

pub(crate) async fn repo_tags<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<TagsParams>,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    let layout = state.layout.clone();
    let response_limit = state.byte_limits.response.get();
    run_blocking(move || {
        let repo = open(&layout, &did)?;
        let tags = repo.tag_list()?;
        json(wire_reads::tags_out(&params, tags), response_limit)
    })
    .await
}

pub(crate) async fn repo_tag<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<TagParams>,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    let Some(name) = params.tag.get().cloned() else {
        return Err(wire_reads::missing_tag().into());
    };
    let layout = state.layout.clone();
    let limit = state.byte_limits.response.get();
    run_blocking(move || {
        let repo = open(&layout, &did)?;
        let tags = repo.tag_list()?;
        json(wire_reads::tag_out(&name, tags)?, limit)
    })
    .await
}

fn raw_response(raw: wire_reads::RawResponse) -> Response {
    let mut response = (raw.status, raw.body).into_response();
    raw.headers.into_iter().for_each(|(name, value)| {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(name, value);
        }
    });
    response
}

fn if_none_match(headers: &HeaderMap) -> impl Iterator<Item = &str> {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
}

pub(crate) async fn repo_blob<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<BlobParams>,
    headers: HeaderMap,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    if params.path.as_str().is_empty() {
        return Err(wire_reads::missing_path().into());
    }
    let layout = state.layout.clone();
    let limit = state.byte_limits.response.get();
    let blob_deadline = state.budgets.blob_last_commit.get().deadline();
    run_blocking(move || {
        let path = params.path.as_str().to_string();
        let raw = params.raw.requested();
        let repo = open(&layout, &did)?;
        let commit = commit_for(&repo, &params.refspec)?;
        let submodules = repo.submodules(commit).unwrap_or_default();
        if let Some(submodule) = wire_reads::submodule_at(&submodules, &path) {
            return json(wire_reads::submodule_out(&params, submodule), limit);
        }
        let file_path = params.path.file().ok_or_else(wire_reads::file_not_found)?;
        let entry = repo
            .entry_at(commit, file_path)?
            .filter(|entry| {
                matches!(
                    entry.kind,
                    EntryKind::Blob | EntryKind::BlobExecutable | EntryKind::Link
                )
            })
            .ok_or_else(wire_reads::file_not_found)?;
        if repo
            .blob_size(entry.oid)
            .map_err(|_| wire_reads::file_not_found())?
            > wire_reads::blob_serving_limit(raw, limit)
        {
            return Err(wire_reads::blob_too_large().into());
        }
        let contents = repo
            .read_blob(entry.oid)
            .map_err(|_| wire_reads::file_not_found())?;
        let mime = wire_reads::blob_mime(&path, &contents);

        if raw {
            return wire_reads::serve_raw(if_none_match(&headers), mime, contents)
                .map(raw_response)
                .map_err(XrpcError::from);
        }

        let dir = file_path.parent();
        let name = file_path.file_name().to_string();
        let last_commit = repo
            .last_commits(
                commit,
                dir.as_ref(),
                std::slice::from_ref(&name),
                blob_deadline,
            )
            .ok()
            .and_then(|attributed| attributed.get(&name).cloned())
            .map(|last| {
                let author = repo.find_commit(last.id).ok();
                wire_reads::LastCommitOut::of(&last, author.as_ref())
            });
        json(
            wire_reads::blob_out(&params, mime, &contents, last_commit),
            limit,
        )
    })
    .await
}

pub(crate) async fn repo_diff<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<DiffParams>,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    let layout = state.layout.clone();
    let limit = state.byte_limits.response.get();
    run_blocking(move || {
        let repo = open(&layout, &did)?;
        let target = commit_for(&repo, &params.refspec)?;
        let commit = repo.find_commit(target)?;
        let patches = repo.commit_patches(
            knot_git::PatchRange {
                base: commit.parents.first().copied(),
                head: target,
            },
            &mut BinaryBudget::Omit,
        )?;
        json(wire_reads::diff_out(&params, &commit, &patches), limit)
    })
    .await
}

pub(crate) async fn repo_compare<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<CompareParams>,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    let (rev1, rev2) = params.revs()?;
    let layout = state.layout.clone();
    let limit = state.byte_limits.response.get();
    let mut series_binary = state.byte_limits.binary_patch();
    let mut combined_binary = state.byte_limits.binary_patch();
    run_blocking(move || {
        let repo = open(&layout, &did)?;
        let resolve = |rev: &str| -> Result<Oid, XrpcError> {
            let revision_not_found = || XrpcError::from(wire_reads::revision_not_found(rev));
            if wire_reads::names_reserved(rev) {
                return Err(revision_not_found());
            }
            let commit = repo
                .resolve_revision(rev)
                .and_then(|oid| repo.peel_to_commit(oid).ok())
                .ok_or_else(revision_not_found)?;
            if hidden_staging_commit(&repo, rev) == Some(commit) {
                return Ok(commit);
            }
            match repo.reachable_from_public(commit) {
                Ok(true) => Ok(commit),
                Ok(false) => Err(revision_not_found()),
                Err(error) => Err(error.into()),
            }
        };
        let base = resolve(&rev1)?;
        let head = resolve(&rev2)?;
        let compare_error = |error: knot_git::GitError| wire_reads::compare_error(error);
        let between = repo
            .commits_between(
                CommitRange { base, head },
                LogLimit::new(MAX_COMPARE_COMMITS + 1),
            )
            .map_err(compare_error)?;
        if between.len() > MAX_COMPARE_COMMITS {
            return Err(wire_reads::compare_too_long().into());
        }
        let commits = wire_reads::compare_series(
            between
                .into_iter()
                .map(|oid| repo.find_commit(oid))
                .collect::<Result<Vec<_>, _>>()
                .map_err(compare_error)?,
        );
        let entries = commits
            .iter()
            .map(|commit| {
                repo.commit_patches(
                    knot_git::PatchRange {
                        base: commit.parents.first().copied(),
                        head: commit.id,
                    },
                    &mut series_binary,
                )
                .map(|patches| wire_reads::series_entry(commit, &patches))
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(compare_error)?;
        let merge_base = repo.merge_base(base, head).ok().flatten();
        let combined = match (commits.len() >= 2, merge_base) {
            (true, Some(merge_base)) => repo
                .commit_patches(
                    knot_git::PatchRange {
                        base: Some(merge_base),
                        head,
                    },
                    &mut combined_binary,
                )
                .ok(),
            _ => None,
        };
        json(
            wire_reads::compare_out(
                base,
                head,
                merge_base,
                entries,
                combined,
                series_binary.omitted() || combined_binary.omitted(),
            ),
            limit,
        )
    })
    .await
}

fn pinned_modified(modified_secs: i64) -> std::time::SystemTime {
    std::time::UNIX_EPOCH + std::time::Duration::from_secs(modified_secs.max(0) as u64)
}

fn reconcile_if_range(request: &mut Request, etag: &str, modified_secs: i64) {
    let Some(value) = request
        .headers()
        .get(header::IF_RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .map(str::to_string)
    else {
        return;
    };
    let resumes = match value.starts_with('"') || value.starts_with("W/") {
        true => value.starts_with('"') && value == etag,
        false => httpdate::parse_http_date(&value)
            .is_ok_and(|client| client == pinned_modified(modified_secs)),
    };
    let headers = request.headers_mut();
    headers.remove(header::IF_RANGE);
    if !resumes {
        headers.remove(header::RANGE);
    }
}

pub(crate) async fn repo_archive<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    mut request: Request,
) -> Result<Response, XrpcError> {
    let params: ArchiveParams =
        knot_wire::query::parse_query(request.uri().query().unwrap_or_default())?;
    let did = resolve_repo(&state, &params.repo)?;
    let format = params.format;
    let format_name = format.name();
    let registered = state.index.rkey_of(&did);
    let archive_prefix = wire_reads::archive_prefix(
        &params,
        match &registered {
            Resolved::Ready(Some(rkey)) => Some(rkey),
            _ => None,
        },
    );

    let (resolved, modified_secs) = run_blocking({
        let layout = state.layout.clone();
        let did = did.clone();
        let refspec = params.refspec.clone();
        move || {
            let repo = open(&layout, &did)?;
            let commit = commit_for(&repo, &refspec)?;
            let modified_secs = repo
                .find_commit(commit)
                .map(|commit| commit.committer.time.get())
                .unwrap_or(0);
            Ok((commit, modified_secs))
        }
    })
    .await?;

    let link = wire_reads::archive_link(
        state.knot_service_url.as_str(),
        &params,
        &archive_prefix,
        resolved,
    );
    let etag = wire_reads::archive_etag(&did, resolved, format.format(), archive_prefix.as_str());
    let disposition =
        wire_reads::content_disposition(&format!("{}.{format_name}", archive_prefix.as_str()));
    if wire_reads::etag_matches(if_none_match(request.headers()), &etag) {
        return Ok((
            StatusCode::NOT_MODIFIED,
            [
                (header::ETAG, etag),
                (header::LINK, link),
                (header::CACHE_CONTROL, "no-cache".to_string()),
            ],
        )
            .into_response());
    }

    let temp = run_blocking({
        let layout = state.layout.clone();
        let did = did.clone();
        let archive_limit = state.byte_limits.archive;
        let tree_prefix = archive_prefix.into_tree_prefix();
        move || {
            let repo = open(&layout, &did)?;
            let tree = repo.peel_to_tree(resolved)?;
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
                    true => XrpcError::from(error),
                    false => wire_reads::archive_error(error).into(),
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

    reconcile_if_range(&mut request, &etag, modified_secs);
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
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Ok(response)
}

pub(crate) async fn repo_languages<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<LanguagesParams>,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    let layout = state.layout.clone();
    let limit = state.byte_limits.response.get();
    let languages_deadline = state.budgets.languages.get().deadline();
    run_blocking(move || {
        let repo = open(&layout, &did)?;
        let commit = commit_for(&repo, &params.refspec)?;
        let sizes = knot_langs::analyze(&repo, commit, languages_deadline)?;
        json(wire_reads::languages_out(&params, &sizes), limit)
    })
    .await
}

pub(crate) async fn repo_get_default_branch<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<DefaultBranchParams>,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    let layout = state.layout.clone();
    let limit = state.byte_limits.response.get();
    run_blocking(move || {
        let repo = open(&layout, &did)?;
        let default = repo.default_branch();
        json(
            wire_reads::default_branch_out(default.as_ref().map(|name| name.as_str()))?,
            limit,
        )
    })
    .await
}

pub(crate) async fn repo_describe_repo<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<DescribeRepoParams>,
) -> Result<Response, XrpcError> {
    let did = params.repo_did;
    let RepoRef { owner, rkey } = match state.index.ownership_of(&did) {
        Resolved::Ready(Some(found)) => found,
        Resolved::Ready(None) => return Err(repo_not_found()),
        Resolved::Warming => return Err(warming()),
    };
    json(
        DescribeRepoOut {
            repo_did: did,
            owner_did: owner,
            rkey,
        },
        state.byte_limits.response.get(),
    )
}

pub(crate) async fn git_list_refs<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<ListRefsParams>,
) -> Result<Response, XrpcError> {
    let did = resolve_repo(&state, &params.repo)?;
    let layout = state.layout.clone();
    let response_limit = state.byte_limits.response.get();
    run_blocking(move || {
        let repo = open(&layout, &did)?;
        let refs: Vec<_> = repo
            .references()?
            .into_iter()
            .map(|record| (record.name, record.target))
            .collect();
        let head = repo.head();
        json(
            wire_reads::list_refs_out(
                &params,
                &refs,
                head.as_ref()
                    .map(|head| (head.name.as_str(), head.target)),
            ),
            response_limit,
        )
    })
    .await
}

pub(crate) async fn sync_list_repos<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<ListReposParams>,
) -> Result<Response, XrpcError> {
    if matches!(state.index.coverage().registry, Coverage::Warming) {
        return Err(warming());
    }
    let (page, cursor) = wire_reads::list_repos_page(&params, state.index.hosted_repos());
    let layout = state.layout.clone();
    let response_limit = state.byte_limits.response.get();
    run_blocking(move || {
        let repos = page
            .into_iter()
            .map(|did| {
                let head = open(&layout, &did).ok().and_then(|repo| repo.head());
                wire_reads::repo_wire(
                    did,
                    head.as_ref().map(|head| (head.name.as_str(), head.target)),
                )
            })
            .collect();
        json(ListReposOut { repos, cursor }, response_limit)
    })
    .await
}
