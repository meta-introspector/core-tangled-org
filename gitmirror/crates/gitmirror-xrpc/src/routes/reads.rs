use std::collections::HashMap;
use std::time::Instant;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use gix::ObjectId;
use gix::bstr::ByteSlice as _;
use gix::objs::tree::EntryKind;
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_common::ToSmolStr;
use jacquard_common::types::did::Did;
use lexicons::org_tangled::temp::git::{get_blob, get_branch, get_entry, get_merge_base, get_tree};
use lexicons::sh_tangled::git::temp;
use sha2::{Digest as _, Sha256};
use tracing::warn;

use crate::routes::git::{GixSignature, allocation_limited};
use crate::{AppState, error::XrpcError, last_commit, metrics::BlockingKind, sniff};

const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const MUTABLE: &str = "private, no-store";

const BLOB_ETAG_DOMAIN: &str = "knotmirror.blob.v1";
const LARGE_BLOB: u64 = 1024 * 1024;

fn cache_control(refs: &[&str]) -> &'static str {
    if !refs.is_empty() && refs.iter().all(|r| ObjectId::from_hex(r.as_bytes()).is_ok()) {
        IMMUTABLE
    } else {
        MUTABLE
    }
}

fn cache_header(value: &'static str) -> [(header::HeaderName, &'static str); 1] {
    [(header::CACHE_CONTROL, value)]
}

fn open(state: &AppState, repo: &Did) -> Result<gix::Repository, XrpcError> {
    state.layout.open(repo).map_err(|e| XrpcError::RepoNotFound {
        detail: e.to_string(),
    })
}

fn open_capped(state: &AppState, repo: &Did, limit: u64) -> Result<gix::Repository, XrpcError> {
    gix::open_opts(
        state.layout.repo_path(repo),
        gix::open::Options::default()
            .config_overrides([format!("gitoxide.objects.allocLimit={limit}")]),
    )
    .map_err(|e| XrpcError::RepoNotFound {
        detail: e.to_string(),
    })
}

fn resolve_commit(repo: &gix::Repository, refspec: &str) -> Result<ObjectId, XrpcError> {
    if refspec.is_empty() || refspec.contains('\0') || refspec.starts_with('-') {
        return Err(XrpcError::InvalidRequest(format!(
            "invalid ref spec {refspec:?}"
        )));
    }
    let not_found = |detail: String| XrpcError::RefNotFound {
        rev: refspec.to_owned(),
        detail,
    };
    let id = match repo.rev_parse_single(refspec.as_bytes()) {
        Ok(id) => id,
        Err(gix::revision::spec::parse::single::Error::RangedRev { spec }) => {
            return Err(XrpcError::InvalidRequest(format!(
                "ref must resolve to a single revision, got a range: {spec}"
            )));
        }
        Err(error) => return Err(not_found(error.to_string())),
    };
    id.object()
        .and_then(|object| object.peel_tags_to_end())
        .map_err(|e| not_found(e.to_string()))?
        .try_into_commit()
        .map(|commit| commit.id)
        .map_err(|_| not_found("revision does not point at a commit".to_owned()))
}

fn mode_of(kind: EntryKind) -> String {
    format!("{:07o}", kind as u16)
}

fn blob_size(repo: &gix::Repository, oid: ObjectId) -> Result<u64, XrpcError> {
    repo.find_header(oid)
        .map(|header| header.size())
        .map_err(|e| XrpcError::Internal(e.to_string()))
}

fn hydrate(repo: &gix::Repository, oid: ObjectId) -> Result<temp::Commit, XrpcError> {
    let internal = |e: &dyn std::fmt::Display| XrpcError::Internal(e.to_string());
    let commit = repo.find_commit(oid).map_err(|e| internal(&e))?;
    let decoded = commit.decode().map_err(|e| internal(&e))?;
    Ok(temp::Commit {
        hash: oid.to_smolstr(),
        tree: decoded.tree.to_smolstr(),
        author: GixSignature(decoded.author().map_err(|e| internal(&e))?)
            .try_into()
            .map_err(|e: anyhow::Error| internal(&e))?,
        committer: GixSignature(decoded.committer().map_err(|e| internal(&e))?)
            .try_into()
            .map_err(|e: anyhow::Error| internal(&e))?,
        message: decoded.message.to_smolstr(),
        extra_data: Default::default(),
    })
}

