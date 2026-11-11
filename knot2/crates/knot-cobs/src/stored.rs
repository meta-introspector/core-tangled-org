use knot_record::comment::CommentRef;
use knot_record::reaction::ReactionKind;
use knot_record::ticket::TicketState;
use knot_types::{
    AccountDid, ContributionPolicy, Datetime, OwnerDid, RecordAddress, RepoName, ServiceDid,
    UnixSeconds,
};
use serde::Deserialize;

use crate::comment::{StoredRef, stored_ref};

#[derive(Deserialize)]
pub struct Editor {
    #[serde(rename = "x-tngl-editor", default)]
    pub editor: Option<AccountDid>,
}

#[derive(Deserialize)]
pub struct Stamp {
    #[serde(rename = "createdAt")]
    created_at: Datetime,
    #[serde(rename = "x-tngl-editor", default)]
    pub editor: Option<AccountDid>,
}

impl Stamp {
    pub fn created_at(&self) -> UnixSeconds {
        UnixSeconds::new(self.created_at.as_ref().timestamp())
    }
}

#[derive(Deserialize)]
pub struct StoredTicket {
    pub state: TicketState,
    #[serde(default)]
    pub assignees: Option<Vec<AccountDid>>,
}

#[derive(Deserialize)]
#[serde(try_from = "RawComment")]
pub struct StoredComment {
    pub subject: CommentRef,
    pub reply_to: Option<CommentRef>,
}

#[derive(Deserialize)]
struct RawComment {
    subject: StoredRef,
    #[serde(rename = "replyTo", default)]
    reply_to: Option<StoredRef>,
}

impl TryFrom<RawComment> for StoredComment {
    type Error = String;

    fn try_from(raw: RawComment) -> Result<Self, String> {
        Ok(Self {
            subject: stored_ref(raw.subject)?,
            reply_to: raw.reply_to.map(stored_ref).transpose()?,
        })
    }
}

#[derive(Deserialize)]
#[serde(try_from = "RawReaction")]
pub struct StoredReaction {
    pub subject: RecordAddress,
    pub reaction: ReactionKind,
    pub editor: Option<AccountDid>,
}

#[derive(Deserialize)]
struct RawReaction {
    subject: StoredRef,
    reaction: ReactionKind,
    #[serde(rename = "x-tngl-editor", default)]
    editor: Option<AccountDid>,
}

impl TryFrom<RawReaction> for StoredReaction {
    type Error = String;

    fn try_from(raw: RawReaction) -> Result<Self, String> {
        Ok(Self {
            subject: stored_ref(raw.subject)?.address().clone(),
            reaction: raw.reaction,
            editor: raw.editor,
        })
    }
}

#[derive(Deserialize)]
pub struct StoredManifest {
    pub declaration: StoredDeclaration,
    #[serde(default)]
    pub spindle: Option<ServiceDid>,
    #[serde(rename = "contributionPolicy", default)]
    pub contribution_policy: Option<ContributionPolicy>,
}

#[derive(Deserialize)]
pub struct StoredDeclaration {
    pub owner: OwnerDid,
    pub name: RepoName,
}
