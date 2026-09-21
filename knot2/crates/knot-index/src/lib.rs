mod consent;
mod coverage;
mod error;
mod intern;
mod projections;
mod social;

pub use consent::{
    Acceptance, AcceptanceGrace, AcceptanceTtl, Acceptances, Answer, CollaborationConsent,
    Consents, Freshness, MemberConsent, Read, Reading,
};
pub use coverage::{Coverage, Resolved};
pub use error::IndexError;
pub use knot_types::OfferedKey;
pub use social::{SocialEntry, SocialEntryState, SocialGuard, SocialResidencyBytes};

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use knot_cob::{ChangePayload, CobId, CobStore};
use knot_cobs::{
    BlocklistChange, BlocklistCob, CollaboratorsChange, CollaboratorsCob, MembersChange,
    MembersCob, RegistryChange, RepoRef, RepoRegistryCob,
};
pub use knot_cobs::{EffectiveSince, Entry, EntryState, Offer};
use knot_git::{Layout, Repo};
use knot_resource::StructureBytes;
use knot_types::{
    AccountDid, ClonePath, OwnerDid, RecordAddress, RecordCollection, RepoDid, RepoPolicy,
    RepoRkey, SubjectNumber, TypeName, UnixSeconds,
};
use tokio::sync::watch;

use consent::ConsentProjection;
use intern::{Interner, RepoKey};
use projections::{
    CollaboratorsProjection, GrantSetProjection, KeyProjection, Provenance, RegistryProjection,
};

knot_types::scalar_newtype! {
    pub struct IndexGeneration(u64);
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
    invited: Vec<AccountDid>,
    hosted: HostedCoverage,
}

struct Seats {
    grants: Vec<AccountDid>,
    invited: Vec<AccountDid>,
}

enum Folded {
    Seated(Seats),
    Pending,
    Unreadable,
}

impl Folded {
    fn into_seats(self) -> Option<Seats> {
        match self {
            Folded::Seated(seats) => Some(seats),
            Folded::Pending | Folded::Unreadable => None,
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
    collaborators: CollaboratorsProjection,
    registry: RegistryProjection,
    social: social::SocialProjection,
    keys: KeyProjection,
    consents: ConsentProjection,
    freshness: Freshness,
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
            collaborators: CollaboratorsProjection::new(),
            registry: RegistryProjection::new(),
            social: social::SocialProjection::new(SocialResidencyBytes::DEFAULT),
            keys: KeyProjection::new(budget),
            consents: ConsentProjection::new(),
            freshness: Freshness::DEFAULT,
            unreadable: scc::HashSet::new(),
            generation: AtomicU64::new(0),
            generations: watch::Sender::new(IndexGeneration::new(0)),
        }
    }

    pub fn with_freshness(mut self, freshness: Freshness) -> Self {
        self.freshness = freshness;
        self
    }

