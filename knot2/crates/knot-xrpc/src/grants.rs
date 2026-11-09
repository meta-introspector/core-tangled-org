use std::sync::Arc;

use knot_acl::ReadGrant;
use knot_git::Repo;
use knot_index::{Entry, Resolved};
use knot_record::chain;
use knot_record::grant::{self, GrantCollection};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, RepoDid};

use crate::XrpcState;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Chain(#[from] chain::ChainError),
    #[error(transparent)]
    Frames(#[from] crate::firehose::UnstampedFrames),
    #[error("the signing key wouldn't load for a grant sync: {0}")]
    Key(#[from] knot_secrets::SecretsError),
}

fn sync_grants_for<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    did: &RepoDid,
    entries: Resolved<Vec<(AccountDid, Entry)>>,
    collection: GrantCollection,
) -> Result<usize, SyncError> {
    let entries = match entries {
        Resolved::Ready(entries) => entries,
        Resolved::Warming => {
            tracing::warn!(
                surface = collection.surface(),
                "the projection is warming, so its records stay as they are rather than \
                 syncing an empty grant list"
            );
            return Ok(0);
        }
    };
    let now = state.now();
    let signer = state.secrets.signer(&state.knot_did)?;
    let records = chain::in_tree(grant::bodies(
        entries
            .iter()
            .map(|(subject, entry)| (subject, entry.created_at)),
        collection,
    ));
    let feed = crate::firehose::feed_of(state, did);
    let mut emit = feed.emit(did, now);
    let chunks = futures::executor::block_on(chain::settle(
        git,
        did,
        std::slice::from_ref(&collection.records()),
        &records,
        &signer,
        &mut *emit,
        now,
    ))?;
    emit.finish()?;
    Ok(chunks.len())
}

pub(crate) fn sync_members<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    meta: &Repo,
) -> Result<usize, SyncError> {
    sync_grants_for(
        state,
        meta,
        &state.knot_repo,
        state.index.member_entries(),
        GrantCollection::Member,
    )
}

// `leaving` comes off the records before its grant does, since indexers decide who reads from them
pub(crate) fn sync_collaborators<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    repo: &RepoDid,
    leaving: Option<&AccountDid>,
) -> Result<usize, SyncError> {
    let entries = state.index.collaborator_entries(repo).map(|entries| {
        entries
            .into_iter()
            .filter(|(subject, _)| Some(subject) != leaving)
            .collect()
    });
    sync_grants_for(state, git, repo, entries, GrantCollection::Collaborator)
}

pub(crate) fn sync_blocks<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    meta: &Repo,
) -> Result<usize, SyncError> {
    sync_grants_for(
        state,
        meta,
        &state.knot_repo,
        state.index.blocklist_entries(),
        GrantCollection::Block,
    )
}

pub fn sweep_members<H: HttpTransport, C: Clock>(state: &Arc<XrpcState<H, C>>) {
    let _guard = state.cob_locks.meta();
    match state.repos.open_meta(&state.knot_did) {
        Ok(meta) => noted(sync_members(state, &meta), GrantCollection::Member),
        Err(error) => tracing::warn!(%error, "the grant sweep couldn't open the members chain"),
    }
}

pub fn sweep_collaborators<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) {
    let _guard = state.cob_locks.repo(repo);
    match state.repos.open(&ReadGrant::internal(repo.clone())) {
        Ok(git) => noted(
            sync_collaborators(state, &git, repo, None),
            GrantCollection::Collaborator,
        ),
        Err(error) => tracing::warn!(
            repo = repo.as_str(),
            %error,
            "the grant sweep couldn't open a collaborator chain"
        ),
    }
}

pub(crate) fn noted(outcome: Result<usize, SyncError>, collection: GrantCollection) {
    match outcome {
        Ok(0) => {}
        Ok(commits) => tracing::info!(
            commits,
            surface = collection.surface(),
            "grant records synced"
        ),
        Err(error) => tracing::warn!(
            %error,
            surface = collection.surface(),
            "grant records wouldn't sync, the grant list stays put, and a later grant write, \
             sweep, or restart retries"
        ),
    }
}
