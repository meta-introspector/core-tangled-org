use std::collections::BTreeSet;
use std::io::Write as _;
use std::sync::Arc;

use futures::StreamExt as _;
use knot_record::pull::{PATCH_COLLECTION, patch_collection};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{Oid, RecordAddress, RecordRkey, RepoDid};
use tokio_util::sync::CancellationToken;

use crate::error::XrpcError;
use crate::{XrpcState, run_blocking};

// "<rkey> <head>" per line. a patch head listed here is never retried
const FAILED: &str = "tangled.keep.failed";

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
    let repos: Vec<RepoDid> = state
        .index
        .native_repos()
        .into_iter()
        .filter(|repo| {
            state
                .layout
                .repo_path(repo)
                .is_ok_and(|path| path.join(crate::handover::SETTLED).exists())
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
    let unpinned = match unpinned(state, repo).await {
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
        match pin(state, repo, &patch).await {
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
                remember_failure(state, repo, &patch)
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
    repo: &RepoDid,
) -> Result<Vec<Unpinned>, XrpcError> {
    let state = Arc::clone(state);
    let repo = repo.clone();
    run_blocking(move || {
        let path = state
            .layout
            .repo_path(&repo)
            .map_err(|error| XrpcError::internal(error.to_string()))?;
        let failed = std::fs::read_to_string(path.join(FAILED)).unwrap_or_default();
        let failed: BTreeSet<&str> = failed.lines().collect();
        let found = crate::atproto::AtprotoRepo {
            did: repo.clone(),
            repo: state.layout.open(&repo)?,
        };
        let mut unpinned = Vec::new();
        for (rkey, value) in crate::atproto::records_in(&found, PATCH_COLLECTION)? {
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
    repo: &RepoDid,
    patch: &Unpinned,
) -> Result<bool, PinError> {
    let head = patch.head;
    let local = {
        let state = Arc::clone(state);
        let repo = repo.clone();
        run_blocking(move || Ok(state.layout.open(&repo)?.contains(head)))
            .await
            .map_err(PinError::Retry)?
    };
    if !local {
        let Some(fork) = &patch.fork else {
            return Err(PinError::Gone(XrpcError::not_found(format!(
                "the head {head} isn't in this repo and the patch has no fork to fetch it from"
            ))));
        };
        crate::forks::fetch_commit(state, repo, fork, head)
            .await
            .map_err(PinError::Retry)?;
    }
    let state = Arc::clone(state);
    let repo = repo.clone();
    let address = patch.address.clone();
    run_blocking(move || {
        let _guard = state.cob_locks.repo(&repo);
        let git = state.layout.open(&repo)?;
        git.find_commit(head)?;
        git.set_reference(&crate::git::keep_ref(&repo, &address, head)?, head)?;
        Ok(!local)
    })
    .await
    .map_err(PinError::Retry)
}

fn remember_failure<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
    patch: &Unpinned,
) -> std::io::Result<()> {
    let path = state
        .layout
        .repo_path(repo)
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    writeln!(
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path.join(FAILED))?,
        "{} {}",
        patch.address.rkey().as_str(),
        patch.head
    )
}
