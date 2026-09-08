use std::fmt;

use knot_types::{
    AccountDid, AtUri, RecordAddress, RecordBody, RecordBodyError, RepoDid, UnixSeconds,
};
use serde::{Deserialize, Serialize, Serializer};

use crate::{CreatedAt, RecordError, encoded};

pub const ISSUE_COLLECTION: &str = "sh.tangled.repo.issue";

pub const ISSUE_STATE_COLLECTION: &str = "sh.tangled.repo.issue.state";

pub fn issue_collection() -> knot_types::RecordCollection {
    knot_types::RecordCollection::new(ISSUE_COLLECTION).expect("Issue collection is valid nsid")
}

pub fn issue_state_collection() -> knot_types::RecordCollection {
    knot_types::RecordCollection::new(ISSUE_STATE_COLLECTION)
        .expect("Issue state collection is valid nsid")
}

#[derive(Debug, thiserror::Error)]
pub enum ProseError {
    #[error("title is empty")]
    EmptyTitle,
    #[error("title of {0} bytes is over the {MAX_TITLE_BYTES} byte limit")]
    TitleTooLong(usize),
    #[error("body is empty")]
    EmptyBody,
    #[error("body of {0} bytes is over the {MAX_BODY_BYTES} byte limit")]
    BodyTooLong(usize),
    #[error("{0} mentions are over the {MAX_MENTIONS} limit")]
    TooManyMentions(usize),
    #[error("{0} references are over the {MAX_REFERENCES} limit")]
    TooManyReferences(usize),
}

pub const MAX_TITLE_BYTES: usize = 1_024;

pub const MAX_BODY_BYTES: usize = 500_000;

