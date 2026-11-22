use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

use axum::extract::State;
use bobbin_knot_proxy::KnotHost;
use gix::ObjectId;
use gix::bstr::{BStr, ByteSlice as _};
use gix::commitgraph::Graph;
use gix::commitgraph::bloom::BloomKey;
use gix::revision::plumbing::Spec as RevSpec;
use gix::revision::walk::Sorting;
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_common::ToSmolStr;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::service_auth::ServiceAuthClaims;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::Datetime;
use jacquard_identity::resolver::IdentityResolver as _;
use knotmirror_git::repo_ext::{MergeError, RepositoryExt as _};
use lexicons::org_tangled::temp::git::{
    delete_branch, list_commits, list_commits_by_ref, sync_fork,
};
use lexicons::sh_tangled::git::{
    merge_commit,
    temp2::{get_blame, get_diff, get_interdiff, merge_check},
};
use lexicons::{org_tangled, sh_tangled};
use tangled_axum::atproto::{AtprotoService as _, ExtractAnyServiceAuth};
use tokio::time::timeout;
use tracing::{info, warn};

use crate::did_ext::DidDocumentExt as _;
use crate::routes::reads::open_repos;
use crate::{AppState, diff, error::XrpcError, last_commit, metrics::BlockingKind};
use knotmirror_types::KnotRepoUrl as _;

const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 100;

const AGENT: &str = concat!("knotmirror/", env!("CARGO_PKG_VERSION"));

const COMMITTER_NAME: &str = "Tangled";
const COMMITTER_EMAIL: &str = "noreply@tangled.sh";
const PUSH_NSID: &str = "org.tangled.git.receivePack";

const MAX_BLAME_OBJECT_BYTES: u64 = 1024 * 1024;
const MAX_BLAME_RUNS: usize = 50_000;
const BLAME_TIMEOUT: Duration = Duration::from_secs(5);

// a compare across years of a big repo can touch tens of thousands of files and run for minutes
const MAX_DIFF_FILES: usize = 3_000;
const DIFF_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy)]
struct DiffLimits {
    files: usize,
    deadline: Instant,
}

impl DiffLimits {
    fn starting_now() -> Self {
        Self {
            files: MAX_DIFF_FILES,
            deadline: Instant::now() + DIFF_TIMEOUT,
        }
    }
}

fn collect_diffs(
    diffs: impl Iterator<Item = anyhow::Result<diff::Diff>>,
    limits: DiffLimits,
) -> Result<Vec<sh_tangled::git::FileDiff>, XrpcError> {
    let mut out = Vec::new();
    for d in diffs {
        if out.len() == limits.files {
            return Err(XrpcError::DiffTooLarge {
                limit: limits.files,
            });
        }
        if Instant::now() > limits.deadline {
            return Err(XrpcError::DiffTimeout);
        }
        out.push(
            d.map_err(|e| XrpcError::CompareError(e.to_string()))?
                .into(),
        );
    }
    Ok(out)
}

enum MergeStyle {
    Rebase,
    Merge,
    // TODO(post-1.0): support more merge strategies
    // RebaseMerge,
    // SquashRebase,
    // SquashRebaseMerge,
    // FastForwardOnly,
}

impl MergeStyle {
    fn parse(style: &str) -> Option<Self> {
        match style {
            "rebase" => Some(Self::Rebase),
            "merge" => Some(Self::Merge),
            _ => None,
        }
    }
}

pub(crate) struct GixSignature<'a>(pub(crate) gix::actor::SignatureRef<'a>);

impl TryFrom<GixSignature<'_>> for sh_tangled::git::Signature {
    type Error = anyhow::Error;

    fn try_from(GixSignature(sig): GixSignature) -> Result<Self, Self::Error> {
        let time = sig.time()?;
        let offset = chrono::FixedOffset::east_opt(time.offset).ok_or_else(|| {
            anyhow::anyhow!("commit timezone offset out of range: {}", time.offset)
        })?;
        let when = chrono::DateTime::from_timestamp(time.seconds, 0)
            .ok_or_else(|| anyhow::anyhow!("commit timestamp out of range: {}", time.seconds))?
            .with_timezone(&offset);
        Ok(Self {
            name: sig.name.to_smolstr(),
            email: sig.email.to_smolstr(),
            when: Datetime::new(when),
            extra_data: Default::default(),
        })
    }
}

impl TryFrom<GixSignature<'_>> for org_tangled::git::Signature {
    type Error = anyhow::Error;

    fn try_from(sig: GixSignature) -> Result<Self, Self::Error> {
        let sh_tangled::git::Signature {
            name, email, when, ..
        } = sig.try_into()?;
        Ok(Self {
            name,
            email,
            when,
            extra_data: Default::default(),
        })
    }
}

struct GixCommit<'a>(&'a gix::Commit<'a>);

impl TryFrom<GixCommit<'_>> for list_commits::Commit {
    type Error = anyhow::Error;

    fn try_from(GixCommit(commit): GixCommit<'_>) -> Result<Self, Self::Error> {
        let decoded = commit.decode()?;
        Ok(Self {
            oid: commit.id.to_smolstr(),
            parents: decoded
                .parents
                .iter()
                .map(|parent| parent.to_smolstr())
                .collect(),
            tree: decoded.tree.to_smolstr(),
            author: GixSignature(decoded.author()?).try_into()?,
            committer: GixSignature(decoded.committer()?).try_into()?,
            extra_headers: decoded
                .extra_headers
                .iter()
                .map(|(key, value)| list_commits::Header {
                    key: key.to_smolstr(),
                    value: value.to_smolstr(),
                    extra_data: Default::default(),
                })
                .collect(),
            message: decoded.message.to_smolstr(),
            stat: None,
            signature: ssh_signature(commit),
            extra_data: Default::default(),
        })
    }
}

/// verifies the commit's ssh signature against the key embedded in it, so it only proves
/// the commit is intact.
fn ssh_signature(commit: &gix::Commit<'_>) -> Option<list_commits::CommitSignature> {
    ssh_signature_of(&commit.data, commit.id.kind())
        .map(|s| list_commits::CommitSignature::SshSignature(Box::new(s)))
}

fn ssh_signature_of(raw: &[u8], kind: gix::hash::Kind) -> Option<list_commits::SshSignature> {
    let (signature, payload) = split_signature(raw, kind)?;
    let signature = ssh_key::SshSig::from_pem(signature).ok()?;
    let key = ssh_key::PublicKey::from(signature.public_key().clone());
    key.verify("git", &payload, &signature).ok()?;
    Some(list_commits::SshSignature {
        fingerprint: key.fingerprint(ssh_key::HashAlg::Sha256).to_smolstr(),
        extra_data: Default::default(),
    })
}

// HACK: `Commit::signature` doesn't handle `gpgsig-sha256` case
fn split_signature(raw: &[u8], kind: gix::hash::Kind) -> Option<(Vec<u8>, Vec<u8>)> {
    let ours: &[u8] = match kind {
        gix::hash::Kind::Sha1 => b"gpgsig",
        gix::hash::Kind::Sha256 => b"gpgsig-sha256",
        _ => return None,
    };
    let end = raw.find(b"\n\n")? + 1;
    let mut signature: Option<Vec<u8>> = None;
    let mut payload = Vec::with_capacity(raw.len());
    // while inside a signature header: whether it is the one we verify
    let mut inside: Option<bool> = None;
    for line in raw[..end].split_inclusive(|&b| b == b'\n') {
        if let (Some(is_ours), Some(rest)) = (inside, line.strip_prefix(b" ")) {
            if is_ours {
                signature.as_mut()?.extend_from_slice(rest);
            }
            continue;
        }
        inside = None;
        let name = line.split(|&b| b == b' ').next().unwrap_or_default();
        if name == b"gpgsig" || name == b"gpgsig-sha256" {
            let is_ours = name == ours;
            if is_ours {
                signature = Some(line[name.len() + 1..].to_vec());
            }
            inside = Some(is_ours);
            continue;
        }
        payload.extend_from_slice(line);
    }
    payload.extend_from_slice(&raw[end..]);
    Some((signature?, payload))
}

impl From<diff::Stat> for org_tangled::git::DiffStat {
    fn from(stat: diff::Stat) -> Self {
        Self {
            insertions: stat.insertions as i64,
            deletions: stat.deletions as i64,
            files_changed: stat.files_changed as i64,
            extra_data: Default::default(),
        }
    }
}

impl From<crate::diff::FileContent> for sh_tangled::git::DiffSrc {
    fn from(f: crate::diff::FileContent) -> Self {
        Self {
            path: f.path.into(),
            oid: f.oid.into(),
            size: f.size as i64,
            is_binary: f.is_binary,
            is_submodule: f.is_submodule,
            content: f
                .content
                .map(|b| String::from_utf8_lossy(&b).into_owned().into()),
            extra_data: Default::default(),
        }
    }
}

impl From<crate::diff::Hunk> for sh_tangled::git::DiffHunk {
    fn from(h: crate::diff::Hunk) -> Self {
        // The novel sets are hash sets; sort them so the output is stable across runs.
        let sorted = |set: rustc_hash::FxHashSet<line_numbers::LineNumber>| -> Vec<i64> {
            let mut v: Vec<i64> = set.into_iter().map(|n| i64::from(n.0)).collect();
            v.sort_unstable();
            v
        };
        Self {
            novel_lhs: sorted(h.novel_lhs),
            novel_rhs: sorted(h.novel_rhs),
            lines: h
                .lines
                .into_iter()
                .map(|(lhs, rhs)| sh_tangled::git::LinePair {
                    lhs: lhs.map(|n| i64::from(n.0)),
                    rhs: rhs.map(|n| i64::from(n.0)),
                    extra_data: Default::default(),
                })
                .collect(),
            extra_data: Default::default(),
        }
    }
}

impl From<crate::diff::Diff> for sh_tangled::git::FileDiff {
    fn from(d: crate::diff::Diff) -> Self {
        Self {
            lhs_src: d.lhs_src.into(),
            rhs_src: d.rhs_src.into(),
            hunks: d.hunks.into_iter().map(Into::into).collect(),
            has_byte_changes: d
                .has_byte_changes
                .map(|(lhs, rhs)| sh_tangled::git::ByteChanges {
                    lhs: lhs as i64,
                    rhs: rhs as i64,
                    extra_data: Default::default(),
                }),
            has_syntactic_changes: d.has_syntactic_changes,
            extra_data: Default::default(),
        }
    }
}

