use std::collections::BTreeSet;
use std::sync::Arc;

use futures::StreamExt as _;
use knot_acl::ReadGrant;
use knot_record::pull::patch_collection;
use knot_runtime::{Clock, HttpTransport};
use knot_storage::{RepoKv as _, RepoKvKey, StorageError};
use knot_types::{Oid, RecordAddress, RecordRkey, RepoDid};
use tokio_util::sync::CancellationToken;

use crate::error::XrpcError;
use crate::{XrpcState, run_blocking};

struct Unpinned {
    address: RecordAddress,
    head: Oid,
    fork: Option<RepoDid>,
}

pub async fn run<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    shutdown: CancellationToken,
    width: usize,
) {
    let hosted = match state.index.hosted_repos() {
        Ok(hosted) => hosted,
        Err(error) => {
            tracing::error!(%error, "the keep sweep pinned nothing");
            return;
        }
    };
    let repos: Vec<RepoDid> = hosted
        .into_iter()
        .filter(|repo| {
            state
                .repo_kv(&ReadGrant::internal(repo.clone()))
                .is_ok_and(|kv| crate::has(&kv, RepoKvKey::HandoverDone))
        })
        .collect();
    tracing::info!(
        repos = repos.len(),
        "the keep sweep pins the head of every patch in the settled repos"
    );
    let total = repos.len();
    let (swept, pinned, failed) = futures::stream::iter(repos)
        .map(|repo| {
            let state = &state;
            let shutdown = &shutdown;
            async move {
                if shutdown.is_cancelled() {
                    return None;
                }
                Some(sweep_repo(state, &repo).await)
            }
        })
        .buffer_unordered(width)
        .fold((0, 0, 0), |(swept, pinned, failed), outcome| async move {
            let Some((repo_pinned, repo_failed)) = outcome else {
                return (swept, pinned, failed);
            };
            let swept = swept + 1;
            if swept % 100 == 0 {
                tracing::info!(swept, total, "the keep sweep is still going");
            }
            (swept, pinned + repo_pinned, failed + repo_failed)
        })
        .await;
    tracing::info!(swept, total, pinned, failed, "the keep sweep finished");
}

pub(crate) async fn sweep_repo<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) -> (usize, usize) {
    let grant = ReadGrant::internal(repo.clone());
    let unpinned = match unpinned(state, &grant).await {
        Ok(unpinned) => unpinned,
        Err(error) => {
            tracing::warn!(repo = %repo, %error, "the keep sweep couldn't read the repo's patches");
            return (0, 0);
        }
    };
    if unpinned.is_empty() {
        return (0, 0);
    }
    tracing::info!(repo = %repo, patches = unpinned.len(), "the keep sweep pins unpinned patch heads");
    let (mut pinned, mut failed) = (0, 0);
    for patch in unpinned {
        match pin(state, &grant, &patch).await {
            Ok(fetched) => {
                pinned += 1;
                tracing::info!(
                    repo = %repo,
                    patch = %patch.address.rkey().as_str(),
                    head = %patch.head,
                    fork = ?patch.fork.as_ref().map(RepoDid::as_str),
                    fetched,
                    "the keep sweep pinned a patch head"
                );
            }
            Err(PinError::Retry(error)) => {
                failed += 1;
                tracing::warn!(
                    repo = %repo,
                    patch = %patch.address.rkey().as_str(),
                    head = %patch.head,
                    %error,
                    "the keep sweep couldn't pin a patch head, so it'll try again on the next boot"
                );
            }
            Err(PinError::Gone(error)) => {
                failed += 1;
                tracing::warn!(
                    repo = %repo,
                    patch = %patch.address.rkey().as_str(),
                    head = %patch.head,
                    %error,
                    "the keep sweep can never pin this head, so it won't try again"
                );
                remember_failure(state, &grant, &patch)
                    .inspect_err(|error| {
                        tracing::error!(repo = %repo, %error, "the keep sweep couldn't record a failed head")
                    })
                    .ok();
            }
        }
    }
    tracing::info!(repo = %repo, pinned, failed, "the keep sweep finished the repo");
    (pinned, failed)
}

async fn unpinned<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    grant: &ReadGrant,
) -> Result<Vec<Unpinned>, XrpcError> {
    let state = Arc::clone(state);
    let grant = grant.clone();
    run_blocking(move || {
        let repo = grant.repo().clone();
        let kv = state
            .repo_kv(&grant)
            .map_err(|error| XrpcError::internal(error.to_string()))?;
        let failed = kv
            .get(RepoKvKey::KeepFailed)
            .ok()
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .unwrap_or_default();
        let failed: BTreeSet<&str> = failed.lines().collect();
        let found = crate::atproto::AtprotoRepo {
            did: repo.clone(),
            repo: state.repos.open(&grant)?,
            grant: Some(grant.clone()),
        };
        let mut unpinned = Vec::new();
        for (rkey, value) in
            crate::atproto::records_in(&state.repo_indexes, &found, &patch_collection())?
        {
            let Some(head) = value["head"]["oid"]
                .as_str()
                .and_then(|head| Oid::from_hex(head).ok())
            else {
                continue;
            };
            if failed.contains(format!("{} {head}", rkey.as_str()).as_str()) {
                continue;
            }
            let Ok(rkey) = RecordRkey::new(rkey.as_str()) else {
                continue;
            };
            let address = RecordAddress::new(patch_collection(), rkey);
            let name = crate::git::keep_ref(&repo, &address, head)?;
            if found.repo.find_ref(&name)? == Some(head) {
                continue;
            }
            let fork = value["source"]["repo"]
                .as_str()
                .and_then(|source| RepoDid::new(source).ok())
                .filter(|source| *source != repo);
            unpinned.push(Unpinned {
                address,
                head,
                fork,
            });
        }
        Ok(unpinned)
    })
    .await
}

enum PinError {
    Gone(XrpcError),
    Retry(XrpcError),
}

async fn pin<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    grant: &ReadGrant,
    patch: &Unpinned,
) -> Result<bool, PinError> {
    let head = patch.head;
    let local = {
        let state = Arc::clone(state);
        let grant = grant.clone();
        run_blocking(move || Ok(state.repos.open(&grant)?.contains(head)))
            .await
            .map_err(PinError::Retry)?
    };
    if !local {
        let Some(fork) = &patch.fork else {
            return Err(PinError::Gone(XrpcError::not_found(format!(
                "the head {head} isn't in this repo and the patch has no fork to fetch it from"
            ))));
        };
        crate::forks::fetch_commit(state, grant, fork, head)
            .await
            .map_err(PinError::Retry)?;
    }
    let state = Arc::clone(state);
    let grant = grant.clone();
    let address = patch.address.clone();
    run_blocking(move || {
        let repo = grant.repo();
        let _guard = state.cob_locks.repo(repo);
        let git = state.repos.open(&grant)?;
        git.peel_to_commit(head)?;
        git.set_reference(&crate::git::keep_ref(repo, &address, head)?, head)?;
        Ok(!local)
    })
    .await
    .map_err(PinError::Retry)
}

// "<rkey> <head>" per line. ie. don't retry if patch head is here
fn remember_failure<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    grant: &ReadGrant,
    patch: &Unpinned,
) -> Result<(), StorageError> {
    let kv = state
        .repo_kv(grant)
        .map_err(|error| StorageError::Backend(error.to_string()))?;
    let line = format!("{} {}\n", patch.address.rkey().as_str(), patch.head);
    kv.append(RepoKvKey::KeepFailed, line.as_bytes())
}
