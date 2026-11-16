use knot_record::comment::CommentRef;
use knot_record::reaction::ReactionKind;
use knot_record::ticket::TicketState;
use knot_types::{
    AccountDid, AtUri, ContributionPolicy, Datetime, OwnerDid, RecordAddress, RecordCid, RepoName,
    ServiceDid, UnixSeconds, Visibility,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct StoredRef {
    uri: AtUri<String>,
    cid: StoredCid,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredCid {
    Link(RecordCid),
    Text(String),
}

impl TryFrom<StoredCid> for RecordCid {
    type Error = String;

    fn try_from(cid: StoredCid) -> Result<Self, String> {
        match cid {
            StoredCid::Link(cid) => Ok(cid),
            StoredCid::Text(sent) => RecordCid::parse(&sent)
                .ok_or_else(|| format!("`cid` must be a CID, and this one doesn't parse: {sent}")),
        }
    }
}

impl TryFrom<StoredRef> for CommentRef {
    type Error = String;

    fn try_from(reference: StoredRef) -> Result<Self, String> {
        let (_, address) =
            RecordAddress::parse_at_uri(&reference.uri).map_err(|error| error.to_string())?;
        Ok(CommentRef::new(address, reference.cid.try_into()?))
    }
}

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
            subject: raw.subject.try_into()?,
            reply_to: raw.reply_to.map(TryInto::try_into).transpose()?,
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
            subject: CommentRef::try_from(raw.subject)?.address().clone(),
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
    #[serde(default)]
    pub visibility: Visibility,
}

#[derive(Deserialize)]
pub struct StoredDeclaration {
    pub owner: OwnerDid,
    pub name: RepoName,
}
