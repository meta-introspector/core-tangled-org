use std::sync::Arc;

use knot_acl::ReadGrant;
use knot_cob::CobHome;
use knot_git::Repo;
use knot_index::Resolved;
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
            crate::firehose::feed_of(state, did).publish_sync(did, &tip.rev, &tip.commit, now)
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
    let mut policies = 0;
    let mut spindles = 0;
    {
        let _guard = state.cob_locks.meta();
        match state.repos.open_meta(&state.knot_did) {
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
        let grant = ReadGrant::internal(did.clone());
        match state.repos.open(&grant) {
            Ok(git) => {
                {
                    let _guard = state.cob_locks.repo(&did);
                    let (round, failure) = reconcile_social(state, &git, &grant, &signer, now);
                    commits += round;
                    failed += failure;
                    match reconcile_policy(state, &git, &grant, &signer) {
                        Ok(appended) => policies += usize::from(appended),
                        Err(()) => failed += 1,
                    }
                    match reconcile_spindle(state, &git, &did, &signer) {
                        Ok(appended) => spindles += usize::from(appended),
                        Err(()) => failed += 1,
                    }
                    crate::grants::noted(
                        crate::grants::sync_collaborators(state, &git, &did, None),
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
    if policies + spindles > 0 {
        match state.index.refresh_registry() {
            Ok(()) => {}
            Err(error) => {
                tracing::warn!(
                    %error,
                    "the registry projection wouldn't refresh after policy or spindle rows were reconciled"
                );
                failed += 1;
            }
        }
    }
    tracing::info!(
        commits,
        failed,
        policies,
        spindles,
        "atproto surfaces enabled"
    );
    failed
}

fn reconcile_social<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    grant: &ReadGrant,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> (usize, usize) {
    let did = grant.repo();
    match crate::social::reconcile(state, git, grant, signer, now) {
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

fn reconcile_policy<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    grant: &ReadGrant,
    signer: &dyn Signer,
) -> Result<bool, ()> {
    let did = grant.repo();
    let declared = match crate::social::declared_policy(state, git, grant, signer) {
        Ok(declared) => declared.unwrap_or(state.contribution_policy),
        Err(error) => {
            tracing::warn!(
                repo = did.as_str(),
                %error,
                "the manifest record wouldn't read at boot, so the registry's policy row stays put"
            );
            return Ok(false);
        }
    };
    let (owner, row) = match (
        state.index.owner_of(did),
        state.index.contribution_policy(did),
    ) {
        (Resolved::Ready(Some(owner)), Resolved::Ready(Some(row))) => (owner, row),
        (Resolved::Warming, _) | (_, Resolved::Warming) => {
            tracing::warn!(
                repo = did.as_str(),
                "the registry projection is still warming at boot, so the policy row stays put"
            );
            return Ok(false);
        }
        _ => {
            tracing::warn!(
                repo = did.as_str(),
                "the registry row for this repo went missing, so the policy row stays put"
            );
            return Ok(false);
        }
    };
    let current = row.policy();
    if current == declared {
        return Ok(false);
    }
    let meta = match state.repos.open_meta(&state.knot_did) {
        Ok(meta) => meta,
        Err(error) => {
            tracing::warn!(
                repo = did.as_str(),
                %error,
                "the meta repo wouldn't open, so the policy row stays put"
            );
            return Err(());
        }
    };
    let _guard = state.cob_locks.meta();
    match crate::repos::set_policy_in_registry(
        &meta,
        &CobHome::from(&state.knot_did),
        owner,
        did,
        declared,
        signer,
        state.now(),
    ) {
        Ok(()) => {
            tracing::info!(
                repo = did.as_str(),
                from = current.name(),
                to = declared.name(),
                "the registry's contribution policy row now follows the manifest record"
            );
            Ok(true)
        }
        Err(error) => {
            tracing::warn!(
                repo = did.as_str(),
                %error,
                "the registry's contribution policy row wouldn't follow the manifest record"
            );
            Err(())
        }
    }
}

// the outbox only sends to the spindle the registry lists. the registry row has to
// follow a manifest that points to a new one
pub(crate) fn reconcile_spindle<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    did: &RepoDid,
    signer: &dyn Signer,
) -> Result<bool, ()> {
    let declared = match crate::refrecords::get_repo_spindle(git) {
        Ok(declared) => declared,
        Err(error) => {
            tracing::warn!(
                repo = did.as_str(),
                %error,
                "the manifest record wouldn't read, so the registry's spindle row stays put"
            );
            return Ok(false);
        }
    };
    let owner = match (state.index.owner_of(did), state.index.spindle_of(did)) {
        (Resolved::Ready(Some(owner)), Resolved::Ready(current)) if current != declared => owner,
        (Resolved::Ready(Some(_)), Resolved::Ready(_)) => return Ok(false),
        _ => {
            tracing::warn!(
                repo = did.as_str(),
                "the registry projection is warming or lost this repo, so its spindle row stays put"
            );
            return Ok(false);
        }
    };
    let meta = state.repos.open_meta(&state.knot_did).map_err(|error| {
        tracing::warn!(
            repo = did.as_str(),
            %error,
            "the meta repo wouldn't open, so the spindle row stays put"
        );
    })?;
    let _guard = state.cob_locks.meta();
    let home = CobHome::from(&state.knot_did);
    match crate::repos::set_spindle_in_registry(
        &meta,
        &home,
        owner,
        did,
        declared,
        signer,
        state.now(),
    ) {
        Ok(()) => {
            tracing::info!(
                repo = did.as_str(),
                "the registry's spindle row now follows the manifest record"
            );
            Ok(true)
        }
        Err(error) => {
            tracing::warn!(
                repo = did.as_str(),
                %error,
                "the registry's spindle row wouldn't follow the manifest record"
            );
            Err(())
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