/// Resolve a full hex oid to a commit that actually exists in `repo`.
pub(crate) fn find_commit(repo: &gix::Repository, sha: &str) -> Result<gix::ObjectId, XrpcError> {
    let oid = gix::ObjectId::from_hex(sha.as_bytes())
        .map_err(|e| XrpcError::InvalidRequest(format!("bad commit sha {sha:?}: {e}")))?;
    repo.find_commit(oid)
        .map_err(|_| XrpcError::RevisionNotFound {
            rev: sha.to_owned(),
        })?;
    Ok(oid)
}

pub(crate) fn find_diff_base(
    repo: &gix::Repository,
    sha: &str,
) -> Result<Option<gix::ObjectId>, XrpcError> {
    let oid = gix::ObjectId::from_hex(sha.as_bytes())
        .map_err(|e| XrpcError::InvalidRequest(format!("bad commit sha {sha:?}: {e}")))?;
    if oid == gix::ObjectId::empty_tree(repo.object_hash()) {
        return Ok(None);
    }
    find_commit(repo, sha).map(Some)
}

// ── blame ──────────────────────────────────────────────────────────────

#[derive(Debug, thiserror::Error)]
#[error("blame computation deadline exceeded")]
struct BlameDeadline {
    source: BlameDeadlineMarker,
}

#[derive(Debug, thiserror::Error)]
#[error("blame deadline marker")]
struct BlameDeadlineMarker;

struct DeadlineObjects<'a> {
    git: &'a gix::Repository,
    deadline: Instant,
}

impl DeadlineObjects<'_> {
    fn check(&self) -> Result<(), gix::objs::find::Error> {
        if Instant::now() >= self.deadline {
            return Err(Box::new(BlameDeadline {
                source: BlameDeadlineMarker,
            }));
        }
        Ok(())
    }
}

impl gix::objs::FindHeader for DeadlineObjects<'_> {
    fn try_header(
        &self,
        id: &gix::hash::oid,
    ) -> Result<Option<gix::objs::Header>, gix::objs::find::Error> {
        self.check()?;
        gix::objs::FindHeader::try_header(self.git, id)
    }
}

impl gix::objs::Find for DeadlineObjects<'_> {
    fn try_find<'a>(
        &self,
        id: &gix::hash::oid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<Option<gix::objs::Data<'a>>, gix::objs::find::Error> {
        self.check()?;
        gix::objs::Find::try_find(self.git, id, buffer)
    }
}

fn caused_by<T: std::error::Error + 'static>(
    error: &(dyn std::error::Error + 'static),
    predicate: fn(&T) -> bool,
) -> bool {
    error.downcast_ref::<T>().is_some_and(predicate)
        || error
            .source()
            .is_some_and(|source| caused_by(source, predicate))
}