    pub fn with_social_residency(mut self, residency: SocialResidencyBytes) -> Self {
        self.social = social::SocialProjection::new(residency);
        self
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

    fn unreadable_repo(&self, repo: &RepoDid) -> bool {
        self.interner
            .repo(repo)
            .is_some_and(|repo| self.unreadable.contains_sync(&repo))
    }

    pub fn refresh_members(&self) -> Result<(), IndexError> {
        let meta = Repo::open(&self.meta_path)?;
        let store = CobStore::new(&meta);
        match store.list::<MembersCob>()?.as_slice() {
            [] => self.members.reset(),
            [object] => self.members.refresh(&self.interner, &store, *object)?,
            many => {
                return Err(IndexError::Ambiguous {
                    type_name: MembersChange::type_name(),
                    count: many.len(),
                });
            }
        }
        self.consents
            .retain_scope(consent::Scope::Membership, |key| {
                self.members.conditional(key)
            });
        self.bump_generation();
        Ok(())
    }

    pub fn refresh_blocklist(&self) -> Result<(), IndexError> {
        let meta = Repo::open(&self.meta_path)?;
        let store = CobStore::new(&meta);
        match store.list::<BlocklistCob>()?.as_slice() {
            [] => self.blocklist.reset(),
            [object] => self.blocklist.refresh(&self.interner, &store, *object)?,
            many => {
                return Err(IndexError::Ambiguous {
                    type_name: BlocklistChange::type_name(),
                    count: many.len(),
                });
            }
        }
        self.bump_generation();
        Ok(())
    }

    pub fn refresh_registry(&self) -> Result<(), IndexError> {
        self.registry_refresh()
            .inspect_err(|_| self.registry.warm())
    }

    fn registry_refresh(&self) -> Result<(), IndexError> {
        let meta = Repo::open(&self.meta_path)?;
        let store = CobStore::new(&meta);
        let evacuated = match store.list::<RepoRegistryCob>()?.as_slice() {
            [] => self.registry.reset(&self.interner),
            [object] => self.registry.refresh(&self.interner, &store, *object)?,
            many => {
                return Err(IndexError::Ambiguous {
                    type_name: RegistryChange::type_name(),
                    count: many.len(),
                });
            }
        };
        evacuated.iter().for_each(|repo| {
            if let Some(key) = self.interner.repo(repo) {
                self.collaborators.drop_repo(key);
                self.social.drop_repo(key);
                self.consents.forget_repo(key);
                self.unreadable.remove_sync(&key);
            }
        });
        self.bump_generation();
        Ok(())
    }

    pub fn ensure_collaborators(&self, repo: &RepoDid) -> Result<(), IndexError> {
        if self.collaborators.is_folded(&self.interner, repo) {
            return Ok(());
        }
        self.refresh_collaborators(repo)
    }

    pub fn refresh_collaborators(&self, repo: &RepoDid) -> Result<(), IndexError> {
        let repo_key = self.interner.intern_repo(repo);
        self.fold_collaborators(repo, repo_key)
            .inspect(|()| {
                self.unreadable.remove_sync(&repo_key);
            })
            .inspect_err(|_| {
                let _ = self.unreadable.insert_sync(repo_key);
            })
    }

    fn fold_collaborators(&self, repo: &RepoDid, repo_key: RepoKey) -> Result<(), IndexError> {
        let git = self.layout.open(repo)?;
        let store = CobStore::new(&git);
        match store.list::<CollaboratorsCob>()?.as_slice() {
            [] => self.collaborators.mark_repo_empty(repo_key),
            [object] => {
                self.collaborators
                    .refresh_repo(&self.interner, &store, repo_key, *object)?
            }
            many => {
                return Err(IndexError::Ambiguous {
                    type_name: CollaboratorsChange::type_name(),
                    count: many.len(),
                });
            }
        }
        self.consents
            .retain_scope(consent::Scope::Collaboration(repo_key), |key| {
                self.collaborators.conditional(repo_key, key)
            });
        self.bump_generation();
        Ok(())
    }

    pub fn ensure_social(&self, repo: &RepoDid) -> Result<(), IndexError> {
        if self.social.is_folded(&self.interner, repo) {
            return Ok(());
        }
        let git = self.layout.open(repo)?;
        let store = CobStore::new(&git);
        let repo_key = self.interner.intern_repo(repo);
        if self.social.ensure_repo(&self.interner, &store, repo_key)? {
            self.bump_generation();
        }
        Ok(())
    }

    pub fn guard_social(&self, repo: &RepoDid) -> Result<SocialGuard<'_>, IndexError> {
        let guard = self.social.guard(self.interner.intern_repo(repo));
        self.ensure_social(repo).map(|()| guard)
    }

    pub fn refresh_social(&self, repo: &RepoDid) -> Result<(), IndexError> {
        let git = self.layout.open(repo)?;
        let store = CobStore::new(&git);
        let repo_key = self.interner.intern_repo(repo);
        self.social
            .refresh_repo(&self.interner, &store, repo_key)
            .inspect(|()| self.bump_generation())
    }

    pub fn refresh_social_object(
        &self,
        repo: &RepoDid,
        type_name: &TypeName,
        object: CobId,
    ) -> Result<(), IndexError> {
        let git = self.layout.open(repo)?;
        let store = CobStore::new(&git);
        let repo_key = self.interner.intern_repo(repo);
        self.social
            .refresh_object(&self.interner, &store, repo_key, type_name, object)
            .inspect(|()| self.bump_generation())
    }

