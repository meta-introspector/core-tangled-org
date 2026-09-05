use std::collections::BTreeMap;
use std::sync::Arc;

use knot_cob::{Change, ChangePayload, Checkpoint, CobError, CobId, CobStore, Evaluate};
use knot_cobs::{CollaboratorsCob, GrantChange, MembersCob, Offer, Roll};
use knot_git::Repo;
use knot_record::chain::{self, ChainError, CommitChunk};
use knot_record::{InviteRecord, RecordError};
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{AccountDid, MstKey, RecordBody, RecordCollection, RepoDid, UnixSeconds};

use crate::XrpcState;

pub use knot_record::{COLLABORATOR_INVITE_COLLECTION, MEMBER_INVITE_COLLECTION};

pub async fn upkeep<E>(
    store: &CobStore<'_>,
    object: CobId,
    did: &RepoDid,
    collection: &'static str,
    signer: &dyn Signer,
    emit: &mut dyn knot_record::chain::Emit,
    now: UnixSeconds,
) -> Result<Vec<CommitChunk>, EnableError>
where
    E: Checkpoint + Evaluate<State = Roll>,
    E::Change: ChangePayload + GrantChange + Clone,
{
    let repo = store.repo();
    let typed = RecordCollection::new(collection).expect("Invite collection is valid nsid");
    let keyed = keyed(live_records::<E>(store, object, collection)?, &typed)?;
    let chunks = match (chain::tip(repo)?, keyed.is_empty()) {
        (None, true) => Vec::new(),
        (None, false) => chain::materialize(repo, did, &keyed, signer, emit, now).await?,
        (Some(_), _) => chain::sync(repo, did, &typed, &keyed, signer, emit, now).await?,
    };
    Ok(chunks)
}

pub fn sync_roll<E>(
    repo: &Repo,
    did: &RepoDid,
    collection: &'static str,
    signer: &dyn Signer,
    emit: &mut dyn knot_record::chain::Emit,
    now: UnixSeconds,
) -> Result<Vec<CommitChunk>, EnableError>
where
    E: Checkpoint + Evaluate<State = Roll>,
    E::Change: ChangePayload + GrantChange + Clone,
{
    let store = CobStore::new(repo);
    match store.list::<E>().map_err(EnableError::Cob)?.as_slice() {
        [object] => futures::executor::block_on(upkeep::<E>(
            &store, *object, did, collection, signer, emit, now,
        )),
        split => {
            tracing::warn!(
                objects = split.len(),
                repo = did.as_str(),
                "roll split across collaborative objects leaves its invite records unsynced"
            );
            Ok(Vec::new())
        }
    }
}

pub fn sync_and_publish<E, H, C>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    did: &RepoDid,
    collection: &'static str,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> usize
where
    E: Checkpoint + Evaluate<State = Roll>,
    E::Change: ChangePayload + GrantChange + Clone,
    H: HttpTransport,
    C: Clock,
{
    let mut emit = crate::firehose::FirehoseEmit::new(&state.firehose, did, now);
    let chunks = match sync_roll::<E>(git, did, collection, signer, &mut emit, now)
        .and_then(|chunks| emit.finish().map(|()| chunks).map_err(EnableError::from))
    {
        Ok(chunks) => chunks,
        Err(error) => {
            tracing::error!(
                repo = did.as_str(),
                %error,
                "chain fell out of step with roll, next write, or restart, resyncs that mr chain"
            );
            return 0;
        }
    };
    if chunks.first().is_some_and(|first| first.prev_rev.is_none()) {
        let last = chunks
            .last()
            .expect("a non-empty chunk list has a last chunk");
        crate::firehose::publish_sync(&state.firehose, did, &last.rev, &last.commit, now);
    }
    chunks.len()
}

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