pub(crate) fn allocation_limited(error: &(dyn std::error::Error + 'static)) -> bool {
    caused_by::<gix::odb::loose::find::Error>(error, |error| {
        matches!(error, gix::odb::loose::find::Error::OutOfMemory { .. })
    }) || caused_by::<gix::odb::pack::data::decode::Error>(error, |error| {
        matches!(error, gix::odb::pack::data::decode::Error::OutOfMemory)
    })
}

fn map_blame_error(error: &(dyn std::error::Error + 'static)) -> XrpcError {
    if caused_by::<BlameDeadlineMarker>(error, |_| true) {
        XrpcError::BlameTimeout
    } else if allocation_limited(error) {
        XrpcError::BlameTooLarge
    } else {
        XrpcError::Internal(error.to_string())
    }
}

fn get_blame_inner(
    repo_path: &Path,
    refspec: &str,
    path: &str,
    deadline: Instant,
) -> Result<get_blame::GetBlameOutput, XrpcError> {
    if path.is_empty() {
        return Err(XrpcError::InvalidRequest(
            "missing path parameter".to_owned(),
        ));
    }
    if refspec.is_empty() || refspec.contains('\0') || refspec.starts_with('-') {
        return Err(XrpcError::InvalidRequest(format!(
            "invalid ref spec {refspec:?}"
        )));
    }

    let repo = gix::open_opts(
        repo_path,
        gix::open::Options::default().config_overrides([format!(
            "gitoxide.objects.allocLimit={MAX_BLAME_OBJECT_BYTES}"
        )]),
    )
    .map_err(|e| XrpcError::RepoNotFound {
        detail: e.to_string(),
    })?;

    let id = match repo.rev_parse_single(refspec.as_bytes()) {
        Ok(id) => id,
        Err(gix::revision::spec::parse::single::Error::RangedRev { spec }) => {
            return Err(XrpcError::InvalidRequest(format!(
                "ref must resolve to a single revision, got a range: {spec}"
            )));
        }
        Err(error) => {
            return Err(XrpcError::RefNotFound {
                rev: refspec.to_owned(),
                detail: error.to_string(),
            });
        }
    };
    let peeled = id
        .object()
        .and_then(|object| object.peel_tags_to_end())
        .map_err(|e| XrpcError::RefNotFound {
            rev: refspec.to_owned(),
            detail: e.to_string(),
        })?;
    let commit_oid = peeled.id;
    let commit = peeled
        .try_into_commit()
        .map_err(|_| XrpcError::RefNotFound {
            rev: refspec.to_owned(),
            detail: "revision does not point at a commit".to_owned(),
        })?;

    let tree = commit
        .tree()
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    let entry = tree
        .lookup_entry_by_path(path)
        .map_err(|e| XrpcError::Internal(e.to_string()))?
        .filter(|entry| {
            matches!(
                entry.mode().kind(),
                gix::objs::tree::EntryKind::Blob
                    | gix::objs::tree::EntryKind::BlobExecutable
                    | gix::objs::tree::EntryKind::Link
            )
        })
        .ok_or_else(|| XrpcError::FileNotFound {
            path: path.to_owned(),
        })?;

    let header = repo
        .find_header(entry.object_id())
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    if header.size() > MAX_BLAME_OBJECT_BYTES {
        return Err(XrpcError::BlameTooLarge);
    }

    let file_path = path.as_bytes().as_bstr();
    let cache = repo
        .commit_graph_if_enabled()
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    let mut resource_cache = repo
        .diff_resource_cache_for_tree_diff()
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    let options = gix::blame::Options {
        diff_algorithm: repo
            .diff_algorithm()
            .map_err(|e| XrpcError::Internal(e.to_string()))?,
        rewrites: Some(gix::diff::Rewrites::default()),
        ..Default::default()
    };
    let outcome = gix::blame::file(
        DeadlineObjects {
            git: &repo,
            deadline,
        },
        commit_oid,
        cache,
        &mut resource_cache,
        file_path,
        options,
    )
    .map_err(|error| match error {
        gix::blame::Error::FileMissing { file_path, .. } => XrpcError::FileNotFound {
            path: file_path.to_string(),
        },
        error => map_blame_error(&error),
    })?;
    if outcome.entries.len() > MAX_BLAME_RUNS {
        return Err(XrpcError::BlameTooLarge);
    }

    let commit_oids: BTreeSet<gix::ObjectId> = outcome
        .entries
        .iter()
        .map(|entry| entry.commit_id)
        .collect();
    let commits = commit_oids
        .into_iter()
        .map(|oid| -> Result<get_blame::Commit, XrpcError> {
            if Instant::now() >= deadline {
                return Err(XrpcError::BlameTimeout);
            }
            let commit = repo
                .find_commit(oid)
                .map_err(|e| XrpcError::Internal(e.to_string()))?;
            let decoded = commit
                .decode()
                .map_err(|e| XrpcError::Internal(e.to_string()))?;
            Ok(get_blame::Commit {
                oid: oid.to_smolstr(),
                message: decoded.message.to_smolstr(),
                author: GixSignature(
                    decoded
                        .author()
                        .map_err(|e| XrpcError::Internal(e.to_string()))?,
                )
                .try_into()
                .map_err(|e: anyhow::Error| XrpcError::Internal(e.to_string()))?,
                extra_data: Default::default(),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;

    let runs = outcome
        .entries
        .into_iter()
        .map(|entry| get_blame::Run {
            start: i64::from(entry.start_in_blamed_file) + 1,
            count: i64::from(entry.len.get()),
            commit: entry.commit_id.to_smolstr(),
            extra_data: Default::default(),
        })
        .collect();

    Ok(get_blame::GetBlameOutput {
        commit: commit_oid.to_smolstr(),
        commits,
        runs,
        extra_data: Default::default(),
    })
}

pub(crate) async fn get_blame(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<get_blame::GetBlameRequest>,
) -> Result<XrpcResponse<get_blame::GetBlameRequest>, XrpcError> {
    tracing::Span::current().record("repo", args.repo.as_str());
    let repo_path = state.layout.repo_path(&args.repo);
    let deadline = Instant::now() + BLAME_TIMEOUT;
    let task = crate::metrics::blocking(BlockingKind::Git, move || {
        get_blame_inner(
            &repo_path,
            args.r#ref.as_ref(),
            args.path.as_ref(),
            deadline,
        )
    });
    timeout(BLAME_TIMEOUT, task)
        .await
        .map_err(|_| XrpcError::BlameTimeout)?
        .map_err(|e| XrpcError::Internal(e.to_string()))?
        .map(XrpcResponse)
}

fn get_diff_inner(
    repo: &gix::Repository,
    base: Option<gix::ObjectId>,
    head: gix::ObjectId,
    limits: DiffLimits,
) -> Result<Vec<sh_tangled::git::FileDiff>, XrpcError> {
    let trees = || -> anyhow::Result<_> {
        let old = match base {
            Some(base) => {
                let merge_base = repo.merge_base(base, head)?.detach();
                repo.find_tree(repo.find_commit(merge_base)?.tree_id()?)?
            }
            None => repo.empty_tree(),
        };
        let new = repo.find_tree(repo.find_commit(head)?.tree_id()?)?;
        Ok((old, new))
    };
    let (old, new) = trees().map_err(|e| XrpcError::CompareError(e.to_string()))?;
    let diffs =
        diff::diff(repo, &old, &new, false).map_err(|e| XrpcError::CompareError(e.to_string()))?;
    collect_diffs(diffs, limits)
}

#[axum::debug_handler]
pub(crate) async fn get_diff(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<get_diff::GetDiffRequest>,
) -> Result<XrpcResponse<get_diff::GetDiffRequest>, XrpcError> {
    let span = tracing::Span::current();
    span.record("repo", args.head_repo.as_str());
    span.record("base_repo", args.base_repo.as_str());
    let scratch = state
        .layout
        .open_scratch(&[&args.head_repo, &args.base_repo])?;
    let base = find_diff_base(&scratch, args.base_commit.as_ref())?;
    let head = find_commit(&scratch, args.head_commit.as_ref())?;

    let limits = DiffLimits::starting_now();
    let task = crate::metrics::blocking(BlockingKind::Git, move || {
        get_diff_inner(&scratch, base, head, limits)
    });
    timeout(DIFF_TIMEOUT, task)
        .await
        .map_err(|_| XrpcError::DiffTimeout)?
        .map_err(|e| XrpcError::Internal(e.to_string()))?
        .map(|diffs| {
            XrpcResponse(get_diff::GetDiffOutput {
                diffs,
                extra_data: Default::default(),
            })
        })
}

fn get_interdiff_inner(
    repo: &gix::Repository,
    (from_base_id, from_head_id): (ObjectId, ObjectId),
    (to_base_id, to_head_id): (ObjectId, ObjectId),
    limits: DiffLimits,
) -> Result<Vec<sh_tangled::git::FileDiff>, XrpcError> {
    let to_head = repo
        .find_commit(to_head_id)
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    let to_head_tree = to_head
        .tree()
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    let rebased_tree = diff::prepare_interdiff(repo, (from_base_id, from_head_id), to_base_id)
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    let diffs = diff::diff(repo, &rebased_tree, &to_head_tree, true)
        .map_err(|e| XrpcError::CompareError(e.to_string()))?;
    collect_diffs(diffs, limits)
}

#[axum::debug_handler]
pub(crate) async fn get_interdiff(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<get_interdiff::GetInterdiffRequest>,
) -> Result<XrpcResponse<get_interdiff::GetInterdiffRequest>, XrpcError> {
    let span = tracing::Span::current();
    span.record("repo", args.head_repo.as_str());
    span.record("base_repo", args.base_repo.as_str());
    let from_base_id = ObjectId::from_hex(args.base_commit1.as_bytes())
        .map_err(|e| XrpcError::InvalidRequest(e.to_string()))?;
    let from_head_id = ObjectId::from_hex(args.base_commit2.as_bytes())
        .map_err(|e| XrpcError::InvalidRequest(e.to_string()))?;
    let to_base_id = ObjectId::from_hex(args.head_commit1.as_bytes())
        .map_err(|e| XrpcError::InvalidRequest(e.to_string()))?;
    let to_head_id = ObjectId::from_hex(args.head_commit2.as_bytes())
        .map_err(|e| XrpcError::InvalidRequest(e.to_string()))?;

    let scratch = state
        .layout
        .open_scratch(&[&args.head_repo, &args.base_repo])?;

    let limits = DiffLimits::starting_now();
    let task = crate::metrics::blocking(BlockingKind::Git, move || {
        get_interdiff_inner(
            &scratch,
            (from_base_id, from_head_id),
            (to_base_id, to_head_id),
            limits,
        )
    });
    timeout(DIFF_TIMEOUT, task)
        .await
        .map_err(|_| XrpcError::DiffTimeout)?
        .map_err(|e| XrpcError::Internal(e.to_string()))?
        .map(|diffs| {
            XrpcResponse(get_interdiff::GetInterdiffOutput {
                diffs,
                extra_data: Default::default(),
            })
        })
}

fn commit_log_walk<'repo>(
    repo: &'repo gix::Repository,
    ranges: &[SmolStr],
) -> Result<gix::revision::Walk<'repo>, XrpcError> {
    let mut tips = Vec::new();
    let mut hidden = Vec::new();
    for range in ranges {
        match range.split_once("..") {
            Some((from, to)) => {
                hidden.push(find_commit(repo, from)?);
                tips.push(find_commit(repo, to)?);
            }
            None => tips.push(find_commit(repo, range)?),
        }
    }

    repo.rev_walk(tips)
        .sorting(Sorting::ByCommitTime(Default::default()))
        .with_hidden(hidden)
        .all()
        .map_err(|e| XrpcError::Internal(e.to_string()))
}

fn path_entry(
    repo: &gix::Repository,
    commit: gix::ObjectId,
    path: &str,
) -> Result<Option<gix::ObjectId>, XrpcError> {
    let internal = |e: &dyn ToString| XrpcError::Internal(e.to_string());
    let tree = repo
        .find_commit(commit)
        .map_err(|e| internal(&e))?
        .tree()
        .map_err(|e| internal(&e))?;
    let entry = tree.lookup_entry_by_path(path).map_err(|e| internal(&e))?;
    Ok(entry.map(|entry| entry.object_id()))
}

// merges compare against their first parent only
fn commit_touches(
    repo: &gix::Repository,
    commit: &gix::Commit<'_>,
    path: &str,
) -> Result<bool, XrpcError> {
    let parent = match commit.parent_ids().next() {
        Some(parent) => path_entry(repo, parent.detach(), path)?,
        None => None,
    };
    Ok(path_entry(repo, commit.id, path)? != parent)
}

// a log of one path stops at its deadline and returns what it found so far
struct PathLog<'a> {
    path: &'a str,
    deadline: Instant,
    graph: Option<Graph>,
    key: Option<BloomKey>,
    #[cfg(test)]
    scanned: std::cell::Cell<usize>,
}

impl<'a> PathLog<'a> {
    fn new(repo: &gix::Repository, path: &'a str, deadline: Instant) -> Self {
        let graph = repo.commit_graph_if_enabled().ok().flatten();
        let key = graph
            .as_ref()
            .and_then(|graph| last_commit::bloom_key(graph, BStr::new(path)));
        Self {
            path,
            deadline,
            graph,
            key,
            #[cfg(test)]
            scanned: Default::default(),
        }
    }

    fn expired(&self) -> bool {
        Instant::now() >= self.deadline
    }

    // a commit without a changed-path filter gets the full lookup
    fn ruled_out_by_filter(&self, id: ObjectId) -> bool {
        let (Some(graph), Some(key)) = (&self.graph, &self.key) else {
            return false;
        };
        !last_commit::maybe_changed(graph.commit_by_id(id), [key])
    }

    fn excludes(&self, repo: &gix::Repository, id: ObjectId) -> Result<bool, XrpcError> {
        #[cfg(test)]
        self.scanned.set(self.scanned.get() + 1);
        if self.ruled_out_by_filter(id) {
            return Ok(true);
        }
        let commit = repo
            .find_commit(id)
            .map_err(|e| XrpcError::Internal(e.to_string()))?;
        Ok(!commit_touches(repo, &commit, self.path)?)
    }
}

fn list_commits_inner(
    repo: &gix::Repository,
    stats: &diff::StatCache,
    args: list_commits::ListCommits,
    path_log: Option<&PathLog>,
) -> Result<Vec<list_commits::Commit>, XrpcError> {
    let walk = commit_log_walk(repo, args.ranges.as_deref().unwrap_or_default())?;

    let limit = args
        .limit
        .map(|limit| limit as u32)
        .unwrap_or(DEFAULT_LIMIT);
    if limit == 0 || limit > MAX_LIMIT {
        return Err(XrpcError::InvalidRequest(format!(
            "limit must be between 1 and {MAX_LIMIT}"
        )));
    }

    let mut commits: Vec<list_commits::Commit> = Vec::with_capacity(limit as usize);
    let mut skipped = 0usize;

    for info in walk {
        let info = info.map_err(|e| XrpcError::Internal(e.to_string()))?;
        if let Some(path_log) = path_log {
            if path_log.expired() {
                break;
            }
            if path_log.excludes(repo, info.id)? {
                continue;
            }
        }

        if (skipped as i64) < args.skip.unwrap_or(0) {
            skipped += 1;
            continue;
        }

        let commit = info
            .object()
            .map_err(|e| XrpcError::Internal(e.to_string()))?;
        let mut row = list_commits::Commit::try_from(GixCommit(&commit))
            .map_err(|e| XrpcError::Internal(e.to_string()))?;
        if args.include_stats.unwrap_or(false) {
            let stat = stats.commit(repo, &commit);
            row.stat = stat
                .inspect_err(|error| warn!(oid = %commit.id, %error, "commit stat failed"))
                .ok()
                .map(Into::into);
        }
        commits.push(row);
        if commits.len() == limit as usize {
            break;
        }
    }

    Ok(commits)
}

#[axum::debug_handler]
pub(crate) async fn list_commits(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<list_commits::ListCommitsRequest>,
) -> Result<XrpcResponse<list_commits::ListCommitsRequest>, XrpcError> {
    let repo = open_repos(&state, &args.repos)?;
    let stats = state.stats.clone();
    crate::metrics::blocking(BlockingKind::Git, move || {
        list_commits_inner(&repo, &stats, args, None)
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))?
    .map(|commits| {
        XrpcResponse(list_commits::ListCommitsOutput {
            commits,
            extra_data: Default::default(),
        })
    })
}

fn resolve_ref_ranges(
    repo: &gix::Repository,
    ranges: &[SmolStr],
) -> Result<Vec<SmolStr>, XrpcError> {
    let peel = |id| -> anyhow::Result<ObjectId> { Ok(repo.find_object(id)?.peel_to_commit()?.id) };
    ranges
        .iter()
        .map(|range| {
            let resolve = || -> anyhow::Result<SmolStr> {
                Ok(match repo.rev_parse(range.as_bytes().as_bstr())?.detach() {
                    RevSpec::Include(id) => peel(id)?.to_smolstr(),
                    RevSpec::Range { from, to } => format!("{}..{}", peel(from)?, peel(to)?).into(),
                    spec => anyhow::bail!("The spec isn't currently supported: {spec:?}"),
                })
            };
            resolve().map_err(|e| XrpcError::RefNotFound {
                rev: range.to_string(),
                detail: e.to_string(),
            })
        })
        .collect()
}

#[axum::debug_handler]
pub(crate) async fn list_commits_by_ref(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<list_commits_by_ref::ListCommitsByRefRequest>,
) -> Result<XrpcResponse<list_commits_by_ref::ListCommitsByRefRequest>, XrpcError> {
    let repo = open_repos(&state, std::slice::from_ref(&args.repo))?;
    let stats = state.stats.clone();
    crate::metrics::blocking(BlockingKind::Git, move || {
        let ranges = resolve_ref_ranges(&repo, args.ranges.as_deref().unwrap_or_default())?;
        let deadline = Instant::now() + last_commit::BUDGET;
        let path_log = args
            .path
            .as_deref()
            .map(|path| PathLog::new(&repo, path, deadline));
        list_commits_inner(
            &repo,
            &stats,
            list_commits::ListCommits {
                repos: vec![args.repo],
                ranges: Some(ranges),
                limit: args.limit,
                skip: args.skip,
                include_stats: args.include_stats,
            },
            path_log.as_ref(),
        )
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))?
    .map(|commits| {
        XrpcResponse(list_commits_by_ref::ListCommitsByRefOutput {
            commits,
            extra_data: Default::default(),
        })
    })
}

#[axum::debug_handler]
pub(crate) async fn merge_check(
    State(state): State<AppState>,
    ExtractXrpc(params): ExtractXrpc<merge_check::MergeCheckRequest>,
) -> Result<XrpcResponse<merge_check::MergeCheckRequest>, XrpcError> {
    let span = tracing::Span::current();
    span.record("repo", params.target_repo.as_str());
    span.record("base_repo", params.source_repo.as_str());
    let scratch = state
        .layout
        .open_scratch(&[&params.target_repo, &params.source_repo])?;
    let target = find_commit(&scratch, params.target_commit.as_ref())?;
    let source = find_commit(&scratch, params.source_commit.as_ref())?;

    crate::metrics::blocking(BlockingKind::Git, move || {
        crate::merge::merge_check(&scratch, target, source)
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))?
    .map(XrpcResponse)
    .map_err(|e| XrpcError::Internal(e.to_string()))
}

#[axum::debug_handler]
pub(crate) async fn merge_commit(
    State(state): State<AppState>,
    ExtractAnyServiceAuth(auth, token): ExtractAnyServiceAuth,
    ExtractXrpc(input): ExtractXrpc<merge_commit::MergeCommitRequest>,
) -> Result<XrpcResponse<merge_commit::MergeCommitRequest>, XrpcError> {
    let span = tracing::Span::current();
    span.record("repo", input.target.repo.as_str());
    span.record("base_repo", input.source.repo.as_str());
    require_push_token(&auth)?;

    // 1. validate inputs
    let merge_style = MergeStyle::parse(input.style.as_str()).ok_or_else(|| {
        XrpcError::InvalidRequest(format!("unknown merge style: {:?}", input.style.as_str()))
    })?;
    let target_branch = head_ref(input.target.branch.as_str())?;

    // 2. load target & source repos as scratch repo.
    let scratch = state
        .layout
        .open_scratch(&[&input.target.repo, &input.source.repo])?;
    let source_commit_id = find_commit(&scratch, input.source.commit.as_str())?;
    let target_commit_id = find_commit(&scratch, input.target.commit.as_str())?;

    // TODO(boltless): check knot reachability here

    let mut hidden = vec![target_commit_id];
    if input.source.repo == input.target.repo {
        hidden.push(source_commit_id);
    }

    let remote = push_remote(&state, &input.target.repo, &auth).await?;

    let http = state.http.clone();
    let committer = gix::actor::Signature {
        name: COMMITTER_NAME.into(),
        email: COMMITTER_EMAIL.into(),
        time: gix::date::Time::new(chrono::Utc::now().timestamp(), 0),
    };
    let content = input.merge_commit.unwrap_or_default();
    let author = content.author.map(|author| {
        let when = author.when.as_ref();
        gix::actor::Signature {
            name: author.name.as_str().into(),
            email: author.email.as_str().into(),
            time: gix::date::Time::new(when.timestamp(), when.offset().local_minus_utc()),
        }
    });
    let mut message = content.message.map_or_else(
        || format!("Merge commit '{source_commit_id}'"),
        |m| m.to_string(),
    );
    if !message.ends_with('\n') {
        message.push('\n');
    }
    // NOTE: gix's async traits doesn't implement `Send`, so we should basically do a blocking IO
    // while pushing. Not using `gix_transport::blocking_io` because that one is for one-shot and
    // loose connection between handshake & git-receive-pack calls.
    // TODO(boltless): implement `gix_transport::async_io_send` or something like that.
    let runtime = tokio::runtime::Handle::current();
    let (merged, statuses) = crate::metrics::blocking(BlockingKind::Transport, move || {
        // 3. merge
        let merged = match merge_style {
            MergeStyle::Rebase => scratch.rebase(source_commit_id, target_commit_id, committer),
            MergeStyle::Merge => scratch.merge(
                source_commit_id,
                target_commit_id,
                author.unwrap_or_else(|| committer.clone()),
                committer,
                message.into(),
            ),
            // TODO(post-1.0): support more merge strategies
        }
        .map_err(|e| match e {
            MergeError::Conflicts(paths) => XrpcError::MergeConflict(paths),
            _ => XrpcError::Internal(e.to_string()),
        })?;

        // 4. push the merged tip to the target repository
        let mut transport = crate::git_transport::HttpTransport::new(http, remote.clone(), token);
        let mut session = runtime
            .block_on(gix_receive_pack::Session::handshake(
                &mut transport,
                Some(AGENT),
            ))
            .map_err(|e| XrpcError::Internal(format!("{remote}: {e}")))?;

        let pack = build_pack(&scratch, session.advertised(), merged, hidden)
            .map_err(|e| XrpcError::Internal(format!("{e:#}")))?;

        let statuses = runtime
            .block_on(session.push(
                false,
                &[gix_receive_pack::Update {
                    name: target_branch,
                    expected_old: target_commit_id,
                    new: merged,
                }],
                pack.as_deref(),
                gix_receive_pack::Options {
                    atomic: true,
                    push_options: &[],
                    quiet: false,
                },
                &mut gix::progress::Discard,
                &gix::interrupt::IS_INTERRUPTED,
            ))
            .map_err(|e| XrpcError::Internal(format!("{remote}: {e}")))?;
        Ok::<_, XrpcError>((merged, statuses))
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))??;

    if let Some(reason) = statuses.iter().find_map(|s| s.status.as_ref().err()) {
        return Err(XrpcError::PushRejected(reason.to_string()));
    }

    info!(
        pusher = %auth.iss.as_str(),
        repo = %input.target.repo.as_str(),
        branch = %input.target.branch.as_str(),
        commit = %merged,
        "merged"
    );
    Ok(XrpcResponse(()))
}

#[axum::debug_handler]
pub(crate) async fn delete_branch(
    State(state): State<AppState>,
    ExtractAnyServiceAuth(auth, token): ExtractAnyServiceAuth,
    ExtractXrpc(input): ExtractXrpc<delete_branch::DeleteBranchRequest>,
) -> Result<XrpcResponse<delete_branch::DeleteBranchRequest>, XrpcError> {
    tracing::Span::current().record("repo", input.repo.as_str());
    require_push_token(&auth)?;
    let refname = head_ref(input.branch.as_str())?;

    let expected_old = {
        let repo = state
            .layout
            .open(&input.repo)
            .map_err(|e| XrpcError::RepoNotFound {
                detail: e.to_string(),
            })?;
        let reference = repo
            .try_find_reference(refname.as_ref().as_partial_name())
            .map_err(|e| XrpcError::Internal(e.to_string()))?
            .ok_or_else(|| XrpcError::RefNotFound {
                rev: input.branch.to_string(),
                detail: "the mirror holds no such branch".to_owned(),
            })?;
        // Not peeled: `expected_old` is the value the knot holds for the ref itself, and peeling an
        // annotated tag would name something the knot never wrote there.
        reference
            .target()
            .try_id()
            .ok_or_else(|| {
                XrpcError::InvalidRequest(format!(
                    "{:?} is a symbolic ref, not a branch",
                    input.branch.as_str()
                ))
            })?
            .to_owned()
    };

    let remote = push_remote(&state, &input.repo, &auth).await?;
    let http = state.http.clone();
    // NOTE: see note from `merge_commit()`.
    // TODO(boltless): implement `gix_transport::async_io_send` or something like that.
    let runtime = tokio::runtime::Handle::current();
    let statuses = crate::metrics::blocking(BlockingKind::Transport, move || {
        let mut transport = crate::git_transport::HttpTransport::new(http, remote.clone(), token);
        let mut session = runtime
            .block_on(gix_receive_pack::Session::handshake(
                &mut transport,
                Some(AGENT),
            ))
            .map_err(|e| XrpcError::Internal(format!("{remote}: {e}")))?;

        runtime
            .block_on(session.push(
                false,
                &[gix_receive_pack::Update {
                    name: refname,
                    expected_old,
                    new: gix::ObjectId::null(expected_old.kind()),
                }],
                None,
                gix_receive_pack::Options {
                    atomic: true,
                    push_options: &[],
                    quiet: false,
                },
                &mut gix::progress::Discard,
                &gix::interrupt::IS_INTERRUPTED,
            ))
            .map_err(|e| XrpcError::Internal(format!("{remote}: {e}")))
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))??;

    if let Some(reason) = statuses.iter().find_map(|s| s.status.as_ref().err()) {
        return Err(XrpcError::PushRejected(reason.to_string()));
    }

    info!(
        pusher = %auth.iss.as_str(),
        repo = %input.repo.as_str(),
        branch = %input.branch.as_str(),
        "deleted branch"
    );
    Ok(XrpcResponse(()))
}

#[axum::debug_handler]
pub(crate) async fn sync_fork(
    State(state): State<AppState>,
    ExtractAnyServiceAuth(auth, token): ExtractAnyServiceAuth,
    ExtractXrpc(input): ExtractXrpc<sync_fork::SyncForkRequest>,
) -> Result<XrpcResponse<sync_fork::SyncForkRequest>, XrpcError> {
    let span = tracing::Span::current();
    span.record("repo", input.repo.as_str());
    span.record("base_repo", input.source.as_str());
    require_push_token(&auth)?;
    let refname = head_ref(input.branch.as_str())?;

    let tip = {
        let source = state
            .layout
            .open(&input.source)
            .map_err(|e| XrpcError::RepoNotFound {
                detail: e.to_string(),
            })?;
        source
            .try_find_reference(refname.as_ref().as_partial_name())
            .map_err(|e| XrpcError::Internal(e.to_string()))?
            .ok_or_else(|| XrpcError::RefNotFound {
                rev: input.branch.to_string(),
                detail: "the mirror holds no such branch on the upstream".to_owned(),
            })?
            .peel_to_commit()
            .map_err(|e| XrpcError::Internal(e.to_string()))?
            .id
    };
    let scratch = state.layout.open_scratch(&[&input.repo, &input.source])?;

    let remote = push_remote(&state, &input.repo, &auth).await?;
    let http = state.http.clone();
    // NOTE: see note from `merge_commit()`.
    // TODO(boltless): implement `gix_transport::async_io_send` or something like that.
    let runtime = tokio::runtime::Handle::current();
    let statuses = crate::metrics::blocking(BlockingKind::Transport, move || {
        let mut transport = crate::git_transport::HttpTransport::new(http, remote.clone(), token);
        let mut session = runtime
            .block_on(gix_receive_pack::Session::handshake(
                &mut transport,
                Some(AGENT),
            ))
            .map_err(|e| XrpcError::Internal(format!("{remote}: {e}")))?;

        // Compare against what the knot holds, not the mirror, which may lag behind it.
        let expected_old = session
            .advertised()
            .remote_refs
            .get(&refname)
            .copied()
            .unwrap_or_else(|| gix::ObjectId::null(tip.kind()));
        if expected_old == tip {
            return Ok(Vec::new());
        }

        let pack = build_pack(&scratch, session.advertised(), tip, Vec::new())
            .map_err(|e| XrpcError::Internal(format!("{e:#}")))?;

        runtime
            .block_on(session.push(
                false,
                &[gix_receive_pack::Update {
                    name: refname,
                    expected_old,
                    new: tip,
                }],
                pack.as_deref(),
                gix_receive_pack::Options {
                    atomic: true,
                    push_options: &[],
                    quiet: false,
                },
                &mut gix::progress::Discard,
                &gix::interrupt::IS_INTERRUPTED,
            ))
            .map_err(|e| XrpcError::Internal(format!("{remote}: {e}")))
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))??;

    if let Some(reason) = statuses.iter().find_map(|s| s.status.as_ref().err()) {
        return Err(XrpcError::PushRejected(reason.to_string()));
    }

    info!(
        pusher = %auth.iss.as_str(),
        repo = %input.repo.as_str(),
        source = %input.source.as_str(),
        branch = %input.branch.as_str(),
        commit = %tip,
        "synced fork"
    );
    Ok(XrpcResponse(()))
}

fn require_push_token(auth: &ServiceAuthClaims) -> Result<(), XrpcError> {
    if auth
        .lxm
        .as_ref()
        .is_none_or(|lxm| lxm.as_str() != PUSH_NSID)
    {
        return Err(XrpcError::Unauthorized(format!(
            "the token is bound to {:?}, which is not the push method",
            auth.lxm.as_ref().map(|lxm| lxm.as_str())
        )));
    }
    Ok(())
}

fn head_ref(branch: &str) -> Result<gix::refs::FullName, XrpcError> {
    gix::refs::FullName::try_from(format!("refs/heads/{branch}"))
        .map_err(|e| XrpcError::InvalidRequest(format!("bad branch name {branch:?}: {e}")))
}

async fn push_remote(
    state: &AppState,
    repo: &Did,
    auth: &ServiceAuthClaims,
) -> Result<String, XrpcError> {
    let did = repo.as_str();
    let document = state
        .resolver()
        .resolve_did_doc_owned(repo)
        .await
        .map_err(|e| XrpcError::Internal(format!("could not resolve {did}: {e}")))?;
    let endpoint = document
        .knot_endpoint()
        // TODO(post-1.0): remove legacy `#atproto_pds` fallback
        .or_else(|| document.pds_endpoint())
        .ok_or_else(|| XrpcError::InvalidRequest(format!("{did} declares no knot service")))?;
    let knot = state
        .knot_policy
        .safe_knot_host(endpoint.as_str())
        .map_err(|_reason| {
            XrpcError::InvalidRequest(format!("{did} declares invalid knot service endpoint"))
        })?;

    let audience = knot_service_did(&knot);
    if auth.aud.audience().as_str() != audience {
        return Err(XrpcError::Unauthorized(format!(
            "the token is audienced to {}, but {did} is hosted on {audience}",
            auth.aud.as_str()
        )));
    }

    Ok(knot.repo_url(did))
}

fn knot_service_did(knot: &KnotHost) -> String {
    let url = knot.url();
    match url.port() {
        Some(port) => format!("did:web:{}%3A{port}", url.host_str().unwrap_or_default()),
        None => format!("did:web:{}", url.host_str().unwrap_or_default()),
    }
}

fn build_pack(
    scratch: &knotmirror_git::scratch::TempRepository,
    advertised: &gix_receive_pack::ReceivePackAdvertisement,
    new_commit_id: gix::ObjectId,
    hidden: Vec<gix::ObjectId>,
) -> anyhow::Result<Option<Vec<u8>>> {
    use gix::parallel::{InOrderIter, reduce::Finalize as _};
    use gix::progress::Discard;
    use gix_pack::data::{Version, output};

    const CHUNK_SIZE: usize = 50;

    anyhow::ensure!(
        advertised.capabilities.contains("ofs-delta"),
        "the knot does not read offset deltas"
    );
    let object_hash = advertised.object_hash()?;
    anyhow::ensure!(
        object_hash == scratch.object_hash(),
        "the knot speaks {object_hash} but the mirror is {}",
        scratch.object_hash()
    );

    let mut objects = scratch.objects.clone().into_inner();
    objects.prevent_pack_unload();

    let haves = hidden
        .into_iter()
        // TODO: chain synced ref tips in local mirror
        .chain(advertised.remote_refs.values().copied())
        .chain(advertised.advertised_haves.iter().copied());
    let (counts, outcome) = output::count::reachable(
        objects.clone(),
        [new_commit_id],
        haves,
        &Discard,
        &gix::interrupt::IS_INTERRUPTED,
    )?;
    info!(
        commits = outcome.commits,
        boundary = outcome.boundary,
        objects = outcome.objects,
        ignored_haves = outcome.ignored_haves,
        "counted pack"
    );
    if counts.is_empty() {
        return Ok(None);
    }

    let num_entries = u32::try_from(counts.len())
        .map_err(|_| anyhow::anyhow!("{} objects do not fit into a pack", counts.len()))?;
    let counted = output::entry::iter_from_counts(
        counts,
        objects,
        Box::new(Discard),
        output::entry::iter_from_counts::Options {
            // TODO(boltless): get thread limit like knot does
            thread_limit: Some(1),
            mode: output::entry::iter_from_counts::Mode::PackCopyAndBaseObjects,
            allow_thin_pack: false,
            chunk_size: CHUNK_SIZE,
            version: Version::V2,
        },
    );

    let mut in_order = InOrderIter::from(counted);
    let mut pack = Vec::new();
    let mut writer = output::bytes::FromEntriesIter::new(
        in_order.by_ref(),
        &mut pack,
        num_entries,
        Version::V2,
        object_hash,
    );
    writer.try_fold((), |(), written| written.map(|_| ()))?;

    let stats = in_order.inner.finalize()?;
    anyhow::ensure!(
        stats.missing_objects == 0,
        "{} object(s) could not be found, which would have produced a corrupt pack",
        stats.missing_objects
    );

    Ok(Some(pack))
}

#[cfg(test)]
mod diff_tests {
    use super::*;
    use jacquard_common::types::did::Did;
    use knotmirror_git::layout::Layout;
    use std::path::Path;
    use std::process::Command;

    const BASE_DID: &str = "did:plc:upstream";
    const HEAD_DID: &str = "did:plc:fork";

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?} failed");
    }

    fn rev_parse(dir: &Path, rev: &str) -> String {
        let out = Command::new("git")
            .args(["rev-parse", rev])
            .current_dir(dir)
            .output()
            .expect("rev-parse");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// The real fork shape: the base tip lives only in the upstream mirror and the head tip only
    /// in the fork's, with a shared ancestor. Returns `(repo_base, base_commit, head_commit)`.
    fn fork_fixture() -> (tempfile::TempDir, String, String) {
        let root = tempfile::tempdir().unwrap();
        let repo_base = root.path().join("repos");
        std::fs::create_dir_all(&repo_base).unwrap();

        let upstream = root.path().join("upstream");
        std::fs::create_dir_all(&upstream).unwrap();
        git(&upstream, &["init", "-q", "-b", "main"]);
        std::fs::write(upstream.join("a.txt"), "line1\nline2\nline3\n").unwrap();
        std::fs::write(upstream.join("b.txt"), "keep\n").unwrap();
        git(&upstream, &["add", "."]);
        git(&upstream, &["commit", "-q", "-m", "shared ancestor"]);

        // Fork before upstream moves on, so neither tip is reachable from the other.
        let fork = root.path().join("fork");
        git(
            root.path(),
            &[
                "clone",
                "-q",
                upstream.to_str().unwrap(),
                fork.to_str().unwrap(),
            ],
        );

        std::fs::write(upstream.join("upstream.txt"), "theirs\n").unwrap();
        git(&upstream, &["add", "."]);
        git(&upstream, &["commit", "-q", "-m", "upstream only"]);
        let base_commit = rev_parse(&upstream, "HEAD");

        std::fs::write(fork.join("a.txt"), "line1\nCHANGED\nline3\n").unwrap();
        git(&fork, &["mv", "b.txt", "c.txt"]);
        git(&fork, &["add", "-A"]);
        git(&fork, &["commit", "-q", "-m", "fork only"]);
        let head_commit = rev_parse(&fork, "HEAD");

        for (did, src) in [(BASE_DID, &upstream), (HEAD_DID, &fork)] {
            git(
                root.path(),
                &[
                    "clone",
                    "-q",
                    "--bare",
                    src.to_str().unwrap(),
                    repo_base.join(did).to_str().unwrap(),
                ],
            );
        }

        (root, base_commit, head_commit)
    }

    fn diff_fixture(
        root: &Path,
        base_commit: &str,
        head_commit: &str,
    ) -> Result<Vec<sh_tangled::git::FileDiff>, XrpcError> {
        diff_fixture_within(root, base_commit, head_commit, DiffLimits::starting_now())
    }

    fn diff_fixture_within(
        root: &Path,
        base_commit: &str,
        head_commit: &str,
        limits: DiffLimits,
    ) -> Result<Vec<sh_tangled::git::FileDiff>, XrpcError> {
        let repo_base = root.join("repos");
        let scratch = Layout::new(repo_base)
            .open_scratch(&[&Did::raw(HEAD_DID.into()), &Did::raw(BASE_DID.into())])?;
        let base = find_diff_base(&scratch, base_commit)?;
        let head = find_commit(&scratch, head_commit)?;
        get_diff_inner(&scratch, base, head, limits)
    }

    fn scratch(root: &Path, dids: &[&str]) -> knotmirror_git::scratch::TempRepository {
        let dids: Vec<Did> = dids.iter().map(|did| Did::raw((*did).into())).collect();
        Layout::new(root.join("repos"))
            .open_scratch(&dids.iter().collect::<Vec<_>>())
            .unwrap()
    }

    fn list(repo: &gix::Repository, range: &str) -> Result<Vec<list_commits::Commit>, XrpcError> {
        list_commits_inner(
            repo,
            &diff::StatCache::default(),
            list_commits::ListCommits {
                repos: vec![Did::raw(HEAD_DID.into()), Did::raw(BASE_DID.into())],
                ranges: Some(vec![range.into()]),
                include_stats: None,
                limit: None,
                skip: None,
            },
            None,
        )
    }

    #[test]
    fn a_cross_repo_range_lists_only_the_fork_commits() {
        let (root, base, head) = fork_fixture();
        let repo = scratch(root.path(), &[HEAD_DID, BASE_DID]);

        let commits = list(&repo, &format!("{base}..{head}")).unwrap();

        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].oid, head);
    }

    #[test]
    fn a_range_needs_both_commits_in_the_given_repos() {
        let (root, base, head) = fork_fixture();
        let repo = scratch(root.path(), &[HEAD_DID]);

        assert!(matches!(
            list(&repo, &format!("{base}..{head}")),
            Err(XrpcError::RevisionNotFound { .. })
        ));
    }

    #[test]
    fn ref_names_are_not_resolved() {
        let (root, _base, _head) = fork_fixture();
        let repo = scratch(root.path(), &[HEAD_DID, BASE_DID]);

        assert!(matches!(
            list(&repo, "main..main"),
            Err(XrpcError::InvalidRequest(_))
        ));
    }

    #[test]
    fn a_cross_repo_merge_base_is_the_shared_ancestor() {
        let (root, base, head) = fork_fixture();
        let repo = scratch(root.path(), &[HEAD_DID, BASE_DID]);
        let shared = rev_parse(&root.path().join("upstream"), "HEAD~1");

        let commit = crate::routes::reads::merge_base_inner(&repo, &base, &head).unwrap();

        assert_eq!(commit, shared);
    }

    fn empty_tree() -> String {
        gix::ObjectId::empty_tree(gix::hash::Kind::Sha1).to_string()
    }

    fn paths(diffs: &[sh_tangled::git::FileDiff]) -> Vec<String> {
        let mut paths: Vec<String> = diffs.iter().map(|d| d.rhs_src.path.to_string()).collect();
        paths.sort();
        paths
    }

    #[test]
    fn a_root_commit_diffs_against_the_empty_tree() {
        let (root, _base, _head) = fork_fixture();
        let root_commit = rev_parse(&root.path().join("upstream"), "HEAD~1");

        let diffs = diff_fixture(root.path(), &empty_tree(), &root_commit).unwrap();

        assert_eq!(paths(&diffs), ["a.txt", "b.txt"]);
        let null = gix::ObjectId::null(gix::hash::Kind::Sha1).to_string();
        for diff in &diffs {
            assert_eq!(diff.lhs_src.oid.to_string(), null);
        }

        let a = diffs.iter().find(|d| d.rhs_src.path == "a.txt").unwrap();
        assert_eq!(a.hunks.len(), 1);
        assert!(a.hunks[0].novel_lhs.is_empty());
        assert_eq!(a.hunks[0].novel_rhs, [0, 1, 2]);
    }

    #[test]
    fn the_empty_tree_base_skips_the_merge_base_and_reports_the_whole_head() {
        let (root, base, _head) = fork_fixture();

        let diffs = diff_fixture(root.path(), &empty_tree(), &base).unwrap();

        assert_eq!(paths(&diffs), ["a.txt", "b.txt", "upstream.txt"]);
    }

    #[test]
    fn a_cross_repo_diff_reports_only_what_the_head_side_changed() {
        let (root, base, head) = fork_fixture();
        let diffs = diff_fixture(root.path(), &base, &head).unwrap();

        let mut paths: Vec<String> = diffs
            .iter()
            .flat_map(|d| [d.lhs_src.path.to_string(), d.rhs_src.path.to_string()])
            .collect();
        paths.sort();
        paths.dedup();
        // `upstream.txt` is on the base side only: three-dot semantics exclude it.
        assert_eq!(paths, ["a.txt", "b.txt", "c.txt"]);

        let a = diffs
            .iter()
            .find(|d| d.rhs_src.path == "a.txt")
            .expect("a.txt is in the diff");
        // Only line 2 (0-based: 1) changed.
        assert_eq!(a.hunks.len(), 1);
        assert_eq!(a.hunks[0].novel_lhs, [1]);
        assert_eq!(a.hunks[0].novel_rhs, [1]);
        assert_eq!(a.hunks[0].lines, {
            vec![sh_tangled::git::LinePair {
                lhs: Some(1),
                rhs: Some(1),
                extra_data: Default::default(),
            }]
        });
        // "line2\n" -> "CHANGED\n" is two bytes longer.
        assert_eq!(
            a.has_byte_changes,
            Some(sh_tangled::git::ByteChanges {
                lhs: 18,
                rhs: 20,
                extra_data: Default::default(),
            })
        );
    }

    #[test]
    fn a_diff_with_more_files_than_the_limit_is_refused() {
        let (root, base, _head) = fork_fixture();
        let within = |files| DiffLimits {
            files,
            ..DiffLimits::starting_now()
        };

        assert!(matches!(
            diff_fixture_within(root.path(), &empty_tree(), &base, within(2)),
            Err(XrpcError::DiffTooLarge { limit: 2 })
        ));
        assert_eq!(
            diff_fixture_within(root.path(), &empty_tree(), &base, within(3))
                .unwrap()
                .len(),
            3
        );
    }

    #[test]
    fn a_diff_still_running_at_its_deadline_is_refused() {
        let (root, base, _head) = fork_fixture();
        let late = DiffLimits {
            deadline: Instant::now() - Duration::from_secs(1),
            ..DiffLimits::starting_now()
        };

        assert!(matches!(
            diff_fixture_within(root.path(), &empty_tree(), &base, late),
            Err(XrpcError::DiffTimeout)
        ));
    }

    #[test]
    fn a_malformed_sha_is_a_client_error_and_an_absent_one_is_a_miss() {
        let (root, base, head) = fork_fixture();

        assert!(matches!(
            diff_fixture(root.path(), &base, "not-a-sha"),
            Err(XrpcError::InvalidRequest(_))
        ));
        assert!(matches!(
            diff_fixture(root.path(), &base, &"0".repeat(head.len())),
            Err(XrpcError::RevisionNotFound { .. })
        ));
    }
}

