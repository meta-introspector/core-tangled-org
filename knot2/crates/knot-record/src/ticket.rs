use std::fmt;
use std::str::FromStr;

use jacquard_common::deps::codegen::unicode_segmentation::UnicodeSegmentation;
use knot_types::{AccountDid, BranchName, RecordBody, RecordBodyError, RefName, UnixSeconds};
use serde::{Deserialize, Serialize, Serializer};

use crate::comment::{MarkdownEncoding, markdown_encoding};
use crate::mention::Mention;
use crate::{CreatedAt, Prose, RecordError, encoded};

pub const TICKET_COLLECTION: &str = "org.tangled.track.ticket";

pub const INLINE_MARKUP: &str = "org.tangled.markup.markdown#inline";

collection!(
    ticket_collection,
    TICKET_COLLECTION,
    "Ticket collection is valid nsid"
);

#[derive(Debug, thiserror::Error)]
pub enum ProseError {
    #[error("title is empty")]
    EmptyTitle,
    #[error("title of {0} bytes is over the {MAX_TITLE_BYTES} byte limit")]
    TitleTooLong(usize),
    #[error("title of {0} graphemes is over the {MAX_TITLE_GRAPHEMES} grapheme limit")]
    TitleTooDense(usize),
    #[error("body of {0} bytes is over the {MAX_BODY_BYTES} byte limit")]
    BodyTooLong(usize),
    #[error("body of {0} graphemes is over the {MAX_BODY_GRAPHEMES} grapheme limit")]
    BodyTooDense(usize),
}

pub const MAX_TITLE_BYTES: usize = 1_024;

pub const MAX_TITLE_GRAPHEMES: usize = 256;

pub const MAX_BODY_BYTES: usize = 262_144;

pub const MAX_BODY_GRAPHEMES: usize = 65_536;

pub const MAX_ASSIGNEES: usize = 10;

macro_rules! prose_text {
    (
        text = $name:ident,
        limit = $limit:expr,
        graphemes = $graphemes:expr,
        $(empty = $empty:ident,)?
        long = $long:ident,
        dense = $dense:ident
    ) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(text: impl Into<String>) -> Result<Self, ProseError> {
                let text = text.into();
                $(if text.trim().is_empty() {
                    return Err(ProseError::$empty);
                })?
                match text.len() {
                    len if len > $limit => Err(ProseError::$long(len)),
                    _ => match UnicodeSegmentation::graphemes(text.as_str(), true).count() {
                        counted if counted > $graphemes => Err(ProseError::$dense(counted)),
                        _ => Ok(Self(text)),
                    },
                }
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                Self::new(text).map_err(serde::de::Error::custom)
            }
        }
    };
}

prose_text!(
    text = TicketTitle,
    limit = MAX_TITLE_BYTES,
    graphemes = MAX_TITLE_GRAPHEMES,
    empty = EmptyTitle,
    long = TitleTooLong,
    dense = TitleTooDense
);

prose_text!(
    text = MarkdownBody,
    limit = MAX_BODY_BYTES,
    graphemes = MAX_BODY_GRAPHEMES,
    long = BodyTooLong,
    dense = BodyTooDense
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TicketState {
    #[serde(rename = "open")]
    Open,
    #[serde(rename = "closed")]
    Closed,
    #[serde(rename = "completed")]
    Completed,
}

impl fmt::Display for TicketState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(match self {
            Self::Open => "open",
            Self::Closed => "closed",
            Self::Completed => "completed",
        })
    }
}

pub const MAX_TARGET_BRANCH_BYTES: usize = 244;

#[derive(Debug, thiserror::Error)]
pub enum TargetBranchError {
    #[error("target branch isn't a valid branch name: {0}")]
    Branch(knot_types::ParseError),
    #[error("target branch is the bare branch name, without the refs/ prefix")]
    Prefixed,
    #[error("target branch of {0} bytes is over the {MAX_TARGET_BRANCH_BYTES} byte limit")]
    TooLong(usize),
}

#[derive(Clone)]
pub struct TargetBranch(BranchName);

impl TargetBranch {
    pub fn new(value: impl Into<String>) -> Result<Self, TargetBranchError> {
        let value = value.into();
        let branch = BranchName::new(&value).map_err(TargetBranchError::Branch)?;
        if value.starts_with("refs/") {
            return Err(TargetBranchError::Prefixed);
        }
        if value.len() > MAX_TARGET_BRANCH_BYTES {
            return Err(TargetBranchError::TooLong(value.len()));
        }
        Ok(Self(branch))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn head_ref(&self) -> RefName {
        self.0.head_ref()
    }
}

knot_types::string_id!(@traits_for TargetBranch, TargetBranchError);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketRecord {
    body: Option<MarkdownBody>,
    title: TicketTitle,
    state: TicketState,
    tangled_labels: Option<Vec<crate::label::LabelToken>>,
    assignees: Option<Vec<AccountDid>>,
    target_branch: Option<TargetBranch>,
    created_at: CreatedAt,
    attachments: Option<Vec<crate::attachment::Attachment>>,
    mentions: Option<Vec<Mention>>,
    editor: AccountDid,
}

impl TicketRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        prose: Prose,
        state: TicketState,
        tangled_labels: Option<Vec<crate::label::LabelToken>>,
        assignees: Option<Vec<AccountDid>>,
        target_branch: Option<TargetBranch>,
        attachments: Option<Vec<crate::attachment::Attachment>>,
        mentions: Option<Vec<Mention>>,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            body: prose.body,
            title: prose.title,
            state,
            tangled_labels,
            assignees,
            target_branch,
            created_at: CreatedAt::at(created_at)?,
            attachments,
            mentions,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
struct InlineEncoding<'a> {
    #[serde(rename = "$type")]
    markup_type: &'static str,
    text: &'a TicketTitle,
}

