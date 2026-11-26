//! The ticket: the record under every issue and every pull request.
//!
//! # What a ticket is
//!
//! Tangled keeps issues and pull requests in one record type,
//! `org.tangled.track.ticket`. A ticket has a title, a body, a state, labels
//! and assignees. The ticket lives in the repository, under the DID of the
//! repository.
//!
//! The only difference between an issue and a pull request is the
//! `targetBranch` field:
//!
//! - A ticket with no target branch is an **issue**.
//! - A ticket with a target branch is a **pull request**. The code of a pull
//!   request is in its [patches](crate::models::pulls::Patch). Each patch is
//!   one version.
//!
//! The appview uses the same rule. Thus this module only has the types. The
//! calls are on the handlers:
//!
//! | Handler | Model | What it adds to the ticket |
//! | --- | --- | --- |
//! | [`IssueHandler`](crate::issues::IssueHandler) | [`Issue`](crate::models::issues::Issue) | Nothing. An issue is a ticket. |
//! | [`PullHandler`](crate::pulls::PullHandler) | [`Pull`](crate::models::pulls::Pull) | The patches of the pull request. |
//!
//! Both models dereference to [`Ticket`], so `issue.title()` and
//! `pull.title()` work.
//!
//! # State
//!
//! Issues and pull requests use one [`TicketState`]. An issue is open or
//! closed. A pull request can also be completed, which means merged.

use std::fmt;
use std::str::FromStr;

use crate::error::{Error, Result};
use crate::util::decode;

/// The `org.tangled.track.ticket` record, as the lexicon generates it.
///
/// [`Ticket::record`] has this type.
pub use lexicons::org_tangled::track::ticket::Ticket as TicketRecord;

/// The NSID of the ticket collection.
pub const TICKET_COLLECTION: &str =
    <TicketRecord as jacquard_common::types::collection::Collection>::NSID;

/// The state of a ticket.
///
/// You can parse a state from its name. `merged` is also `Completed`:
///
/// ```
/// use tangled::models::tickets::TicketState;
///
/// assert_eq!("open".parse::<TicketState>().unwrap(), TicketState::Open);
/// assert_eq!("merged".parse::<TicketState>().unwrap(), TicketState::Completed);
/// assert_eq!(TicketState::Completed.as_str(), "completed");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TicketState {
    /// The ticket is open.
    Open,
    /// The ticket is closed.
    Closed,
    /// The pull request is merged. An issue does not have this state.
    Completed,
}

impl TicketState {
    /// All states.
    pub const ALL: [Self; 3] = [Self::Open, Self::Closed, Self::Completed];

    /// Returns the value of the state in the record: `open`, `closed` or
    /// `completed`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
            Self::Completed => "completed",
        }
    }
}

impl fmt::Display for TicketState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TicketState {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        match value.to_ascii_lowercase().as_str() {
            "open" => Ok(Self::Open),
            "closed" => Ok(Self::Closed),
            "completed" | "merged" => Ok(Self::Completed),
            _ => Err(Error::invalid("ticket state", value)),
        }
    }
}

impl serde::Serialize for TicketState {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for TicketState {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// The kind of a ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TicketKind {
    /// A ticket with no target branch.
    Issue,
    /// A ticket with a target branch.
    Pull,
}

impl TicketKind {
    /// Returns `issue` or `pull`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::Pull => "pull",
        }
    }

    /// Returns `an issue` or `a pull request`.
    pub const fn noun(self) -> &'static str {
        match self {
            Self::Issue => "an issue",
            Self::Pull => "a pull request",
        }
    }
}

/// The account that opened a ticket.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Author {
    /// The DID of the account.
    pub did: jacquard_common::types::string::Did,
    /// The handle of the account, if the appview knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<jacquard_common::types::string::Handle>,
}

impl Author {
    /// Returns the handle, or the DID if there is no handle.
    pub fn name(&self) -> &str {
        self.handle.as_ref().map_or(
            self.did.as_str(),
            jacquard_common::types::string::Handle::as_str,
        )
    }
}

/// A ticket, with the data that the appview adds to the record.
///
/// [`Issue`](crate::models::issues::Issue) and [`Pull`](crate::models::pulls::Pull) dereference
/// to this type.
///
/// The serialized form has the record under `value`, the same as a list item
/// from the appview:
///
/// ```json
/// { "uri": "at://…", "cid": "…", "author": { "did": "…", "handle": "…" },
///   "state": "open", "commentCount": 2, "value": { "title": { "text": "…" } } }
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ticket {
    /// The AT URI of the ticket record.
    pub uri: jacquard_common::types::string::AtUri,
    /// The CID of the ticket record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cid: Option<jacquard_common::types::cid::Cid>,
    /// The account that opened the ticket. This is not the account that edited
    /// or closed it last.
    pub author: Author,
    /// The state of the ticket now.
    pub state: TicketState,
    /// The number of comments.
    #[serde(default)]
    pub comment_count: u64,
    /// The ticket record: the title, the body, the labels, the assignees and
    /// the target branch.
    #[serde(rename = "value")]
    pub record: TicketRecord,
}

