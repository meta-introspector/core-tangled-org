mod coverage;
mod error;
mod generation;
mod indexer_lists;
mod intern;
mod leases;
mod projections;
mod readers;
mod repo_index;
mod social;
mod social_index;

#[cfg(test)]
extern crate self as knot_index;
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod common;
#[cfg(test)]
mod schedules;

pub use coverage::{Coverage, Resolved};
pub use error::IndexError;
pub use generation::{GrantGeneration, IndexGeneration};
pub use leases::{CoveredPairs, LeaseBounds, LeaseRecord, LeaseTtl};
pub use projections::PublicRepo;
pub use repo_index::{RepoIndex, chain_address};
pub use social::{SocialEntry, SocialEntryState, SocialGuard, SocialResidencyBytes};
pub use social_index::{SocialIndex, SocialView};

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use knot_cob::{ChangePayload, CobStore, Evaluate};
pub use knot_cobs::Entry;
use knot_cobs::{BlocklistCob, MembersCob, RepoRef, RepoRegistryCob};
use knot_git::{Layout, Repo};
use knot_types::{
    AccountDid, ClonePath, Indexer, Indexers, OfferedKey, OwnerDid, RepoDid, RepoPolicy, RepoRkey,
    ServiceDid, UnixSeconds, Visibility,
};
use tokio::sync::watch;

use generation::Generations;
use indexer_lists::IndexerLists;
use intern::{Interner, RepoKey};
use leases::ReadLeases;
use projections::{
    CollaboratorsProjection, GrantSetProjection, KeyProjection, RegistryProjection, Touched,
};
use readers::Readers;

pub struct Answer<'a, S> {
    scope: S,
    subject: &'a AccountDid,
    granted: bool,
}

pub type MemberStatus<'a> = Answer<'a, ()>;
pub type CollaborationConsent<'a> = Answer<'a, &'a RepoDid>;

impl<'a, S> Answer<'a, S> {
    pub const fn subject(&self) -> &'a AccountDid {
        self.subject
    }

    pub const fn granted(&self) -> bool {
        self.granted
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub const fn assumed(scope: S, subject: &'a AccountDid, granted: bool) -> Self {
        Self {
            scope,
            subject,
            granted,
        }
    }
}

impl<'a> MemberStatus<'a> {
    pub const fn unread(subject: &'a AccountDid) -> Self {
        Self {
            scope: (),
            subject,
            granted: false,
        }
    }
}

