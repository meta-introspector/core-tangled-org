use bytes::Bytes;
use cid::Cid;
use futures::StreamExt;
use jacquard_repo::mst::VerifiedWriteOp;
use jacquard_repo::storage::MemoryBlockStore;
use jacquard_repo::{Mst, MstDiff};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};

use knot_types::MstKey;

use crate::{RecordError, Result};

pub async fn covering_blocks<S: jacquard_repo::storage::BlockStore + Sync + 'static>(
    after: &Mst<S>,
    diff: &MstDiff,
    all_keys: &BTreeSet<MstKey>,
) -> Result<BTreeMap<Cid, Bytes>> {
    let mut blocks = diff.new_mst_blocks.clone();
    futures::stream::iter(
        mutated_keys(diff)
            .into_iter()
            .flat_map(|key| neighbors(all_keys, &key)),
    )
    .fold(
        Ok::<&mut BTreeMap<Cid, Bytes>, RecordError>(&mut blocks),
        |collected, key| async move {
            let blocks = collected?;
            after
                .blocks_for_path(key.as_str(), blocks)
                .await
                .map_err(RecordError::Block)?;
            Ok(blocks)
        },
    )
    .await?;
    Ok(blocks)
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

fn mutated_keys(diff: &MstDiff) -> BTreeSet<String> {
    diff.creates
        .iter()
        .map(|(key, _)| key.as_str().to_owned())
        .chain(
            diff.updates
                .iter()
                .map(|(key, _, _)| key.as_str().to_owned()),
        )
        .chain(diff.deletes.iter().map(|(key, _)| key.as_str().to_owned()))
        .collect()
}

fn neighbors(all_keys: &BTreeSet<MstKey>, key: &str) -> Vec<MstKey> {
    let before = all_keys
        .range::<str, _>((Unbounded, Excluded(key)))
        .next_back()
        .cloned();
    let after = all_keys
        .range::<str, _>((Excluded(key), Unbounded))
        .next()
        .cloned();
    [before, after, MstKey::new(key.to_owned()).ok()]
        .into_iter()
        .flatten()
        .collect()
}
