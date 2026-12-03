mod spool;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{AppendHeaders, IntoResponse as _, Response};
use bobbin_runtime::visibility::Scope as VisibilityScope;
use futures_lite::StreamExt as _;
use gix::ObjectId;
use gix::bstr::{BString, ByteSlice as _};
use gix::objs::tree::EntryKind;
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_common::ToSmolStr;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::did::Did;
use lexicons::org_tangled;
use lexicons::org_tangled::temp::git::{
    format_patch, get_archive, get_blob, get_entry, get_merge_base, get_ref, get_tree,
    list_branches, list_tags,
};
use lexicons::sh_tangled::git::temp::{list_indexed_languages, list_languages};
use sha2::{Digest as _, Sha256};
use tracing::{error, warn};

use crate::history::merge_base_before;
use crate::routes::git::GixSignature;
use crate::{
    AppState,
    blocking::{BlockingOp, blocking},
    canonical_path::CanonicalPath,
    error::XrpcError,
    gate::{CheckedCommit, Reader, Source, Watch},
    last_commit, sniff,
    walk_cache::{WalkKey, WalkKind, WalkResult},
};
use knot_git::limits::allocation_limited;

#[cfg(test)]
use crate::blocking::{BlockingKey, BlockingPool};

const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const MUTABLE: &str = "private, no-store";

const BLOB_ETAG_DOMAIN: &str = "knotmirror.blob.v1";
const LARGE_BLOB: u64 = 1024 * 1024;

const ARCHIVE_ETAG_DOMAIN: &str = "gitutil.archive.v1";

const PATCH_SIGNATURE: &str = concat!("knotmirror ", env!("CARGO_PKG_VERSION"));

const MERGE_BASE_BUDGET: Duration = Duration::from_secs(5);

const LANGUAGES_BUDGET: Duration = Duration::from_secs(1);
const TOTAL_COMMITS_BUDGET: Duration = Duration::from_secs(1);
const TOTAL_COMMITS_OVER_BUDGET: i64 = 999;

const DEFAULT_REFS_LIMIT: i64 = 50;
const MAX_REFS_LIMIT: i64 = 100;

const DEFAULT_INDEXED_LANGUAGES_LIMIT: i64 = 500;
const MAX_INDEXED_LANGUAGES_LIMIT: i64 = 1000;
const SANDBOX_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

fn sandboxed_blob_headers(cache: &str, content_type: String, content_length: usize) -> HeaderMap {
    let mut headers = HeaderMap::new();
    [
        (header::CACHE_CONTROL, cache.to_owned()),
        (header::CONTENT_TYPE, content_type),
        (header::CONTENT_LENGTH, content_length.to_string()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        (header::CONTENT_SECURITY_POLICY, SANDBOX_CSP.to_owned()),
    ]
    .into_iter()
    .for_each(|(name, value)| {
        headers.insert(
            name,
            value.parse().expect("blob header values we mint are ascii"),
        );
    });
    headers
}

fn pinned(refs: &[&str]) -> bool {
    !refs.is_empty()
        && refs
            .iter()
            .all(|r| ObjectId::from_hex(r.as_bytes()).is_ok())
}

fn cache_control(immutable: bool) -> &'static str {
    if immutable { IMMUTABLE } else { MUTABLE }
}

fn cache_header(value: &'static str) -> [(header::HeaderName, &'static str); 1] {
    [(header::CACHE_CONTROL, value)]
}

pub(super) fn validate_repos(repos: &[Did]) -> Result<(), XrpcError> {
    match repos {
        [_] | [_, _] => Ok(()),
        _ => Err(XrpcError::InvalidRequest(
            "repos must name one or two repositories".to_owned(),
        )),
    }
}

struct CappedBlobs {
    repo: gix::Repository,
    limit: u64,
}

impl CappedBlobs {
    fn open(source: &Source, did: &Did, limit: u64) -> Result<Self, XrpcError> {
        let repo = source.open_capped(did, limit)?;
        Ok(Self { repo, limit })
    }

    fn read(&self, oid: ObjectId) -> Result<Vec<u8>, XrpcError> {
        if blob_size(&self.repo, oid)? > self.limit {
            return Err(XrpcError::BlobTooLarge { limit: self.limit });
        }
        self.repo
            .find_object(oid)
            .map(|object| object.detach().data)
            .map_err(|e| self.error(e))
    }

    fn error(&self, e: impl std::error::Error + 'static) -> XrpcError {
        if allocation_limited(&e) {
            XrpcError::BlobTooLarge { limit: self.limit }
        } else {
            internal(e)
        }
    }
}

fn revision_tree<'repo>(
    source: &Source,
    repo: &'repo gix::Repository,
    rev: &str,
) -> Result<(ObjectId, gix::Tree<'repo>), XrpcError> {
    let commit = source.revisions(repo)?.rev(rev)?.id();
    let tree = repo
        .find_commit(commit)
        .map_err(internal)?
        .tree()
        .map_err(internal)?;
    Ok((commit, tree))
}

fn mode_of(kind: EntryKind) -> String {
    format!("{:07o}", kind as u16)
}

fn blob_size(repo: &gix::Repository, oid: ObjectId) -> Result<u64, XrpcError> {
    repo.find_header(oid)
        .map(|header| header.size())
        .map_err(|e| XrpcError::Internal(e.to_string()))
}

fn hydrate(repo: &gix::Repository, oid: ObjectId) -> anyhow::Result<org_tangled::git::Commit> {
    let commit = repo.find_commit(oid)?;
    let decoded = commit.decode()?;
    Ok(org_tangled::git::Commit {
        hash: oid.to_smolstr(),
        tree: decoded.tree.to_smolstr(),
        author: GixSignature(decoded.author()?).try_into()?,
        committer: GixSignature(decoded.committer()?).try_into()?,
        message: decoded.message.to_smolstr(),
        extra_data: Default::default(),
    })
}

fn hydrate_all(repo: &gix::Repository, walk: last_commit::Walk, deadline: Instant) -> WalkResult {
    let mut commits: HashMap<ObjectId, org_tangled::git::Commit> = HashMap::new();
    let count = walk.commits.len();
    let rows: HashMap<_, _> = walk
        .commits
        .into_iter()
        .take_while(|_| Instant::now() < deadline)
        .filter_map(|(name, oid)| {
            let commit = match commits.get(&oid) {
                Some(commit) => commit.clone(),
                None => {
                    let commit = hydrate(repo, oid)
                        .inspect_err(|_| warn!("could not read last commit"))
                        .ok()?;
                    commits.insert(oid, commit.clone());
                    commit
                }
            };
            Some((name, commit))
        })
        .collect();
    let complete = walk.complete && rows.len() == count && Instant::now() < deadline;
    WalkResult::new(rows, complete)
}

async fn last_commits(
    state: &AppState,
    repo: gix::Repository,
    source: &Source,
    did: Did,
    head: ObjectId,
    path: &CanonicalPath,
    names: Option<Arc<Vec<BString>>>,
) -> Result<WalkResult, XrpcError> {
    let deadline = Instant::now() + last_commit::BUDGET;
    let pool = state.blocking.clone();
    let (kind, op) = if names.is_some() {
        (WalkKind::Tree, BlockingOp::TreeLastCommit)
    } else {
        (WalkKind::Entry, BlockingOp::EntryLastCommit)
    };
    let job = op.on(source.blocking_key(&did));
    let key = WalkKey::new(&repo, did, head, path, kind);
    let path = path.clone();
    let compute = async move {
        blocking(&pool, job, move || {
            let found = match names {
                Some(names) => last_commit::walk_tree(
                    &repo,
                    head,
                    &path,
                    names.iter().map(|name| name.as_bstr()),
                    deadline,
                ),
                None => last_commit::walk_entry(&repo, head, &path, deadline),
            };
            hydrate_all(&repo, found, deadline)
        })
        .await
    };
    if let Some(key) = key {
        state
            .walks
            .of(source)
            .get_or_walk(key, deadline, VisibilityScope::carry_future(compute))
            .await
    } else {
        compute.await
    }
}

