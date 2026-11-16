use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use knot_cob::{Change, ChangePayload, Checkpoint, CobStore, Evaluate};
use knot_cobs::{
    CollaboratorsChange, CollaboratorsCob, Effect, Entry, Grant, GrantChange, GrantList,
};
use knot_types::{AccountDid, ChangeId, CobId, OfferedKey, RepoDid, UnixSeconds};

use crate::coverage::{Coverage, CoverageCell, Resolved};
use crate::error::IndexError;
use crate::intern::{AccountKey, Interner, RepoKey};
use crate::{
    GrantGeneration, KeyBudget, KeyLease, KeyRecord, KeyReprieve, KeyReprieved, SweepInterval,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicRepo(RepoDid);

impl PublicRepo {
    pub(crate) fn new(repo: RepoDid) -> Self {
        Self(repo)
    }

    pub fn repo(&self) -> &RepoDid {
        &self.0
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn assumed(repo: RepoDid) -> Self {
        Self(repo)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Provenance {
    added_by: AccountKey,
    created_at: UnixSeconds,
}

impl Provenance {
    fn admitted(interner: &Interner, grant: &Grant) -> Self {
        Self {
            added_by: interner.intern_account(&grant.added_by),
            created_at: grant.created_at,
        }
    }

    fn seeded(interner: &Interner, entry: &Entry) -> Self {
        Self {
            added_by: interner.intern_account(&entry.added_by),
            created_at: entry.created_at,
        }
    }

    fn entry(self, interner: &Interner) -> Entry {
        Entry {
            added_by: interner.resolve_account(self.added_by),
            created_at: self.created_at,
        }
    }
}

fn decode_change<P: ChangePayload>(change: &Change) -> Result<P, IndexError> {
    if change.type_name != P::type_name() {
        return Err(IndexError::UnexpectedType {
            change: change.id,
            expected: P::type_name(),
            found: change.type_name.clone(),
        });
    }
    P::decode(change.payload()).map_err(|error| IndexError::Decode {
        change: change.id,
        type_name: P::type_name(),
        reason: error.to_string(),
    })
}

fn decode_delta<P: ChangePayload>(changes: &[Change]) -> Result<Vec<P>, IndexError> {
    changes.iter().map(decode_change::<P>).collect()
}

fn group_by<K: Ord, T>(items: Vec<T>, key: impl Fn(&T) -> K) -> BTreeMap<K, Vec<T>> {
    items.into_iter().fold(BTreeMap::new(), |mut acc, item| {
        acc.entry(key(&item)).or_default().push(item);
        acc
    })
}

pub(crate) struct GrantSetProjection<Cob>
where
    Cob: Evaluate,
    Cob::Change: ChangePayload + GrantChange,
{
    membership: scc::HashMap<AccountKey, Provenance>,
    coverage: CoverageCell,
    tip: Mutex<Option<ChangeId>>,
    _cob: PhantomData<fn() -> Cob>,
}

impl<Cob> GrantSetProjection<Cob>
where
    Cob: Evaluate,
    Cob::Change: ChangePayload + GrantChange,
{
    pub(crate) fn new() -> Self {
        Self {
            membership: scc::HashMap::new(),
            coverage: CoverageCell::new(Coverage::Warming),
            tip: Mutex::new(None),
            _cob: PhantomData,
        }
    }

    pub(crate) fn coverage(&self) -> Coverage {
        self.coverage.get()
    }

    pub(crate) fn reset(&self) {
        let mut tip = self
            .tip
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.membership.clear_sync();
        *tip = None;
        self.coverage.set(Coverage::Ready);
    }

    pub(crate) fn holds(&self, interner: &Interner, did: &AccountDid) -> Resolved<bool> {
        match self.coverage.get() {
            Coverage::Warming => Resolved::Warming,
            Coverage::Ready => Resolved::Ready(
                interner
                    .account(did)
                    .is_some_and(|key| self.membership.contains_sync(&key)),
            ),
        }
    }

    fn rows<T>(
        &self,
        interner: &Interner,
        row: impl Fn(AccountDid, Provenance) -> T,
    ) -> Resolved<Vec<T>> {
        match self.coverage.get() {
            Coverage::Warming => Resolved::Warming,
            Coverage::Ready => {
                let mut out = BTreeMap::new();
                self.membership.iter_sync(|&subject, slot| {
                    let did = interner.resolve_account(subject);
                    out.insert(did.clone(), row(did, *slot));
                    true
                });
                Resolved::Ready(out.into_values().collect())
            }
        }
    }

    pub(crate) fn entries(&self, interner: &Interner) -> Resolved<Vec<(AccountDid, Entry)>> {
        self.rows(interner, |did, slot| (did, slot.entry(interner)))
    }

    pub(crate) fn subjects(&self, interner: &Interner) -> Resolved<Vec<AccountDid>> {
        self.rows(interner, |did, _| did)
    }

    pub(crate) fn refresh(
        &self,
        interner: &Interner,
        store: &CobStore,
        object: CobId,
    ) -> Result<(), IndexError>
    where
        Cob: Checkpoint + Evaluate<State = GrantList>,
    {
        let mut tip = self
            .tip
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match *tip {
            None => {
                let (list, seeded) = store
                    .materialize::<Cob>(object)
                    .inspect_err(|_| self.coverage.set(Coverage::Warming))?;
                self.seed(interner, &list);
                *tip = Some(seeded);
            }
            Some(prev) => {
                let delta = store
                    .changes_since::<Cob>(object, Some(prev))
                    .inspect_err(|_| self.coverage.set(Coverage::Warming))?;
                let decoded = decode_delta::<Cob::Change>(&delta.changes)
                    .inspect_err(|_| self.coverage.set(Coverage::Warming))?;
                self.apply_delta(interner, decoded);
                *tip = Some(delta.tip);
            }
        }
        self.coverage.set(Coverage::Ready);
        Ok(())
    }

    fn seed(&self, interner: &Interner, list: &GrantList) {
        self.membership.clear_sync();
        list.entries().for_each(|(subject, entry)| {
            let _ = self.membership.insert_sync(
                interner.intern_account(subject),
                Provenance::seeded(interner, entry),
            );
        });
    }

    fn apply_delta(&self, interner: &Interner, changes: Vec<Cob::Change>) {
        group_by(changes, |change| change.subject().clone())
            .into_iter()
            .for_each(|(did, ops)| {
                let current = interner
                    .account(&did)
                    .and_then(|key| self.membership.read_sync(&key, |_, slot| *slot));
                let net = ops
                    .iter()
                    .fold(current, |slot, change| match change.effect() {
                        Effect::Admit(grant) => {
                            slot.or_else(|| Some(Provenance::admitted(interner, grant)))
                        }
                        Effect::Noop(_) => slot,
                        Effect::Revoke(_) => None,
                    });
                match net {
                    Some(slot) => {
                        *self
                            .membership
                            .entry_sync(interner.intern_account(&did))
                            .or_insert(slot)
                            .get_mut() = slot;
                    }
                    None => {
                        if let Some(key) = interner.account(&did) {
                            let _ = self.membership.remove_sync(&key);
                        }
                    }
                }
            });
    }
}

struct RepoGrantList {
    tip: Option<ChangeId>,
    entries: BTreeMap<AccountKey, Provenance>,
}

const REPO_LOCK_STRIPES: usize = 256;

pub(crate) struct CollaboratorsProjection {
    grant_lists: scc::HashMap<RepoKey, RepoGrantList>,
    locks: [Mutex<()>; REPO_LOCK_STRIPES],
}

impl CollaboratorsProjection {
    pub(crate) fn new() -> Self {
        Self {
            grant_lists: scc::HashMap::new(),
            locks: std::array::from_fn(|_| Mutex::new(())),
        }
    }

    fn repo_lock(&self, repo: RepoKey) -> &Mutex<()> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        repo.hash(&mut hasher);
        &self.locks[(hasher.finish() % REPO_LOCK_STRIPES as u64) as usize]
    }

    pub(crate) fn coverage(&self) -> Coverage {
        Coverage::Ready
    }

    pub(crate) fn is_materialized(&self, interner: &Interner, repo: &RepoDid) -> bool {
        interner
            .repo(repo)
            .is_some_and(|repo| self.grant_lists.contains_sync(&repo))
    }

    pub(crate) fn holds(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        did: &AccountDid,
    ) -> Resolved<bool> {
        let Some(repo) = interner.repo(repo) else {
            return Resolved::Warming;
        };
        match self.grant_lists.read_sync(&repo, |_, list| {
            interner
                .account(did)
                .is_some_and(|account| list.entries.contains_key(&account))
        }) {
            Some(value) => Resolved::Ready(value),
            None => Resolved::Warming,
        }
    }

    fn rows<T>(
        &self,
        interner: &Interner,
        repo: &RepoDid,
        row: impl Fn(AccountDid, Provenance) -> T,
    ) -> Resolved<Vec<T>> {
        let Some(repo) = interner.repo(repo) else {
            return Resolved::Warming;
        };
        match self.grant_lists.read_sync(&repo, |_, list| {
            list.entries
                .iter()
                .map(|(&subject, slot)| {
                    let did = interner.resolve_account(subject);
                    (did.clone(), row(did, *slot))
                })
                .collect::<BTreeMap<_, _>>()
                .into_values()
                .collect()
        }) {
            Some(rows) => Resolved::Ready(rows),
            None => Resolved::Warming,
        }
    }

    pub(crate) fn entries(
        &self,
        interner: &Interner,
        repo: &RepoDid,
    ) -> Resolved<Vec<(AccountDid, Entry)>> {
        self.rows(interner, repo, |did, slot| (did, slot.entry(interner)))
    }

    pub(crate) fn subjects(
        &self,
        interner: &Interner,
        repo: &RepoDid,
    ) -> Resolved<Vec<AccountDid>> {
        self.rows(interner, repo, |did, _| did)
    }

    // the roster read sits under the lock, so an older read can't replace a newer one
    // hosted is checked under the lock too, so a refresh after an evacuation installs nothing
    pub(crate) fn refresh_repo(
        &self,
        interner: &Interner,
        store: &CobStore,
        repo: RepoKey,
        hosted: impl FnOnce() -> bool,
    ) -> Result<(), IndexError> {
        let lock = self.repo_lock(repo);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !hosted() {
            return Ok(());
        }
        match crate::Index::sole_cob::<CollaboratorsCob>(store)? {
            None => {
                self.install(
                    repo,
                    RepoGrantList {
                        tip: None,
                        entries: BTreeMap::new(),
                    },
                );
                Ok(())
            }
            Some(object) => self
                .materialize_repo(interner, store, repo, object)
                .inspect_err(|_| self.purge_repo(repo)),
        }
    }

    fn materialize_repo(
        &self,
        interner: &Interner,
        store: &CobStore,
        repo: RepoKey,
        object: CobId,
    ) -> Result<(), IndexError> {
        let prev = self
            .grant_lists
            .read_sync(&repo, |_, list| list.tip)
            .flatten();
        match prev {
            None => {
                let (list, tip) = store.materialize::<CollaboratorsCob>(object)?;
                let entries = list
                    .entries()
                    .map(|(subject, entry)| {
                        (
                            interner.intern_account(subject),
                            Provenance::seeded(interner, entry),
                        )
                    })
                    .collect();
                self.install(
                    repo,
                    RepoGrantList {
                        tip: Some(tip),
                        entries,
                    },
                );
            }
            Some(prev) => {
                let delta = store.changes_since::<CollaboratorsCob>(object, Some(prev))?;
                let decoded = decode_delta::<CollaboratorsChange>(&delta.changes)?;
                let mut occupied =
                    self.grant_lists
                        .entry_sync(repo)
                        .or_insert_with(|| RepoGrantList {
                            tip: None,
                            entries: BTreeMap::new(),
                        });
                let list = occupied.get_mut();
                list.entries = decoded
                    .into_iter()
                    .fold(std::mem::take(&mut list.entries), |entries, change| {
                        apply(interner, entries, change)
                    });
                list.tip = Some(delta.tip);
            }
        }
        Ok(())
    }

    pub(crate) fn drop_repo(&self, repo: RepoKey) {
        let lock = self.repo_lock(repo);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.purge_repo(repo);
    }

    fn purge_repo(&self, repo: RepoKey) {
        let _ = self.grant_lists.remove_sync(&repo);
    }

    fn install(&self, repo: RepoKey, list: RepoGrantList) {
        match self.grant_lists.entry_sync(repo) {
            scc::hash_map::Entry::Occupied(mut occupied) => {
                let _ = occupied.insert(list);
            }
            scc::hash_map::Entry::Vacant(vacant) => {
                vacant.insert_entry(list);
            }
        }
    }
}

fn apply(
    interner: &Interner,
    mut entries: BTreeMap<AccountKey, Provenance>,
    change: CollaboratorsChange,
) -> BTreeMap<AccountKey, Provenance> {
    match change.effect() {
        Effect::Admit(grant) => {
            entries
                .entry(interner.intern_account(&grant.subject))
                .or_insert_with(|| Provenance::admitted(interner, grant));
        }
        Effect::Noop(_) => {}
        Effect::Revoke(subject) => {
            if let Some(key) = interner.account(subject) {
                entries.remove(&key);
            }
        }
    }
    entries
}

enum Reading {
    Published(Vec<Arc<OfferedKey>>),
    Unheld,
    Unread,
}

impl Reading {
    fn keys(&self) -> &[Arc<OfferedKey>] {
        match self {
            Reading::Published(keys) => keys,
            Reading::Unheld | Reading::Unread => &[],
        }
    }

    fn is_published(&self) -> bool {
        matches!(self, Reading::Published(_))
    }
}

struct Held {
    reading: Reading,
    lease: KeyLease,
}

const PER_KEY_OVERHEAD: usize = 192;

const PER_ACCOUNT_OVERHEAD: usize = 128;

impl Held {
    fn bytes(&self) -> usize {
        PER_ACCOUNT_OVERHEAD
            + self
                .reading
                .keys()
                .iter()
                .map(|key| key.as_bytes().len() + PER_KEY_OVERHEAD)
                .sum::<usize>()
    }

    fn answers(&self, now: UnixSeconds) -> bool {
        self.reading.is_published() && self.lease.is_live(now)
    }

    fn settled(&self, now: UnixSeconds) -> bool {
        !matches!(self.reading, Reading::Unread) && self.lease.is_live(now)
    }

    fn renewal_due(&self, now: UnixSeconds) -> bool {
        match self.reading {
            Reading::Published(_) => self.lease.renewal_due(now),
            Reading::Unheld | Reading::Unread => !self.lease.is_live(now),
        }
    }

    fn publishes(&self, key: &OfferedKey, now: UnixSeconds) -> bool {
        self.answers(now)
            && self
                .reading
                .keys()
                .iter()
                .any(|published| published.as_ref() == key)
    }

    fn is_unheld(&self) -> bool {
        matches!(self.reading, Reading::Unheld)
    }
}

#[derive(Default)]
struct Publishers(Vec<AccountKey>);

impl Publishers {
    fn add(&mut self, account: AccountKey) {
        if let Err(at) = self.0.binary_search(&account) {
            self.0.insert(at, account);
        }
    }

    fn remove(&mut self, account: AccountKey) -> bool {
        if let Ok(at) = self.0.binary_search(&account) {
            self.0.remove(at);
        }
        self.0.is_empty()
    }

    fn to_vec(&self) -> Vec<AccountKey> {
        self.0.clone()
    }
}

const NEVER: u64 = u64::MAX;

pub(crate) struct KeyProjection {
    owners: scc::HashMap<Arc<OfferedKey>, Publishers>,
    held: scc::HashMap<AccountKey, Held>,
    budget: KeyBudget,
    tracked_bytes: AtomicUsize,
    unheld: AtomicUsize,
    suspect: AtomicBool,
    swept_at: AtomicI64,
    ready_at: AtomicU64,
}

impl KeyProjection {
    pub(crate) fn new(budget: KeyBudget) -> Self {
        Self {
            owners: scc::HashMap::new(),
            held: scc::HashMap::new(),
            budget,
            tracked_bytes: AtomicUsize::new(0),
            unheld: AtomicUsize::new(0),
            suspect: AtomicBool::new(false),
            swept_at: AtomicI64::new(i64::MIN),
            ready_at: AtomicU64::new(NEVER),
        }
    }

    pub(crate) fn coverage(&self, generation: GrantGeneration) -> Coverage {
        match self.ready_at.load(Ordering::Acquire) == generation.get() {
            true => Coverage::Ready,
            false => Coverage::Warming,
        }
    }

    pub(crate) fn suspect_now(&self) {
        self.suspect.store(true, Ordering::Release);
    }

    pub(crate) fn take_suspicion(&self, now: UnixSeconds, interval: SweepInterval) -> bool {
        let due_at = |swept: i64| swept.saturating_add(crate::whole_secs(interval.get()));
        match self.suspect.load(Ordering::Acquire) {
            false => false,
            true => {
                self.swept_at
                    .try_update(Ordering::AcqRel, Ordering::Acquire, |swept| {
                        (now.get() >= due_at(swept)).then_some(now.get())
                    })
                    .is_ok()
                    && self.suspect.swap(false, Ordering::AcqRel)
            }
        }
    }

    pub(crate) fn mark_ready(&self, generation: GrantGeneration) {
        self.ready_at.store(generation.get(), Ordering::Release);
    }

    pub(crate) fn mark_warming(&self) {
        self.ready_at.store(NEVER, Ordering::Release);
    }

    pub(crate) fn owner(
        &self,
        interner: &Interner,
        key: &OfferedKey,
        now: UnixSeconds,
    ) -> Resolved<Option<AccountDid>> {
        let publishers = self
            .owners
            .read_sync(key, |_, publishers| publishers.to_vec())
            .unwrap_or_default();
        Resolved::Ready(
            publishers
                .into_iter()
                .find(|account| {
                    self.held_by(*account, |held| held.publishes(key, now)) == Some(true)
                })
                .map(|account| interner.resolve_account(account)),
        )
    }

    pub(crate) fn any_unheld(&self) -> bool {
        self.unheld.load(Ordering::Acquire) > 0
    }

    fn track_unheld(&self, lost: bool, gained: bool) {
        match (lost, gained) {
            (false, true) => {
                self.unheld.fetch_add(1, Ordering::AcqRel);
            }
            (true, false) => {
                self.unheld.fetch_sub(1, Ordering::AcqRel);
            }
            (true, true) | (false, false) => {}
        }
    }

    pub(crate) fn record(
        &self,
        interner: &Interner,
        did: &AccountDid,
        keys: Vec<OfferedKey>,
        lease: KeyLease,
    ) -> KeyRecord {
        let account = interner.intern_account(did);
        let incoming = Held {
            reading: Reading::Published(keys.into_iter().map(Arc::new).collect()),
            lease,
        };
        let entry = self.held.entry_sync(account);
        let held = match &entry {
            scc::hash_map::Entry::Occupied(slot) => slot.get().bytes(),
            scc::hash_map::Entry::Vacant(_) => 0,
        };
        if self.reserve_bytes(incoming.bytes() as isize - held as isize) {
            self.settle(entry, account, incoming);
            return KeyRecord::Stored;
        }
        let unheld = Held {
            reading: Reading::Unheld,
            lease,
        };
        if !self.reserve_bytes(unheld.bytes() as isize - held as isize) {
            return KeyRecord::Saturated;
        }
        self.settle(entry, account, unheld);
        KeyRecord::Unheld
    }

    fn settle(
        &self,
        entry: scc::hash_map::Entry<'_, AccountKey, Held>,
        account: AccountKey,
        incoming: Held,
    ) {
        let published: HashSet<Arc<OfferedKey>> = incoming.reading.keys().iter().cloned().collect();
        let gained = incoming.is_unheld();
        match entry {
            scc::hash_map::Entry::Occupied(mut slot) => {
                let replaced = slot.insert(incoming);
                self.track_unheld(replaced.is_unheld(), gained);
                self.rewire(account, &published, replaced.reading.keys());
            }
            scc::hash_map::Entry::Vacant(slot) => {
                let _locked = slot.insert_entry(incoming);
                self.track_unheld(false, gained);
                self.rewire(account, &published, &[]);
            }
        }
    }

    fn rewire(
        &self,
        account: AccountKey,
        published: &HashSet<Arc<OfferedKey>>,
        replaced: &[Arc<OfferedKey>],
    ) {
        published
            .iter()
            .for_each(|key| self.claim(Arc::clone(key), account));
        replaced
            .iter()
            .filter(|key| !published.contains(*key))
            .for_each(|key| self.disown(key, account));
    }

    pub(crate) fn reprieve(
        &self,
        interner: &Interner,
        did: &AccountDid,
        now: UnixSeconds,
        grace: KeyReprieve,
        exhausted: KeyLease,
    ) -> KeyReprieved {
        let account = interner.intern_account(did);
        let mut slot = match self.held.entry_sync(account) {
            scc::hash_map::Entry::Vacant(slot) => {
                let pending = Held {
                    reading: Reading::Unread,
                    lease: grace.first_failure(now),
                };
                if self.reserve_bytes(pending.bytes() as isize) {
                    let _locked = slot.insert_entry(pending);
                }
                return KeyReprieved::Pending;
            }
            scc::hash_map::Entry::Occupied(slot) => slot,
        };
        match grace.extend(slot.get().lease, now) {
            Some(lease) => {
                let published = slot.get().reading.is_published();
                slot.get_mut().lease = lease;
                match published {
                    true => KeyReprieved::Extended,
                    false => KeyReprieved::Pending,
                }
            }
            None => {
                let given_up = Held {
                    reading: Reading::Published(Vec::new()),
                    lease: exhausted,
                };
                let _ = self.reserve_bytes(given_up.bytes() as isize - slot.get().bytes() as isize);
                self.track_unheld(slot.get().is_unheld(), false);
                self.disown_all(&slot, account);
                *slot.get_mut() = given_up;
                KeyReprieved::Exhausted
            }
        }
    }

    pub(crate) fn on_file(&self, interner: &Interner, did: &AccountDid) -> bool {
        interner
            .account(did)
            .is_some_and(|account| self.held.contains_sync(&account))
    }

    fn held_by(&self, account: AccountKey, ready: impl Fn(&Held) -> bool) -> Option<bool> {
        self.held.read_sync(&account, |_, held| ready(held))
    }

    fn held_for(
        &self,
        interner: &Interner,
        did: &AccountDid,
        ready: impl Fn(&Held) -> bool,
    ) -> Option<bool> {
        interner
            .account(did)
            .and_then(|account| self.held_by(account, ready))
    }

    pub(crate) fn is_fresh(&self, interner: &Interner, did: &AccountDid, now: UnixSeconds) -> bool {
        self.held_for(interner, did, |held| held.answers(now))
            .unwrap_or(false)
    }

    pub(crate) fn renewal_due(
        &self,
        interner: &Interner,
        did: &AccountDid,
        now: UnixSeconds,
    ) -> bool {
        self.held_for(interner, did, |held| held.renewal_due(now))
            .unwrap_or(true)
    }

    pub(crate) fn all_live(
        &self,
        interner: &Interner,
        subjects: &[AccountDid],
        now: UnixSeconds,
    ) -> bool {
        subjects.iter().all(|did| {
            self.held_for(interner, did, |held| held.settled(now))
                .unwrap_or(false)
        })
    }

    pub(crate) fn publisher_among(
        &self,
        interner: &Interner,
        candidates: &[AccountDid],
        key: &OfferedKey,
        now: UnixSeconds,
    ) -> Option<AccountDid> {
        candidates
            .iter()
            .find(|did| {
                self.held_for(interner, did, |held| held.publishes(key, now))
                    .unwrap_or(false)
            })
            .cloned()
    }

    pub(crate) fn retain(&self, interner: &Interner, kept: &[AccountDid]) {
        let keep: BTreeSet<AccountKey> = kept
            .iter()
            .filter_map(|did| interner.account(did))
            .collect();
        let mut released = Vec::new();
        self.held.iter_sync(|account, _| {
            if !keep.contains(account) {
                released.push(*account);
            }
            true
        });
        released
            .into_iter()
            .for_each(|account| self.release(account));
    }

    fn release(&self, account: AccountKey) {
        if let scc::hash_map::Entry::Occupied(slot) = self.held.entry_sync(account) {
            self.evict(&slot, account);
            let _ = slot.remove();
        }
    }

    fn evict(
        &self,
        slot: &scc::hash_map::OccupiedEntry<'_, AccountKey, Held>,
        account: AccountKey,
    ) {
        self.track_unheld(slot.get().is_unheld(), false);
        self.disown_all(slot, account);
        let _ = self.reserve_bytes(-(slot.get().bytes() as isize));
    }

    fn disown_all(
        &self,
        slot: &scc::hash_map::OccupiedEntry<'_, AccountKey, Held>,
        account: AccountKey,
    ) {
        slot.get()
            .reading
            .keys()
            .iter()
            .for_each(|key| self.disown(key, account));
    }

    fn reserve_bytes(&self, growth: isize) -> bool {
        self.tracked_bytes
            .try_update(Ordering::AcqRel, Ordering::Acquire, |tracked| {
                let next = tracked.saturating_add_signed(growth);
                (growth <= 0 || next <= self.budget.get()).then_some(next)
            })
            .is_ok()
    }

    fn claim(&self, key: Arc<OfferedKey>, account: AccountKey) {
        self.owners
            .entry_sync(key)
            .or_default()
            .get_mut()
            .add(account);
    }

    fn disown(&self, key: &OfferedKey, account: AccountKey) {
        let _ = self
            .owners
            .remove_if_sync(key, |publishers| publishers.remove(account));
    }
}
