use serde::{Deserialize, Serialize};

use knot_record::comment::CommentRef;
use knot_types::RecordCid;

use crate::Opening;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub subject: RecordCid,
    pub reply: Option<CommentRef>,
}

crate::social_cob! {
    body = Comment,
    change = CommentChange,
    cob = CommentCob,
    collection = knot_record::comment::COMMENT_COLLECTION,
    opening = Opening::Contribution,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SocialChange;
    use crate::social::seeded;
    use knot_cob::ChangePayload;
    use knot_record::comment::comment_collection;
    use knot_record::ticket::ticket_collection;
    use knot_types::{RecordAddress, RecordRkey, dag_cbor_cid};

    fn open(body: Comment) -> SocialChange<Comment> {
        SocialChange::Open {
            creation: seeded(
                RecordAddress::new(
                    comment_collection(),
                    RecordRkey::new("3lubrptx57d22").unwrap(),
                ),
                Some(RecordAddress::new(
                    ticket_collection(),
                    RecordRkey::new("3lubrptx57d33").unwrap(),
                )),
            ),
            body,
        }
    }

    #[test]
    fn comment_change_round_trips_with_its_refs() {
        let reply = CommentRef::new(
            RecordAddress::new(
                comment_collection(),
                RecordRkey::new("3lubrptx57d44").unwrap(),
            ),
            RecordCid::new(dag_cbor_cid(b"reply")).unwrap(),
        );
        let change = open(Comment {
            subject: RecordCid::new(dag_cbor_cid(b"subject")).unwrap(),
            reply: Some(reply),
        });
        assert_eq!(
            CommentChange::decode(&change.encode().unwrap()).unwrap(),
            change,
            "returned refs ought to be the exact same ones the write path signed"
        );
    }
}
