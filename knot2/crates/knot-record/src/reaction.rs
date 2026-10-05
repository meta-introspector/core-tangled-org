use knot_types::{AccountDid, RecordBody, RecordBodyError, RepoDid, UnixSeconds};
use serde::{Deserialize, Serialize, Serializer};

use crate::comment::{CommentRef, CommentRefEncoding, ref_encoding};
use crate::{CreatedAt, RecordError, encoded};

pub const REACTION_COLLECTION: &str = "org.tangled.feed.reaction";

collection!(
    reaction_collection,
    REACTION_COLLECTION,
    "Reaction collection is valid nsid"
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ReactionKind {
    #[serde(rename = "👍")]
    Like,
    #[serde(rename = "👎")]
    Unlike,
    #[serde(rename = "😆")]
    Laugh,
    #[serde(rename = "🎉")]
    Celebration,
    #[serde(rename = "🫤")]
    Confused,
    #[serde(rename = "❤️")]
    Heart,
    #[serde(rename = "🚀")]
    Rocket,
    #[serde(rename = "👀")]
    Eyes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionRecord {
    repo: RepoDid,
    subject: CommentRef,
    kind: ReactionKind,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl ReactionRecord {
    pub fn new(
        repo: RepoDid,
        subject: CommentRef,
        kind: ReactionKind,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            repo,
            subject,
            kind,
            created_at: CreatedAt::at(created_at)?,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
struct ReactionEncoding<'a> {
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    subject: CommentRefEncoding,
    reaction: &'a ReactionKind,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for ReactionRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ReactionEncoding {
            record_type: reaction_collection(),
            subject: ref_encoding(&self.subject, &self.repo),
            reaction: &self.kind,
            created_at: &self.created_at,
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frozen;
    use crate::test_support::{editor, squid, subject};

    const REACTION: &str = "a565247479706578196f72672e74616e676c65642e666565642e7265616374696f6e677375626a656374a263636964783b62616679726569666a6a6570757967377877646837786c6f6c756c6e793661756f6a6d3773717a366c6c687137686966346466757068726973696963757269783961743a2f2f6469643a706c633a73717569642f6f72672e74616e676c65642e747261636b2e7469636b65742f336c7562727074783537643232687265616374696f6e66e29da4efb88f6963726561746564417474313937302d30312d30315430303a30303a30315a6d782d746e676c2d656469746f7278206469643a706c633a3366776563646e76746373636a6e72783270346e37616c7a";

    #[test]
    fn reaction_record_bytes_frozen() {
        let record = ReactionRecord::new(
            squid(),
            subject(),
            ReactionKind::Heart,
            UnixSeconds::new(1),
            editor(),
        )
        .unwrap();
        let body = record.body().unwrap();
        assert_eq!(
            body.as_bytes(),
            frozen(REACTION).as_slice(),
            "first reaction ever written should produce exactly these bytes: whole seconds, & utc z"
        );
    }

    #[test]
    fn every_reaction_kind_serializes_its_lexicon_token() {
        let pairs = [
            (ReactionKind::Like, "👍"),
            (ReactionKind::Unlike, "👎"),
            (ReactionKind::Laugh, "😆"),
            (ReactionKind::Celebration, "🎉"),
            (ReactionKind::Confused, "🫤"),
            (ReactionKind::Heart, "❤️"),
            (ReactionKind::Rocket, "🚀"),
            (ReactionKind::Eyes, "👀"),
        ];
        for (kind, token) in pairs {
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                serde_json::json!(token)
            );
        }
    }

    #[test]
    fn unknown_token_fails_to_decode() {
        let decoded: Result<ReactionKind, _> = serde_json::from_value(serde_json::json!("🔥"));
        assert!(decoded.is_err());
    }
}
