mod coverage;
mod declared;
mod error;
mod intern;
mod projections;
mod repo_index;

pub use coverage::{Coverage, Resolved};
pub use error::IndexError;
pub use repo_index::{RepoIndex, SocialIndex, chain_address};

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use knot_cob::{ChangePayload, CobStore, Evaluate};
use knot_cob2::{Snapshot, Store};
pub use knot_cobs::Entry;
use knot_cobs::{BlocklistCob, CollaboratorsCob, MembersCob, StoredManifest};
use knot_git::{Layout, Repo};
use knot_record::manifest::{MANIFEST_RKEY, manifest_collection};
use knot_types::{
    AccountDid, CobId, ContributionPolicy, OfferedKey, OwnerDid, RecordAddress, RecordBody,
    RecordRkey, RepoDid, RepoPolicy, RepoRkey, UnixSeconds,
};
use tokio::sync::watch;

use intern::{Interner, RepoKey};
use projections::{CollaboratorsProjection, GrantSetProjection, KeyProjection};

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

knot_types::scalar_newtype! {
    pub struct IndexGeneration(u64);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexCoverage {
    pub members: Coverage,
    pub blocklist: Coverage,
    pub collaborators: Coverage,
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
    pub generation: IndexGeneration,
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

fn manifest_address() -> RecordAddress {
    RecordAddress::new(
        manifest_collection(),
        RecordRkey::new(MANIFEST_RKEY).expect("Manifest rkey is a valid record key"),
    )
}

fn manifest_in(repo: &RepoDid, store: &Store) -> Result<Option<StoredManifest>, IndexError> {
    store
        .record_bytes_at_tip(&chain_address(&manifest_address()))?
        .map(|bytes| {
            serde_ipld_dagcbor::from_slice(&bytes)
                .map_err(|error| IndexError::Chain(format!("{repo}'s manifest: {error}")))
        })
        .transpose()
}

fn sorted(mut subjects: Vec<AccountDid>) -> Vec<AccountDid> {
    subjects.sort();
    subjects.dedup();
    subjects
}

pub struct Index {
    meta_path: PathBuf,
    layout: Layout,
    interner: Interner,
    members: GrantSetProjection<MembersCob>,
    blocklist: GrantSetProjection<BlocklistCob>,
    declared: declared::DeclaredIndex,
    collaborators: CollaboratorsProjection,
    repo_indexes: repo_index::RepoIndexes,
    keys: KeyProjection,
    unreadable: scc::HashSet<RepoKey>,
    generation: AtomicU64,
    generations: watch::Sender<IndexGeneration>,
}

impl Index {
    pub fn new(meta_path: impl Into<PathBuf>, layout: Layout) -> Self {
        Self::with_key_budget(meta_path, layout, KeyBudget::DEFAULT)
    }

    pub fn with_key_budget(
        meta_path: impl Into<PathBuf>,
        layout: Layout,
        budget: KeyBudget,
    ) -> Self {
        Self {
            meta_path: meta_path.into(),
            layout,
            interner: Interner::new(),
            members: GrantSetProjection::new(),
            blocklist: GrantSetProjection::new(),
            declared: declared::DeclaredIndex::default(),
            collaborators: CollaboratorsProjection::new(),
            repo_indexes: repo_index::RepoIndexes::default(),
            keys: KeyProjection::new(budget),
            unreadable: scc::HashSet::new(),
            generation: AtomicU64::new(0),
            generations: watch::Sender::new(IndexGeneration::new(0)),
        }
    }

    pub fn generation(&self) -> IndexGeneration {
        IndexGeneration(self.generation.load(Ordering::Acquire))
    }

    pub fn generations(&self) -> watch::Receiver<IndexGeneration> {
        self.generations.subscribe()
    }

    fn bump_generation(&self) {
        self.generation.fetch_add(1, Ordering::Release);
        self.generations.send_replace(self.generation());
    }

    pub fn rebuild(&self) -> Result<(), IndexError> {
        self.refresh_members()?;
        self.refresh_blocklist()?;
        Ok(())
    }

    pub fn warm_collaborators(&self) -> usize {
        let repos = match self.hosted_repos() {
            Ok(repos) => repos,
            Err(error) => {
                tracing::error!(%error, "collaborators unread");
                return 1;
            }
        };
        repos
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

    pub fn warm_declarations(&self) -> usize {
        let repos = match self.hosted_repos() {
            Ok(repos) => repos,
            Err(error) => {
                tracing::error!(%error, "declarations unread");
                return 1;
            }
        };
        repos
            .iter()
            .filter(|repo| {
                let read = self
                    .layout
                    .open(repo)
                    .map_err(IndexError::from)
                    .and_then(|git| manifest_in(repo, &Store::open(git.git().clone())));
                match read {
                    Ok(manifest) => {
                        self.declared.warm(repo, manifest.as_ref());
                        false
                    }
                    Err(error) => {
                        tracing::warn!(repo = repo.as_str(), %error, "the manifest wouldn't read");
                        true
                    }
                }
            })
            .count()
    }

    pub fn lookup_repo(&self, owner: &OwnerDid, slug: &RepoRkey) -> Option<RepoDid> {
        self.declared.lookup(owner, slug)
    }

    pub fn record_written(&self, repo: &RepoDid, address: &RecordAddress, body: &RecordBody) {
        if *address != manifest_address() {
            return;
        }
        match serde_ipld_dagcbor::from_slice::<StoredManifest>(body.as_bytes()) {
            Ok(manifest) => self.declared.set(repo, &manifest),
            Err(error) => {
                tracing::warn!(repo = repo.as_str(), %error, "the written manifest wouldn't parse");
                self.declared.forget(repo);
            }
        }
    }

    fn unreadable_repo(&self, repo: &RepoDid) -> bool {
        self.interner
            .repo(repo)
            .is_some_and(|repo| self.unreadable.contains_sync(&repo))
    }

    fn sole_cob<E: Evaluate>(store: &CobStore) -> Result<Option<CobId>, IndexError> {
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
        self.bump_generation();
        Ok(())
    }

    pub fn refresh_blocklist(&self) -> Result<(), IndexError> {
        let meta = Repo::open(&self.meta_path)?;
        let store = CobStore::new(&meta);
        match Self::sole_cob::<BlocklistCob>(&store)? {
            None => self.blocklist.reset(),
            Some(object) => self.blocklist.refresh(&self.interner, &store, object)?,
        }
        self.bump_generation();
        Ok(())
    }

    /// Drops what the index holds for `repo` once its directory is gone.
    pub fn forget_repo(&self, repo: &RepoDid) {
        self.declared.forget(repo);
        if let Some(key) = self.interner.repo(repo) {
            self.collaborators.drop_repo(key);
            self.unreadable.remove_sync(&key);
        }
        self.repo_indexes.forget(repo);
        self.bump_generation();
    }

    pub fn ensure_collaborators(&self, repo: &RepoDid) -> Result<(), IndexError> {
        if self.collaborators.is_materialized(&self.interner, repo) {
            return Ok(());
        }
        self.refresh_collaborators(repo)
    }

    pub fn refresh_collaborators(&self, repo: &RepoDid) -> Result<(), IndexError> {
        let repo_key = self.interner.intern_repo(repo);
        self.materialize_collaborators(repo, repo_key)
            .inspect(|()| {
                self.unreadable.remove_sync(&repo_key);
            })
            .inspect_err(|_| {
                let _ = self.unreadable.insert_sync(repo_key);
            })
    }

    fn materialize_collaborators(
        &self,
        repo: &RepoDid,
        repo_key: RepoKey,
    ) -> Result<(), IndexError> {
        let git = self.layout.open(repo)?;
        let store = CobStore::new(&git);
        match Self::sole_cob::<CollaboratorsCob>(&store)? {
            None => self.collaborators.mark_repo_empty(repo_key),
            Some(object) => {
                self.collaborators
                    .refresh_repo(&self.interner, &store, repo_key, object)?
            }
        }
        self.bump_generation();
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

    /// Commits `body` at `address` on `repo`'s chain, for seeding test fixtures.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn seed_record(
        &self,
        repo: &RepoDid,
        address: &RecordAddress,
        body: &knot_types::RecordBody,
        signer: &knot_record::CommitSigner<'_>,
    ) -> Result<(), IndexError> {
        let did = knot_types::Did::new_owned(repo.as_str())
            .map_err(|error| IndexError::Chain(error.to_string()))?;
        let index = self.ensure_repo_index(repo)?;
        let mut index = repo_index::lock(&index);
        let RepoIndex { store, mst, .. } = &mut *index;
        futures::executor::block_on(async {
            let mut tx = store.begin(mst).await?;
            let at = tx.cid_after_this_write(&chain_address(address))?;
            tx.put_bytes(chain_address(address), at, body.as_bytes())?;
            tx.commit(
                &did,
                signer,
                |_| knot_types::Tid::now_0(),
                &knot_types::Datetime::now(),
            )
            .await?;
            Ok::<_, IndexError>(())
        })?;
        self.record_written(repo, address, body);
        Ok(())
    }

    pub fn tip_snapshot(&self, repo: &RepoDid) -> Result<Option<Snapshot>, IndexError> {
        let index = self.ensure_repo_index(repo)?;
        let mut index = repo_index::lock(&index);
        let RepoIndex { store, mst, .. } = &mut *index;
        Ok(futures::executor::block_on(
            store.verified_tip_snapshot(mst),
        )?)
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

    /// `repo`'s manifest at its tip; `None` when the knot has no such repo or it has no manifest.
    pub fn manifest(&self, repo: &RepoDid) -> Result<Option<StoredManifest>, IndexError> {
        if !self
            .layout
            .guarded_path(repo)
            .is_ok_and(|path| path.exists())
        {
            return Ok(None);
        }
        manifest_in(repo, &Store::open(self.open_git(repo)?.git().clone()))
    }

    pub fn owner_of(&self, repo: &RepoDid) -> Result<Option<OwnerDid>, IndexError> {
        Ok(self
            .manifest(repo)?
            .map(|manifest| manifest.declaration.owner))
    }

    /// The manifest's policy, or `default` where the manifest names none.
    pub fn contribution_policy(
        &self,
        repo: &RepoDid,
        default: ContributionPolicy,
    ) -> Result<Option<RepoPolicy>, IndexError> {
        Ok(self.manifest(repo)?.map(|manifest| {
            RepoPolicy::new(
                repo.clone(),
                manifest.contribution_policy.unwrap_or(default),
            )
        }))
    }

    pub fn hosted_repos(&self) -> Result<Vec<RepoDid>, IndexError> {
        self.layout.repos().map_err(IndexError::Listing)
    }

    pub fn owner_of_key(&self, key: &OfferedKey, now: UnixSeconds) -> Resolved<Option<AccountDid>> {
        self.keys.owner(&self.interner, key, now)
    }

    pub fn keys(&self) -> KeySet<'_> {
        KeySet(self)
    }

    fn push_grants(&self) -> Resolved<Granted> {
        let hosted = match self.hosted_repos() {
            Ok(hosted) => hosted,
            Err(error) => {
                tracing::error!(%error, "push grants unread");
                return Resolved::Warming;
            }
        };
        let repos: Vec<RepoGrants> = hosted.iter().map(|repo| self.grants_of(repo)).collect();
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

    fn grants_of(&self, repo: &RepoDid) -> RepoGrants {
        match (self.owner_of(repo), self.effective_collaborators(repo)) {
            (Err(error), _) => {
                tracing::warn!(repo = repo.as_str(), %error, "the manifest wouldn't read");
                RepoGrants::Unreadable
            }
            (Ok(owner), Resolved::Ready(granted)) => RepoGrants::Ready(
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
            keys: self.keys.coverage(self.generation()),
        }
    }
}

pub struct KeySet<'a>(&'a Index);

impl KeySet<'_> {
    pub fn coverage(&self) -> Coverage {
        self.0.keys.coverage(self.0.generation())
    }

    pub fn mark_ready(&self, generation: IndexGeneration) {
        self.0.keys.mark_ready(generation);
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
        let generation = index.generation();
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

    pub fn all_live(&self, pushers: &Pushers, now: UnixSeconds) -> bool {
        self.0
            .keys
            .all_live(&self.0.interner, pushers.as_slice(), now)
    }
}
