use knot_types::{
    AccountDid, AtUri, Oid, RecordAddress, RecordBody, RecordBodyError, RecordCid, RepoDid,
    UnixSeconds,
};
use serde::{Deserialize, Serialize, Serializer};

use crate::mention::Mention;
use crate::ticket::MarkdownBody;
use crate::{CidString, CreatedAt, RecordError, encoded};

pub const COMMENT_COLLECTION: &str = "org.tangled.feed.comment";

pub const MARKDOWN_COLLECTION: &str = "org.tangled.markup.markdown";

pub const COMMIT_EMBED_TYPE: &str = "org.tangled.embed.commit";

collection!(
    comment_collection,
    COMMENT_COLLECTION,
    "Comment collection is valid nsid"
);

collection!(
    markup_collection,
    MARKDOWN_COLLECTION,
    "Markup collection is valid nsid"
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentRef {
    address: RecordAddress,
    cid: RecordCid,
}

impl CommentRef {
    pub fn new(address: RecordAddress, cid: RecordCid) -> Self {
        Self { address, cid }
    }

    pub fn address(&self) -> &RecordAddress {
        &self.address
    }

    pub fn cid(&self) -> RecordCid {
        self.cid
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentMarkup {
    text: MarkdownBody,
    attachments: Option<Vec<crate::attachment::Attachment>>,
    mentions: Option<Vec<Mention>>,
}

impl CommentMarkup {
    pub fn new(
        text: MarkdownBody,
        attachments: Option<Vec<crate::attachment::Attachment>>,
        mentions: Option<Vec<Mention>>,
    ) -> Self {
        Self {
            text,
            attachments,
            mentions,
        }
    }

    pub fn attachments(&self) -> &[crate::attachment::Attachment] {
        self.attachments.as_deref().unwrap_or(&[])
    }

    pub fn mentions(&self) -> &[Mention] {
        self.mentions.as_deref().unwrap_or(&[])
    }

    pub fn text(&self) -> &MarkdownBody {
        &self.text
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentRecord {
    repo: RepoDid,
    subject: CommentRef,
    body: CommentMarkup,
    reply_to: Option<CommentRef>,
    embed: Option<Oid>,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl CommentRecord {
    pub fn new(
        repo: RepoDid,
        subject: CommentRef,
        body: CommentMarkup,
        reply_to: Option<CommentRef>,
        embed: Option<Oid>,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            repo,
            subject,
            body,
            reply_to,
            embed,
            created_at: CreatedAt::at(created_at)?,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
#[serde(tag = "$type", rename = "com.atproto.repo.strongRef")]
pub(crate) struct CommentRefEncoding {
    uri: AtUri<String>,
    cid: CidString,
}

pub(crate) fn ref_encoding(reference: &CommentRef, repo: &RepoDid) -> CommentRefEncoding {
    CommentRefEncoding {
        uri: reference.address.at_uri(repo),
        cid: reference.cid.into(),
    }
}

#[derive(Serialize)]
pub(crate) struct MarkdownEncoding<'a> {
    #[serde(rename = "$type")]
    markup_type: &'static str,
    text: &'a MarkdownBody,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::attachment::embeds"
    )]
    blobs: &'a Option<Vec<crate::attachment::Attachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mentions: &'a Option<Vec<Mention>>,
}

pub(crate) fn markdown_encoding<'a>(
    text: &'a MarkdownBody,
    blobs: &'a Option<Vec<crate::attachment::Attachment>>,
    mentions: &'a Option<Vec<Mention>>,
) -> MarkdownEncoding<'a> {
    MarkdownEncoding {
        markup_type: MARKDOWN_COLLECTION,
        text,
        blobs,
        mentions,
    }
}

#[derive(Serialize)]
#[serde(tag = "$type", rename = "org.tangled.git.oid")]
struct OidEncoding<'a> {
    oid: &'a Oid,
}

// the commit is always in the comment's repo, so only its oid is kept
#[derive(Serialize)]
struct CommitEmbedEncoding<'a> {
    #[serde(rename = "$type")]
    embed_type: &'static str,
    repo: &'a RepoDid,
    commit: OidEncoding<'a>,
}

#[derive(Serialize)]
struct CommentEncoding<'a> {
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    subject: CommentRefEncoding,
    body: MarkdownEncoding<'a>,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(skip_serializing_if = "Option::is_none", rename = "replyTo")]
    reply_to: Option<CommentRefEncoding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    embed: Option<CommitEmbedEncoding<'a>>,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for CommentRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        CommentEncoding {
            record_type: comment_collection(),
            subject: ref_encoding(&self.subject, &self.repo),
            body: markdown_encoding(&self.body.text, &self.body.attachments, &self.body.mentions),
            created_at: &self.created_at,
            reply_to: self
                .reply_to
                .as_ref()
                .map(|reply| ref_encoding(reply, &self.repo)),
            embed: self.embed.as_ref().map(|oid| CommitEmbedEncoding {
                embed_type: COMMIT_EMBED_TYPE,
                repo: &self.repo,
                commit: OidEncoding { oid },
            }),
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frozen;
    use knot_types::RecordRkey;

    const COMMENT: &str = "a564626f6479a26474657874646b656c70652474797065781b6f72672e74616e676c65642e6d61726b75702e6d61726b646f776e65247479706578186f72672e74616e676c65642e666565642e636f6d6d656e74677375626a656374a363636964783b62616679726569666a6a6570757967377877646837786c6f6c756c6e793661756f6a6d3773717a366c6c687137686966346466757068726973696963757269783961743a2f2f6469643a706c633a73717569642f6f72672e74616e676c65642e747261636b2e7469636b65742f336c7562727074783537643232652474797065781a636f6d2e617470726f746f2e7265706f2e7374726f6e675265666963726561746564417474313937302d30312d30315430303a30303a30315a6d782d746e676c2d656469746f7278206469643a706c633a3366776563646e76746373636a6e72783270346e37616c7a";

    use crate::test_support::{editor, squid, subject};

    #[test]
    fn comment_record_bytes_frozen() {
        let record = CommentRecord::new(
            squid(),
            subject(),
            CommentMarkup::new(MarkdownBody::new("kelp").unwrap(), None, None),
            None,
            None,
            UnixSeconds::new(1),
            editor(),
        )
        .unwrap();
        let body = record.body().unwrap();
        assert_eq!(
            body.as_bytes(),
            frozen(COMMENT).as_slice(),
            "the first emitted comment must freeze these bytes: absent optionals omitted, seconds precision, utc z"
        );
    }

    #[test]
    fn comment_change_round_trips_with_its_refs() {
        #[derive(serde::Deserialize)]
        struct Decoded {
            #[serde(rename = "$type")]
            kind: String,
            subject: DecodedRef,
            body: DecodedBody,
            #[serde(rename = "replyTo")]
            reply_to: Option<DecodedRef>,
        }
        #[derive(serde::Deserialize)]
        struct DecodedRef {
            uri: String,
            cid: String,
        }
        #[derive(serde::Deserialize)]
        struct DecodedBody {
            #[serde(rename = "$type")]
            kind: String,
            text: String,
        }

        let reply = CommentRef::new(
            RecordAddress::new(
                comment_collection(),
                RecordRkey::new("3lubrptx57d44").unwrap(),
            ),
            knot_types::RecordCid::new(knot_types::dag_cbor_cid(b"reply")).unwrap(),
        );
        let record = CommentRecord::new(
            squid(),
            subject(),
            CommentMarkup::new(MarkdownBody::new("kelp").unwrap(), None, None),
            Some(reply.clone()),
            None,
            UnixSeconds::new(1),
            editor(),
        )
        .unwrap();
        let decoded: Decoded =
            serde_ipld_dagcbor::from_slice(record.body().unwrap().as_bytes()).unwrap();
        assert_eq!(decoded.kind, COMMENT_COLLECTION);
        assert_eq!(decoded.body.kind, MARKDOWN_COLLECTION);
        assert_eq!(decoded.body.text, "kelp");
        assert_eq!(
            decoded.subject.uri,
            "at://did:plc:squid/org.tangled.track.ticket/3lubrptx57d22"
        );
        assert_eq!(decoded.subject.cid, subject().cid().to_string());
        let reply_to = decoded.reply_to.unwrap();
        assert_eq!(
            reply_to.uri,
            "at://did:plc:squid/org.tangled.feed.comment/3lubrptx57d44"
        );
        assert_eq!(reply_to.cid, reply.cid().to_string());
    }

    #[test]
    fn comment_embed_names_a_commit_in_its_repo() {
        let oid = Oid::from_hex(&"a".repeat(40)).unwrap();
        let record = CommentRecord::new(
            squid(),
            subject(),
            CommentMarkup::new(MarkdownBody::new("kelp").unwrap(), None, None),
            None,
            Some(oid),
            UnixSeconds::new(1),
            editor(),
        )
        .unwrap();
        let decoded: serde_json::Value =
            serde_ipld_dagcbor::from_slice(record.body().unwrap().as_bytes()).unwrap();
        assert_eq!(
            decoded["embed"],
            serde_json::json!({
                "$type": COMMIT_EMBED_TYPE,
                "repo": squid().to_string(),
                "commit": { "$type": "org.tangled.git.oid", "oid": "a".repeat(40) },
            })
        );
    }
}
