use knot_types::RecordBody;
use serde::{Deserialize, Serialize};

use knot_record::indexers::{ALLOW_COLLECTION, BLOCKS_COLLECTION, stored_allow, stored_blocks};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexerAllow;

fn decode_allow(record: &RecordBody) -> Result<IndexerAllow, String> {
    stored_allow(record).map(|_| IndexerAllow)
}

crate::social_cob! {
    body = IndexerAllow,
    change = IndexerAllowChange,
    cob = IndexerAllowCob,
    collection = ALLOW_COLLECTION,
    opening = crate::Opening::Allowlist,
    reserves_erased_key = false,
    stored = decode_allow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexerBlocks;

fn decode_blocks(record: &RecordBody) -> Result<IndexerBlocks, String> {
    stored_blocks(record).map(|_| IndexerBlocks)
}

crate::social_cob! {
    body = IndexerBlocks,
    change = IndexerBlocksChange,
    cob = IndexerBlocksCob,
    collection = BLOCKS_COLLECTION,
    opening = crate::Opening::Ownership,
    stored = decode_blocks,
}
