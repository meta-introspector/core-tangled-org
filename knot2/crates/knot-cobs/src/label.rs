use knot_types::RecordBody;
use serde::{Deserialize, Serialize};

use knot_record::label::LABEL_DEF_COLLECTION;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelDef;

fn decode_stored(_: &RecordBody) -> Result<LabelDef, String> {
    Ok(LabelDef)
}

crate::social_cob! {
    body = LabelDef,
    change = LabelDefChange,
    cob = LabelDefCob,
    collection = LABEL_DEF_COLLECTION,
    opening = crate::Opening::Collaboration,
    stored = decode_stored,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SocialChange;
    use crate::social::seeded;
    use knot_cob::ChangePayload;
    use knot_record::label::label_def_collection;
    use knot_types::{LabelKey, RecordAddress, RecordRkey};

    #[test]
    fn label_def_change_round_trips() {
        let change = SocialChange::Open {
            creation: seeded(
                RecordAddress::new(
                    label_def_collection(),
                    RecordRkey::composed(LabelKey::new("wontfix").unwrap()),
                ),
                None,
            ),
            body: LabelDef,
        };
        assert_eq!(
            LabelDefChange::decode(&change.encode().unwrap()).unwrap(),
            change,
            "a label def change round trips through its own encoding"
        );
    }
}
