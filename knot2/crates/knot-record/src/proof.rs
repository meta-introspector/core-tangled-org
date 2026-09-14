use bytes::Bytes;
use cid::Cid;
use futures::{StreamExt, TryStreamExt};
use jacquard_repo::mst::{NodeEntry, VerifiedWriteOp};
use jacquard_repo::storage::{BlockStore, MemoryBlockStore};
use jacquard_repo::{Mst, MstDiff};
use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;

use crate::{RecordError, Result};
use knot_types::MstKey;

pub async fn covering_blocks<S: BlockStore + Sync + 'static>(
    before: &Mst<S>,
    after: &Mst<S>,
    diff: &MstDiff,
) -> Result<BTreeMap<Cid, Bytes>> {
    let covered = futures::stream::iter(mutated_keys(diff))
        .then(|key| async move {
            let (below_before, above_before) = around(before.clone(), &key, None, None).await?;
            let (below_after, above_after) = around(after.clone(), &key, None, None).await?;
            Ok::<[Option<MstKey>; 3], RecordError>([
                below_before.max(below_after),
                nearest(above_before, above_after),
                Some(key),
            ])
        })
        .try_collect::<Vec<_>>()
        .await?
        .into_iter()
        .flatten()
        .flatten()
        .collect::<BTreeSet<MstKey>>();
    futures::stream::iter(covered.into_iter().map(Ok::<_, RecordError>))
        .try_fold(diff.new_mst_blocks.clone(), |mut blocks, key| async move {
            after
                .blocks_for_path(key.as_str(), &mut blocks)
                .await
                .map_err(RecordError::Block)?;
            Ok(blocks)
        })
        .await
}

pub async fn cold_invert(
    blocks: &BTreeMap<Cid, Bytes>,
    after_root: Cid,
    ops: &[VerifiedWriteOp],
) -> Result<Cid> {
    let storage = std::sync::Arc::new(MemoryBlockStore::new_from_blocks(blocks.clone()));
    let mut tree = Mst::load(storage, after_root, None);
    futures::stream::iter(ops.iter().rev())
        .fold(Ok(&mut tree), |acc, op| async move {
            let acc = acc?;
            acc.invert_op(op.clone())
                .await
                .map_err(RecordError::Block)
                .and_then(|inverted| inverted.then_some(acc).ok_or(RecordError::ColdInversion))
        })
        .await?;
    tree.root().await.map_err(RecordError::Block)
}

fn mutated_keys(diff: &MstDiff) -> BTreeSet<MstKey> {
    diff.creates
        .iter()
        .map(|(key, _)| key.as_str())
        .chain(diff.updates.iter().map(|(key, _, _)| key.as_str()))
        .chain(diff.deletes.iter().map(|(key, _)| key.as_str()))
        .flat_map(|key| MstKey::new(key.to_owned()))
        .collect()
}

fn nearest(left: Option<MstKey>, right: Option<MstKey>) -> Option<MstKey> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    }
}

fn checked(value: Option<&str>) -> Result<Option<MstKey>> {
    value
        .map(|key| MstKey::new(key.to_owned()))
        .transpose()
        .map_err(|error| RecordError::Malformed(error.to_string()))
}

type Picker<S> = for<'e> fn(&'e [NodeEntry<S>]) -> Option<&'e NodeEntry<S>>;

fn edge<S: BlockStore + Sync + 'static>(
    tree: Mst<S>,
    pick: Picker<S>,
) -> Pin<Box<dyn Future<Output = Result<Option<MstKey>>> + Send>> {
    Box::pin(async move {
        let entries = entries_of(&tree).await?;
        match pick(&entries) {
            Some(NodeEntry::Tree(under)) => edge(under.clone(), pick).await,
            Some(entry) => checked(entry.leaf_key()),
            None => Ok(None),
        }
    })
}

async fn toward<S: BlockStore + Sync + 'static>(
    entry: Option<&NodeEntry<S>>,
    inherited: Option<MstKey>,
    pick: Picker<S>,
) -> Result<Option<MstKey>> {
    match entry {
        Some(NodeEntry::Tree(under)) => edge(under.clone(), pick).await,
        Some(entry) => checked(entry.leaf_key()),
        None => Ok(inherited),
    }
}

type NearestKeys<'a> =
    Pin<Box<dyn Future<Output = Result<(Option<MstKey>, Option<MstKey>)>> + Send + 'a>>;

fn around<'a, S: BlockStore + Sync + 'static>(
    tree: Mst<S>,
    key: &'a MstKey,
    below: Option<MstKey>,
    above: Option<MstKey>,
) -> NearestKeys<'a> {
    Box::pin(async move {
        let entries = entries_of(&tree).await?;
        let at = entries
            .iter()
            .position(|entry| entry.leaf_key().is_some_and(|leaf| leaf >= key.as_str()))
            .unwrap_or(entries.len());
        let here = entries.get(at).and_then(NodeEntry::leaf_key);
        let left = at.checked_sub(1).and_then(|index| entries.get(index));
        let higher = match here.filter(|leaf| *leaf != key.as_str()) {
            Some(leaf) => checked(Some(leaf))?.or(above),
            None => above,
        };
        if here == Some(key.as_str()) {
            return Ok((
                toward(left, below, <[NodeEntry<S>]>::last).await?,
                toward(entries.get(at + 1), higher, <[NodeEntry<S>]>::first).await?,
            ));
        }
        match left {
            Some(NodeEntry::Tree(under)) => {
                let lower = checked(
                    at.checked_sub(2)
                        .and_then(|index| entries.get(index))
                        .and_then(NodeEntry::leaf_key),
                )?
                .or(below);
                around(under.clone(), key, lower, higher).await
            }
            left => Ok((
                checked(left.and_then(NodeEntry::leaf_key))?.or(below),
                higher,
            )),
        }
    })
}

async fn entries_of<S: BlockStore + Sync + 'static>(tree: &Mst<S>) -> Result<Vec<NodeEntry<S>>> {
    futures::stream::unfold(0isize, |index| async move {
        tree.at_index(index)
            .await
            .map_err(RecordError::Block)
            .transpose()
            .map(|entry| (entry, index + 1))
    })
    .try_collect()
    .await
}
