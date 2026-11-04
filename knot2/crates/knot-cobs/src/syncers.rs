use knot_types::RecordBody;
use serde::{Deserialize, Serialize};

use knot_record::syncers::{SYNCERS_COLLECTION, stored_syncers};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncerList;

fn decode_stored(record: &RecordBody) -> Result<SyncerList, String> {
    stored_syncers(record).map(|_| SyncerList)
}

crate::social_cob! {
    body = SyncerList,
    change = SyncerListChange,
    cob = SyncerListCob,
    collection = SYNCERS_COLLECTION,
    opening = crate::Opening::Ownership,
    stored = decode_stored,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SocialChange;
    use crate::social::seeded;
    use knot_cob::ChangePayload;
    use knot_record::syncers::{SYNCERS_RKEY, syncers_collection};
    use knot_types::{RecordAddress, RecordRkey};

    #[test]
    fn syncer_list_change_round_trips() {
        let change = SocialChange::Open {
            creation: seeded(
                RecordAddress::new(syncers_collection(), RecordRkey::new(SYNCERS_RKEY).unwrap()),
                None,
            ),
            body: SyncerList,
        };
        assert_eq!(
            SyncerListChange::decode(&change.encode().unwrap()).unwrap(),
            change,
            "a syncer list change round trips through its own encoding"
        );
    }
}