    pub fn social_object_at(
        &self,
        repo: &RepoDid,
        address: &RecordAddress,
    ) -> Resolved<Option<CobId>> {
        self.social.object_at(&self.interner, repo, address)
    }

    pub fn social_address_of(
        &self,
        repo: &RepoDid,
        object: CobId,
    ) -> Resolved<Option<RecordAddress>> {
        self.social.address_of(&self.interner, repo, object)
    }

    pub fn social_of_kind(
        &self,
        repo: &RepoDid,
        collection: &RecordCollection,
    ) -> Resolved<Vec<CobId>> {
        self.social.of_kind(&self.interner, repo, collection)
    }

    pub fn social_children_of(
        &self,
        repo: &RepoDid,
        parent: &RecordAddress,
    ) -> Resolved<Vec<CobId>> {
        self.social.children_of(&self.interner, repo, parent)
    }

    pub fn social_latest_child(
        &self,
        repo: &RepoDid,
        parent: &RecordAddress,
        collection: &RecordCollection,
    ) -> Resolved<Option<RecordAddress>> {
        self.social
            .latest_child(&self.interner, repo, parent, collection)
    }

    pub fn social_live_reaction(
        &self,
        repo: &RepoDid,
        subject: &RecordAddress,
        actor: &AccountDid,
        kind: knot_cobs::ReactionKind,
    ) -> Resolved<Option<CobId>> {
        self.social
            .reaction_of(&self.interner, repo, subject, actor, kind)
    }

    pub fn social_labels_of(
        &self,
        repo: &RepoDid,
        subject: &RecordAddress,
    ) -> Resolved<std::collections::BTreeMap<knot_cobs::DefRef, Vec<knot_cobs::OperandValue>>>
    {
        self.social.labels_of(&self.interner, repo, subject)
    }

    pub fn social_entries(&self, repo: &RepoDid) -> Resolved<Vec<SocialEntry>> {
        self.social.entries(&self.interner, repo)
    }

    pub fn next_subject_number(
        &self,
        repo: &RepoDid,
        collection: &RecordCollection,
    ) -> Resolved<Option<SubjectNumber>> {
        self.social
            .highest_number(&self.interner, repo, collection)
            .map(social::next_number)
    }

    pub fn social_structure(&self, repo: &RepoDid) -> Resolved<StructureBytes> {
        self.social.structure(&self.interner, repo)
    }

    pub fn social_serving_bytes(&self, repo: &RepoDid) -> Resolved<StructureBytes> {
        self.social.serving_bytes(&self.interner, repo)
    }

    pub fn social_serving_bytes_of(
        &self,
        repo: &RepoDid,
        object: CobId,
    ) -> Resolved<Option<StructureBytes>> {
        self.social.serving_bytes_of(&self.interner, repo, object)
    }

    pub fn effective_member(&self, did: &AccountDid) -> Resolved<bool> {
        self.member_state(did)
            .map(|state| state.is_some_and(EntryState::is_effective))
    }

    pub fn member_state(&self, did: &AccountDid) -> Resolved<Option<EntryState>> {
        self.members.slot(&self.interner, did, Provenance::state)
    }

    pub fn member_entries(&self) -> Resolved<Vec<(AccountDid, Entry)>> {
        self.member_entries_where(|_| true)
    }

    pub fn member_entries_where(
        &self,
        keep: impl Fn(EntryState) -> bool,
    ) -> Resolved<Vec<(AccountDid, Entry)>> {
        self.members.entries_where(&self.interner, keep)
    }

    pub fn effective_members(&self) -> Resolved<Vec<AccountDid>> {
        self.members
            .subjects_where(&self.interner, EntryState::is_effective)
    }

    pub fn is_blocked(&self, did: &AccountDid) -> Resolved<bool> {
        self.blocklist
            .slot(&self.interner, did, Provenance::state)
            .map(|state| state.is_some())
    }

    pub fn blocked(&self) -> Resolved<Vec<AccountDid>> {
        self.blocklist.subjects_where(&self.interner, |_| true)
    }