macro_rules! prose_text {
    (text = $name:ident, limit = $limit:expr, empty = $empty:ident, long = $long:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(text: impl Into<String>) -> Result<Self, ProseError> {
                let text = text.into();
                match (text.trim().is_empty(), text.len()) {
                    (true, _) => Err(ProseError::$empty),
                    (false, len) if len > $limit => Err(ProseError::$long(len)),
                    (false, _) => Ok(Self(text)),
                }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}

prose_text!(
    text = IssueTitle,
    limit = MAX_TITLE_BYTES,
    empty = EmptyTitle,
    long = TitleTooLong
);

prose_text!(
    text = MarkdownBody,
    limit = MAX_BODY_BYTES,
    empty = EmptyBody,
    long = BodyTooLong
);

pub const MAX_MENTIONS: usize = 64;

pub const MAX_REFERENCES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueProse {
    title: IssueTitle,
    body: Option<MarkdownBody>,
    mentions: Option<Vec<AccountDid>>,
    references: Option<Vec<AtUri<String>>>,
}

impl IssueProse {
    pub fn new(
        title: IssueTitle,
        body: Option<MarkdownBody>,
        mentions: Option<Vec<AccountDid>>,
        references: Option<Vec<AtUri<String>>>,
    ) -> Result<Self, ProseError> {
        let mentioned = mentions.as_ref().map_or(0, Vec::len);
        let referenced = references.as_ref().map_or(0, Vec::len);
        match (mentioned > MAX_MENTIONS, referenced > MAX_REFERENCES) {
            (true, _) => Err(ProseError::TooManyMentions(mentioned)),
            (_, true) => Err(ProseError::TooManyReferences(referenced)),
            (false, false) => Ok(Self {
                title,
                body,
                mentions,
                references,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRecord {
    body: Option<MarkdownBody>,
    repo: RepoDid,
    title: IssueTitle,
    mentions: Option<Vec<AccountDid>>,
    created_at: CreatedAt,
    references: Option<Vec<AtUri<String>>>,
    editor: AccountDid,
}

impl IssueRecord {
    pub fn new(
        repo: RepoDid,
        prose: IssueProse,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            body: prose.body,
            repo,
            title: prose.title,
            mentions: prose.mentions,
            created_at: CreatedAt::at(created_at)?,
            references: prose.references,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
struct IssueEncoding<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    body: &'a Option<MarkdownBody>,
    repo: &'a RepoDid,
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    title: &'a IssueTitle,
    #[serde(skip_serializing_if = "Option::is_none")]
    mentions: &'a Option<Vec<AccountDid>>,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(skip_serializing_if = "Option::is_none")]
    references: &'a Option<Vec<AtUri<String>>>,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for IssueRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        IssueEncoding {
            body: &self.body,
            repo: &self.repo,
            record_type: issue_collection(),
            title: &self.title,
            mentions: &self.mentions,
            created_at: &self.created_at,
            references: &self.references,
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IssueState {
    #[serde(rename = "sh.tangled.repo.issue.state.open")]
    Open,
    #[serde(rename = "sh.tangled.repo.issue.state.closed")]
    Closed,
}

impl fmt::Display for IssueState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(match self {
            Self::Open => "sh.tangled.repo.issue.state.open",
            Self::Closed => "sh.tangled.repo.issue.state.closed",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueStateRecord {
    repo: RepoDid,
    issue: RecordAddress,
    state: IssueState,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl IssueStateRecord {
    pub fn new(
        repo: RepoDid,
        issue: RecordAddress,
        state: IssueState,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        if issue.collection() != &issue_collection() {
            return Err(RecordError::Malformed(format!(
                "a state transition belongs to an issue in {}, not {}",
                issue_collection(),
                issue.collection()
            )));
        }
        Ok(Self {
            repo,
            issue,
            state,
            created_at: CreatedAt::at(created_at)?,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
struct IssueStateEncoding<'a> {
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    issue: AtUri<String>,
    state: &'a IssueState,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for IssueStateRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        IssueStateEncoding {
            record_type: issue_state_collection(),
            issue: self.issue.at_uri(&self.repo),
            state: &self.state,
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
    use knot_types::RecordRkey;

    const ISSUE: &str = "a664626f647966666f72657374647265706f6d6469643a706c633a73717569646524747970657573682e74616e676c65642e7265706f2e6973737565657469746c65646b656c706963726561746564417474323032352d30382d31335431333a30313a33365a6d782d746e676c2d656469746f7278206469643a706c633a3366776563646e76746373636a6e72783270346e37616c7a";

    fn editor() -> AccountDid {
        AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap()
    }

    fn squid() -> RepoDid {
        RepoDid::new("did:plc:squid").unwrap()
    }

    fn prose(body: Option<&str>, mentions: Option<Vec<AccountDid>>) -> IssueProse {
        IssueProse::new(
            IssueTitle::new("kelp").unwrap(),
            body.map(|text| MarkdownBody::new(text).unwrap()),
            mentions,
            None,
        )
        .unwrap()
    }

    #[test]
    fn issue_record_bytes_frozen() {
        let record = IssueRecord::new(
            squid(),
            prose(Some("forest"), None),
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
        .unwrap();
        let body = record.body().unwrap();
        assert_eq!(
            body.as_bytes(),
            frozen(ISSUE).as_slice(),
            "the first emitted issue must freeze these bytes: length-first key order, absent optionals omitted, seconds precision, utc z"
        );
    }

    #[test]
    fn absent_body_is_omitted_but_sent_empty_list_is_kept() {
        let sent = prose(None, Some(Vec::new()));
        let record =
            IssueRecord::new(squid(), sent, UnixSeconds::new(1_755_090_096), editor()).unwrap();
        let bytes = record.body().unwrap();
        let value: serde_json::Value = serde_ipld_dagcbor::from_slice(bytes.as_bytes()).unwrap();
        assert_eq!(value.get("body"), None);
        assert_eq!(value["mentions"], serde_json::json!([]));
        assert_eq!(value.get("references"), None);
    }

    #[test]
    fn state_record_embeds_lexicon_token_and_parent_uri() {
        let record = IssueStateRecord::new(
            squid(),
            RecordAddress::new(
                issue_collection(),
                RecordRkey::new("3lubrptx57d22").unwrap(),
            ),
            IssueState::Closed,
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
        .unwrap();
        let value: serde_json::Value =
            serde_ipld_dagcbor::from_slice(record.body().unwrap().as_bytes()).unwrap();
        assert_eq!(value["$type"], ISSUE_STATE_COLLECTION);
        assert_eq!(value["state"], "sh.tangled.repo.issue.state.closed");
        assert_eq!(
            value["issue"],
            "at://did:plc:squid/sh.tangled.repo.issue/3lubrptx57d22"
        );
        assert_eq!(value["x-tngl-editor"], editor().as_str());
    }

    #[test]
    fn state_transition_rejects_foreign_collection() {
        let rejected = IssueStateRecord::new(
            squid(),
            RecordAddress::new(
                knot_types::RecordCollection::new("sh.tangled.repo.gitRef").unwrap(),
                RecordRkey::new("3lubrptx57d22").unwrap(),
            ),
            IssueState::Open,
            UnixSeconds::new(1_755_090_096),
            editor(),
        );
        assert!(rejected.is_err());
    }

    #[test]
    fn issue_prose_must_say_something_and_not_too_much() {
        assert!(matches!(IssueTitle::new("  "), Err(ProseError::EmptyTitle)));
        assert!(matches!(
            MarkdownBody::new("\n"),
            Err(ProseError::EmptyBody)
        ));
        assert!(matches!(
            IssueTitle::new("k".repeat(MAX_TITLE_BYTES + 1)),
            Err(ProseError::TitleTooLong(_))
        ));
        assert!(matches!(
            MarkdownBody::new("k".repeat(MAX_BODY_BYTES + 1)),
            Err(ProseError::BodyTooLong(_))
        ));
    }
}