fn hydrate_all(
    repo: &gix::Repository,
    found: &HashMap<String, ObjectId>,
) -> HashMap<String, temp::Commit> {
    let mut commits: HashMap<ObjectId, temp::Commit> = HashMap::new();
    found
        .iter()
        .filter_map(|(name, oid)| {
            let commit = match commits.get(oid) {
                Some(commit) => commit.clone(),
                None => {
                    let commit = hydrate(repo, *oid)
                        .inspect_err(|error| warn!(?error, "could not read last commit"))
                        .ok()?;
                    commits.insert(*oid, commit.clone());
                    commit
                }
            };
            Some((name.clone(), commit))
        })
        .collect()
}

async fn last_commits(
    state: &AppState,
    repo: gix::Repository,
    head: ObjectId,
    tree_path: String,
    names: Vec<String>,
) -> Result<HashMap<String, temp::Commit>, XrpcError> {
    let pool = state.redis.clone();
    let cached = last_commit::load(pool.as_ref(), &head, &tree_path, &names).await;
    let missing: Vec<String> = names
        .into_iter()
        .filter(|name| !cached.contains_key(name))
        .collect();

    let deadline = Instant::now() + last_commit::BUDGET;
    let path = tree_path.clone();
    let (walked, hydrated) = crate::metrics::blocking(BlockingKind::Git, move || {
        let walked = last_commit::walk(&repo, head, &path, &missing, deadline);
        let mut found = cached;
        found.extend(walked.iter().map(|(name, oid)| (name.clone(), *oid)));
        (walked, hydrate_all(&repo, &found))
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))?;

    last_commit::store(pool.as_ref(), &head, &tree_path, &walked).await;
    Ok(hydrated)
}

pub(crate) async fn get_branch(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<get_branch::GetBranchRequest>,
) -> Result<XrpcResponse<get_branch::GetBranchRequest>, XrpcError> {
    tracing::Span::current().record("repo", args.repo.as_str());
    let repo = open(&state, &args.repo)?;
    let name = args.name.to_string();

    crate::metrics::blocking(BlockingKind::Git, move || {
        let missing = || XrpcError::BranchNotFound { name: name.clone() };
        let mut reference = repo
            .find_reference(format!("refs/heads/{name}").as_str())
            .map_err(|_| missing())?;
        let commit = reference.peel_to_commit().map_err(|_| missing())?;
        let decoded = commit
            .decode()
            .map_err(|e| XrpcError::Internal(e.to_string()))?;
        Ok(get_branch::GetBranchOutput {
            name: name.as_str().into(),
            hash: commit.id.to_smolstr(),
            message: decoded.message.to_smolstr(),
            author: GixSignature(
                decoded
                    .author()
                    .map_err(|e| XrpcError::Internal(e.to_string()))?,
            )
            .try_into()
            .map_err(|e: anyhow::Error| XrpcError::Internal(e.to_string()))?,
            extra_data: Default::default(),
        })
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))?
    .map(XrpcResponse)
}

