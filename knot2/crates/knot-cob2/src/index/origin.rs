use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Included, Unbounded};
use std::path::{Path, PathBuf};

use gix::ObjectId;
use jacquard_common::types::datetime::Datetime;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use serde::{Deserialize, Serialize};

use crate::{Address, Error, Store};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    #[serde(with = "crate::oid")]
    pub commit: ObjectId,
    #[serde(with = "seconds")]
    pub time: Datetime,
    #[serde(with = "crate::oid")]
    pub blob: ObjectId,
}

#[derive(Default, Serialize, Deserialize)]
pub struct OriginIndex {
    #[serde(with = "crate::oid::option")]
    tip: Option<ObjectId>,
    #[serde(with = "grouped")]
    entries: BTreeMap<Address, Origin>,
}

mod seconds {
    use jacquard_common::types::datetime::Datetime;
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(time: &Datetime, serializer: S) -> Result<S::Ok, S::Error> {
        time.timestamp().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Datetime, D::Error> {
        let seconds = i64::deserialize(deserializer)?;
        let time = chrono::DateTime::from_timestamp(seconds, 0)
            .ok_or_else(|| D::Error::custom("timestamp out of range"))?;
        Ok(Datetime::new(time.fixed_offset()))
    }
}

mod grouped {
    use std::collections::BTreeMap;

    use jacquard_common::types::nsid::Nsid;
    use jacquard_common::types::recordkey::Rkey;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::Origin;
    use crate::Address;

    pub fn serialize<S: Serializer>(
        entries: &BTreeMap<Address, Origin>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut groups: Vec<(&Nsid, Vec<(&Rkey, &Origin)>)> = Vec::new();
        for (address, origin) in entries {
            match groups.last_mut() {
                Some((collection, rows)) if **collection == address.collection => {
                    rows.push((&address.rkey, origin))
                }
                _ => groups.push((&address.collection, vec![(&address.rkey, origin)])),
            }
        }
        groups.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<Address, Origin>, D::Error> {
        Ok(
            Vec::<(Nsid, Vec<(Rkey, Origin)>)>::deserialize(deserializer)?
                .into_iter()
                .flat_map(|(collection, rows)| {
                    rows.into_iter()
                        .map(move |(rkey, origin)| (Address::new(collection.clone(), rkey), origin))
                })
                .collect(),
        )
    }
}

impl OriginIndex {
    pub fn path(git_dir: &Path) -> PathBuf {
        git_dir.join("tangled.index.origin")
    }

    pub fn load(path: &Path) -> Self {
        crate::load_sidecar(path).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), Error> {
        crate::save_sidecar(path, self)
    }

    pub fn get(&self, address: &Address) -> Option<&Origin> {
        self.entries.get(address)
    }

    pub fn list_in_collection_after<'a>(
        &'a self,
        collection: &'a Nsid,
        after: Option<&Rkey>,
    ) -> impl Iterator<Item = (&'a Address, &'a Origin)> {
        // "-" is the lowest valid rkey.
        let lower = match after {
            Some(rkey) => Excluded(Address::new(collection.clone(), rkey.clone())),
            None => Included(Address::new(collection.clone(), Rkey::raw("-".into()))),
        };
        self.entries
            .range((lower, Unbounded))
            .take_while(move |(address, _)| address.collection == *collection)
    }

    pub fn catch_up_to_tip(&mut self, store: &Store) -> Result<(), Error> {
        let catchup = store.commits_after(self.tip)?;
        if catchup.indexed_tip_not_in_chain {
            self.entries.clear();
        }
        for step in &catchup.steps {
            for (address, blob) in store.changed_record_oids(step.parent, step.id)? {
                let Some(blob) = blob else {
                    self.entries.remove(&address);
                    continue;
                };
                self.entries.entry(address).or_insert_with(|| Origin {
                    commit: step.id,
                    time: crate::datetime_from_git_time(step.time),
                    blob,
                });
            }
        }
        self.tip = catchup.tip;
        Ok(())
    }

    pub fn verify_matches_tip(&self, store: &Store) -> Result<(), Error> {
        let tip = store.tip()?;
        if self.tip != tip {
            return Err(Error::Drift("origins aren't at the tip".into()));
        }
        let records = match tip {
            Some(tip) => store.record_oids_at(tip)?,
            None => Vec::new(),
        };
        let actual: BTreeSet<&Address> = records.iter().map(|(address, _)| address).collect();
        match self.entries.keys().eq(actual.iter().copied()) {
            true => Ok(()),
            false => Err(Error::Drift(format!(
                "{} origins indexed, {} record paths at the tip",
                self.entries.len(),
                actual.len()
            ))),
        }
    }
}
