use knot_types::{AccountDid, AtUri, Handle, RecordCid};
use serde::{Deserialize, Serialize};

pub const MAX_MENTIONS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "$type", deny_unknown_fields)]
pub enum Mention {
    #[serde(rename = "org.tangled.markup.markdown#mentionUser")]
    User {
        #[serde(serialize_with = "handle_as_written")]
        handle: Handle<String>,
        did: AccountDid,
    },
    #[serde(rename = "org.tangled.markup.markdown#mentionRecord")]
    Record {
        #[serde(deserialize_with = "label")]
        label: String,
        record: MentionRef,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MentionRef {
    uri: AtUri<String>,
    #[serde(serialize_with = "serialize_cid", deserialize_with = "deserialize_cid")]
    cid: RecordCid,
}

fn handle_as_written<S: serde::Serializer>(
    handle: &Handle<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(handle.as_str())
}

fn label<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let label = String::deserialize(deserializer)?;
    if label.len() > 512 {
        return Err(serde::de::Error::custom(
            "mention label is over the 512-byte limit",
        ));
    }
    Ok(label)
}

fn serialize_cid<S: serde::Serializer>(cid: &RecordCid, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(cid)
}

fn deserialize_cid<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<RecordCid, D::Error> {
    let cid = String::deserialize(deserializer)?;
    RecordCid::parse(&cid)
        .ok_or_else(|| serde::de::Error::custom("mention record CID must be dag-cbor sha2-256"))
}
