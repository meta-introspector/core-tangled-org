use std::ops::ControlFlow;

use knot_types::{BranchName, Oid, RepoPath, TagName, UnixSeconds};

use crate::error::CoreError;
use crate::objects::{Commit, EntryKind, Identity, ObjectKind, parse_commit, parse_tag};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SizedEntry {
    pub name: String,
    pub oid: Oid,
    pub kind: EntryKind,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathEntry {
    pub oid: Oid,
    pub kind: EntryKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastCommit {
    pub id: Oid,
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
            BranchTip::Commit(commit) => commit.id,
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
    pub url: String,
    pub branch: Option<BranchName>,
}

knot_types::scalar_newtype! {
    pub struct LogSkip(usize);
    pub struct LogLimit(usize);
}


pub fn branch_tip(target: Oid, kind: ObjectKind, data: &[u8]) -> Result<BranchTip, CoreError> {
    match kind {
        ObjectKind::Commit => parse_commit(target, data).map(|commit| BranchTip::Commit(Box::new(commit))),
        ObjectKind::Tag => {
            let tag = parse_tag(target, data)?;
            Ok(BranchTip::Opaque {
                id: target,
                message: tag.message,
                created_at: tag
                    .tagger
                    .map(|tagger| tagger.time)
                    .unwrap_or(UnixSeconds::new(0)),
            })
        }
        _ => Ok(BranchTip::Opaque {
            id: target,
            message: String::new(),
            created_at: UnixSeconds::new(0),
        }),
    }
}

pub fn tag_info(
    name: TagName,
    target: Oid,
    kind: ObjectKind,
    data: &[u8],
) -> Result<TagInfo, CoreError> {
    match kind {
        ObjectKind::Tag => {
            let tag = parse_tag(target, data)?;
            let created_at = tag
                .tagger
                .as_ref()
                .map(|tagger| tagger.time)
                .unwrap_or(UnixSeconds::new(0));
            Ok(TagInfo {
                name,
                id: target,
                created_at,
                message: tag.message,
                annotated: Some(AnnotatedTag {
                    tagger: tag.tagger,
                    pgp_signature: tag.pgp_signature,
                    target: tag.target,
                }),
            })
        }
        ObjectKind::Commit => {
            let commit = parse_commit(target, data)?;
            Ok(TagInfo {
                name,
                id: target,
                created_at: commit.committer.time,
                message: commit.message,
                annotated: None,
            })
        }
        _ => Ok(TagInfo {
            name,
            id: target,
            created_at: UnixSeconds::new(0),
            message: String::new(),
            annotated: None,
        }),
    }
}

pub fn gitmodules(raw: &[u8]) -> Vec<Submodule> {
    parse_gitmodules(String::from_utf8_lossy(raw).as_ref())
}

pub fn subject_line(message: &str) -> String {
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

fn parse_gitmodules(content: &str) -> Vec<Submodule> {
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
            url: partial.url?,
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
                done.extend(current.and_then(&finish));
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
                done.extend(current.and_then(&finish));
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
    sections.extend(last.and_then(&finish));
    sections
}