    pub fn effective_collaborator(&self, repo: &RepoDid, did: &AccountDid) -> Resolved<bool> {
        self.collaborator_state(repo, did)
            .map(|state| state.is_some_and(EntryState::is_effective))
    }

    pub fn collaborator_state(
        &self,
        repo: &RepoDid,
        did: &AccountDid,
    ) -> Resolved<Option<EntryState>> {
        self.collaborators
            .slot(&self.interner, repo, did, Provenance::state)
    }

    pub fn collaborator_entries(&self, repo: &RepoDid) -> Resolved<Vec<(AccountDid, Entry)>> {
        self.collaborator_entries_where(repo, |_| true)
    }

    pub fn collaborator_entries_where(
        &self,
        repo: &RepoDid,
        keep: impl Fn(EntryState) -> bool,
    ) -> Resolved<Vec<(AccountDid, Entry)>> {
        self.collaborators.entries_where(&self.interner, repo, keep)
    }

    pub fn effective_collaborators(&self, repo: &RepoDid) -> Resolved<Vec<AccountDid>> {
        self.collaborators
            .subjects_where(&self.interner, repo, EntryState::is_effective)
    }

    pub fn invited_collaborators(&self, repo: &RepoDid) -> Resolved<Vec<AccountDid>> {
        self.collaborators
            .subjects_where(&self.interner, repo, |state| {
                matches!(state, EntryState::Invited)
            })
    }

    pub fn any_invited_collaborator(&self) -> bool {
        self.collaborators.any_invited()
    }

    pub fn consents(&self) -> Consents<'_> {
        Consents(self)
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

    pub fn owner_of(&self, repo: &RepoDid) -> Resolved<Option<OwnerDid>> {
        self.registry.owner_of(&self.interner, repo)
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
                let folded: Vec<Folded> = self
                    .hosted_repos()
                    .iter()
                    .map(|repo| self.seats_of(repo))
                    .collect();
                let hosted = HostedCoverage::over(
                    folded
                        .iter()
                        .filter(|repo| matches!(repo, Folded::Pending))
                        .count(),
                );
                let (grants, invited) = folded.into_iter().filter_map(Folded::into_seats).fold(
                    (Vec::new(), Vec::new()),
                    |(mut grants, mut invited), seats| {
                        grants.extend(seats.grants);
                        invited.extend(seats.invited);
                        (grants, invited)
                    },
                );
                Resolved::Ready(Granted {
                    subjects: sorted(grants),
                    invited: sorted(invited),
                    hosted,
                })
            }
        }
    }

    fn seats_of(&self, repo: &RepoDid) -> Folded {
        match (
            self.owner_of(repo),
            self.effective_collaborators(repo),
            self.invited_collaborators(repo),
        ) {
            (Resolved::Ready(owner), Resolved::Ready(granted), Resolved::Ready(invited)) => {
                Folded::Seated(Seats {
                    grants: owner
                        .map(AccountDid::from)
                        .into_iter()
                        .chain(granted)
                        .collect(),
                    invited,
                })
            }
            _ if self.unreadable_repo(repo) => Folded::Unreadable,
            _ => Folded::Pending,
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
        let vouched: Vec<AccountDid> = granted
            .invited
            .into_iter()
            .filter(|did| {
                pushers.binary_search(did).is_err() && index.keys.on_file(&index.interner, did)
            })
            .collect();
        let members = index.effective_members().map(|members| {
            let outside: Vec<AccountDid> = members
                .into_iter()
                .filter(|did| {
                    pushers.binary_search(did).is_err() && vouched.binary_search(did).is_err()
                })
                .collect();
            let (unread, due): (Vec<AccountDid>, Vec<AccountDid>) = index
                .due_among(&outside, now, against)
                .into_iter()
                .partition(|did| !index.keys.on_file(&index.interner, did));
            let due = due
                .into_iter()
                .chain(index.due_among(&vouched, now, against))
                .collect();
            let kept = pushers
                .iter()
                .chain(vouched.iter())
                .cloned()
                .chain(outside)
                .collect();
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
