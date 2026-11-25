use std::collections::BTreeMap;

use knot_cob::{
    ChangePayload, Checkpoint, Evaluate, HistoryModel, KnotAuthored, SnapshotStride, StateSize,
};
use knot_types::{ActorId, ContributionPolicy, OwnerDid, RepoDid, RepoName, RepoRkey, UnixSeconds};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    pub owner: OwnerDid,
    pub rkey: RepoRkey,
    pub name: RepoName,
    pub repo: RepoDid,
    pub created_at: UnixSeconds,
    #[serde(default)]
    pub policy: ContributionPolicy,
    #[serde(default)]
    pub fostered: bool,
    #[serde(default)]
    pub retired_at: Option<UnixSeconds>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    pub owner: OwnerDid,
    pub repo: RepoDid,
    pub policy: ContributionPolicy,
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
    Deregister(RepoRef),
    SetPolicy(Policy),
    Retired(Retired),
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
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Registry {
    records: BTreeMap<RepoDid, RepoRecord>,
    aliases: BTreeMap<OwnerDid, BTreeMap<RepoRkey, RepoDid>>,
}

impl Registry {
    fn resolve(&self, owner: &OwnerDid, rkey: &RepoRkey) -> Option<&RepoDid> {
        self.aliases.get(owner)?.get(rkey)
    }

    pub fn record_of(&self, repo: &RepoDid) -> Option<&RepoRecord> {
        self.records.get(repo)
    }

    fn len(&self) -> usize {
        self.records.len()
    }

    fn register(mut self, registration: Registration) -> Self {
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

    fn deregister(self, target: RepoRef) -> Self {
        match self.resolve(&target.owner, &target.rkey).cloned() {
            Some(repo) => self.drop_repo(&repo),
            None => self,
        }
    }

    fn set_policy(mut self, change: Policy) -> Self {
        if let Some(record) = self
            .records
            .get_mut(&change.repo)
            .filter(|record| record.owner == change.owner)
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

    fn initial() -> Registry {
        Registry::default()
    }

    fn apply(state: Registry, change: RegistryChange, _author: &ActorId) -> Registry {
        match change {
            RegistryChange::Register(registration) => state.register(registration),
            RegistryChange::Rename(rename) => state.rename(rename),
            RegistryChange::Deregister(target) => state.deregister(target),
            RegistryChange::SetPolicy(policy) => state.set_policy(policy),
            RegistryChange::Retired(change) => state.retire(change),
        }
    }
}

impl Checkpoint for RepoRegistryCob {
    const SNAPSHOT_STRIDE: SnapshotStride = SnapshotStride::new(256);

    fn checkpoint_size(state: &Registry) -> StateSize {
        StateSize::new(state.len())
    }
}
