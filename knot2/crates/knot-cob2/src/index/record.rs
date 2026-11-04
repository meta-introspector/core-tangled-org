//! `cid → oid` index over every record version ever written, for serving historic blocks

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cid::Cid;
use gix::ObjectId;
use serde::{Deserialize, Serialize};

use crate::{Error, Store, dag_cbor_cid};

#[derive(Default, Serialize, Deserialize)]
pub struct RecordIndex {
    #[serde(with = "crate::oid::option")]
    tip: Option<ObjectId>,
    #[serde(with = "crate::oid::values")]
    entries: BTreeMap<Cid, ObjectId>,
}

impl RecordIndex {
    pub fn path(git_dir: &Path) -> PathBuf {
        git_dir.join("tangled.index.record")
    }

    pub fn load(path: &Path) -> Self {
        crate::load_sidecar(path).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), Error> {
        crate::save_sidecar(path, self)
    }

    pub fn caught_up(git_dir: &Path, store: &Store) -> Result<Self, Error> {
        let path = Self::path(git_dir);
        let mut index = Self::load(&path);
        let indexed = index.tip;
        index.catch_up_to_tip(store)?;
        if index.tip != indexed {
            index.save(&path)?;
        }
        Ok(index)
    }

    pub fn tip(&self) -> Option<ObjectId> {
        self.tip
    }

    pub fn get(&self, cid: &Cid) -> Option<ObjectId> {
        self.entries.get(cid).copied()
    }

    pub fn catch_up_to_tip(&mut self, store: &Store) -> Result<(), Error> {
        let catchup = store.commits_after(self.tip)?;
        if catchup.indexed_tip_not_in_chain {
            self.entries.clear();
        }
        for step in &catchup.steps {
            for (_, blob) in store.changed_record_oids(step.parent, step.id)? {
                let Some(blob) = blob else { continue };
                self.entries
                    .insert(dag_cbor_cid(&store.git.read_blob(blob)?), blob);
            }
        }
        self.tip = catchup.tip;
        Ok(())
    }
}