#[derive(Serialize)]
#[serde(tag = "$type", rename = "org.tangled.label.defs#labelToken")]
struct LabelTokenEncoding<'a> {
    key: &'a knot_types::LabelKey,
}

#[derive(Serialize)]
struct TicketEncoding<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<MarkdownEncoding<'a>>,
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    title: InlineEncoding<'a>,
    state: &'a TicketState,
    #[serde(skip_serializing_if = "Option::is_none", rename = "tangledLabels")]
    tangled_labels: Option<Vec<LabelTokenEncoding<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    assignees: &'a Option<Vec<AccountDid>>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "targetBranch")]
    target_branch: &'a Option<TargetBranch>,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for TicketRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        TicketEncoding {
            body: self
                .body
                .as_ref()
                .map(|body| markdown_encoding(body, &self.attachments, &self.mentions)),
            record_type: ticket_collection(),
            title: InlineEncoding {
                markup_type: INLINE_MARKUP,
                text: &self.title,
            },
            state: &self.state,
            tangled_labels: self.tangled_labels.as_ref().map(|tokens| {
                tokens
                    .iter()
                    .map(|token| LabelTokenEncoding { key: token.key() })
                    .collect()
            }),
            assignees: &self.assignees,
            target_branch: &self.target_branch,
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

    const TICKET: &str = "a664626f6479a2647465787466666f72657374652474797065781b6f72672e74616e676c65642e6d61726b75702e6d61726b646f776e65247479706578186f72672e74616e676c65642e747261636b2e7469636b6574657374617465646f70656e657469746c65a26474657874646b656c7065247479706578226f72672e74616e676c65642e6d61726b75702e6d61726b646f776e23696e6c696e656963726561746564417474323032352d30382d31335431333a30313a33365a6d782d746e676c2d656469746f7278206469643a706c633a3366776563646e76746373636a6e72783270346e37616c7a";

    use crate::test_support::editor;

    fn prose(body: Option<&str>) -> Prose {
        Prose::new(
            TicketTitle::new("kelp").unwrap(),
            body.map(|text| MarkdownBody::new(text).unwrap()),
        )
    }

    #[test]
    fn ticket_record_bytes_frozen() {
        let record = TicketRecord::new(
            prose(Some("forest")),
            TicketState::Open,
            None,
            None,
            None,
            None,
            None,
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
        .unwrap();
        let body = record.body().unwrap();
        assert_eq!(
            body.as_bytes(),
            frozen(TICKET).as_slice(),
            "the first emitted ticket must freeze these bytes: absent optionals omitted, seconds precision, utc z"
        );
    }

    #[test]
    fn absent_body_is_omitted() {
        let sent = prose(None);
        let record = TicketRecord::new(
            sent,
            TicketState::Open,
            None,
            None,
            None,
            None,
            None,
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
        .unwrap();
        let bytes = record.body().unwrap();
        let value: serde_json::Value = serde_ipld_dagcbor::from_slice(bytes.as_bytes()).unwrap();
        assert_eq!(value.get("body"), None);
    }

    #[test]
    fn label_tokens_name_their_union_type() {
        let record = TicketRecord::new(
            prose(None),
            TicketState::Open,
            Some(vec![crate::label::LabelToken::new(
                knot_types::LabelKey::new("wontfix").unwrap(),
            )]),
            None,
            None,
            None,
            None,
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
        .unwrap();
        let bytes = record.body().unwrap();
        let value: serde_json::Value = serde_ipld_dagcbor::from_slice(bytes.as_bytes()).unwrap();
        assert_eq!(
            value["tangledLabels"][0],
            serde_json::json!({ "$type": "org.tangled.label.defs#labelToken", "key": "wontfix" })
        );
    }

    #[test]
    fn ticket_state_spells_the_three_tokens() {
        assert_eq!(TicketState::Open.to_string(), "open");
        assert_eq!(TicketState::Closed.to_string(), "closed");
        assert_eq!(TicketState::Completed.to_string(), "completed");
    }

    #[test]
    fn ticket_prose_must_say_something_and_not_too_much() {
        assert!(matches!(
            TicketTitle::new("  "),
            Err(ProseError::EmptyTitle)
        ));
        assert!(MarkdownBody::new("\n").is_ok());
        assert!(matches!(
            TicketTitle::new("k".repeat(MAX_TITLE_BYTES + 1)),
            Err(ProseError::TitleTooLong(_))
        ));
        assert!(matches!(
            MarkdownBody::new("k".repeat(MAX_BODY_BYTES + 1)),
            Err(ProseError::BodyTooLong(_))
        ));
        assert!(matches!(
            TicketTitle::new("e\u{301}".repeat(MAX_TITLE_GRAPHEMES + 1)),
            Err(ProseError::TitleTooDense(_))
        ));
        assert!(matches!(
            MarkdownBody::new("e\u{301}".repeat(MAX_BODY_GRAPHEMES + 1)),
            Err(ProseError::BodyTooDense(_))
        ));
    }
}
