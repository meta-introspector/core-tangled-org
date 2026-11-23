use cid::Cid;
use gix::ObjectId;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::{SmolStr, format_smolstr};
use jacquard_repo::mst::VerifiedWriteOp;

use crate::mst;
use crate::{Address, Error, Store, dag_cbor_cid};

#[derive(Default)]
pub struct MstIndex {
    tip: Option<ObjectId>,
    tree: mst::Tree,
}

/// The MST key of a record: `<collection>/<rkey>`.
pub(crate) fn mst_key(address: &Address) -> SmolStr {
    format_smolstr!("{}/{}", address.collection, address.rkey.as_str())
}

pub(crate) fn write_op_between(
    address: &Address,
    prev: Option<Cid>,
    cid: Option<Cid>,
) -> Option<VerifiedWriteOp> {
    let key = mst_key(address);
    match (prev, cid) {
        (None, Some(cid)) => Some(VerifiedWriteOp::Create { key, cid }),
        (Some(prev), Some(cid)) if prev != cid => Some(VerifiedWriteOp::Update { key, cid, prev }),
        (Some(prev), None) => Some(VerifiedWriteOp::Delete { key, prev }),
        _ => None,
    }
}

pub(crate) fn list_collection(
    tree: &mst::Tree,
    collection: &Nsid,
    after: Option<&Rkey>,
    limit: usize,
    reverse: bool,
) -> Result<Vec<(Rkey, Cid)>, Error> {
    let prefix = format!("{collection}/");
    let key_of = |rkey: &Rkey| format!("{prefix}{}", rkey.as_str());
    // `/` + 1 is `0`, so `<collection>0` is the first key past the collection.
    let past = format!("{collection}0");
    // Keys in `[start, end)`. `<key>\0` is the smallest key above `<key>`.
    let (start, end) = match (after, reverse) {
        (Some(after), false) => (format!("{}\0", key_of(after)), past),
        (Some(after), true) => (prefix.clone(), key_of(after)),
        (None, _) => (prefix.clone(), past),
    };
    tree.range(&start, &end, limit, reverse)
        .into_iter()
        .map(|(key, cid)| Ok((Rkey::new_owned(&key[prefix.len()..])?, cid)))
        .collect()
}

impl MstIndex {
    pub fn tip(&self) -> Option<ObjectId> {
        self.tip
    }

    pub fn tree(&self) -> &mst::Tree {
        &self.tree
    }

    pub(crate) fn move_to_tip(&mut self, tip: Option<ObjectId>, tree: mst::Tree) {
        self.tip = tip;
        self.tree = tree;
    }

    pub fn catch_up_to_tip(&mut self, store: &Store) -> Result<(), Error> {
        self.catch_up_to(store, store.tip()?)
    }

    pub(crate) fn catch_up_and_verify_against_signed_root(
        &mut self,
        store: &Store,
        parent: Option<(ObjectId, Cid)>,
    ) -> Result<(), Error> {
        let Some((parent, signed)) = parent else {
            *self = Self::default();
            return Ok(());
        };
        if self.catch_up_to(store, Some(parent)).is_ok() && self.tree.root() == signed {
            return Ok(());
        }
        *self = Self::default();
        self.catch_up_to(store, Some(parent))?;
        let rebuilt = self.tree.root();
        if rebuilt != signed {
            return Err(Error::Inconsistent(format!(
                "records at {parent} have root {rebuilt}, its COMMIT signs {signed}"
            )));
        }
        Ok(())
    }

    fn catch_up_to(&mut self, store: &Store, tip: Option<ObjectId>) -> Result<(), Error> {
        if tip == self.tip {
            return Ok(());
        }
        let Some(tip) = tip else {
            *self = Self::default();
            return Ok(());
        };
        if self.tip.is_none() {
            self.tree = mst::Tree::default();
        }
        let changes = match store.changed_record_oids(self.tip, tip) {
            Ok(changes) => changes,
            // The indexed tip isn't in this repository: rebuild from the tree.
            Err(_) if self.tip.is_some() => {
                self.tree = mst::Tree::default();
                store.changed_record_oids(None, tip)?
            }
            Err(error) => return Err(error),
        };
        let mut tree = self.tree.clone();
        for (address, blob) in changes {
            let cid = blob
                .map(|blob| Ok::<_, Error>(dag_cbor_cid(&store.git.read_blob(blob)?)))
                .transpose()?;
            let prev = tree.get(&mst_key(&address));
            if let Some(op) = write_op_between(&address, prev, cid) {
                tree.write(&op)
                    .map_err(|mismatch| Error::Inconsistent(mismatch.to_string()))?;
            }
        }
        self.move_to_tip(Some(tip), tree);
        Ok(())
    }
}