#[cfg(test)]
mod stat_tests {
    use super::*;
    use std::io::Write as _;
    use std::path::Path;
    use std::process::{Command, Stdio};

    fn git(dir: &Path, args: &[&str]) -> String {
        git_stdin(dir, args, b"")
    }

    fn git_stdin(dir: &Path, args: &[&str], stdin: &[u8]) -> String {
        let mut child = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?} failed");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn fixture() -> (tempfile::TempDir, gix::Repository) {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("a.txt"), "line1\nline2\nline3\n").unwrap();
        std::fs::write(work.join("b.txt"), "keep\n").unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", "root"]);
        std::fs::write(work.join("a.txt"), "line1\nCHANGED\nline3\n").unwrap();
        git(&work, &["commit", "-q", "-am", "edit"]);
        git(&work, &["mv", "b.txt", "c.txt"]);
        std::fs::write(work.join("c.txt"), "keep\nmore\n").unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-q", "-m", "rename"]);
        let repo = gix::open(&work).unwrap();
        (root, repo)
    }

    fn list(
        repo: &gix::Repository,
        stats: &diff::StatCache,
        range: &str,
        include_stats: bool,
    ) -> Vec<list_commits::Commit> {
        list_commits_inner(
            repo,
            stats,
            list_commits::ListCommits {
                repos: vec![Did::raw("did:plc:log".into())],
                ranges: Some(resolve_ref_ranges(repo, &[range.into()]).unwrap()),
                include_stats: Some(include_stats),
                limit: None,
                skip: None,
            },
            None,
        )
        .unwrap()
    }

    fn far() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    fn subjects(commits: Vec<list_commits::Commit>) -> Vec<String> {
        commits
            .into_iter()
            .map(|commit| commit.message.lines().next().unwrap().to_owned())
            .collect()
    }

    fn path_log(
        repo: &gix::Repository,
        log: &PathLog,
        skip: i64,
        limit: i64,
    ) -> Vec<list_commits::Commit> {
        list_commits_inner(
            repo,
            &diff::StatCache::default(),
            list_commits::ListCommits {
                repos: vec![Did::raw("did:plc:log".into())],
                ranges: Some(resolve_ref_ranges(repo, &["HEAD".into()]).unwrap()),
                include_stats: None,
                limit: Some(limit),
                skip: Some(skip),
            },
            Some(log),
        )
        .unwrap()
    }

    fn list_path(repo: &gix::Repository, path: &str, skip: i64) -> Vec<String> {
        subjects(path_log(repo, &PathLog::new(repo, path, far()), skip, 50))
    }

    fn counts(commits: &[list_commits::Commit]) -> Vec<Option<(i64, i64, i64)>> {
        commits
            .iter()
            .map(|commit| {
                commit
                    .stat
                    .as_ref()
                    .map(|s| (s.insertions, s.deletions, s.files_changed))
            })
            .collect()
    }

    #[test]
    fn ref_ranges_resolve_to_commit_ids() {
        let (_root, repo) = fixture();
        let head = repo.head_id().unwrap().detach();
        let parent = repo.rev_parse_single("HEAD~1").unwrap().detach();

        assert_eq!(
            resolve_ref_ranges(&repo, &["main".into(), "HEAD~1..main".into()]).unwrap(),
            [head.to_smolstr(), format!("{parent}..{head}").into()]
        );
        assert!(matches!(
            resolve_ref_ranges(&repo, &["nope".into()]),
            Err(XrpcError::RefNotFound { .. })
        ));
    }

    #[test]
    fn a_path_log_lists_the_commits_that_changed_the_file() {
        let (_root, repo) = fixture();
        assert_eq!(list_path(&repo, "a.txt", 0), ["edit", "root"]);
        assert_eq!(list_path(&repo, "c.txt", 0), ["rename"]);
    }

    #[test]
    fn a_path_log_counts_a_removed_file_and_skips_matches() {
        let (_root, repo) = fixture();
        assert_eq!(list_path(&repo, "b.txt", 0), ["rename", "root"]);
        assert_eq!(list_path(&repo, "b.txt", 1), ["root"]);
        assert!(list_path(&repo, "nope.txt", 0).is_empty());
    }

    #[test]
    fn a_path_log_stops_scanning_once_it_has_its_limit() {
        let (_root, repo) = fixture();
        let log = PathLog::new(&repo, "a.txt", far());

        assert_eq!(subjects(path_log(&repo, &log, 0, 1)), ["edit"]);
        assert_eq!(log.scanned.get(), 2);
    }

    #[test]
    fn a_path_log_past_its_deadline_returns_what_it_has() {
        let (_root, repo) = fixture();
        let log = PathLog::new(&repo, "a.txt", Instant::now() - Duration::from_secs(1));

        assert!(path_log(&repo, &log, 0, 50).is_empty());
        assert_eq!(log.scanned.get(), 0);
    }

    #[test]
    fn a_changed_path_filter_does_not_change_a_path_log() {
        let (root, repo) = fixture();
        let paths = ["a.txt", "b.txt", "c.txt", "nope.txt"];
        let without: Vec<_> = paths.map(|path| list_path(&repo, path, 0)).into();

        git(
            &root.path().join("work"),
            &[
                "-c",
                "commitGraph.changedPathsVersion=2",
                "commit-graph",
                "write",
                "--reachable",
                "--changed-paths",
            ],
        );
        let repo = gix::open(root.path().join("work")).unwrap();
        assert!(
            repo.commit_graph()
                .unwrap()
                .bloom_filter_settings()
                .is_some()
        );

        let with: Vec<_> = paths.map(|path| list_path(&repo, path, 0)).into();
        assert_eq!(with, without);
        assert_eq!(with[0], ["edit", "root"]);
    }

    #[test]
    fn stats_are_absent_unless_asked_for() {
        let (_root, repo) = fixture();
        let stats = diff::StatCache::default();
        assert_eq!(
            counts(&list(&repo, &stats, "HEAD", false)),
            [None, None, None]
        );
    }

    #[test]
    fn each_commit_is_measured_against_its_first_parent() {
        let (_root, repo) = fixture();
        let stats = diff::StatCache::default();
        assert_eq!(
            counts(&list(&repo, &stats, "HEAD", true)),
            [Some((1, 0, 1)), Some((1, 1, 1)), Some((4, 0, 2))]
        );
    }

    #[test]
    fn a_measured_commit_is_served_from_the_cache() {
        let (_root, repo) = fixture();
        let stats = diff::StatCache::default();
        let head = repo.head_commit().unwrap();
        stats.commits.insert(
            head.id,
            diff::Stat {
                insertions: 7,
                deletions: 7,
                files_changed: 7,
            },
        );
        assert_eq!(
            counts(&list(&repo, &stats, "HEAD", true))[0],
            Some((7, 7, 7))
        );
    }
}