pub(crate) async fn get_merge_base(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<get_merge_base::GetMergeBaseRequest>,
) -> Result<
    (
        [(header::HeaderName, &'static str); 1],
        XrpcResponse<get_merge_base::GetMergeBaseRequest>,
    ),
    XrpcError,
> {
    validate_repos(&args.repos)?;
    let source = reader
        .source(&state, &args.repos.iter().collect::<Vec<_>>())
        .await;
    let deadline = Instant::now() + MERGE_BASE_BUDGET;
    let job = BlockingOp::GetMergeBase.on(source.blocking_key(&args.repos[0]));
    let task = blocking(&state.blocking, job, move || {
        let repos: Vec<_> = args.repos.iter().collect();
        let repo = source.open_repos(&repos)?;
        let revisions = source.revisions(&repo)?;
        merge_base_inner(
            &repo,
            revisions.sha(&args.base)?,
            revisions.sha(&args.head)?,
            deadline,
        )
    });
    let commit = tokio::time::timeout_at(deadline.into(), task)
        .await
        .map_err(|_| XrpcError::MergeBaseTimeout)?
        .flatten()?;

    Ok((
        cache_header(IMMUTABLE),
        XrpcResponse(get_merge_base::GetMergeBaseOutput {
            commit,
            extra_data: Default::default(),
        }),
    ))
}

pub(super) fn merge_base_inner(
    repo: &gix::Repository,
    base: CheckedCommit,
    head: CheckedCommit,
    deadline: Instant,
) -> Result<SmolStr, XrpcError> {
    merge_base_before(repo, base.id(), head.id(), deadline)?
        .map(|oid| oid.to_smolstr())
        .ok_or_else(|| XrpcError::NoMergeBase {
            base: base.id().to_string(),
            head: head.id().to_string(),
        })
}

fn submodule_at(
    tree: &gix::Tree<'_>,
    blobs: &CappedBlobs,
    path: &str,
) -> Result<Option<org_tangled::git::Submodule>, XrpcError> {
    let Some(entry) = tree.lookup_entry_by_path(".gitmodules").map_err(internal)? else {
        return Ok(None);
    };
    if !entry.mode().is_blob() {
        return Ok(None);
    }
    let data = blobs.read(entry.object_id())?;
    let modules =
        gix::submodule::File::from_bytes(&data, None, &Default::default()).map_err(internal)?;

    for name in modules.names() {
        let matches = modules
            .path(name)
            .ok()
            .is_some_and(|value| value.as_ref() == path.as_bytes());
        if !matches {
            continue;
        }
        let url = modules.url(name).map_err(internal)?;
        let branch = match modules.branch(name).ok().flatten() {
            Some(gix::submodule::config::Branch::Name(name)) => {
                Some(name.to_str_lossy().as_ref().into())
            }
            _ => None,
        };
        return Ok(Some(org_tangled::git::Submodule {
            name: name.to_str_lossy().as_ref().into(),
            url: url.to_bstring().to_str_lossy().as_ref().into(),
            branch,
            extra_data: Default::default(),
        }));
    }
    Ok(None)
}

pub(crate) async fn get_entry(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<get_entry::GetEntryRequest>,
) -> Result<
    (
        [(header::HeaderName, &'static str); 1],
        XrpcResponse<get_entry::GetEntryRequest>,
    ),
    XrpcError,
> {
    let refspec = args.r#ref.as_deref().unwrap_or("HEAD").to_owned();
    let pinned = pinned(&[&refspec]);
    let entry_path = CanonicalPath::new(&args.path)?;
    if entry_path.as_str().is_empty() {
        return Err(XrpcError::InvalidRequest(
            "missing path parameter".to_owned(),
        ));
    }

    let source = reader.source(&state, &[&args.repo]).await;
    let did = args.repo;
    let (walk_source, walk_did) = (source.clone(), did.clone());
    let limit = state.max_blob_bytes;
    let path = entry_path.clone();
    let job = BlockingOp::GetEntry.on(source.blocking_key(&did));
    let (repo, head, mut output) = blocking(&state.blocking, job, move || {
        let repo = source.open(&did)?;
        let (head, tree) = revision_tree(&source, &repo, &refspec)?;
        let path = path.as_str();
        let entry = tree
            .lookup_entry_by_path(path)
            .map_err(internal)?
            .ok_or_else(|| XrpcError::EntryNotFound {
                path: path.to_owned(),
            })?;
        let (kind, oid) = (entry.mode().kind(), entry.object_id());
        let size = match kind {
            EntryKind::Tree | EntryKind::Commit => 0,
            _ => blob_size(&repo, oid)? as i64,
        };
        let submodule = match kind {
            EntryKind::Commit => {
                submodule_at(&tree, &CappedBlobs::open(&source, &did, limit)?, path)?
            }
            _ => None,
        };

        drop(tree);
        Ok::<_, XrpcError>((
            repo,
            head,
            get_entry::GetEntryOutput {
                name: path.rsplit('/').next().unwrap_or(path).into(),
                mode: mode_of(kind).as_str().into(),
                oid: oid.to_smolstr(),
                size,
                last_commit: None,
                submodule,
                extra_data: Default::default(),
            },
        ))
    })
    .await??;

    let pinned = pinned && !knot_git::has_replacements(&repo);
    let complete = if args.include_last_commit.unwrap_or(true) {
        let found = last_commits(
            &state,
            repo,
            &walk_source,
            walk_did,
            head,
            &entry_path,
            None,
        )
        .await?;
        output.last_commit = found.get(entry_path.as_str());
        found.complete() && output.last_commit.is_some()
    } else {
        true
    };

    Ok((
        cache_header(cache_control(pinned && complete)),
        XrpcResponse(output),
    ))
}

pub(crate) async fn get_tree(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<get_tree::GetTreeRequest>,
) -> Result<
    (
        [(header::HeaderName, &'static str); 1],
        XrpcResponse<get_tree::GetTreeRequest>,
    ),
    XrpcError,
> {
    let refspec = args.r#ref.as_deref().unwrap_or("HEAD").to_owned();
    let pinned = pinned(&[&refspec]);
    let tree_path = CanonicalPath::new(args.path.as_deref().unwrap_or(""))?;
    let include_last_commit = args.include_last_commit.unwrap_or(true);

    let path = tree_path.clone();
    let source = reader.source(&state, &[&args.repo]).await;
    let did = args.repo;
    let (walk_source, walk_did) = (source.clone(), did.clone());
    let job = BlockingOp::GetTree.on(source.blocking_key(&did));
    let (repo, head, tree) = blocking(&state.blocking, job, move || {
        let repo = source.open(&did)?;
        let (head, tree) = {
            let (head, root) = revision_tree(&source, &repo, &refspec)?;
            let path = path.as_str();
            let subtree = if path.is_empty() {
                root
            } else {
                let entry = root
                    .lookup_entry_by_path(path)
                    .map_err(internal)?
                    .ok_or_else(|| XrpcError::PathNotFound {
                        path: path.to_owned(),
                    })?;
                if !entry.mode().is_tree() {
                    return Err(XrpcError::NotATree {
                        path: path.to_owned(),
                    });
                }
                repo.find_tree(entry.object_id())
                    .map_err(|_| XrpcError::PathNotFound {
                        path: path.to_owned(),
                    })?
            };

            let mut entries = Vec::new();
            let mut names = Vec::new();
            for entry in subtree.iter() {
                let entry = entry.map_err(internal)?;
                let kind = entry.mode().kind();
                let size = match kind {
                    EntryKind::Tree | EntryKind::Commit => 0,
                    _ => blob_size(&repo, entry.object_id())? as i64,
                };
                let name = entry.filename();
                entries.push(get_tree::TreeEntry {
                    name: name.to_str_lossy().as_ref().into(),
                    mode: mode_of(kind).as_str().into(),
                    size,
                    last_commit: None,
                    extra_data: Default::default(),
                });
                if include_last_commit {
                    names.push(name.to_owned());
                }
            }
            (head, (entries, names))
        };
        Ok::<_, XrpcError>((repo, head, tree))
    })
    .await??;

    let pinned = pinned && !knot_git::has_replacements(&repo);
    let (mut entries, names) = tree;
    let (last_commit, complete) = if include_last_commit {
        let names = Arc::new(names);
        let found = last_commits(
            &state,
            repo,
            &walk_source,
            walk_did,
            head,
            &tree_path,
            Some(names.clone()),
        )
        .await?;
        let tree_path = tree_path.as_str();
        let mut complete = found.complete();
        for (entry, name) in entries.iter_mut().zip(names.iter()) {
            entry.last_commit = found.get(last_commit::join(tree_path, name));
            complete &= entry.last_commit.is_some();
        }
        let last_commit = found.get(tree_path);
        complete &= tree_path.is_empty() || last_commit.is_some();
        (last_commit, complete)
    } else {
        (None, true)
    };

    Ok((
        cache_header(cache_control(pinned && complete)),
        XrpcResponse(get_tree::GetTreeOutput {
            entries,
            last_commit,
            extra_data: Default::default(),
        }),
    ))
}

fn blob_etag(contents: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update(BLOB_ETAG_DOMAIN.as_bytes());
    digest.update(b"\0");
    digest.update(contents);
    let hex: String = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("\"{hex}\"")
}

fn etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value == "*"
                || value
                    .split(',')
                    .map(str::trim)
                    .any(|candidate| candidate.trim_start_matches("W/") == etag)
        })
}

pub(crate) async fn get_blob(
    State(state): State<AppState>,
    reader: Reader,
    headers: HeaderMap,
    ExtractXrpc(args): ExtractXrpc<get_blob::GetBlobRequest>,
) -> Result<Response, XrpcError> {
    let limit = state.max_blob_bytes;
    let refspec = args.r#ref.as_deref().unwrap_or("HEAD").to_owned();
    let cache = cache_control(pinned(&[&refspec]));
    let path = args.path.to_string();
    if path.is_empty() {
        return Err(XrpcError::InvalidRequest(
            "missing path parameter".to_owned(),
        ));
    }

    let disposition = args
        .download
        .unwrap_or(false)
        .then(|| content_disposition(path.rsplit('/').next().unwrap_or(&path)));
    let lookup = path.clone();
    let source = reader.source(&state, &[&args.repo]).await;
    let did = args.repo;
    let job = BlockingOp::GetBlob.on(source.blocking_key(&did));
    let contents = blocking(&state.blocking, job, move || {
        let blobs = CappedBlobs::open(&source, &did, limit)?;
        let repo = &blobs.repo;
        let commit = source.revisions(repo)?.rev(&refspec)?;
        let entry = repo
            .find_commit(commit.id())
            .map_err(|e| blobs.error(e))?
            .tree()
            .map_err(|e| blobs.error(e))?
            .lookup_entry_by_path(&lookup)
            .map_err(|e| blobs.error(e))?
            .filter(|entry| entry.mode().is_blob_or_symlink())
            .ok_or_else(|| XrpcError::FileNotFound {
                path: lookup.clone(),
            })?;

        blobs.read(entry.object_id())
    })
    .await??;

    let disposition = disposition.map(|value| (header::CONTENT_DISPOSITION, value));
    if contents.len() as u64 > LARGE_BLOB {
        return Ok((
            StatusCode::OK,
            sandboxed_blob_headers(cache, "application/octet-stream".to_owned(), contents.len()),
            AppendHeaders(disposition),
            contents,
        )
            .into_response());
    }

    let etag = blob_etag(&contents);
    if etag_matches(&headers, &etag) {
        return Ok((StatusCode::NOT_MODIFIED, cache_header(cache)).into_response());
    }

    let detected = sniff::override_by_extension(&path, sniff::detect_content_type(&contents));
    let content_type = if detected.starts_with("image/") || detected.starts_with("video/") {
        detected.to_owned()
    } else if sniff::is_textual_mime(detected) {
        "text/plain; charset=utf-8".to_owned()
    } else {
        "application/octet-stream".to_owned()
    };

    let mut headers = sandboxed_blob_headers(cache, content_type, contents.len());
    headers.insert(
        header::ETAG,
        etag.parse().expect("the etag we minted is ascii"),
    );

    Ok((
        StatusCode::OK,
        headers,
        AppendHeaders(disposition),
        contents,
    )
        .into_response())
}

fn internal(e: impl std::fmt::Display) -> XrpcError {
    XrpcError::Internal(e.to_string())
}

fn page(limit: Option<i64>, cursor: Option<&str>) -> Result<(usize, usize), XrpcError> {
    let limit = limit.unwrap_or(DEFAULT_REFS_LIMIT);
    if !(1..=MAX_REFS_LIMIT).contains(&limit) {
        return Err(XrpcError::InvalidRequest(format!(
            "limit must be between 1 and {MAX_REFS_LIMIT}"
        )));
    }
    let offset = cursor
        .map(|cursor| {
            cursor
                .parse::<usize>()
                .map_err(|_| XrpcError::InvalidRequest(format!("invalid cursor {cursor:?}")))
        })
        .transpose()?
        .unwrap_or(0);
    Ok((offset, limit as usize))
}

fn paginate<T>(
    mut rows: Vec<(i64, String, T)>,
    offset: usize,
    limit: usize,
) -> (Vec<(String, T)>, Option<SmolStr>) {
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let next = offset.saturating_add(limit);
    let cursor = (next < rows.len()).then(|| next.to_smolstr());
    let rows = rows
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|(_, name, row)| (name, row))
        .collect();
    (rows, cursor)
}

fn summarize(
    commit: &gix::Commit<'_>,
) -> Result<(ObjectId, SmolStr, org_tangled::git::Signature), XrpcError> {
    let decoded = commit.decode().map_err(internal)?;
    let author = GixSignature(decoded.author().map_err(internal)?)
        .try_into()
        .map_err(|e: anyhow::Error| internal(e))?;
    Ok((commit.id, decoded.message.to_smolstr(), author))
}

pub(crate) async fn list_branches(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<list_branches::ListBranchesRequest>,
) -> Result<XrpcResponse<list_branches::ListBranchesRequest>, XrpcError> {
    let (offset, limit) = page(args.limit, args.cursor.as_deref())?;

    let source = reader.source(&state, &[&args.repo]).await;
    let did = args.repo;
    let job = BlockingOp::ListBranches.on(source.blocking_key(&did));
    blocking(&state.blocking, job, move || {
        let repo = source.open(&did)?;
        let platform = repo.references().map_err(internal)?;
        let mut rows = Vec::new();
        let mut total = 0;
        for reference in platform.local_branches().map_err(internal)? {
            let mut reference = reference.map_err(internal)?;
            total += 1;
            let Ok(commit) = reference.peel_to_commit() else {
                continue;
            };
            let time = commit.time().map_err(internal)?.seconds;
            let name = reference.name().shorten().to_str_lossy().into_owned();
            rows.push((time, name, commit.id));
        }
        let default_branch = repo.head_name().map_err(internal)?.and_then(|name| {
            match name.category_and_short_name() {
                Some((gix::refs::Category::LocalBranch, short)) => {
                    Some(short.to_str_lossy().into())
                }
                _ => None,
            }
        });
        let (rows, cursor) = paginate(rows, offset, limit);
        let branches = rows
            .into_iter()
            .map(|(name, oid)| {
                let commit = repo.find_commit(oid).map_err(internal)?;
                let (oid, message, author) = summarize(&commit)?;
                let committer = GixSignature(commit.committer().map_err(internal)?)
                    .try_into()
                    .map_err(|e: anyhow::Error| internal(e))?;
                Ok(list_branches::BranchInfo {
                    name: name.as_str().into(),
                    oid: oid.to_smolstr(),
                    message,
                    author,
                    committer,
                    extra_data: Default::default(),
                })
            })
            .collect::<Result<Vec<_>, XrpcError>>()?;
        Ok(list_branches::ListBranchesOutput {
            branches,
            cursor,
            total,
            default_branch,
            extra_data: Default::default(),
        })
    })
    .await?
    .map(XrpcResponse)
}

struct TagTarget {
    commit: ObjectId,
    annotation: Option<ObjectId>,
}

fn tag_target(
    repo: &gix::Repository,
    reference: &gix::Reference<'_>,
) -> Result<Option<(i64, TagTarget)>, XrpcError> {
    let Some(target) = reference.try_id() else {
        return Ok(None);
    };
    let target = target.detach();
    let object = repo.find_object(target).map_err(internal)?;
    let (annotation, tagged_at) = if let Some(tag) = object.try_to_tag_ref_iter() {
        let time = tag
            .tagger()
            .map_err(internal)?
            .map(|tagger| tagger.time().map(|time| time.seconds))
            .transpose()
            .map_err(internal)?;
        (Some(target), time)
    } else {
        (None, None)
    };
    let Ok(commit) = object
        .peel_tags_to_end()
        .map_err(internal)?
        .try_into_commit()
    else {
        return Ok(None);
    };
    let time = match tagged_at {
        Some(time) => time,
        None => commit.time().map_err(internal)?.seconds,
    };
    Ok(Some((
        time,
        TagTarget {
            commit: commit.id,
            annotation,
        },
    )))
}

fn tag_info(
    repo: &gix::Repository,
    name: SmolStr,
    target: TagTarget,
) -> Result<list_tags::TagInfo, XrpcError> {
    let annotation = target
        .annotation
        .map(|oid| {
            let tag = repo.find_tag(oid).map_err(internal)?;
            let decoded = tag.decode().map_err(internal)?;
            let tagger = decoded
                .tagger()
                .map_err(internal)?
                .map(|tagger| GixSignature(tagger).try_into())
                .transpose()
                .map_err(internal)?;
            Ok::<_, XrpcError>(list_tags::Annotation {
                message: decoded.message.to_smolstr(),
                oid: Some(oid.to_smolstr()),
                tagger,
                extra_data: Default::default(),
            })
        })
        .transpose()?;
    let commit = repo.find_commit(target.commit).map_err(internal)?;
    let (oid, message, author) = summarize(&commit)?;
    Ok(list_tags::TagInfo {
        name,
        oid: oid.to_smolstr(),
        message,
        author,
        annotation,
        artifacts: None,
        extra_data: Default::default(),
    })
}

pub(crate) async fn list_tags(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<list_tags::ListTagsRequest>,
) -> Result<XrpcResponse<list_tags::ListTagsRequest>, XrpcError> {
    let (offset, limit) = page(args.limit, args.cursor.as_deref())?;

    let source = reader.source(&state, &[&args.repo]).await;
    let job = BlockingOp::ListTags.on(source.blocking_key(&args.repo));
    blocking(&state.blocking, job, move || {
        let repo = source.open(&args.repo)?;
        list_tags_inner(&repo, offset, limit).map(XrpcResponse)
    })
    .await?
}

fn list_tags_inner(
    repo: &gix::Repository,
    offset: usize,
    limit: usize,
) -> Result<list_tags::ListTagsOutput, XrpcError> {
    let platform = repo.references().map_err(internal)?;
    let mut rows = Vec::new();
    let mut total = 0;
    for reference in platform.tags().map_err(internal)? {
        let reference = reference.map_err(internal)?;
        total += 1;
        if let Some((time, target)) = tag_target(repo, &reference)? {
            let name = reference.name().shorten().to_str_lossy().into_owned();
            rows.push((time, name, target));
        }
    }
    let (rows, cursor) = paginate(rows, offset, limit);
    let tags = rows
        .into_iter()
        .map(|(name, target)| tag_info(repo, name.into(), target))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(list_tags::ListTagsOutput {
        tags,
        cursor,
        total,
        extra_data: Default::default(),
    })
}

pub(crate) async fn get_ref(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<get_ref::GetRefRequest>,
) -> Result<XrpcResponse<get_ref::GetRefRequest>, XrpcError> {
    let name = args.r#ref.to_string();

    let source = reader.source(&state, &[&args.repo]).await;
    let did = args.repo;
    let job = BlockingOp::GetRef.on(source.blocking_key(&did));
    blocking(&state.blocking, job, move || {
        let repo = source.open(&did)?;
        let not_found = |detail: &str| XrpcError::RefNotFound {
            rev: name.clone(),
            detail: detail.to_owned(),
        };
        let reference = repo
            .try_find_reference(name.as_str())
            .map_err(|e| not_found(&e.to_string()))?
            .ok_or_else(|| not_found("the mirror holds no such reference"))?;
        let (_, target) = tag_target(&repo, &reference)?
            .ok_or_else(|| not_found("reference does not point at a commit"))?;
        let tip = source
            .revisions(&repo)?
            .named_tip(target.commit, &name)?
            .id();
        let info = tag_info(
            &repo,
            reference.name().shorten().to_str_lossy().as_ref().into(),
            target,
        )?;
        let counted = knot_git::count_commits(
            &source.open_knot(&did)?,
            knot_types::Oid::from(tip),
            Instant::now() + TOTAL_COMMITS_BUDGET,
        )
        .map_err(internal)?;
        let total_commits = counted.map_or_else(
            || {
                error!(
                    %tip,
                    budget = ?TOTAL_COMMITS_BUDGET,
                    "commit count exceeded budget; reporting a placeholder",
                );
                TOTAL_COMMITS_OVER_BUDGET
            },
            |count| i64::try_from(count).unwrap_or(i64::MAX),
        );
        Ok(get_ref::GetRefOutput {
            name: reference.name().as_bstr().to_str_lossy().as_ref().into(),
            oid: info.oid,
            message: info.message,
            author: info.author,
            annotation: info.annotation,
            total_commits,
            extra_data: Default::default(),
        })
    })
    .await?
    .map(XrpcResponse)
}

fn archive_etag(repo: &str, commit: ObjectId, format: &str, prefix: &str) -> String {
    let digest = Sha256::digest(
        [
            ARCHIVE_ETAG_DOMAIN,
            repo,
            &commit.to_string(),
            format,
            prefix,
        ]
        .join("\0"),
    );
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("\"{hex}\"")
}

fn content_disposition(filename: &str) -> String {
    let plain = |c: char| (' '..='~').contains(&c) && c != '"' && c != '\\';
    if filename.chars().all(plain) {
        return format!("attachment; filename=\"{filename}\"");
    }
    let fallback: String = filename
        .chars()
        .map(|c| if plain(c) { c } else { '_' })
        .collect();
    let encoded: String = filename
        .bytes()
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
            | b'~' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect();
    format!("attachment; filename=\"{fallback}\"; filename*=utf-8''{encoded}")
}

fn watched_body(body: Body, watch: Watch) -> Body {
    Body::from_stream(futures_lite::stream::unfold(
        Some((body.into_data_stream(), watch)),
        |state| async move {
            let (mut stream, watch) = state?;
            let chunk = stream.next().await?;
            if !watch.live() {
                let expired = std::io::Error::other("repo is no longer available");
                return Some((Err(axum::Error::new(expired)), None));
            }
            Some((chunk, Some((stream, watch))))
        },
    ))
}

pub(crate) async fn get_archive(
    State(state): State<AppState>,
    reader: Reader,
    headers: HeaderMap,
    ExtractXrpc(args): ExtractXrpc<get_archive::GetArchiveRequest>,
) -> Result<Response, XrpcError> {
    use knot_git::{ArchiveFormat, ArchivePrefix, GitError};

    let ext = args.format.as_deref().unwrap_or("tar.gz").to_owned();
    let (format, content_type) = match ext.as_str() {
        "tar.gz" => (ArchiveFormat::TarGz, "application/gzip"),
        "zip" => (ArchiveFormat::Zip, "application/zip"),
        _ => {
            return Err(XrpcError::InvalidRequest(format!(
                "unsupported archive format {ext:?}"
            )));
        }
    };
    let invalid_prefix =
        || XrpcError::InvalidRequest(format!("invalid archive prefix {:?}", args.prefix.as_str()));
    if args.prefix.is_empty() {
        return Err(invalid_prefix());
    }
    let prefix = ArchivePrefix::new(args.prefix.to_string()).map_err(|_| invalid_prefix())?;
    let refspec = args.r#ref.to_string();
    let cache = if pinned(&[&refspec]) {
        IMMUTABLE
    } else {
        "no-cache"
    };
    let limit = state.max_archive_bytes;
    let filename = format!("{}.{ext}", prefix.as_str().replace(['/', '\\'], "-"));
    let did = args.repo;
    let source = reader.source_at(&state, &[&did], Some(&refspec)).await;
    let watch = source.watch(&did);
    spool::spooled(
        &state.blocking,
        BlockingOp::GetArchive.on(source.blocking_key(&did)),
        state.spools,
        limit,
        move |spool| {
            let repo = source.open_knot(&did)?;
            let commit = source.revisions(repo.git())?.rev(&refspec)?;
            let commit = repo.git().find_commit(commit.id()).map_err(internal)?;
            let etag = archive_etag(did.as_str(), commit.id, &ext, prefix.as_str());
            if etag_matches(&headers, &etag) {
                return Ok((
                    StatusCode::NOT_MODIFIED,
                    [
                        (header::ETAG, etag),
                        (header::CACHE_CONTROL, cache.to_owned()),
                    ],
                )
                    .into_response());
            }
            let body = spool.write(
                |limit| XrpcError::ArchiveTooLarge { limit },
                |out| {
                    let tree = commit.tree_id().map_err(internal)?.detach();
                    let time = commit.time().map_err(internal)?.seconds;
                    repo.write_archive_at(tree, format, Some(&prefix.into_tree_prefix()), time, out)
                        .map_err(|error| match error {
                            GitError::ArchiveTooLarge { limit } => {
                                XrpcError::ArchiveTooLarge { limit: limit.get() }
                            }
                            GitError::DepthExceeded(_) => XrpcError::InvalidRequest(
                                "tree nesting is too deep to archive".into(),
                            ),
                            error => internal(error),
                        })
                },
            )?;
            Ok((
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, content_type.to_owned()),
                    (header::CONTENT_DISPOSITION, content_disposition(&filename)),
                    (header::ETAG, etag),
                    (header::CACHE_CONTROL, cache.to_owned()),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
                    (header::CONTENT_SECURITY_POLICY, SANDBOX_CSP.to_owned()),
                ],
                watched_body(body, watch),
            )
                .into_response())
        },
    )
    .await
}

