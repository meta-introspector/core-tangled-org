use std::sync::Arc;

use knot_git::Repo;
use knot_record::chain::{self, ChainError};
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{RepoDid, UnixSeconds};

use crate::XrpcState;

fn announce_unframed<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    did: &RepoDid,
    now: UnixSeconds,
) {
    match chain::unframed_tip(git) {
        Ok(Some(tip)) => {
            crate::firehose::publish_sync(&state.firehose, did, &tip.rev, &tip.commit, now)
        }
        Ok(None) => {}
        Err(error) => tracing::warn!(
            repo = did.as_str(),
            %error,
            "a tip wouldn't read, so its sync frame is skipped"
        ),
    }
}

pub fn enable_surfaces<H: HttpTransport, C: Clock>(state: &Arc<XrpcState<H, C>>) -> usize {
    let now = state.now();
    let signer = match state.secrets.signer(&state.knot_did) {
        Ok(signer) => signer,
        Err(error) => {
            tracing::error!(%error, "the signing key wouldn't load, so the atproto surfaces stay off");
            return 1;
        }
    };
    let knot_did = state.knot_repo.clone();
    let mut commits = 0;
    let mut failed = 0;
    {
        let _guard = state.cob_locks.meta();
        match Repo::open(&state.meta_path) {
            Ok(meta) => {
                crate::grants::noted(
                    crate::grants::sync_members(state, &meta),
                    knot_record::grant::GrantCollection::Member,
                );
                crate::grants::noted(
                    crate::grants::sync_blocks(state, &meta),
                    knot_record::grant::GrantCollection::Block,
                );
                announce_unframed(state, &meta, &knot_did, now);
            }
            Err(error) => {
                tracing::error!(%error, "the members chain failed to enable");
                failed += 1;
            }
        }
    }
    for did in state.index.hosted_repos() {
        match state.layout.open(&did) {
            Ok(git) => {
                {
                    let _guard = state.cob_locks.repo(&did);
                    let (round, failure) = reconcile_social(state, &git, &did, &signer, now);
                    commits += round;
                    failed += failure;
                    crate::grants::noted(
                        crate::grants::sync_collaborators(state, &git, &did),
                        knot_record::grant::GrantCollection::Collaborator,
                    );
                    announce_unframed(state, &git, &did, now);
                }
                commits += crate::refrecords::sync_refs(state, &git, &did, &[]);
            }
            Err(error) => {
                tracing::warn!(repo = did.as_str(), %error, "a collaborator chain failed to enable");
                failed += 1;
            }
        }
    }
    tracing::info!(commits, failed, "atproto surfaces enabled");
    failed
}

fn reconcile_social<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    did: &RepoDid,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> (usize, usize) {
    match crate::social::reconcile(state, git, did, signer, now) {
        Ok(reconciled) => {
            if reconciled.commits > 0 {
                tracing::warn!(
                    repo = did.as_str(),
                    commits = reconciled.commits,
                    "social records had drifted from their projection and were reconciled at boot"
                );
            }
            (reconciled.commits, 0)
        }
        Err(error) => {
            tracing::error!(
                repo = did.as_str(),
                %error,
                "social records wouldn't reconcile at boot; the next restart retries"
            );
            (0, 1)
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EnableError {
    #[error(transparent)]
    Chain(#[from] ChainError),
    #[error(transparent)]
    Frames(#[from] crate::firehose::UnstampedFrames),
    #[error(transparent)]
    Body(#[from] knot_types::RecordBodyError),
}