#[cfg(test)]
mod merge_commit_tests {
    use super::*;
    use crate::KnotPolicy;
    use jacquard_common::types::did::Did;
    use std::io::Write as _;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use knotmirror_git::layout::Layout;

    const TARGET_DID: &str = "did:plc:upstream";
    const SOURCE_DID: &str = "did:plc:fork";
    const CHANGE_ID: &str = "zzzzkzkzkzkzkzkzkzkzkzkzkzkz";

    fn committer() -> gix::actor::Signature {
        gix::actor::Signature {
            name: COMMITTER_NAME.into(),
            email: COMMITTER_EMAIL.into(),
            time: gix::date::Time::new(chrono::Utc::now().timestamp(), 0),
        }
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// `git hash-object` and friends need the object on stdin.
    fn git_stdin(dir: &Path, args: &[&str], stdin: &[u8]) -> String {
        let mut child = Command::new("git")
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn git");
        child.stdin.take().unwrap().write_all(stdin).unwrap();
        let out = child.wait_with_output().expect("run git");
        assert!(out.status.success(), "git {args:?} failed");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// Loose objects under a bare repo's `objects` dir, ignoring `info` and `pack`.
    fn count_loose_objects(objects: &Path) -> usize {
        let mut n = 0;
        for shard in std::fs::read_dir(objects).unwrap() {
            let shard = shard.unwrap();
            let name = shard.file_name();
            if name == "info" || name == "pack" || !shard.file_type().unwrap().is_dir() {
                continue;
            }
            n += std::fs::read_dir(shard.path()).unwrap().count();
        }
        n
    }

    struct Fixture {
        root: tempfile::TempDir,
        layout: Layout,
        /// The target branch tip, living only in the target mirror.
        onto: gix::ObjectId,
        /// The source tip, living only in the source mirror.
        source: gix::ObjectId,
        /// The tree real `git rebase` produces for the same replay.
        expected_tree: gix::ObjectId,
    }

    impl Fixture {
        fn objects(&self, did: &str) -> PathBuf {
            self.layout.repo_path(&Did::raw(did.into())).join("objects")
        }
    }

    /// Two mirrors sharing a base commit, the real knotmirror shape: the target tip is only in the
    /// target's mirror and the source tip only in the source's. The source's first commit carries a
    /// hand-written `change-id`, which `git commit` cannot produce. A non-empty `attributes` is
    /// the shared ancestor's `.gitattributes`.
    fn two_mirrors(attributes: &str, target_a: &str, source_a: &str) -> Fixture {
        let root = tempfile::tempdir().unwrap();
        let repo_base = root.path().join("repos");
        std::fs::create_dir_all(&repo_base).unwrap();

        let target = root.path().join("target");
        std::fs::create_dir_all(&target).unwrap();
        git(&target, &["init", "-q", "-b", "main"]);
        std::fs::write(target.join("a.txt"), "line1\nline2\nline3\n").unwrap();
        if !attributes.is_empty() {
            std::fs::write(target.join(".gitattributes"), attributes).unwrap();
        }
        git(&target, &["add", "."]);
        git(&target, &["commit", "-q", "-m", "shared ancestor"]);

        // Fork before the target moves on, so neither tip is reachable from the other.
        let source = root.path().join("source");
        git(
            root.path(),
            &[
                "clone",
                "-q",
                target.to_str().unwrap(),
                source.to_str().unwrap(),
            ],
        );

        std::fs::write(target.join("a.txt"), target_a).unwrap();
        git(&target, &["add", "-A"]);
        git(&target, &["commit", "-q", "-m", "target moves on"]);

        std::fs::write(source.join("a.txt"), source_a).unwrap();
        git(&source, &["add", "-A"]);
        let tree = git(&source, &["write-tree"]);
        let parent = git(&source, &["rev-parse", "HEAD"]);
        let raw = format!(
            "tree {tree}\nparent {parent}\n\
             author A <a@example.com> 1700000060 +0000\n\
             committer C <c@example.com> 1700000060 +0000\n\
             change-id {CHANGE_ID}\n\n\
             source edit with a change-id\n"
        );
        let id = git_stdin(
            &source,
            &["hash-object", "-t", "commit", "-w", "--stdin"],
            raw.as_bytes(),
        );
        git(&source, &["update-ref", "refs/heads/main", &id]);
        git(&source, &["reset", "-q", "--hard", "main"]);
        std::fs::write(source.join("source.txt"), "mine\n").unwrap();
        git(&source, &["add", "-A"]);
        git(&source, &["commit", "-q", "-m", "plain follow-up"]);

        let onto = git(&target, &["rev-parse", "HEAD"]);
        let source_tip = git(&source, &["rev-parse", "HEAD"]);

        for (did, src) in [(TARGET_DID, &target), (SOURCE_DID, &source)] {
            git(
                root.path(),
                &[
                    "clone",
                    "-q",
                    "--bare",
                    src.to_str().unwrap(),
                    repo_base.join(did).to_str().unwrap(),
                ],
            );
        }

        // The baseline: what real `git rebase` makes of the same replay. Run after the mirrors are
        // cloned, so it can't influence what they hold.
        git(&source, &["remote", "add", "up", target.to_str().unwrap()]);
        git(&source, &["fetch", "-q", "up"]);
        let rebase = Command::new("git")
            .args(["rebase", "-q", &onto])
            .current_dir(&source)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .expect("run git rebase");
        let expected_tree = if rebase.status.success() {
            git(&source, &["rev-parse", "HEAD^{tree}"])
        } else {
            // A conflicting fixture has no baseline tree; the test asserting the conflict ignores it.
            onto.clone()
        };

        Fixture {
            layout: Layout::new(repo_base),
            onto: gix::ObjectId::from_hex(onto.as_bytes()).unwrap(),
            source: gix::ObjectId::from_hex(source_tip.as_bytes()).unwrap(),
            expected_tree: gix::ObjectId::from_hex(expected_tree.as_bytes()).unwrap(),
            root,
        }
    }

    fn scratch(fixture: &Fixture) -> knotmirror_git::scratch::TempRepository {
        fixture
            .layout
            .open_scratch(&[&Did::raw(TARGET_DID.into()), &Did::raw(SOURCE_DID.into())])
            .unwrap()
    }

    #[test]
    fn a_cross_mirror_rebase_matches_git_and_keeps_the_change_id() {
        // The target edits the last line, the source the first: a clean three-way merge.
        let fixture = two_mirrors("", "line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let before: Vec<usize> = [TARGET_DID, SOURCE_DID]
            .iter()
            .map(|did| count_loose_objects(&fixture.objects(did)))
            .collect();

        let repo = scratch(&fixture);
        let tip = repo
            .rebase(fixture.source, fixture.onto, committer())
            .expect("a clean rebase");
        assert_eq!(
            repo.find_commit(tip).unwrap().tree_id().unwrap().detach(),
            fixture.expected_tree,
            "tree differs from what `git rebase` produces"
        );

        // The `change-id` rides along on the rewritten commit, which `git rebase` itself drops.
        let replayed = repo.find_commit(tip).unwrap();
        let first = replayed.decode().unwrap().parents().next().unwrap();
        let first = repo.find_commit(first).unwrap();
        let decoded = first.decode().unwrap();
        assert_eq!(
            decoded
                .extra_headers()
                .find("change-id")
                .map(|v| v.to_string())
                .as_deref(),
            Some(CHANGE_ID),
        );
        // Author preserved, committer replaced by ours.
        assert_eq!(decoded.author().unwrap().email, "a@example.com");
        assert_eq!(decoded.committer().unwrap().email, COMMITTER_EMAIL);

        // Nothing was written to either mirror: the replay lives in the scratch repo's memory.
        for (did, before) in [TARGET_DID, SOURCE_DID].iter().zip(before) {
            assert_eq!(
                count_loose_objects(&fixture.objects(did)),
                before,
                "{did} mirror was mutated"
            );
        }
        drop(fixture.root);
    }

    /// What a knot advertises for a target sitting at `onto`, plus a ref the mirror has never seen
    /// — a branch pushed to the knot after the mirror last fetched.
    fn advertisement(onto: gix::ObjectId) -> gix_receive_pack::ReceivePackAdvertisement {
        let (capabilities, _) = gix_transport::client::Capabilities::from_bytes(
            b"\0report-status delete-refs atomic ofs-delta side-band-64k",
        )
        .unwrap();
        gix_receive_pack::ReceivePackAdvertisement {
            server_protocol_version: gix_transport::Protocol::V1,
            capabilities,
            remote_refs: [
                (
                    gix::refs::FullName::try_from("refs/heads/main").unwrap(),
                    onto,
                ),
                (
                    gix::refs::FullName::try_from("refs/heads/elsewhere").unwrap(),
                    gix::ObjectId::from_hex(b"1111111111111111111111111111111111111111").unwrap(),
                ),
            ]
            .into_iter()
            .collect(),
            advertised_haves: Vec::new(),
        }
    }

    #[test]
    fn the_pack_carries_everything_the_knot_is_missing() {
        let fixture = two_mirrors("", "line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let repo = scratch(&fixture);
        let merged = repo
            .rebase(fixture.source, fixture.onto, committer())
            .expect("a clean rebase");

        let pack = build_pack(
            &repo,
            &advertisement(fixture.onto),
            merged,
            vec![fixture.onto],
        )
        .expect("the pack is built despite an advertised ref the mirror lacks")
        .expect("a rebase writes new commits, so there is a pack");

        // A stand-in for the knot: it holds exactly what the target mirror holds, which is what its
        // advertisement said. Anything the merged tip needs beyond that has to be in the pack.
        let knot = fixture.root.path().join("knot");
        git(
            fixture.root.path(),
            &[
                "clone",
                "-q",
                "--bare",
                fixture
                    .layout
                    .repo_path(&Did::raw(TARGET_DID.into()))
                    .to_str()
                    .unwrap(),
                knot.to_str().unwrap(),
            ],
        );
        git_stdin(&knot, &["unpack-objects", "-q"], &pack);
        git(
            &knot,
            &["update-ref", "refs/heads/main", &merged.to_string()],
        );
        // Walks every object the branch reaches and fails on one that is not there.
        git(&knot, &["fsck", "--connectivity-only", "--no-dangling"]);
        assert_eq!(
            git(&knot, &["rev-parse", "main^{tree}"]),
            fixture.expected_tree.to_string(),
            "the knot ends up with the tree `git rebase` produces"
        );
        drop(fixture.root);
    }

    #[test]
    fn a_tip_the_knot_already_has_needs_no_pack() {
        // What a fast-forward within one repository will look like: the update names a commit the
        // knot advertised, so the walk comes up empty and there is nothing to send.
        let fixture = two_mirrors("", "line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let repo = scratch(&fixture);
        let pack = build_pack(
            &repo,
            &advertisement(fixture.onto),
            fixture.onto,
            vec![fixture.onto],
        )
        .expect("the walk runs");
        assert!(pack.is_none(), "no objects, so no pack");
        drop(fixture.root);
    }

    #[test]
    fn merging_what_the_knot_has_sends_only_the_merge() {
        let fixture = two_mirrors("", "line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let repo = scratch(&fixture);
        let rebased = repo
            .rebase(fixture.source, fixture.onto, committer())
            .expect("a clean rebase");
        let tree = repo.find_commit(rebased).unwrap().tree_id().unwrap();
        let sig = committer();
        let (mut committed, mut authored) = (
            gix::date::parse::TimeBuf::default(),
            gix::date::parse::TimeBuf::default(),
        );
        let merge = repo
            .new_commit_as(
                sig.to_ref(&mut committed),
                sig.to_ref(&mut authored),
                "merge",
                tree,
                [fixture.onto, fixture.source],
            )
            .unwrap()
            .id;

        let pack = build_pack(
            &repo,
            &advertisement(fixture.onto),
            merge,
            vec![fixture.onto, fixture.source],
        )
        .unwrap()
        .unwrap();
        // The merge commit, its root tree and the merged `a.txt`; `source.txt` is in a parent.
        let entries = u32::from_be_bytes(pack[8..12].try_into().unwrap());
        assert_eq!(entries, 3);
        drop(fixture.root);
    }

    #[test]
    fn a_knot_endpoint_becomes_a_base_url_and_only_a_public_https_one() {
        let deployed = KnotPolicy {
            allow_private: false,
            require_https: true,
        };
        let base = |endpoint| {
            deployed
                .safe_knot_host(endpoint)
                .map(|host| host.url().to_string())
        };
        assert_eq!(
            base("https://knot.example/repo/abc").ok().as_deref(),
            Some("https://knot.example/"),
            "the tagged repo path is not part of the knot's base"
        );
        assert_eq!(base("http://knot.example"), Err("is not https"));
        assert_eq!(
            base("https://127.0.0.1/repo/abc"),
            Err("is a private address")
        );
        assert_eq!(
            base("https://localhost/repo/abc"),
            Err("is a private address")
        );
        assert_eq!(base("not a url"), Err("is not a usable base URL"));

        // The local-development hatch: the same endpoints, minus both guards.
        let dev = KnotPolicy {
            allow_private: true,
            require_https: false,
        };
        let base = |endpoint| {
            dev.safe_knot_host(endpoint)
                .map(|host| host.url().to_string())
        };
        assert_eq!(
            base("http://127.0.0.1:5555/repo/abc").ok().as_deref(),
            Some("http://127.0.0.1:5555/")
        );
        assert_eq!(
            base("http://localhost:5555").ok().as_deref(),
            Some("http://localhost:5555/")
        );
        // Not a hatch for nonsense: parsing still has to succeed.
        assert_eq!(base("not a url"), Err("is not a usable base URL"));
    }

    /// The audience a push token has to name to be forwarded to this knot. The handler compares
    /// `claims.aud.audience()` against exactly this string, so a token minted for one knot cannot
    /// be spent at another.
    #[test]
    fn a_knot_is_addressed_by_the_did_web_of_its_authority() {
        let dev = KnotPolicy {
            allow_private: true,
            require_https: false,
        };
        let did = |endpoint| knot_service_did(&dev.safe_knot_host(endpoint).unwrap());

        assert_eq!(did("https://knot.example/repo/abc"), "did:web:knot.example");
        // The port separator is percent-encoded, or it would read as a `did:web` path segment.
        assert_eq!(did("http://localhost:5555"), "did:web:localhost%3A5555");
        // A default port is not part of the authority the appview mints from either.
        assert_eq!(did("https://knot.example:443"), "did:web:knot.example");
    }

    #[test]
    fn a_conflicting_rebase_names_the_path_and_writes_no_commit() {
        // Both sides rewrite the same line.
        let fixture = two_mirrors("", "line1\nTARGET\nline3\n", "line1\nSOURCE\nline3\n");
        let repo = scratch(&fixture);
        let err = repo
            .rebase(fixture.source, fixture.onto, committer())
            .expect_err("a conflict");
        assert!(
            matches!(err, MergeError::Conflicts(ref paths) if *paths == ["a.txt"]),
            "{err:?}"
        );
        drop(fixture.root);
    }

    #[test]
    fn a_rebase_unions_a_path_the_target_marks_merge_union_like_git() {
        let fixture = two_mirrors(
            "a.txt merge=union\n",
            "line1\nTARGET\nline3\n",
            "line1\nSOURCE\nline3\n",
        );
        let repo = scratch(&fixture);
        let tip = repo
            .rebase(fixture.source, fixture.onto, committer())
            .expect("a clean rebase");
        assert_eq!(
            repo.find_commit(tip).unwrap().tree_id().unwrap().detach(),
            fixture.expected_tree,
            "tree differs from what `git rebase` produces"
        );
        drop(fixture.root);
    }

    #[test]
    fn a_merge_unions_a_path_the_target_marks_merge_union() {
        let fixture = two_mirrors(
            "a.txt merge=union\n",
            "line1\nTARGET\nline3\n",
            "line1\nSOURCE\nline3\n",
        );
        let repo = scratch(&fixture);
        let merged = repo
            .merge(
                fixture.source,
                fixture.onto,
                committer(),
                committer(),
                "merge\n".into(),
            )
            .expect("a clean merge");
        let tree = repo.find_commit(merged).unwrap().tree().unwrap();
        let a = tree.find_entry("a.txt").unwrap().object().unwrap();
        assert_eq!(a.data.as_bstr(), "line1\nTARGET\nSOURCE\nline3\n");
        drop(fixture.root);
    }
}

#[cfg(test)]
mod ssh_signature_tests {
    use super::*;
    use gix::hash::Kind;

    const TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

    fn key() -> ssh_key::PrivateKey {
        ssh_key::private::Ed25519Keypair::from_seed(&[7; 32]).into()
    }

    /// `git commit -S` with `gpg.format=ssh`: sign everything but the header, then splice the
    /// armored signature in after `committer` as a continued `header`
    fn signed_commit(payload: &str, signed_as: &str, namespace: &str, header: &str) -> String {
        let sig = ssh_key::SshSig::sign(
            &key(),
            namespace,
            ssh_key::HashAlg::Sha512,
            signed_as.as_bytes(),
        )
        .unwrap()
        .to_pem(ssh_key::LineEnding::LF)
        .unwrap();
        let header = format!("{header} {}\n", sig.trim_end().replace('\n', "\n "));
        let (head, message) = payload.split_once("\n\n").unwrap();
        format!("{head}\n{header}\n{message}")
    }

    fn payload(message: &str) -> String {
        format!(
            "tree {TREE}\nauthor a <a@a> 1700000000 +0000\ncommitter a <a@a> 1700000000 +0000\n\n{message}\n"
        )
    }

    #[test]
    fn verifies_against_the_embedded_key() {
        let unsigned = payload("signed");
        for (kind, header) in [(Kind::Sha1, "gpgsig"), (Kind::Sha256, "gpgsig-sha256")] {
            let raw = signed_commit(&unsigned, &unsigned, "git", header);
            let got = ssh_signature_of(raw.as_bytes(), kind).unwrap();
            assert_eq!(
                serde_json::to_value(list_commits::CommitSignature::SshSignature(Box::new(
                    got.clone()
                )))
                .unwrap()["$type"],
                "org.tangled.temp.git.listCommits#sshSignature"
            );
            assert_eq!(
                got.fingerprint,
                key()
                    .public_key()
                    .fingerprint(ssh_key::HashAlg::Sha256)
                    .to_smolstr()
            );
        }
    }

    #[test]
    fn rejects_tampered_wrong_namespace_wrong_header_and_unsigned() {
        let unsigned = payload("signed");
        let check = |raw: String, kind| ssh_signature_of(raw.as_bytes(), kind);
        assert!(
            check(
                signed_commit(&payload("tampered"), &unsigned, "git", "gpgsig"),
                Kind::Sha1
            )
            .is_none()
        );
        assert!(
            check(
                signed_commit(&unsigned, &unsigned, "file", "gpgsig"),
                Kind::Sha1
            )
            .is_none()
        );
        // a sha256 commit is signed under its own header, `gpgsig` alone doesn't count
        assert!(
            check(
                signed_commit(&unsigned, &unsigned, "git", "gpgsig"),
                Kind::Sha256
            )
            .is_none()
        );
        assert!(check(unsigned, Kind::Sha1).is_none());
    }
}
