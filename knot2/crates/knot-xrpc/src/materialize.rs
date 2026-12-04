use std::collections::HashSet;
use std::sync::Arc;

use knot_acl::ReadGrant;
use knot_cob::{CheckpointedWriter, CobHome, CobStore};
use knot_cobs::{ManifestCob, Policy, RepoRegistryCob, Spindle};
use knot_git::Repo;
use knot_index::{Coverage, Resolved};
use knot_record::chain::{self, ChainError};
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{RepoDid, ServiceDid, UnixSeconds};

use crate::XrpcState;
use crate::refrecords::SpindleManifest;

type RegistryWriter = CheckpointedWriter<RepoRegistryCob>;

fn initialize_meta<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    did: &RepoDid,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<(), crate::grants::SyncError> {
    if chain::tip(git)?.is_none() {
        let feed = crate::firehose::feed_of(state, did);
        let mut emit = feed.emit(did, now);
        futures::executor::block_on(chain::initialize(git, did, signer, &mut *emit, now))?;
        emit.finish()?;
    }
    Ok(())
}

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
    let signer = match state.secrets.signer(&state.knot_did) {
        Ok(signer) => signer,
        Err(error) => {
            tracing::error!(%error, "the signing key wouldn't load, so the atproto surfaces stay off");
            return 1;
        }
    };
    let repos = state.index.hosted_repos();
    let mut waiting: HashSet<_> = reconcile_spindles(state, &repos, &signer, SpindlePass::Boot)
        .into_iter()
        .collect();
    let mut repaired = Vec::new();
    let mut failed = 0;

    let now = state.now();
    let knot_did = state.knot_repo.clone();
    let mut commits = 0;
    let mut policies = 0;
    let mut policy_writer = RegistryWriter::default();
    {
        let _guard = state.cob_locks.meta();
        match state.repos.open_meta(&state.knot_did) {
            Ok(meta) => {
                if let Err(error) = initialize_meta(state, &meta, &knot_did, &signer, now) {
                    tracing::error!(%error, "the knot's own chain failed to start");
                    failed += 1;
                }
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
    for did in repos {
        let grant = ReadGrant::internal(did.clone());
        match state.repos.open(&grant) {
            Ok(git) => {
                {
                    let _guard = state.cob_locks.repo(&did);
                    let (round, failure) = reconcile_social(state, &git, &grant, &signer, now);
                    commits += round;
                    failed += failure;
                    if failure == 0 && waiting.remove(&did) {
                        repaired.push(did.clone());
                    }
                    match reconcile_policy(state, &git, &grant, &signer, &mut policy_writer) {
                        Ok(appended) => policies += usize::from(appended),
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
    if policies > 0 && !refresh_registry(state) {
        failed += 1;
    }
    failed += waiting.len();
    failed += reconcile_spindles(state, &repaired, &signer, SpindlePass::Repaired).len();
    tracing::info!(commits, failed, policies, "atproto surfaces enabled");
    failed
}

fn refresh_registry<H: HttpTransport, C: Clock>(state: &XrpcState<H, C>) -> bool {
    let _guard = state.cob_locks.meta();
    state
        .index
        .refresh_registry()
        .inspect_err(|error| {
            tracing::warn!(%error, "the reconciled registry rows wouldn't refresh");
        })
        .is_ok()
}

pub fn retry_spindles<H: HttpTransport, C: Clock>(state: &Arc<XrpcState<H, C>>) -> bool {
    let pending = state.index.pending_spindles();
    if pending.is_empty() {
        return false;
    }
    if state.index.coverage().registry == Coverage::Warming && !refresh_registry(state) {
        return true;
    }
    let signer = match state.secrets.signer(&state.knot_did) {
        Ok(signer) => signer,
        Err(error) => {
            tracing::warn!(%error, "the signing key wouldn't load for the spindle retry");
            return true;
        }
    };
    !reconcile_spindles(state, &pending, &signer, SpindlePass::Retry).is_empty()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpindlePass {
    Boot,
    Repaired,
    Retry,
}

fn reconcile_spindles<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repos: &[RepoDid],
    signer: &dyn Signer,
    pass: SpindlePass,
) -> Vec<RepoDid> {
    let mut appended = Vec::new();
    let mut waiting = Vec::new();
    let mut writer = RegistryWriter::default();
    for did in repos {
        let _guard = state.cob_locks.repo(did);
        let grant = ReadGrant::internal(did.clone());
        let git = match state.repos.open(&grant) {
            Ok(git) => git,
            Err(error) => {
                tracing::warn!(repo = %did, %error, "the repo wouldn't open for spindle reconciliation");
                waiting.push(did.clone());
                continue;
            }
        };
        match reconcile_checked_spindle(state, &git, &grant, signer, pass, &mut writer) {
            Ok(true) => appended.push(did),
            Ok(false) => state.index.finish_spindle_backfill(did),
            Err(()) => waiting.push(did.clone()),
        }
    }
    if !appended.is_empty() {
        if refresh_registry(state) {
            for did in &appended {
                state.index.finish_spindle_backfill(did);
            }
        } else {
            waiting.extend(appended.iter().map(|did| (*did).clone()));
        }
    }
    if !repos.is_empty() {
        tracing::info!(
            repos = repos.len(),
            rows = appended.len(),
            pending = waiting.len(),
            "spindles reconciled"
        );
    }
    waiting
}

fn reconcile_checked_spindle<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    grant: &ReadGrant,
    signer: &dyn Signer,
    pass: SpindlePass,
    writer: &mut RegistryWriter,
) -> Result<bool, ()> {
    let did = grant.repo();
    let mut manifest = spindle_manifest(git, did)?;
    if !manifest_agrees(git, did, manifest.as_ref(), pass == SpindlePass::Repaired)? {
        if pass != SpindlePass::Retry
            || reconcile_social(state, git, grant, signer, state.now()).1 != 0
        {
            return Err(());
        }
        manifest = spindle_manifest(git, did)?;
        if !manifest_agrees(git, did, manifest.as_ref(), true)? {
            return Err(());
        }
    }
    reconcile_spindle_row(
        state,
        did,
        manifest.and_then(|manifest| manifest.spindle),
        signer,
        Some(writer),
    )
}

fn manifest_agrees(
    git: &Repo,
    did: &RepoDid,
    leaf: Option<&SpindleManifest>,
    repaired: bool,
) -> Result<bool, ()> {
    let agrees = || {
        let store = CobStore::new(git);
        let objects = store.list::<ManifestCob>()?;
        Ok::<_, knot_cob::CobError>(match objects.as_slice() {
            [] => leaf.is_none() || repaired,
            [object] => {
                let (manifest, _) = store.materialize::<ManifestCob>(*object)?;
                let version = manifest.object().and_then(|object| object.version());
                version.map(|version| version.cid()) == leaf.map(|leaf| leaf.cid)
            }
            _ => false,
        })
    };
    agrees().map_err(|error| {
        tracing::warn!(repo = %did, %error, "the manifest cob wouldn't read for spindle reconciliation");
    })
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
    writer: &mut RegistryWriter,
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
        Policy {
            owner,
            repo: did.clone(),
            policy: declared,
        },
        signer,
        state.now(),
        Some(writer),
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
    let declared = spindle_manifest(git, did)?.and_then(|manifest| manifest.spindle);
    reconcile_spindle_row(state, did, declared, signer, None)
}

fn spindle_manifest(git: &Repo, did: &RepoDid) -> Result<Option<SpindleManifest>, ()> {
    crate::refrecords::read_spindle_manifest(git).map_err(|error| {
        tracing::warn!(repo = %did, %error, "the manifest record wouldn't read for spindle reconciliation");
    })
}

fn reconcile_spindle_row<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    did: &RepoDid,
    declared: Option<ServiceDid>,
    signer: &dyn Signer,
    writer: Option<&mut RegistryWriter>,
) -> Result<bool, ()> {
    let owner = match (
        state.index.owner_of(did),
        state.index.registry_spindle_of(did),
    ) {
        (Resolved::Ready(Some(owner)), Resolved::Ready(current)) if current != declared => owner,
        (Resolved::Ready(Some(_)), Resolved::Ready(_)) | (Resolved::Ready(None), _) => {
            return Ok(false);
        }
        _ => return Err(()),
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
        Spindle {
            owner,
            repo: did.clone(),
            spindle: declared,
        },
        signer,
        state.now(),
        writer,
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
