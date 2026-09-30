use knot_record::pull::{
    PULL_COLLECTION, PULL_STATUS_COLLECTION, PullSource, PullStatus, PullVersions,
};
use knot_types::BranchName;
use serde::{Deserialize, Serialize};

use crate::Opening;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pull {
    pub target: BranchName,
    pub source: Option<PullSource>,
    pub versions: Vec<PullVersions>,
}
crate::social_cob! {
    body = Pull,
    change = PullChange,
    cob = PullCob,
    collection = PULL_COLLECTION,
    opening = Opening::Contribution,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusTransition {
    pub status: PullStatus,
}

crate::social_cob! {
    body = StatusTransition,
    change = PullStatusChange,
    cob = PullStatusCob,
    collection = PULL_STATUS_COLLECTION,
    opening = Opening::Moderation,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SocialChange;
    use crate::social::seeded;
    use knot_cob::ChangePayload;
    use knot_record::pull::{MergeMove, pull_collection, pull_status_collection};
    use knot_types::{Oid, RecordAddress, RecordRkey, RefName};

    fn pair() -> PullVersions {
        PullVersions {
            base: Oid::from_hex("5d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e").unwrap(),
            head: Oid::from_hex("7c3e9f1a2b3c4d5e6f708192a3b4c5d6e7f80912").unwrap(),
        }
    }

    fn pull_address(rkey: &str) -> RecordAddress {
        RecordAddress::new(pull_collection(), RecordRkey::new(rkey).unwrap())
    }

    #[test]
    fn pull_and_status_changes_round_trip() {
        let pull = SocialChange::Open {
            creation: seeded(pull_address("3lubrptx57d22"), None),
            body: Pull {
                target: BranchName::new("main").unwrap(),
                source: Some(PullSource {
                    branch: BranchName::new("kelp-forest").unwrap(),
                    repo: None,
                }),
                versions: vec![pair()],
            },
        };
        assert_eq!(
            PullChange::decode(&pull.encode().unwrap()).unwrap(),
            pull,
            "a pull's target, source and versions round trip"
        );
        for status in [
            PullStatus::Open,
            PullStatus::Closed,
            PullStatus::Merged(MergeMove {
                branch: RefName::new("refs/heads/main").unwrap(),
                old: pair().base,
                new: pair().head,
            }),
        ] {
            let transition = SocialChange::Open {
                creation: seeded(
                    RecordAddress::new(
                        pull_status_collection(),
                        RecordRkey::new("3lubrptx57d33").unwrap(),
                    ),
                    Some(pull_address("3lubrptx57d22")),
                ),
                body: StatusTransition { status },
            };
            assert_eq!(
                PullStatusChange::decode(&transition.encode().unwrap()).unwrap(),
                transition,
                "each status token round trips, with its move when merged"
            );
        }
    }
}