impl<'a> CollaborationConsent<'a> {
    pub const fn repo(&self) -> &'a RepoDid {
        self.scope
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Changed {
    Members,
    Blocklist,
    Registry,
    Collaborators,
    Social,
}

pub(crate) fn changed(generations: &Generations, what: Changed) {
    // no catch-all because every new change should decide which generation it bumps
    match what {
        Changed::Members | Changed::Blocklist | Changed::Registry | Changed::Collaborators => {
            generations.bump_grant()
        }
        Changed::Social => generations.bump_index(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexCoverage {
    pub members: Coverage,
    pub blocklist: Coverage,
    pub collaborators: Coverage,
    pub registry: Coverage,
    pub keys: Coverage,
}

macro_rules! account_list {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name(Vec<AccountDid>);

        impl $name {
            pub fn new(accounts: Vec<AccountDid>) -> Self {
                Self(accounts)
            }

            pub fn len(&self) -> usize {
                self.0.len()
            }

            pub fn is_empty(&self) -> bool {
                self.0.is_empty()
            }

            pub fn as_slice(&self) -> &[AccountDid] {
                &self.0
            }

            pub fn into_vec(self) -> Vec<AccountDid> {
                self.0
            }
        }
    )+};
}

account_list!(
    Pushers,
    KeptAccounts,
    StalePushers,
    SuspectPushers,
    UnreadMembers,
    StaleMembers,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostedCoverage {
    Whole,
    Partial { unread: usize },
}

impl HostedCoverage {
    const fn over(unread: usize) -> Self {
        match unread {
            0 => Self::Whole,
            unread => Self::Partial { unread },
        }
    }
}

struct Granted {
    subjects: Vec<AccountDid>,
    hosted: HostedCoverage,
}

enum RepoGrants {
    Ready(Vec<AccountDid>),
    Pending,
    Unreadable,
}

impl RepoGrants {
    fn into_accounts(self) -> Option<Vec<AccountDid>> {
        match self {
            RepoGrants::Ready(accounts) => Some(accounts),
            RepoGrants::Pending | RepoGrants::Unreadable => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepInterval(Duration);

impl SweepInterval {
    pub const DEFAULT: Self = Self::from_secs(60);

    pub const fn from_secs(secs: u64) -> Self {
        Self(Duration::from_secs(secs))
    }

    pub const fn get(self) -> Duration {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyTtl(Duration);

impl KeyTtl {
    pub const DEFAULT: Self = Self::from_secs(3_600);

    pub const fn from_secs(secs: u64) -> Self {
        Self(Duration::from_secs(secs))
    }

    pub const fn get(self) -> Duration {
        self.0
    }

    pub const fn longest(self, other: Self) -> Self {
        match self.0.as_secs() >= other.0.as_secs() {
            true => self,
            false => other,
        }
    }

    pub const fn lease_from(self, now: UnixSeconds) -> KeyLease {
        KeyLease {
            read_at: now,
            expires_at: after(now, self.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyLease {
    read_at: UnixSeconds,
    expires_at: UnixSeconds,
}

impl KeyLease {
    pub(crate) const fn is_live(self, now: UnixSeconds) -> bool {
        self.expires_at.get() > now.get()
    }

    pub(crate) const fn renewal_due(self, now: UnixSeconds) -> bool {
        let held = self.expires_at.get().saturating_sub(self.read_at.get());
        now.get() >= self.read_at.saturating_add_secs(held / 2).get()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyReprieve {
    retry: Duration,
    budget: Duration,
}

impl KeyReprieve {
    pub const DEFAULT: Self = Self::from_secs(300, 21_600);

    pub const fn from_secs(retry: u64, budget: u64) -> Self {
        Self {
            retry: Duration::from_secs(retry),
            budget: Duration::from_secs(budget),
        }
    }

    pub const fn budgeted_for(self, ttl: KeyTtl) -> Self {
        match self.budget.as_secs() >= ttl.0.as_secs() {
            true => self,
            false => Self {
                retry: self.retry,
                budget: ttl.0,
            },
        }
    }

    pub(crate) const fn first_failure(self, now: UnixSeconds) -> KeyLease {
        KeyLease {
            read_at: now,
            expires_at: after(now, self.retry),
        }
    }

    pub(crate) const fn extend(self, lease: KeyLease, now: UnixSeconds) -> Option<KeyLease> {
        let horizon = after(lease.read_at, self.budget);
        match horizon.get() > now.get() {
            false => None,
            true => {
                let retry = after(now, self.retry);
                let granted = match retry.get() < horizon.get() {
                    true => retry,
                    false => horizon,
                };
                Some(KeyLease {
                    read_at: lease.read_at,
                    expires_at: match lease.expires_at.get() > granted.get() {
                        true => lease.expires_at,
                        false => granted,
                    },
                })
            }
        }
    }
}

pub(crate) const fn whole_secs(span: Duration) -> i64 {
    let secs = span.as_secs();
    match secs > i64::MAX as u64 {
        true => i64::MAX,
        false => secs as i64,
    }
}

pub(crate) const fn after(now: UnixSeconds, span: Duration) -> UnixSeconds {
    now.saturating_add_secs(whole_secs(span))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRecord {
    Stored,
    Unheld,
    Saturated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyReprieved {
    Extended,
    Pending,
    Exhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyBudget(usize);

impl KeyBudget {
    pub const DEFAULT: Self = Self::from_mib(64);

    pub const fn from_mib(mib: usize) -> Self {
        Self(mib * 1024 * 1024)
    }

    pub const fn from_bytes(bytes: usize) -> Self {
        Self(bytes)
    }

    pub const fn get(self) -> usize {
        self.0
    }
}

pub struct MemberWork {
    pub unread: UnreadMembers,
    pub due: StaleMembers,
    pub kept: KeptAccounts,
}

pub struct KeyWork {
    pub generation: GrantGeneration,
    pub tracked: usize,
    pub hosted: HostedCoverage,
    pub pushers: Pushers,
    pub due: StalePushers,
    pub suspected: SuspectPushers,
    pub complete: bool,
    pub members: Resolved<MemberWork>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recheck {
    Renewals,
    Everything,
}

fn sorted(mut subjects: Vec<AccountDid>) -> Vec<AccountDid> {
    subjects.sort();
    subjects.dedup();
    subjects
}

#[derive(Debug, Clone, Copy)]
pub struct IndexConfig {
    pub key_budget: KeyBudget,
    pub social_residency: SocialResidencyBytes,
    pub lease_ttl: LeaseTtl,
    pub lease_bounds: LeaseBounds,
}

impl Default for IndexConfig {
    fn default() -> Self {
        Self {
            key_budget: KeyBudget::DEFAULT,
            social_residency: SocialResidencyBytes::DEFAULT,
            lease_ttl: LeaseTtl::DEFAULT,
            lease_bounds: LeaseBounds::DEFAULT,
        }
    }
}

pub struct Index {
    meta_path: PathBuf,
    layout: Layout,
    interner: Interner,
    members: GrantSetProjection<MembersCob>,
    blocklist: GrantSetProjection<BlocklistCob>,
    collaborators: CollaboratorsProjection,
    registry: RegistryProjection,
    pending_spindles: scc::HashSet<RepoKey>,
    social: Arc<social::SocialProjection>,
    repo_indexes: repo_index::RepoIndexes,
    keys: KeyProjection,
    leases: ReadLeases,
    lease_ttl: LeaseTtl,
    lease_bounds: LeaseBounds,
    indexer_lists: IndexerLists,
    readers: Readers,
    unreadable: scc::HashSet<RepoKey>,
    generations: Arc<Generations>,
}

impl Index {
    pub fn new(meta_path: impl Into<PathBuf>, layout: Layout) -> Self {
        Self::with_config(meta_path, layout, IndexConfig::default())
    }

    pub fn with_config(meta_path: impl Into<PathBuf>, layout: Layout, config: IndexConfig) -> Self {
        Self {
            meta_path: meta_path.into(),
            layout,
            interner: Interner::new(),
            members: GrantSetProjection::new(),
            blocklist: GrantSetProjection::new(),
            collaborators: CollaboratorsProjection::new(),
            registry: RegistryProjection::new(),
            pending_spindles: scc::HashSet::new(),
            social: Arc::new(social::SocialProjection::new(config.social_residency)),
            repo_indexes: repo_index::RepoIndexes::default(),
            keys: KeyProjection::new(config.key_budget),
            leases: ReadLeases::new(config.lease_ttl.get().max(config.lease_bounds.max.get())),
            lease_ttl: config.lease_ttl,
            lease_bounds: config.lease_bounds,
            indexer_lists: IndexerLists::new(),
            readers: Readers::new(),
            unreadable: scc::HashSet::new(),
            generations: Arc::new(Generations::new()),
        }
    }

    // takes self so nothing holding an `Arc<Index>` can split off the social half
    pub fn split_social(self) -> (Self, SocialIndex) {
        let social = SocialIndex::new(
            self.interner.clone(),
            self.layout.clone(),
            Arc::clone(&self.social),
            Arc::clone(&self.generations),
        );
        (self, social)
    }

    pub fn generation(&self) -> IndexGeneration {
        self.generations.index.get()
    }

    pub fn generations(&self) -> watch::Receiver<IndexGeneration> {
        self.generations.index.changes()
    }

    pub fn grant_generation(&self) -> GrantGeneration {
        self.generations.grant.get()
    }

    pub fn grant_generations(&self) -> watch::Receiver<GrantGeneration> {
        self.generations.grant.changes()
    }

    pub fn rebuild(&self) -> Result<(), IndexError> {
        self.refresh_members()?;
        self.refresh_blocklist()?;
        self.refresh_registry()?;
        Ok(())
    }

    pub fn warm_collaborators(&self) -> usize {
        self.hosted_repos()
            .iter()
            .filter(|repo| match self.ensure_collaborators(repo) {
                Ok(()) => false,
                Err(error) => {
                    tracing::warn!(
                        repo = repo.as_str(),
                        %error,
                        "Collaborators unread, the knot can't open the repo"
                    );
                    true
                }
            })
            .count()
    }

    pub fn retry_unreadable(&self) -> usize {
        let mut flagged = Vec::new();
        self.unreadable.iter_sync(|repo| {
            flagged.push(*repo);
            true
        });
        flagged
            .into_iter()
            .map(|repo| self.interner.resolve_repo(repo))
            .filter(|repo| self.refresh_collaborators(repo).is_err())
            .count()
    }

    fn unreadable_repo(&self, repo: &RepoDid) -> bool {
        self.interner
            .repo(repo)
            .is_some_and(|repo| self.unreadable.contains_sync(&repo))
    }

    fn sole_cob<E: Evaluate>(store: &CobStore) -> Result<Option<knot_types::CobId>, IndexError> {
        match store.list::<E>()?.as_slice() {
            [] => Ok(None),
            [object] => Ok(Some(*object)),
            many => Err(IndexError::Ambiguous {
                type_name: E::Change::type_name(),
                count: many.len(),
            }),
        }
    }

    pub fn refresh_members(&self) -> Result<(), IndexError> {
        let meta = Repo::open(&self.meta_path)?;
        let store = CobStore::new(&meta);
        match Self::sole_cob::<MembersCob>(&store)? {
            None => self.members.reset(),
            Some(object) => self.members.refresh(&self.interner, &store, object)?,
        }
        changed(&self.generations, Changed::Members);
        Ok(())
    }

    pub fn refresh_blocklist(&self) -> Result<(), IndexError> {
        let meta = Repo::open(&self.meta_path)?;
        let store = CobStore::new(&meta);
        match Self::sole_cob::<BlocklistCob>(&store)? {
            None => self.blocklist.reset(),
            Some(object) => self.blocklist.refresh(&self.interner, &store, object)?,
        }
        changed(&self.generations, Changed::Blocklist);
        Ok(())
    }

    pub fn refresh_registry(&self) -> Result<(), IndexError> {
        self.registry_refresh()
            .inspect_err(|_| self.registry.warm())
    }

    fn registry_refresh(&self) -> Result<(), IndexError> {
        let meta = Repo::open(&self.meta_path)?;
        let store = CobStore::new(&meta);
        let turn = match Self::sole_cob::<RepoRegistryCob>(&store)? {
            None => self.registry.reset(&self.interner),
            Some(object) => self.registry.refresh(&self.interner, &store, object)?,
        };
        turn.evacuated.iter().for_each(|repo| {
            if let Some(key) = self.interner.repo(repo) {
                self.collaborators.drop_repo(key);
                self.social.drop_repo(key);
                let ticket = self.indexer_lists.ticket();
                self.indexer_lists.set(&self.interner, key, ticket, None);
                self.leases.drop_repo(key);
                self.readers.drop_repo(key);
                self.unreadable.remove_sync(&key);
                self.pending_spindles.remove_sync(&key);
            }
        });
        match turn.touched {
            Touched::Everything => {
                let known = self.readers.known_repos();
                let gone = known.into_iter().map(|key| self.interner.resolve_repo(key));
                let private = self.registry.private_repos(&self.interner);
                gone.chain(private)
                    .for_each(|repo| self.sync_readers(&repo));
            }
            Touched::Repos(repos) => repos.iter().for_each(|repo| self.sync_readers(repo)),
        }
        changed(&self.generations, Changed::Registry);
        Ok(())
    }

    pub fn ensure_collaborators(&self, repo: &RepoDid) -> Result<(), IndexError> {
        if self.collaborators.is_materialized(&self.interner, repo) {
            return Ok(());
        }
        self.refresh_collaborators(repo)
    }

    pub fn refresh_collaborators(&self, repo: &RepoDid) -> Result<(), IndexError> {
        let repo_key = self.interner.intern_repo(repo);
        #[cfg(test)]
        schedules::checkpoint(schedules::Point::BeforeCollaboratorsRead);
        let materialized = self.materialize_collaborators(repo, repo_key);
        // refresh_indexers still has to run if collaborators fail, which and_then would skip
        let materialized = materialized.and(self.refresh_indexers(repo));
        match &materialized {
            Ok(()) => {
                self.unreadable.remove_sync(&repo_key);
            }
            Err(_) => self.flag_unreadable(repo, repo_key),
        }
        self.sync_readers(repo);
        materialized
    }

    fn sync_readers(&self, repo: &RepoDid) {
        let repo_key = self.interner.intern_repo(repo);
        self.readers.sync(repo_key, || {
            self.private_readers(repo).map(|readers| {
                readers
                    .into_iter()
                    .flatten()
                    .map(|did| self.interner.intern_account(&did))
                    .collect()
            })
        });
    }

    // unreadable means unknown, never the last list, because that one could still include
    // a removed indexer
    pub fn refresh_indexers(&self, repo: &RepoDid) -> Result<(), IndexError> {
        let repo_key = self.interner.intern_repo(repo);
        let ticket = self.indexer_lists.ticket();
        let hosted = self.hosts(repo);
        #[cfg(test)]
        schedules::checkpoint(schedules::Point::BeforeListRead);
        let read = self
            .layout
            .open(repo)
            .map_err(IndexError::from)
            .and_then(|git| indexer_lists::read_indexers(&git));
        let (listed, result) = match read {
            Ok(listed) => (Some(listed), Ok(())),
            Err(error) => {
                self.flag_unreadable(repo, repo_key);
                (None, Err(error))
            }
        };
        #[cfg(test)]
        schedules::checkpoint(schedules::Point::BeforeListPublish);
        if hosted {
            self.indexer_lists
                .set(&self.interner, repo_key, ticket, listed);
        }
        result
    }

    // flag first, then check, because evacuation drops the record before it clears the flag
    fn flag_unreadable(&self, repo: &RepoDid, repo_key: RepoKey) {
        let _ = self.unreadable.insert_sync(repo_key);
        if !self.hosts(repo) {
            let _ = self.unreadable.remove_sync(&repo_key);
        }
    }

    // warming counts as hosted, only `Ready(None)` means the repo left
    fn hosts(&self, repo: &RepoDid) -> bool {
        self.visibility_of(repo) != Resolved::Ready(None)
    }

    // the indexers that count: allowed, not blocked, and added by someone who still has access
    pub fn indexers_of(&self, repo: &RepoDid) -> Resolved<Indexers> {
        let Some(lists) = self
            .interner
            .repo(repo)
            .and_then(|key| self.indexer_lists.get(key))
        else {
            return Resolved::Warming;
        };
        let mut counting = Vec::new();
        for entry in lists
            .entries()
            .iter()
            .filter(|entry| !lists.blocked().contains(entry.indexer.did()))
        {
            match self.can_access(repo, &entry.editor) {
                Resolved::Ready(true) => counting.push(entry.indexer.clone()),
                Resolved::Ready(false) => {}
                Resolved::Warming => return Resolved::Warming,
            }
        }
        Resolved::Ready(Indexers::new(counting).expect("allow entries are one per indexer"))
    }

    // every allow entry, including blocked ones and ones whose editor lost access
    pub fn indexer_entries(&self, repo: &RepoDid) -> Resolved<Vec<Indexer>> {
        self.indexer_entries_matching(repo, |_| true)
    }

    pub fn indexer_entries_by(
        &self,
        repo: &RepoDid,
        editor: &AccountDid,
    ) -> Resolved<Vec<Indexer>> {
        self.indexer_entries_matching(repo, |entry| &entry.editor == editor)
    }

    fn indexer_entries_matching(
        &self,
        repo: &RepoDid,
        keep: impl Fn(&indexer_lists::Entry) -> bool,
    ) -> Resolved<Vec<Indexer>> {
        self.interner
            .repo(repo)
            .and_then(|key| self.indexer_lists.get(key))
            .map_or(Resolved::Warming, |lists| {
                Resolved::Ready(
                    lists
                        .entries()
                        .iter()
                        .filter(|entry| keep(entry))
                        .map(|entry| entry.indexer.clone())
                        .collect(),
                )
            })
    }

    pub fn blocked_indexers(&self, repo: &RepoDid) -> Resolved<Vec<ServiceDid>> {
        self.interner
            .repo(repo)
            .and_then(|key| self.indexer_lists.get(key))
            .map_or(Resolved::Warming, |lists| {
                Resolved::Ready(lists.blocked().to_vec())
            })
    }

    fn unblocked_entry(
        &self,
        repo: &RepoDid,
        did: &AccountDid,
    ) -> Resolved<Option<indexer_lists::Entry>> {
        self.interner
            .repo(repo)
            .and_then(|key| self.indexer_lists.unblocked_entry(key, did))
            .map_or(Resolved::Warming, Resolved::Ready)
    }

    // the allow entry nobody blocked, whether or not its editor still has access
    pub fn indexer_entry(&self, repo: &RepoDid, did: &AccountDid) -> Resolved<Option<Indexer>> {
        self.unblocked_entry(repo, did)
            .map(|entry| entry.map(|entry| entry.indexer))
    }

    pub fn indexer_on(&self, repo: &RepoDid, did: &AccountDid) -> Resolved<Option<Indexer>> {
        match self.unblocked_entry(repo, did) {
            Resolved::Ready(Some(entry)) => self
                .can_access(repo, &entry.editor)
                .map(|access| access.then_some(entry.indexer)),
            Resolved::Ready(None) => Resolved::Ready(None),
            Resolved::Warming => Resolved::Warming,
        }
    }

    pub fn indexer_lists_ready(&self) -> bool {
        self.registry.coverage() != Coverage::Warming
            && self
                .hosted_repos()
                .iter()
                .all(|repo| match self.visibility_of(repo) {
                    Resolved::Ready(Some(Visibility::Private)) => self
                        .interner
                        .repo(repo)
                        .is_some_and(|key| self.indexer_lists.contains(key)),
                    Resolved::Ready(_) => true,
                    Resolved::Warming => false,
                })
    }

    pub fn repos_listing(&self, did: &AccountDid) -> Vec<RepoDid> {
        let mut repos: Vec<RepoDid> = self
            .interner
            .account(did)
            .map(|key| self.indexer_lists.repos_listing(key))
            .unwrap_or_default()
            .into_iter()
            .map(|repo| self.interner.resolve_repo(repo))
            .collect();
        repos.sort();
        repos
    }

    // None means the repo isn't private
    fn private_readers(&self, repo: &RepoDid) -> Resolved<Option<Vec<AccountDid>>> {
        match self.visibility_of(repo) {
            Resolved::Warming => return Resolved::Warming,
            Resolved::Ready(Some(Visibility::Private)) => {}
            Resolved::Ready(_) => return Resolved::Ready(None),
        }
        let (Resolved::Ready(owner), Resolved::Ready(collaborators)) =
            (self.owner_of(repo), self.effective_collaborators(repo))
        else {
            return Resolved::Warming;
        };
        Resolved::Ready(Some(
            owner
                .map(AccountDid::from)
                .into_iter()
                .chain(collaborators)
                .collect(),
        ))
    }

    fn materialize_collaborators(
        &self,
        repo: &RepoDid,
        repo_key: RepoKey,
    ) -> Result<(), IndexError> {
        let git = self.layout.open(repo)?;
        #[cfg(test)]
        schedules::checkpoint(schedules::Point::BeforeRosterRefresh);
        self.collaborators
            .refresh_repo(&self.interner, &CobStore::new(&git), repo_key, || {
                self.hosts(repo)
            })?;
        changed(&self.generations, Changed::Collaborators);
        Ok(())
    }

    /// `repo`'s indexes if resident; `Warming` until [`Self::ensure_repo_index`] loads them.
    pub fn repo_index(&self, repo: &RepoDid) -> Resolved<Arc<Mutex<RepoIndex>>> {
        match self.repo_indexes.get(repo) {
            Some(index) => Resolved::Ready(index),
            None => Resolved::Warming,
        }
    }

    /// `repo`'s indexes, loaded and caught up to the tip if they aren't resident. Holding the
    /// handle keeps them resident.
    pub fn ensure_repo_index(&self, repo: &RepoDid) -> Result<Arc<Mutex<RepoIndex>>, IndexError> {
        if let Some(index) = self.repo_indexes.get(repo) {
            return Ok(index);
        }
        let path = self.layout.repo_path(repo)?;
        let git = match path == self.meta_path {
            true => Repo::open(path)?,
            false => self.layout.open(repo)?,
        };
        self.repo_indexes.ensure(repo, &git)
    }

    pub fn save_repo_indexes(&self) {
        self.repo_indexes.save_all();
    }

    pub fn effective_member(&self, did: &AccountDid) -> Resolved<bool> {
        self.members.holds(&self.interner, did)
    }

    pub fn member_status<'a>(&self, subject: &'a AccountDid) -> MemberStatus<'a> {
        Answer {
            scope: (),
            subject,
            granted: self.effective_member(subject).ready_or_default(),
        }
    }

    pub fn member_entries(&self) -> Resolved<Vec<(AccountDid, Entry)>> {
        self.members.entries(&self.interner)
    }

    pub fn effective_members(&self) -> Resolved<Vec<AccountDid>> {
        self.members.subjects(&self.interner)
    }

    pub fn is_blocked(&self, did: &AccountDid) -> Resolved<bool> {
        self.blocklist.holds(&self.interner, did)
    }

    pub fn blocklist_entries(&self) -> Resolved<Vec<(AccountDid, Entry)>> {
        self.blocklist.entries(&self.interner)
    }

    pub fn blocked(&self) -> Resolved<Vec<AccountDid>> {
        self.blocklist.subjects(&self.interner)
    }

    pub fn effective_collaborator(&self, repo: &RepoDid, did: &AccountDid) -> Resolved<bool> {
        self.collaborators.holds(&self.interner, repo, did)
    }

    pub fn collaboration_consent<'a>(
        &self,
        repo: &'a RepoDid,
        subject: &'a AccountDid,
    ) -> CollaborationConsent<'a> {
        Answer {
            scope: repo,
            subject,
            granted: self
                .effective_collaborator(repo, subject)
                .ready_or_default(),
        }
    }

    pub fn collaborator_entries(&self, repo: &RepoDid) -> Resolved<Vec<(AccountDid, Entry)>> {
        self.collaborators.entries(&self.interner, repo)
    }

    pub fn effective_collaborators(&self, repo: &RepoDid) -> Resolved<Vec<AccountDid>> {
        self.collaborators.subjects(&self.interner, repo)
    }

    // the owner or a collaborator. a ban doesn't come into it because banning someone takes
    // them off every repo's collaborators
    pub fn can_access(&self, repo: &RepoDid, did: &AccountDid) -> Resolved<bool> {
        let owns = self
            .owner_of(repo)
            .map(|owner| owner.is_some_and(|owner| owner.is(did)));
        match (owns, self.effective_collaborator(repo, did)) {
            (Resolved::Ready(true), _) | (_, Resolved::Ready(true)) => Resolved::Ready(true),
            (Resolved::Ready(false), Resolved::Ready(false)) => Resolved::Ready(false),
            _ => Resolved::Warming,
        }
    }

    pub fn with_access(&self, repo: &RepoDid) -> Resolved<Vec<AccountDid>> {
        let (Resolved::Ready(owner), Resolved::Ready(collaborators)) =
            (self.owner_of(repo), self.effective_collaborators(repo))
        else {
            return Resolved::Warming;
        };
        Resolved::Ready(
            owner
                .map(AccountDid::from)
                .into_iter()
                .chain(collaborators)
                .collect(),
        )
    }

    pub fn resolve_repo(&self, owner: &OwnerDid, rkey: &RepoRkey) -> Resolved<Option<RepoDid>> {
        self.registry.resolve(&self.interner, owner, rkey)
    }

    pub fn resolve_clone_path(
        &self,
        owner: &OwnerDid,
        path: &ClonePath,
    ) -> Resolved<Option<RepoDid>> {
        self.registry
            .resolve_clone_path(&self.interner, owner, path)
    }

    pub fn was_deleted(&self, repo: &RepoDid) -> Resolved<bool> {
        self.registry.was_deleted(&self.interner, repo)
    }

    pub fn owner_of(&self, repo: &RepoDid) -> Resolved<Option<OwnerDid>> {
        self.registry.owner_of(&self.interner, repo)
    }
    pub fn is_fostered(&self, repo: &RepoDid) -> Resolved<bool> {
        self.registry.fostered_of(&self.interner, repo)
    }

    pub fn rkey_of(&self, repo: &RepoDid) -> Resolved<Option<RepoRkey>> {
        self.registry.rkey_of(&self.interner, repo)
    }

    pub fn contribution_policy(&self, repo: &RepoDid) -> Resolved<Option<RepoPolicy>> {
        self.registry
            .policy_of(&self.interner, repo)
            .map(|policy| policy.map(|policy| RepoPolicy::new(repo.clone(), policy)))
    }

    pub fn ownership_of(&self, repo: &RepoDid) -> Resolved<Option<RepoRef>> {
        self.registry.ownership(&self.interner, repo)
    }

    pub fn hosted_repos(&self) -> Vec<RepoDid> {
        self.registry.hosted_repos(&self.interner)
    }

    pub fn native_repos(&self) -> Vec<RepoDid> {
        self.registry.native_repos(&self.interner)
    }

    pub fn visibility_of(&self, repo: &RepoDid) -> Resolved<Option<Visibility>> {
        self.registry.visibility_of(&self.interner, repo)
    }

    pub fn public_repo(&self, repo: &RepoDid) -> Resolved<Option<PublicRepo>> {
        self.registry.public_repo(&self.interner, repo)
    }

    pub fn public_repos(&self) -> Resolved<Vec<PublicRepo>> {
        self.registry.public_repos(&self.interner)
    }

    pub fn spindle_of(&self, repo: &RepoDid) -> Resolved<Option<ServiceDid>> {
        let key = self.interner.repo(repo);
        if key.is_some_and(|key| self.pending_spindles.contains_sync(&key)) {
            return Resolved::Warming;
        }
        self.registry.spindle_of(key)
    }

    /// skips the pending spindle gate, so the stored row shows while warming
    pub fn registry_spindle_of(&self, repo: &RepoDid) -> Resolved<Option<ServiceDid>> {
        self.registry.spindle_of(self.interner.repo(repo))
    }

    pub fn defer_boot_spindles(&self) {
        for repo in self.hosted_repos() {
            let _ = self
                .pending_spindles
                .insert_sync(self.interner.intern_repo(&repo));
        }
    }

    pub fn pending_spindles(&self) -> Vec<RepoDid> {
        let mut pending = Vec::new();
        self.pending_spindles.iter_sync(|key| {
            pending.push(self.interner.resolve_repo(*key));
            true
        });
        pending
    }

    pub fn finish_spindle_backfill(&self, repo: &RepoDid) {
        if let Some(key) = self.interner.repo(repo) {
            self.pending_spindles.remove_sync(&key);
        }
    }

    pub fn lease_bounds(&self) -> LeaseBounds {
        self.lease_bounds
    }

    fn expiry_after(&self, renewed_at: UnixSeconds, indexer: &Indexer) -> UnixSeconds {
        let ttl = indexer.ttl().unwrap_or(self.lease_ttl.get());
        renewed_at.saturating_add_secs(whole_secs(ttl))
    }

    pub fn refresh_lease(
        &self,
        repo: &RepoDid,
        indexer: &ServiceDid,
        now: UnixSeconds,
    ) -> Option<UnixSeconds> {
        // a block or going public drops leases after publishing, so check and grant can't split
        self.indexer_lists.unchanged(|| {
            let Resolved::Ready(Some(entry)) = self.indexer_on(repo, &AccountDid::from(indexer))
            else {
                return None;
            };
            #[cfg(test)]
            schedules::checkpoint(schedules::Point::BeforeLeaseRecord);
            let renewed_at = self.leases.refresh(self.pair(repo, indexer), now);
            Some(self.expiry_after(renewed_at, &entry))
        })
    }

    pub fn drop_lease(&self, repo: &RepoDid, indexer: &ServiceDid) -> bool {
        self.leases.drop_pair(self.pair(repo, indexer))
    }

    pub fn drop_repo_leases(&self, repo: &RepoDid) {
        if let Some(key) = self.interner.repo(repo) {
            self.leases.drop_repo(key);
        }
    }

    pub fn lease_expiry(
        &self,
        repo: &RepoDid,
        indexer: &ServiceDid,
        now: UnixSeconds,
    ) -> Option<UnixSeconds> {
        let Resolved::Ready(Some(entry)) = self.indexer_on(repo, &AccountDid::from(indexer)) else {
            return None;
        };
        let (repo_key, indexer_key) = (
            self.interner.repo(repo)?,
            self.interner.account(&indexer.into())?,
        );
        let renewed_at = self.leases.renewed_at((repo_key, indexer_key))?;
        Some(self.expiry_after(renewed_at, &entry)).filter(|expiry| *expiry > now)
    }

    pub fn covered_pairs(&self, now: UnixSeconds) -> Resolved<CoveredPairs> {
        if self.registry.coverage() == Coverage::Warming {
            return Resolved::Warming;
        }
        let mut live = Vec::new();
        let mut unknown = Vec::new();
        for ((repo, indexer), renewed_at) in self.leases.held() {
            let repo = self.interner.resolve_repo(repo);
            let indexer = self.interner.resolve_account(indexer);
            if self.visibility_of(&repo) != Resolved::Ready(Some(Visibility::Private)) {
                continue;
            }
            match self.indexer_on(&repo, &indexer) {
                Resolved::Ready(Some(entry)) => {
                    let expiry = self.expiry_after(renewed_at, &entry);
                    if expiry > now {
                        live.push((repo, indexer.into(), expiry));
                    }
                }
                Resolved::Ready(None) => {}
                Resolved::Warming if self.unreadable_repo(&repo) => {
                    unknown.push((repo, indexer.into()));
                }
                Resolved::Warming => return Resolved::Warming,
            }
        }
        live.sort();
        unknown.sort();
        Resolved::Ready(CoveredPairs { live, unknown })
    }

    pub fn leases_of(&self, indexer: &ServiceDid, now: UnixSeconds) -> Vec<(RepoDid, UnixSeconds)> {
        self.repos_listing(&indexer.into())
            .into_iter()
            .filter_map(|repo| {
                let expiry = self.lease_expiry(&repo, indexer, now)?;
                Some((repo, expiry))
            })
            .collect()
    }

    pub fn private_repos_of(&self, account: &AccountDid) -> Resolved<Vec<RepoDid>> {
        if self.registry.coverage() == Coverage::Warming {
            return Resolved::Warming;
        }
        // skip unreadable repos or one bad repo would stall every private listing
        let unloaded = self.readers.unknown_repos().into_iter();
        if unloaded
            .map(|key| self.interner.resolve_repo(key))
            .any(|repo| !self.unreadable_repo(&repo))
        {
            return Resolved::Warming;
        }
        let mut repos: Vec<RepoDid> = self
            .interner
            .account(account)
            .map(|key| self.readers.repos_of(key))
            .unwrap_or_default()
            .into_iter()
            .map(|repo| self.interner.resolve_repo(repo))
            .collect();
        repos.sort();
        Resolved::Ready(repos)
    }

    fn pair(&self, repo: &RepoDid, indexer: &ServiceDid) -> leases::Pair {
        (
            self.interner.intern_repo(repo),
            self.interner.intern_account(&indexer.into()),
        )
    }

    pub fn load_leases(&self, records: Vec<LeaseRecord>, now: UnixSeconds) {
        self.leases.load(&self.interner, records, now);
    }

    // None means nothing to write but an empty vec still has to overwrite the blob
    pub fn take_unsaved_leases(&self, now: UnixSeconds) -> Option<Vec<LeaseRecord>> {
        self.leases.take_unsaved(&self.interner, now)
    }

    pub fn mark_leases_unsaved(&self) {
        self.leases.mark_unsaved();
    }

    pub fn owner_of_key(&self, key: &OfferedKey, now: UnixSeconds) -> Resolved<Option<AccountDid>> {
        self.keys.owner(&self.interner, key, now)
    }

    pub fn keys(&self) -> KeySet<'_> {
        KeySet(self)
    }

    fn push_grants(&self) -> Resolved<Granted> {
        match self.registry.coverage() {
            Coverage::Warming => Resolved::Warming,
            Coverage::Ready => {
                let repos: Vec<RepoGrants> = self
                    .hosted_repos()
                    .iter()
                    .map(|repo| self.grants_of(repo))
                    .collect();
                let hosted = HostedCoverage::over(
                    repos
                        .iter()
                        .filter(|repo| matches!(repo, RepoGrants::Pending))
                        .count(),
                );
                let grants = repos
                    .into_iter()
                    .filter_map(RepoGrants::into_accounts)
                    .fold(Vec::new(), |mut grants, accounts| {
                        grants.extend(accounts);
                        grants
                    });
                Resolved::Ready(Granted {
                    subjects: sorted(grants),
                    hosted,
                })
            }
        }
    }

    fn grants_of(&self, repo: &RepoDid) -> RepoGrants {
        match (self.owner_of(repo), self.effective_collaborators(repo)) {
            (Resolved::Ready(owner), Resolved::Ready(granted)) => RepoGrants::Ready(
                owner
                    .map(AccountDid::from)
                    .into_iter()
                    .chain(granted)
                    .collect(),
            ),
            _ if self.unreadable_repo(repo) => RepoGrants::Unreadable,
            _ => RepoGrants::Pending,
        }
    }

    fn due_among(
        &self,
        subjects: &[AccountDid],
        now: UnixSeconds,
        against: Recheck,
    ) -> Vec<AccountDid> {
        subjects
            .iter()
            .filter(|did| match against {
                Recheck::Everything => true,
                Recheck::Renewals => self.keys.renewal_due(&self.interner, did, now),
            })
            .cloned()
            .collect()
    }

    pub fn coverage(&self) -> IndexCoverage {
        IndexCoverage {
            members: self.members.coverage(),
            blocklist: self.blocklist.coverage(),
            collaborators: self.collaborators.coverage(),
            registry: self.registry.coverage(),
            keys: self.keys.coverage(self.grant_generation()),
        }
    }
}

pub struct KeySet<'a>(&'a Index);

impl KeySet<'_> {
    pub fn coverage(&self) -> Coverage {
        self.0.keys.coverage(self.0.grant_generation())
    }

    pub fn claim_ready(&self, work: &KeyWork, now: UnixSeconds) -> bool {
        let settled = work.hosted == HostedCoverage::Whole && self.all_live(&work.pushers, now);
        if settled {
            self.0.keys.mark_ready(work.generation);
        }
        settled
    }

    pub fn mark_warming(&self) {
        self.0.keys.mark_warming();
    }

    pub fn record(&self, did: &AccountDid, keys: Vec<OfferedKey>, lease: KeyLease) -> KeyRecord {
        self.0.keys.record(&self.0.interner, did, keys, lease)
    }

    pub fn reprieve(
        &self,
        did: &AccountDid,
        now: UnixSeconds,
        grace: KeyReprieve,
        exhausted: KeyLease,
    ) -> KeyReprieved {
        self.0
            .keys
            .reprieve(&self.0.interner, did, now, grace, exhausted)
    }

    pub fn retain(&self, kept: &KeptAccounts) {
        self.0.keys.retain(&self.0.interner, kept.as_slice());
    }

    pub fn is_fresh(&self, did: &AccountDid, now: UnixSeconds) -> bool {
        self.0.keys.is_fresh(&self.0.interner, did, now)
    }

    pub fn publisher_among(
        &self,
        candidates: &[AccountDid],
        key: &OfferedKey,
        now: UnixSeconds,
    ) -> Option<AccountDid> {
        self.0
            .keys
            .publisher_among(&self.0.interner, candidates, key, now)
    }

    pub fn note_miss(&self) {
        self.0.keys.suspect_now();
    }

    pub fn any_unheld(&self) -> bool {
        self.0.keys.any_unheld()
    }

    pub fn work(&self, now: UnixSeconds, interval: SweepInterval) -> Resolved<KeyWork> {
        let index = self.0;
        let generation = index.grant_generation();
        let Resolved::Ready(granted) = index.push_grants() else {
            return Resolved::Warming;
        };
        let pushers = granted.subjects;
        let against = match index.keys.take_suspicion(now, interval) {
            true => Recheck::Everything,
            false => Recheck::Renewals,
        };
        let members = index.effective_members().map(|members| {
            let outside: Vec<AccountDid> = members
                .into_iter()
                .filter(|did| pushers.binary_search(did).is_err())
                .collect();
            let (unread, due): (Vec<AccountDid>, Vec<AccountDid>) = index
                .due_among(&outside, now, against)
                .into_iter()
                .partition(|did| !index.keys.on_file(&index.interner, did));
            let kept = pushers.iter().cloned().chain(outside).collect();
            MemberWork {
                unread: UnreadMembers(unread),
                due: StaleMembers(due),
                kept: KeptAccounts(kept),
            }
        });
        let tracked = match &members {
            Resolved::Ready(work) => work.kept.len(),
            Resolved::Warming => pushers.len(),
        };
        let due = index.due_among(&pushers, now, Recheck::Renewals);
        let suspected = match against {
            Recheck::Renewals => Vec::new(),
            Recheck::Everything => pushers
                .iter()
                .filter(|did| !index.keys.renewal_due(&index.interner, did, now))
                .cloned()
                .collect(),
        };
        let complete = granted.hosted == HostedCoverage::Whole
            && index.keys.all_live(&index.interner, &pushers, now);
        Resolved::Ready(KeyWork {
            generation,
            tracked,
            hosted: granted.hosted,
            pushers: Pushers(pushers),
            due: StalePushers(due),
            suspected: SuspectPushers(suspected),
            complete,
            members,
        })
    }

    fn all_live(&self, pushers: &Pushers, now: UnixSeconds) -> bool {
        self.0
            .keys
            .all_live(&self.0.interner, pushers.as_slice(), now)
    }
}
