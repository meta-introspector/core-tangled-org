use knot_types::RecordBody;
use serde::{Deserialize, Serialize};

use knot_record::indexers::{
    ALLOW_COLLECTION, BLOCKS_COLLECTION, INDEXERS_COLLECTION, stored_allow, stored_blocks,
    stored_indexers,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexerList;

fn decode_stored(record: &RecordBody) -> Result<IndexerList, String> {
    stored_indexers(record).map(|_| IndexerList)
}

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

crate::social_cob! {
    body = IndexerList,
    change = IndexerListChange,
    cob = IndexerListCob,
    collection = INDEXERS_COLLECTION,
    opening = crate::Opening::Ownership,
    stored = decode_stored,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SocialChange;
    use crate::social::seeded;
    use knot_cob::ChangePayload;
    use knot_record::indexers::{INDEXERS_RKEY, indexers_collection};
    use knot_types::{RecordAddress, RecordRkey};

    #[test]
    fn allow_and_blocks_changes_round_trip() {
        use knot_record::indexers::{BLOCKS_RKEY, allow_collection, allow_rkey, blocks_collection};
        use knot_types::ServiceDid;

        let allow = SocialChange::Open {
            creation: seeded(
                RecordAddress::new(
                    allow_collection(),
                    allow_rkey(&ServiceDid::new("did:web:bobbin.example").unwrap()).unwrap(),
                ),
                None,
            ),
            body: IndexerAllow,
        };
        assert_eq!(
            IndexerAllowChange::decode(&allow.encode().unwrap()).unwrap(),
            allow
        );
        let blocks = SocialChange::Open {
            creation: seeded(
                RecordAddress::new(blocks_collection(), RecordRkey::new(BLOCKS_RKEY).unwrap()),
                None,
            ),
            body: IndexerBlocks,
        };
        assert_eq!(
            IndexerBlocksChange::decode(&blocks.encode().unwrap()).unwrap(),
            blocks
        );
    }

    #[test]
    fn indexer_list_change_round_trips() {
        let change = SocialChange::Open {
            creation: seeded(
                RecordAddress::new(
                    indexers_collection(),
                    RecordRkey::new(INDEXERS_RKEY).unwrap(),
                ),
                None,
            ),
            body: IndexerList,
        };
        assert_eq!(
            IndexerListChange::decode(&change.encode().unwrap()).unwrap(),
            change,
            "an indexer list change round trips through its own encoding"
        );
    }
}
