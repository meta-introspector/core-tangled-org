use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::Value;

use knot_runtime::UnixMicros;
use knot_types::{
    AccountDid, ChangedFiles, Email, LanguageBytes, LanguageName, ObjectFormat, Oid, OwnerDid,
    PushOptions, RefName, RefTransition, RepoDid, RepoPath, Tid,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct EventCursor(i64);

impl EventCursor {
    pub const START: Self = Self(0);

    pub fn new(nanos: i64) -> Self {
        Self(nanos)
    }

    pub fn get(self) -> i64 {
        self.0
    }

    pub fn from_unix_micros(micros: UnixMicros) -> Self {
        Self((micros.get() as i64).saturating_mul(1_000))
    }
}

pub trait Publish: Serialize {
    const NSID: &'static str;
}

#[derive(Debug, Clone, Serialize)]
pub struct Event {
    pub rkey: Tid,
    pub nsid: &'static str,
    #[serde(rename = "event")]
    pub payload: Value,
    pub created: EventCursor,
}

// `sh.tangled.git.refUpdate` requires ref, oldSha and newSha,
// so a record about no ref at all sends "" for the three rather than `null`.
#[derive(Debug, Clone)]
enum RefChange {
    Absent,
    Applied {
        ref_name: RefName,
        old_sha: Oid,
        new_sha: Oid,
    },
}

impl Serialize for RefChange {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(3))?;
        match self {
            Self::Absent => {
                map.serialize_entry("ref", "")?;
                map.serialize_entry("oldSha", "")?;
                map.serialize_entry("newSha", "")?;
            }
            Self::Applied {
                ref_name,
                old_sha,
                new_sha,
            } => {
                map.serialize_entry("ref", ref_name.as_str())?;
                map.serialize_entry("oldSha", &old_sha.to_hex())?;
                map.serialize_entry("newSha", &new_sha.to_hex())?;
            }
        }
        map.end()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct GitRefUpdate {
    #[serde(rename = "$type")]
    record_type: &'static str,
    #[serde(rename = "changedFiles", skip_serializing_if = "Vec::is_empty")]
    changed_files: Vec<RepoPath>,
    #[serde(rename = "committerDid")]
    committer_did: AccountDid,
    meta: Option<RefUpdateMeta>,
    #[serde(rename = "ownerDid", skip_serializing_if = "Option::is_none")]
    owner_did: Option<OwnerDid>,
    #[serde(rename = "pushOptions", skip_serializing_if = "PushOptions::is_empty")]
    push_options: PushOptions,
    #[serde(flatten)]
    change: RefChange,
    repo: RepoDid,
}

impl GitRefUpdate {
    pub fn new(repo: RepoDid, owner: Option<OwnerDid>, committer: AccountDid) -> Self {
        Self {
            record_type: Self::NSID,
            changed_files: Vec::new(),
            committer_did: committer,
            meta: None,
            owner_did: owner,
            push_options: PushOptions::default(),
            change: RefChange::Absent,
            repo,
        }
    }

    pub fn on_ref(
        mut self,
        ref_name: RefName,
        transition: RefTransition,
        format: ObjectFormat,
    ) -> Self {
        self.change = RefChange::Applied {
            ref_name,
            old_sha: transition.old_oid().unwrap_or_else(|| format.null_oid()),
            new_sha: transition.new_oid().unwrap_or_else(|| format.null_oid()),
        };
        self
    }

    pub fn with_changed_files(mut self, changed: ChangedFiles) -> Self {
        self.changed_files = changed.into_paths();
        self
    }

    pub fn with_push_options(mut self, options: &PushOptions) -> Self {
        self.push_options = options.clone();
        self
    }

    pub fn with_meta(mut self, meta: RefUpdateMeta) -> Self {
        self.meta = Some(meta);
        self
    }
}

impl Publish for GitRefUpdate {
    const NSID: &'static str = "sh.tangled.git.refUpdate";
}

#[derive(Debug, Clone, Serialize)]
pub struct RefUpdateMeta {
    #[serde(rename = "isDefaultRef")]
    is_default_ref: bool,
    #[serde(rename = "commitCount")]
    commit_count: CommitCountBreakdown,
    #[serde(rename = "langBreakdown", skip_serializing_if = "Option::is_none")]
    lang_breakdown: Option<LangBreakdown>,
}

impl RefUpdateMeta {
    pub fn new(
        is_default_ref: bool,
        by_email: Vec<EmailCommitCount>,
        languages: Vec<LanguageSize>,
    ) -> Self {
        Self {
            is_default_ref,
            commit_count: CommitCountBreakdown {
                by_email: (!by_email.is_empty()).then_some(by_email),
            },
            lang_breakdown: (!languages.is_empty()).then_some(LangBreakdown {
                inputs: Some(languages),
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct CommitCountBreakdown {
    #[serde(rename = "byEmail", skip_serializing_if = "Option::is_none")]
    by_email: Option<Vec<EmailCommitCount>>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct CommitCount(u64);

impl CommitCount {
    pub const fn new(count: u64) -> Self {
        Self(count)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub const fn succ(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EmailCommitCount {
    email: Email,
    count: CommitCount,
}

impl EmailCommitCount {
    pub fn new(email: Email, count: CommitCount) -> Self {
        Self { email, count }
    }
}

#[derive(Debug, Clone, Serialize)]
struct LangBreakdown {
    #[serde(skip_serializing_if = "Option::is_none")]
    inputs: Option<Vec<LanguageSize>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LanguageSize {
    lang: LanguageName,
    size: LanguageBytes,
}

impl LanguageSize {
    pub fn new(lang: LanguageName, size: LanguageBytes) -> Self {
        Self { lang, size }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum AclOp {
    Add,
    Remove,
}

#[derive(Debug, Clone, Serialize)]
pub struct KnotMemberUpdate {
    op: AclOp,
    subject: AccountDid,
}

impl KnotMemberUpdate {
    pub fn added(subject: AccountDid) -> Self {
        Self {
            op: AclOp::Add,
            subject,
        }
    }

    pub fn removed(subject: AccountDid) -> Self {
        Self {
            op: AclOp::Remove,
            subject,
        }
    }
}

impl Publish for KnotMemberUpdate {
    const NSID: &'static str = "sh.tangled.knot.memberUpdate";
}

#[derive(Debug, Clone, Serialize)]
pub struct RepoCollaboratorUpdate {
    op: AclOp,
    subject: AccountDid,
    repo: RepoDid,
}

impl RepoCollaboratorUpdate {
    pub fn added(subject: AccountDid, repo: RepoDid) -> Self {
        Self {
            op: AclOp::Add,
            subject,
            repo,
        }
    }

    pub fn removed(subject: AccountDid, repo: RepoDid) -> Self {
        Self {
            op: AclOp::Remove,
            subject,
            repo,
        }
    }
}

impl Publish for RepoCollaboratorUpdate {
    const NSID: &'static str = "sh.tangled.repo.collaboratorUpdate";
}

// the in-memory log and its subscriber gate need tokio; the wire types above don't
#[cfg(feature = "log")]
mod log;
#[cfg(feature = "log")]
pub use log::*;
