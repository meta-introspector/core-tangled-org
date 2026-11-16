use std::ops::ControlFlow;

use gix_actor::SignatureRef;
use knot_types::{
    AuthorName, BranchName, Email, Oid, OriginUrl, ParseError, RepoPath, TagName, UnixSeconds,
};

use crate::error::ReadsError;

// why? idk. should we let this be deeper
pub const MAX_TREE_DEPTH: usize = 1024;
pub(crate) const MAX_TAG_DEPTH: usize = 32;

pub enum Peeled {
    Commit(CommitOid),
    Tree(TreeOid),
    Blob(Oid),
}

macro_rules! typed_oid {
    ($($name:ident,)*) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub(crate) Oid);

        impl $name {
            pub fn oid(self) -> Oid {
                self.0
            }

            pub fn object_id(self) -> gix_hash::ObjectId {
                self.0.object_id()
            }

            pub fn to_hex(self) -> String {
                self.0.to_hex()
            }
        }
    )*};
}

typed_oid!(CommitOid, TreeOid,);

impl std::fmt::Display for CommitOid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: AuthorName,
    pub email: Email,
    pub time: UnixSeconds,
    pub offset_seconds: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub id: CommitOid,
    pub tree: TreeOid,
    pub parents: Vec<CommitOid>,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SizedEntry {
    pub name: String,
    pub oid: Oid,
    pub kind: EntryKind,
    pub size: u64,
}

impl SizedEntry {
    pub fn tree(&self) -> Option<TreeOid> {
        (self.kind == EntryKind::Tree).then_some(TreeOid(self.oid))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PatchRange {
    pub base: Option<CommitOid>,
    pub head: CommitOid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathEntry {
    pub oid: Oid,
    pub kind: EntryKind,
}

impl PathEntry {
    pub fn tree(&self) -> Option<TreeOid> {
        (self.kind == EntryKind::Tree).then_some(TreeOid(self.oid))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastCommit {
    pub id: CommitOid,
    pub subject: String,
    pub time: UnixSeconds,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchTip {
    Commit(Box<Commit>),
    Opaque {
        id: Oid,
        message: String,
        created_at: UnixSeconds,
    },
}

impl BranchTip {
    pub fn created_at(&self) -> UnixSeconds {
        match self {
            BranchTip::Commit(commit) => commit.committer.time,
            BranchTip::Opaque { created_at, .. } => *created_at,
        }
    }

    pub fn id(&self) -> Oid {
        match self {
            BranchTip::Commit(commit) => commit.id.oid(),
            BranchTip::Opaque { id, .. } => *id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchInfo {
    pub name: BranchName,
    pub tip: BranchTip,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotatedTag {
    pub tagger: Option<Identity>,
    pub pgp_signature: Option<String>,
    pub target: Oid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagInfo {
    pub name: TagName,
    pub id: Oid,
    pub created_at: UnixSeconds,
    pub message: String,
    pub annotated: Option<AnnotatedTag>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submodule {
    pub name: String,
    pub path: RepoPath,
    pub url: OriginUrl,
    pub branch: Option<BranchName>,
}

knot_types::scalar_newtype! {
    pub struct LogSkip(usize);
    pub struct LogLimit(usize);
}

pub(crate) fn identity(signature: SignatureRef<'_>) -> Result<Identity, ReadsError> {
    let time = signature
        .time()
        .map_err(|error| ReadsError::Decode(error.to_string()))?;
    Ok(Identity {
        name: AuthorName::new(signature.name.to_string()),
        email: Email::new(signature.email.to_string()),
        time: UnixSeconds::new(time.seconds),
        offset_seconds: time.offset,
    })
}

pub fn map_kind(kind: gix_object::tree::EntryKind) -> EntryKind {
    use gix_object::tree::EntryKind as Source;
    match kind {
        Source::Tree => EntryKind::Tree,
        Source::Blob => EntryKind::Blob,
        Source::BlobExecutable => EntryKind::BlobExecutable,
        Source::Link => EntryKind::Link,
        Source::Commit => EntryKind::Commit,
    }
}

pub(crate) fn subject_line(message: &str) -> String {
    message.lines().next().unwrap_or_default().to_string()
}

fn strip_config_comment(line: &str) -> String {
    let flow = line.chars().try_fold(
        (String::new(), false, false),
        |(mut out, quoted, escaped), ch| match (escaped, quoted, ch) {
            (false, false, '#' | ';') => ControlFlow::Break(out),
            (false, _, '"') => {
                out.push(ch);
                ControlFlow::Continue((out, !quoted, false))
            }
            (false, _, '\\') => {
                out.push(ch);
                ControlFlow::Continue((out, quoted, true))
            }
            _ => {
                out.push(ch);
                ControlFlow::Continue((out, quoted, false))
            }
        },
    );
    match flow {
        ControlFlow::Continue((out, _, _)) | ControlFlow::Break(out) => out,
    }
}

fn unquote_config_value(raw: &str) -> String {
    raw.trim()
        .chars()
        .fold((String::new(), false), |(mut out, escaped), ch| {
            match (escaped, ch) {
                (true, 'n') => {
                    out.push('\n');
                    (out, false)
                }
                (true, 't') => {
                    out.push('\t');
                    (out, false)
                }
                (true, 'b') => {
                    out.push('\u{0008}');
                    (out, false)
                }
                (true, other) => {
                    out.push(other);
                    (out, false)
                }
                (false, '\\') => (out, true),
                (false, '"') => (out, false),
                (false, other) => {
                    out.push(other);
                    (out, false)
                }
            }
        })
        .0
}

pub(crate) fn parse_gitmodules(content: &str) -> Vec<Submodule> {
    struct Partial {
        name: String,
        path: Option<String>,
        url: Option<String>,
        branch: Option<String>,
    }
    let finish = |partial: Partial| -> Option<Submodule> {
        Some(Submodule {
            name: partial.name,
            path: RepoPath::new(partial.path?).ok()?,
            url: OriginUrl::new(partial.url?),
            branch: partial
                .branch
                .and_then(|branch| BranchName::new(branch).ok()),
        })
    };
    let (mut sections, last) = content.lines().map(strip_config_comment).fold(
        (Vec::new(), None::<Partial>),
        |(mut done, current), line| {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("[submodule \"")
                && let Some(name) = rest.strip_suffix("\"]")
            {
                done.extend(current.and_then(finish));
                return (
                    done,
                    Some(Partial {
                        name: name.to_string(),
                        path: None,
                        url: None,
                        branch: None,
                    }),
                );
            }
            if line.starts_with('[') {
                done.extend(current.and_then(finish));
                return (done, None);
            }
            let current = current.map(|mut partial| {
                if let Some((key, value)) = line.split_once('=') {
                    let value = unquote_config_value(value);
                    match key.trim() {
                        "path" => partial.path = Some(value),
                        "url" => partial.url = Some(value),
                        "branch" => partial.branch = Some(value),
                        _ => {}
                    }
                }
                partial
            });
            (done, current)
        },
    );
    sections.extend(last.and_then(finish));
    sections
}
