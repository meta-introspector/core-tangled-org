use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{LazyLock, Mutex};

use knot_cob::{Change, ChangePayload, CobId, CobStore, Delta, HistoryModel};
use knot_resource::StructureBytes;
use knot_types::{
    AccountDid, ChangeId, RecordAddress, RecordCid, RecordCollection, RecordRkey, RepoDid,
    SubjectNumber, TypeName, UnixSeconds,
};

use crate::coverage::Resolved;
use crate::error::IndexError;
use crate::intern::{AccountKey, CollectionKey, Interner, RecordKey, RepoKey};

const REPO_LOCK_STRIPES: usize = 256;

knot_types::scalar_newtype! {
    pub struct SocialResidencyBytes(u64) => ordered;
    struct TouchStamp(u64) => ordered;
}

impl SocialResidencyBytes {
    pub const DEFAULT: Self = Self::new(256 * 1024 * 1024);
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Slot {
    collection: CollectionKey,
    rkey: RecordKey,
}

impl Slot {
    fn of(interner: &Interner, address: &RecordAddress) -> Self {
        Self {
            collection: interner.intern_collection(address.collection()),
            rkey: interner.key_of(address.rkey()),
        }
    }

    fn known(interner: &Interner, address: &RecordAddress) -> Option<Self> {
        Some(Self {
            collection: interner.collection(address.collection())?,
            rkey: interner.known_key(address.rkey())?,
        })
    }