pub(crate) async fn get_merge_base(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<get_merge_base::GetMergeBaseRequest>,
) -> Result<
    (
        [(header::HeaderName, &'static str); 1],
        XrpcResponse<get_merge_base::GetMergeBaseRequest>,
    ),
    XrpcError,
> {
    tracing::Span::current().record("repo", args.repo.as_str());
    let repo = open(&state, &args.repo)?;
    let cache = cache_control(&[args.base.as_ref(), args.head.as_ref()]);
    let (base_spec, head_spec) = (args.base.to_string(), args.head.to_string());

    let commit = crate::metrics::blocking(BlockingKind::Git, move || {
        let base = resolve_commit(&repo, &base_spec)?;
        let head = resolve_commit(&repo, &head_spec)?;
        match repo.merge_base(head, base) {
            Ok(id) => Ok(id.detach().to_smolstr()),
            Err(gix::repository::merge_base::Error::NotFound { .. }) => Err(XrpcError::NoMergeBase {
                base: base_spec,
                head: head_spec,
            }),
            Err(error) => Err(XrpcError::Internal(error.to_string())),
        }
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))??;

    Ok((
        cache_header(cache),
        XrpcResponse(get_merge_base::GetMergeBaseOutput {
            commit,
            extra_data: Default::default(),
        }),
    ))
}

fn split_path(path: &str) -> (String, String) {
    match path.rsplit_once('/') {
        Some((dir, name)) => (dir.to_owned(), name.to_owned()),
        None => (String::new(), path.to_owned()),
    }
}

fn submodule_at(
    repo: &gix::Repository,
    commit: ObjectId,
    path: &str,
) -> Result<Option<temp::Submodule>, XrpcError> {
    let Some(entry) = repo
        .find_commit(commit)
        .ok()
        .and_then(|commit| commit.tree().ok())
        .and_then(|tree| tree.lookup_entry_by_path(".gitmodules").ok().flatten())
    else {
        return Ok(None);
    };
    if !entry.mode().is_blob() {
        return Ok(None);
    }
    let object = entry
        .object()
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    let modules = gix::submodule::File::from_bytes(&object.data, None, &Default::default())
        .map_err(|e| XrpcError::Internal(e.to_string()))?;

    let names: Vec<_> = modules.names().map(ToOwned::to_owned).collect();
    for name in names {
        let name = name.as_bstr();
        let matches = modules
            .path(name)
            .ok()
            .is_some_and(|value| value.as_ref() == path.as_bytes());
        if !matches {
            continue;
        }
        let url = modules
            .url(name)
            .map_err(|e| XrpcError::Internal(e.to_string()))?;
        let branch = match modules.branch(name).ok().flatten() {
            Some(gix::submodule::config::Branch::Name(name)) => {
                Some(name.to_str_lossy().as_ref().into())
            }
            Some(gix::submodule::config::Branch::CurrentInSuperproject) => None,
            None => None,
        };
        return Ok(Some(temp::Submodule {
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
    ExtractXrpc(args): ExtractXrpc<get_entry::GetEntryRequest>,
) -> Result<
    (
        [(header::HeaderName, &'static str); 1],
        XrpcResponse<get_entry::GetEntryRequest>,
    ),
    XrpcError,
> {
    tracing::Span::current().record("repo", args.repo.as_str());
    let repo = open(&state, &args.repo)?;
    let refspec = args.r#ref.as_deref().unwrap_or("HEAD").to_owned();
    let cache = cache_control(&[&refspec]);
    let path = args.path.to_string();
    if path.is_empty() {
        return Err(XrpcError::InvalidRequest(
            "missing path parameter".to_owned(),
        ));
    }

    let (repo, head, mut output) = crate::metrics::blocking(BlockingKind::Git, move || {
        let head = resolve_commit(&repo, &refspec)?;
        let (kind, oid) = {
            let entry = repo
                .find_commit(head)
                .map_err(|e| XrpcError::Internal(e.to_string()))?
                .tree()
                .map_err(|e| XrpcError::Internal(e.to_string()))?
                .lookup_entry_by_path(&path)
                .map_err(|e| XrpcError::Internal(e.to_string()))?
                .ok_or_else(|| XrpcError::EntryNotFound { path: path.clone() })?;
            (entry.mode().kind(), entry.object_id())
        };
        let size = match kind {
            EntryKind::Tree | EntryKind::Commit => 0,
            _ => blob_size(&repo, oid)? as i64,
        };
        let submodule = match kind {
            EntryKind::Commit => submodule_at(&repo, head, &path)?,
            _ => None,
        };

        Ok::<_, XrpcError>((
            repo,
            head,
            get_entry::GetEntryOutput {
                name: split_path(&path).1.as_str().into(),
                mode: mode_of(kind).as_str().into(),
                oid: oid.to_smolstr(),
                size,
                last_commit: None,
                submodule,
                extra_data: Default::default(),
            },
        ))
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))??;

    let (dir, name) = split_path(&args.path);
    output.last_commit = last_commits(&state, repo, head, dir, vec![name.clone()])
        .await?
        .remove(&name);

    Ok((cache_header(cache), XrpcResponse(output)))
}

pub(crate) async fn get_tree(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<get_tree::GetTreeRequest>,
) -> Result<
    (
        [(header::HeaderName, &'static str); 1],
        XrpcResponse<get_tree::GetTreeRequest>,
    ),
    XrpcError,
> {
    tracing::Span::current().record("repo", args.repo.as_str());
    let repo = open(&state, &args.repo)?;
    let refspec = args.r#ref.as_deref().unwrap_or("HEAD").to_owned();
    let cache = cache_control(&[&refspec]);
    let tree_path = args.path.as_deref().unwrap_or("").trim_matches('/').to_owned();

    let path = tree_path.clone();
    let (repo, head, mut entries) = crate::metrics::blocking(BlockingKind::Git, move || {
        let head = resolve_commit(&repo, &refspec)?;
        let entries = {
        let root = repo
            .find_commit(head)
            .map_err(|e| XrpcError::Internal(e.to_string()))?
            .tree()
            .map_err(|e| XrpcError::Internal(e.to_string()))?;
        let subtree = if path.is_empty() {
            root
        } else {
            let entry = root
                .lookup_entry_by_path(&path)
                .map_err(|e| XrpcError::Internal(e.to_string()))?
                .filter(|entry| entry.mode().is_tree())
                .ok_or_else(|| XrpcError::PathNotFound { path: path.clone() })?;
            repo.find_tree(entry.object_id())
                .map_err(|_| XrpcError::PathNotFound { path: path.clone() })?
        };

        let mut entries: Vec<get_tree::TreeEntry> = Vec::new();
        for entry in subtree.iter() {
            let entry = entry.map_err(|e| XrpcError::Internal(e.to_string()))?;
            let kind = entry.mode().kind();
            let size = match kind {
                EntryKind::Tree | EntryKind::Commit => 0,
                _ => blob_size(&repo, entry.object_id())? as i64,
            };
            entries.push(get_tree::TreeEntry {
                name: entry.filename().to_str_lossy().as_ref().into(),
                mode: mode_of(kind).as_str().into(),
                size,
                last_commit: None,
                extra_data: Default::default(),
            });
        }
        entries
        };
        Ok::<_, XrpcError>((repo, head, entries))
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))??;

    let mut names: Vec<String> = vec![last_commit::DIR_KEY.to_owned()];
    names.extend(entries.iter().map(|entry| entry.name.to_string()));
    let mut found = last_commits(&state, repo, head, tree_path, names).await?;

    for entry in &mut entries {
        entry.last_commit = found.remove(entry.name.as_str());
    }

    Ok((
        cache_header(cache),
        XrpcResponse(get_tree::GetTreeOutput {
            entries,
            last_commit: found.remove(last_commit::DIR_KEY),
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
    headers: HeaderMap,
    ExtractXrpc(args): ExtractXrpc<get_blob::GetBlobRequest>,
) -> Result<Response, XrpcError> {
    tracing::Span::current().record("repo", args.repo.as_str());
    let limit = state.max_blob_bytes;
    let repo = open_capped(&state, &args.repo, limit)?;
    let refspec = args.r#ref.as_deref().unwrap_or("HEAD").to_owned();
    let cache = cache_control(&[&refspec]);
    let path = args.path.to_string();
    if path.is_empty() {
        return Err(XrpcError::InvalidRequest(
            "missing path parameter".to_owned(),
        ));
    }

    let lookup = path.clone();
    let contents = crate::metrics::blocking(BlockingKind::Git, move || {
        let head = resolve_commit(&repo, &refspec)?;
        let entry = repo
            .find_commit(head)
            .map_err(|e| XrpcError::Internal(e.to_string()))?
            .tree()
            .map_err(|e| XrpcError::Internal(e.to_string()))?
            .lookup_entry_by_path(&lookup)
            .map_err(|e| XrpcError::Internal(e.to_string()))?
            .filter(|entry| entry.mode().is_blob_or_symlink())
            .ok_or_else(|| XrpcError::FileNotFound {
                path: lookup.clone(),
            })?;

        let oid = entry.object_id();
        if blob_size(&repo, oid)? > limit {
            return Err(XrpcError::BlobTooLarge { limit });
        }
        repo.find_object(oid)
            .map(|object| object.data.clone())
            .map_err(|error| {
                if allocation_limited(&error) {
                    XrpcError::BlobTooLarge { limit }
                } else {
                    XrpcError::Internal(error.to_string())
                }
            })
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))??;

    if contents.len() as u64 > LARGE_BLOB {
        return Ok((
            StatusCode::OK,
            [
                (header::CACHE_CONTROL, cache.to_owned()),
                (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
                (header::CONTENT_LENGTH, contents.len().to_string()),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
            ],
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

    Ok((
        StatusCode::OK,
        [
            (header::CACHE_CONTROL, cache.to_owned()),
            (header::CONTENT_TYPE, content_type),
            (header::ETAG, etag),
            (header::CONTENT_LENGTH, contents.len().to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        ],
        contents,
    )
        .into_response())
}