pub fn enable_surfaces<H: HttpTransport, C: Clock>(state: &Arc<XrpcState<H, C>>) {
    let now = state.now();
    let signer = match state.secrets.signer(&state.knot_did) {
        Ok(signer) => signer,
        Err(error) => {
            tracing::error!(%error, "the signing key wouldn't load, so the atproto surfaces stay off");
            return;
        }
    };
    let knot_did =
        RepoDid::new(state.knot_did.as_str()).expect("Knot's did heads the members chain");
    let mut commits = 0;
    {
        let _guard = state.cob_locks.meta();
        match Repo::open(&state.meta_path) {
            Ok(meta) => {
                commits += sync_and_publish::<MembersCob, H, C>(
                    state,
                    &meta,
                    &knot_did,
                    MEMBER_INVITE_COLLECTION,
                    &signer,
                    now,
                );
                announce_unframed(state, &meta, &knot_did, now);
            }
            Err(error) => tracing::error!(%error, "the members chain failed to enable"),
        }
    }
    for did in state.index.hosted_repos() {
        match state.layout.open(&did) {
            Ok(git) => {
                {
                    let _guard = state.cob_locks.repo(&did);
                    commits += sync_and_publish::<CollaboratorsCob, H, C>(
                        state,
                        &git,
                        &did,
                        COLLABORATOR_INVITE_COLLECTION,
                        &signer,
                        now,
                    );
                    announce_unframed(state, &git, &did, now);
                }
                commits += crate::refrecords::sync_refs(
                    state,
                    &git,
                    &did,
                    &[],
                    None,
                    &knot_types::PushOptions::default(),
                );
            }
            Err(error) => {
                tracing::warn!(repo = did.as_str(), %error, "a collaborator chain failed to enable")
            }
        }
    }
    tracing::info!(commits, "atproto surfaces enabled");
}
fn keyed(
    records: BTreeMap<AccountDid, RecordBody>,
    collection: &RecordCollection,
) -> Result<BTreeMap<MstKey, RecordBody>, EnableError> {
    records
        .into_iter()
        .map(|(subject, body)| {
            MstKey::new(format!("{}/{}", collection.as_str(), subject))
                .map(|key| (key, body))
                .map_err(|_| EnableError::KeyTooLong(subject.to_string()))
        })
        .collect()
}

fn live_records<E>(
    store: &CobStore<'_>,
    object: CobId,
    collection: &'static str,
) -> Result<BTreeMap<AccountDid, RecordBody>, EnableError>
where
    E: Checkpoint + Evaluate<State = Roll>,
    E::Change: ChangePayload + GrantChange + Clone,
{
    let delta = store.changes_since::<E>(object, None)?;
    let mut records = stored_records::<E::Change>(delta.changes)?;
    let (roll, _tip) = store.materialize::<E>(object).map_err(EnableError::Cob)?;
    roll.entries()
        .filter(|(_, entry)| entry.offer == Offer::Invited || entry.verified_at.is_some())
        .map(|(subject, entry)| {
            let record = InviteRecord::new(collection, entry.created_at, entry.added_by.clone())?;
            Ok::<_, EnableError>((subject.clone(), record.body()?))
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .for_each(|(subject, body)| {
            records.entry(subject).or_insert(body);
        });
    Ok(records)
}

fn stored_records<C: ChangePayload + GrantChange>(
    changes: Vec<Change>,
) -> Result<BTreeMap<AccountDid, RecordBody>, CobError> {
    changes.into_iter().try_fold(
        BTreeMap::new(),
        |mut records: BTreeMap<AccountDid, RecordBody>, change| {
            let op = C::decode(change.payload.as_bytes())?;
            match (op.effect(), change.record.into_body()) {
                (knot_cobs::Effect::Admit(_, grant), Some(body)) => {
                    records.insert(grant.subject.clone(), body);
                }
                (knot_cobs::Effect::Accept(accept), Some(body)) => {
                    records.insert(accept.subject.clone(), body);
                }
                (knot_cobs::Effect::Revoke(removal), _) => {
                    records.remove(removal);
                }
                (knot_cobs::Effect::Admit(_, _), None) | (knot_cobs::Effect::Accept(_), None) => {}
            }
            Ok(records)
        },
    )
}

#[derive(Debug, thiserror::Error)]
pub enum EnableError {
    #[error(transparent)]
    Cob(#[from] CobError),
    #[error(transparent)]
    Chain(#[from] ChainError),
    #[error(transparent)]
    Record(#[from] RecordError),
    #[error(transparent)]
    Frames(#[from] crate::firehose::UnstampedFrames),
    #[error(transparent)]
    Body(#[from] knot_types::RecordBodyError),
    #[error("invite key for {0} doesn't fit mst key. Its record can't sync")]
    KeyTooLong(String),
}
