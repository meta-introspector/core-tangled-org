mod backend;
mod change;
mod error;
mod graph;
#[cfg(feature = "instrument")]
pub mod instrument;
mod object;

pub use change::{Change, ChangePayload, CobHome, Emits, Payload, Record, decode_payload};
pub use error::{AddressMove, CobError, PayloadError};
pub use graph::{ChangeGraph, History};
use knot_types::{ActorId, ChangeId, CobId, TypeName};
pub use object::{
    Append, Authored, Authorize, Checkpoint, Evaluate, HistoryModel, KnotAuthored, Object,
    SnapshotStride, StateSize, WriteContext,
};

pub use backend::{
    CHECKPOINTS_PREFIX, COBS_PREFIX, checkpoint_ref_name, cob_ref_name, migrate_legacy_refs,
    parse_cob_ref,
};

const LEGACY_TYPE_ALIASES: [(&str, &str); 4] = [
    ("sh.tangled.knot.member", "org.tangled.knot.member"),
    ("sh.tangled.knot.block", "org.tangled.knot.block"),
    (
        "sh.tangled.knot.repoRegistry",
        "org.tangled.knot.repoRegistry",
    ),
    (
        "sh.tangled.repo.collaborator",
        "org.tangled.graph.collaborator",
    ),
];

pub(crate) fn legacy_type_of(modern: &TypeName) -> Option<TypeName> {
    LEGACY_TYPE_ALIASES
        .iter()
        .find(|(_, modern_name)| modern.as_str() == *modern_name)
        .and_then(|(legacy, _)| TypeName::new(*legacy).ok())
}

pub fn modernized_type_of(legacy: &TypeName) -> Option<TypeName> {
    LEGACY_TYPE_ALIASES
        .iter()
        .find(|(legacy_name, _)| legacy.as_str() == *legacy_name)
        .and_then(|(_, modern)| TypeName::new(*modern).ok())
}

pub(crate) fn accepts_change_type(expected: &TypeName, found: &TypeName) -> bool {
    found == expected || legacy_type_of(expected).is_some_and(|legacy| &legacy == found)
}

use std::collections::BTreeSet;

use knot_git::{Haves, RefUpdate, Repo, Wants};
use knot_runtime::Signer;
use knot_types::{Decision, Oid, RecordAddress, UnixSeconds};
use serde::Serialize;
use serde::de::DeserializeOwned;

const MAX_CAS_RETRIES: usize = 16;
const CHECKPOINT_GROWTH_DIVISOR: usize = 16;
// don't ask

knot_types::scalar_newtype! {
    pub(crate) struct Tail(usize);
}

impl Tail {
    fn after_append(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    fn reaches(self, stride: SnapshotStride) -> bool {
        self.0 >= stride.get()
    }
}

fn checkpoint_stride(snapshot_stride: SnapshotStride, size: StateSize) -> SnapshotStride {
    SnapshotStride::new(
        snapshot_stride
            .get()
            .max(size.get() / CHECKPOINT_GROWTH_DIVISOR)
            .clamp(1, backend::MAX_GRAPH_CHANGES),
    )
}

struct Recovered<S> {
    state: S,
    tip: ChangeId,
    tail: Tail,
}

pub struct CheckpointedWriter<E: Evaluate> {
    recovered: Option<(CobId, Recovered<E::State>)>,
}

impl<E: Evaluate> Default for CheckpointedWriter<E> {
    fn default() -> Self {
        Self { recovered: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Created {
    pub object: CobId,
    pub tip: ChangeId,
}

#[derive(Debug, Clone)]
pub struct Materialized<P> {
    pub change: P,
    pub record: Record,
}

impl<P> Materialized<P> {
    pub fn bare(change: P) -> Self {
        Self {
            change,
            record: Record::Bare,
        }
    }
}

pub struct Approved<'cx, C> {
    cx: &'cx WriteContext<'cx>,
    materialized: Materialized<C>,
}

impl<'cx, C: Authored> Approved<'cx, C> {
    pub fn signed_by(
        cx: &'cx WriteContext<'cx>,
        materialized: Materialized<C>,
    ) -> Result<Self, CobError> {
        let author = materialized.change.author();
        if author == cx.actor() {
            Ok(Self { cx, materialized })
        } else {
            Err(CobError::Impersonation {
                actor: cx.actor().clone(),
                author: author.clone(),
            })
        }
    }

    pub const fn context(&self) -> &'cx WriteContext<'cx> {
        self.cx
    }
}

#[derive(Debug)]
pub struct Delta {
    pub changes: Vec<Change>,
    pub tip: ChangeId,
}

const CHECKPOINT_FORMAT: u16 = 5;

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct CheckpointDigest(Oid);

fn checkpoint_digest<S: Serialize>(
    object: CobId,
    tip: ChangeId,
    state: &S,
) -> Result<CheckpointDigest, CobError> {
    let bytes = serde_ipld_dagcbor::to_vec(&(object, tip, state))
        .map_err(|error| CobError::Write(error.to_string()))?;
    let mut hasher = gix_hash::hasher(gix_hash::Kind::Sha1);
    hasher.update(&bytes);
    hasher
        .try_finalize()
        .map(|id| CheckpointDigest(Oid::from(id)))
        .map_err(|error| CobError::Write(error.to_string()))
}

fn encode_checkpoint<S: Serialize>(
    object: CobId,
    tip: ChangeId,
    state: &S,
) -> Result<Vec<u8>, CobError> {
    let digest = checkpoint_digest(object, tip, state)?;
    serde_ipld_dagcbor::to_vec(&(CHECKPOINT_FORMAT, object, tip, digest, state))
        .map_err(|error| CobError::Write(error.to_string()))
}

fn decode_checkpoint<S: DeserializeOwned + Serialize>(
    object: CobId,
    bytes: &[u8],
) -> Option<(ChangeId, S)> {
    let (version, decoded_object, tip, digest, state): (u16, CobId, ChangeId, CheckpointDigest, S) =
        serde_ipld_dagcbor::from_slice(bytes).ok()?;
    (version == CHECKPOINT_FORMAT).then_some(())?;
    (decoded_object == object).then_some(())?;
    (checkpoint_digest(object, tip, &state).ok()? == digest).then_some(())?;
    Some((tip, state))
}

pub struct CobStore<'r> {
    repo: &'r Repo,
}

impl<'r> CobStore<'r> {
    pub fn new(repo: &'r Repo) -> Self {
        Self { repo }
    }

    pub fn create<P: KnotAuthored>(
        &self,
        home: &CobHome,
        payload: &P,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
    ) -> Result<Created, CobError> {
        let bytes = payload.encode()?;
        Self::check_payload(payload, &Record::Bare, timestamp)?;
        self.create_from_bytes(
            home,
            &P::type_name(),
            &bytes,
            &Record::Bare,
            signer,
            timestamp,
        )
    }

    pub fn create_materialized<P: ChangePayload>(
        &self,
        home: &CobHome,
        payload: &Materialized<P>,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
    ) -> Result<Created, CobError> {
        let bytes = payload.change.encode()?;
        Self::check_payload(&payload.change, &payload.record, timestamp)?;
        self.create_from_bytes(
            home,
            &P::type_name(),
            &bytes,
            &payload.record,
            signer,
            timestamp,
        )
    }

    pub fn create_approved<E>(
        &self,
        home: &CobHome,
        approved: &Approved<'_, E::Change>,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
    ) -> Result<Created, CobError>
    where
        E: Authorize,
        E::Change: ChangePayload + Authored,
    {
        let cx = approved.context();
        match E::may_create(cx) {
            Decision::Allow => {
                self.create_materialized(home, &approved.materialized, signer, timestamp)
            }
            Decision::Deny => Err(CobError::CreateRejected {
                actor: cx.actor().clone(),
                type_name: E::Change::type_name(),
                permission: cx.permission(),
            }),
        }
    }

    pub fn append_approved<E>(
        &self,
        home: &CobHome,
        object: CobId,
        approved: &Approved<'_, E::Change>,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
    ) -> Result<ChangeId, CobError>
    where
        E: Authorize + Checkpoint,
        E::State: Serialize + DeserializeOwned,
        E::Change: ChangePayload + Authored + Clone,
    {
        let cx = approved.context();
        self.retrying_append::<E, CobError>(home, object, signer, timestamp, None, |state| {
            match E::may_append(cx, state, &approved.materialized.change) {
                Append::Allow => Ok(Some(approved.materialized.clone())),
                Append::Deny => Err(CobError::AppendRejected {
                    actor: cx.actor().clone(),
                    object,
                    permission: cx.permission(),
                }),
                Append::Stale { current } => Err(CobError::StaleRecord {
                    object,
                    uri: self
                        .root_address::<E::Change>(object)?
                        .ok_or(CobError::Unaddressed { object })?
                        .at_uri(cx.repo()),
                    current,
                }),
            }
        })
        .map(|tip| tip.expect("Approved append always yields its change"))
    }

    fn create_from_bytes(
        &self,
        home: &CobHome,
        type_name: &TypeName,
        bytes: &[u8],
        record: &Record,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
    ) -> Result<Created, CobError> {
        let tip = backend::write_change_with_record(
            home,
            self.repo,
            type_name,
            bytes,
            record,
            &[],
            None,
            signer,
            timestamp,
        )?;
        let object = CobId::new(tip.oid());
        let name = backend::cob_ref_name(type_name, object)?;
        match backend::resolve_tip(self.repo, type_name, object)? {
            Some(current) if current == tip.oid() => Ok(Created { object, tip }),
            Some(_) => Err(CobError::StaleTip {
                object,
                expected: tip,
            }),
            None => self
                .repo
                .update_ref(&RefUpdate::Create {
                    name,
                    new: tip.oid(),
                })
                .map(|()| Created { object, tip })
                .map_err(CobError::from),
        }
    }

    fn current_tip(&self, type_name: &TypeName, object: CobId) -> Result<ChangeId, CobError> {
        backend::resolve_tip(self.repo, type_name, object)?
            .map(ChangeId::new)
            .ok_or(CobError::NoSuchObject(object))
    }

    pub fn update<P: KnotAuthored>(
        &self,
        home: &CobHome,
        object: CobId,
        payload: &P,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
    ) -> Result<ChangeId, CobError> {
        let type_name = P::type_name();
        let expected = self.current_tip(&type_name, object)?;
        self.chain(
            home,
            object,
            &type_name,
            expected,
            std::iter::once((payload, &Record::Bare, timestamp)),
            signer,
        )
        .map(|tip| tip.expect("one change chains onto one tip"))
    }
    pub fn update_materialized<P: KnotAuthored>(
        &self,
        home: &CobHome,
        object: CobId,
        payload: &Materialized<P>,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
    ) -> Result<ChangeId, CobError> {
        let type_name = P::type_name();
        let expected = self.current_tip(&type_name, object)?;
        self.append_materialized(
            home, object, &type_name, expected, payload, signer, timestamp,
        )
    }

