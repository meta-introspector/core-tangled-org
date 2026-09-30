use knot_record::issue::{ISSUE_COLLECTION, ISSUE_STATE_COLLECTION, IssueState};
use serde::{Deserialize, Serialize};

use crate::Opening;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue;

crate::social_cob! {
    body = Issue,
    change = IssueChange,
    cob = IssueCob,
    collection = ISSUE_COLLECTION,
    opening = Opening::Contribution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub state: IssueState,
}

crate::social_cob! {
    body = Transition,
    change = IssueStateChange,
    cob = IssueStateCob,
    collection = ISSUE_STATE_COLLECTION,
    opening = Opening::Moderation,
}

pub fn social_collections() -> [knot_types::RecordCollection; 8] {
    [
        knot_record::issue::issue_collection(),
        knot_record::issue::issue_state_collection(),
        knot_record::comment::comment_collection(),
        knot_record::reaction::reaction_collection(),
        knot_record::label::label_def_collection(),
        knot_record::label::label_op_collection(),
        knot_record::pull::pull_collection(),
        knot_record::pull::pull_status_collection(),
    ]
}

pub fn social_state(
    store: &knot_cob::CobStore,
    type_name: &knot_types::TypeName,
    object: knot_cob::CobId,
) -> Result<Option<(crate::SocialState, knot_types::ChangeId)>, knot_cob::CobError> {
    match type_name.as_str() {
        ISSUE_COLLECTION => store.materialize::<IssueCob>(object).map(Some),
        ISSUE_STATE_COLLECTION => store.materialize::<IssueStateCob>(object).map(Some),
        knot_record::comment::COMMENT_COLLECTION => {
            store.materialize::<crate::CommentCob>(object).map(Some)
        }
        knot_record::reaction::REACTION_COLLECTION => {
            store.materialize::<crate::ReactionCob>(object).map(Some)
        }
        knot_record::label::LABEL_DEF_COLLECTION => {
            store.materialize::<crate::LabelDefCob>(object).map(Some)
        }
        knot_record::label::LABEL_OP_COLLECTION => {
            store.materialize::<crate::LabelOpCob>(object).map(Some)
        }
        knot_record::pull::PULL_COLLECTION => store.materialize::<crate::PullCob>(object).map(Some),
        knot_record::pull::PULL_STATUS_COLLECTION => {
            store.materialize::<crate::PullStatusCob>(object).map(Some)
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Creation, SocialChange};
    use knot_cob::{ChangePayload, Emits};
    use knot_record::issue::{issue_collection, issue_state_collection};
    use knot_types::{
        AccountDid, RecordAddress, RecordBody, RecordCollection, RecordRkey, SubjectNumber,
        UnixSeconds,
    };

    fn creation(collection: RecordCollection) -> Creation {
        Creation {
            address: RecordAddress::new(collection, RecordRkey::new("3lubrptx57d22").unwrap()),
            author: AccountDid::new("did:plc:nel").unwrap(),
            number: SubjectNumber::FIRST,
            parent: None,
            created_at: UnixSeconds::new(1),
            produces: RecordBody::new(vec![0x64, b'k', b'e', b'l', b'p'])
                .unwrap()
                .cid(),
        }
    }

    fn open_changes() -> (SocialChange<Issue>, SocialChange<Transition>) {
        (
            SocialChange::Open {
                creation: creation(issue_collection()),
                body: Issue,
            },
            SocialChange::Open {
                creation: creation(issue_state_collection()),
                body: Transition {
                    state: IssueState::Closed,
                },
            },
        )
    }

    #[test]
    fn issue_and_transition_versions_decode_faithfully() {
        let (issue, transition) = open_changes();
        assert_eq!(
            issue.emits(),
            Emits::Version(creation(issue_collection()).produces)
        );
        assert_eq!(
            transition.emits(),
            Emits::Version(creation(issue_state_collection()).produces)
        );
        let (issue_bytes, transition_bytes) =
            (issue.encode().unwrap(), transition.encode().unwrap());
        assert_eq!(IssueChange::decode(&issue_bytes).unwrap(), issue);
        assert_eq!(
            IssueStateChange::decode(&transition_bytes).unwrap(),
            transition
        );
        assert!(
            IssueStateChange::decode(&issue_bytes).is_err(),
            "An issue's null body mustn't be a transition"
        );
    }
}
