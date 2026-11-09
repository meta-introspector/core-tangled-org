use knot_types::RecordBody;
use serde::{Deserialize, Serialize};

use knot_record::indexers::{INDEXERS_COLLECTION, stored_indexers};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexerList;

fn decode_stored(record: &RecordBody) -> Result<IndexerList, String> {
    stored_indexers(record).map(|_| IndexerList)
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