    pub fn extend<'p, P: KnotAuthored + 'p>(
        &self,
        home: &CobHome,
        object: CobId,
        changes: impl IntoIterator<Item = (&'p P, UnixSeconds)>,
        signer: &dyn Signer,
    ) -> Result<Option<ChangeId>, CobError> {
        let type_name = P::type_name();
        let expected = self.current_tip(&type_name, object)?;
        self.chain(
            home,
            object,
            &type_name,
            expected,
            changes
                .into_iter()
                .map(|(payload, timestamp)| (payload, &Record::Bare, timestamp)),
            signer,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn append_materialized<P: ChangePayload>(
        &self,
        home: &CobHome,
        object: CobId,
        type_name: &TypeName,
        expected: ChangeId,
        payload: &Materialized<P>,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
    ) -> Result<ChangeId, CobError> {
        self.chain(
            home,
            object,
            type_name,
            expected,
            std::iter::once((&payload.change, &payload.record, timestamp)),
            signer,
        )
        .map(|tip| tip.expect("one change chains onto one tip"))
    }

    fn check_payload<P: ChangePayload>(
        payload: &P,
        record: &Record,
        timestamp: UnixSeconds,
    ) -> Result<(), CobError> {
        Self::check_collection(payload)?;
        Self::check_stamp(payload, timestamp)?;
        Self::check_claim(payload, record)
    }

    fn check_collection<P: ChangePayload>(payload: &P) -> Result<(), CobError> {
        match (payload.address(), P::collection()) {
            (Some(found), Some(collection)) if *found.collection() != collection => {
                Err(CobError::AddressForeign {
                    type_name: P::type_name(),
                    found,
                })
            }
            _ => Ok(()),
        }
    }

    fn check_stamp<P: ChangePayload>(payload: &P, timestamp: UnixSeconds) -> Result<(), CobError> {
        match payload.stamped_at() {
            Some(stamped) if stamped != timestamp => Err(CobError::StampMoved {
                stamped,
                signed: timestamp,
            }),
            _ => Ok(()),
        }
    }

    fn check_claim<P: ChangePayload>(payload: &P, record: &Record) -> Result<(), CobError> {
        match (payload.emits(), record) {
            (Emits::Version(declared), Record::Version(body)) => {
                let found = body.cid();
                if found == declared {
                    Ok(())
                } else {
                    Err(CobError::RecordMisclaimed { declared, found })
                }
            }
            (Emits::Version(declared), Record::Bare | Record::Tombstone) => {
                Err(CobError::RecordUnwritten { declared })
            }
            (Emits::Tombstone, Record::Tombstone) => Ok(()),
            (Emits::Tombstone, Record::Bare | Record::Version(_)) => {
                Err(CobError::TombstoneUnwritten)
            }
            (Emits::Unclaimed, Record::Tombstone) => Err(CobError::TombstoneUnclaimed),
            (Emits::Unclaimed, Record::Bare | Record::Version(_)) => Ok(()),
        }
    }

    pub fn root_address<P: ChangePayload>(
        &self,
        object: CobId,
    ) -> Result<Option<RecordAddress>, CobError> {
        let root = backend::read_change(self.repo, ChangeId::new(object.oid()))?;
        Ok(P::decode(root.payload())?.address())
    }

    fn check_address<P: ChangePayload>(&self, object: CobId, payload: &P) -> Result<(), CobError> {
        let Some(found) = payload.address() else {
            return Ok(());
        };
        match self.root_address::<P>(object)? {
            Some(expected) if expected == found => Ok(()),
            Some(expected) => Err(CobError::AddressMoved(Box::new(error::AddressMove {
                object,
                expected,
                found,
            }))),
            None => Err(CobError::AddressAdded { object, found }),
        }
    }

    fn chain<'p, P: ChangePayload + 'p>(
        &self,
        home: &CobHome,
        object: CobId,
        type_name: &TypeName,
        expected: ChangeId,
        changes: impl IntoIterator<Item = (&'p P, &'p Record, UnixSeconds)>,
        signer: &dyn Signer,
    ) -> Result<Option<ChangeId>, CobError> {
        let written = match changes.into_iter().try_fold(
            Vec::<ChangeId>::new(),
            |mut written, (payload, record, timestamp)| {
                let parent = written.last().copied().unwrap_or(expected);
                let write = || -> Result<ChangeId, CobError> {
                    Self::check_payload(payload, record, timestamp)?;
                    self.check_address::<P>(object, payload)?;
                    let bytes = payload.encode()?;
                    backend::write_change_with_record(
                        home,
                        self.repo,
                        type_name,
                        &bytes,
                        record,
                        &[parent],
                        Some(object),
                        signer,
                        timestamp,
                    )
                };
                match write() {
                    Ok(tip) => {
                        written.push(tip);
                        Ok(written)
                    }
                    Err(error) => Err(Box::new((written, error))),
                }
            },
        ) {
            Ok(written) => written,
            Err(boxed) => {
                let (partial, error) = *boxed;
                self.discard(type_name, object, expected, &partial)?;
                return Err(error);
            }
        };
        written.last().copied().map_or(Ok(None), |tip| {
            self.publish(type_name, object, expected, tip, &written)
                .map(Some)
        })
    }

    fn publish(
        &self,
        type_name: &TypeName,
        object: CobId,
        expected: ChangeId,
        tip: ChangeId,
        written: &[ChangeId],
    ) -> Result<ChangeId, CobError> {
        let name = backend::cob_ref_name(type_name, object)?;
        match self.repo.update_ref(&RefUpdate::Update {
            name,
            old: expected.oid(),
            new: tip.oid(),
        }) {
            Ok(()) => Ok(tip),
            Err(error) => {
                let actual = backend::resolve_tip(self.repo, type_name, object)?;
                self.discard(type_name, object, expected, written)?;
                match actual {
                    actual if actual != Some(expected.oid()) => {
                        Err(CobError::StaleTip { object, expected })
                    }
                    _ => Err(CobError::Git(error)),
                }
            }
        }
    }

    fn discard(
        &self,
        type_name: &TypeName,
        object: CobId,
        expected: ChangeId,
        written: &[ChangeId],
    ) -> Result<(), CobError> {
        if written.is_empty() {
            return Ok(());
        }
        // Originally I was gonna just delete `written` entirely but
        // a simulatenous writing loser has the same literal OId(s) as the winner by nature,
        // so let's not rip those out of what *is* actually valid history.
        let published = self.published_since(type_name, object, expected)?;
        Ok(written
            .iter()
            .filter(|change| !published.contains(&change.oid()))
            .try_for_each(|change| self.repo.remove_loose_object(change.oid()))?)
    }

    fn published_since(
        &self,
        type_name: &TypeName,
        object: CobId,
        expected: ChangeId,
    ) -> Result<BTreeSet<Oid>, CobError> {
        let Some(current) = backend::resolve_tip(self.repo, type_name, object)? else {
            return Ok(BTreeSet::new());
        };
        if current == expected.oid() {
            return Ok(BTreeSet::new());
        }
        let have = [expected.oid()];
        Ok(self
            .repo
            .rev_list(Wants::new(&[current]), Haves::new(&have))?
            .into_iter()
            .collect())
    }

    #[cfg(test)]
    pub fn update_with<E, D>(
        &self,
        home: &CobHome,
        object: CobId,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
        decide: impl Fn(&E::State) -> Result<E::Change, D>,
    ) -> Result<ChangeId, D>
    where
        E: Evaluate,
        E::Change: KnotAuthored,
        D: From<CobError>,
    {
        self.update_maybe::<E, D>(home, object, signer, timestamp, |state| {
            decide(state).map(Some)
        })
        .map(|tip| tip.expect("update_with always yields change to append"))
    }

    #[cfg(test)]
    pub fn update_maybe<E, D>(
        &self,
        home: &CobHome,
        object: CobId,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
        decide: impl Fn(&E::State) -> Result<Option<E::Change>, D>,
    ) -> Result<Option<ChangeId>, D>
    where
        E: Evaluate,
        E::Change: KnotAuthored,
        D: From<CobError>,
    {
        let type_name = E::Change::type_name();
        let attempt = || -> Result<Option<Option<ChangeId>>, D> {
            let (graph, expected) = backend::load_graph(
                self.repo,
                &type_name,
                object,
                E::HISTORY,
                backend::MAX_GRAPH_CHANGES,
            )?;
            let (state, _history) = object::evaluate::<E>(graph, &type_name)?;
            match decide(&state)? {
                None => Ok(Some(None)),
                Some(change) => {
                    match self.append_materialized(
                        home,
                        object,
                        &type_name,
                        expected,
                        &Materialized::bare(change),
                        signer,
                        timestamp,
                    ) {
                        Ok(id) => Ok(Some(Some(id))),
                        Err(CobError::StaleTip { .. }) => Ok(None),
                        Err(other) => Err(D::from(other)),
                    }
                }
            }
        };
        (0..MAX_CAS_RETRIES)
            .find_map(|_| attempt().transpose())
            .unwrap_or_else(|| Err(D::from(CobError::Contended(object))))
    }

    #[cfg(test)]
    pub fn graph<E: Evaluate>(&self, object: CobId) -> Result<ChangeGraph, CobError> {
        Ok(backend::load_graph(
            self.repo,
            &E::Change::type_name(),
            object,
            E::HISTORY,
            backend::MAX_GRAPH_CHANGES,
        )?
        .0)
    }

    pub fn get<E: Evaluate>(&self, object: CobId) -> Result<Object<E::State>, CobError> {
        let type_name = E::Change::type_name();
        let (graph, _tip) = backend::load_graph(
            self.repo,
            &type_name,
            object,
            E::HISTORY,
            backend::MAX_GRAPH_CHANGES,
        )?;
        let (state, history) = object::evaluate::<E>(graph, &type_name)?;
        Ok(Object::new(object, type_name, state, history))
    }

    pub fn verify<E: Evaluate>(
        &self,
        home: &CobHome,
        object: CobId,
        owner: &ActorId,
    ) -> Result<(), CobError> {
        let type_name = E::Change::type_name();
        let tip = self.current_tip(&type_name, object)?;
        self.verify_type_from_tip(home, &type_name, object, tip, E::HISTORY, owner)
    }

    pub fn verify_type_from_tip(
        &self,
        home: &CobHome,
        type_name: &TypeName,
        object: CobId,
        tip: ChangeId,
        history: HistoryModel,
        owner: &ActorId,
    ) -> Result<(), CobError> {
        let changes = backend::collect(self.repo, tip, object, backend::MAX_GRAPH_CHANGES, None)?;
        backend::check_full_shape(&changes, object, history)?;
        changes.values().try_for_each(|change| {
            if !accepts_change_type(type_name, &change.type_name) {
                return Err(CobError::UnexpectedChangeType {
                    change: change.id,
                    expected: type_name.clone(),
                    found: change.type_name.clone(),
                });
            }
            change
                .verify(home, owner, Some(object))
                .then_some(())
                .ok_or(CobError::UnverifiedChange { change: change.id })
        })
    }

    pub fn list<E: Evaluate>(&self) -> Result<Vec<CobId>, CobError> {
        backend::list_objects(self.repo, &E::Change::type_name())
    }

    pub fn cobs(&self) -> Result<Vec<(TypeName, CobId)>, CobError> {
        backend::list_cobs(self.repo)
    }

    pub fn changes_of(
        &self,
        type_name: &TypeName,
        object: CobId,
        history: HistoryModel,
        since: Option<ChangeId>,
    ) -> Result<Delta, CobError> {
        let tip = self.current_tip(type_name, object)?;
        let collected =
            backend::collect(self.repo, tip, object, backend::MAX_GRAPH_CHANGES, since)?;
        match since {
            None => backend::check_full_shape(&collected, object, history)?,
            Some(since) => backend::check_delta_shape(&collected, object, since, history)?,
        }
        Ok(Delta {
            changes: ChangeGraph::new(object, collected).into_ordered(),
            tip,
        })
    }

    pub fn changes_since<E: Evaluate>(
        &self,
        object: CobId,
        since: Option<ChangeId>,
    ) -> Result<Delta, CobError> {
        self.changes_of(&E::Change::type_name(), object, E::HISTORY, since)
    }

    pub fn update_with_checkpointed<E, D>(
        &self,
        home: &CobHome,
        object: CobId,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
        decide: impl Fn(&E::State) -> Result<E::Change, D>,
    ) -> Result<ChangeId, D>
    where
        E: Checkpoint,
        E::Change: KnotAuthored,
        E::State: Serialize + DeserializeOwned,
        D: From<CobError>,
    {
        self.update_maybe_checkpointed::<E, D>(home, object, signer, timestamp, |state| {
            decide(state).map(Some)
        })
        .map(|tip| tip.expect("update_with_checkpointed always yields change to append"))
    }

    pub fn update_maybe_checkpointed<E, D>(
        &self,
        home: &CobHome,
        object: CobId,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
        decide: impl Fn(&E::State) -> Result<Option<E::Change>, D>,
    ) -> Result<Option<ChangeId>, D>
    where
        E: Checkpoint,
        E::Change: KnotAuthored,
        E::State: Serialize + DeserializeOwned,
        D: From<CobError>,
    {
        self.update_maybe_checkpointed_using::<E, D>(home, object, signer, timestamp, None, decide)
    }

    pub fn update_maybe_checkpointed_using<E, D>(
        &self,
        home: &CobHome,
        object: CobId,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
        writer: Option<&mut CheckpointedWriter<E>>,
        decide: impl Fn(&E::State) -> Result<Option<E::Change>, D>,
    ) -> Result<Option<ChangeId>, D>
    where
        E: Checkpoint,
        E::Change: KnotAuthored,
        E::State: Serialize + DeserializeOwned,
        D: From<CobError>,
    {
        self.retrying_append::<E, D>(home, object, signer, timestamp, writer, |state| {
            decide(state).map(|change| change.map(Materialized::bare))
        })
    }

    fn retrying_append<E, D>(
        &self,
        home: &CobHome,
        object: CobId,
        signer: &dyn Signer,
        timestamp: UnixSeconds,
        mut writer: Option<&mut CheckpointedWriter<E>>,
        decide: impl Fn(&E::State) -> Result<Option<Materialized<E::Change>>, D>,
    ) -> Result<Option<ChangeId>, D>
    where
        E: Checkpoint,
        E::State: Serialize + DeserializeOwned,
        D: From<CobError>,
    {
        let type_name = E::Change::type_name();
        let mut attempt = || -> Result<Option<Option<ChangeId>>, D> {
            let cached = writer
                .as_deref_mut()
                .and_then(|writer| writer.recovered.take());
            let recovered = match cached {
                Some((previous, recovered))
                    if previous == object
                        && recovered.tip == self.current_tip(&type_name, object)? =>
                {
                    recovered
                }
                _ => {
                    #[cfg(feature = "instrument")]
                    instrument::append_recoveries::record();
                    self.checkpointed_state::<E>(object)?
                }
            };
            let materialized = match decide(&recovered.state) {
                Ok(Some(change)) => change,
                other => {
                    if let Some(writer) = writer.as_deref_mut() {
                        writer.recovered = Some((object, recovered));
                    }
                    return other.map(|_| Some(None));
                }
            };
            let Recovered {
                state,
                tip: expected,
                tail,
            } = recovered;
            match self.append_materialized(
                home,
                object,
                &type_name,
                expected,
                &materialized,
                signer,
                timestamp,
            ) {
                Ok(tip) => {
                    let stride = checkpoint_stride(E::SNAPSHOT_STRIDE, E::checkpoint_size(&state));
                    let mut tail = tail.after_append();
                    let checkpoint = tail.reaches(stride);
                    if checkpoint || writer.is_some() {
                        let author = ActorId::from_secp256k1(signer.public_key().as_bytes());
                        let state = E::apply(state, materialized.change, &author);
                        if checkpoint {
                            match self.write_checkpoint::<E>(object, tip, &state) {
                                Ok(()) => tail = Tail(0),
                                Err(error) => tracing::warn!(
                                    cob = type_name.as_str(),
                                    object = %object.oid().to_hex(),
                                    %error,
                                    "checkpoint write failed"
                                ),
                            }
                        }
                        if let Some(writer) = writer.as_deref_mut() {
                            writer.recovered = Some((object, Recovered { state, tip, tail }));
                        }
                    }
                    Ok(Some(Some(tip)))
                }
                Err(CobError::StaleTip { .. }) => Ok(None),
                Err(other) => {
                    if let Some(writer) = writer.as_deref_mut() {
                        writer.recovered = Some((
                            object,
                            Recovered {
                                state,
                                tip: expected,
                                tail,
                            },
                        ));
                    }
                    Err(D::from(other))
                }
            }
        };
        (0..MAX_CAS_RETRIES)
            .find_map(|_| attempt().transpose())
            .unwrap_or_else(|| Err(D::from(CobError::Contended(object))))
    }

    pub fn materialize<E>(&self, object: CobId) -> Result<(E::State, ChangeId), CobError>
    where
        E: Checkpoint,
        E::State: Serialize + DeserializeOwned,
    {
        self.checkpointed_state::<E>(object)
            .map(|Recovered { state, tip, .. }| (state, tip))
    }

    fn checkpointed_state<E>(&self, object: CobId) -> Result<Recovered<E::State>, CobError>
    where
        E: Checkpoint,
        E::State: Serialize + DeserializeOwned,
    {
        let type_name = E::Change::type_name();
        let tip = self.current_tip(&type_name, object)?;
        match self.load_checkpoint::<E>(object)? {
            Some((checkpoint_tip, state)) if checkpoint_tip == tip => Ok(Recovered {
                state,
                tip,
                tail: Tail(0),
            }),
            Some((checkpoint_tip, state)) => {
                match self.changes_since::<E>(object, Some(checkpoint_tip)) {
                    Ok(delta) => {
                        let applied =
                            object::apply_changes::<E>(state, &delta.changes, &type_name)?;
                        Ok(Recovered {
                            state: applied,
                            tip: delta.tip,
                            tail: Tail(delta.changes.len()),
                        })
                    }
                    Err(
                        unusable @ (CobError::DivergedTip { .. }
                        | CobError::DeltaNotDescended { .. }),
                    ) => {
                        tracing::warn!(
                            %object,
                            error = %unusable,
                            "checkpoint no longer bounds this object's history, the replay starts over from its root change"
                        );
                        self.recovered_state::<E>(object)
                    }
                    Err(error) => Err(error),
                }
            }
            None => self.recovered_state::<E>(object),
        }
    }

    fn recovered_state<E>(&self, object: CobId) -> Result<Recovered<E::State>, CobError>
    where
        E: Checkpoint,
        E::State: Serialize + DeserializeOwned,
    {
        let type_name = E::Change::type_name();
        let (graph, tip) = backend::load_graph(
            self.repo,
            &type_name,
            object,
            E::HISTORY,
            backend::rebuild_graph_limit(),
        )?;
        let replay = Recovered {
            tail: Tail(graph.len()),
            tip,
            state: object::evaluate::<E>(graph, &type_name)?.0,
        };
        let stride = checkpoint_stride(E::SNAPSHOT_STRIDE, E::checkpoint_size(&replay.state));
        if !replay.tail.reaches(stride) {
            return Ok(replay);
        }
        match self.write_checkpoint::<E>(object, replay.tip, &replay.state) {
            Ok(()) => {
                tracing::info!(
                    cob = type_name.as_str(),
                    object = %object.oid().to_hex(),
                    replayed = replay.tail.get(),
                    stride = stride.get(),
                    "replayed thru all state and saved a checkpoint!"
                );
                Ok(Recovered {
                    tail: Tail(0),
                    ..replay
                })
            }
            Err(error) => {
                tracing::warn!(
                    cob = type_name.as_str(),
                    object = %object.oid().to_hex(),
                    %error,
                    "failure to save a replay checkpoint"
                );
                Ok(replay)
            }
        }
    }

    fn load_checkpoint<E>(&self, object: CobId) -> Result<Option<(ChangeId, E::State)>, CobError>
    where
        E: Checkpoint,
        E::State: DeserializeOwned + Serialize,
    {
        let name = backend::checkpoint_ref_name(&E::Change::type_name(), object)?;
        let Some(blob) = self.repo.find_ref(&name)? else {
            return Ok(None);
        };
        let Ok(bytes) = self.repo.read_blob(blob) else {
            return Ok(None);
        };
        Ok(decode_checkpoint::<E::State>(object, &bytes))
    }

    fn write_checkpoint<E>(
        &self,
        object: CobId,
        tip: ChangeId,
        state: &E::State,
    ) -> Result<(), CobError>
    where
        E: Checkpoint,
        E::State: Serialize,
    {
        let bytes = encode_checkpoint(object, tip, state)?;
        let blob = Oid::from(
            self.repo
                .git()
                .write_blob(&bytes)
                .map_err(|error| CobError::Write(error.to_string()))?
                .detach(),
        );
        let name = backend::checkpoint_ref_name(&E::Change::type_name(), object)?;
        let update = match self.repo.find_ref(&name)? {
            Some(old) => RefUpdate::Update {
                name,
                old,
                new: blob,
            },
            None => RefUpdate::Create { name, new: blob },
        };
        self.repo.update_ref(&update).map_err(CobError::from)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use knot_git::{Layout, Repo};
    use knot_runtime::{K256Signer, SeededEntropy, Signature, Signer};
    use knot_types::{
        Blocked, ContributionPermission, ContributionPolicy, RecordBody, RecordCid, RefName,
        RepoDid, RepoRole, UnixSeconds,
    };
    use proptest::prelude::*;
    use serde::{Deserialize, Serialize};
    use tempfile::TempDir;

    use super::*;
    use crate::backend::{checkpoint_ref_name, cob_ref_name};

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(tag = "op", content = "subject")]
    enum Tag {
        Add(String),
        Remove(String),
    }

    impl ChangePayload for Tag {
        const TYPE: &'static str = "org.tangled.test.tag";
    }

    impl KnotAuthored for Tag {}

    #[test]
    fn checkpoint_encoding_stays_byte_stable() {
        let object = CobId::new(Oid::from_hex("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap());
        let tip = ChangeId::new(Oid::from_hex("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap());
        let mut state = BTreeSet::new();
        state.insert("kelp".to_string());
        state.insert("squid".to_string());
        let bytes = encode_checkpoint(object, tip, &state).unwrap();
        assert_eq!(
            knot_types::lowercase_hex(&bytes),
            "850578286161616161616161616161616161616161616161616161616161616161616161616161616161616178286262626262626262626262626262626262626262626262626262626262626262626262626262626278283861623531376164633234616530313138383962643634343930663836633562646333333632333782646b656c70657371756964"
        );
    }

    struct Tags;

    impl Evaluate for Tags {
        type State = BTreeSet<String>;
        type Change = Tag;

        const HISTORY: HistoryModel = HistoryModel::Convergent;

        fn initial() -> Self::State {
            BTreeSet::new()
        }

        fn apply(mut state: Self::State, change: Self::Change, _author: &ActorId) -> Self::State {
            match change {
                Tag::Add(subject) => {
                    state.insert(subject);
                }
                Tag::Remove(subject) => {
                    state.remove(&subject);
                }
            }
            state
        }
    }

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(tag = "op", content = "subject")]
    enum NameChange {
        Claim(String),
    }

    impl ChangePayload for NameChange {
        const TYPE: &'static str = "org.tangled.test.name";
    }

    impl KnotAuthored for NameChange {}

    struct Names;

    impl Evaluate for Names {
        type State = BTreeSet<String>;
        type Change = NameChange;

        const HISTORY: HistoryModel = HistoryModel::Linear;

        fn initial() -> Self::State {
            BTreeSet::new()
        }

        fn apply(mut state: Self::State, change: Self::Change, _author: &ActorId) -> Self::State {
            match change {
                NameChange::Claim(subject) => {
                    state.insert(subject);
                }
            }
            state
        }
    }

    impl Checkpoint for Names {
        const SNAPSHOT_STRIDE: SnapshotStride = SnapshotStride::new(4);
        fn checkpoint_size(state: &Self::State) -> StateSize {
            StateSize::new(state.len())
        }
    }

    #[derive(Debug)]
    enum NameError {
        Taken,
        Cob(CobError),
    }

    impl From<CobError> for NameError {
        fn from(error: CobError) -> Self {
            NameError::Cob(error)
        }
    }

    fn claim_unless_taken(
        who: &str,
    ) -> impl Fn(&BTreeSet<String>) -> Result<Option<NameChange>, NameError> + '_ {
        move |state| match state.contains(who) {
            true => Err(NameError::Taken),
            false => Ok(Some(NameChange::Claim(who.to_string()))),
        }
    }

    fn claim(
        store: &CobStore,
        object: CobId,
        key: &K256Signer,
        who: &str,
        when: UnixSeconds,
    ) -> Result<Option<ChangeId>, NameError> {
        store.update_maybe_checkpointed::<Names, NameError>(
            &cob_home(),
            object,
            key,
            when,
            claim_unless_taken(who),
        )
    }

    fn appended(result: Result<Option<ChangeId>, NameError>) -> ChangeId {
        match result {
            Ok(Some(id)) => id,
            Ok(None) => panic!("distinct claim should append a change"),
            Err(NameError::Taken) => panic!("name was unexpectedly already taken"),
            Err(NameError::Cob(error)) => panic!("checkpointed write failed: {error:?}"),
        }
    }

    fn plain_claim(
        store: &CobStore,
        object: CobId,
        key: &K256Signer,
        who: &str,
        when: UnixSeconds,
    ) -> ChangeId {
        appended(store.update_maybe::<Names, NameError>(
            &cob_home(),
            object,
            key,
            when,
            claim_unless_taken(who),
        ))
    }

    #[test]
    fn checkpointed_writer_rechecks_the_state_after_a_live_write() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(7);
        let home = cob_home();
        let object = plain_history(&store, &key, 1);
        let mut writer = CheckpointedWriter::<Names>::default();
        appended(store.update_maybe_checkpointed_using::<Names, NameError>(
            &home,
            object,
            &key,
            at(1),
            Some(&mut writer),
            claim_unless_taken("first"),
        ));
        appended(claim(&store, object, &key, "picked live", at(2)));

        let stale = store.update_maybe_checkpointed_using::<Names, NameError>(
            &home,
            object,
            &key,
            at(3),
            Some(&mut writer),
            claim_unless_taken("picked live"),
        );
        assert!(matches!(stale, Err(NameError::Taken)));
        let (snapshot, _) = store.materialize::<Names>(object).unwrap();
        assert_eq!(snapshot.len(), 3);
    }

    #[test]
    fn checkpointed_writer_discards_the_snapshot_when_the_cas_loses() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(7);
        let home = cob_home();
        let object = plain_history(&store, &key, 1);
        let mut writer = CheckpointedWriter::<Names>::default();
        appended(store.update_maybe_checkpointed_using::<Names, NameError>(
            &home,
            object,
            &key,
            at(1),
            Some(&mut writer),
            claim_unless_taken("first"),
        ));
        let attempts = std::cell::Cell::new(0);
        let wrote = || {
            store.update_maybe_checkpointed_using::<Names, NameError>(
                &home,
                object,
                &key,
                at(3),
                Some(&mut writer),
                |snapshot| {
                    let n = attempts.get();
                    attempts.set(n + 1);
                    if n == 0 {
                        assert!(!snapshot.contains("winner"));
                        store
                            .update(
                                &home,
                                object,
                                &NameChange::Claim("winner".into()),
                                &key,
                                at(2),
                            )
                            .unwrap();
                        Ok(Some(NameChange::Claim("stale".into())))
                    } else {
                        assert!(snapshot.contains("winner"));
                        Ok(Some(NameChange::Claim("fresh".into())))
                    }
                },
            )
        };
        #[cfg(feature = "instrument")]
        {
            let (result, recoveries) = instrument::append_recoveries::measure(wrote);
            appended(result);
            assert_eq!(recoveries.get(), 1, "only the CAS miss reconstructs state");
        }
        #[cfg(not(feature = "instrument"))]
        appended({
            let mut write = wrote;
            write()
        });
        assert_eq!(attempts.get(), 2);
        let (snapshot, _) = store.materialize::<Names>(object).unwrap();
        assert!(snapshot.contains("fresh"));
        assert!(!snapshot.contains("stale"));
    }

    fn plain_history(store: &CobStore, key: &K256Signer, changes: usize) -> CobId {
        let object = store
            .create(
                &cob_home(),
                &NameChange::Claim("name0000".into()),
                key,
                at(0),
            )
            .unwrap()
            .object;
        (1..changes).for_each(|index| {
            plain_claim(
                store,
                object,
                key,
                &format!("name{index:04}"),
                at(index as i64),
            );
        });
        object
    }

    fn fixture() -> (TempDir, Repo) {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let repo = layout
            .create(&RepoDid::new("did:plc:squid").unwrap())
            .unwrap();
        (dir, repo)
    }

    fn signer(seed: u64) -> K256Signer {
        K256Signer::generate(&SeededEntropy::new(seed))
    }

    fn cob_home() -> CobHome {
        CobHome::from(&RepoDid::new("did:plc:squid").unwrap())
    }

    fn at(seconds: i64) -> UnixSeconds {
        UnixSeconds::new(seconds)
    }

    fn tag_root(repo: &Repo, key: &K256Signer, subject: &str, when: UnixSeconds) -> ChangeId {
        backend::write_change(
            &cob_home(),
            repo,
            &Tag::type_name(),
            &Tag::Add(subject.into()).encode().unwrap(),
            &[],
            None,
            key,
            when,
        )
        .unwrap()
    }

    fn tag_child(
        repo: &Repo,
        key: &K256Signer,
        subject: &str,
        parents: &[ChangeId],
        object: CobId,
        when: UnixSeconds,
    ) -> ChangeId {
        backend::write_change(
            &cob_home(),
            repo,
            &Tag::type_name(),
            &Tag::Add(subject.into()).encode().unwrap(),
            parents,
            Some(object),
            key,
            when,
        )
        .unwrap()
    }

    fn publish(repo: &Repo, object: CobId, tip: ChangeId) {
        let name = backend::cob_ref_name(&Tag::type_name(), object).unwrap();
        repo.update_ref(&RefUpdate::Create {
            name,
            new: tip.oid(),
        })
        .unwrap();
    }

    fn forked_tag_object(
        repo: &Repo,
        key: &K256Signer,
        left: &str,
        right: &str,
        merge: &str,
    ) -> CobId {
        let root = tag_root(repo, key, "base", at(1));
        let object = CobId::new(root.oid());
        let left = tag_child(repo, key, left, &[root], object, at(2));
        let right = tag_child(repo, key, right, &[root], object, at(3));
        let merge = tag_child(repo, key, merge, &[left, right], object, at(4));
        publish(repo, object, merge);
        object
    }

    fn linear_chain(repo: &Repo, key: &K256Signer, subjects: &[&str]) -> CobId {
        let (first, rest) = subjects.split_first().expect("chain needs a root subject");
        let root = tag_root(repo, key, first, at(1));
        let object = CobId::new(root.oid());
        let tip = rest
            .iter()
            .enumerate()
            .fold(root, |parent, (index, subject)| {
                tag_child(repo, key, subject, &[parent], object, at(index as i64 + 2))
            });
        publish(repo, object, tip);
        object
    }

    #[test]
    fn extend_chains_the_same_tip_as_sequential_updates() {
        let (_sequential_dir, sequential_repo) = fixture();
        let (_batched_dir, batched_repo) = fixture();
        let key = signer(3);
        let changes = [
            NameChange::Claim("kelp".into()),
            NameChange::Claim("squid".into()),
            NameChange::Claim("whelk".into()),
        ];
        let sequential = CobStore::new(&sequential_repo);
        let batched = CobStore::new(&batched_repo);
        let root = |store: &CobStore| {
            store
                .create(&cob_home(), &NameChange::Claim("uni".into()), &key, at(0))
                .unwrap()
                .object
        };
        let one_by_one = root(&sequential);
        changes.iter().zip(1..).for_each(|(change, when)| {
            sequential
                .update(&cob_home(), one_by_one, change, &key, at(when))
                .unwrap();
        });
        let in_one_go = root(&batched);
        let tip = batched
            .extend(
                &cob_home(),
                in_one_go,
                changes.iter().zip((1..).map(at)),
                &key,
            )
            .unwrap();

        let resolved = |repo: &Repo, object| {
            backend::resolve_tip(repo, &NameChange::type_name(), object)
                .unwrap()
                .map(ChangeId::new)
        };
        assert_eq!(one_by_one, in_one_go);
        assert_eq!(tip, resolved(&batched_repo, in_one_go));
        assert_eq!(tip, resolved(&sequential_repo, one_by_one));
        assert_eq!(
            sequential.materialize::<Names>(one_by_one).unwrap().0,
            batched.materialize::<Names>(in_one_go).unwrap().0
        );
        assert_eq!(
            batched
                .extend::<NameChange>(&cob_home(), in_one_go, std::iter::empty(), &key)
                .unwrap(),
            None
        );
        assert_eq!(tip, resolved(&batched_repo, in_one_go));
    }

    #[test]
    fn checkpointed_writes_match_a_full_replay_and_leave_a_snapshot() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(1);
        let object = store
            .create(
                &cob_home(),
                &NameChange::Claim("name0000".into()),
                &key,
                at(0),
            )
            .unwrap()
            .object;

        let total = Names::SNAPSHOT_STRIDE.get() * 3;
        (1..total).for_each(|index| {
            appended(claim(
                &store,
                object,
                &key,
                &format!("name{index:04}"),
                at(index as i64),
            ));
        });

        let replayed = store.get::<Names>(object).unwrap();
        assert_eq!(
            replayed.state().len(),
            total,
            "a full replay counts every checkpointed write"
        );
        let snapshot = backend::checkpoint_ref_name(&NameChange::type_name(), object).unwrap();
        assert!(
            repo.find_ref(&snapshot).unwrap().is_some(),
            "snapshot ref was written once stride was crossed"
        );
    }

    #[test]
    fn checkpoint_stride_grows_with_state_so_large_cobs_snapshot_less_often() {
        assert_eq!(
            checkpoint_stride(SnapshotStride::new(256), StateSize::new(0)),
            SnapshotStride::new(256)
        );
        assert_eq!(
            checkpoint_stride(
                SnapshotStride::new(256),
                StateSize::new(256 * CHECKPOINT_GROWTH_DIVISOR)
            ),
            SnapshotStride::new(256),
            "up to stride*divisor entries the fixed floor governs, so small cobs snapshot exactly as before"
        );
        assert_eq!(
            checkpoint_stride(SnapshotStride::new(256), StateSize::new(1_600_000)),
            SnapshotStride::new(100_000),
            "a large cob snapshots at a fixed fraction of its size, so total snapshot bytes stay linear in the change count"
        );
        assert_eq!(
            checkpoint_stride(SnapshotStride::new(256), StateSize::new(4_000_000)),
            SnapshotStride::new(backend::MAX_GRAPH_CHANGES),
            "the stride stops at the serving limit so the boot tail always replays incrementally, never overflowing into a full rebuild"
        );
    }

    #[test]
    fn a_large_checkpointed_cob_bounds_its_boot_suffix_to_a_fraction_of_its_size() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(2);
        let object = store
            .create(
                &cob_home(),
                &NameChange::Claim("name0000".into()),
                &key,
                at(0),
            )
            .unwrap()
            .object;

        let total = Names::SNAPSHOT_STRIDE.get() * CHECKPOINT_GROWTH_DIVISOR * 4;
        (1..total).for_each(|index| {
            claim(
                &store,
                object,
                &key,
                &format!("name{index:04}"),
                at(index as i64),
            )
            .unwrap();
        });

        assert_eq!(
            store.get::<Names>(object).unwrap().state().len(),
            total,
            "a full replay still counts every write after adaptive snapshotting"
        );

        let Recovered { tail, .. } = store.checkpointed_state::<Names>(object).unwrap();
        let bound = checkpoint_stride(Names::SNAPSHOT_STRIDE, StateSize::new(total));
        assert!(
            tail.get() <= bound.get() && bound.get() < total,
            "at boot time we'll only replay from the {:?} changes since last snapshot, bounded by stride of {:?}, not thru history of all {total}",
            tail,
            bound
        );
    }

    #[test]
    fn a_corrupt_checkpoint_never_serves_a_wrong_answer_and_heals_at_the_live_tip() {
        type Forge = fn(CobId, Oid, &BTreeSet<String>) -> Vec<u8>;
        let cases: &[Forge] = &[
            |_object, _tip, _state| b"not a valid checkpoint envelope".to_vec(),
            |object, tip, state| {
                serde_ipld_dagcbor::to_vec(&(
                    CHECKPOINT_FORMAT + 1,
                    object.oid().to_hex(),
                    tip.to_hex(),
                    checkpoint_digest(object, ChangeId::new(tip), state).unwrap(),
                    state,
                ))
                .unwrap()
            },
            |object, tip, state| {
                let mut tampered = state.clone();
                tampered.insert("intruder".to_string());
                serde_ipld_dagcbor::to_vec(&(
                    CHECKPOINT_FORMAT,
                    object.oid().to_hex(),
                    tip.to_hex(),
                    checkpoint_digest(object, ChangeId::new(tip), state).unwrap(),
                    tampered,
                ))
                .unwrap()
            },
        ];

        cases.iter().enumerate().for_each(|(index, forge)| {
            let (_dir, repo) = fixture();
            let store = CobStore::new(&repo);
            let key = signer(200 + index as u64);
            let object = store
                .create(&cob_home(), &NameChange::Claim("squid".into()), &key, at(0))
                .unwrap()
                .object;
            (1..=Names::SNAPSHOT_STRIDE.get()).for_each(|step| {
                claim(
                    &store,
                    object,
                    &key,
                    &format!("name{step:04}"),
                    at(step as i64),
                )
                .unwrap();
            });

            let real_state = store.get::<Names>(object).unwrap().state().clone();
            let real_tip = backend::resolve_tip(&repo, &NameChange::type_name(), object)
                .unwrap()
                .unwrap();
            let forged = forge(object, real_tip, &real_state);

            let snapshot = backend::checkpoint_ref_name(&NameChange::type_name(), object).unwrap();
            let live = repo.find_ref(&snapshot).unwrap().expect("snapshot exists");
            let blob = Oid::from(repo.git().write_blob(&forged).unwrap().detach());
            repo.update_ref(&RefUpdate::Update {
                name: snapshot.clone(),
                old: live,
                new: blob,
            })
            .unwrap();

            let duplicate = claim(&store, object, &key, "squid", at(100));
            assert!(
                matches!(duplicate, Err(NameError::Taken)),
                "corrupt checkpoint falls back to real state instead of waving a duplicate through"
            );

            let healed = repo.find_ref(&snapshot).unwrap().unwrap();
            let bytes = repo.read_blob(healed).unwrap();
            let (tip, state) = decode_checkpoint::<BTreeSet<String>>(object, &bytes)
                .expect("healed snapshot decodes");
            let live_tip = backend::resolve_tip(&repo, &NameChange::type_name(), object)
                .unwrap()
                .unwrap();
            assert_eq!(
                tip,
                ChangeId::new(live_tip),
                "healed snapshot sits at the live tip"
            );
            assert_eq!(
                &state,
                store.get::<Names>(object).unwrap().state(),
                "healed snapshot matches the full replay"
            );

            appended(claim(&store, object, &key, "intruder", at(101)));
            let Recovered { tail, .. } = store.checkpointed_state::<Names>(object).unwrap();
            assert_eq!(
                tail,
                Tail(1),
                "healed checkpoint should only be as bounded as tail after boot"
            );
        });
    }

    #[test]
    fn replay_saves_a_single_checkpoint() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(7);
        let brief_key = signer(71);

        let brief = plain_history(&store, &brief_key, Names::SNAPSHOT_STRIDE.get() - 1);
        let (short, _) = store.materialize::<Names>(brief).unwrap();
        assert_eq!(short.len(), Names::SNAPSHOT_STRIDE.get() - 1);
        assert!(
            repo.find_ref(&backend::checkpoint_ref_name(&NameChange::type_name(), brief).unwrap())
                .unwrap()
                .is_none(),
            "if replay of refs count is smaller than num-to-stride, don't bother checkpointing yet"
        );

        let total = Names::SNAPSHOT_STRIDE.get() * 2;
        let object = plain_history(&store, &key, total);
        let snapshot = backend::checkpoint_ref_name(&NameChange::type_name(), object).unwrap();
        let (state, tip) = store.materialize::<Names>(object).unwrap();
        assert_eq!(state.len(), total, "replayed-state given back from store");
        let written = repo
            .find_ref(&snapshot)
            .unwrap()
            .expect("replay persisted a checkpoint");
        assert_eq!(
            decode_checkpoint::<BTreeSet<String>>(object, &repo.read_blob(written).unwrap()),
            Some((tip, state)),
            "checkpoint commits to tip, returning count replayable"
        );

        let Recovered { tail, .. } = store.checkpointed_state::<Names>(object).unwrap();
        assert_eq!(tail, Tail(0), "next boot will load from saved checkpoint");

        plain_claim(&store, object, &key, "tailname", at(total as i64));
        let (moved, _new_tip) = store.materialize::<Names>(object).unwrap();
        assert_eq!(
            moved.len(),
            total + 1,
            "even next read will replay new tail onto checkpoint"
        );
        assert_eq!(
            repo.find_ref(&snapshot).unwrap().unwrap(),
            written,
            "no touchy checkpoint if tail num smaller than stride num"
        );
    }

