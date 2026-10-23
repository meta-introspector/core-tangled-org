use knot_types::RecordBody;
use serde::{Deserialize, Serialize};

use knot_record::manifest::MANIFEST_COLLECTION;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest;

fn decode_stored(_: &RecordBody) -> Result<Manifest, String> {
    Ok(Manifest)
}

crate::social_cob! {
    body = Manifest,
    change = ManifestChange,
    cob = ManifestCob,
    collection = MANIFEST_COLLECTION,
    opening = crate::Opening::Ownership,
    stored = decode_stored,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SocialChange;
    use crate::social::seeded;
    use knot_cob::ChangePayload;
    use knot_record::manifest::{MANIFEST_RKEY, manifest_collection};
    use knot_types::{RecordAddress, RecordRkey};

    #[test]
    fn manifest_change_round_trips() {
        let change = SocialChange::Open {
            creation: seeded(
                RecordAddress::new(
                    manifest_collection(),
                    RecordRkey::new(MANIFEST_RKEY).unwrap(),
                ),
                None,
            ),
            body: Manifest,
        };
        assert_eq!(
            ManifestChange::decode(&change.encode().unwrap()).unwrap(),
            change,
            "a manifest change round trips through its own encoding"
        );
    }
}
