use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

use knot_cob::{ChangePayload, CobId, CobStore, HistoryModel};
use knot_resource::StructureBytes;
use knot_types::{
    AccountDid, RecordAddress, RecordCid, RecordCollection, RepoDid, SubjectNumber, TypeName,
    UnixSeconds,
};

use crate::coverage::Resolved;
use crate::error::IndexError;
use crate::intern::{AccountKey, CollectionKey, Interner, RecordKey, RepoKey};

const REPO_LOCK_STRIPES: usize = 256;

knot_types::scalar_newtype! {
    pub struct SocialResidency(usize);
}

impl SocialResidency {
    pub const DEFAULT: Self = Self::new(4_096);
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
            rkey: interner.intern_record_rkey(address.rkey()),
        }
    }

    fn known(interner: &Interner, address: &RecordAddress) -> Option<Self> {
        Some(Self {
            collection: interner.collection(address.collection())?,
            rkey: interner.record_rkey(address.rkey())?,
        })
    }

    fn address(self, interner: &Interner) -> RecordAddress {
        RecordAddress::new(
            interner.resolve_collection(self.collection),
            interner.resolve_record_rkey(self.rkey),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Objected {
    slot: Slot,
    author: AccountKey,
    number: SubjectNumber,
    parent: Option<Slot>,
    created_at: UnixSeconds,
    version: Option<RecordCid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Ordered(UnixSeconds, CobId);

#[derive(Debug)]
struct RepoSocial {
    folded_at: u64,
    charged: BTreeMap<CobId, StructureBytes>,
    objects: BTreeMap<CobId, Objected>,
    claiming: BTreeMap<Slot, BTreeSet<Ordered>>,
    addressed: BTreeMap<Slot, CobId>,
    contested: BTreeSet<CobId>,
    of_kind: BTreeMap<CollectionKey, BTreeSet<Ordered>>,
    children: BTreeMap<Slot, BTreeSet<Ordered>>,
    numbered: BTreeMap<CollectionKey, BTreeSet<(SubjectNumber, CobId)>>,
    structure: StructureBytes,
}

impl RepoSocial {
    fn new(folded_at: u64) -> Self {
        Self {
            folded_at,
            charged: BTreeMap::new(),
            objects: BTreeMap::new(),
            claiming: BTreeMap::new(),
            addressed: BTreeMap::new(),
            contested: BTreeSet::new(),
            of_kind: BTreeMap::new(),
            children: BTreeMap::new(),
            numbered: BTreeMap::new(),
            structure: StructureBytes::new(0),
        }
    }

    fn install(&mut self, object: CobId, folded: Folded) {
        let left = self.retract(object);
        self.charged.insert(object, folded.bytes);
        self.structure =
            StructureBytes::new(self.structure.get().saturating_add(folded.bytes.get()));
        let arrived = folded.objected.map(|objected| {
            self.claiming
                .entry(objected.slot)
                .or_default()
                .insert(Ordered(objected.created_at, object));
            self.objects.insert(object, objected);
            objected.slot
        });
        left.into_iter()
            .chain(arrived.filter(|slot| Some(*slot) != left))
            .for_each(|slot| self.settle(slot));
    }

    fn retract(&mut self, object: CobId) -> Option<Slot> {
        let charged = self.charged.remove(&object).map_or(0, StructureBytes::get);
        self.structure = StructureBytes::new(self.structure.get().saturating_sub(charged));
        self.contested.remove(&object);
        self.objects.remove(&object).map(|objected| {
            self.unlist(object, &objected);
            Self::without(
                &mut self.claiming,
                &objected.slot,
                &Ordered(objected.created_at, object),
            );
            objected.slot
        })
    }

    fn settle(&mut self, slot: Slot) {
        let Some(Ordered(_, winner)) = self
            .claiming
            .get(&slot)
            .and_then(|claiming| claiming.first().copied())
        else {
            self.addressed.remove(&slot);
            return;
        };
        self.addressed.insert(slot, winner);
        let claimants: Vec<CobId> = self
            .claiming
            .get(&slot)
            .into_iter()
            .flatten()
            .map(|Ordered(_, claimant)| *claimant)
            .collect();
        claimants.into_iter().for_each(|claimant| {
            if claimant == winner {
                self.contested.remove(&claimant);
            } else if self.contested.insert(claimant) {
                tracing::warn!(
                    object = %claimant,
                    "when two collaborative objects claim one record address, \
                        later one doesn't answer address lookups"
                );
            }
            self.relist(claimant);
        });
    }

    fn relist(&mut self, object: CobId) {
        let Some(objected) = self.objects.get(&object).copied() else {
            return;
        };
        self.unlist(object, &objected);
        if !self.contested.contains(&object) {
            self.list(object, &objected);
        }
    }

    fn list(&mut self, object: CobId, objected: &Objected) {
        let ordered = Ordered(objected.created_at, object);
        self.of_kind
            .entry(objected.slot.collection)
            .or_default()
            .insert(ordered);
        self.numbered
            .entry(objected.slot.collection)
            .or_default()
            .insert((objected.number, object));
        objected.parent.iter().for_each(|parent| {
            self.children.entry(*parent).or_default().insert(ordered);
        });
    }

    fn unlist(&mut self, object: CobId, objected: &Objected) {
        let ordered = Ordered(objected.created_at, object);
        Self::without(&mut self.of_kind, &objected.slot.collection, &ordered);
        Self::without(
            &mut self.numbered,
            &objected.slot.collection,
            &(objected.number, object),
        );
        objected
            .parent
            .iter()
            .for_each(|parent| Self::without(&mut self.children, parent, &ordered));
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

    fn serving(&self, object: CobId) -> Option<&Objected> {
        self.objects
            .get(&object)
            .filter(|_| !self.contested.contains(&object))
    }
}

struct Folded {
    bytes: StructureBytes,
    objected: Option<Objected>,
}

pub(crate) struct SocialProjection {
    repos: scc::HashMap<RepoKey, RepoSocial>,
    locks: [Mutex<()>; REPO_LOCK_STRIPES],
    residency: SocialResidency,
    folds: AtomicU64,
}

impl SocialProjection {
    pub(crate) fn new(residency: SocialResidency) -> Self {
        Self {
            repos: scc::HashMap::new(),
            locks: std::array::from_fn(|_| Mutex::new(())),
            residency,
            folds: AtomicU64::new(0),
        }
    }

    fn repo_lock(&self, repo: RepoKey) -> &Mutex<()> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        repo.hash(&mut hasher);
        &self.locks[(hasher.finish() % REPO_LOCK_STRIPES as u64) as usize]
    }

    fn next_fold(&self) -> u64 {
        self.folds.fetch_add(1, AtomicOrdering::Relaxed)
    }

    pub(crate) fn is_folded(&self, interner: &Interner, repo: &RepoDid) -> bool {
        interner
            .repo(repo)
            .is_some_and(|repo| self.repos.contains_sync(&repo))
    }

    pub(crate) fn drop_repo(&self, repo: RepoKey) {
        let lock = self.repo_lock(repo);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.repos.remove_sync(&repo);
    }

    pub(crate) fn refresh_repo(
        &self,
        interner: &Interner,
        store: &CobStore,
        repo: RepoKey,
    ) -> Result<(), IndexError> {
        let lock = self.repo_lock(repo);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let social = self.fold_repo(interner, store).inspect_err(|_| {
            self.repos.remove_sync(&repo);
        })?;
        self.publish(repo, social);
        Ok(())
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
        let folded = fold_object(interner, store, type_name, object)?;
        let stored = self
            .repos
            .update_sync(&repo, |_, social| social.install(object, folded))
            .is_some();
        if stored {
            return Ok(());
        }
        let social = self.fold_repo(interner, store)?;
        self.publish(repo, social);
        Ok(())
    }

    fn publish(&self, repo: RepoKey, social: RepoSocial) {
        self.evict_past_residency(repo);
        match self.repos.entry_sync(repo) {
            scc::hash_map::Entry::Occupied(mut occupied) => *occupied.get_mut() = social,
            scc::hash_map::Entry::Vacant(vacant) => {
                vacant.insert_entry(social);
            }
        }
    }

    fn evict_past_residency(&self, keeping: RepoKey) {
        if self.repos.len() < self.residency.get() || self.repos.contains_sync(&keeping) {
            return;
        }
        let mut coldest: Option<(u64, RepoKey)> = None;
        self.repos.iter_sync(|repo, social| {
            if coldest.is_none_or(|(at, _)| social.folded_at < at) {
                coldest = Some((social.folded_at, *repo));
            }
            true
        });
        coldest.into_iter().for_each(|(_, repo)| {
            self.repos.remove_sync(&repo);
        });
    }

    fn fold_repo(&self, interner: &Interner, store: &CobStore) -> Result<RepoSocial, IndexError> {
        let folded = store
            .cobs()?
            .into_iter()
            .filter(|(type_name, _)| is_social(type_name))
            .map(|(type_name, object)| {
                fold_object(interner, store, &type_name, object).map(|folded| (object, folded))
            })
            .collect::<Result<Vec<_>, IndexError>>()?;
        Ok(folded.into_iter().fold(
            RepoSocial::new(self.next_fold()),
            |mut social, (object, folded)| {
                social.install(object, folded);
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
        match self.repos.read_sync(&repo, |_, social| read(social)) {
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

    pub(crate) fn of_kind(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        collection: &RecordCollection,
    ) -> Resolved<Vec<CobId>> {
        let key = interner.collection(collection);
        self.read(interner, repo, |social| {
            key.and_then(|key| social.of_kind.get(&key))
                .map(|ordered| ordered.iter().map(|Ordered(_, object)| *object).collect())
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
            slot.and_then(|slot| social.children.get(&slot))
                .map(|ordered| ordered.iter().map(|Ordered(_, object)| *object).collect())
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
            social
                .children
                .get(&slot)?
                .iter()
                .rev()
                .filter_map(|Ordered(_, object)| social.objects.get(object))
                .find(|objected| objected.slot.collection == kind && objected.version.is_some())
                .map(|objected| objected.slot.address(interner))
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
                .and_then(|numbers| numbers.last().map(|(number, _)| *number))
        })
    }

    pub(crate) fn author_of(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        object: CobId,
    ) -> Resolved<Option<AccountDid>> {
        self.read(interner, repo, |social| {
            social
                .objects
                .get(&object)
                .map(|objected| interner.resolve_account(objected.author))
        })
    }

    pub(crate) fn version_of(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        object: CobId,
    ) -> Resolved<Option<RecordCid>> {
        self.read(interner, repo, |social| {
            social
                .objects
                .get(&object)
                .and_then(|objected| objected.version)
        })
    }

    pub(crate) fn structure(
        &self,
        interner: &Interner,
        repo: &RepoDid,
    ) -> Resolved<StructureBytes> {
        self.read(interner, repo, |social| social.structure)
    }
}

fn is_social(type_name: &TypeName) -> bool {
    *type_name != knot_cobs::CollaboratorsChange::type_name()
}

fn fold_object(
    interner: &Interner,
    store: &CobStore,
    type_name: &TypeName,
    object: CobId,
) -> Result<Folded, IndexError> {
    let delta = store.changes_of(type_name, object, HistoryModel::Convergent, None)?;
    let bytes = StructureBytes::new(delta.changes.iter().fold(0u64, |total, change| {
        let bytes_of = change.payload().len() + change.record.bytes().map_or(0, <[u8]>::len);
        total.saturating_add(bytes_of as u64)
    }));
    let state =
        delta
            .changes
            .iter()
            .try_fold(knot_cobs::SocialState::Unopened, |state, change| {
                knot_cobs::decode_social(change.payload())
                    .map(|wire| state.fold(&wire))
                    .map_err(|error| IndexError::Decode {
                        change: change.id,
                        type_name: type_name.clone(),
                        reason: error.to_string(),
                    })
            })?;
    Ok(Folded {
        bytes,
        objected: state.object().map(|object| Objected {
            slot: Slot::of(interner, object.address()),
            author: interner.intern_account(object.author()),
            number: object.number(),
            parent: object.parent().map(|parent| Slot::of(interner, parent)),
            created_at: object.created_at(),
            version: object.version(),
        }),
    })
}

pub(crate) fn next_number(highest: Option<SubjectNumber>) -> Option<SubjectNumber> {
    highest.map_or(Some(SubjectNumber::FIRST), SubjectNumber::after)
}