    #[test]
    fn checkpoint_then_append_will_only_write_when_bigger_than_stride_num() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(14);

        let brief = plain_history(&store, &signer(141), 2);
        store
            .update_with_checkpointed::<Names, CobError>(&cob_home(), brief, &key, at(2), |_| {
                Ok(NameChange::Claim("name0002".into()))
            })
            .unwrap();
        assert!(
            repo.find_ref(&backend::checkpoint_ref_name(&NameChange::type_name(), brief).unwrap())
                .unwrap()
                .is_none(),
            "don't do another checkpoint if less than stride num"
        );

        let total = Names::SNAPSHOT_STRIDE.get() * 2;
        let object = plain_history(&store, &key, total);
        let before = ChangeId::new(
            backend::resolve_tip(&repo, &NameChange::type_name(), object)
                .unwrap()
                .expect("tip before appending"),
        );
        store
            .update_with_checkpointed::<Names, CobError>(
                &cob_home(),
                object,
                &key,
                at(total as i64),
                |state| Ok(NameChange::Claim(format!("tail{}", state.len()))),
            )
            .unwrap();
        let snapshot = backend::checkpoint_ref_name(&NameChange::type_name(), object).unwrap();
        let written = repo
            .find_ref(&snapshot)
            .unwrap()
            .expect("replay should've persisted a checkpoint");
        let (tip, state) =
            decode_checkpoint::<BTreeSet<String>>(object, &repo.read_blob(written).unwrap())
                .expect("the should checkpoint decode");
        assert_eq!(tip, before, "append doesn't cost another checkpoint write");
        assert_eq!(state.len(), total, "checkpoint matches state pre-append");
        let Recovered { tail, .. } = store.checkpointed_state::<Names>(object).unwrap();
        assert_eq!(tail, Tail(1), "next boot should only replay added change");
    }

