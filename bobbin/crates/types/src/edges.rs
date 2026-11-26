use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::string::{AtStrError, AtUri, Datetime};
use jacquard_common::types::tid::Tid;
use jacquard_common::types::value::Data;
use jacquard_common::{BosStr, DefaultStr};
use jacquard_lexicon::schema::LexiconSchema;
use jacquard_lexicon::validation::ConstraintError;

use crate::ids::{SubjectRef, nsid_static};
use crate::org_tangled::actor::profile::Profile;
use crate::org_tangled::feed::comment::{
    Comment as FeedCommentRecord, CommentBody, CommentSubject,
};
use crate::org_tangled::feed::reaction::Reaction;
use crate::org_tangled::feed::star::Star;
use crate::org_tangled::feed::subscription::Subscription;
use crate::org_tangled::git::refs::Refs;
use crate::org_tangled::graph::collaborator::Collaborator;
use crate::org_tangled::graph::follow::Follow;
use crate::org_tangled::graph::vouch::Vouch;
use crate::org_tangled::key::ssh_key::SshKey;
use crate::org_tangled::label::definition::Definition as LabelDefinitionRecord;
use crate::org_tangled::org::member::Member;
use crate::org_tangled::org::member_acceptance::MemberAcceptance;
use crate::org_tangled::repo::artifact::Artifact as RepoArtifact;
use crate::org_tangled::repo::declaration::Declaration;
use crate::org_tangled::repo::manifest::{Manifest, ManifestSource};
use crate::org_tangled::review::patch::Patch;
use crate::org_tangled::snippet::string::{SnippetString, SnippetStringSnippet};
use crate::org_tangled::track::ticket::{Ticket, TicketBody, TicketTangledLabelsItem, TicketTitle};

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Edge {
    pub kind: Nsid<DefaultStr>,
    pub subject: SubjectRef,
    pub source: AtUri<DefaultStr>,
    pub sort_micros: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum ExtractError {
    #[error("decode JSON record body: {0}")]
    DecodeJson(#[from] serde_json::Error),
    #[error("invalid AT-URI synthesized from record subject: {0}")]
    InvalidAtUri(#[from] AtStrError),
    #[error("unknown collection NSID: {0}")]
    UnknownCollection(Nsid<DefaultStr>),
}

#[derive(Debug, thiserror::Error)]
pub enum InvalidRecordError {
    #[error(transparent)]
    Constraint(#[from] ConstraintError),
    #[error("{0} has an unknown $type")]
    UnknownType(&'static str),
}

#[derive(Debug)]
pub enum Record {
    Profile(Profile<DefaultStr>),
    FeedComment(FeedCommentRecord<DefaultStr>),
    Reaction(Reaction<DefaultStr>),
    Star(Star<DefaultStr>),
    Subscription(Subscription<DefaultStr>),
    Follow(Follow<DefaultStr>),
    Vouch(Vouch<DefaultStr>),
    LabelDefinition(LabelDefinitionRecord<DefaultStr>),
    SshKey(SshKey<DefaultStr>),
    Repo(Manifest<DefaultStr>),
    Declaration(Declaration<DefaultStr>),
    GitRefs(Refs<DefaultStr>),
    RepoArtifact(RepoArtifact<DefaultStr>),
    Collaborator(Collaborator<DefaultStr>),
    Ticket(Ticket<DefaultStr>),
    Patch(Patch<DefaultStr>),
    SnippetString(SnippetString<DefaultStr>),
    Member(Member<DefaultStr>),
    Acceptance(MemberAcceptance<DefaultStr>),
}

pub fn normalize_legacy_titles(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    if !upgrade_bare_string_titles(&mut value) {
        return None;
    }
    serde_json::to_vec(&value).ok()
}

fn upgrade_bare_string_titles(value: &mut serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(fields) => {
            let mut upgraded = false;
            for (key, field) in fields.iter_mut() {
                if key == "title"
                    && let serde_json::Value::String(text) = field
                {
                    *field = serde_json::json!({ "text": core::mem::take(text) });
                    upgraded = true;
                }
                upgraded |= upgrade_bare_string_titles(field);
            }
            upgraded
        }
        serde_json::Value::Array(items) => items.iter_mut().fold(false, |upgraded, item| {
            upgrade_bare_string_titles(item) | upgraded
        }),
        _ => false,
    }
}

impl Record {
    pub fn from_json_value<S: BosStr + AsRef<str>>(
        collection: &Nsid<S>,
        value: serde_json::Value,
    ) -> Result<Self, ExtractError> {
        let bytes = serde_json::to_vec(&value)?;
        Self::from_json_bytes(collection, &bytes)
    }

    pub fn from_json_bytes<S: BosStr + AsRef<str>>(
        nsid: &Nsid<S>,
        bytes: &[u8],
    ) -> Result<Self, ExtractError> {
        macro_rules! parse {
            ($variant:ident) => {
                Ok(Self::$variant(serde_json::from_slice(bytes).or_else(
                    |canon_err| {
                        normalize_legacy_titles(bytes)
                            .and_then(|upgraded| serde_json::from_slice(&upgraded).ok())
                            .ok_or(canon_err)
                    },
                )?))
            };
        }
        match nsid.as_ref() {
            "org.tangled.actor.profile" => parse!(Profile),
            "org.tangled.feed.comment" => parse!(FeedComment),
            "org.tangled.feed.reaction" => parse!(Reaction),
            "org.tangled.feed.star" => parse!(Star),
            "org.tangled.feed.subscription" => parse!(Subscription),
            "org.tangled.graph.follow" => parse!(Follow),
            "org.tangled.graph.vouch" => parse!(Vouch),
            "org.tangled.label.definition" => parse!(LabelDefinition),
            "org.tangled.key.sshKey" => parse!(SshKey),
            "org.tangled.repo.manifest" => parse!(Repo),
            "org.tangled.repo.declaration" => parse!(Declaration),
            "org.tangled.git.refs" => parse!(GitRefs),
            "org.tangled.graph.collaborator" => parse!(Collaborator),
            "org.tangled.repo.artifact" => parse!(RepoArtifact),
            "org.tangled.track.ticket" => parse!(Ticket),
            "org.tangled.review.patch" => parse!(Patch),
            "org.tangled.snippet.string" => parse!(SnippetString),
            "org.tangled.org.member" => parse!(Member),
            "org.tangled.org.memberAcceptance" => parse!(Acceptance),
            other => Err(ExtractError::UnknownCollection(
                Nsid::new_owned(other).expect("a validated NSID should revalidate"),
            )),
        }
    }

    /// text past the lexicon's length limits can't have come through it and never gets listed
    pub fn validate(&self) -> Result<(), InvalidRecordError> {
        match self {
            Self::Profile(r) => {
                // the upload form limits avatars, the index takes whatever the pds holds
                let mut r = r.clone();
                r.avatar = None;
                r.validate()?;
                Ok(validate_opt(r.labels.as_ref())?)
            }
            Self::FeedComment(r) => {
                r.validate()?;
                let CommentSubject::StrongRef(_) = &r.subject else {
                    return Err(InvalidRecordError::UnknownType("subject"));
                };
                let CommentBody::Markdown(body) = &r.body else {
                    return Err(InvalidRecordError::UnknownType("body"));
                };
                Ok(body.validate()?)
            }
            Self::Reaction(r) => Ok(r.validate()?),
            Self::Star(r) => Ok(r.validate()?),
            Self::Subscription(r) => Ok(r.validate()?),
            Self::Follow(r) => Ok(r.validate()?),
            Self::Vouch(r) => Ok(r.validate()?),
            Self::LabelDefinition(r) => Ok(r.validate()?),
            Self::SshKey(r) => Ok(r.validate()?),
            Self::Repo(r) => {
                r.validate()?;
                Ok(r.declaration.validate()?)
            }
            Self::Declaration(r) => Ok(r.validate()?),
            Self::GitRefs(r) => Ok(r.validate()?),
            Self::Collaborator(r) => Ok(r.validate()?),
            Self::RepoArtifact(r) => Ok(r.validate()?),
            Self::Ticket(r) => {
                r.validate()?;
                let TicketTitle::MarkdownInline(title) = &r.title else {
                    return Err(InvalidRecordError::UnknownType("title"));
                };
                title.validate()?;
                match &r.body {
                    None => {}
                    Some(TicketBody::Markdown(body)) => body.validate()?,
                    Some(_) => return Err(InvalidRecordError::UnknownType("body")),
                }
                if r.tangled_labels
                    .iter()
                    .flatten()
                    .any(|l| !matches!(l, TicketTangledLabelsItem::LabelToken(_)))
                {
                    return Err(InvalidRecordError::UnknownType("tangledLabels"));
                }
                Ok(validate_opt(r.labels.as_ref())?)
            }
            Self::Patch(r) => {
                r.validate()?;
                Ok(validate_opt(r.source.as_ref())?)
            }
            Self::SnippetString(r) => {
                r.validate()?;
                let SnippetStringSnippet::TextFile(snippet) = &r.snippet else {
                    return Err(InvalidRecordError::UnknownType("snippet"));
                };
                Ok(snippet.validate()?)
            }
            Self::Member(r) => Ok(r.validate()?),
            Self::Acceptance(r) => Ok(r.validate()?),
        }
    }

    pub fn collection(&self) -> Nsid<DefaultStr> {
        let s: &'static str = match self {
            Self::Profile(_) => "org.tangled.actor.profile",
            Self::FeedComment(_) => "org.tangled.feed.comment",
            Self::Reaction(_) => "org.tangled.feed.reaction",
            Self::Star(_) => "org.tangled.feed.star",
            Self::Subscription(_) => "org.tangled.feed.subscription",
            Self::Follow(_) => "org.tangled.graph.follow",
            Self::Vouch(_) => "org.tangled.graph.vouch",
            Self::LabelDefinition(_) => "org.tangled.label.definition",
            Self::SshKey(_) => "org.tangled.key.sshKey",
            Self::Repo(_) => "org.tangled.repo.manifest",
            Self::Declaration(_) => "org.tangled.repo.declaration",
            Self::GitRefs(_) => "org.tangled.git.refs",
            Self::Collaborator(_) => "org.tangled.graph.collaborator",
            Self::RepoArtifact(_) => "org.tangled.repo.artifact",
            Self::Ticket(_) => "org.tangled.track.ticket",
            Self::Patch(_) => "org.tangled.review.patch",
            Self::SnippetString(_) => "org.tangled.snippet.string",
            Self::Member(_) => "org.tangled.org.member",
            Self::Acceptance(_) => "org.tangled.org.memberAcceptance",
        };
        nsid_static(s)
    }

    pub fn extract_edges(&self, source: &AtUri<DefaultStr>) -> Result<Vec<Edge>, ExtractError> {
        let mut primary = self.primary_edges(source)?;
        if primary.is_empty() {
            return Ok(primary);
        }
        let sort_micros = self.sort_micros_for(source);
        primary.iter_mut().for_each(|e| e.sort_micros = sort_micros);
        let globals = global_edges(&primary);
        let author = self
            .editor()
            .or_else(|| crate::ids::owner_did_from_aturi(source));
        let mut out = append_mirror_edges(primary, author);
        out.extend(globals);
        Ok(out)
    }

    pub fn sort_micros_for(&self, source: &AtUri<DefaultStr>) -> u64 {
        if let Some(dt) = self.created_at() {
            let micros = dt.timestamp_micros();
            if micros >= 0 {
                return micros as u64;
            }
        }
        if let Some(rkey) = source.rkey()
            && let Ok(tid) = Tid::new(rkey.as_ref())
        {
            return tid.timestamp();
        }
        0
    }

    fn created_at(&self) -> Option<&Datetime> {
        match self {
            Self::Profile(_) | Self::GitRefs(_) => None,
            Self::FeedComment(r) => Some(&r.created_at),
            Self::Reaction(r) => Some(&r.created_at),
            Self::Star(r) => Some(&r.created_at),
            Self::Subscription(r) => Some(&r.created_at),
            Self::Follow(r) => Some(&r.created_at),
            Self::Vouch(r) => Some(&r.created_at),
            Self::LabelDefinition(r) => Some(&r.created_at),
            Self::SshKey(r) => Some(&r.created_at),
            Self::Repo(r) => Some(&r.created_at),
            Self::Declaration(r) => Some(&r.created_at),
            Self::RepoArtifact(r) => Some(&r.created_at),
            Self::Collaborator(r) => Some(&r.created_at),
            Self::Ticket(r) => Some(&r.created_at),
            Self::Patch(r) => Some(&r.created_at),
            Self::SnippetString(r) => Some(&r.created_at),
            Self::Member(r) => Some(&r.created_at),
            Self::Acceptance(r) => Some(&r.created_at),
        }
    }

    // knot records sit under the repo's did, so the writer is only in the record
    fn editor(&self) -> Option<Did<DefaultStr>> {
        editor_in(match self {
            Self::FeedComment(r) => r.extra_data.as_ref(),
            Self::Reaction(r) => r.extra_data.as_ref(),
            Self::RepoArtifact(r) => r.extra_data.as_ref(),
            _ => None,
        })
    }

    fn primary_edges(&self, source: &AtUri<DefaultStr>) -> Result<Vec<Edge>, ExtractError> {
        match self {
            Self::Star(r) => star_edges(source, r),
            Self::Subscription(r) => subscription_edges(source, r),
            Self::FeedComment(r) => feed_comment_edges(source, r),
            Self::Reaction(r) => reaction_edges(source, r),
            Self::Follow(r) => follow_edges(source, r),
            Self::RepoArtifact(_) => Ok(owner_self_edges("org.tangled.repo.artifact", source)),
            Self::Collaborator(_) => Ok(collaborator_edges(source)),
            // owned by the repo, so the repo is the authority
            Self::Ticket(r) => Ok(owner_self_edges(ticket_kind(r), source)),
            Self::Patch(r) => patch_edges(source, r),
            Self::LabelDefinition(_) => {
                Ok(owner_self_edges("org.tangled.label.definition", source))
            }
            Self::SshKey(_) => Ok(owner_self_edges("org.tangled.key.sshKey", source)),
            Self::Repo(r) => Ok(repo_edges(source, r)),
            Self::SnippetString(_) => Ok(owner_self_edges("org.tangled.snippet.string", source)),
            Self::Vouch(r) => vouch_edges(source, r),
            Self::Member(_) => Ok(owner_self_edges(ORG_MEMBER_KIND, source)),
            Self::Acceptance(_) => Ok(owner_self_edges(ORG_ACCEPTANCE_KIND, source)),
            Self::Profile(_) | Self::Declaration(_) | Self::GitRefs(_) => Ok(Vec::new()),
        }
    }
}

pub const REPO_SOURCE_EDGE_KIND: &str = "sh.tangled.repo.source";
pub const ORG_MEMBER_KIND: &str = "org.tangled.org.member";
pub const ORG_ACCEPTANCE_KIND: &str = "org.tangled.org.memberAcceptance";

fn validate_opt<T: LexiconSchema>(field: Option<&T>) -> Result<(), ConstraintError> {
    field.map_or(Ok(()), T::validate)
}

fn repo_edges(source: &AtUri<DefaultStr>, record: &Manifest<DefaultStr>) -> Vec<Edge> {
    let mut edges = one_edge(
        "org.tangled.repo.manifest",
        SubjectRef::Did(record.declaration.owner.clone()),
        source,
    );
    if let Some(ManifestSource::SourceTangled(upstream)) = &record.source {
        edges.push(Edge {
            kind: nsid_static(REPO_SOURCE_EDGE_KIND),
            subject: SubjectRef::Did(upstream.did.clone()),
            source: source.clone(),
            sort_micros: 0,
        });
    }
    edges
}

fn uri_subject_for_record(uri: &AtUri<DefaultStr>) -> Option<SubjectRef> {
    crate::ids::owner_did_from_aturi(uri)?;
    Some(SubjectRef::Uri(uri.clone()))
}

fn one_edge(kind: &'static str, subject: SubjectRef, source: &AtUri<DefaultStr>) -> Vec<Edge> {
    vec![Edge {
        kind: nsid_static(kind),
        subject,
        source: source.clone(),
        sort_micros: 0,
    }]
}

fn rkey_did_edge(kind: &'static str, source: &AtUri<DefaultStr>) -> Vec<Edge> {
    let Some(rkey) = source.rkey() else {
        return Vec::new();
    };
    let Ok(subject) = Did::<DefaultStr>::new_owned(rkey.as_ref()) else {
        return Vec::new();
    };
    one_edge(kind, SubjectRef::Did(subject), source)
}

const GLOBAL_KINDS: &[&str] = &[
    "org.tangled.feed.star",
    "org.tangled.graph.follow",
    "org.tangled.repo.manifest",
];

/// One `(kind, Global)` edge per allowlisted primary kind, sharing the primary's
/// source + sort_micros. `seen` dedups if a record yields two primaries of a kind.
fn global_edges(primary: &[Edge]) -> Vec<Edge> {
    let mut seen = std::collections::HashSet::new();
    primary
        .iter()
        .filter(|e| GLOBAL_KINDS.contains(&e.kind.as_ref()) && seen.insert(e.kind.as_ref()))
        .map(|e| Edge {
            kind: e.kind.clone(),
            subject: SubjectRef::Global,
            source: e.source.clone(),
            sort_micros: e.sort_micros,
        })
        .collect()
}

const MIRROR_KINDS: &[(&str, &str)] = &[
    ("org.tangled.feed.comment", "org.tangled.feed.comment.by"),
    ("org.tangled.feed.star", "org.tangled.feed.star.by"),
    (REACTION_KIND, REACTION_BY_KIND),
    ("org.tangled.graph.follow", "org.tangled.graph.follow.by"),
    ("org.tangled.graph.vouch", "org.tangled.graph.vouch.by"),
    ("org.tangled.repo.artifact", "org.tangled.repo.artifact.by"),
    (
        "org.tangled.graph.collaborator",
        "org.tangled.graph.collaborator.by",
    ),
];

fn mirror_kind_for(kind: &Nsid<DefaultStr>) -> Option<&'static str> {
    MIRROR_KINDS
        .iter()
        .find(|(primary, _)| *primary == kind.as_str())
        .map(|(_, mirror)| *mirror)
}

fn append_mirror_edges(primary: Vec<Edge>, author: Option<Did<DefaultStr>>) -> Vec<Edge> {
    let Some(author) = author else {
        return primary;
    };
    let author_subject = SubjectRef::Did(author);
    let already: std::collections::HashSet<&str> =
        primary.iter().map(|e| e.kind.as_ref()).collect();
    let mirrors: Vec<Edge> = primary
        .iter()
        .filter_map(|edge| {
            let mirror_nsid = mirror_kind_for(&edge.kind)?;
            if already.contains(mirror_nsid) {
                return None;
            }
            (edge.subject != author_subject).then(|| Edge {
                kind: nsid_static(mirror_nsid),
                subject: author_subject.clone(),
                source: edge.source.clone(),
                sort_micros: edge.sort_micros,
            })
        })
        .collect();
    primary.into_iter().chain(mirrors).collect()
}

pub(crate) fn subject_keyed_mirror(primary: Edge, mirror_subject: SubjectRef) -> Vec<Edge> {
    match mirror_kind_for(&primary.kind) {
        Some(mirror_nsid) => {
            let mirror = Edge {
                kind: nsid_static(mirror_nsid),
                subject: mirror_subject,
                source: primary.source.clone(),
                sort_micros: primary.sort_micros,
            };
            vec![primary, mirror]
        }
        None => vec![primary],
    }
}

fn star_edges(
    source: &AtUri<DefaultStr>,
    record: &Star<DefaultStr>,
) -> Result<Vec<Edge>, ExtractError> {
    use crate::org_tangled::feed::star::StarSubject;
    let subject = match &record.subject {
        StarSubject::Repo(r) => SubjectRef::Did(r.identity.clone()),
        StarSubject::Record(r) => {
            let Some(uri_subject) = uri_subject_for_record(&r.record.uri) else {
                return Ok(Vec::new());
            };
            uri_subject
        }
    };
    Ok(one_edge("org.tangled.feed.star", subject, source))
}

pub const SUBSCRIPTION_IGNORE_KIND: &str = "org.tangled.feed.subscription.ignore";

fn subscription_edges(
    source: &AtUri<DefaultStr>,
    record: &Subscription<DefaultStr>,
) -> Result<Vec<Edge>, ExtractError> {
    use crate::org_tangled::feed::subscription::SubscriptionSubject;
    let subject = match &record.subject {
        SubscriptionSubject::Record(v) => {
            let Some(subject) = uri_subject_for_record(&v.uri) else {
                return Ok(Vec::new());
            };
            subject
        }
        SubscriptionSubject::Repo(v) => SubjectRef::Did(v.did.clone()),
    };
    // a mute gets its own kind, so counts never pick it up
    let kind = if record.ignore == Some(true) {
        SUBSCRIPTION_IGNORE_KIND
    } else {
        "org.tangled.feed.subscription"
    };
    Ok(one_edge(kind, subject, source))
}

pub const REACTION_KIND: &str = "org.tangled.feed.reaction";
/// keyed by the writer: the editor on a knot, the author on a pds
pub const REACTION_BY_KIND: &str = "org.tangled.feed.reaction.by";

fn reaction_edges(
    source: &AtUri<DefaultStr>,
    record: &Reaction<DefaultStr>,
) -> Result<Vec<Edge>, ExtractError> {
    let Some(subject) = uri_subject_for_record(&record.subject.uri) else {
        return Ok(Vec::new());
    };
    Ok(one_edge(REACTION_KIND, subject, source))
}

fn follow_edges(
    source: &AtUri<DefaultStr>,
    _record: &Follow<DefaultStr>,
) -> Result<Vec<Edge>, ExtractError> {
    Ok(rkey_did_edge("org.tangled.graph.follow", source))
}

// owned by the repo, keyed by the collaborator's did
fn collaborator_edges(source: &AtUri<DefaultStr>) -> Vec<Edge> {
    let (Some(repo), Some(rkey)) = (crate::ids::owner_did_from_aturi(source), source.rkey()) else {
        return Vec::new();
    };
    let Ok(subject) = Did::<DefaultStr>::new_owned(rkey.as_ref()) else {
        return Vec::new();
    };
    let primary = Edge {
        kind: nsid_static("org.tangled.graph.collaborator"),
        subject: SubjectRef::Did(repo),
        source: source.clone(),
        sort_micros: 0,
    };
    subject_keyed_mirror(primary, SubjectRef::Did(subject))
}

fn feed_comment_edges(
    source: &AtUri<DefaultStr>,
    record: &FeedCommentRecord<DefaultStr>,
) -> Result<Vec<Edge>, ExtractError> {
    let CommentSubject::StrongRef(subject) = &record.subject else {
        return Ok(Vec::new());
    };
    let Some(subject) = uri_subject_for_record(&subject.uri) else {
        return Ok(Vec::new());
    };
    Ok(one_edge("org.tangled.feed.comment", subject, source))
}

fn vouch_edges(
    source: &AtUri<DefaultStr>,
    _record: &Vouch<DefaultStr>,
) -> Result<Vec<Edge>, ExtractError> {
    Ok(rkey_did_edge("org.tangled.graph.vouch", source))
}

pub const TICKET_ISSUE_KIND: &str = "org.tangled.track.ticket.issue";
pub const TICKET_PULL_KIND: &str = "org.tangled.track.ticket.pull";

pub const TICKET_ISSUE_BY_KIND: &str = "sh.tangled.repo.issue.by";
pub const TICKET_PULL_BY_KIND: &str = "sh.tangled.repo.pull.by";

pub fn ticket_edge(edges: &[Edge]) -> Option<&Edge> {
    edges
        .iter()
        .find(|e| matches!(e.kind.as_ref(), TICKET_ISSUE_KIND | TICKET_PULL_KIND))
}

/// extraction can't build this, a record only names its latest editor
pub fn ticket_by_edge(ticket_edge: &Edge, author: Did<DefaultStr>) -> Option<Edge> {
    let kind = match ticket_edge.kind.as_ref() {
        TICKET_ISSUE_KIND => TICKET_ISSUE_BY_KIND,
        TICKET_PULL_KIND => TICKET_PULL_BY_KIND,
        _ => return None,
    };
    Some(Edge {
        kind: nsid_static(kind),
        subject: SubjectRef::Did(author),
        source: ticket_edge.source.clone(),
        sort_micros: ticket_edge.sort_micros,
    })
}

/// a ticket with a target branch is considered as a pull request
pub fn ticket_kind(ticket: &Ticket<DefaultStr>) -> &'static str {
    if ticket.target_branch.is_some() {
        TICKET_PULL_KIND
    } else {
        TICKET_ISSUE_KIND
    }
}

pub type ExtraData = BTreeMap<SmolStr, Data<DefaultStr>>;

/// `x-tngl-editor`: the did that wrote this version of a repo-owned record
pub fn editor_in(extra: Option<&ExtraData>) -> Option<Did<DefaultStr>> {
    match extra?.get("x-tngl-editor")? {
        Data::String(s) => Did::new_owned(s.as_str()).ok(),
        _ => None,
    }
}

pub fn ticket_editor(ticket: &Ticket<DefaultStr>) -> Option<Did<DefaultStr>> {
    editor_in(ticket.extra_data.as_ref())
}

pub const PATCH_KIND: &str = "org.tangled.review.patch";

// lives next to its ticket in the repo's account, which names it by rkey
fn patch_edges(
    source: &AtUri<DefaultStr>,
    record: &Patch<DefaultStr>,
) -> Result<Vec<Edge>, ExtractError> {
    let Some(repo) = crate::ids::owner_did_from_aturi(source) else {
        return Ok(Vec::new());
    };
    let ticket = AtUri::from_parts_owned(
        repo.as_str(),
        "org.tangled.track.ticket",
        record.ticket.0.as_ref(),
    )?;
    Ok(one_edge(PATCH_KIND, SubjectRef::Uri(ticket), source))
}

fn owner_self_edges(kind: &'static str, source: &AtUri<DefaultStr>) -> Vec<Edge> {
    crate::ids::owner_did_from_aturi(source)
        .map(|did| one_edge(kind, SubjectRef::Did(did), source))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::{at, did, nsid};
    use serde_json::json;

    fn did_subj(s: &str) -> SubjectRef {
        SubjectRef::Did(did(s))
    }

    fn uri_subj(s: &str) -> SubjectRef {
        SubjectRef::Uri(at(s))
    }

    fn extract(collection: &'static str, source: &str, body: serde_json::Value) -> Vec<Edge> {
        let parsed = Record::from_json_value(&nsid(collection), body).expect("parse");
        parsed.primary_edges(&at(source)).expect("extract")
    }

    fn extract_full(collection: &'static str, source: &str, body: serde_json::Value) -> Vec<Edge> {
        let parsed = Record::from_json_value(&nsid(collection), body).expect("parse");
        parsed.extract_edges(&at(source)).expect("extract")
    }

    fn repo_body(upstream: Option<serde_json::Value>) -> serde_json::Value {
        let mut body = json!({
            "$type": "org.tangled.repo.manifest",
            "createdAt": "2026-05-01T00:00:00Z",
            "declaration": { "owner": "did:plc:nel", "name": "abalone" }
        });
        if let Some(upstream) = upstream {
            body["source"] = upstream;
        }
        body
    }

    #[test]
    fn collaborator_keys_on_repo_and_mirrors_on_rkey() {
        let source = "at://did:plc:abalone/org.tangled.graph.collaborator/did:plc:nel";
        let edges = extract_full(
            "org.tangled.graph.collaborator",
            source,
            json!({ "$type": "org.tangled.graph.collaborator", "createdAt": "2026-05-01T00:00:00Z" }),
        );
        let keys: Vec<(&str, &SubjectRef)> = edges
            .iter()
            .map(|e| (e.kind.as_ref(), &e.subject))
            .collect();
        assert_eq!(
            keys,
            vec![
                (
                    "org.tangled.graph.collaborator",
                    &did_subj("did:plc:abalone")
                ),
                (
                    "org.tangled.graph.collaborator.by",
                    &did_subj("did:plc:nel")
                ),
            ]
        );
    }

    #[test]
    fn member_record_uses_org_repo_as_primary_key() {
        let edges = extract_full(
            "org.tangled.org.member",
            "at://did:plc:abalone/org.tangled.org.member/did:plc:nel",
            json!({
                "$type": "org.tangled.org.member",
                "createdAt": "2026-05-01T00:00:00Z",
                "role": ["member"]
            }),
        );
        let keys: Vec<(&str, &SubjectRef)> = edges
            .iter()
            .map(|e| (e.kind.as_ref(), &e.subject))
            .collect();
        assert_eq!(
            keys,
            vec![("org.tangled.org.member", &did_subj("did:plc:abalone"))]
        );
    }

    #[test]
    fn subscription_mute_moves_to_the_ignore_kind() {
        let source = "at://did:plc:nel/org.tangled.feed.subscription/3l";
        let body = |ignore: Option<bool>| {
            let mut body = json!({
                "$type": "org.tangled.feed.subscription",
                "subject": {
                    "$type": "org.tangled.feed.subscription#record",
                    "uri": "at://did:plc:abalone/org.tangled.track.ticket/3k"
                },
                "createdAt": "2026-05-01T00:00:00Z"
            });
            if let Some(ignore) = ignore {
                body["ignore"] = json!(ignore);
            }
            body
        };
        for (ignore, kind) in [
            (None, "org.tangled.feed.subscription"),
            (Some(false), "org.tangled.feed.subscription"),
            (Some(true), SUBSCRIPTION_IGNORE_KIND),
        ] {
            let edges = extract_full("org.tangled.feed.subscription", source, body(ignore));
            let kinds: Vec<&str> = edges.iter().map(|e| e.kind.as_ref()).collect();
            assert_eq!(kinds, [kind], "ignore {ignore:?}");
        }
    }

    #[test]
    fn declaration_makes_no_edges() {
        let edges = extract_full(
            "org.tangled.repo.declaration",
            "at://did:plc:nel/org.tangled.repo.declaration/abalone",
            json!({
                "$type": "org.tangled.repo.declaration",
                "createdAt": "2026-05-01T00:00:00Z",
                "repo": "did:plc:abalone"
            }),
        );
        assert!(edges.is_empty());
    }

    #[test]
    fn plain_repo_only_makes_its_owner_edge() {
        let edges = extract(
            "org.tangled.repo.manifest",
            "at://did:plc:abalone/org.tangled.repo.manifest/self",
            repo_body(None),
        );
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].kind, nsid("org.tangled.repo.manifest"));
        assert_eq!(edges[0].subject, did_subj("did:plc:nel"));
    }

    #[test]
    fn fork_of_a_tangled_repo_keys_on_the_did() {
        let edges = extract(
            "org.tangled.repo.manifest",
            "at://did:plc:abalone/org.tangled.repo.manifest/self",
            repo_body(Some(
                json!({ "$type": "org.tangled.repo.defs#sourceTangled", "did": "did:plc:clam" }),
            )),
        );
        let fork: Vec<&Edge> = edges
            .iter()
            .filter(|e| e.kind.as_ref() == REPO_SOURCE_EDGE_KIND)
            .collect();
        assert_eq!(fork.len(), 1);
        assert_eq!(fork[0].subject, did_subj("did:plc:clam"));
    }

    #[test]
    fn fork_of_something_off_network_makes_no_fork_edge() {
        let edges = extract(
            "org.tangled.repo.manifest",
            "at://did:plc:abalone/org.tangled.repo.manifest/self",
            repo_body(Some(json!({
                "$type": "org.tangled.repo.defs#sourceExternal",
                "uri": "https://github.com/90-008/awawa"
            }))),
        );
        assert!(
            edges
                .iter()
                .all(|e| e.kind.as_ref() != REPO_SOURCE_EDGE_KIND),
            "a clone url is not a repo we can count against",
        );
    }

    #[test]
    fn global_edge_emitted_for_allowlisted_kinds() {
        let cases = [
            (
                "org.tangled.feed.star",
                "at://did:plc:olaren/org.tangled.feed.star/abcabcabcabcz",
                json!({
                    "$type": "org.tangled.feed.star",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "subject": { "$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone" }
                }),
            ),
            (
                "org.tangled.graph.follow",
                "at://did:plc:olaren/org.tangled.graph.follow/did:plc:bailey",
                json!({
                    "$type": "org.tangled.graph.follow",
                    "createdAt": "2026-05-01T00:00:00Z"
                }),
            ),
            (
                "org.tangled.repo.manifest",
                "at://did:plc:abalone/org.tangled.repo.manifest/self",
                repo_body(None),
            ),
        ];
        for (collection, source, body) in cases {
            let edges = extract_full(collection, source, body);
            let global: Vec<&Edge> = edges
                .iter()
                .filter(|e| e.subject == SubjectRef::Global)
                .collect();
            assert_eq!(global.len(), 1, "{collection} should emit one global edge");
            assert_eq!(global[0].kind, nsid(collection));
            assert_eq!(global[0].source, at(source));
        }
    }

    #[test]
    fn no_global_edge_for_non_allowlisted_kind() {
        let edges = extract_full(
            "org.tangled.track.ticket",
            "at://did:plc:abalone/org.tangled.track.ticket/1",
            json!({
                "$type": "org.tangled.track.ticket",
                "title": { "$type": "org.tangled.markup.markdown#inline", "text": "bug" },
                "state": "open",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        assert!(edges.iter().all(|e| e.subject != SubjectRef::Global));
    }

    #[test]
    fn star_repo_variant_keys_on_did() {
        let edges = extract(
            "org.tangled.feed.star",
            "at://did:plc:olaren/org.tangled.feed.star/abcabcabcabcz",
            json!({
                "$type": "org.tangled.feed.star",
                "createdAt": "2026-05-01T00:00:00Z",
                "subject": {
                    "$type": "org.tangled.feed.star#repo",
                    "identity": "did:plc:abalone"
                }
            }),
        );
        assert_eq!(
            edges,
            vec![Edge {
                kind: nsid("org.tangled.feed.star"),
                subject: did_subj("did:plc:abalone"),
                source: at("at://did:plc:olaren/org.tangled.feed.star/abcabcabcabcz"),
                sort_micros: 0,
            }]
        );
    }

    #[test]
    fn star_record_variant_keeps_full_path() {
        let edges = extract(
            "org.tangled.feed.star",
            "at://did:plc:olaren/org.tangled.feed.star/abcabcabcabcz",
            json!({
                "$type": "org.tangled.feed.star",
                "createdAt": "2026-05-01T00:00:00Z",
                "subject": {
                    "$type": "org.tangled.feed.star#record",
                    "record": { "uri": "at://did:plc:teq/org.tangled.snippet.string/k1", "cid": "bafkqaaa" }
                }
            }),
        );
        assert_eq!(edges.len(), 1);
        assert_eq!(
            edges[0].subject,
            uri_subj("at://did:plc:teq/org.tangled.snippet.string/k1")
        );
    }

    #[test]
    fn star_record_variant_handle_authority_emits_no_edge() {
        let edges = extract(
            "org.tangled.feed.star",
            "at://did:plc:olaren/org.tangled.feed.star/abcabcabcabcz",
            json!({
                "$type": "org.tangled.feed.star",
                "createdAt": "2026-05-01T00:00:00Z",
                "subject": {
                    "$type": "org.tangled.feed.star#record",
                    "record": { "uri": "at://oyster.cafe/sh.tangled.repo/r1", "cid": "bafkqaaa" }
                }
            }),
        );
        assert!(edges.is_empty());
    }

    #[test]
    fn follow_uses_rkey_did() {
        let edges = extract(
            "org.tangled.graph.follow",
            "at://did:plc:olaren/org.tangled.graph.follow/did:plc:bailey",
            json!({
                "$type": "org.tangled.graph.follow",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].kind, nsid("org.tangled.graph.follow"));
        assert_eq!(edges[0].subject, did_subj("did:plc:bailey"));
    }

    #[test]
    fn ticket_keys_on_owning_repo() {
        let edges = extract(
            "org.tangled.track.ticket",
            "at://did:plc:abalone/org.tangled.track.ticket/1",
            json!({
                "$type": "org.tangled.track.ticket",
                "title": { "$type": "org.tangled.markup.markdown#inline", "text": "bug" },
                "state": "open",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].kind, nsid(TICKET_ISSUE_KIND));
        assert_eq!(edges[0].subject, did_subj("did:plc:abalone"));
    }

    fn knot_comment(subject: &str) -> serde_json::Value {
        json!({
            "$type": "org.tangled.feed.comment",
            "subject": { "uri": subject, "cid": "bafkqaaa" },
            "body": { "$type": "org.tangled.markup.markdown", "text": "thoughts" },
            "createdAt": "2026-05-01T00:00:00Z",
            "x-tngl-editor": "did:plc:nel"
        })
    }

    #[test]
    fn feed_comment_keys_on_subject_uri() {
        let ticket = "at://did:plc:abalone/org.tangled.track.ticket/3lk1";
        let edges = extract(
            "org.tangled.feed.comment",
            "at://did:plc:abalone/org.tangled.feed.comment/abcabcabcabcz",
            knot_comment(ticket),
        );
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].kind, nsid("org.tangled.feed.comment"));
        assert_eq!(edges[0].subject, uri_subj(ticket));
    }

    #[test]
    fn feed_comment_on_patch_keys_on_patch_uri() {
        let patch = "at://did:plc:abalone/org.tangled.review.patch/bafyp";
        let edges = extract(
            "org.tangled.feed.comment",
            "at://did:plc:abalone/org.tangled.feed.comment/abcabcabcabcz",
            knot_comment(patch),
        );
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].subject, uri_subj(patch));
    }

    #[test]
    fn reaction_keys_on_strong_ref_subject() {
        let ticket = "at://did:plc:abalone/org.tangled.track.ticket/3lk1";
        let edges = extract(
            "org.tangled.feed.reaction",
            "at://did:plc:abalone/org.tangled.feed.reaction/abcabcabcabcz",
            json!({
                "$type": "org.tangled.feed.reaction",
                "subject": { "uri": ticket, "cid": "bafkqaaa" },
                "reaction": "👍",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].kind, nsid("org.tangled.feed.reaction"));
        assert_eq!(edges[0].subject, uri_subj(ticket));
    }

    #[test]
    fn knot_comment_mirrors_on_its_editor_not_the_repo() {
        let edges = extract_full(
            "org.tangled.feed.comment",
            "at://did:plc:abalone/org.tangled.feed.comment/abcabcabcabcz",
            knot_comment("at://did:plc:abalone/org.tangled.track.ticket/3lk1"),
        );
        let mirror = edges
            .iter()
            .find(|e| e.kind.as_ref() == "org.tangled.feed.comment.by")
            .expect("mirror edge");
        assert_eq!(mirror.subject, did_subj("did:plc:nel"));
    }

    #[test]
    fn pds_comment_without_an_editor_mirrors_on_its_owner() {
        let mut body = knot_comment("at://did:plc:abalone/org.tangled.snippet.string/3lk1");
        body.as_object_mut().unwrap().remove("x-tngl-editor");
        let edges = extract_full(
            "org.tangled.feed.comment",
            "at://did:plc:urchin/org.tangled.feed.comment/abcabcabcabcz",
            body,
        );
        let mirror = edges
            .iter()
            .find(|e| e.kind.as_ref() == "org.tangled.feed.comment.by")
            .expect("mirror edge");
        assert_eq!(mirror.subject, did_subj("did:plc:urchin"));
    }

    #[test]
    fn ticket_with_target_branch_is_a_pull() {
        let edges = extract(
            "org.tangled.track.ticket",
            "at://did:plc:abalone/org.tangled.track.ticket/2",
            json!({
                "$type": "org.tangled.track.ticket",
                "title": { "$type": "org.tangled.markup.markdown#inline", "text": "feature" },
                "state": "open",
                "targetBranch": "main",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].kind, nsid(TICKET_PULL_KIND));
        assert_eq!(edges[0].subject, did_subj("did:plc:abalone"));
    }

    #[test]
    fn ticket_editor_reads_the_extra_field() {
        let record = Record::from_json_bytes(
            &nsid("org.tangled.track.ticket"),
            br#"{"$type":"org.tangled.track.ticket","title":{"text":"t"},"state":"open","createdAt":"2026-05-01T00:00:00Z","x-tngl-editor":"did:plc:nel"}"#,
        )
        .unwrap();
        let Record::Ticket(t) = record else {
            panic!("expected ticket")
        };
        assert_eq!(
            ticket_editor(&t),
            Some(Did::new_owned("did:plc:nel").unwrap())
        );
    }

    #[test]
    fn legacy_titles_rewrite_only_str_lookin_things() {
        let valid = br#"{"$type":"org.tangled.track.ticket","title":{"$type":"org.tangled.markup.markdown#inline","text":"feature"},"state":"open","createdAt":"2026-05-01T00:00:00Z"}"#;
        assert!(normalize_legacy_titles(valid).is_none());
        let legacy = br#"{"$type":"org.tangled.track.ticket","title":"i","state":"open","createdAt":"2026-05-01T00:00:00Z","checks":[{"title":"a"},{"title":"b"}]}"#;
        let upgraded = serde_json::from_slice::<serde_json::Value>(
            &normalize_legacy_titles(legacy).expect("titles gotta upgrade"),
        )
        .unwrap();
        assert_eq!(upgraded["title"], json!({ "text": "i" }));
        assert_eq!(upgraded["checks"][0]["title"], json!({ "text": "a" }));
        assert_eq!(upgraded["checks"][1]["title"], json!({ "text": "b" }));
        let Record::Ticket(t) =
            Record::from_json_bytes(&nsid("org.tangled.track.ticket"), legacy).unwrap()
        else {
            panic!("expected ticket")
        };
        let TicketTitle::MarkdownInline(title) = &t.title else {
            panic!("expected inline title")
        };
        assert_eq!(title.text.as_str(), "i");
        let err = Record::from_json_bytes(
            &nsid("org.tangled.track.ticket"),
            br#"{"$type":"org.tangled.track.ticket","title":17,"state":"open","createdAt":"2026-05-01T00:00:00Z"}"#,
        )
        .unwrap_err();
        assert!(matches!(err, ExtractError::DecodeJson(_)));
    }

    #[test]
    fn a_ticket_is_listed_under_its_author_not_its_repo() {
        let edges = extract(
            "org.tangled.track.ticket",
            "at://did:plc:abalone/org.tangled.track.ticket/t1",
            json!({
                "$type": "org.tangled.track.ticket",
                "title": { "text": "t" },
                "state": "open",
                "targetBranch": "main",
                "createdAt": "2026-05-01T00:00:00Z",
                "x-tngl-editor": "did:plc:closer",
            }),
        );
        assert!(
            edges.iter().all(|e| !e.kind.as_ref().ends_with(".by")),
            "extraction doesn't know the opener"
        );
        let primary = ticket_edge(&edges).expect("a pull makes its ticket edge");
        let author = Did::new_owned("did:plc:opener").unwrap();
        let by = ticket_by_edge(primary, author.clone()).expect("pulls have a by edge");
        assert_eq!(by.kind.as_ref(), TICKET_PULL_BY_KIND);
        assert_eq!(by.subject, SubjectRef::Did(author));
        assert_eq!(by.source, primary.source);
        assert_eq!(by.sort_micros, primary.sort_micros);
    }

    #[test]
    fn patch_keys_on_its_ticket_in_the_same_repo() {
        let oid = json!({"oid": "0123456789abcdef0123456789abcdef01234567"});
        let edges = extract(
            "org.tangled.review.patch",
            "at://did:plc:abalone/org.tangled.review.patch/bafyp",
            json!({
                "$type": "org.tangled.review.patch",
                "ticket": "t1",
                "base": oid,
                "head": oid,
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].kind.as_ref(), PATCH_KIND);
        assert_eq!(
            edges[0].subject,
            SubjectRef::Uri(at("at://did:plc:abalone/org.tangled.track.ticket/t1"))
        );
    }

    #[test]
    fn ssh_key_string_label_all_self_edge_to_owner() {
        let cases = [
            (
                "org.tangled.key.sshKey",
                json!({"$type": "org.tangled.key.sshKey", "createdAt": "2026-05-01T00:00:00Z", "publicKey": "ssh-ed25519 AAA", "name": "laptop"}),
            ),
            (
                "org.tangled.snippet.string",
                json!({"$type": "org.tangled.snippet.string", "createdAt": "2026-05-01T00:00:00Z", "snippet": {"$type": "org.tangled.snippet.string#textFile", "name": "f.txt", "content": {"$type": "blob", "ref": {"$link": "bafkreifqrrwn3ioqkrquhibb3csu6i3kogd76uk6ktptc7s5exim6rfu6u"}, "mimeType": "text/plain", "size": 2}}}),
            ),
            (
                "org.tangled.label.definition",
                json!({
                    "$type": "org.tangled.label.definition",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "name": "bug"
                }),
            ),
        ];
        cases.into_iter().for_each(|(collection, body)| {
            let source = format!("at://did:plc:teq/{collection}/r1");
            let edges = extract(collection, &source, body);
            assert_eq!(edges.len(), 1, "{collection} must produce one self-edge");
            assert_eq!(edges[0].kind, nsid(collection));
            assert_eq!(edges[0].subject, did_subj("did:plc:teq"));
        });
    }

    #[test]
    fn profile_and_vouch_emit_no_edges() {
        let profile = extract(
            "org.tangled.actor.profile",
            "at://did:plc:teq/org.tangled.actor.profile/self",
            json!({"$type": "org.tangled.actor.profile"}),
        );
        assert!(profile.is_empty());
        let vouch = extract(
            "org.tangled.graph.vouch",
            "at://did:plc:teq/org.tangled.graph.vouch/r1",
            json!({"$type": "org.tangled.graph.vouch", "createdAt": "2026-05-01T00:00:00Z", "kind": "vouch"}),
        );
        assert!(vouch.is_empty());
    }

    fn limits(collection: &'static str, within: serde_json::Value, past: serde_json::Value) {
        let ok = Record::from_json_value(&nsid(collection), within).expect("parse");
        assert!(ok.validate().is_ok(), "{collection} within its limits");
        let bad = Record::from_json_value(&nsid(collection), past).expect("parse");
        assert!(bad.validate().is_err(), "{collection} past its limits");
    }

    #[test]
    fn a_reaction_is_one_grapheme() {
        let body = |reaction: &str| {
            json!({
                "$type": "org.tangled.feed.reaction",
                "subject": { "uri": "at://did:plc:abalone/org.tangled.track.ticket/3lk1", "cid": "bafkqaaa" },
                "reaction": reaction,
                "createdAt": "2026-05-01T00:00:00Z"
            })
        };
        limits("org.tangled.feed.reaction", body("👍"), body("👍👍"));
    }

    #[test]
    fn a_vouch_reason_is_capped() {
        let body = |reason: String| {
            json!({
                "$type": "org.tangled.graph.vouch",
                "kind": "vouch",
                "reason": reason,
                "createdAt": "2026-05-01T00:00:00Z"
            })
        };
        limits(
            "org.tangled.graph.vouch",
            body("a".repeat(256)),
            body("a".repeat(257)),
        );
    }

    #[test]
    fn an_ssh_key_name_is_capped() {
        let body = |name: String| {
            json!({
                "$type": "org.tangled.key.sshKey",
                "name": name,
                "publicKey": "ssh-ed25519 AAAA",
                "createdAt": "2026-05-01T00:00:00Z"
            })
        };
        limits(
            "org.tangled.key.sshKey",
            body("a".repeat(255)),
            body("a".repeat(256)),
        );
    }

    #[test]
    fn a_label_name_is_capped() {
        let body = |name: String| {
            json!({
                "$type": "org.tangled.label.definition",
                "name": name,
                "createdAt": "2026-05-01T00:00:00Z"
            })
        };
        limits(
            "org.tangled.label.definition",
            body("a".repeat(64)),
            body("a".repeat(65)),
        );
    }

    #[test]
    fn a_patch_source_branch_is_capped() {
        let oid = json!({ "oid": "0123456789abcdef0123456789abcdef01234567" });
        let body = |branch: String| {
            json!({
                "$type": "org.tangled.review.patch",
                "ticket": "3lk1",
                "base": oid,
                "head": oid,
                "source": { "branch": branch, "repo": "did:plc:nel" },
                "createdAt": "2026-05-01T00:00:00Z"
            })
        };
        limits(
            "org.tangled.review.patch",
            body("a".repeat(244)),
            body("a".repeat(245)),
        );
    }

    #[test]
    fn a_snippet_checks_its_description_but_not_its_file_type() {
        let body = |description: String, mime: &str| {
            json!({
                "$type": "org.tangled.snippet.string",
                "description": description,
                "snippet": {
                    "content": {
                        "$type": "blob",
                        "ref": { "$link": "bafkreigh2akiscaildcqabsyg3dfr6chu3fgpregiymsck7e7aqa4s52zy" },
                        "mimeType": mime,
                        "size": 3
                    },
                    "name": "a.txt"
                },
                "createdAt": "2026-05-01T00:00:00Z"
            })
        };
        let collection = "org.tangled.snippet.string";
        limits(
            collection,
            body("a".repeat(256), "text/plain"),
            body("a".repeat(257), "text/plain"),
        );
        let html = Record::from_json_value(&nsid(collection), body("a".into(), "text/html"));
        assert!(html.expect("parse").validate().is_ok());
    }

    #[test]
    fn a_profile_checks_its_pronouns_but_not_its_avatar() {
        let body = |pronouns: String, size: u64| {
            json!({
                "$type": "org.tangled.actor.profile",
                "pronouns": pronouns,
                "avatar": {
                    "$type": "blob",
                    "ref": { "$link": "bafkreigh2akiscaildcqabsyg3dfr6chu3fgpregiymsck7e7aqa4s52zy" },
                    "mimeType": "image/webp",
                    "size": size
                }
            })
        };
        let collection = "org.tangled.actor.profile";
        limits(
            collection,
            body("a".repeat(30), 5_000_000),
            body("a".repeat(31), 5_000_000),
        );
    }

    #[test]
    fn unknown_collection_errors_with_unknown_collection() {
        let err = Record::from_json_value(
            &nsid("app.bsky.feed.post"),
            json!({"$type": "app.bsky.feed.post", "text": "hi"}),
        )
        .expect_err("foreign collection");
        assert!(matches!(err, ExtractError::UnknownCollection(_)));
    }
}