fn patch_write_error(error: anyhow::Error, max_blob_bytes: u64) -> XrpcError {
    for cause in error.chain() {
        if cause.is::<knot_git::limits::DeadlineExceeded>() {
            return XrpcError::PatchTimeout;
        }
        if cause.is::<knot_git::limits::ComparisonBudgetExceeded>() {
            return XrpcError::ComparisonTooLarge;
        }
        if let Some(limit) = cause.downcast_ref::<crate::diff::ChangeLimitExceeded>() {
            return XrpcError::DiffTooLarge { limit: limit.0 };
        }
    }
    if allocation_limited(error.as_ref()) {
        return XrpcError::BlobTooLarge {
            limit: max_blob_bytes,
        };
    }
    internal(error)
}

pub(crate) async fn format_patch(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<format_patch::FormatPatchRequest>,
) -> Result<Response, XrpcError> {
    let (from, to) = (args.from.to_string(), args.to.to_string());
    let cache = cache_control(pinned(&[&from, &to]));
    let max_blob_bytes = state.max_blob_bytes;
    let limit = state.max_archive_bytes;
    let did = args.repo;
    let source = reader.source(&state, &[&did]).await;
    let watch = source.watch(&did);
    let deadline = Instant::now() + crate::format_patch::PATCH_RANGE_BUDGET;
    let task = spool::spooled(
        &state.blocking,
        BlockingOp::FormatPatch.on(source.blocking_key(&did)),
        state.spools,
        limit,
        move |spool| {
            spool.write(
                |limit| XrpcError::PatchBytesTooLarge { limit },
                |out| {
                    let blobs = CappedBlobs::open(&source, &did, max_blob_bytes)?;
                    let repo = &blobs.repo;
                    let revisions = source.revisions(repo)?;
                    let revision = |rev: &str| {
                        revisions
                            .rev(rev)
                            .map(CheckedCommit::id)
                            .map_err(|error| match error {
                                XrpcError::RefNotFound { rev, .. } => {
                                    XrpcError::RevisionNotFound { rev }
                                }
                                error => error,
                            })
                    };
                    let (from, to) = (revision(&from)?, revision(&to)?);
                    let commits = crate::format_patch::series(
                        repo,
                        from,
                        to,
                        crate::format_patch::MAX_PATCH_COMMITS,
                        deadline,
                    )?;
                    crate::format_patch::write_series(
                        repo,
                        &commits,
                        PATCH_SIGNATURE,
                        max_blob_bytes,
                        deadline,
                        out,
                    )
                    .map_err(|error| patch_write_error(error, max_blob_bytes))
                },
            )
        },
    );
    let body = tokio::time::timeout_at(deadline.into(), task)
        .await
        .map_err(|_| XrpcError::PatchTimeout)??;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, cache),
        ],
        watched_body(body, watch),
    )
        .into_response())
}