    #[test]
    fn read_that_also_reads_should_heal_a_checkpoint_which_isnt_bounding_history() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(9);
        let total = Names::SNAPSHOT_STRIDE.get() * 2;
        let object = plain_history(&store, &key, total);

        let foreign = Oid::from(repo.git().write_blob(b"not a change").unwrap().detach());
        let forged =
            encode_checkpoint(object, ChangeId::new(foreign), &BTreeSet::<String>::new()).unwrap();
        let snapshot = backend::checkpoint_ref_name(&NameChange::type_name(), object).unwrap();
        let blob = Oid::from(repo.git().write_blob(&forged).unwrap().detach());
        repo.update_ref(&RefUpdate::Create {
            name: snapshot.clone(),
            new: blob,
        })
        .unwrap();

        let (healed_state, live_tip) = store.materialize::<Names>(object).unwrap();
        assert_eq!(
            healed_state.len(),
            total,
            "we definitely don't serve forged checkpoint data"
        );
        let replaced = repo
            .find_ref(&snapshot)
            .unwrap()
            .expect("stale/incorrect checkpoint was nuked & replaced");
        let bytes = repo.read_blob(replaced).unwrap();
        let (tip, checkpoint_state) = decode_checkpoint::<BTreeSet<String>>(object, &bytes)
            .expect("healed checkpoint should decode correctly");
        assert_eq!(
            tip, live_tip,
            "healed checkpoint is correctly bound to current tip"
        );
        assert_eq!(
            checkpoint_state, healed_state,
            "healed checkpoint matches replay"
        );
    }