    fn address(self, interner: &Interner) -> RecordAddress {
        RecordAddress::new(
            interner.resolve_collection(self.collection),
            RecordRkey::new(interner.key_str(self.rkey))
                .expect("An interned record key spells a valid rkey"),
        )
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocialEntryState {
    Serving(RecordCid),
    Erased,
    Contested,
}

impl SocialEntryState {
    pub const fn serving(self) -> Option<RecordCid> {
        match self {
            Self::Serving(version) => Some(version),
            Self::Erased | Self::Contested => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocialEntry {
    pub address: RecordAddress,
    pub object: CobId,
    pub state: SocialEntryState,
}

type Labelings = Box<[knot_cobs::OpOperand]>;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Objected {
    slot: Slot,
    number: SubjectNumber,
    parent: Option<Slot>,
    reacted: Option<ReactionPlacement>,
    labeled: Option<Labelings>,
    created_at: UnixSeconds,
    version: Option<RecordCid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReactionPlacement {
    actor: AccountKey,
    kind: knot_cobs::ReactionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Ordered(SubjectNumber, UnixSeconds, CobId);

impl Ordered {
    const fn of(objected: &Objected, object: CobId) -> Self {
        Self(objected.number, objected.created_at, object)
    }

    const fn object(self) -> CobId {
        self.2
    }
}

#[derive(Debug)]
struct RepoSocial {
    touched: AtomicU64,
    charged: BTreeMap<CobId, Progress>,
    objects: BTreeMap<CobId, Objected>,
    claiming: BTreeMap<Slot, BTreeSet<Ordered>>,
    addressed: BTreeMap<Slot, CobId>,
    children: BTreeMap<Slot, BTreeMap<CollectionKey, BTreeSet<Ordered>>>,
    numbered: BTreeMap<CollectionKey, BTreeSet<Ordered>>,
    reacted: BTreeMap<(Slot, AccountKey, knot_cobs::ReactionKind), BTreeSet<CobId>>,
    structure: StructureBytes,
}

impl RepoSocial {
    fn new(touched: TouchStamp) -> Self {
        Self {
            touched: AtomicU64::new(touched.get()),
            charged: BTreeMap::new(),
            objects: BTreeMap::new(),
            claiming: BTreeMap::new(),
            addressed: BTreeMap::new(),
            children: BTreeMap::new(),
            numbered: BTreeMap::new(),
            reacted: BTreeMap::new(),
            structure: StructureBytes::new(0),
        }
    }

    fn touch(&self, at: TouchStamp) {
        self.touched.store(at.get(), AtomicOrdering::Relaxed);
    }

    fn progress(&self, object: CobId) -> Option<Progress> {
        self.charged.get(&object).copied()
    }

    fn install(&mut self, object: CobId, projected: Projected) {
        let left = self.retract(object);
        self.structure =
            StructureBytes::new(self.structure.get().saturating_add(projected.bytes.get()));
        self.charged.insert(
            object,
            Progress {
                through: projected.through,
                bytes: projected.bytes,
                serving: projected.serving,
            },
        );
        let arrived = projected.objected.map(|objected| {
            let ordered = Ordered::of(&objected, object);
            self.claiming
                .entry(objected.slot)
                .or_default()
                .insert(ordered);
            self.numbered
                .entry(objected.slot.collection)
                .or_default()
                .insert(ordered);
            objected.parent.iter().for_each(|parent| {
                self.children
                    .entry(*parent)
                    .or_default()
                    .entry(objected.slot.collection)
                    .or_default()
                    .insert(ordered);
            });
            Self::reaction_key(&objected).iter().for_each(|key| {
                self.reacted.entry(*key).or_default().insert(object);
            });
            let slot = objected.slot;
            self.objects.insert(object, objected);
            slot
        });
        left.into_iter()
            .chain(arrived.filter(|slot| Some(*slot) != left))
            .for_each(|slot| self.settle(slot));
    }

    fn retract(&mut self, object: CobId) -> Option<Slot> {
        let charged = self
            .charged
            .remove(&object)
            .map_or(0, |progress| progress.bytes.get());
        self.structure = StructureBytes::new(self.structure.get().saturating_sub(charged));
        self.objects.remove(&object).map(|objected| {
            let ordered = Ordered::of(&objected, object);
            self.unlist(&objected, ordered);
            Self::without(&mut self.numbered, &objected.slot.collection, &ordered);
            Self::without(&mut self.claiming, &objected.slot, &ordered);
            Self::reaction_key(&objected)
                .iter()
                .for_each(|key| Self::without(&mut self.reacted, key, &object));
            objected.slot
        })
    }

    fn settle(&mut self, slot: Slot) {
        let Some(Ordered(.., winner)) = self
            .claiming
            .get(&slot)
            .and_then(|claiming| claiming.first().copied())
        else {
            self.addressed.remove(&slot);
            return;
        };
        self.addressed.insert(slot, winner);
        self.claiming
            .get(&slot)
            .into_iter()
            .flatten()
            .for_each(|Ordered(.., claimant)| {
                if *claimant != winner {
                    tracing::warn!(
                        object = %claimant,
                        "Second object under one record address never answers lookups"
                    );
                }
            });
    }

    fn labels_of(
        &self,
        interner: &Interner,
        subject: &Slot,
    ) -> BTreeMap<knot_cobs::DefRef, Vec<knot_cobs::OperandValue>> {
        let mut labels: BTreeMap<knot_cobs::DefRef, Vec<knot_cobs::OperandValue>> =
            BTreeMap::new();
        interner
            .collection(&knot_cobs::LabelOpCob::collection())
            .and_then(|ops| self.children.get(subject)?.get(&ops))
            .into_iter()
            .flatten()
            .map(|ordered| ordered.object())
            .filter(|object| self.is_serving(object))
            .filter_map(|object| self.objects.get(&object)?.labeled.as_ref())
            .flatten()
            .for_each(|operand| {
                let set = labels.entry(operand.key.clone()).or_default();
                match (operand.verb, operand.multiple) {
                    (knot_cobs::LabelVerb::Add, true) if !set.contains(&operand.value) => {
                        set.push(operand.value.clone());
                    }
                    (knot_cobs::LabelVerb::Add, true) => {}
                    (knot_cobs::LabelVerb::Add, false) => {
                        set.clear();
                        set.push(operand.value.clone());
                    }
                    (knot_cobs::LabelVerb::Delete, true) => {
                        set.retain(|standing| *standing != operand.value);
                    }
                    (knot_cobs::LabelVerb::Delete, false)
                        if set
                            .first()
                            .is_some_and(|standing| *standing == operand.value) =>
                    {
                        set.clear();
                    }
                    (knot_cobs::LabelVerb::Delete, false) => {}
                }
            });
        labels.retain(|_, values| !values.is_empty());
        labels
    }

    fn unlist(&mut self, objected: &Objected, ordered: Ordered) {
        objected.parent.iter().for_each(|parent| {
            let emptied = self.children.get_mut(parent).is_some_and(|kinds| {
                Self::without(kinds, &objected.slot.collection, &ordered);
                kinds.is_empty()
            });
            if emptied {
                self.children.remove(parent);
            }
        });
    }

    fn without<K: Ord, V: Ord>(index: &mut BTreeMap<K, BTreeSet<V>>, key: &K, value: &V) {
        let emptied = index.get_mut(key).is_some_and(|set| {
            set.remove(value);
            set.is_empty()
        });
        if emptied {
            index.remove(key);
        }
    }

    fn reaction_key(objected: &Objected) -> Option<(Slot, AccountKey, knot_cobs::ReactionKind)> {
        Some((
            objected.parent?,
            objected.reacted?.actor,
            objected.reacted?.kind,
        ))
    }

    fn contests(&self, object: &CobId, slot: &Slot) -> bool {
        self.addressed.get(slot) != Some(object)
    }

    fn answers(&self, object: &CobId) -> bool {
        self.objects
            .get(object)
            .is_some_and(|objected| !self.contests(object, &objected.slot))
    }

    fn serving(&self, object: CobId) -> Option<&Objected> {
        let objected = self.objects.get(&object)?;
        self.answers(&object).then_some(objected)
    }

    fn is_serving(&self, object: &CobId) -> bool {
        self.objects.get(object).is_some_and(|objected| {
            !self.contests(object, &objected.slot) && objected.version.is_some()
        })
    }

    fn live_at(&self, slot: &Slot) -> bool {
        self.addressed
            .get(slot)
            .is_some_and(|object| self.is_serving(object))
    }

    fn live_reaction(
        &self,
        subject: &Slot,
        actor: AccountKey,
        kind: knot_cobs::ReactionKind,
    ) -> Option<CobId> {
        self.reacted
            .get(&(*subject, actor, kind))?
            .iter()
            .copied()
            .find(|object| self.is_serving(object))
    }

    fn listed(&self, ordered: &BTreeSet<Ordered>) -> Vec<CobId> {
        ordered
            .iter()
            .map(|ordered| ordered.object())
            .filter(|object| self.answers(object))
            .collect()
    }

    fn state_of(&self, object: CobId, objected: &Objected) -> SocialEntryState {
        self.contests(&object, &objected.slot)
            .then_some(SocialEntryState::Contested)
            .or_else(|| objected.version.map(SocialEntryState::Serving))
            .unwrap_or(SocialEntryState::Erased)
    }

    fn serving_total(&self) -> StructureBytes {
        StructureBytes::new(
            self.charged
                .iter()
                .filter(|(object, _)| self.answers(object))
                .map(|(_, progress)| progress.serving.get())
                .fold(0, u64::saturating_add),
        )
    }

    fn serving_of(&self, object: CobId) -> Option<StructureBytes> {
        self.answers(&object)
            .then(|| self.charged.get(&object))
            .flatten()
            .map(|progress| progress.serving)
    }
}

#[derive(Debug, Clone, Copy)]
struct Progress {
    through: ChangeId,
    bytes: StructureBytes,
    serving: StructureBytes,
}

struct Projected {
    bytes: StructureBytes,
    serving: StructureBytes,
    through: ChangeId,
    objected: Option<Objected>,
}

impl Projected {
    fn of(
        base: StructureBytes,
        served: StructureBytes,
        delta: &Delta,
        objected: Option<Objected>,
    ) -> Self {
        let bytes = delta.changes.iter().fold(base.get(), |total, change| {
            let bytes_of = change.payload().len() + change.record.bytes().map_or(0, <[u8]>::len);
            total.saturating_add(bytes_of as u64)
        });
        Self {
            bytes: StructureBytes::new(bytes),
            serving: served,
            through: delta.tip,
            objected,
        }
    }
}

fn serving(delta: &Delta, version: Option<RecordCid>, served: StructureBytes) -> StructureBytes {
    let Some(version) = version else {
        return StructureBytes::new(0);
    };
    let standing = delta.changes.iter().rev().find_map(|change| {
        let produces =
            knot_cobs::Social::emission(&knot_cobs::decode_social(change.payload()).ok()?)
                .produces()?;
        (produces == version).then(|| change.record.bytes().map_or(0, <[u8]>::len) as u64)
    });
    StructureBytes::new(standing.unwrap_or(served.get()))
}

pub struct SocialGuard<'index> {
    projection: &'index SocialProjection,
    repo: RepoKey,
}

impl Drop for SocialGuard<'_> {
    fn drop(&mut self) {
        self.projection.release(self.repo);
    }
}

pub(crate) struct SocialProjection {
    repos: scc::HashMap<RepoKey, RepoSocial>,
    guards: scc::HashMap<RepoKey, usize>,
    locks: [Mutex<()>; REPO_LOCK_STRIPES],
    residency: SocialResidencyBytes,
    epoch: AtomicU64,
}

impl SocialProjection {
    pub(crate) fn new(residency: SocialResidencyBytes) -> Self {
        Self {
            repos: scc::HashMap::new(),
            guards: scc::HashMap::new(),
            locks: std::array::from_fn(|_| Mutex::new(())),
            residency,
            epoch: AtomicU64::new(0),
        }
    }

    fn repo_lock(&self, repo: RepoKey) -> &Mutex<()> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        repo.hash(&mut hasher);
        &self.locks[(hasher.finish() % REPO_LOCK_STRIPES as u64) as usize]
    }

    fn advance(&self) -> TouchStamp {
        TouchStamp::new(self.epoch.fetch_add(1, AtomicOrdering::Relaxed))
    }

    fn stamp(&self) -> TouchStamp {
        TouchStamp::new(self.epoch.load(AtomicOrdering::Relaxed))
    }

    pub(crate) fn is_folded(&self, interner: &Interner, repo: &RepoDid) -> bool {
        interner
            .repo(repo)
            .is_some_and(|repo| self.repos.contains_sync(&repo))
    }
    pub(crate) fn guard(&self, repo: RepoKey) -> SocialGuard<'_> {
        let _guard = self
            .guards
            .entry_sync(repo)
            .and_modify(|guards| *guards += 1)
            .or_insert(1);
        SocialGuard {
            projection: self,
            repo,
        }
    }

    fn release(&self, repo: RepoKey) {
        self.guards
            .update_sync(&repo, |_, guards| *guards = guards.saturating_sub(1));
        let _ = self.guards.remove_if_sync(&repo, |guards| *guards == 0);
    }

    pub(crate) fn drop_repo(&self, repo: RepoKey) {
        let lock = self.repo_lock(repo);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.repos.remove_sync(&repo);
    }

    pub(crate) fn ensure_repo(
        &self,
        interner: &Interner,
        store: &CobStore,
        repo: RepoKey,
    ) -> Result<bool, IndexError> {
        let lock = self.repo_lock(repo);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.repos.contains_sync(&repo) {
            return Ok(false);
        }
        self.project_and_publish(interner, store, repo)
            .map(|()| true)
    }

    pub(crate) fn refresh_repo(
        &self,
        interner: &Interner,
        store: &CobStore,
        repo: RepoKey,
    ) -> Result<(), IndexError> {
        let lock = self.repo_lock(repo);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.project_and_publish(interner, store, repo)
    }

    pub(crate) fn refresh_object(
        &self,
        interner: &Interner,
        store: &CobStore,
        repo: RepoKey,
        type_name: &TypeName,
        object: CobId,
    ) -> Result<(), IndexError> {
        let lock = self.repo_lock(repo);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !is_social(type_name) {
            return Ok(());
        }
        let from = self
            .repos
            .read_sync(&repo, |_, social| social.progress(object))
            .flatten();
        let projected =
            project_object(interner, store, type_name, object, from).inspect_err(|_| {
                self.repos.remove_sync(&repo);
            })?;
        let stored = self
            .repos
            .update_sync(&repo, |_, social| {
                social.install(object, projected);
                social.touch(self.advance());
            })
            .is_some();
        if stored {
            return Ok(());
        }
        self.project_and_publish(interner, store, repo)
    }

    fn project_and_publish(
        &self,
        interner: &Interner,
        store: &CobStore,
        repo: RepoKey,
    ) -> Result<(), IndexError> {
        let social = self.project_repo(interner, store).inspect_err(|_| {
            self.repos.remove_sync(&repo);
        })?;
        self.publish(repo, social);
        Ok(())
    }

    fn publish(&self, repo: RepoKey, social: RepoSocial) {
        self.evict_past_residency(repo, social.structure);
        match self.repos.entry_sync(repo) {
            scc::hash_map::Entry::Occupied(mut occupied) => *occupied.get_mut() = social,
            scc::hash_map::Entry::Vacant(vacant) => {
                vacant.insert_entry(social);
            }
        }
    }

    fn evict_past_residency(&self, keeping: RepoKey, arriving: StructureBytes) {
        let budget = self.residency.get();
        let mut resident: Vec<(TouchStamp, RepoKey, StructureBytes)> = Vec::new();
        let mut total = arriving.get();
        self.repos.iter_sync(|repo, social| {
            if *repo != keeping {
                let structure = social.structure;
                total = total.saturating_add(structure.get());
                resident.push((
                    TouchStamp::new(social.touched.load(AtomicOrdering::Relaxed)),
                    *repo,
                    structure,
                ));
            }
            true
        });
        if total <= budget {
            return;
        }
        resident.sort_unstable();
        let _ = resident
            .into_iter()
            .filter(|(_, repo, _)| !self.guards.contains_sync(repo))
            .try_fold(total, |total, (_, repo, bytes)| {
                self.repos.remove_sync(&repo);
                let left = total.saturating_sub(bytes.get());
                (left > budget)
                    .then_some(left)
                    .map_or(ControlFlow::Break(()), ControlFlow::Continue)
            });
    }

    fn project_repo(
        &self,
        interner: &Interner,
        store: &CobStore,
    ) -> Result<RepoSocial, IndexError> {
        let projected = store
            .cobs()?
            .into_iter()
            .filter(|(type_name, _)| is_social(type_name))
            .map(|(type_name, object)| {
                project_object(interner, store, &type_name, object, None)
                    .map(|projected| (object, projected))
            })
            .collect::<Result<Vec<_>, IndexError>>()?;
        Ok(projected.into_iter().fold(
            RepoSocial::new(self.advance()),
            |mut social, (object, projected)| {
                social.install(object, projected);
                social
            },
        ))
    }

    fn read<T>(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        read: impl FnOnce(&RepoSocial) -> T,
    ) -> Resolved<T> {
        let Some(repo) = interner.repo(repo) else {
            return Resolved::Warming;
        };
        match self.repos.read_sync(&repo, |_, social| {
            social.touch(self.stamp());
            read(social)
        }) {
            Some(value) => Resolved::Ready(value),
            None => Resolved::Warming,
        }
    }

    pub(crate) fn object_at(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        address: &RecordAddress,
    ) -> Resolved<Option<CobId>> {
        let slot = Slot::known(interner, address);
        self.read(interner, repo, |social| {
            slot.and_then(|slot| social.addressed.get(&slot).copied())
        })
    }

    pub(crate) fn labels_of(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        subject: &RecordAddress,
    ) -> Resolved<BTreeMap<knot_cobs::DefRef, Vec<knot_cobs::OperandValue>>> {
        let slot = Slot::known(interner, subject);
        self.read(interner, repo, |social| {
            slot.filter(|slot| social.live_at(slot))
                .map_or_else(BTreeMap::new, |slot| social.labels_of(interner, &slot))
        })
    }

    pub(crate) fn address_of(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        object: CobId,
    ) -> Resolved<Option<RecordAddress>> {
        self.read(interner, repo, |social| {
            social
                .serving(object)
                .map(|objected| objected.slot.address(interner))
        })
    }

    pub(crate) fn entries(
        &self,
        interner: &Interner,
        repo: &RepoDid,
    ) -> Resolved<Vec<SocialEntry>> {
        self.read(interner, repo, |social| {
            social
                .objects
                .iter()
                .map(|(object, objected)| SocialEntry {
                    address: objected.slot.address(interner),
                    object: *object,
                    state: social.state_of(*object, objected),
                })
                .collect()
        })
    }

    pub(crate) fn of_kind(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        collection: &RecordCollection,
    ) -> Resolved<Vec<CobId>> {
        let key = interner.collection(collection);
        self.read(interner, repo, |social| {
            key.and_then(|key| social.numbered.get(&key))
                .map(|numbered| social.listed(numbered))
                .unwrap_or_default()
        })
    }

    pub(crate) fn children_of(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        parent: &RecordAddress,
    ) -> Resolved<Vec<CobId>> {
        let slot = Slot::known(interner, parent);
        self.read(interner, repo, |social| {
            let Some(slot) = slot else {
                return Vec::new();
            };
            if !social.live_at(&slot) {
                return Vec::new();
            }
            social
                .children
                .get(&slot)
                .map(|kinds| social.listed(&kinds.values().flatten().copied().collect()))
                .unwrap_or_default()
        })
    }

    pub(crate) fn latest_child(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        parent: &RecordAddress,
        collection: &RecordCollection,
    ) -> Resolved<Option<RecordAddress>> {
        let slot = Slot::known(interner, parent);
        let kind = interner.collection(collection);
        self.read(interner, repo, |social| {
            let (Some(slot), Some(kind)) = (slot, kind) else {
                return None;
            };
            if !social.live_at(&slot) {
                return None;
            }
            social
                .children
                .get(&slot)?
                .get(&kind)?
                .iter()
                .rev()
                .filter_map(|ordered| social.serving(ordered.object()))
                .find(|objected| objected.version.is_some())
                .map(|objected| objected.slot.address(interner))
        })
    }

    pub(crate) fn reaction_of(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        subject: &RecordAddress,
        actor: &AccountDid,
        kind: knot_cobs::ReactionKind,
    ) -> Resolved<Option<CobId>> {
        let slot = Slot::known(interner, subject);
        let actor = interner.account(actor);
        self.read(interner, repo, |social| {
            let (Some(slot), Some(actor)) = (slot, actor) else {
                return None;
            };
            social.live_reaction(&slot, actor, kind)
        })
    }

    pub(crate) fn highest_number(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        collection: &RecordCollection,
    ) -> Resolved<Option<SubjectNumber>> {
        let key = interner.collection(collection);
        self.read(interner, repo, |social| {
            key.and_then(|key| social.numbered.get(&key))
                .and_then(|numbered| numbered.last().map(|Ordered(number, ..)| *number))
        })
    }

    pub(crate) fn structure(
        &self,
        interner: &Interner,
        repo: &RepoDid,
    ) -> Resolved<StructureBytes> {
        self.read(interner, repo, |social| social.structure)
    }

    pub(crate) fn serving_bytes(
        &self,
        interner: &Interner,
        repo: &RepoDid,
    ) -> Resolved<StructureBytes> {
        self.read(interner, repo, RepoSocial::serving_total)
    }

    pub(crate) fn serving_bytes_of(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        object: CobId,
    ) -> Resolved<Option<StructureBytes>> {
        self.read(interner, repo, |social| social.serving_of(object))
    }
}

static PROJECTED: LazyLock<[RecordCollection; 6]> = LazyLock::new(knot_cobs::social_collections);

fn is_social(type_name: &TypeName) -> bool {
    PROJECTED
        .iter()
        .any(|collection| collection.as_str() == type_name.as_str())
}

fn with_opened_root<T>(
    store: &CobStore,
    type_name: &TypeName,
    object: CobId,
    root: Option<&Change>,
    state: &knot_cobs::SocialState,
    place: impl FnOnce(&Change) -> Result<T, IndexError>,
) -> Result<Option<T>, IndexError> {
    if state.object().is_none() {
        return Ok(None);
    }
    let fetched = root
        .is_none()
        .then(|| store.changes_of(type_name, object, HistoryModel::Convergent, None))
        .transpose()?;
    root.or_else(|| fetched.as_ref().and_then(|fetched| fetched.changes.first()))
        .map(place)
        .transpose()
}

fn label_placement(
    store: &CobStore,
    type_name: &TypeName,
    object: CobId,
    root: Option<&Change>,
    state: &knot_cobs::SocialState,
) -> Result<Option<Labelings>, IndexError> {
    if type_name.as_str() != knot_cobs::LabelOpCob::collection().as_str() {
        return Ok(None);
    }
    with_opened_root(store, type_name, object, root, state, |root| {
        let decoded = knot_cobs::LabelOpChange::decode(root.payload()).map_err(|error| {
            IndexError::Decode {
                change: root.id,
                type_name: type_name.clone(),
                reason: error.to_string(),
            }
        })?;
        Ok(match decoded {
            knot_cobs::SocialChange::Open { body, .. } => body.operands.into(),
            knot_cobs::SocialChange::Edit { .. } | knot_cobs::SocialChange::Erase { .. } => {
                Box::default()
            }
        })
    })
}

fn project_object(
    interner: &Interner,
    store: &CobStore,
    type_name: &TypeName,
    object: CobId,
    from: Option<Progress>,
) -> Result<Projected, IndexError> {
    match from.and_then(|progress| replay_from(interner, store, type_name, object, progress)) {
        Some(projected) => Ok(projected),
        None => rebuild_whole(interner, store, type_name, object),
    }
}

fn replay_from(
    interner: &Interner,
    store: &CobStore,
    type_name: &TypeName,
    object: CobId,
    progress: Progress,
) -> Option<Projected> {
    let (state, _) = knot_cobs::social_state(store, type_name, object).ok()??;
    let delta = store
        .changes_of(
            type_name,
            object,
            HistoryModel::Convergent,
            Some(progress.through),
        )
        .ok()?;
    Some(Projected::of(
        progress.bytes,
        serving(
            &delta,
            state.object().and_then(|object| object.version()),
            progress.serving,
        ),
        &delta,
        objected(
            interner,
            &state,
            reaction_placement(interner, store, type_name, object, None, &state).ok()?,
            label_placement(store, type_name, object, None, &state).ok()?,
        ),
    ))
}

fn rebuild_whole(
    interner: &Interner,
    store: &CobStore,
    type_name: &TypeName,
    object: CobId,
) -> Result<Projected, IndexError> {
    let delta = store.changes_of(type_name, object, HistoryModel::Convergent, None)?;
    let (state, served) = delta.changes.iter().try_fold(
        (knot_cobs::SocialState::Unopened, StructureBytes::new(0)),
        |(state, served), change| {
            knot_cobs::decode_social(change.payload())
                .map(|decoded| {
                    let before = state.object().map(|object| object.version());
                    let folded = state.fold(&decoded);
                    let accepted = folded
                        .object()
                        .map(|object| object.version())
                        .is_some_and(|version| Some(version) != before);
                    let served = if accepted {
                        StructureBytes::new(change.record.bytes().map_or(0, <[u8]>::len) as u64)
                    } else {
                        served
                    };
                    (folded, served)
                })
                .map_err(|error| IndexError::Decode {
                    change: change.id,
                    type_name: type_name.clone(),
                    reason: error.to_string(),
                })
        },
    )?;
    Ok(Projected::of(
        StructureBytes::new(0),
        served,
        &delta,
        objected(
            interner,
            &state,
            reaction_placement(
                interner,
                store,
                type_name,
                object,
                delta.changes.first(),
                &state,
            )?,
            label_placement(store, type_name, object, delta.changes.first(), &state)?,
        ),
    ))
}

fn reaction_placement(
    interner: &Interner,
    store: &CobStore,
    type_name: &TypeName,
    object: CobId,
    root: Option<&Change>,
    state: &knot_cobs::SocialState,
) -> Result<Option<ReactionPlacement>, IndexError> {
    if type_name.as_str() != knot_cobs::ReactionCob::collection().as_str() {
        return Ok(None);
    }
    with_opened_root(store, type_name, object, root, state, |root| {
        let decoded = knot_cobs::ReactionChange::decode(root.payload()).map_err(|error| {
            IndexError::Decode {
                change: root.id,
                type_name: type_name.clone(),
                reason: error.to_string(),
            }
        })?;
        Ok(match decoded {
            knot_cobs::SocialChange::Open { body, .. } => {
                state.object().map(|live| ReactionPlacement {
                    actor: interner.intern_account(live.author()),
                    kind: body.kind,
                })
            }
            knot_cobs::SocialChange::Edit { .. } | knot_cobs::SocialChange::Erase { .. } => None,
        })
    })
    .map(Option::flatten)
}

fn objected(
    interner: &Interner,
    state: &knot_cobs::SocialState,
    reacted: Option<ReactionPlacement>,
    labeled: Option<Labelings>,
) -> Option<Objected> {
    state.object().map(|object| Objected {
        slot: Slot::of(interner, object.address()),
        number: object.number(),
        parent: object.parent().map(|parent| Slot::of(interner, parent)),
        reacted,
        labeled,
        created_at: object.created_at(),
        version: object.version(),
    })
}

pub(crate) fn next_number(highest: Option<SubjectNumber>) -> Option<SubjectNumber> {
    highest.map_or(Some(SubjectNumber::FIRST), SubjectNumber::after)
}
