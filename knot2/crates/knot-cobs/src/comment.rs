use serde::{Deserialize, Serialize};

use knot_record::comment::CommentRef;
use knot_types::{AtUri, RecordAddress, RecordBody, RecordCid};

use crate::Opening;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub subject: RecordCid,
    pub reply: Option<CommentRef>,
}

#[derive(Deserialize)]
pub(crate) struct StoredRef {
    pub(crate) uri: AtUri<String>,
    pub(crate) cid: StoredCid,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum StoredCid {
    Link(RecordCid),
    Text(String),
}

impl StoredCid {
    pub(crate) fn resolve(self) -> Result<RecordCid, String> {
        match self {
            StoredCid::Link(cid) => Ok(cid),
            StoredCid::Text(sent) => RecordCid::parse(&sent)
                .ok_or_else(|| format!("`cid` must be a CID, and this one doesn't parse: {sent}")),
        }
    }
}

pub(crate) fn stored_ref(reference: StoredRef) -> Result<CommentRef, String> {
    let (_, address) =
        RecordAddress::parse_at_uri(&reference.uri).map_err(|error| error.to_string())?;
    Ok(CommentRef::new(address, reference.cid.resolve()?))
}

#[derive(Deserialize)]
struct StoredSubject {
    subject: StoredRef,
}

pub fn stored_subject(body: &RecordBody) -> Result<CommentRef, String> {
    let stored: StoredSubject =
        serde_ipld_dagcbor::from_slice(body.as_bytes()).map_err(|error| error.to_string())?;
    stored_ref(stored.subject)
}

#[derive(Deserialize)]
struct StoredComment {
    subject: StoredRef,
    #[serde(rename = "replyTo", default)]
    reply_to: Option<StoredRef>,
}

fn decode_stored(body: &RecordBody) -> Result<Comment, String> {
    let stored: StoredComment =
        serde_ipld_dagcbor::from_slice(body.as_bytes()).map_err(|error| error.to_string())?;
    Ok(Comment {
        subject: stored.subject.cid.resolve()?,
        reply: stored.reply_to.map(stored_ref).transpose()?,
    })
}

crate::social_cob! {
    body = Comment,
    change = CommentChange,
    cob = CommentCob,
    collection = knot_record::comment::COMMENT_COLLECTION,
    opening = Opening::Contribution,
    stored = decode_stored,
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

#[cfg(test)]
mod stored_subject_tests {
    use super::*;
    use knot_record::ticket::ticket_collection;
    use knot_types::{AccountDid, RecordAddress, RecordRkey, RepoDid, dag_cbor_cid};

    #[test]
    fn stored_subject_reads_the_address_a_comment_was_opened_on() {
        let repo = RepoDid::new("did:plc:squid").unwrap();
        let subject = CommentRef::new(
            RecordAddress::new(ticket_collection(), RecordRkey::new("288").unwrap()),
            RecordCid::new(dag_cbor_cid(b"subject")).unwrap(),
        );
        let markup = knot_record::comment::CommentMarkup::new(
            knot_record::ticket::MarkdownBody::new("kelp".to_owned()).unwrap(),
            None,
            None,
        );
        let record = knot_record::comment::CommentRecord::new(
            repo,
            subject.clone(),
            markup,
            None,
            None,
            knot_types::UnixSeconds::new(1),
            AccountDid::new("did:plc:nel").unwrap(),
        )
        .unwrap()
        .body()
        .unwrap();
        assert_eq!(
            stored_subject(&record).unwrap().address(),
            subject.address(),
            "the subject the foster stored is the subject the converter recovers"
        );
    }
}