    #[test]
    fn a_checkpoint_envelope_is_bound_to_its_object_tip_and_format() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(6);
        let a = store
            .create(&cob_home(), &NameChange::Claim("squid".into()), &key, at(0))
            .unwrap();
        let b = store
            .create(
                &cob_home(),
                &NameChange::Claim("anemone".into()),
                &key,
                at(1),
            )
            .unwrap();
        let state = BTreeSet::from(["squid".to_string()]);

        let bytes = encode_checkpoint(a.object, a.tip, &state).unwrap();
        assert!(
            decode_checkpoint::<BTreeSet<String>>(b.object, &bytes).is_none(),
            "checkpoint minted for one object mustn't decode under another"
        );
        assert_eq!(
            decode_checkpoint::<BTreeSet<String>>(a.object, &bytes),
            Some((a.tip, state.clone())),
            "checkpoint decodes to the tip and state its digest commits to under its own object"
        );

        let wrong_tip = ChangeId::new(Oid::from_hex(&"b".repeat(40)).unwrap());
        let swapped_tip = serde_ipld_dagcbor::to_vec(&(
            CHECKPOINT_FORMAT,
            a.object.oid().to_hex(),
            wrong_tip.oid().to_hex(),
            checkpoint_digest(a.object, a.tip, &state).unwrap(),
            state.clone(),
        ))
        .unwrap();
        assert!(
            decode_checkpoint::<BTreeSet<String>>(a.object, &swapped_tip).is_none(),
            "checkpoint whose tip is swapped away from the one its digest covers mustn't decode"
        );