impl Ticket {
    /// Returns the title.
    pub fn title(&self) -> &str {
        title_of(&self.record)
    }

    /// Returns the body, if the ticket has one.
    pub fn body(&self) -> Option<&str> {
        match self.record.body.as_ref()? {
            lexicons::org_tangled::track::ticket::TicketBody::Markdown(body) => {
                Some(body.text.as_str())
            }
            _ => None,
        }
    }

    /// Returns the keys of the labels of the ticket. To get the names and the
    /// colors, use [`labels`](Self::labels).
    pub fn label_keys(&self) -> Vec<String> {
        label_keys_of(&self.record)
    }

    /// Matches the label keys of the ticket with the label definitions of
    /// the repository, and returns the labels in the order of the ticket.
    ///
    /// Get the definitions with
    /// [`LabelHandler::list`](crate::labels::LabelHandler#method.list). A key that has
    /// no definition comes back with the key as its name and no color.
    pub fn labels(
        &self,
        definitions: &[crate::models::LabelDefinition],
    ) -> Vec<crate::models::LabelDefinition> {
        let repo = self.repo().ok();
        self.label_keys()
            .into_iter()
            .filter_map(
                |key| match definitions.iter().find(|label| label.key == key) {
                    Some(label) => Some(label.clone()),
                    None => {
                        let uri = crate::models::labels::label_uri(repo.as_ref()?, &key).ok()?;
                        Some(crate::models::LabelDefinition {
                            uri,
                            name: key.clone(),
                            key,
                            color: None,
                        })
                    }
                },
            )
            .collect()
    }

    /// Returns the DIDs of the accounts that work on the ticket.
    pub fn assignees(&self) -> &[jacquard_common::types::string::Did] {
        self.record.assignees.as_deref().unwrap_or_default()
    }

    /// Returns the target branch. Only a pull request has one.
    pub fn target_branch(&self) -> Option<&str> {
        self.record.target_branch.as_deref()
    }

    /// Returns the kind of the ticket.
    pub fn kind(&self) -> TicketKind {
        if self.is_pull() {
            TicketKind::Pull
        } else {
            TicketKind::Issue
        }
    }

    /// Returns `true` if the ticket is a pull request: it has a target branch.
    pub fn is_pull(&self) -> bool {
        self.record.target_branch.is_some()
    }

    /// Returns the record key of the ticket.
    pub fn rkey(&self) -> String {
        crate::util::rkey_of(&self.uri).unwrap_or_default()
    }

    /// Returns the DID of the repository of the ticket.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if the authority of the AT URI is not a DID.
    pub fn repo(&self) -> Result<jacquard_common::types::string::Did> {
        crate::util::did_of(&self.uri)
    }

    pub(crate) fn from_parts(
        uri: jacquard_common::types::string::AtUri,
        cid: Option<jacquard_common::types::cid::Cid>,
        author: Author,
        state: Option<&str>,
        comment_count: u64,
        record: serde_json::Value,
    ) -> Result<Self> {
        let record: TicketRecord = decode(TICKET_COLLECTION, record)?;
        let state = state.unwrap_or(record.state.as_str()).parse()?;
        Ok(Self {
            uri,
            cid,
            author,
            state,
            comment_count,
            record,
        })
    }
}

/// Makes the AT URI of a ticket from the repository DID and the record key.
///
/// # Errors
///
/// Returns [`Error::Invalid`] if `rkey` is not a valid record key.
///
/// # Example
///
/// ```
/// use tangled::models::tickets::ticket_uri;
///
/// let repo = tangled::Did::new_owned("did:plc:repo").unwrap();
/// let uri = ticket_uri(&repo, "42").unwrap();
/// assert_eq!(uri.as_str(), "at://did:plc:repo/org.tangled.track.ticket/42");
/// ```
pub fn ticket_uri(
    repo: &jacquard_common::types::string::Did,
    rkey: &str,
) -> Result<jacquard_common::types::string::AtUri> {
    jacquard_common::types::string::AtUri::from_parts_owned(repo.as_str(), TICKET_COLLECTION, rkey)
        .map_err(|_| Error::invalid("ticket id", rkey))
}

pub(crate) fn title_of(record: &TicketRecord) -> &str {
    match &record.title {
        lexicons::org_tangled::track::ticket::TicketTitle::MarkdownInline(title) => {
            title.text.as_str()
        }
        _ => "",
    }
}

pub(crate) fn label_keys_of(record: &TicketRecord) -> Vec<String> {
    let tokens = serde_json::to_value(&record.tangled_labels).unwrap_or_default();
    tokens
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|token| token.get("key")?.as_str().map(str::to_owned))
        .collect()
}
