use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use knot_cob::{
    ChangePayload, Checkpoint, CheckpointedWriter, CobError, CobHome, CobStore, Evaluate,
    HistoryModel, KnotAuthored, SnapshotStride, StateSize,
};
use knot_runtime::Signer;
use knot_types::{
    ActorId, ChangeId, CobId, ContributionPolicy, OwnerDid, RepoDid, RepoName, RepoRkey,
    ServiceDid, UnixSeconds, Visibility,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WireRegistration")]
pub struct Registration {
    pub owner: OwnerDid,
    pub rkey: RepoRkey,
    pub name: RepoName,
    pub repo: RepoDid,
    pub created_at: UnixSeconds,
    policy: ContributionPolicy,
    pub fostered: bool,
    pub retired_at: Option<UnixSeconds>,
    visibility: Visibility,
    pub spindle: Option<ServiceDid>,
}

#[derive(Deserialize)]
struct WireRegistration {
    owner: OwnerDid,
    rkey: RepoRkey,
    name: RepoName,
    repo: RepoDid,
    created_at: UnixSeconds,
    #[serde(default)]
    policy: ContributionPolicy,
    #[serde(default)]
    fostered: bool,
    #[serde(default)]
    retired_at: Option<UnixSeconds>,
    #[serde(default)]
    visibility: Visibility,
    #[serde(default)]
    spindle: Option<ServiceDid>,
}

impl From<WireRegistration> for Registration {
    fn from(wire: WireRegistration) -> Self {
        Self {
            fostered: wire.fostered,
            retired_at: wire.retired_at,
            ..Self::new(
                wire.owner,
                wire.rkey,
                wire.name,
                wire.repo,
                wire.created_at,
                wire.policy,
                wire.visibility,
                wire.spindle,
            )
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationField {
    Owner,
    Rkey,
    Name,
    CreatedAt,
    Policy,
    Fostered,
    Visibility,
}

impl fmt::Display for RegistrationField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(match self {
            Self::Owner => "owner",
            Self::Rkey => "rkey",
            Self::Name => "name",
            Self::CreatedAt => "createdAt",
            Self::Policy => "contributionPolicy",
            Self::Fostered => "fostered",
            Self::Visibility => "visibility",
        })
    }
}

impl Registration {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        owner: OwnerDid,
        rkey: RepoRkey,
        name: RepoName,
        repo: RepoDid,
        created_at: UnixSeconds,
        policy: ContributionPolicy,
        visibility: Visibility,
        spindle: Option<ServiceDid>,
    ) -> Self {
        // private is collaborators-only whatever policy says
        let policy = match visibility {
            Visibility::Private => ContributionPolicy::Collaborators,
            Visibility::Public => policy,
        };
        Self {
            owner,
            rkey,
            name,
            repo,
            created_at,
            policy,
            fostered: false,
            retired_at: None,
            visibility,
            spindle,
        }
    }

    pub fn policy(&self) -> ContributionPolicy {
        self.policy
    }

    pub fn visibility(&self) -> Visibility {
        self.visibility
    }

    pub fn with_visibility(self, visibility: Visibility) -> Self {
        Self {
            fostered: self.fostered,
            retired_at: self.retired_at,
            ..Self::new(
                self.owner,
                self.rkey,
                self.name,
                self.repo,
                self.created_at,
                self.policy,
                visibility,
                self.spindle,
            )
        }
    }

    fn diverges_from(&self, record: &RepoRecord) -> Option<RegistrationField> {
        [
            (record.owner != self.owner, RegistrationField::Owner),
            (record.rkey != self.rkey, RegistrationField::Rkey),
            (record.name != self.name, RegistrationField::Name),
            (
                record.created_at != self.created_at,
                RegistrationField::CreatedAt,
            ),
            (record.policy != self.policy, RegistrationField::Policy),
            (
                record.fostered != self.fostered,
                RegistrationField::Fostered,
            ),
            (
                record.visibility != self.visibility,
                RegistrationField::Visibility,
            ),
            // no spindle because SetSpindle moves it and a re-register shouldn't conflict on it
        ]
        .into_iter()
        .find_map(|(moved, field)| moved.then_some(field))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    pub owner: OwnerDid,
    pub repo: RepoDid,
    pub policy: ContributionPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spindle {
    pub owner: OwnerDid,
    pub repo: RepoDid,
    pub spindle: Option<ServiceDid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publish {
    pub owner: OwnerDid,
    pub repo: RepoDid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rename {
    pub owner: OwnerDid,
    pub rkey: RepoRkey,
    pub name: RepoName,
    pub repo: RepoDid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoRef {
    pub owner: OwnerDid,
    pub rkey: RepoRkey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deregistration {
    pub owner: OwnerDid,
    pub rkey: RepoRkey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted: Option<RepoDid>,
}

impl From<RepoRef> for Deregistration {
    fn from(target: RepoRef) -> Self {
        Self {
            owner: target.owner,
            rkey: target.rkey,
            deleted: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Retired {
    pub owner: OwnerDid,
    pub rkey: RepoRkey,
    pub repo: RepoDid,
    pub at: UnixSeconds,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", content = "data", rename_all = "snake_case")]
pub enum RegistryChange {
    Register(Registration),
    Rename(Rename),
    Deregister(Deregistration),
    SetPolicy(Policy),
    Retired(Retired),
    SetSpindle(Spindle),
    Publish(Publish),
}

impl ChangePayload for RegistryChange {
    const TYPE: &'static str = "org.tangled.knot.repoRegistry";
}

impl KnotAuthored for RegistryChange {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoRecord {
    pub owner: OwnerDid,
    pub rkey: RepoRkey,
    pub name: RepoName,
    pub created_at: UnixSeconds,
    #[serde(default)]
    pub policy: ContributionPolicy,
    #[serde(default)]
    pub fostered: bool,
    #[serde(default)]
    pub retired_at: Option<UnixSeconds>,
    #[serde(default)]
    pub visibility: Visibility,
    #[serde(default)]
    pub spindle: Option<ServiceDid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Registry {
    records: BTreeMap<RepoDid, RepoRecord>,
    aliases: BTreeMap<OwnerDid, BTreeMap<RepoRkey, RepoDid>>,
    #[serde(default)]
    deleted: BTreeSet<RepoDid>,
}

impl Registry {
    pub fn resolve(&self, owner: &OwnerDid, rkey: &RepoRkey) -> Option<&RepoDid> {
        self.aliases.get(owner)?.get(rkey)
    }

    pub fn record_of(&self, repo: &RepoDid) -> Option<&RepoRecord> {
        self.records.get(repo)
    }

    pub fn was_deleted(&self, repo: &RepoDid) -> bool {
        self.deleted.contains(repo)
    }

    pub fn deleted_repos(&self) -> impl Iterator<Item = &RepoDid> {
        self.deleted.iter()
    }

    pub fn owner_of(&self, repo: &RepoDid) -> Option<OwnerDid> {
        self.records.get(repo).map(|record| record.owner.clone())
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn records(&self) -> impl Iterator<Item = (&RepoDid, &RepoRecord)> {
        self.records.iter()
    }

    pub fn aliases(&self) -> impl Iterator<Item = (&OwnerDid, &RepoRkey, &RepoDid)> {
        self.aliases
            .iter()
            .flat_map(|(owner, names)| names.iter().map(move |(rkey, repo)| (owner, rkey, repo)))
    }

    fn canonical_holder(&self, owner: &OwnerDid, rkey: &RepoRkey) -> Option<&RepoDid> {
        let holder = self.resolve(owner, rkey)?;
        self.records
            .get(holder)
            .filter(|record| record.rkey == *rkey)
            .map(|_| holder)
    }

    fn register(mut self, registration: Registration) -> Self {
        if self.was_deleted(&registration.repo) {
            return self;
        }
        self = self.drop_repo(&registration.repo);
        self = self.steal_alias(&registration.owner, &registration.rkey, &registration.repo);
        self.aliases
            .entry(registration.owner.clone())
            .or_default()
            .insert(registration.rkey.clone(), registration.repo.clone());
        self.records.insert(
            registration.repo,
            RepoRecord {
                owner: registration.owner,
                rkey: registration.rkey,
                name: registration.name,
                created_at: registration.created_at,
                policy: registration.policy,
                fostered: registration.fostered,
                retired_at: registration.retired_at,
                visibility: registration.visibility,
                spindle: registration.spindle,
            },
        );
        self
    }

    fn rename(mut self, rename: Rename) -> Self {
        match self.records.get(&rename.repo) {
            Some(record) if record.owner == rename.owner => {}
            _ => return self,
        }
        self = self.steal_alias(&rename.owner, &rename.rkey, &rename.repo);
        self.aliases
            .entry(rename.owner.clone())
            .or_default()
            .insert(rename.rkey.clone(), rename.repo.clone());
        if let Some(record) = self.records.get_mut(&rename.repo) {
            record.rkey = rename.rkey;
            record.name = rename.name;
        }
        self
    }

    fn deregister(mut self, change: Deregistration) -> Self {
        let Some(repo) = self.resolve(&change.owner, &change.rkey).cloned() else {
            return self;
        };
        if let Some(deleted) = change.deleted {
            if deleted != repo {
                return self;
            }
            self.deleted.insert(deleted);
        }
        self.drop_repo(&repo)
    }

    fn owned_record_mut(&mut self, repo: &RepoDid, owner: &OwnerDid) -> Option<&mut RepoRecord> {
        self.records
            .get_mut(repo)
            .filter(|record| record.owner == *owner)
    }

    fn set_policy(mut self, change: Policy) -> Self {
        if let Some(record) = self
            .owned_record_mut(&change.repo, &change.owner)
            .filter(|record| record.visibility == Visibility::Public)
        {
            record.policy = change.policy;
        }
        self
    }

    fn retire(mut self, change: Retired) -> Self {
        if let Some(record) = self
            .records
            .get_mut(&change.repo)
            .filter(|record| record.owner == change.owner)
        {
            let at = match record.retired_at {
                Some(existing) => existing.max(change.at),
                None => change.at,
            };
            record.retired_at = Some(at);
        }
        self
    }

    fn set_spindle(mut self, change: Spindle) -> Self {
        if let Some(record) = self.owned_record_mut(&change.repo, &change.owner) {
            record.spindle = change.spindle;
        }
        self
    }

    // the policy stays collaborators, the owner can open it up once the repo is public
    fn publish(mut self, change: Publish) -> Self {
        if let Some(record) = self.owned_record_mut(&change.repo, &change.owner) {
            record.visibility = Visibility::Public;
        }
        self
    }

    fn steal_alias(mut self, owner: &OwnerDid, rkey: &RepoRkey, target: &RepoDid) -> Self {
        match self.resolve(owner, rkey).cloned() {
            Some(holder) if holder != *target => {
                let canonical = self
                    .records
                    .get(&holder)
                    .is_some_and(|record| record.rkey == *rkey);
                if canonical {
                    self.drop_repo(&holder)
                } else {
                    if let Some(names) = self.aliases.get_mut(owner) {
                        names.remove(rkey);
                    }
                    self.prune_empty_owners()
                }
            }
            _ => self,
        }
    }

    fn drop_repo(mut self, repo: &RepoDid) -> Self {
        self.records.remove(repo);
        self.aliases
            .values_mut()
            .for_each(|names| names.retain(|_, holder| holder != repo));
        self.prune_empty_owners()
    }

    fn prune_empty_owners(mut self) -> Self {
        self.aliases.retain(|_, names| !names.is_empty());
        self
    }
}

pub struct RepoRegistryCob;

impl Evaluate for RepoRegistryCob {
    type State = Registry;
    type Change = RegistryChange;

    const HISTORY: HistoryModel = HistoryModel::Linear;

    fn initial() -> Self::State {
        Registry::default()
    }

    fn apply(state: Self::State, change: Self::Change, _author: &ActorId) -> Self::State {
        match change {
            RegistryChange::Register(registration) => state.register(registration),
            RegistryChange::Rename(rename) => state.rename(rename),
            RegistryChange::Deregister(target) => state.deregister(target),
            RegistryChange::SetPolicy(policy) => state.set_policy(policy),
            RegistryChange::Retired(change) => state.retire(change),
            RegistryChange::SetSpindle(spindle) => state.set_spindle(spindle),
            RegistryChange::Publish(change) => state.publish(change),
        }
    }
}

impl Checkpoint for RepoRegistryCob {
    const SNAPSHOT_STRIDE: SnapshotStride = SnapshotStride::new(256);
    fn checkpoint_size(state: &Self::State) -> StateSize {
        StateSize::new(state.len() + state.deleted.len())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error(transparent)]
    Cob(#[from] CobError),
    #[error("no repo is registered at {owner}/{rkey}")]
    NotRegistered { owner: OwnerDid, rkey: RepoRkey },
    #[error("record key {owner}/{rkey} resolves to {found}, expected {expected}")]
    RepoMismatch {
        owner: OwnerDid,
        rkey: RepoRkey,
        expected: RepoDid,
        found: RepoDid,
    },
    #[error("repo {repo} is already registered as {owner}/{rkey} with another {field}")]
    AlreadyRegistered {
        repo: RepoDid,
        owner: OwnerDid,
        rkey: RepoRkey,
        field: RegistrationField,
    },
    #[error("record key {owner}/{rkey} is canonical key of {existing}")]
    RkeyTaken {
        owner: OwnerDid,
        rkey: RepoRkey,
        existing: RepoDid,
    },
    #[error("this repo was deleted and its did can't be reused")]
    RepoDeleted,
    #[error("repo {repo} isn't hosted on this knot")]
    NotHosted { repo: RepoDid },
    #[error("repo {repo} is private, so only collaborators contribute")]
    PrivatePolicy { repo: RepoDid },
    #[error("repo {repo} is no longer registered to {expected}")]
    OwnerMoved { repo: RepoDid, expected: OwnerDid },
}

fn owned_record<'a>(
    registry: &'a Registry,
    repo: &RepoDid,
    owner: &OwnerDid,
) -> Result<&'a RepoRecord, RegistryError> {
    let record = registry
        .record_of(repo)
        .ok_or_else(|| RegistryError::NotHosted { repo: repo.clone() })?;
    (record.owner == *owner)
        .then_some(record)
        .ok_or_else(|| RegistryError::OwnerMoved {
            repo: repo.clone(),
            expected: owner.clone(),
        })
}

fn unclaimed_rkey(
    registry: &Registry,
    owner: &OwnerDid,
    rkey: &RepoRkey,
    repo: &RepoDid,
) -> Result<(), RegistryError> {
    match registry.canonical_holder(owner, rkey) {
        Some(holder) if holder != repo => Err(RegistryError::RkeyTaken {
            owner: owner.clone(),
            rkey: rkey.clone(),
            existing: holder.clone(),
        }),
        _ => Ok(()),
    }
}

pub fn register_repo(
    store: &CobStore,
    home: &CobHome,
    object: CobId,
    registration: Registration,
    signer: &dyn Signer,
    timestamp: UnixSeconds,
) -> Result<Option<ChangeId>, RegistryError> {
    store.update_maybe_checkpointed::<RepoRegistryCob, RegistryError>(
        home,
        object,
        signer,
        timestamp,
        |registry| {
            if registry.was_deleted(&registration.repo) {
                return Err(RegistryError::RepoDeleted);
            }
            unclaimed_rkey(
                registry,
                &registration.owner,
                &registration.rkey,
                &registration.repo,
            )?;
            match registry
                .record_of(&registration.repo)
                .map(|record| (record, registration.diverges_from(record)))
            {
                Some((record, Some(field))) => Err(RegistryError::AlreadyRegistered {
                    repo: registration.repo.clone(),
                    owner: record.owner.clone(),
                    rkey: record.rkey.clone(),
                    field,
                }),
                Some((_, None)) => Ok(None),
                None => Ok(Some(RegistryChange::Register(registration.clone()))),
            }
        },
    )
}

pub fn rename_repo(
    store: &CobStore,
    home: &CobHome,
    object: CobId,
    rename: Rename,
    signer: &dyn Signer,
    timestamp: UnixSeconds,
) -> Result<Option<ChangeId>, RegistryError> {
    store.update_maybe_checkpointed::<RepoRegistryCob, RegistryError>(
        home,
        object,
        signer,
        timestamp,
        |registry| {
            let record = owned_record(registry, &rename.repo, &rename.owner)?;
            if record.rkey == rename.rkey && record.name == rename.name {
                return Ok(None);
            }
            unclaimed_rkey(registry, &rename.owner, &rename.rkey, &rename.repo)?;
            Ok(Some(RegistryChange::Rename(rename.clone())))
        },
    )
}

pub fn deregister_repo(
    store: &CobStore,
    home: &CobHome,
    object: CobId,
    target: RepoRef,
    expected: RepoDid,
    signer: &dyn Signer,
    timestamp: UnixSeconds,
) -> Result<ChangeId, RegistryError> {
    remove_repo(
        store,
        home,
        object,
        target.into(),
        &expected,
        signer,
        timestamp,
    )
}

pub fn mark_repo_deleted(
    store: &CobStore,
    home: &CobHome,
    object: CobId,
    target: RepoRef,
    expected: RepoDid,
    signer: &dyn Signer,
    timestamp: UnixSeconds,
) -> Result<ChangeId, RegistryError> {
    let change = Deregistration {
        deleted: Some(expected.clone()),
        ..target.into()
    };
    remove_repo(store, home, object, change, &expected, signer, timestamp)
}

fn remove_repo(
    store: &CobStore,
    home: &CobHome,
    object: CobId,
    change: Deregistration,
    expected: &RepoDid,
    signer: &dyn Signer,
    timestamp: UnixSeconds,
) -> Result<ChangeId, RegistryError> {
    store.update_with_checkpointed::<RepoRegistryCob, RegistryError>(
        home,
        object,
        signer,
        timestamp,
        |registry| match registry.resolve(&change.owner, &change.rkey) {
            None => Err(RegistryError::NotRegistered {
                owner: change.owner.clone(),
                rkey: change.rkey.clone(),
            }),
            Some(found) if found != expected => Err(RegistryError::RepoMismatch {
                owner: change.owner.clone(),
                rkey: change.rkey.clone(),
                expected: expected.clone(),
                found: found.clone(),
            }),
            Some(_) => Ok(RegistryChange::Deregister(change.clone())),
        },
    )
}

pub fn set_repo_policy(
    store: &CobStore,
    home: &CobHome,
    object: CobId,
    change: Policy,
    signer: &dyn Signer,
    timestamp: UnixSeconds,
    writer: Option<&mut CheckpointedWriter<RepoRegistryCob>>,
) -> Result<Option<ChangeId>, RegistryError> {
    store.update_maybe_checkpointed_using::<RepoRegistryCob, RegistryError>(
        home,
        object,
        signer,
        timestamp,
        writer,
        |registry| {
            let record = owned_record(registry, &change.repo, &change.owner)?;
            if record.visibility == Visibility::Private {
                return Err(RegistryError::PrivatePolicy {
                    repo: change.repo.clone(),
                });
            }
            Ok((record.policy != change.policy).then(|| RegistryChange::SetPolicy(change.clone())))
        },
    )
}

pub fn retire_repo(
    store: &CobStore,
    home: &CobHome,
    object: CobId,
    change: Retired,
    signer: &dyn Signer,
    timestamp: UnixSeconds,
) -> Result<Option<ChangeId>, RegistryError> {
    store.update_maybe_checkpointed::<RepoRegistryCob, RegistryError>(
        home,
        object,
        signer,
        timestamp,
        |registry| {
            let record = owned_record(registry, &change.repo, &change.owner)?;
            match record.retired_at {
                Some(existing) if existing >= change.at => Ok(None),
                _ => Ok(Some(RegistryChange::Retired(change.clone()))),
            }
        },
    )
}

pub fn set_repo_spindle(
    store: &CobStore,
    home: &CobHome,
    object: CobId,
    change: Spindle,
    signer: &dyn Signer,
    timestamp: UnixSeconds,
    writer: Option<&mut CheckpointedWriter<RepoRegistryCob>>,
) -> Result<Option<ChangeId>, RegistryError> {
    store.update_maybe_checkpointed_using::<RepoRegistryCob, RegistryError>(
        home,
        object,
        signer,
        timestamp,
        writer,
        |registry| {
            let record = owned_record(registry, &change.repo, &change.owner)?;
            Ok((record.spindle != change.spindle)
                .then(|| RegistryChange::SetSpindle(change.clone())))
        },
    )
}

pub fn publish_repo(
    store: &CobStore,
    home: &CobHome,
    object: CobId,
    change: Publish,
    signer: &dyn Signer,
    timestamp: UnixSeconds,
) -> Result<Option<ChangeId>, RegistryError> {
    store.update_maybe_checkpointed::<RepoRegistryCob, RegistryError>(
        home,
        object,
        signer,
        timestamp,
        |registry| {
            let record = owned_record(registry, &change.repo, &change.owner)?;
            Ok((record.visibility == Visibility::Private)
                .then(|| RegistryChange::Publish(change.clone())))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(suffix: &str) -> OwnerDid {
        OwnerDid::new(format!("did:plc:{suffix}")).unwrap()
    }

    fn repo(suffix: &str) -> RepoDid {
        RepoDid::new(format!("did:plc:{suffix}")).unwrap()
    }

    fn rkey(value: &str) -> RepoRkey {
        RepoRkey::new(value).unwrap()
    }

    fn name(value: &str) -> RepoName {
        RepoName::new(value).unwrap()
    }

    fn register(owner_id: &str, key: &str, repo_id: &str, at: i64) -> RegistryChange {
        RegistryChange::Register(Registration {
            owner: owner(owner_id),
            rkey: rkey(key),
            name: name(key),
            repo: repo(repo_id),
            created_at: UnixSeconds::new(at),
            policy: ContributionPolicy::default(),
            fostered: false,
            retired_at: None,
            visibility: Visibility::default(),
            spindle: None,
        })
    }

    fn rename(owner_id: &str, key: &str, repo_id: &str) -> RegistryChange {
        RegistryChange::Rename(Rename {
            owner: owner(owner_id),
            rkey: rkey(key),
            name: name(key),
            repo: repo(repo_id),
        })
    }

    fn deregister(owner_id: &str, key: &str) -> RegistryChange {
        RegistryChange::Deregister(
            RepoRef {
                owner: owner(owner_id),
                rkey: rkey(key),
            }
            .into(),
        )
    }

    fn retired(owner_id: &str, key: &str, repo_id: &str, at: i64) -> RegistryChange {
        RegistryChange::Retired(Retired {
            owner: owner(owner_id),
            rkey: rkey(key),
            repo: repo(repo_id),
            at: UnixSeconds::new(at),
        })
    }

    fn fold(changes: Vec<RegistryChange>) -> Registry {
        let author = ActorId::from_secp256k1(&[0x02; 33]);
        changes
            .into_iter()
            .fold(RepoRegistryCob::initial(), |state, change| {
                RepoRegistryCob::apply(state, change, &author)
            })
    }

    #[test]
    fn old_readers_still_decode_an_intentional_deletion_as_a_deregistration() {
        #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(tag = "op", content = "data", rename_all = "snake_case")]
        enum LegacyChange {
            Deregister(RepoRef),
        }

        let target = RepoRef {
            owner: owner("nel"),
            rkey: rkey("anemone"),
        };
        let legacy = LegacyChange::Deregister(target.clone());
        let plain = serde_ipld_dagcbor::to_vec(&legacy).unwrap();
        assert_eq!(deregister("nel", "anemone").encode().unwrap(), plain);

        let deleted = RegistryChange::Deregister(Deregistration {
            deleted: Some(repo("squid")),
            ..target.into()
        });
        let encoded = deleted.encode().unwrap();
        assert_eq!(
            serde_ipld_dagcbor::from_slice::<LegacyChange>(&encoded).unwrap(),
            legacy
        );
        assert_eq!(RegistryChange::decode(&encoded).unwrap(), deleted);
    }

    #[test]
    fn register_maps_owner_and_rkey_to_a_repo() {
        let state = fold(vec![register("nel", "anemone", "squid", 5)]);
        assert_eq!(
            state.resolve(&owner("nel"), &rkey("anemone")),
            Some(&repo("squid"))
        );
        let record = state.record_of(&repo("squid")).unwrap();
        assert_eq!(record.owner, owner("nel"));
        assert_eq!(record.rkey, rkey("anemone"));
        assert_eq!(record.name, name("anemone"));
        assert_eq!(record.created_at, UnixSeconds::new(5));
    }

    #[test]
    fn re_register_replaces_the_repo_under_an_rkey() {
        let state = fold(vec![
            register("nel", "anemone", "squid", 1),
            register("nel", "anemone", "limpet", 2),
        ]);
        assert_eq!(
            state.resolve(&owner("nel"), &rkey("anemone")),
            Some(&repo("limpet"))
        );
        assert!(
            state.record_of(&repo("squid")).is_none(),
            "repo whose canonical rkey is taken by later register is dropped wholesale"
        );
        assert_eq!(state.len(), 1);
    }

    #[test]
    fn rename_retains_the_prior_rkey_as_an_alias() {
        let state = fold(vec![
            register("nel", "anemone", "squid", 1),
            rename("nel", "barnacle", "squid"),
        ]);
        assert_eq!(
            state.resolve(&owner("nel"), &rkey("barnacle")),
            Some(&repo("squid")),
            "new rkey resolves"
        );
        assert_eq!(
            state.resolve(&owner("nel"), &rkey("anemone")),
            Some(&repo("squid")),
            "prior rkey keeps resolving as an alias"
        );
        let record = state.record_of(&repo("squid")).unwrap();
        assert_eq!(record.rkey, rkey("barnacle"));
        assert_eq!(record.name, name("barnacle"));
        assert_eq!(state.len(), 1);
    }

    #[test]
    fn rename_of_an_unregistered_repo_is_a_no_op() {
        let registered = fold(vec![register("nel", "anemone", "squid", 1)]);
        let after = fold(vec![
            register("nel", "anemone", "squid", 1),
            rename("nel", "barnacle", "conch"),
        ]);
        assert_eq!(after, registered);
    }

    #[test]
    fn rename_under_a_mismatched_owner_is_a_no_op() {
        let registered = fold(vec![register("nel", "anemone", "squid", 1)]);
        let after = fold(vec![
            register("nel", "anemone", "squid", 1),
            rename("olaren", "barnacle", "squid"),
        ]);
        assert_eq!(after, registered);
    }

    #[test]
    fn deregister_by_any_alias_removes_the_repo_and_every_alias() {
        let state = fold(vec![
            register("nel", "anemone", "squid", 1),
            rename("nel", "barnacle", "squid"),
            deregister("nel", "anemone"),
            deregister("nel", "anemone"),
        ]);
        assert_eq!(state.resolve(&owner("nel"), &rkey("anemone")), None);
        assert_eq!(state.resolve(&owner("nel"), &rkey("barnacle")), None);
        assert!(state.is_empty(), "replaying a deregister is a no-op");
        assert_eq!(state, Registry::default());
    }

    #[test]
    fn a_later_change_steals_a_stale_alias_but_keeps_the_victim_canonical() {
        let state = fold(vec![
            register("nel", "anemone", "squid", 1),
            rename("nel", "barnacle", "squid"),
            register("nel", "anemone", "whelk", 2),
        ]);
        assert_eq!(
            state.resolve(&owner("nel"), &rkey("anemone")),
            Some(&repo("whelk")),
            "later register wins stale alias"
        );
        assert_eq!(
            state.resolve(&owner("nel"), &rkey("barnacle")),
            Some(&repo("squid")),
            "victim keeps its canonical rkey"
        );
        assert_eq!(state.len(), 2);
    }

    #[test]
    fn owner_of_resolves_through_the_record_with_later_register_precedence() {
        let unique = fold(vec![
            register("nel", "anemone", "squid", 1),
            register("nel", "barnacle", "whelk", 2),
        ]);
        assert_eq!(unique.owner_of(&repo("squid")), Some(owner("nel")));
        assert_eq!(
            unique.record_of(&repo("squid")).unwrap().rkey,
            rkey("anemone")
        );
        assert_eq!(unique.owner_of(&repo("conch")), None);

        let moved = fold(vec![
            register("nel", "anemone", "squid", 1),
            register("olaren", "fork", "squid", 2),
        ]);
        assert_eq!(
            moved.owner_of(&repo("squid")),
            Some(owner("olaren")),
            "linear causal order gives later register deterministic precedence"
        );
        assert_eq!(
            moved.resolve(&owner("nel"), &rkey("anemone")),
            None,
            "re-register under a new owner drops old owner's aliases"
        );
    }

    #[test]
    fn change_payload_roundtrips_through_dag_cbor() {
        [
            register("nel", "anemone", "squid", 5),
            rename("nel", "barnacle", "squid"),
            deregister("nel", "anemone"),
            RegistryChange::SetPolicy(Policy {
                owner: owner("nel"),
                repo: repo("squid"),
                policy: ContributionPolicy::Anyone,
            }),
        ]
        .into_iter()
        .for_each(|change| {
            let bytes = change.encode().unwrap();
            assert_eq!(RegistryChange::decode(&bytes).unwrap(), change);
        });
    }

    #[test]
    fn a_registration_written_before_the_policy_field_still_applies() {
        #[derive(Serialize)]
        struct Before<'a> {
            owner: &'a str,
            rkey: &'a str,
            name: &'a str,
            repo: &'a str,
            created_at: i64,
        }

        #[derive(Serialize)]
        #[serde(tag = "op", content = "data", rename_all = "snake_case")]
        enum BeforeChange<'a> {
            Register(Before<'a>),
        }

        let bytes = serde_ipld_dagcbor::to_vec(&BeforeChange::Register(Before {
            owner: "did:plc:nel",
            rkey: "anemone",
            name: "anemone",
            repo: "did:plc:squid",
            created_at: 5,
        }))
        .unwrap();
        let decoded = RegistryChange::decode(&bytes)
            .expect("Change from before this field existed still applies");
        let state = fold(vec![decoded]);
        assert_eq!(
            state.record_of(&repo("squid")).unwrap().policy,
            ContributionPolicy::Anyone,
            "repositories registered before this field existed take Anyone, like every policy nobody chose"
        );
        assert_eq!(
            state.record_of(&repo("squid")).unwrap().visibility,
            Visibility::Public,
            "Repository registered before visibility existed stays public"
        );
    }

    #[test]
    fn a_private_registration_sticks_and_a_public_repeat_conflicts() {
        let RegistryChange::Register(plain) = register("nel", "anemone", "squid", 5) else {
            unreachable!()
        };
        let private = plain.with_visibility(Visibility::Private);
        let state = fold(vec![RegistryChange::Register(private.clone())]);
        assert_eq!(
            state.record_of(&repo("squid")).unwrap().visibility,
            Visibility::Private
        );
        let public = private.with_visibility(Visibility::Public);
        assert_eq!(
            public.diverges_from(state.record_of(&repo("squid")).unwrap()),
            Some(RegistrationField::Visibility)
        );
    }

    #[test]
    fn a_private_repo_is_collaborators_only_however_it_is_built_or_decoded() {
        let RegistryChange::Register(plain) = register("nel", "anemone", "squid", 5) else {
            unreachable!()
        };
        let open = Registration::new(
            plain.owner.clone(),
            plain.rkey.clone(),
            plain.name.clone(),
            plain.repo.clone(),
            plain.created_at,
            ContributionPolicy::Anyone,
            Visibility::Private,
            None,
        );
        assert_eq!(open.policy(), ContributionPolicy::Collaborators);
        let bytes = serde_ipld_dagcbor::to_vec(&RegistryChange::Register(Registration {
            policy: ContributionPolicy::Anyone,
            visibility: Visibility::Private,
            ..plain
        }))
        .unwrap();
        let Ok(RegistryChange::Register(decoded)) = RegistryChange::decode(&bytes) else {
            panic!("a registration decodes")
        };
        assert_eq!(decoded.policy(), ContributionPolicy::Collaborators);
        let state = fold(vec![
            RegistryChange::Register(decoded),
            RegistryChange::SetPolicy(Policy {
                owner: owner("nel"),
                repo: repo("squid"),
                policy: ContributionPolicy::Anyone,
            }),
        ]);
        assert_eq!(
            state.record_of(&repo("squid")).unwrap().policy,
            ContributionPolicy::Collaborators
        );
    }

    #[test]
    fn publishing_opens_only_the_owners_private_repo_and_keeps_its_policy() {
        let RegistryChange::Register(plain) = register("nel", "anemone", "squid", 5) else {
            unreachable!()
        };
        let publish = |by: &str| {
            RegistryChange::Publish(Publish {
                owner: owner(by),
                repo: repo("squid"),
            })
        };
        let private = RegistryChange::Register(plain.with_visibility(Visibility::Private));
        let state = fold(vec![private.clone(), publish("olaren")]);
        assert_eq!(
            state.record_of(&repo("squid")).unwrap().visibility,
            Visibility::Private,
            "someone else's publish leaves the repo private"
        );
        let state = fold(vec![private, publish("nel")]);
        let record = state.record_of(&repo("squid")).unwrap();
        assert_eq!(record.visibility, Visibility::Public);
        assert_eq!(record.policy, ContributionPolicy::Collaborators);
        let bytes = serde_ipld_dagcbor::to_vec(&publish("nel")).unwrap();
        assert_eq!(RegistryChange::decode(&bytes).unwrap(), publish("nel"));
    }

    #[test]
    fn a_registration_carries_its_spindle_and_another_one_isnt_a_conflict() {
        let spindle = ServiceDid::new("did:web:ci.test").unwrap();
        let RegistryChange::Register(plain) = register("nel", "anemone", "squid", 5) else {
            unreachable!()
        };
        let named = Registration {
            spindle: Some(spindle.clone()),
            ..plain.clone()
        };
        let state = fold(vec![RegistryChange::Register(named)]);
        let record = state.record_of(&repo("squid")).unwrap();
        assert_eq!(record.spindle, Some(spindle));
        assert_eq!(plain.diverges_from(record), None);
    }

    #[test]
    fn only_the_owner_moves_the_policy_and_a_repeat_doesnt_write_a_change() {
        let registered = || {
            RegistryChange::Register(Registration {
                owner: owner("nel"),
                rkey: rkey("anemone"),
                name: name("anemone"),
                repo: repo("squid"),
                created_at: UnixSeconds::new(5),
                policy: ContributionPolicy::Members,
                fostered: false,
                retired_at: None,
                visibility: Visibility::default(),
                spindle: None,
            })
        };
        let opened = fold(vec![
            registered(),
            RegistryChange::SetPolicy(Policy {
                owner: owner("nel"),
                repo: repo("squid"),
                policy: ContributionPolicy::Anyone,
            }),
        ]);
        assert_eq!(
            opened.record_of(&repo("squid")).unwrap().policy,
            ContributionPolicy::Anyone
        );
        let stranger = fold(vec![
            registered(),
            RegistryChange::SetPolicy(Policy {
                owner: owner("olaren"),
                repo: repo("squid"),
                policy: ContributionPolicy::Anyone,
            }),
        ]);
        assert_eq!(
            stranger.record_of(&repo("squid")).unwrap().policy,
            ContributionPolicy::Members,
            "Fold answers to the owner the registry has on file, not to what the change claims"
        );
    }

    #[test]
    fn retire_records_acked_at_and_keeps_latest() {
        let state = fold(vec![
            register("nel", "anemone", "squid", 1),
            retired("nel", "anemone", "squid", 10),
        ]);
        assert_eq!(
            state.record_of(&repo("squid")).unwrap().retired_at,
            Some(UnixSeconds::new(10))
        );

        let later = fold(vec![
            register("nel", "anemone", "squid", 1),
            retired("nel", "anemone", "squid", 10),
            retired("nel", "anemone", "squid", 20),
        ]);
        assert_eq!(
            later.record_of(&repo("squid")).unwrap().retired_at,
            Some(UnixSeconds::new(20)),
            "a later ack wins"
        );

        let stale = fold(vec![
            register("nel", "anemone", "squid", 1),
            retired("nel", "anemone", "squid", 20),
            retired("nel", "anemone", "squid", 5),
        ]);
        assert_eq!(
            stale.record_of(&repo("squid")).unwrap().retired_at,
            Some(UnixSeconds::new(20)),
            "an old ack can't retire a fresh shadow"
        );
    }

    #[test]
    fn retire_under_mismatched_owner_is_no_op() {
        let state = fold(vec![
            register("nel", "anemone", "squid", 1),
            retired("olaren", "anemone", "squid", 10),
        ]);
        assert_eq!(
            state.record_of(&repo("squid")).unwrap().retired_at,
            None,
            "only the owner on file can retire"
        );
    }

    #[test]
    fn registration_before_retired_field_still_applies() {
        #[derive(Serialize)]
        struct Before<'a> {
            owner: &'a str,
            rkey: &'a str,
            name: &'a str,
            repo: &'a str,
            created_at: i64,
            policy: ContributionPolicy,
            fostered: bool,
        }

        #[derive(Serialize)]
        #[serde(tag = "op", content = "data", rename_all = "snake_case")]
        enum BeforeChange<'a> {
            Register(Before<'a>),
        }

        let bytes = serde_ipld_dagcbor::to_vec(&BeforeChange::Register(Before {
            owner: "did:plc:nel",
            rkey: "anemone",
            name: "anemone",
            repo: "did:plc:squid",
            created_at: 5,
            policy: ContributionPolicy::Collaborators,
            fostered: false,
        }))
        .unwrap();
        let decoded = RegistryChange::decode(&bytes)
            .expect("Change from before this field existed still applies");
        let state = fold(vec![decoded]);
        assert_eq!(
            state.record_of(&repo("squid")).unwrap().retired_at,
            None,
            "a repo registered before this field existed isn't retired"
        );
    }
}
