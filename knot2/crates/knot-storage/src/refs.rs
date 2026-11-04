use std::collections::HashSet;

use knot_types::{BranchName, Oid, RefName, RefTransition, UnixSeconds};

use crate::{RefEpoch, RefGeneration, StorageError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefRecord {
    pub name: RefName,
    pub target: Oid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadRef {
    pub name: BranchName,
    pub target: Oid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflogUpdate {
    pub name: RefName,
    pub old: Option<Oid>,
    pub new: Oid,
    pub seconds: UnixSeconds,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefUpdate {
    Create { name: RefName, new: Oid },
    Update { name: RefName, old: Oid, new: Oid },
    Delete { name: RefName, old: Oid },
}

impl RefUpdate {
    pub fn name(&self) -> &RefName {
        match self {
            RefUpdate::Create { name, .. }
            | RefUpdate::Update { name, .. }
            | RefUpdate::Delete { name, .. } => name,
        }
    }

    pub fn transition(&self) -> RefTransition {
        match self {
            RefUpdate::Create { new, .. } => RefTransition::Create { new: *new },
            RefUpdate::Update { old, new, .. } => RefTransition::Advance {
                old: *old,
                new: *new,
            },
            RefUpdate::Delete { old, .. } => RefTransition::Delete { old: *old },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefClass {
    Public,
    Cob,
    Checkpoint,
    Hidden,
    Atproto,
    Tngl,
}

impl RefClass {
    pub const ALL: [RefClass; 6] = [
        RefClass::Public,
        RefClass::Cob,
        RefClass::Checkpoint,
        RefClass::Hidden,
        RefClass::Atproto,
        RefClass::Tngl,
    ];

    pub fn of(name: &RefName) -> RefClass {
        RefClass::of_revspec(name.as_str())
    }

    pub fn of_revspec(raw: &str) -> RefClass {
        let rest = raw.strip_prefix("refs/").unwrap_or(raw);
        match rest.split('/').next().unwrap_or(rest) {
            "cobs" => RefClass::Cob,
            "cob-checkpoints" => RefClass::Checkpoint,
            "hidden" => RefClass::Hidden,
            "atproto" => RefClass::Atproto,
            "tngl" => RefClass::Tngl,
            _ => RefClass::Public,
        }
    }

    pub fn namespace(self) -> Option<&'static str> {
        match self {
            RefClass::Public => None,
            RefClass::Cob => Some("refs/cobs"),
            RefClass::Checkpoint => Some("refs/cob-checkpoints"),
            RefClass::Hidden => Some("refs/hidden"),
            RefClass::Atproto => Some("refs/atproto"),
            RefClass::Tngl => Some("refs/tngl"),
        }
    }

    pub fn is_public(self) -> bool {
        match self {
            RefClass::Public => true,
            RefClass::Cob
            | RefClass::Checkpoint
            | RefClass::Hidden
            | RefClass::Atproto
            | RefClass::Tngl => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdvertScope {
    Upload,
    Receive,
}

pub trait RefStore: Send + Sync {
    fn find(&self, name: &RefName) -> Result<Option<Oid>, StorageError>;

    fn list(&self) -> Result<Vec<RefRecord>, StorageError>;

    fn advertised(&self, scope: AdvertScope) -> Result<Vec<RefRecord>, StorageError>;

    fn update(&self, updates: &[RefUpdate]) -> Result<RefGeneration, crate::RefUpdateError>;

    fn head(&self) -> Result<Option<HeadRef>, StorageError>;

    fn set_head(&self, branch: &BranchName) -> Result<(), StorageError>;

    fn default_branch(&self) -> Result<BranchName, StorageError>;

    fn reflogs(&self, since: Option<UnixSeconds>) -> Result<Vec<ReflogUpdate>, StorageError>;

    fn cache_token(&self) -> (RefEpoch, RefGeneration);

    fn retained_oids(
        &self,
        since: UnixSeconds,
        classes: &[RefClass],
    ) -> Result<HashSet<Oid>, StorageError> {
        retained_from_reflogs(self, since, classes)
    }
}

fn retained_from_reflogs<S: RefStore + ?Sized>(
    store: &S,
    since: UnixSeconds,
    classes: &[RefClass],
) -> Result<HashSet<Oid>, StorageError> {
    let mut oids: HashSet<Oid> = store
        .list()?
        .into_iter()
        .filter(|record| classes.contains(&RefClass::of(&record.name)))
        .map(|record| record.target)
        .collect();
    store.reflogs(Some(since))?.into_iter().for_each(|update| {
        oids.insert(update.new);
        oids.extend(update.old);
    });
    Ok(oids)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct StubRefs {
        refs: Vec<RefRecord>,
        reflogs: Vec<ReflogUpdate>,
    }

    impl RefStore for StubRefs {
        fn find(&self, name: &RefName) -> Result<Option<Oid>, StorageError> {
            Ok(self
                .refs
                .iter()
                .find(|record| record.name == *name)
                .map(|record| record.target))
        }

        fn list(&self) -> Result<Vec<RefRecord>, StorageError> {
            Ok(self.refs.clone())
        }

        fn advertised(&self, _scope: AdvertScope) -> Result<Vec<RefRecord>, StorageError> {
            self.list()
        }

        fn update(&self, _updates: &[RefUpdate]) -> Result<RefGeneration, crate::RefUpdateError> {
            Ok(RefGeneration::new(0))
        }

        fn head(&self) -> Result<Option<HeadRef>, StorageError> {
            Ok(None)
        }

        fn set_head(&self, _branch: &BranchName) -> Result<(), StorageError> {
            Ok(())
        }

        fn default_branch(&self) -> Result<BranchName, StorageError> {
            Ok(BranchName::new("main").unwrap())
        }

        fn reflogs(&self, since: Option<UnixSeconds>) -> Result<Vec<ReflogUpdate>, StorageError> {
            Ok(self
                .reflogs
                .iter()
                .filter(|update| since.is_none_or(|since| update.seconds >= since))
                .cloned()
                .collect())
        }

        fn cache_token(&self) -> (RefEpoch, RefGeneration) {
            (RefEpoch::new(0), RefGeneration::new(0))
        }
    }

    fn oid(hex: &str) -> Oid {
        Oid::from_hex(hex).unwrap()
    }

    fn name(raw: &str) -> RefName {
        RefName::new(raw).unwrap()
    }

    #[test]
    fn oids_should_be_unioned_w_class_tips_n_reflog_hist() {
        let store = StubRefs {
            refs: vec![
                RefRecord {
                    name: name("refs/heads/main"),
                    target: oid("1111111111111111111111111111111111111111"),
                },
                RefRecord {
                    name: name("refs/cobs/org.tangled.graph.issue/2"),
                    target: oid("2222222222222222222222222222222222222222"),
                },
                RefRecord {
                    name: name("refs/hidden/feature"),
                    target: oid("3333333333333333333333333333333333333333"),
                },
            ],
            reflogs: vec![
                ReflogUpdate {
                    name: name("refs/heads/main"),
                    old: Some(oid("4444444444444444444444444444444444444444")),
                    new: oid("1111111111111111111111111111111111111111"),
                    seconds: UnixSeconds::new(200),
                },
                ReflogUpdate {
                    name: name("refs/hidden/feature"),
                    old: None,
                    new: oid("6666666666666666666666666666666666666666"),
                    seconds: UnixSeconds::new(200),
                },
            ],
        };

        let retained = store
            .retained_oids(UnixSeconds::new(100), &[RefClass::Public, RefClass::Cob])
            .unwrap();

        assert_eq!(
            retained,
            HashSet::from([
                oid("1111111111111111111111111111111111111111"),
                oid("2222222222222222222222222222222222222222"),
                oid("4444444444444444444444444444444444444444"),
                oid("6666666666666666666666666666666666666666"),
            ]),
            "in: reflog history, class tips that are kept for whatever reason. out: entires older than bound, hidden tips."
        );
    }

    #[test]
    fn ref_store_dyn_callable() {
        let store: &dyn RefStore = &StubRefs {
            refs: Vec::new(),
            reflogs: Vec::new(),
        };
        assert_eq!(store.list().unwrap(), Vec::new());
        assert_eq!(store.find(&name("refs/heads/main")).unwrap(), None);
    }

    #[test]
    fn update_errors_state_ref_and_reason() {
        let error = crate::RefUpdateError::Rejected {
            name: name("refs/heads/main"),
            reason: "directory/file conflict".to_string(),
        };
        assert_eq!(
            error.to_string(),
            "refs/heads/main rejected: directory/file conflict"
        );
        let conflict = crate::RefUpdateError::CasConflict {
            name: name("refs/tags/v1"),
        };
        assert_eq!(
            conflict.to_string(),
            "refs/tags/v1 moved after was read, update is therefore stale"
        );
    }
}
