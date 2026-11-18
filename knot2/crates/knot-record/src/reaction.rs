use knot_types::{AccountDid, RecordBody, RecordBodyError, RepoDid, UnixSeconds};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use unicode_segmentation::UnicodeSegmentation;

use crate::comment::{CommentRef, CommentRefEncoding, ref_encoding};
use crate::{CreatedAt, RecordError, encoded};

pub const REACTION_COLLECTION: &str = "org.tangled.feed.reaction";

collection!(
    reaction_collection,
    REACTION_COLLECTION,
    "Reaction collection is valid nsid"
);

pub const MAX_REACTION_BYTES: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReactionKind {
    bytes: [u8; MAX_REACTION_BYTES],
    len: u8,
}

impl ReactionKind {
    pub fn new(value: &str) -> Result<Self, String> {
        if value.len() > MAX_REACTION_BYTES {
            return Err(format!(
                "reaction {value:?} is longer than {MAX_REACTION_BYTES} bytes"
            ));
        }
        if value.graphemes(true).count() > 1 {
            return Err(format!("reaction {value:?} is longer than one grapheme"));
        }
        let mut bytes = [0; MAX_REACTION_BYTES];
        bytes[..value.len()].copy_from_slice(value.as_bytes());
        Ok(Self {
            bytes,
            len: value.len() as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)])
            .expect("A reaction is built from a str")
    }
}

impl std::fmt::Debug for ReactionKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.as_str().fmt(f)
    }
}

impl Serialize for ReactionKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ReactionKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(&String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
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

    const REACTION: &str = "a565247479706578196f72672e74616e676c65642e666565642e7265616374696f6e677375626a656374a363636964783b62616679726569666a6a6570757967377877646837786c6f6c756c6e793661756f6a6d3773717a366c6c687137686966346466757068726973696963757269783961743a2f2f6469643a706c633a73717569642f6f72672e74616e676c65642e747261636b2e7469636b65742f336c7562727074783537643232652474797065781a636f6d2e617470726f746f2e7265706f2e7374726f6e67526566687265616374696f6e66e29da4efb88f6963726561746564417474313937302d30312d30315430303a30303a30315a6d782d746e676c2d656469746f7278206469643a706c633a3366776563646e76746373636a6e72783270346e37616c7a";

    #[test]
    fn reaction_record_bytes_frozen() {
        let record = ReactionRecord::new(
            squid(),
            subject(),
            ReactionKind::new("❤️").unwrap(),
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
            (ReactionKind::new("👍").unwrap(), "👍"),
            (ReactionKind::new("👎").unwrap(), "👎"),
            (ReactionKind::new("😆").unwrap(), "😆"),
            (ReactionKind::new("🎉").unwrap(), "🎉"),
            (ReactionKind::new("🫤").unwrap(), "🫤"),
            (ReactionKind::new("❤️").unwrap(), "❤️"),
            (ReactionKind::new("🚀").unwrap(), "🚀"),
            (ReactionKind::new("👀").unwrap(), "👀"),
        ];
        for (kind, token) in pairs {
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                serde_json::json!(token)
            );
        }
    }

    #[test]
    fn reaction_is_at_most_one_grapheme() {
        let decoded: Result<ReactionKind, _> = serde_json::from_value(serde_json::json!("🔥🔥"));
        assert!(decoded.is_err());
        let decoded: ReactionKind = serde_json::from_value(serde_json::json!("🤍")).unwrap();
        assert_eq!(decoded.as_str(), "🤍");
    }
}