        let future_version = serde_ipld_dagcbor::to_vec(&(
            CHECKPOINT_FORMAT + 1,
            a.object.oid().to_hex(),
            a.tip.oid().to_hex(),
            checkpoint_digest(a.object, a.tip, &state).unwrap(),
            state,
        ))
        .unwrap();
        assert!(
            decode_checkpoint::<BTreeSet<String>>(a.object, &future_version).is_none(),
            "envelope whose format version isn't the current one mustn't decode"
        );
    }

    #[test]
    fn the_rebuild_walk_floors_at_the_serving_limit_and_scales_above_it_with_headroom() {
        assert_eq!(
            backend::rebuild_change_limit_for(None),
            2_000_000,
            "an unmeasurable host rebuilds up to the generous fixed ceiling"
        );
        let available = |bytes| Some(knot_resource::AvailableBytes::new(bytes));
        assert_eq!(
            backend::rebuild_change_limit_for(available(64 * 1024 * 1024)),
            backend::MAX_GRAPH_CHANGES,
            "a squeezed host floors the rebuild walk at the serving limit, never beneath it"
        );
        assert_eq!(
            backend::rebuild_change_limit_for(available(0)),
            backend::MAX_GRAPH_CHANGES,
            "a host with no measured headroom still heals at least as deep as it serves"
        );
        let one_gib = backend::rebuild_change_limit_for(available(1024 * 1024 * 1024));
        assert!(
            (100_000..150_000).contains(&one_gib),
            "on a 1 GiB host the rebuild budget tracks the measured per-change cost near the serving limit, was {one_gib}"
        );
        let roomy = backend::rebuild_change_limit_for(available(64 * 1024 * 1024 * 1024));
        assert!(
            roomy > backend::MAX_GRAPH_CHANGES,
            "a roomy host rebuilds far past the serving limit, was {roomy}"
        );
    }

    #[test]
    fn tag_lifecycle_roundtrips_appends_reloads_and_keeps_signatures() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(1);

        let created = store
            .create(&cob_home(), &Tag::Add("nel".into()), &key, at(1))
            .unwrap();
        let fresh = store.get::<Tags>(created.object).unwrap();
        assert_eq!(fresh.id(), created.object);
        assert_eq!(fresh.state(), &BTreeSet::from(["nel".to_string()]));
        assert_eq!(fresh.history().len(), 1);
        assert_eq!(fresh.history().root(), created.tip);
        let root = backend::read_change(&repo, ChangeId::new(created.object.oid())).unwrap();
        assert!(root.verify(&cob_home(), &root.author, None));

        store
            .update(
                &cob_home(),
                created.object,
                &Tag::Add("olaren".into()),
                &key,
                at(2),
            )
            .unwrap();
        let tip = store
            .update(
                &cob_home(),
                created.object,
                &Tag::Remove("nel".into()),
                &key,
                at(3),
            )
            .unwrap();

        let object = store.get::<Tags>(created.object).unwrap();
        assert_eq!(object.state(), &BTreeSet::from(["olaren".to_string()]));
        assert_eq!(object.history().len(), 3);
        assert_eq!(store.list::<Tags>().unwrap(), vec![created.object]);
        let order = object.history().traverse(Vec::new(), |mut acc, change| {
            acc.push(change.timestamp.get());
            acc
        });
        assert_eq!(order, vec![1, 2, 3]);
        assert_eq!(object.history().tips(), vec![tip]);

        let reloaded = store.get::<Tags>(created.object).unwrap();
        assert_eq!(object.state(), reloaded.state());

        let head = backend::read_change(&repo, tip).unwrap();
        assert!(head.verify(&cob_home(), &head.author, Some(created.object)));
        assert!(!head.verify(&cob_home(), &head.author, None));
        assert!(!head.verify(
            &cob_home(),
            &head.author,
            Some(CobId::new(knot_types::Oid::null()))
        ));

        let absent = CobId::new(knot_types::Oid::from_hex(&"0".repeat(40)).unwrap());
        assert!(matches!(
            store.get::<Tags>(absent),
            Err(CobError::NoSuchObject(_))
        ));
    }

    #[test]
    fn undecodable_change_poisons_the_object() {
        let (_dir, repo) = fixture();
        let key = signer(5);
        let nsid = Tag::type_name();

        let root = backend::write_change(
            &cob_home(),
            &repo,
            &nsid,
            &Tag::Add("nel".into()).encode().unwrap(),
            &[],
            None,
            &key,
            at(1),
        )
        .unwrap();
        let object = CobId::new(root.oid());
        let garbage = backend::write_change(
            &cob_home(),
            &repo,
            &nsid,
            &[0xff, 0xff, 0xff],
            &[root],
            Some(object),
            &key,
            at(2),
        )
        .unwrap();
        let name = backend::cob_ref_name(&nsid, object).unwrap();
        repo.update_ref(&RefUpdate::Create {
            name,
            new: garbage.oid(),
        })
        .unwrap();

        assert!(matches!(
            CobStore::new(&repo).get::<Tags>(object),
            Err(CobError::UndecodableChange { .. })
        ));
    }

    #[test]
    fn merge_is_last_writer_wins_with_no_tombstone() {
        let key = signer(40);
        let nsid = Tag::type_name();
        let resolve = |add_seconds: i64, remove_seconds: i64| -> bool {
            let (_dir, repo) = fixture();
            let root = backend::write_change(
                &cob_home(),
                &repo,
                &nsid,
                &Tag::Add("seed".into()).encode().unwrap(),
                &[],
                None,
                &key,
                at(1),
            )
            .unwrap();
            let object = CobId::new(root.oid());
            let add = backend::write_change(
                &cob_home(),
                &repo,
                &nsid,
                &Tag::Add("nel".into()).encode().unwrap(),
                &[root],
                Some(object),
                &key,
                at(add_seconds),
            )
            .unwrap();
            let remove = backend::write_change(
                &cob_home(),
                &repo,
                &nsid,
                &Tag::Remove("nel".into()).encode().unwrap(),
                &[root],
                Some(object),
                &key,
                at(remove_seconds),
            )
            .unwrap();
            let merge = backend::write_change(
                &cob_home(),
                &repo,
                &nsid,
                &Tag::Add("merged".into()).encode().unwrap(),
                &[add, remove],
                Some(object),
                &key,
                at(100),
            )
            .unwrap();
            let name = backend::cob_ref_name(&nsid, object).unwrap();
            repo.update_ref(&RefUpdate::Create {
                name,
                new: merge.oid(),
            })
            .unwrap();
            CobStore::new(&repo)
                .get::<Tags>(object)
                .unwrap()
                .into_state()
                .contains("nel")
        };

        assert!(resolve(3, 2), "later add resurrects removed element");
        assert!(!resolve(2, 3), "later remove wins under last-writer-wins");
    }

    #[test]
    fn tip_not_descending_from_root_is_detached() {
        let (_dir, repo) = fixture();
        let key = signer(22);
        let nsid = Tag::type_name();
        let root = backend::write_change(
            &cob_home(),
            &repo,
            &nsid,
            &Tag::Add("nel".into()).encode().unwrap(),
            &[],
            None,
            &key,
            at(1),
        )
        .unwrap();
        let object = CobId::new(root.oid());
        let unrelated = backend::write_change(
            &cob_home(),
            &repo,
            &nsid,
            &Tag::Add("olaren".into()).encode().unwrap(),
            &[],
            None,
            &key,
            at(2),
        )
        .unwrap();
        let name = backend::cob_ref_name(&nsid, object).unwrap();
        repo.update_ref(&RefUpdate::Create {
            name,
            new: unrelated.oid(),
        })
        .unwrap();

        assert!(matches!(
            CobStore::new(&repo).get::<Tags>(object),
            Err(CobError::DetachedTip(_))
        ));
    }

    #[test]
    fn deep_history_loads_and_orders_without_overflow() {
        let count: i64 = 8_000;
        let (_dir, repo) = fixture();
        let key = signer(23);
        let nsid = Tag::type_name();
        let payload = Tag::Add("nel".into()).encode().unwrap();
        let root =
            backend::write_change(&cob_home(), &repo, &nsid, &payload, &[], None, &key, at(0))
                .unwrap();
        let object = CobId::new(root.oid());
        let tip = (1..count).fold(root, |parent, i| {
            backend::write_change(
                &cob_home(),
                &repo,
                &nsid,
                &payload,
                &[parent],
                Some(object),
                &key,
                at(i),
            )
            .unwrap()
        });
        publish(&repo, object, tip);
        let graph = CobStore::new(&repo).graph::<Tags>(object).unwrap();
        assert_eq!(graph.len(), count as usize);
        assert_eq!(graph.causal_order().len(), count as usize);

        let synthetic: u64 = 100_000;
        let oid = |index: u64| knot_types::Oid::from_hex(&format!("{index:040x}")).unwrap();
        let actor = ActorId::from_secp256k1(&[0x02; 33]);
        let changes: std::collections::BTreeMap<ChangeId, Change> = (1..=synthetic)
            .map(|index| {
                let id = ChangeId::new(oid(index));
                let parents = if index == 1 {
                    Vec::new()
                } else {
                    vec![ChangeId::new(oid(index - 1))]
                };
                let change = Change {
                    id,
                    revision: oid(index),
                    parents,
                    type_name: Tag::type_name(),
                    author: actor.clone(),
                    signature: Signature::from_bytes(Vec::new()),
                    payload: Payload::new(Vec::new()),
                    record: Record::Bare,
                    timestamp: UnixSeconds::new(index as i64),
                };
                (id, change)
            })
            .collect();
        let synthetic_order = ChangeGraph::new(CobId::new(oid(1)), changes).causal_order();
        assert_eq!(synthetic_order.len(), synthetic as usize);
        assert_eq!(synthetic_order.first(), Some(&ChangeId::new(oid(1))));
        assert_eq!(synthetic_order.last(), Some(&ChangeId::new(oid(synthetic))));
    }

    #[test]
    fn grafted_foreign_genesis_is_refused() {
        let (_dir, repo) = fixture();
        let key = signer(31);
        let nsid = Tag::type_name();
        let root = backend::write_change(
            &cob_home(),
            &repo,
            &nsid,
            &Tag::Add("nel".into()).encode().unwrap(),
            &[],
            None,
            &key,
            at(1),
        )
        .unwrap();
        let object = CobId::new(root.oid());
        let child = backend::write_change(
            &cob_home(),
            &repo,
            &nsid,
            &Tag::Add("olaren".into()).encode().unwrap(),
            &[root],
            Some(object),
            &key,
            at(2),
        )
        .unwrap();
        let foreign = backend::write_change(
            &cob_home(),
            &repo,
            &nsid,
            &Tag::Add("evil".into()).encode().unwrap(),
            &[],
            None,
            &key,
            at(3),
        )
        .unwrap();
        let merge = backend::write_change(
            &cob_home(),
            &repo,
            &nsid,
            &Tag::Add("merge".into()).encode().unwrap(),
            &[child, foreign],
            Some(object),
            &key,
            at(4),
        )
        .unwrap();
        let name = backend::cob_ref_name(&nsid, object).unwrap();
        repo.update_ref(&RefUpdate::Create {
            name,
            new: merge.oid(),
        })
        .unwrap();

        assert!(matches!(
            CobStore::new(&repo).get::<Tags>(object),
            Err(CobError::MultipleRoots { .. })
        ));
    }

    #[test]
    fn cob_ref_name_and_parse_cob_ref_are_inverses() {
        let nsid = Tag::type_name();
        let object = CobId::new(knot_types::Oid::from_hex(&"a".repeat(40)).unwrap());
        let name = backend::cob_ref_name(&nsid, object).unwrap();

        assert_eq!(parse_cob_ref(&name), Some((nsid, object)));
        let branch = knot_types::RefName::new("refs/heads/main").unwrap();
        assert_eq!(parse_cob_ref(&branch), None);
        let stray = knot_types::RefName::new("refs/cobs/org.tangled.test.tag/not-an-oid").unwrap();
        assert_eq!(parse_cob_ref(&stray), None);
    }

    fn loose_commits(repo: &Repo) -> BTreeSet<knot_types::Oid> {
        std::fs::read_dir(repo.path().join("objects"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|shard| {
                shard
                    .file_name()
                    .to_str()
                    .map(|s| s.len() == 2)
                    .unwrap_or(false)
            })
            .flat_map(|shard| {
                let prefix = shard.file_name().to_str().unwrap().to_string();
                std::fs::read_dir(shard.path())
                    .unwrap()
                    .filter_map(Result::ok)
                    .filter_map(move |entry| {
                        let rest = entry.file_name().to_str()?.to_string();
                        knot_types::Oid::from_hex(&format!("{prefix}{rest}")).ok()
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|oid| {
                repo.git()
                    .find_object(oid.object_id())
                    .map(|object| object.kind == gix::object::Kind::Commit)
                    .unwrap_or(false)
            })
            .collect()
    }

    #[test]
    fn a_contended_retry_keeps_both_writes_and_leaves_no_dangling_commit() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(124);
        let created = store
            .create(&cob_home(), &Tag::Add("base".into()), &key, at(1))
            .unwrap();

        let injected = std::cell::Cell::new(false);
        let mine = store.update_with::<Tags, CobError>(
            &cob_home(),
            created.object,
            &key,
            at(3),
            |_state| {
                if !injected.replace(true) {
                    store
                        .update(
                            &cob_home(),
                            created.object,
                            &Tag::Add("intruder".into()),
                            &key,
                            at(2),
                        )
                        .unwrap();
                }
                Ok(Tag::Add("mine".into()))
            },
        );
        assert!(
            mine.is_ok(),
            "handler retried instead of surfacing StaleTip"
        );

        let state = store.get::<Tags>(created.object).unwrap().into_state();
        assert!(
            state.contains("intruder"),
            "concurrent append survives retry"
        );
        assert!(
            state.contains("mine"),
            "retried append isn't lost to stale tip"
        );

        let reachable: BTreeSet<knot_types::Oid> = store
            .graph::<Tags>(created.object)
            .unwrap()
            .causal_order()
            .into_iter()
            .map(|change| change.oid())
            .collect();
        assert_eq!(
            reachable.len(),
            3,
            "live chain is base, intruder, then mine"
        );
        assert_eq!(
            loose_commits(&repo),
            reachable,
            "abandoned compare-and-swap attempt left no dangling commit behind"
        );
    }

    #[test]
    fn exhausting_the_retry_budget_is_contended_and_leaves_no_dangling_commits() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(126);
        let created = store
            .create(&cob_home(), &Tag::Add("base".into()), &key, at(1))
            .unwrap();
        let calls = std::cell::Cell::new(0i64);

        let result = store.update_with::<Tags, CobError>(
            &cob_home(),
            created.object,
            &key,
            at(1000),
            |_state| {
                let i = calls.get();
                calls.set(i + 1);
                store
                    .update(
                        &cob_home(),
                        created.object,
                        &Tag::Add(format!("intruder{i}")),
                        &key,
                        at(100 + i),
                    )
                    .unwrap();
                Ok(Tag::Add("mine".into()))
            },
        );

        assert!(matches!(result, Err(CobError::Contended(_))));
        assert_eq!(
            calls.get(),
            MAX_CAS_RETRIES as i64,
            "decision ran exactly the retry budget before failing closed"
        );

        let reachable: BTreeSet<knot_types::Oid> = store
            .graph::<Tags>(created.object)
            .unwrap()
            .causal_order()
            .into_iter()
            .map(|change| change.oid())
            .collect();
        assert_eq!(
            reachable.len(),
            1 + MAX_CAS_RETRIES,
            "base plus one landed commit per injected intruder"
        );
        assert_eq!(
            loose_commits(&repo),
            reachable,
            "every failed attempt across whole budget cleaned up its own orphan"
        );
    }

    #[test]
    fn an_identical_concurrent_change_is_not_cleaned_up_as_the_live_tip() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(125);
        let nsid = Tag::type_name();
        let created = store
            .create(&cob_home(), &Tag::Add("base".into()), &key, at(1))
            .unwrap();
        let dup = Tag::Add("dup".into());
        let bytes = dup.encode().unwrap();

        let first = backend::write_change(
            &cob_home(),
            &repo,
            &nsid,
            &bytes,
            &[created.tip],
            Some(created.object),
            &key,
            at(2),
        )
        .unwrap();
        let second = backend::write_change(
            &cob_home(),
            &repo,
            &nsid,
            &bytes,
            &[created.tip],
            Some(created.object),
            &key,
            at(2),
        )
        .unwrap();
        assert_eq!(
            first, second,
            "byte-identical changes are content-addressed to one commit"
        );

        let winner = store
            .append_materialized(
                &cob_home(),
                created.object,
                &nsid,
                created.tip,
                &Materialized::bare(Tag::Add("dup".into())),
                &key,
                at(2),
            )
            .unwrap();
        assert_eq!(winner, first);

        let loser = store.append_materialized(
            &cob_home(),
            created.object,
            &nsid,
            created.tip,
            &Materialized::bare(Tag::Add("dup".into())),
            &key,
            at(2),
        );
        assert!(matches!(loser, Err(CobError::StaleTip { .. })));

        assert_eq!(
            backend::resolve_tip(&repo, &nsid, created.object).unwrap(),
            Some(winner.oid()),
            "shared live tip survived identical-write loser's cleanup"
        );
        assert!(
            store.get::<Tags>(created.object).is_ok(),
            "live tip wasn't deleted out from under the object"
        );
    }

    #[test]
    fn collect_refuses_a_graph_past_its_limit() {
        let (_dir, repo) = fixture();
        let key = signer(34);
        let nsid = Tag::type_name();
        let payload = Tag::Add("nel".into()).encode().unwrap();
        let root =
            backend::write_change(&cob_home(), &repo, &nsid, &payload, &[], None, &key, at(0))
                .unwrap();
        let object = CobId::new(root.oid());
        let tip = (1..4).fold(root, |parent, i| {
            backend::write_change(
                &cob_home(),
                &repo,
                &nsid,
                &payload,
                &[parent],
                Some(object),
                &key,
                at(i),
            )
            .unwrap()
        });

        assert!(matches!(
            backend::collect(&repo, tip, object, 2, None),
            Err(CobError::HistoryTooLong(_))
        ));
        assert_eq!(
            backend::collect(&repo, tip, object, 10, None)
                .unwrap()
                .len(),
            4
        );
    }

    #[test]
    fn changes_since_returns_a_suffix_enforces_shape_and_rejects_a_non_ancestor() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(60);

        let created = store
            .create(&cob_home(), &Tag::Add("nel".into()), &key, at(1))
            .unwrap();
        let full = store.changes_since::<Tags>(created.object, None).unwrap();
        assert_eq!(full.tip, created.tip);
        assert_eq!(
            full.changes.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![created.tip]
        );

        let second = store
            .update(
                &cob_home(),
                created.object,
                &Tag::Add("olaren".into()),
                &key,
                at(2),
            )
            .unwrap();
        let third = store
            .update(
                &cob_home(),
                created.object,
                &Tag::Add("teq".into()),
                &key,
                at(3),
            )
            .unwrap();

        let delta = store
            .changes_since::<Tags>(created.object, Some(created.tip))
            .unwrap();
        assert_eq!(delta.tip, third);
        assert_eq!(
            delta.changes.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![second, third],
            "delta is the appended changes in causal order instead of whole graph"
        );

        let caught_up = store
            .changes_since::<Tags>(created.object, Some(third))
            .unwrap();
        assert!(caught_up.changes.is_empty());
        assert_eq!(caught_up.tip, third);

        let (_diverged_dir, diverged_repo) = fixture();
        let diverged = linear_chain(&diverged_repo, &signer(71), &["nel", "olaren"]);
        let stranger = ChangeId::new(knot_types::Oid::from_hex(&"a".repeat(40)).unwrap());
        assert!(
            matches!(
                CobStore::new(&diverged_repo).changes_since::<Tags>(diverged, Some(stranger)),
                Err(CobError::DivergedTip { .. })
            ),
            "a since that doesn't descend from the indexed tip is refused, not applied onto stale state"
        );

        let (_forked_dir, forked_repo) = fixture();
        let forked = forked_tag_object(&forked_repo, &signer(70), "nel", "olaren", "teq");
        let forked_store = CobStore::new(&forked_repo);
        assert!(
            matches!(
                forked_store.get::<LinearTags>(forked),
                Err(CobError::ForkedHistory { .. })
            ),
            "materialization fails closed on forked linear history"
        );
        assert!(
            matches!(
                forked_store.changes_since::<LinearTags>(forked, None),
                Err(CobError::ForkedHistory { .. })
            ),
            "changes_since rejects the same fork instead of replaying it for the index"
        );
        assert!(
            forked_store.changes_since::<Tags>(forked, None).is_ok(),
            "convergent class still replays the same graph"
        );
    }

    struct LinearTags;

    impl Evaluate for LinearTags {
        type State = BTreeSet<String>;
        type Change = Tag;

        const HISTORY: HistoryModel = HistoryModel::Linear;

        fn initial() -> Self::State {
            BTreeSet::new()
        }

        fn apply(state: Self::State, change: Self::Change, author: &ActorId) -> Self::State {
            Tags::apply(state, change, author)
        }
    }

    #[test]
    fn verify_accepts_the_owner_and_rejects_a_foreign_signer_or_mismatched_type() {
        let (_dir, repo) = fixture();
        let store = CobStore::new(&repo);
        let key = signer(51);
        let object = linear_chain(&repo, &key, &["nel", "olaren"]);
        let owner = ActorId::from_secp256k1(key.public_key().as_bytes());
        assert!(store.verify::<Tags>(&cob_home(), object, &owner).is_ok());

        let stranger = ActorId::from_secp256k1(signer(52).public_key().as_bytes());
        assert!(matches!(
            store.verify::<Tags>(&cob_home(), object, &stranger),
            Err(CobError::UnverifiedChange { .. })
        ));

        let (_other_dir, other_repo) = fixture();
        let key = signer(53);
        let foreign = TypeName::new("org.tangled.test.other").unwrap();
        let root = tag_root(&other_repo, &key, "nel", at(1));
        let object = CobId::new(root.oid());
        let child = backend::write_change(
            &cob_home(),
            &other_repo,
            &foreign,
            &Tag::Add("olaren".into()).encode().unwrap(),
            &[root],
            Some(object),
            &key,
            at(2),
        )
        .unwrap();
        publish(&other_repo, object, child);
        let owner = ActorId::from_secp256k1(key.public_key().as_bytes());
        assert!(
            matches!(
                CobStore::new(&other_repo).verify::<Tags>(&cob_home(), object, &owner),
                Err(CobError::UnexpectedChangeType { .. })
            ),
            "owner-signed change whose type doesn't match namespace is refused at import"
        );
    }

    fn ops_and_perm() -> impl Strategy<Value = (Vec<(bool, u8)>, Vec<u32>)> {
        prop::collection::vec((any::<bool>(), 0u8..4u8), 1..8usize).prop_flat_map(|ops| {
            let len = ops.len();
            (Just(ops), prop::collection::vec(any::<u32>(), len))
        })
    }

    fn permutation(keys: &[u32]) -> Vec<usize> {
        let mut order: Vec<usize> = (0..keys.len()).collect();
        order.sort_by_key(|&index| keys[index]);
        order
    }

    fn model_state(ops: &[(bool, u8)]) -> BTreeSet<String> {
        ops.iter().fold(
            BTreeSet::from(["base".to_string()]),
            |mut state, (is_add, subject)| {
                let name = format!("s{subject}");
                if *is_add {
                    state.insert(name);
                } else {
                    state.remove(&name);
                }
                state
            },
        )
    }

    fn build_repo(ops: &[(bool, u8)], creation_order: &[usize]) -> (TempDir, Repo, CobId) {
        let (dir, repo) = fixture();
        let key = signer(500);
        let nsid = Tag::type_name();
        let root = tag_root(&repo, &key, "base", at(1));
        let object = CobId::new(root.oid());
        let child = |index: usize| {
            let (is_add, subject) = ops[index];
            let name = format!("s{subject}");
            let payload = if is_add {
                Tag::Add(name)
            } else {
                Tag::Remove(name)
            };
            backend::write_change(
                &cob_home(),
                &repo,
                &nsid,
                &payload.encode().unwrap(),
                &[root],
                Some(object),
                &key,
                at(index as i64 + 2),
            )
            .unwrap()
        };
        creation_order.iter().for_each(|&index| {
            child(index);
        });
        let parents: Vec<ChangeId> = (0..ops.len()).map(child).collect();
        let merge = backend::write_change(
            &cob_home(),
            &repo,
            &nsid,
            &Tag::Remove("absent".into()).encode().unwrap(),
            &parents,
            Some(object),
            &key,
            at(ops.len() as i64 + 2),
        )
        .unwrap();
        publish(&repo, object, merge);
        (dir, repo, object)
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 32, ..ProptestConfig::default() })]

        #[test]
        fn prop_concurrent_changes_converge_to_the_causal_order((ops, keys) in ops_and_perm()) {
            let identity: Vec<usize> = (0..ops.len()).collect();
            let model = model_state(&ops);

            let (_canon_dir, canon_repo, canon_object) = build_repo(&ops, &identity);
            let canonical = CobStore::new(&canon_repo)
                .get::<Tags>(canon_object)
                .unwrap()
                .into_state();

            let (_perm_dir, perm_repo, perm_object) = build_repo(&ops, &permutation(&keys));
            let permuted = CobStore::new(&perm_repo)
                .get::<Tags>(perm_object)
                .unwrap()
                .into_state();

            prop_assert_eq!(&canonical, &model);
            prop_assert_eq!(&permuted, &model);
        }
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct Opening {
        address: knot_types::RecordAddress,
        author: knot_types::AccountDid,
        produces: RecordCid,
        text: String,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct Editing {
        author: knot_types::AccountDid,
        from: RecordCid,
        produces: RecordCid,
        text: String,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    struct Erasure {
        author: knot_types::AccountDid,
        from: RecordCid,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    #[serde(tag = "op", content = "data", rename_all = "snake_case")]
    enum NoteChange {
        Open(Opening),
        Edit(Editing),
        Erase(Erasure),
    }

    impl ChangePayload for NoteChange {
        const TYPE: &'static str = "org.tangled.test.note";

        fn address(&self) -> Option<knot_types::RecordAddress> {
            match self {
                Self::Open(opening) => Some(opening.address.clone()),
                Self::Edit(_) | Self::Erase(_) => None,
            }
        }

        fn emits(&self) -> Emits {
            match self {
                Self::Open(opening) => Emits::Version(opening.produces),
                Self::Edit(editing) => Emits::Version(editing.produces),
                Self::Erase(_) => Emits::Tombstone,
            }
        }

        fn collection() -> Option<knot_types::RecordCollection> {
            knot_types::RecordCollection::new(Self::TYPE).ok()
        }
    }

    impl Authored for NoteChange {
        fn author(&self) -> &knot_types::AccountDid {
            match self {
                Self::Open(opening) => &opening.author,
                Self::Edit(editing) => &editing.author,
                Self::Erase(erasure) => &erasure.author,
            }
        }
    }

    #[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct Note {
        author: Option<knot_types::AccountDid>,
        version: Option<RecordCid>,
        text: Vec<String>,
    }

    struct Notes;

    impl Evaluate for Notes {
        type State = Note;
        type Change = NoteChange;

        const HISTORY: HistoryModel = HistoryModel::Convergent;

        fn initial() -> Self::State {
            Note::default()
        }

        fn apply(mut state: Self::State, change: Self::Change, _author: &ActorId) -> Self::State {
            match change {
                NoteChange::Open(opening) => {
                    state.author = Some(opening.author);
                    state.version = Some(opening.produces);
                    state.text.push(opening.text);
                }
                NoteChange::Edit(editing) => {
                    state.version = Some(editing.produces);
                    state.text.push(editing.text);
                }
                NoteChange::Erase(_) => {
                    state.version = None;
                    state.text.clear();
                }
            }
            state
        }
    }

    impl Checkpoint for Notes {
        const SNAPSHOT_STRIDE: SnapshotStride = SnapshotStride::new(4);
        fn checkpoint_size(state: &Self::State) -> StateSize {
            StateSize::new(state.text.len())
        }
    }

    impl Authorize for Notes {
        fn may_create(cx: &WriteContext<'_>) -> Decision {
            cx.permission().contributes()
        }

        fn may_append(cx: &WriteContext<'_>, state: &Self::State, change: &Self::Change) -> Append {
            let owns = state.author.as_ref() == Some(cx.actor());
            match (
                change,
                owns || cx.permission().moderates().is_allowed(),
                state.version,
            ) {
                (NoteChange::Open(_), ..) | (_, false, _) => Append::Deny,
                (_, true, None) => Append::Deny,
                (
                    NoteChange::Edit(Editing { from, .. })
                    | NoteChange::Erase(Erasure { from, .. }),
                    true,
                    Some(current),
                ) if *from != current => Append::Stale { current },
                (NoteChange::Edit(_) | NoteChange::Erase(_), true, Some(_)) => Append::Allow,
            }
        }
    }

    fn note_address(rkey: &str) -> knot_types::RecordAddress {
        knot_types::RecordAddress::new(
            knot_types::RecordCollection::new("org.tangled.test.note").unwrap(),
            knot_types::RecordRkey::new(rkey).unwrap(),
        )
    }

    fn who(suffix: &str) -> knot_types::AccountDid {
        knot_types::AccountDid::new(format!("did:plc:{suffix}")).unwrap()
    }

    fn note_record(text: &str) -> (RecordBody, RecordCid) {
        let body = RecordBody::new(
            serde_ipld_dagcbor::to_vec(&std::collections::BTreeMap::from([(
                "text",
                text.to_owned(),
            )]))
            .unwrap(),
        )
        .unwrap();
        let cid = body.cid();
        (body, cid)
    }

    fn opened(author: &str, rkey: &str, text: &str) -> Materialized<NoteChange> {
        let (body, produces) = note_record(text);
        Materialized {
            change: NoteChange::Open(Opening {
                address: note_address(rkey),
                author: who(author),
                produces,
                text: text.to_owned(),
            }),
            record: Record::version(body),
        }
    }

    fn edited(author: &str, from: RecordCid, text: &str) -> Materialized<NoteChange> {
        let (body, produces) = note_record(text);
        Materialized {
            change: NoteChange::Edit(Editing {
                author: who(author),
                from,
                produces,
                text: text.to_owned(),
            }),
            record: Record::version(body),
        }
    }

    fn erased(author: &str, from: RecordCid) -> Materialized<NoteChange> {
        Materialized {
            change: NoteChange::Erase(Erasure {
                author: who(author),
                from,
            }),
            record: Record::Tombstone,
        }
    }
    fn with_record(
        materialized: Materialized<NoteChange>,
        record: Record,
    ) -> Materialized<NoteChange> {
        Materialized {
            change: materialized.change,
            record,
        }
    }

    fn squid() -> RepoDid {
        RepoDid::new("did:plc:squid").unwrap()
    }

    fn context<'a>(
        actor: &'a knot_types::AccountDid,
        repo: &'a RepoDid,
        role: RepoRole,
    ) -> WriteContext<'a> {
        WriteContext::new(
            actor,
            repo,
            ContributionPermission::new(Blocked::No, role, ContributionPolicy::Anyone),
        )
    }

    fn note_append(
        store: &CobStore,
        object: CobId,
        key: &K256Signer,
        materialized: Materialized<NoteChange>,
        when: UnixSeconds,
    ) -> Result<Option<ChangeId>, CobError> {
        store.retrying_append::<Notes, CobError>(&cob_home(), object, key, when, None, |_state| {
            Ok(Some(materialized.clone()))
        })
    }
    fn opened_note(seed: u64) -> (TempDir, Repo, Created, RecordCid) {
        let (dir, repo) = fixture();
        let first = opened("nel", "3lubrptx57d22", "kelp");
        let Emits::Version(live) = first.change.emits() else {
            panic!("an opened note emits a version")
        };
        let created = CobStore::new(&repo)
            .create_materialized(&cob_home(), &first, &signer(seed), at(1))
            .unwrap();
        (dir, repo, created, live)
    }

    #[test]
    fn a_bare_change_and_a_tombstoned_record_stay_apart_through_git() {
        let (_dir, repo, created, opened_cid) = opened_note(11);
        let key = signer(11);
        let store = CobStore::new(&repo);
        note_append(
            &store,
            created.object,
            &key,
            erased("nel", opened_cid),
            at(2),
        )
        .unwrap();

        let records: Vec<Record> = store
            .changes_since::<Notes>(created.object, None)
            .unwrap()
            .changes
            .into_iter()
            .map(|change| change.record)
            .collect();
        assert_eq!(
            records,
            vec![Record::version(note_record("kelp").0), Record::Tombstone,],
            "version this change wrote, and tombstone that erased it, live apart in git"
        );

        let tags = linear_chain(&repo, &key, &["base"]);
        let bare: Vec<Record> = store
            .changes_since::<Tags>(tags, None)
            .unwrap()
            .changes
            .into_iter()
            .map(|change| change.record)
            .collect();
        assert_eq!(
            bare,
            vec![Record::Bare],
            "change that doesn't emit records, and change that erases one, are different facts"
        );
    }

    #[test]
    fn a_change_cant_move_or_invent_the_address_its_object_was_opened_at() {
        let (_dir, repo, created, live) = opened_note(12);
        let key = signer(12);
        let store = CobStore::new(&repo);

        let moved = note_append(
            &store,
            created.object,
            &key,
            opened("nel", "3lubrptx57d33", "elsewhere"),
            at(2),
        );
        assert!(
            matches!(moved, Err(CobError::AddressMoved { .. })),
            "Object materializes at one address for its whole life, got {moved:?}"
        );
        assert!(
            note_append(
                &store,
                created.object,
                &key,
                opened("nel", "3lubrptx57d22", "same place"),
                at(3),
            )
            .is_ok(),
            "Root's address is the one later change may name"
        );

        let bare = store
            .create_materialized(&cob_home(), &erased("nel", live), &key, at(1))
            .unwrap();
        let invented = note_append(
            &store,
            bare.object,
            &key,
            opened("nel", "3lubrptx57d44", "late"),
            at(2),
        );
        assert!(
            matches!(invented, Err(CobError::AddressAdded { .. })),
            "Object with no record can't grow one after its root, got {invented:?}"
        );
    }

    #[test]
    fn a_declared_record_and_the_stored_one_are_one_or_the_write_stops() {
        let (_dir, repo) = fixture();
        let key = signer(13);
        let store = CobStore::new(&repo);
        let (_, claimed) = note_record("kelp");
        let mismatched = store.create_materialized(
            &cob_home(),
            &with_record(
                opened("nel", "3lubrptx57d22", "kelp"),
                Record::version(note_record("someone else's words").0),
            ),
            &key,
            at(1),
        );
        assert!(
            matches!(mismatched, Err(CobError::RecordMisclaimed { .. })),
            "named version and stored version differ, got {mismatched:?}"
        );
        let unwritten = store.create_materialized(
            &cob_home(),
            &with_record(opened("nel", "3lubrptx57d22", "kelp"), Record::Bare),
            &key,
            at(1),
        );
        assert!(
            matches!(unwritten, Err(CobError::RecordUnwritten { .. })),
            "Change that names its record has to store said record, got {unwritten:?}"
        );
        let erasing = store.create_materialized(
            &cob_home(),
            &with_record(
                erased("nel", claimed),
                Record::version(note_record("kelp").0),
            ),
            &key,
            at(1),
        );
        assert!(
            matches!(erasing, Err(CobError::TombstoneUnwritten)),
            "Change that erases its record stores tombstone, not version, got {erasing:?}"
        );
    }

    #[test]
    fn impersonated_bylines_never_reach_git() {
        let nel = who("nel");
        let repo_did = squid();
        let cx = context(&nel, &repo_did, RepoRole::Stranger);
        let impersonation = Approved::signed_by(&cx, opened("olaren", "3lubrptx57d22", "kelp"));
        assert!(
            matches!(impersonation, Err(CobError::Impersonation { .. })),
            "Engine, not handler, is where stranger's byline gets turned away"
        );
        assert!(Approved::signed_by(&cx, opened("nel", "3lubrptx57d22", "kelp")).is_ok());
    }

    #[test]
    fn the_policy_opens_an_object_and_the_author_or_a_moderator_edits_it() {
        let (_dir, repo) = fixture();
        let key = signer(14);
        let store = CobStore::new(&repo);
        let (nel, olaren) = (who("nel"), who("olaren"));

        let repo_did = squid();
        let closed = WriteContext::new(
            &nel,
            &repo_did,
            ContributionPermission::new(
                Blocked::No,
                RepoRole::Stranger,
                ContributionPolicy::Collaborators,
            ),
        );
        let refused = store.create_approved::<Notes>(
            &cob_home(),
            &Approved::signed_by(&closed, opened("nel", "3lubrptx57d22", "kelp")).unwrap(),
            &key,
            at(1),
        );
        let sentence = refused.as_ref().unwrap_err().to_string();
        assert!(
            matches!(refused, Err(CobError::CreateRejected { .. }))
                && sentence.contains("stranger, where contribution policy is collaborators"),
            "Stranger can't open objects on a collaborator-only repository, \
                and 403 sentence names policy, got {sentence}"
        );

        let author = context(&nel, &repo_did, RepoRole::Stranger);
        let first = opened("nel", "3lubrptx57d22", "kelp");
        let Emits::Version(live) = first.change.emits() else {
            panic!("an opened note emits a version")
        };
        let created = store
            .create_approved::<Notes>(
                &cob_home(),
                &Approved::signed_by(&author, first).unwrap(),
                &key,
                at(1),
            )
            .unwrap();

        let stranger = context(&olaren, &repo_did, RepoRole::Stranger);
        let intruded = store.append_approved::<Notes>(
            &cob_home(),
            created.object,
            &Approved::signed_by(&stranger, edited("olaren", live, "not yours")).unwrap(),
            &key,
            at(2),
        );
        assert!(
            matches!(intruded, Err(CobError::AppendRejected { .. })),
            "Edit is author's, got {intruded:?}"
        );

        let maintainer = context(&olaren, &repo_did, RepoRole::Collaborator);
        assert!(
            store
                .append_approved::<Notes>(
                    &cob_home(),
                    created.object,
                    &Approved::signed_by(&maintainer, erased("olaren", live)).unwrap(),
                    &key,
                    at(3),
                )
                .is_ok(),
            "Maintainer override is what makes the operator able to moderate"
        );
    }

    #[test]
    fn two_edits_from_one_materialized_state_end_as_one_write_and_one_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let did = squid();
        let repo = layout.create(&did).unwrap();
        let key = signer(15);
        let nel = who("nel");
        let cx = context(&nel, &did, RepoRole::Stranger);
        let first = opened("nel", "3lubrptx57d22", "kelp");
        let Emits::Version(live) = first.change.emits() else {
            panic!("an opened note emits a version")
        };
        let object = CobStore::new(&repo)
            .create_approved::<Notes>(
                &cob_home(),
                &Approved::signed_by(&cx, first).unwrap(),
                &key,
                at(1),
            )
            .unwrap()
            .object;
        drop(repo);

        let outcomes: Vec<Result<ChangeId, CobError>> = std::thread::scope(|scope| {
            let handles: Vec<_> = ["one", "two"]
                .into_iter()
                .map(|text| {
                    let layout = layout.clone();
                    let did = &did;
                    let key = &key;
                    let nel = &nel;
                    scope.spawn(move || {
                        let repo = layout.open(did).unwrap();
                        let cx = context(nel, did, RepoRole::Stranger);
                        CobStore::new(&repo).append_approved::<Notes>(
                            &cob_home(),
                            object,
                            &Approved::signed_by(&cx, edited("nel", live, text)).unwrap(),
                            key,
                            at(2),
                        )
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("Edit thread runs to its answer"))
                .collect()
        });

        assert_eq!(
            outcomes.iter().filter(|outcome| outcome.is_ok()).count(),
            1,
            "one edit from a shared version is stored, got {outcomes:?}"
        );
        let expected_uri = note_address("3lubrptx57d22").at_uri(&did);
        assert_eq!(
            outcomes
                .iter()
                .filter(|outcome| matches!(
                    outcome,
                    Err(CobError::StaleRecord { current, uri, .. })
                        if *current != live && *uri == expected_uri
                ))
                .count(),
            1,
            "loser reads at-uri and current version, for rebasing, got {outcomes:?}"
        );
    }

    fn note_change(
        repo: &Repo,
        key: &K256Signer,
        materialized: &Materialized<NoteChange>,
        parents: &[ChangeId],
        object: Option<CobId>,
        when: UnixSeconds,
    ) -> ChangeId {
        backend::write_change_with_record(
            &cob_home(),
            repo,
            &NoteChange::type_name(),
            &materialized.change.encode().unwrap(),
            &materialized.record,
            parents,
            object,
            key,
            when,
        )
        .unwrap()
    }

    #[test]
    fn a_forked_social_history_replays_through_the_convergent_arm() {
        let (_dir, repo) = fixture();
        let key = signer(16);
        let store = CobStore::new(&repo);
        let root_change = opened("nel", "3lubrptx57d22", "kelp");
        let Emits::Version(live) = root_change.change.emits() else {
            panic!("an opened note emits a version")
        };
        let root = note_change(&repo, &key, &root_change, &[], None, at(1));
        let object = CobId::new(root.oid());

        let left_change = edited("nel", live, "left");
        let right_change = edited("nel", live, "right");
        let left = note_change(&repo, &key, &left_change, &[root], Some(object), at(2));
        let right = note_change(&repo, &key, &right_change, &[root], Some(object), at(3));
        let merge_change = edited("nel", live, "merged");
        let merge = note_change(
            &repo,
            &key,
            &merge_change,
            &[left, right],
            Some(object),
            at(4),
        );
        repo.update_ref(&RefUpdate::Create {
            name: backend::cob_ref_name(&NoteChange::type_name(), object).unwrap(),
            new: merge.oid(),
        })
        .unwrap();

        let replayed = store.get::<Notes>(object).unwrap();
        assert_eq!(
            replayed.state().text,
            vec!["kelp", "left", "right", "merged"],
            "Causal order puts fork's branches in timestamp order under merge"
        );
        let Emits::Version(merged) = merge_change.change.emits() else {
            panic!("an edit emits a version")
        };
        assert_eq!(
            replayed.state().version,
            Some(merged),
            "the current version is the merge's, which replay order reaches last"
        );
        let again = store.get::<Notes>(object).unwrap();
        assert_eq!(
            serde_ipld_dagcbor::to_vec(replayed.state()).unwrap(),
            serde_ipld_dagcbor::to_vec(again.state()).unwrap(),
            "a second replay of one forked history reaches byte-identical state"
        );
    }

    fn note_fan(creation_order: &[usize]) -> (TempDir, Repo, CobId) {
        let (dir, repo) = fixture();
        let key = signer(600);
        let root_change = opened("nel", "3lubrptx57d22", "kelp");
        let Emits::Version(live) = root_change.change.emits() else {
            panic!("an opened note emits a version")
        };
        let root = note_change(&repo, &key, &root_change, &[], None, at(1));
        let object = CobId::new(root.oid());
        let edit = |index: usize| {
            let change = edited("nel", live, &format!("edit{index}"));
            note_change(
                &repo,
                &key,
                &change,
                &[root],
                Some(object),
                at(index as i64 + 2),
            )
        };
        creation_order.iter().for_each(|&index| {
            edit(index);
        });
        let parents: Vec<ChangeId> = (0..creation_order.len()).map(edit).collect();
        let merge = note_change(
            &repo,
            &key,
            &edited("nel", live, "merged"),
            &parents,
            Some(object),
            at(creation_order.len() as i64 + 2),
        );
        repo.update_ref(&RefUpdate::Create {
            name: backend::cob_ref_name(&NoteChange::type_name(), object).unwrap(),
            new: merge.oid(),
        })
        .unwrap();
        (dir, repo, object)
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 32, ..ProptestConfig::default() })]

        #[test]
        fn prop_a_social_fork_replays_the_same_whatever_order_its_changes_arrived(
            keys in prop::collection::vec(any::<u32>(), 1..8usize)
        ) {
            let identity: Vec<usize> = (0..keys.len()).collect();
            let (_canon_dir, canon_repo, canon_object) = note_fan(&identity);
            let canonical = CobStore::new(&canon_repo).get::<Notes>(canon_object).unwrap();
            let (_perm_dir, perm_repo, perm_object) = note_fan(&permutation(&keys));
            let permuted = CobStore::new(&perm_repo).get::<Notes>(perm_object).unwrap();

            let expected: Vec<String> = std::iter::once("kelp".to_owned())
                .chain((0..keys.len()).map(|index| format!("edit{index}")))
                .chain(std::iter::once("merged".to_owned()))
                .collect();
            prop_assert_eq!(&canonical.state().text, &expected);
            prop_assert_eq!(
                serde_ipld_dagcbor::to_vec(canonical.state()).unwrap(),
                serde_ipld_dagcbor::to_vec(permuted.state()).unwrap(),
                "Fold order is causal sort, not the order git took objects in"
            );
        }
    }

    #[test]
    fn a_fork_of_one_edit_replays_root_edit_and_merge_once_each() {
        let (_dir, repo, object) = note_fan(&[0]);
        let replayed = CobStore::new(&repo).get::<Notes>(object).unwrap();
        assert_eq!(
            replayed.state().text,
            vec!["kelp", "edit0", "merged"],
            "replay order is causal sort, not the order git took objects in"
        );
    }

    #[test]
    fn a_merge_that_forks_below_a_checkpoint_replays_from_the_root_instead_of_double_counting() {
        let (_dir, repo, created, mut live) = opened_note(17);
        let key = signer(17);
        let store = CobStore::new(&repo);
        let object = created.object;
        let below = (2..=Notes::SNAPSHOT_STRIDE.get() as i64).fold(created.tip, |_, step| {
            let edit = edited("nel", live, &format!("step{step}"));
            let Emits::Version(next) = edit.change.emits() else {
                panic!("an edit emits a version")
            };
            live = next;
            note_append(&store, object, &key, edit, at(step))
                .unwrap()
                .expect("Edit is stored")
        });
        let snapshot = backend::checkpoint_ref_name(&NoteChange::type_name(), object).unwrap();
        assert!(
            repo.find_ref(&snapshot).unwrap().is_some(),
            "stride has to have written its checkpoint, or this test doesn't prove anything"
        );

        let root = ChangeId::new(object.oid());
        let side_change = edited("nel", live, "side");
        let side = note_change(&repo, &key, &side_change, &[root], Some(object), at(20));
        let merge_change = edited("nel", live, "merged");
        let merge = note_change(
            &repo,
            &key,
            &merge_change,
            &[below, side],
            Some(object),
            at(21),
        );
        repo.update_ref(&RefUpdate::Update {
            name: backend::cob_ref_name(&NoteChange::type_name(), object).unwrap(),
            old: below.oid(),
            new: merge.oid(),
        })
        .unwrap();

        let (materialized, tip) = store.materialize::<Notes>(object).unwrap();
        let replayed = store.get::<Notes>(object).unwrap();
        assert_eq!(tip, merge);
        assert_eq!(
            materialized,
            *replayed.state(),
            "checkpoint is abandoned, rather than trusted, delta under that mr checkpoint would count its prefix twice"
        );
        assert_eq!(
            materialized.text.len(),
            Notes::SNAPSHOT_STRIDE.get() + 2,
            "Fold counts each change once: root, its edits, side and merge"
        );
    }

    #[test]
    fn a_failed_chain_leaves_the_prefix_another_writer_already_published() {
        let (_dir, repo, created, live) = opened_note(18);
        let key = signer(18);
        let store = CobStore::new(&repo);

        let shared = edited("nel", live, "shared");
        let published = note_append(&store, created.object, &key, shared.clone(), at(2))
            .unwrap()
            .expect("First writer stores its edit");

        let refused = store.chain(
            &cob_home(),
            created.object,
            &NoteChange::type_name(),
            created.tip,
            [
                (&shared.change, &shared.record, at(2)),
                (
                    &edited("nel", live, "unwritten").change,
                    &Record::Bare,
                    at(3),
                ),
            ],
            &key,
        );
        assert!(
            matches!(refused, Err(CobError::RecordUnwritten { .. })),
            "Second change of chain names record, which said change doesn't store, got {refused:?}"
        );

        assert_eq!(
            backend::resolve_tip(&repo, &NoteChange::type_name(), created.object).unwrap(),
            Some(published.oid()),
            "Loser's cleanup left winner's tip alone"
        );
        assert!(
            store.get::<Notes>(created.object).is_ok(),
            "two chains sharing one prefix are content-addressed to one commit. Loser \
                mustn't pull it out from under winner"
        );
    }

    #[test]
    fn a_change_past_the_byte_limit_doesnt_reach_git() {
        let (_dir, repo) = fixture();
        let key = signer(19);
        let store = CobStore::new(&repo);
        let fat = "x".repeat(knot_types::MAX_RECORD_BYTES + 1);
        let refused = store.create(&cob_home(), &Tag::Add(fat), &key, at(1));
        assert!(
            matches!(
                refused,
                Err(CobError::ChangeTooLarge {
                    blob: "payload",
                    ..
                })
            ),
            "Payload past limit is refused before blob is written, got {refused:?}"
        );
        assert!(
            loose_commits(&repo).is_empty(),
            "Change store turned away didn't reach any commit"
        );
    }

    #[test]
    fn a_replayed_create_answers_with_the_object_it_already_made() {
        let (_dir, repo) = fixture();
        let key = signer(20);
        let store = CobStore::new(&repo);
        let first = store
            .create(&cob_home(), &Tag::Add("base".into()), &key, at(1))
            .unwrap();
        let replayed = store
            .create(&cob_home(), &Tag::Add("base".into()), &key, at(1))
            .unwrap();
        assert_eq!(
            replayed, first,
            "content-addressed create makes client's retry, after timeout, return same object, rather than error about ref that already exists"
        );

        store
            .update(
                &cob_home(),
                first.object,
                &Tag::Add("later".into()),
                &key,
                at(2),
            )
            .unwrap();
        let grown = store.create(&cob_home(), &Tag::Add("base".into()), &key, at(1));
        assert!(
            matches!(grown, Err(CobError::StaleTip { .. })),
            "Replay of root whose object has moved on conflicts, got {grown:?}"
        );
    }

    #[test]
    fn the_alias_table_maps_both_ways() {
        let legacy = TypeName::new("sh.tangled.repo.collaborator").unwrap();
        let modern = TypeName::new("org.tangled.graph.collaborator").unwrap();
        assert_eq!(modernized_type_of(&legacy), Some(modern.clone()));
        assert_eq!(legacy_type_of(&modern), Some(legacy.clone()));
        assert!(accepts_change_type(&modern, &legacy));
        assert!(accepts_change_type(&modern, &modern));
        let stranger = TypeName::new("org.tangled.feed.comment").unwrap();
        assert!(!accepts_change_type(&modern, &stranger));
        assert_eq!(legacy_type_of(&stranger), None);
        assert_eq!(modernized_type_of(&stranger), None);
    }

    #[test]
    fn legacy_cob_refs_rename_to_their_modern_type_once() {
        let (dir, repo) = fixture();
        let object = CobId::new(Oid::from_hex("4444444444444444444444444444444444444444").unwrap());
        let legacy = RefName::new(format!(
            "refs/cobs/sh.tangled.knot.member/{}",
            object.oid().to_hex()
        ))
        .unwrap();
        let tip = Oid::from_hex("5555555555555555555555555555555555555555").unwrap();
        repo.set_reference(&legacy, tip).unwrap();
        let legacy_checkpoint = RefName::new(format!(
            "refs/cob-checkpoints/sh.tangled.repo.collaborator/{}",
            object.oid().to_hex()
        ))
        .unwrap();
        repo.set_reference(&legacy_checkpoint, tip).unwrap();

        assert_eq!(migrate_legacy_refs(&repo).unwrap(), 2);
        let modern =
            cob_ref_name(&TypeName::new("org.tangled.knot.member").unwrap(), object).unwrap();
        assert_eq!(repo.find_ref(&modern).unwrap(), Some(tip));
        assert_eq!(repo.find_ref(&legacy).unwrap(), None);
        let modern_checkpoint = checkpoint_ref_name(
            &TypeName::new("org.tangled.graph.collaborator").unwrap(),
            object,
        )
        .unwrap();
        assert_eq!(repo.find_ref(&modern_checkpoint).unwrap(), Some(tip));
        assert_eq!(repo.find_ref(&legacy_checkpoint).unwrap(), None);
        assert_eq!(
            migrate_legacy_refs(&repo).unwrap(),
            0,
            "a second sweep finds no refs left to rename"
        );
        drop(dir);
    }
}
