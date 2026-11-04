use std::collections::BTreeMap;
use std::sync::Arc;

use cid::Cid;
use gix::ObjectId;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::{SmolStr, format_smolstr};
use jacquard_repo::mst::{NodeData, VerifiedWriteOp};
use jacquard_repo::{BlockStore, MemoryBlockStore, Mst};

use crate::{Address, Error, Store, dag_cbor_cid};

pub struct MstIndex {
    tip: Option<ObjectId>,
    tree: Mst<MemoryBlockStore>,
    /// Reachable node count at the last compaction.
    reachable_at_last_compaction: usize,
}

/// Compact once the in-memory store holds this many nodes beyond twice the reachable ones.
const COMPACTION_SLACK: usize = 4096;

fn empty_mst() -> Mst<MemoryBlockStore> {
    Mst::new(Arc::new(MemoryBlockStore::new()))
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

enum Step {
    /// A subtree whose keys all lie strictly between `after` and `before`.
    Node {
        cid: Cid,
        after: Option<Vec<u8>>,
        before: Option<Vec<u8>>,
    },
    Leaf(Vec<u8>, Cid),
}

pub(crate) async fn list_collection(
    tree: &Mst<MemoryBlockStore>,
    collection: &Nsid,
    after: Option<&Rkey>,
    limit: usize,
    reverse: bool,
) -> Result<Vec<(Rkey, Cid)>, Error> {
    let prefix = format!("{collection}/").into_bytes();
    let key_of = |rkey: &Rkey| [&prefix[..], rkey.as_str().as_bytes()].concat();
    // Keys in `[start, end)`. `<key>\0` is the smallest key above `<key>`.
    let (start, end) = match (after, reverse) {
        (Some(after), false) => (
            [key_of(after), vec![0]].concat(),
            format!("{collection}0").into_bytes(),
        ),
        (Some(after), true) => (prefix.clone(), key_of(after)),
        (None, _) => (prefix.clone(), format!("{collection}0").into_bytes()),
    };
    let overlaps = |after: &Option<Vec<u8>>, before: &Option<Vec<u8>>| {
        after.as_ref().is_none_or(|after| *after < end)
            && before.as_ref().is_none_or(|before| *before > start)
    };
    let mut records = Vec::new();
    let mut stack = vec![Step::Node {
        cid: tree.root().await?,
        after: None,
        before: None,
    }];
    while records.len() < limit
        && let Some(step) = stack.pop()
    {
        let (cid, after, before) = match step {
            Step::Leaf(key, cid) => {
                let rkey = std::str::from_utf8(&key[prefix.len()..])?;
                records.push((Rkey::new_owned(rkey)?, cid));
                continue;
            }
            Step::Node { cid, after, before } => (cid, after, before),
        };
        let bytes = tree
            .storage()
            .get(&cid)
            .await?
            .ok_or_else(|| Error::Inconsistent(format!("MST node {cid} missing")))?;
        let node: NodeData = serde_ipld_dagcbor::from_slice(&bytes)?;
        let mut steps = Vec::new();
        let mut lower = after;
        let mut subtree = node.left;
        let mut previous = Vec::new();
        for entry in node.entries {
            let mut key = previous
                .get(..entry.prefix_len as usize)
                .ok_or_else(|| Error::Inconsistent(format!("MST node {cid} has a bad prefix")))?
                .to_vec();
            key.extend_from_slice(&entry.key_suffix);
            previous.clone_from(&key);
            if let Some(cid) = subtree
                && overlaps(&lower, &Some(key.clone()))
            {
                steps.push(Step::Node {
                    cid,
                    after: lower,
                    before: Some(key.clone()),
                });
            }
            if start <= key && key < end {
                steps.push(Step::Leaf(key.clone(), entry.value));
            }
            subtree = entry.tree;
            lower = Some(key);
        }
        if let Some(cid) = subtree
            && overlaps(&lower, &before)
        {
            steps.push(Step::Node {
                cid,
                after: lower,
                before,
            });
        }
        // The stack pops last first.
        if reverse {
            stack.extend(steps);
        } else {
            stack.extend(steps.into_iter().rev());
        }
    }
    Ok(records)
}

impl Default for MstIndex {
    fn default() -> Self {
        Self {
            tip: None,
            tree: empty_mst(),
            reachable_at_last_compaction: 0,
        }
    }
}

impl MstIndex {
    pub fn tip(&self) -> Option<ObjectId> {
        self.tip
    }

    pub fn tree(&self) -> &Mst<MemoryBlockStore> {
        &self.tree
    }

    pub(crate) fn move_to_tip(&mut self, tip: Option<ObjectId>, tree: Mst<MemoryBlockStore>) {
        self.tip = tip;
        self.tree = tree;
    }

    /// Keep only the reachable nodes in memory.
    pub(crate) async fn drop_unreachable_nodes(&mut self) -> Result<(), Error> {
        if self.tree.storage().len() <= 2 * self.reachable_at_last_compaction + COMPACTION_SLACK {
            return Ok(());
        }
        let root = self.tree.persist().await?;
        let cids = self.tree.collect_node_cids().await?;
        let found = self.tree.storage().get_many(&cids).await?;
        let mut blocks = BTreeMap::new();
        for (cid, bytes) in cids.into_iter().zip(found) {
            blocks.insert(
                cid,
                bytes.ok_or_else(|| Error::Inconsistent(format!("MST node {cid} missing")))?,
            );
        }
        self.reachable_at_last_compaction = blocks.len();
        self.tree = Mst::load(
            Arc::new(MemoryBlockStore::new_from_blocks(blocks)),
            root,
            None,
        );
        Ok(())
    }

    pub async fn catch_up_to_tip(&mut self, store: &Store) -> Result<(), Error> {
        self.catch_up_to(store, store.tip()?).await
    }

    pub(crate) async fn catch_up_and_verify_against_signed_root(
        &mut self,
        store: &Store,
        parent: Option<(ObjectId, Cid)>,
    ) -> Result<(), Error> {
        let Some((parent, signed)) = parent else {
            *self = Self::default();
            return Ok(());
        };
        if self.catch_up_to(store, Some(parent)).await.is_ok() && self.tree.root().await? == signed
        {
            return Ok(());
        }
        *self = Self::default();
        self.catch_up_to(store, Some(parent)).await?;
        let rebuilt = self.tree.root().await?;
        if rebuilt != signed {
            return Err(Error::Inconsistent(format!(
                "records at {parent} have root {rebuilt}, its COMMIT signs {signed}"
            )));
        }
        Ok(())
    }

    async fn catch_up_to(&mut self, store: &Store, tip: Option<ObjectId>) -> Result<(), Error> {
        if tip == self.tip {
            return Ok(());
        }
        let Some(tip) = tip else {
            *self = Self::default();
            return Ok(());
        };
        if self.tip.is_none() {
            self.tree = empty_mst();
        }
        let changes = match store.changed_record_oids(self.tip, tip) {
            Ok(changes) => changes,
            // The indexed tip isn't in this repository: rebuild from the tree.
            Err(_) if self.tip.is_some() => {
                self.tree = empty_mst();
                store.changed_record_oids(None, tip)?
            }
            Err(error) => return Err(error),
        };
        let mut ops = Vec::new();
        for (address, blob) in changes {
            let cid = blob
                .map(|blob| Ok::<_, Error>(dag_cbor_cid(&store.git.read_blob(blob)?)))
                .transpose()?;
            let prev = self.tree.get(&mst_key(&address)).await?;
            ops.extend(write_op_between(&address, prev, cid));
        }
        let tree = self.tree.batch(&ops).await?;
        tree.persist().await?;
        self.move_to_tip(Some(tip), tree);
        self.drop_unreachable_nodes().await
    }
}
