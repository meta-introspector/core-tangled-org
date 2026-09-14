use serde::{Deserialize, Serialize};

pub use knot_record::reaction::ReactionKind;

use crate::Opening;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub kind: ReactionKind,
}

crate::social_cob! {
    body = Reaction,
    change = ReactionChange,
    cob = ReactionCob,
    collection = knot_record::reaction::REACTION_COLLECTION,
    opening = Opening::Contribution,
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::social::seeded;
    use crate::{Erasure, SocialChange};
    use knot_cob::ChangePayload;
    use knot_record::issue::issue_collection;
    use knot_record::reaction::reaction_collection;
    use knot_types::{AccountDid, RecordAddress, RecordCid, RecordRkey, UnixSeconds, dag_cbor_cid};

    fn open(kind: ReactionKind) -> SocialChange<Reaction> {
        SocialChange::Open {
            creation: seeded(
                RecordAddress::new(
                    reaction_collection(),
                    RecordRkey::new("3lubrptx57d22").unwrap(),
                ),
                Some(RecordAddress::new(
                    issue_collection(),
                    RecordRkey::new("3lubrptx57d33").unwrap(),
                )),
            ),
            body: Reaction { kind },
        }
    }

    #[test]
    fn reaction_changes_round_trip_with_their_kind() {
        for kind in [
            ReactionKind::Like,
            ReactionKind::Unlike,
            ReactionKind::Laugh,
            ReactionKind::Celebration,
            ReactionKind::Confused,
            ReactionKind::Heart,
            ReactionKind::Rocket,
            ReactionKind::Eyes,
        ] {
            let change = open(kind);
            assert_eq!(
                ReactionChange::decode(&change.encode().unwrap()).unwrap(),
                change,
                "every emoji probably oughtta encode and decode back to itself"
            );
        }
        let erased = SocialChange::Erase {
            erasure: Erasure {
                author: AccountDid::new("did:plc:nel").unwrap(),
                from: RecordCid::new(dag_cbor_cid(b"kelp")).unwrap(),
                erased_at: UnixSeconds::new(2),
            },
        };
        assert_eq!(
            ReactionChange::decode(&erased.encode().unwrap()).unwrap(),
            erased
        );
    }
}
