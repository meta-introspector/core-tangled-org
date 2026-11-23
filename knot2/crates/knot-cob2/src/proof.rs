use bytes::Bytes;
use cid::Cid;
use jacquard_common::SmolStr;
use std::collections::{BTreeMap, BTreeSet};

use crate::mst;

pub(crate) fn blocks_to_invert_ops(
    before: &mst::Tree,
    after: &mst::Tree,
    mutated: impl IntoIterator<Item = SmolStr>,
) -> BTreeMap<Cid, Bytes> {
    let covered: BTreeSet<SmolStr> = mutated
        .into_iter()
        .flat_map(|key| {
            let (below_before, above_before) = before.neighbours(&key);
            let (below_after, above_after) = after.neighbours(&key);
            [
                below_before.max(below_after),
                lower_key(above_before, above_after),
                Some(key),
            ]
        })
        .flatten()
        .collect();
    let mut blocks = after.nodes_not_in(before);
    for key in covered {
        after.add_path(&key, &mut blocks);
    }
    blocks
}

fn lower_key(left: Option<SmolStr>, right: Option<SmolStr>) -> Option<SmolStr> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    }
}
