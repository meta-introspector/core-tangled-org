use serde::Deserialize as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Issue,
    Pull,
}

impl Kind {
    pub fn noun(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::Pull => "pull request",
        }
    }

    pub fn path(self) -> &'static str {
        match self {
            Self::Issue => "issues",
            Self::Pull => "pulls",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Markup {
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Profile {
    pub did: String,
    #[serde(default)]
    pub handle: Option<String>,
}

impl Profile {
    pub fn name(&self) -> &str {
        self.handle.as_deref().unwrap_or(&self.did)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Label {
    pub key: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LabelDef {
    pub key: String,
    pub name: String,
    pub color: Option<(u8, u8, u8)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketValue {
    #[serde(default)]
    pub title: Markup,
    #[serde(default)]
    pub body: Option<Markup>,
    #[serde(default)]
    pub tangled_labels: Vec<Label>,
    #[serde(default)]
    pub assignees: Vec<String>,
    #[serde(default)]
    pub target_branch: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TicketWire {
    uri: String,
    #[serde(default)]
    cid: Option<String>,
    #[serde(default)]
    author: Profile,
    #[serde(default)]
    state: String,
    #[serde(default)]
    comment_count: Option<i64>,
    #[serde(default)]
    value: TicketValue,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ticket {
    pub uri: String,
    pub cid: Option<String>,
    pub author: Profile,
    pub title: Markup,
    pub body: Option<Markup>,
    pub state: String,
    pub tangled_labels: Vec<Label>,
    pub assignees: Vec<String>,
    pub target_branch: Option<String>,
    pub created_at: String,
    pub comment_count: Option<i64>,
    #[serde(skip)]
    rkey: String,
}

impl Ticket {
    pub fn from_value(value: &serde_json::Value) -> Result<Self, serde_json::Error> {
        let wire = TicketWire::deserialize(value)?;
        Ok(Self {
            rkey: rkey_of(&wire.uri),
            uri: wire.uri,
            cid: wire.cid,
            author: wire.author,
            title: wire.value.title,
            body: wire.value.body,
            state: wire.state,
            tangled_labels: wire.value.tangled_labels,
            assignees: wire.value.assignees,
            target_branch: wire.value.target_branch,
            created_at: wire.value.created_at,
            comment_count: wire.comment_count,
        })
    }

    pub fn rkey(&self) -> &str {
        &self.rkey
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub uri: String,
    #[serde(default)]
    pub body: Option<Markup>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub editor: Option<String>,
    #[serde(default)]
    pub subject: Option<RecordRef>,
    #[serde(default)]
    pub reply_to: Option<RecordRef>,
    #[serde(default)]
    pub embed: Option<CommentPin>,
    #[serde(skip_deserializing)]
    pub author: Profile,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecordRef {
    pub uri: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CommentPin {
    #[serde(default)]
    pub commit: String,
}

impl Comment {
    pub fn from_value(value: &serde_json::Value) -> Result<Self, serde_json::Error> {
        let mut comment = Self::deserialize(value)?;
        comment.author.did = comment
            .editor
            .clone()
            .filter(|editor| editor.starts_with("did:"))
            .unwrap_or_else(|| authority_of(&comment.uri));
        Ok(comment)
    }
}

fn rkey_of(uri: &str) -> String {
    jacquard_common::types::string::AtUri::new(uri)
        .ok()
        .and_then(|parsed| parsed.rkey().map(|rkey| rkey.as_str().to_owned()))
        .unwrap_or_else(|| uri.to_owned())
}

fn authority_of(uri: &str) -> String {
    jacquard_common::types::string::AtUri::new(uri)
        .map(|parsed| parsed.authority().as_str().to_owned())
        .unwrap_or_default()
}
