use bytes::Bytes;
use cid::Cid;
use futures::{StreamExt, TryStreamExt};
use jacquard_common::SmolStr;
use jacquard_repo::mst::NodeEntry;
use jacquard_repo::{BlockStore, Mst, MstDiff};
use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;

use crate::Error;

type Result<T, E = Error> = std::result::Result<T, E>;
type MstKey = SmolStr;

pub(crate) async fn blocks_to_invert_ops<S: BlockStore + Sync + 'static>(
    before: &Mst<S>,
    after: &Mst<S>,
    diff: &MstDiff,
) -> Result<BTreeMap<Cid, Bytes>> {
    let covered = futures::stream::iter(mutated_keys(diff))
        .then(|key| async move {
            let (below_before, above_before) =
                nearest_keys_around(before.clone(), &key, None, None).await?;
            let (below_after, above_after) =
                nearest_keys_around(after.clone(), &key, None, None).await?;
            Ok::<[Option<MstKey>; 3], Error>([
                below_before.max(below_after),
                lower_key(above_before, above_after),
                Some(key),
            ])
        })
        .try_collect::<Vec<_>>()
        .await?
        .into_iter()
        .flatten()
        .flatten()
        .collect::<BTreeSet<MstKey>>();
    futures::stream::iter(covered.into_iter().map(Ok::<_, Error>))
        .try_fold(diff.new_mst_blocks.clone(), |mut blocks, key| async move {
            after.blocks_for_path(key.as_str(), &mut blocks).await?;
            Ok(blocks)
        })
        .await
}

fn mutated_keys(diff: &MstDiff) -> BTreeSet<MstKey> {
    diff.creates
        .iter()
        .map(|(key, _)| key.as_str())
        .chain(diff.updates.iter().map(|(key, _, _)| key.as_str()))
        .chain(diff.deletes.iter().map(|(key, _)| key.as_str()))
        .map(MstKey::new)
        .collect()
}

fn lower_key(left: Option<MstKey>, right: Option<MstKey>) -> Option<MstKey> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    }
}

type Picker<S> = for<'e> fn(&'e [NodeEntry<S>]) -> Option<&'e NodeEntry<S>>;

fn outermost_leaf_key<S: BlockStore + Sync + 'static>(
    tree: Mst<S>,
    pick: Picker<S>,
) -> Pin<Box<dyn Future<Output = Result<Option<MstKey>>> + Send>> {
    Box::pin(async move {
        let entries = node_entries(&tree).await?;
        match pick(&entries) {
            Some(NodeEntry::Tree(under)) => outermost_leaf_key(under.clone(), pick).await,
            Some(entry) => Ok(entry.leaf_key().map(MstKey::new)),
            None => Ok(None),
        }
    })
}

async fn nearest_key_through<S: BlockStore + Sync + 'static>(
    entry: Option<&NodeEntry<S>>,
    inherited: Option<MstKey>,
    pick: Picker<S>,
) -> Result<Option<MstKey>> {
    match entry {
        Some(NodeEntry::Tree(under)) => outermost_leaf_key(under.clone(), pick).await,
        Some(entry) => Ok(entry.leaf_key().map(MstKey::new)),
        None => Ok(inherited),
    }
}

type NearestKeys<'a> =
    Pin<Box<dyn Future<Output = Result<(Option<MstKey>, Option<MstKey>)>> + Send + 'a>>;

fn nearest_keys_around<'a, S: BlockStore + Sync + 'static>(
    tree: Mst<S>,
    key: &'a MstKey,
    below: Option<MstKey>,
    above: Option<MstKey>,
) -> NearestKeys<'a> {
    Box::pin(async move {
        let entries = node_entries(&tree).await?;
        let at = entries
            .iter()
            .position(|entry| entry.leaf_key().is_some_and(|leaf| leaf >= key.as_str()))
            .unwrap_or(entries.len());
        let here = entries.get(at).and_then(NodeEntry::leaf_key);
        let left = at.checked_sub(1).and_then(|index| entries.get(index));
        let higher = match here.filter(|leaf| *leaf != key.as_str()) {
            Some(leaf) => Some(MstKey::new(leaf)),
            None => above,
        };
        if here == Some(key.as_str()) {
            return Ok((
                nearest_key_through(left, below, <[NodeEntry<S>]>::last).await?,
                nearest_key_through(entries.get(at + 1), higher, <[NodeEntry<S>]>::first).await?,
            ));
        }
        match left {
            Some(NodeEntry::Tree(under)) => {
                let lower = at
                    .checked_sub(2)
                    .and_then(|index| entries.get(index))
                    .and_then(NodeEntry::leaf_key)
                    .map(MstKey::new)
                    .or(below);
                nearest_keys_around(under.clone(), key, lower, higher).await
            }
            left => Ok((
                left.and_then(NodeEntry::leaf_key)
                    .map(MstKey::new)
                    .or(below),
                higher,
            )),
        }
    })
}

async fn node_entries<S: BlockStore + Sync + 'static>(tree: &Mst<S>) -> Result<Vec<NodeEntry<S>>> {
    futures::stream::unfold(0isize, |index| async move {
        tree.at_index(index)
            .await
            .map_err(Error::from)
            .transpose()
            .map(|entry| (entry, index + 1))
    })
    .try_collect()
    .await
}
