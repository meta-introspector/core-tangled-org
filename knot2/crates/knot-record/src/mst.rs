use std::collections::BTreeMap;
use std::sync::Arc;

use bytes::Bytes;
use cid::Cid;
use futures::StreamExt;
use jacquard_repo::Mst;
use jacquard_repo::storage::MemoryBlockStore;

use crate::{RecordError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    pub root: Cid,
    pub nodes: BTreeMap<Cid, Bytes>,
}

pub fn empty() -> Mst<MemoryBlockStore> {
    Mst::new(Arc::new(MemoryBlockStore::new()))
}

async fn grow(
    tree: Mst<MemoryBlockStore>,
    pairs: &BTreeMap<String, Cid>,
) -> Result<Mst<MemoryBlockStore>> {
    futures::stream::iter(pairs)
        .fold(Ok(tree), |acc, (key, cid)| async move {
            acc?.add(key, *cid).await.map_err(RecordError::Block)
        })
        .await
}

pub async fn build(pairs: &BTreeMap<String, Cid>) -> Result<Tree> {
    let grown = grow(empty(), pairs).await?;
    let (root, nodes) = grown.collect_blocks().await.map_err(RecordError::Block)?;
    Ok(Tree { root, nodes })
}

pub async fn tree_of(pairs: &BTreeMap<String, Cid>) -> Result<Mst<MemoryBlockStore>> {
    grow(empty(), pairs).await
}

pub struct Applied<S> {
    pub tree: Mst<S>,
    pub diff: jacquard_repo::MstDiff,
}

pub async fn apply<S: jacquard_repo::storage::BlockStore + Sync + 'static>(
    before: &Mst<S>,
    ops: &[jacquard_repo::mst::VerifiedWriteOp],
) -> Result<Applied<S>> {
    let after = before.batch(ops).await?;
    let diff = before.diff(&after).await?;
    Ok(Applied { tree: after, diff })
}

pub async fn root<S: jacquard_repo::storage::BlockStore + Sync + 'static>(
    tree: &Mst<S>,
) -> Result<Cid> {
    tree.root().await.map_err(RecordError::Block)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jacquard_repo::mst::node::NodeData;

    fn keyed(entries: &[&str]) -> BTreeMap<String, Cid> {
        entries
            .iter()
            .map(|key| ((*key).to_owned(), crate::cid_of(b"leaf")))
            .collect()
    }

    fn key_at_depth(collection: &str, depth: usize, from: u64) -> String {
        (from..)
            .map(|n| format!("{collection}/{n}"))
            .find(|key| jacquard_repo::mst::util::layer_for_key(key) == depth)
            .expect("a sha-256 depth class is reachable by enumeration")
    }

    fn pass_through(tree: &Tree) -> usize {
        tree.nodes
            .values()
            .filter(|bytes| {
                let node = serde_ipld_dagcbor::from_slice::<NodeData>(bytes).unwrap();
                node.left.is_some() && node.entries.is_empty()
            })
            .count()
    }

    #[tokio::test]
    async fn the_builder_reproduces_the_root_from_the_pairs_alone() {
        let keys = keyed(&["alpha/1", "beta/2", "gamma/3", "delta/4"]);
        assert_eq!(build(&keys).await.unwrap(), build(&keys).await.unwrap());
    }

    #[tokio::test]
    async fn the_builder_emits_pass_through_nodes_at_skipped_layers() {
        let shallow = keyed(&[
            &key_at_depth("a", 0, 0),
            &key_at_depth("k", 4, 0),
            &key_at_depth("z", 0, 0),
        ]);
        assert!(
            pass_through(&build(&shallow).await.unwrap()) >= 1,
            "a builder that skips empty layers computes the wrong root"
        );
        let deep = keyed(&[
            &key_at_depth("aa", 0, 0),
            &key_at_depth("d8", 8, 0),
            &key_at_depth("zz", 0, 0),
        ]);
        assert!(
            pass_through(&build(&deep).await.unwrap()) >= 7,
            "a depth-eight key hangs below seven skipped layers"
        );
    }
}