pub(crate) async fn list_languages(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<list_languages::ListLanguagesRequest>,
) -> Result<XrpcResponse<list_languages::ListLanguagesRequest>, XrpcError> {
    let refspec = args.r#ref.as_deref().unwrap_or("HEAD").to_owned();

    let spec = refspec.clone();
    let source = reader.source(&state, &[&args.repo]).await;
    let language_source = source.clone();
    let did = args.repo.clone();
    let job = BlockingOp::ListLanguagesResolve.on(source.blocking_key(&did));
    let commit = blocking(&state.blocking, job, move || {
        let repo = source.open(&did)?;
        source.revisions(&repo)?.rev(&spec).map(CheckedCommit::id)
    })
    .await??;

    let did = args.repo;
    let commit_hex = commit.to_string();
    let stored = language_source
        .indexed_languages(&state.db, &did, &commit_hex)
        .await?;
    let sizes = match stored {
        Some(sizes) => sizes,
        None if args.indexed_only.unwrap_or(false) => {
            return Err(XrpcError::NotIndexed { commit: commit_hex });
        }
        None => {
            let job = BlockingOp::ListLanguagesScan.on(language_source.blocking_key(&did));
            blocking(&state.blocking, job, move || {
                let repo = language_source.open_knot(&did)?;
                let sizes = knot_langs::analyze(
                    repo.reads(),
                    knot_types::Oid::from(commit),
                    Some(Instant::now() + LANGUAGES_BUDGET),
                )
                .map_err(internal)?;
                Ok::<_, XrpcError>(
                    sizes
                        .into_iter()
                        .map(|(name, size)| {
                            (
                                name.as_str().to_owned(),
                                i64::try_from(size.get()).unwrap_or(i64::MAX),
                            )
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .await??
        }
    };

    let languages = language_list(sizes);
    let total = languages.iter().map(|l| l.size).sum();
    Ok(XrpcResponse(list_languages::ListLanguagesOutput {
        languages,
        r#ref: refspec.into(),
        total,
        extra_data: Default::default(),
    }))
}

pub(crate) async fn list_indexed_languages(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<list_indexed_languages::ListIndexedLanguagesRequest>,
) -> Result<XrpcResponse<list_indexed_languages::ListIndexedLanguagesRequest>, XrpcError> {
    let limit = args.limit.unwrap_or(DEFAULT_INDEXED_LANGUAGES_LIMIT);
    if !(1..=MAX_INDEXED_LANGUAGES_LIMIT).contains(&limit) {
        return Err(XrpcError::InvalidRequest(format!(
            "limit must be between 1 and {MAX_INDEXED_LANGUAGES_LIMIT}"
        )));
    }
    let page = state
        .db
        .indexed_languages_page(args.cursor.as_deref(), limit)
        .await
        .map_err(internal)?;
    Ok(XrpcResponse(
        list_indexed_languages::ListIndexedLanguagesOutput {
            repos: page
                .repos
                .into_iter()
                .map(|repo| list_indexed_languages::RepoLanguages {
                    repo: repo.did,
                    commit: repo.commit.into(),
                    languages: language_list(repo.languages),
                    extra_data: Default::default(),
                })
                .collect(),
            cursor: page.next.map(Into::into),
            extra_data: Default::default(),
        },
    ))
}

fn language_list(mut sizes: Vec<(String, i64)>) -> Vec<list_languages::Language> {
    sizes.retain(|(_, size)| *size > 0);
    sizes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    sizes
        .into_iter()
        .map(|(name, size)| list_languages::Language {
            name: name.into(),
            size,
            extra_data: Default::default(),
        })
        .collect()
}

#[cfg(test)]
mod format_patch_tests {
    use crate::test_git;
    use std::path::Path;
    use std::sync::Arc;

    use bobbin_runtime::{ReqwestHttp, SystemClock};
    use futures_lite::StreamExt as _;
    use jacquard_axum::service_auth::ServiceAuthConfig;
    use jacquard_identity::JacquardResolver;

    use crate::{AppState, KnotPolicy};

    const REPO: &str = "did:plc:formatpatch";

    const SCRIPTED_SVG: &str =
        "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";

    fn git(dir: &Path, args: &[&str]) -> String {
        git_at(dir, args, "2000-01-01T00:00:00Z")
    }

    fn git_at(dir: &Path, args: &[&str], date: &str) -> String {
        test_git::text(
            test_git::command(dir, args).env("GIT_COMMITTER_DATE", date),
            b"",
        )
    }

    struct Mirror {
        blocking: super::BlockingPool,
        requests: Arc<tokio::sync::Semaphore>,
        layout: Arc<knotmirror_git::layout::Layout>,
        root: tempfile::TempDir,
        url: String,
        commits: Vec<String>,
    }

    async fn mirror() -> Mirror {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("logo.svg"), SCRIPTED_SVG).unwrap();
        let mut commits = Vec::new();
        for (n, subject) in ["first", "second change", "third change"]
            .iter()
            .enumerate()
        {
            std::fs::write(work.join("file.txt"), format!("{n}\n")).unwrap();
            std::fs::create_dir_all(work.join("dir")).unwrap();
            std::fs::write(work.join("dir/odd \"na\\me\u{e9}.txt"), "odd\n").unwrap();
            git(&work, &["add", "."]);
            git(&work, &["commit", "-q", "-m", subject]);
            commits.push(git(&work, &["rev-parse", "HEAD"]));
        }
        let repos = root.path().join("repos");
        let bare = repos.join(REPO);
        git(
            root.path(),
            &[
                "clone",
                "-q",
                "--bare",
                work.to_str().unwrap(),
                bare.to_str().unwrap(),
            ],
        );

        let http = reqwest::Client::new();
        let directory = Arc::new(JacquardResolver::new(
            ReqwestHttp::new(http.clone()),
            Default::default(),
        ));
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/unused")
            .unwrap();
        let mut state = AppState::new(
            knotmirror_db::Db::from_pool(pool),
            Arc::new(repos),
            http,
            ServiceAuthConfig::new(
                jacquard_common::types::did::Did::raw("did:web:mirror.test".into()),
                directory,
            ),
            KnotPolicy {
                allow_private: false,
                require_https: true,
            },
            Arc::new(SystemClock::new()),
            None,
            1 << 20,
            1 << 20,
        );
        let blocking = super::BlockingPool::new(2);
        state.blocking = blocking.clone();
        let requests = state.requests.clone();
        let layout = state.layout.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, crate::router(state)).await });
        Mirror {
            blocking,
            requests,
            layout,
            root,
            url,
            commits,
        }
    }

    impl Mirror {
        async fn call(&self, nsid: &str, params: &[(&str, &str)]) -> reqwest::Response {
            let url = reqwest::Url::parse_with_params(&format!("{}/xrpc/{nsid}", self.url), params)
                .unwrap();
            reqwest::Client::new().get(url).send().await.unwrap()
        }

        async fn get(&self, params: &[(&str, &str)]) -> reqwest::Response {
            self.call("org.tangled.temp.git.formatPatch", params).await
        }

        async fn archive(&self, rev: &str) -> reqwest::Response {
            let params = [("repo", REPO), ("ref", rev), ("prefix", "src")];
            self.call("org.tangled.temp.git.getArchive", &params).await
        }

        async fn blob(&self, path: &str, download: Option<&str>) -> reqwest::Response {
            let mut params = vec![("repo", REPO), ("ref", "main"), ("path", path)];
            params.extend(download.map(|value| ("download", value)));
            self.call("org.tangled.temp.git.getBlob", &params).await
        }

        async fn patch(&self, from: &str, to: &str) -> reqwest::Response {
            self.get(&[("repo", REPO), ("from", from), ("to", to)])
                .await
        }
    }

    #[tokio::test]
    async fn a_tombstone_between_body_chunks_ends_the_stream() {
        let mirror = mirror().await;
        let repo = super::Did::new_static(REPO).unwrap();
        let watch = super::Watch::Public {
            layout: mirror.layout.clone(),
            repo: repo.clone(),
        };
        let layout = mirror.layout.clone();
        let chunks = futures_lite::stream::unfold(0, move |step| {
            let layout = layout.clone();
            let repo = repo.clone();
            async move {
                match step {
                    0 => Some((
                        Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"first")),
                        1,
                    )),
                    1 => {
                        layout.tombstone(&repo, |t| t.account_inactive = true);
                        Some((Ok(axum::body::Bytes::from_static(b"second")), 2))
                    }
                    _ => None,
                }
            }
        });
        let mut body =
            super::watched_body(super::Body::from_stream(chunks), watch).into_data_stream();

        assert_eq!(
            body.next().await.unwrap().unwrap(),
            axum::body::Bytes::from_static(b"first")
        );
        assert!(body.next().await.unwrap().is_err());
        assert!(body.next().await.is_none());
    }

    #[tokio::test]
    async fn a_full_mirror_refuses_xrpc_but_still_answers_for_its_did() {
        let mirror = mirror().await;
        let slots = mirror.requests.available_permits().try_into().unwrap();
        let held = mirror.requests.try_acquire_many(slots).unwrap();
        let response = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            mirror.blob("file.txt", None),
        )
        .await
        .expect("a full mirror should not wait for a slot");
        assert_eq!(response.status(), 429);
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(response.headers()["retry-after"], "2");
        assert_eq!(error_name(response).await, "RateLimitExceeded");

        let did = reqwest::get(format!("{}/.well-known/did.json", mirror.url))
            .await
            .unwrap();
        assert_eq!(did.status(), 404);
        drop(held);
        assert_eq!(mirror.blob("file.txt", None).await.status(), 200);
    }

    async fn error_name(response: reqwest::Response) -> String {
        let body: serde_json::Value = response.json().await.unwrap();
        body["error"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn snapshots_do_not_need_a_long_job() {
        let mirror = mirror().await;
        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let held = mirror
            .blocking
            .spawn(
                super::BlockingOp::GetMergeBase.on(super::BlockingKey::Public(
                    super::Did::new_static(REPO).unwrap(),
                )),
                move || wait.blocking_recv(),
            )
            .await
            .unwrap();
        for (method, path) in [
            ("org.tangled.temp.git.getTree", "dir"),
            ("org.tangled.temp.git.getEntry", "file.txt"),
        ] {
            let mut params = vec![
                ("repo", REPO),
                ("ref", mirror.commits[2].as_str()),
                ("path", path),
            ];
            let full = mirror.call(method, &params).await;
            assert_eq!(full.status(), 429);
            params.push(("includeLastCommit", "false"));
            let light = mirror.call(method, &params).await;
            assert_eq!(light.status(), 200);
            assert_eq!(light.headers()["cache-control"], super::IMMUTABLE);
            let body: serde_json::Value = light.json().await.unwrap();
            assert!(body.get("lastCommit").is_none());
            if let Some(entries) = body.get("entries") {
                assert_eq!(entries.as_array().unwrap().len(), 1);
                assert!(entries[0].get("lastCommit").is_none());
            } else {
                assert_eq!(body["name"], "file.txt");
            }
        }
        release.send(()).unwrap();
        held.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_complete_tree_walk_answers_entry_history_at_the_same_commit() {
        let mirror = mirror().await;
        let tip = mirror.commits[2].as_str();
        let odd = "odd \"na\\me\u{e9}.txt";
        let mut trees = Vec::new();
        for dir in ["dir", ""] {
            let tree = mirror
                .call(
                    "org.tangled.temp.git.getTree",
                    &[("repo", REPO), ("ref", tip), ("path", dir)],
                )
                .await;
            assert_eq!(tree.headers()["cache-control"], super::IMMUTABLE);
            trees.push(tree.json::<serde_json::Value>().await.unwrap());
        }

        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let held = mirror
            .blocking
            .spawn(
                super::BlockingOp::GetMergeBase.on(super::BlockingKey::Public(
                    super::Did::new_static(REPO).unwrap(),
                )),
                move || wait.blocking_recv(),
            )
            .await
            .unwrap();
        let nested = format!("/dir//./{odd}");
        for (tree, path, name) in [
            (&trees[0], nested.as_str(), odd),
            (&trees[1], "file.txt", "file.txt"),
        ] {
            for (rev, status) in [(tip, 200), (mirror.commits[1].as_str(), 429)] {
                let entry = mirror
                    .call(
                        "org.tangled.temp.git.getEntry",
                        &[("repo", REPO), ("ref", rev), ("path", path)],
                    )
                    .await;
                assert_eq!(entry.status(), status);
                if status == 200 {
                    assert_eq!(entry.headers()["cache-control"], super::IMMUTABLE);
                    let entry: serde_json::Value = entry.json().await.unwrap();
                    let row = tree["entries"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|row| row["name"] == name)
                        .unwrap();
                    assert_eq!(entry["lastCommit"], row["lastCommit"]);
                }
            }
        }
        release.send(()).unwrap();
        held.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn replacement_refs_bypass_cached_commit_history() {
        let mirror = mirror().await;
        let bare = mirror.root.path().join("repos").join(REPO);
        let tip = &mirror.commits[2];
        let params = [("repo", REPO), ("ref", tip.as_str()), ("path", "file.txt")];
        let read = || mirror.call("org.tangled.temp.git.getEntry", &params);
        let first = read().await;
        assert_eq!(first.headers()["cache-control"], super::IMMUTABLE);
        let body: serde_json::Value = first.json().await.unwrap();
        assert_eq!(body["lastCommit"]["message"], "third change\n");
        git(
            &bare,
            &["commit-graph", "write", "--reachable", "--changed-paths"],
        );
        git(&bare, &["config", "core.useReplaceRefs", "false"]);
        git(
            &bare,
            &[
                "update-ref",
                &format!("refs/replace/{tip}"),
                &mirror.commits[0],
            ],
        );
        let replaced = read().await;
        assert_eq!(replaced.headers()["cache-control"], super::MUTABLE);
        let body: serde_json::Value = replaced.json().await.unwrap();
        assert_eq!(body["lastCommit"]["message"], "first\n");
    }

    #[tokio::test]
    async fn root_history_is_complete_without_a_root_commit() {
        let mirror = mirror().await;
        for (rev, cache) in [
            (mirror.commits[2].as_str(), super::IMMUTABLE),
            ("main", super::MUTABLE),
        ] {
            let response = mirror
                .call(
                    "org.tangled.temp.git.getTree",
                    &[("repo", REPO), ("ref", rev)],
                )
                .await;
            assert_eq!(response.headers()["cache-control"], cache);
            let body: serde_json::Value = response.json().await.unwrap();
            assert!(body.get("lastCommit").is_none());
            let entries = body["entries"].as_array().unwrap();
            assert_eq!(entries.len(), 3);
            assert!(
                entries
                    .iter()
                    .all(|entry| entry["lastCommit"]["hash"].is_string())
            );
        }
    }

    #[tokio::test]
    async fn walk_hits_bypass_long_slots_but_resolve_moving_refs() {
        let mirror = mirror().await;
        let methods = [
            ("org.tangled.temp.git.getTree", ""),
            ("org.tangled.temp.git.getEntry", "file.txt"),
        ];
        for (method, path) in methods {
            let response = mirror
                .call(method, &[("repo", REPO), ("ref", "main"), ("path", path)])
                .await;
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers()["cache-control"], super::MUTABLE);
        }

        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let held = mirror
            .blocking
            .spawn(
                super::BlockingOp::GetMergeBase.on(super::BlockingKey::Public(
                    super::Did::new_static(REPO).unwrap(),
                )),
                move || wait.blocking_recv(),
            )
            .await
            .unwrap();
        for (method, path) in methods {
            let alias = format!("/./{path}//");
            let params = [
                ("repo", REPO),
                ("ref", mirror.commits[2].as_str()),
                ("path", alias.as_str()),
            ];
            let response = mirror.call(method, &params).await;
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers()["cache-control"], super::IMMUTABLE);
        }
        git(
            &mirror.root.path().join("repos").join(REPO),
            &["update-ref", "refs/heads/main", &mirror.commits[0]],
        );
        for (method, path) in methods {
            let response = mirror
                .call(method, &[("repo", REPO), ("ref", "main"), ("path", path)])
                .await;
            assert_eq!(response.status(), 429);
        }
        release.send(()).unwrap();
        held.await.unwrap().unwrap();

        let response = mirror
            .call(
                methods[1].0,
                &[("repo", REPO), ("ref", "main"), ("path", "file.txt")],
            )
            .await;
        let body: serde_json::Value = response.json().await.unwrap();
        assert_eq!(body["lastCommit"]["hash"], mirror.commits[0]);
    }

    #[tokio::test]
    async fn a_missing_parent_does_not_make_partial_history_immutable() {
        let mirror = mirror().await;
        let params = [
            ("repo", REPO),
            ("ref", mirror.commits[2].as_str()),
            ("path", "dir"),
        ];
        let methods = [
            "org.tangled.temp.git.getTree",
            "org.tangled.temp.git.getEntry",
        ];
        let (prefix, rest) = mirror.commits[1].split_at(2);
        let parent = mirror
            .root
            .path()
            .join("repos")
            .join(REPO)
            .join("objects")
            .join(prefix)
            .join(rest);
        let object = std::fs::read(&parent).unwrap();
        std::fs::remove_file(&parent).unwrap();
        for method in methods {
            let response = mirror.call(method, &params).await;
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers()["cache-control"], super::MUTABLE);
            let body: serde_json::Value = response.json().await.unwrap();
            assert!(body.get("lastCommit").is_none());
        }

        std::fs::write(parent, object).unwrap();
        for method in methods {
            let response = mirror.call(method, &params).await;
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers()["cache-control"], super::IMMUTABLE);
            let body: serde_json::Value = response.json().await.unwrap();
            assert_eq!(body["lastCommit"]["hash"], mirror.commits[0]);
        }
    }

    #[tokio::test]
    async fn tree_errors_distinguish_a_file_from_a_missing_path_or_ref() {
        let mirror = mirror().await;
        for (rev, path, error) in [
            ("main", "file.txt", "NotATree"),
            ("main", "absent", "PathNotFound"),
            ("absent", "dir", "RefNotFound"),
        ] {
            let response = mirror
                .call(
                    "org.tangled.temp.git.getTree",
                    &[("repo", REPO), ("ref", rev), ("path", path)],
                )
                .await;
            assert_eq!(response.status(), 404);
            assert_eq!(error_name(response).await, error);
        }
    }

    #[tokio::test]
    async fn a_range_streams_its_commits_as_a_patch_series() {
        let mirror = mirror().await;
        let (first, third) = (&mirror.commits[0], &mirror.commits[2]);
        let response = mirror.patch(first, third).await;
        assert_eq!(response.status(), 200);
        let headers = response.headers();
        assert_eq!(headers["content-type"], "text/plain; charset=utf-8");
        assert_eq!(
            headers["cache-control"],
            "public, max-age=31536000, immutable"
        );
        let body = response.text().await.unwrap();
        assert!(body.starts_with(&format!(
            "From {} Mon Sep 17 00:00:00 2001\n",
            mirror.commits[1]
        )));
        assert!(body.contains("Subject: [PATCH 1/2] second change\n"));
        assert!(body.contains("Subject: [PATCH 2/2] third change\n"));
        assert!(body.contains("-1\n+2\n"));
    }

    #[tokio::test]
    async fn a_parent_range_is_one_unnumbered_patch() {
        let mirror = mirror().await;
        let third = &mirror.commits[2];
        let response = mirror.patch(&format!("{third}^"), third).await;
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["cache-control"], "private, no-store");
        let body = response.text().await.unwrap();
        assert!(body.starts_with(&format!("From {third} ")));
        assert!(body.contains("Subject: [PATCH] third change\n"));
        assert_eq!(body.matches("\nFrom ").count(), 0);
    }

    #[tokio::test]
    async fn an_empty_or_reversed_range_is_an_empty_patch() {
        let mirror = mirror().await;
        let (first, third) = (&mirror.commits[0], &mirror.commits[2]);
        for (from, to) in [(third, third), (third, first)] {
            let response = mirror.patch(from, to).await;
            assert_eq!(response.status(), 200);
            assert_eq!(response.text().await.unwrap(), "");
        }
    }

    #[tokio::test]
    async fn an_unknown_repo_or_revision_is_not_found() {
        let mirror = mirror().await;
        let first = &mirror.commits[0];
        for (nsid, params) in [
            (
                "org.tangled.temp.git.formatPatch",
                vec![("repo", "did:plc:nobody"), ("from", first), ("to", first)],
            ),
            (
                "org.tangled.temp.git.getTree",
                vec![("repo", "did:plc:nobody")],
            ),
            (
                "org.tangled.temp.git.getMergeBase",
                vec![
                    ("repos", "did:plc:nobody"),
                    ("repos", REPO),
                    ("base", first),
                    ("head", first),
                ],
            ),
        ] {
            let response = mirror.call(nsid, &params).await;
            assert_eq!(response.status(), 404, "{nsid}");
            assert_eq!(error_name(response).await, "RepoNotFound", "{nsid}");
        }

        for (from, to) in [
            (first.as_str(), "nope"),
            ("0000000000000000000000000000000000000000", first),
        ] {
            let response = mirror.patch(from, to).await;
            assert_eq!(response.status(), 404);
            assert_eq!(error_name(response).await, "RevisionNotFound");
        }
    }

    #[test]
    fn tag_order_keeps_signed_commit_times_with_a_commit_graph() {
        use gix::objs::Write as _;

        let root = tempfile::tempdir().unwrap();
        let bare = root.path().join("repo.git");
        git(
            root.path(),
            &["init", "--bare", "-q", bare.to_str().unwrap()],
        );
        let repo = gix::open(&bare).unwrap();
        let tree = repo
            .write_object(gix::objs::Tree::empty())
            .unwrap()
            .detach();
        for (name, seconds) in [("a", -2), ("z", -1), ("epoch", 0)] {
            let raw = format!(
                "tree {tree}\nauthor t <t@t> 0 +0000\ncommitter t <t@t> {seconds} +0000\n\n{name}\n"
            );
            let oid = repo
                .write_buf(gix::objs::Kind::Commit, raw.as_bytes())
                .unwrap();
            git(
                &bare,
                &["update-ref", &format!("refs/tags/{name}"), &oid.to_string()],
            );
        }
        let check_page = || {
            let page = super::list_tags_inner(&gix::open(&bare).unwrap(), 1, 1).unwrap();
            assert_eq!(page.tags[0].name.as_str(), "z");
        };
        check_page();
        git(&bare, &["commit-graph", "write", "--reachable"]);
        assert!(gix::open(&bare).unwrap().commit_graph().is_ok());
        check_page();
    }

    #[tokio::test]
    async fn tag_pages_keep_order_total_and_outer_annotations_with_or_without_graph() {
        let mirror = mirror().await;
        let bare = mirror.root.path().join("repos").join(REPO);
        let tip = &mirror.commits[2];
        git(&bare, &["tag", "light-b", tip]);
        git(&bare, &["tag", "light-a", tip]);
        git_at(
            &bare,
            &["tag", "-a", "inner", "-m", "inner text", tip],
            "2001-01-01T00:00:00Z",
        );
        git_at(
            &bare,
            &["tag", "-a", "outer", "-m", "outer text", "inner"],
            "2002-01-01T00:00:00Z",
        );
        let blob = git(&bare, &["rev-parse", "HEAD:file.txt"]);
        git_at(
            &bare,
            &["tag", "-a", "blob-tag", "-m", "not a commit", &blob],
            "2003-01-01T00:00:00Z",
        );

        let read_pages = || {
            let repo = gix::open(&bare).unwrap();
            (
                super::list_tags_inner(&repo, 0, 2).unwrap(),
                super::list_tags_inner(&repo, 2, 2).unwrap(),
            )
        };
        let (first, second) = read_pages();
        assert_eq!(first.total, 5);
        assert_eq!(second.total, 5);
        assert_eq!(first.cursor.as_deref(), Some("2"));
        assert_eq!(second.cursor, None);
        assert_eq!(
            first
                .tags
                .iter()
                .map(|tag| tag.name.as_str())
                .collect::<Vec<_>>(),
            ["outer", "inner"]
        );
        assert_eq!(
            second
                .tags
                .iter()
                .map(|tag| tag.name.as_str())
                .collect::<Vec<_>>(),
            ["light-a", "light-b"]
        );
        let outer = &first.tags[0];
        assert_eq!(outer.oid.as_str(), tip);
        let annotation = outer.annotation.as_ref().unwrap();
        assert_eq!(annotation.message.trim(), "outer text");
        assert_eq!(
            annotation.oid.as_deref(),
            Some(git(&bare, &["rev-parse", "outer"]).as_str())
        );
        assert!(annotation.tagger.is_some());
        assert!(second.tags.iter().all(|tag| tag.annotation.is_none()));

        git(&bare, &["commit-graph", "write", "--reachable"]);
        assert!(gix::open(&bare).unwrap().commit_graph().is_ok());
        let (graph_first, graph_second) = read_pages();
        assert_eq!(
            serde_json::to_value((&first, &second)).unwrap(),
            serde_json::to_value((&graph_first, &graph_second)).unwrap()
        );
    }

    fn request_store_fixture() -> (
        tempfile::TempDir,
        std::path::PathBuf,
        impl Fn() -> [gix::Repository; 2],
    ) {
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "--bare", "-q", REPO]);
        let layout = Arc::new(knotmirror_git::layout::Layout::new(root.path().to_owned()));
        let did = super::Did::raw(REPO.into());
        let bare = layout.repo_path(&did);
        let open = move || {
            [
                layout.open(&did).unwrap(),
                super::CappedBlobs::open(&super::Source::Public(layout.clone()), &did, 1 << 20)
                    .unwrap()
                    .repo,
            ]
        };
        (root, bare, open)
    }

    #[test]
    fn request_scoped_stores_resize_for_new_packs() {
        let (_root, bare, open) = request_store_fixture();
        let blobs: Vec<_> = {
            let repo = gix::open(&bare).unwrap();
            (0..33)
                .map(|n| repo.write_blob([n]).unwrap().detach())
                .collect()
        };
        for (i, id) in blobs.iter().enumerate() {
            git(&bare, &["update-ref", "refs/tags/blob", &id.to_string()]);
            git(&bare, &["repack", "-q"]);
            if i == 0 || i == 32 {
                git(&bare, &["prune-packed"]);
                let count = format!("packs: {}", i + 1);
                assert!(
                    git(&bare, &["count-objects", "-v"])
                        .lines()
                        .any(|line| line == count)
                );
                for repo in open() {
                    for (n, id) in blobs[..=i].iter().enumerate() {
                        assert_eq!(repo.find_blob(*id).unwrap().data, [n as u8]);
                    }
                }
            }
        }
    }

    #[test]
    fn request_scoped_stores_refresh_refs_and_release_pack_files() {
        use gix::objs::Write as _;

        let (_root, bare, open) = request_store_fixture();
        let commits = {
            let repo = gix::open(&bare).unwrap();
            let tree = repo
                .write_object(gix::objs::Tree::empty())
                .unwrap()
                .detach();
            let write_commit = |parent: Option<gix::ObjectId>, msg: &str| {
                let mut raw = format!("tree {tree}\n");
                if let Some(p) = parent {
                    raw.push_str(&format!("parent {p}\n"));
                }
                raw.push_str(&format!(
                    "author t <t@t> 0 +0000\ncommitter t <t@t> 0 +0000\n\n{msg}\n"
                ));
                repo.write_buf(gix::objs::Kind::Commit, raw.as_bytes())
                    .unwrap()
            };
            let first = write_commit(None, "first");
            let second = write_commit(Some(first), "second");
            [first, second]
        };
        git(
            &bare,
            &["update-ref", "refs/heads/main", &commits[1].to_string()],
        );
        git(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        git(&bare, &["gc", "--quiet"]);
        let packed = bare.join("packed-refs");
        let mtime = packed.metadata().unwrap().modified().unwrap();
        for expected in [commits[1], commits[0]] {
            for repo in open() {
                assert_eq!(repo.head_commit().unwrap().id, expected);
                let store = Arc::downgrade(&gix::ThreadSafeRepository::from(repo).objects);
                assert!(store.upgrade().is_none());
            }
            std::fs::write(&packed, format!("{} refs/heads/main\n", commits[0])).unwrap();
            std::fs::File::open(&packed)
                .unwrap()
                .set_modified(mtime)
                .unwrap();
        }

        // gix 0.84 tests this boolean as `is_disabled` when opening its replacement table
        git(&bare, &["config", "core.useReplaceRefs", "false"]);
        let base = "refs/replace/nested/";
        git(&bare, &["config", "gitoxide.objects.replaceRefBase", base]);
        let [first, second, third] = {
            let repo = gix::open(&bare).unwrap();
            [0, 1, 2].map(|n| repo.write_blob([n]).unwrap().detach())
        };
        let name = format!("{base}{first}");
        for (replacement, expected) in [(second, 1), (third, 2)] {
            git(&bare, &["update-ref", &name, &replacement.to_string()]);
            for repo in open() {
                assert_eq!(repo.find_blob(first).unwrap().data, [expected]);
            }
        }
    }

    #[tokio::test]
    async fn gitlink_metadata_respects_the_blob_limit() {
        let mirror = mirror().await;
        let work = mirror.root.path().join("work");
        std::fs::write(work.join(".gitmodules"), vec![b' '; (1 << 20) + 1]).unwrap();
        git(&work, &["add", ".gitmodules"]);
        git(
            &work,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{},sub", mirror.commits[0]),
            ],
        );
        git(&work, &["commit", "-qm", "gitlink"]);
        git(
            &work,
            &[
                "push",
                mirror
                    .root
                    .path()
                    .join("repos")
                    .join(REPO)
                    .to_str()
                    .unwrap(),
                "HEAD:main",
            ],
        );
        let response = mirror
            .call(
                "org.tangled.temp.git.getEntry",
                &[("repo", REPO), ("ref", "main"), ("path", "sub")],
            )
            .await;
        assert_eq!(response.status(), 413);
        assert_eq!(error_name(response).await, "BlobTooLarge");
    }

    #[tokio::test]
    async fn an_archive_of_a_commit_is_immutable_and_of_a_branch_revalidates() {
        let mirror = mirror().await;
        let pinned = mirror.archive(mirror.commits[2].as_str()).await;
        assert_eq!(pinned.status(), 200);
        assert_eq!(pinned.headers()["cache-control"], super::IMMUTABLE);
        assert_eq!(pinned.headers()["content-type"], "application/gzip");
        assert!(pinned.bytes().await.unwrap().starts_with(b"\x1f\x8b"));

        let branch = mirror.archive("main").await;
        assert_eq!(branch.status(), 200);
        assert_eq!(branch.headers()["cache-control"], "no-cache");
        assert_eq!(branch.headers()["content-type"], "application/gzip");
        let fresh = reqwest::Client::new()
            .get(branch.url().clone())
            .header("if-none-match", branch.headers()["etag"].clone())
            .send()
            .await
            .unwrap();
        assert_eq!(fresh.status(), 304);
        assert_eq!(fresh.headers()["etag"], branch.headers()["etag"]);
        assert!(branch.bytes().await.unwrap().starts_with(b"\x1f\x8b"));

        let zip = mirror
            .call(
                "org.tangled.temp.git.getArchive",
                &[
                    ("repo", REPO),
                    ("ref", "main"),
                    ("prefix", "src"),
                    ("format", "zip"),
                ],
            )
            .await;
        assert_eq!(zip.status(), 200);
        assert_eq!(zip.headers()["content-type"], "application/zip");
        assert!(zip.bytes().await.unwrap().starts_with(b"PK\x03\x04"));
    }

    #[tokio::test]
    async fn a_blob_is_only_named_for_saving_when_asked_to_download() {
        let mirror = mirror().await;
        let response = mirror.blob("file.txt", None).await;
        assert_eq!(response.status(), 200);
        assert!(response.headers().get("content-disposition").is_none());

        let response = mirror.blob("file.txt", Some("true")).await;
        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers()["content-disposition"],
            "attachment; filename=\"file.txt\""
        );
        assert_eq!(response.text().await.unwrap(), "2\n");

        let response = mirror.blob("file.txt", Some("false")).await;
        assert!(response.headers().get("content-disposition").is_none());
    }

    #[tokio::test]
    async fn svg_blobs_should_be_behind_sandbox() {
        let mirror = mirror().await;
        let response = mirror.blob("logo.svg", None).await;
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["content-type"], "image/svg+xml");
        assert_eq!(
            response.headers()["content-security-policy"],
            super::SANDBOX_CSP
        );
        assert_eq!(response.headers()["x-content-type-options"], "nosniff");
    }

    #[tokio::test]
    async fn a_downloaded_blob_is_named_by_its_basename_with_an_encoded_form() {
        let mirror = mirror().await;
        let response = mirror
            .blob("dir/odd \"na\\me\u{e9}.txt", Some("true"))
            .await;
        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers()["content-disposition"],
            "attachment; filename=\"odd _na_me_.txt\"; filename*=utf-8''odd%20%22na%5Cme%C3%A9.txt"
        );
    }

    #[tokio::test]
    async fn a_flag_like_or_missing_revision_is_rejected() {
        let mirror = mirror().await;
        let first = &mirror.commits[0];
        let response = mirror.patch("--output=/tmp/x", first).await;
        assert_eq!(response.status(), 400);
        assert_eq!(error_name(response).await, "InvalidRequest");
        let response = mirror.get(&[("repo", REPO), ("from", first)]).await;
        assert_eq!(response.status(), 400);
    }
}
