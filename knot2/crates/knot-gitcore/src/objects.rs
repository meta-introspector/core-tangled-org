use knot_types::{AuthorName, Email, ObjectFormat, Oid, ParseError, UnixSeconds};

use crate::error::CoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: AuthorName,
    pub email: Email,
    pub time: UnixSeconds,
    pub offset_seconds: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub id: Oid,
    pub tree: Oid,
    pub parents: Vec<Oid>,
    pub author: Identity,
    pub committer: Identity,
    pub message: String,
    pub pgp_signature: Option<String>,
    pub merge_tag: Option<String>,
    pub extra_headers: Vec<(String, Vec<u8>)>,
}

impl Commit {
    pub fn change_id(&self) -> Option<CommitChangeId> {
        self.extra_headers
            .iter()
            .find(|(name, _)| name == "change-id")
            .and_then(|(_, value)| std::str::from_utf8(value).ok())
            .and_then(|value| CommitChangeId::new(value).ok())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitChangeId(String);

impl CommitChangeId {
    pub fn new(value: impl Into<String>) -> Result<Self, ParseError> {
        let value = value.into();
        let valid =
            !value.is_empty() && value.len() <= 100 && value.chars().all(|c| c.is_ascii_graphic());
        match valid {
            true => Ok(Self(value)),
            false => Err(ParseError::Invalid {
                kind: "commit change-id",
                value,
            }),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for CommitChangeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Tree,
    Blob,
    BlobExecutable,
    Link,
    Commit,
}

impl EntryKind {
    pub fn mode_octal(self) -> &'static str {
        match self {
            EntryKind::Tree => "0040000",
            EntryKind::Blob => "0100644",
            EntryKind::BlobExecutable => "0100755",
            EntryKind::Link => "0120000",
            EntryKind::Commit => "0160000",
        }
    }

    pub fn is_file(self) -> bool {
        matches!(self, EntryKind::Blob | EntryKind::BlobExecutable)
    }

    pub fn from_git_mode(mode: &str) -> Option<EntryKind> {
        match mode.trim() {
            "100644" | "100664" => Some(EntryKind::Blob),
            "100755" => Some(EntryKind::BlobExecutable),
            "120000" => Some(EntryKind::Link),
            "160000" => Some(EntryKind::Commit),
            "040000" | "40000" => Some(EntryKind::Tree),
            _ => None,
        }
    }
}

impl From<EntryKind> for gix_object::tree::EntryKind {
    fn from(kind: EntryKind) -> Self {
        match kind {
            EntryKind::Tree => Self::Tree,
            EntryKind::Blob => Self::Blob,
            EntryKind::BlobExecutable => Self::BlobExecutable,
            EntryKind::Link => Self::Link,
            EntryKind::Commit => Self::Commit,
        }
    }
}

impl From<gix_object::tree::EntryKind> for EntryKind {
    fn from(kind: gix_object::tree::EntryKind) -> Self {
        use gix_object::tree::EntryKind as Source;
        match kind {
            Source::Tree => EntryKind::Tree,
            Source::Blob => EntryKind::Blob,
            Source::BlobExecutable => EntryKind::BlobExecutable,
            Source::Link => EntryKind::Link,
            Source::Commit => EntryKind::Commit,
        }
    }
}

pub fn map_kind(kind: gix_object::tree::EntryKind) -> EntryKind {
    kind.into()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub name: String,
    pub oid: Oid,
    pub kind: EntryKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    pub entries: Vec<TreeEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CommitRange {
    pub base: Oid,
    pub head: Oid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    Commit,
    Tree,
    Blob,
    Tag,
}

impl ObjectKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ObjectKind::Commit => "commit",
            ObjectKind::Tree => "tree",
            ObjectKind::Blob => "blob",
            ObjectKind::Tag => "tag",
        }
    }
}

impl From<gix_object::Kind> for ObjectKind {
    fn from(kind: gix_object::Kind) -> Self {
        match kind {
            gix_object::Kind::Commit => ObjectKind::Commit,
            gix_object::Kind::Tree => ObjectKind::Tree,
            gix_object::Kind::Blob => ObjectKind::Blob,
            gix_object::Kind::Tag => ObjectKind::Tag,
        }
    }
}

impl From<ObjectKind> for gix_object::Kind {
    fn from(kind: ObjectKind) -> Self {
        match kind {
            ObjectKind::Commit => gix_object::Kind::Commit,
            ObjectKind::Tree => gix_object::Kind::Tree,
            ObjectKind::Blob => gix_object::Kind::Blob,
            ObjectKind::Tag => gix_object::Kind::Tag,
        }
    }
}

fn decode(error: impl std::fmt::Display) -> CoreError {
    CoreError::Decode(error.to_string())
}

fn hash_kind(oid: Oid) -> gix_hash::Kind {
    oid.object_id().kind()
}

pub fn identity(signature: gix_actor::SignatureRef<'_>) -> Result<Identity, CoreError> {
    let time = signature.time().map_err(decode)?;
    Ok(Identity {
        name: AuthorName::new(signature.name.to_string()),
        email: Email::new(signature.email.to_string()),
        time: UnixSeconds::new(time.seconds),
        offset_seconds: time.offset,
    })
}

// mirrors what gix::Commit's accessors do on the same bytes,
// so a commit parsed here and one read through gix come out equal
pub fn parse_commit(id: Oid, data: &[u8]) -> Result<Commit, CoreError> {
    let kind = hash_kind(id);
    let iter = || gix_object::CommitRefIter::from_bytes(data, kind);
    let tree = Oid::from(iter().tree_id().map_err(decode)?);
    let parents = iter().parent_ids().map(Oid::from).collect();
    let author = identity(iter().author().map_err(decode)?.trim())?;
    let committer = identity(iter().committer().map_err(decode)?.trim())?;
    let message = iter().message().map_err(decode)?.to_string();
    let decoded = gix_object::CommitRef::from_bytes(data, kind).map_err(decode)?;
    let (mut pgp_signature, mut merge_tag) = (None, None);
    let extra_headers = decoded
        .extra_headers
        .iter()
        .filter_map(|(name, value)| match name.to_string().as_str() {
            "gpgsig" => {
                pgp_signature = Some(value.to_string());
                None
            }
            "mergetag" => {
                merge_tag = Some(value.to_string());
                None
            }
            other => Some((other.to_string(), value.to_vec())),
        })
        .collect();
    Ok(Commit {
        id,
        tree,
        parents,
        author,
        committer,
        message,
        pgp_signature,
        merge_tag,
        extra_headers,
    })
}

pub fn commit_tree(id: Oid, data: &[u8]) -> Result<Oid, CoreError> {
    gix_object::CommitRefIter::from_bytes(data, hash_kind(id))
        .tree_id()
        .map(Oid::from)
        .map_err(decode)
}

pub fn commit_parents(id: Oid, data: &[u8]) -> Vec<Oid> {
    gix_object::CommitRefIter::from_bytes(data, hash_kind(id))
        .parent_ids()
        .map(Oid::from)
        .collect()
}

pub fn commit_time(id: Oid, data: &[u8]) -> Result<i64, CoreError> {
    let committer = gix_object::CommitRefIter::from_bytes(data, hash_kind(id))
        .committer()
        .map_err(decode)?;
    Ok(committer.time().map_err(decode)?.seconds)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTag {
    pub tagger: Option<Identity>,
    pub message: String,
    pub pgp_signature: Option<String>,
    pub target: Oid,
    pub target_kind: ObjectKind,
}

pub fn parse_tag(id: Oid, data: &[u8]) -> Result<ParsedTag, CoreError> {
    let decoded = gix_object::TagRef::from_bytes(data, hash_kind(id)).map_err(decode)?;
    let tagger = decoded.tagger().map_err(decode)?.map(identity).transpose()?;
    Ok(ParsedTag {
        tagger,
        message: decoded.message.to_string(),
        pgp_signature: decoded.pgp_signature.map(|signature| signature.to_string()),
        target: Oid::from(decoded.target()),
        target_kind: decoded.target_kind.into(),
    })
}

pub fn parse_tree(id: Oid, data: &[u8]) -> Result<Tree, CoreError> {
    let decoded = gix_object::TreeRef::from_bytes(data, hash_kind(id)).map_err(decode)?;
    Ok(Tree {
        entries: decoded
            .entries
            .iter()
            .map(|entry| TreeEntry {
                name: entry.filename.to_string(),
                oid: Oid::from(entry.oid.to_owned()),
                kind: map_kind(entry.mode.kind()),
            })
            .collect(),
    })
}

pub fn null_oid(format: ObjectFormat) -> Oid {
    format.null_oid()
}
