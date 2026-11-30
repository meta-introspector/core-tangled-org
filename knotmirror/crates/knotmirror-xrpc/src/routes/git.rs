use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use axum::extract::State;
use bobbin_knot_proxy::KnotHost;
use gix::ObjectId;
use gix::bstr::ByteSlice as _;
use gix::commitgraph::Graph;
use gix::commitgraph::bloom::BloomKey;
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_common::ToSmolStr;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::Datetime;
use knot_git::limits::{
    ComparisonBudgetExceeded, Deadline, DeadlineObjects, allocation_limited, deadline_exceeded,
};
use knotmirror_git::repo_ext::{CommitTemplate, MergeError, RepositoryExt as _};
use lexicons::org_tangled::temp::git::merge_commit::CommitContent;
use lexicons::org_tangled::temp::git::{
    delete_branch, list_commits, list_commits_by_ref, merge_commit, sync_fork,
};
use lexicons::sh_tangled::git::temp2::{get_blame, get_diff, get_interdiff, merge_check};
use lexicons::{org_tangled, sh_tangled};
use service_jwt::Token;
use tangled_axum::atproto::{AtprotoService as _, ExtractAnyServiceAuth};
use tokio::time::timeout;
use tracing::{info, warn};

use crate::canonical_path::CanonicalPath;
use crate::did_ext::DidDocumentExt as _;
use crate::gate::{CheckedCommit, CheckedRange, Reader, Revisions, Source};
use crate::history::{merge_base_before, range_walk};
use crate::routes::reads::validate_repos;
use crate::{
    AppState,
    blocking::{BlockingKey, BlockingOp, blocking},
    diff::{self, DiffLimits},
    error::XrpcError,
    last_commit,
};
use knotmirror_types::KnotRepoUrl as _;

const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 100;
const LIST_COMMITS_BUDGET: Duration = last_commit::BUDGET;

const AGENT: &str = concat!("knotmirror/", env!("CARGO_PKG_VERSION"));

const COMMITTER_NAME: &str = "Tangled";
const COMMITTER_EMAIL: &str = "noreply@tangled.sh";
pub(crate) const PUSH_NSID: &str = "org.tangled.git.receivePack";

const MAX_BLAME_OBJECT_BYTES: u64 = 1024 * 1024;
const MAX_BLAME_RUNS: usize = 50_000;
const BLAME_TIMEOUT: Duration = Duration::from_secs(5);

const DIFF_TIMEOUT: Duration = Duration::from_secs(10);

impl DiffLimits {
    fn starting_now() -> Self {
        Self {
            files: diff::MAX_DIFF_FILES,
            deadline: Deadline(Instant::now() + DIFF_TIMEOUT),
        }
    }
}

fn compare_error(error: anyhow::Error) -> XrpcError {
    if deadline_exceeded(error.as_ref()) {
        XrpcError::DiffTimeout
    } else if error.chain().any(|e| e.is::<ComparisonBudgetExceeded>()) {
        XrpcError::ComparisonTooLarge
    } else if let Some(limit) = error
        .chain()
        .find_map(|e| e.downcast_ref::<diff::ChangeLimitExceeded>())
    {
        XrpcError::DiffTooLarge { limit: limit.0 }
    } else {
        XrpcError::CompareError(error.to_string())
    }
}

fn collect_diffs(
    diffs: impl Iterator<Item = anyhow::Result<diff::Diff>>,
) -> Result<Vec<sh_tangled::git::FileDiff>, XrpcError> {
    diffs
        .map(|d| d.map(Into::into).map_err(compare_error))
        .collect()
}

fn commit_template(
    content: CommitContent,
    committer: gix::actor::Signature,
    source: ObjectId,
) -> CommitTemplate {
    let author = content.author.map_or_else(
        || committer.clone(),
        |author| {
            let when = author.when.as_ref();
            gix::actor::Signature {
                name: author.name.as_str().into(),
                email: author.email.as_str().into(),
                time: gix::date::Time::new(when.timestamp(), when.offset().local_minus_utc()),
            }
        },
    );
    let message = content.message.map_or_else(
        || format!("Merge commit '{source}'\n"),
        |message| {
            let mut message = message.to_string();
            if !message.ends_with('\n') {
                message.push('\n');
            }
            message
        },
    );
    CommitTemplate {
        author,
        committer,
        message: message.into(),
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

// ── blame ──────────────────────────────────────────────────────────────

fn map_blame_error(error: &(dyn std::error::Error + 'static)) -> XrpcError {
    if deadline_exceeded(error) {
        XrpcError::BlameTimeout
    } else if allocation_limited(error) {
        XrpcError::BlameTooLarge
    } else {
        XrpcError::Internal(error.to_string())
    }
}

fn get_blame_inner(
    repo: &gix::Repository,
    revision: CheckedCommit,
    path: &str,
    deadline: Instant,
) -> Result<get_blame::GetBlameOutput, XrpcError> {
    let commit_oid = revision.id();
    let commit = repo
        .find_commit(commit_oid)
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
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
    let cache = knot_git::commit_graph(repo).map_err(|e| XrpcError::Internal(e.to_string()))?;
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
        DeadlineObjects::new(repo, Deadline(deadline)),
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
            Deadline(deadline)
                .check()
                .map_err(|_| XrpcError::BlameTimeout)?;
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
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<get_blame::GetBlameRequest>,
) -> Result<XrpcResponse<get_blame::GetBlameRequest>, XrpcError> {
    if args.path.is_empty() {
        return Err(XrpcError::InvalidRequest(
            "missing path parameter".to_owned(),
        ));
    }
    let source = reader.source(&state, &[&args.repo]).await;
    let deadline = Instant::now() + BLAME_TIMEOUT;
    let job = BlockingOp::GetBlame.on(source.blocking_key(&args.repo));
    let task = blocking(&state.blocking, job, move || {
        let repo = source.open_capped(&args.repo, MAX_BLAME_OBJECT_BYTES)?;
        let revisions = source.revisions(&repo)?;
        get_blame_inner(
            &repo,
            revisions.rev(args.r#ref.as_ref())?,
            args.path.as_ref(),
            deadline,
        )
    });
    timeout(BLAME_TIMEOUT, task)
        .await
        .map_err(|_| XrpcError::BlameTimeout)??
        .map(XrpcResponse)
}

fn get_diff_inner(
    repo: &gix::Repository,
    base: Option<CheckedCommit>,
    head: CheckedCommit,
    limits: DiffLimits,
) -> Result<Vec<sh_tangled::git::FileDiff>, XrpcError> {
    let head = head.id();
    let old_commit = base
        .map(|base| {
            let base = base.id();
            merge_base_before(repo, base, head, limits.deadline.0)
                .map_err(|error| match error {
                    XrpcError::MergeBaseTimeout => XrpcError::DiffTimeout,
                    XrpcError::Internal(detail) => XrpcError::CompareError(detail),
                    _ => error,
                })?
                .ok_or_else(|| {
                    XrpcError::CompareError(format!(
                        "Could not find a merge-base between commits {base} and {head}"
                    ))
                })
        })
        .transpose()?;
    let trees = || -> anyhow::Result<_> {
        let old = match old_commit {
            Some(old) => diff::commit_tree(&repo.find_commit(old)?)?,
            None => repo.empty_tree(),
        };
        let new = diff::commit_tree(&repo.find_commit(head)?)?;
        Ok((old, new))
    };
    let (old, new) = trees().map_err(compare_error)?;
    let diffs = diff::diff(repo, &old, &new, false, limits).map_err(compare_error)?;
    collect_diffs(diffs)
}

#[axum::debug_handler]
pub(crate) async fn get_diff(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<get_diff::GetDiffRequest>,
) -> Result<XrpcResponse<get_diff::GetDiffRequest>, XrpcError> {
    let source = reader
        .source(&state, &[&args.head_repo, &args.base_repo])
        .await;
    let limits = DiffLimits::starting_now();
    let job = BlockingOp::GetDiff.on(source.blocking_key(&args.head_repo));
    let task = blocking(&state.blocking, job, move || {
        let scratch = source.open_repos(&[&args.head_repo, &args.base_repo])?;
        let revisions = source.revisions(&scratch)?;
        let base = revisions.diff_base(args.base_commit.as_ref())?;
        let head = revisions.sha(args.head_commit.as_ref())?;
        get_diff_inner(&scratch, base, head, limits)
    });
    timeout(DIFF_TIMEOUT, task)
        .await
        .map_err(|_| XrpcError::DiffTimeout)??
        .map(|diffs| {
            XrpcResponse(get_diff::GetDiffOutput {
                diffs,
                extra_data: Default::default(),
            })
        })
}

fn get_interdiff_inner(
    repo: &gix::Repository,
    (from_base, from_head): (CheckedCommit, CheckedCommit),
    (to_base, to_head): (CheckedCommit, CheckedCommit),
    limits: DiffLimits,
) -> Result<Vec<sh_tangled::git::FileDiff>, XrpcError> {
    let to_head = repo
        .find_commit(to_head.id())
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    let to_head_tree = diff::commit_tree(&to_head).map_err(compare_error)?;
    let rebased_tree =
        diff::prepare_interdiff(repo, (from_base.id(), from_head.id()), to_base.id(), limits)
            .map_err(compare_error)?;
    let diffs =
        diff::diff(repo, &rebased_tree, &to_head_tree, true, limits).map_err(compare_error)?;
    collect_diffs(diffs)
}

#[axum::debug_handler]
pub(crate) async fn get_interdiff(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<get_interdiff::GetInterdiffRequest>,
) -> Result<XrpcResponse<get_interdiff::GetInterdiffRequest>, XrpcError> {
    let from_base_id = ObjectId::from_hex(args.base_commit1.as_bytes())
        .map_err(|e| XrpcError::InvalidRequest(e.to_string()))?;
    let from_head_id = ObjectId::from_hex(args.base_commit2.as_bytes())
        .map_err(|e| XrpcError::InvalidRequest(e.to_string()))?;
    let to_base_id = ObjectId::from_hex(args.head_commit1.as_bytes())
        .map_err(|e| XrpcError::InvalidRequest(e.to_string()))?;
    let to_head_id = ObjectId::from_hex(args.head_commit2.as_bytes())
        .map_err(|e| XrpcError::InvalidRequest(e.to_string()))?;

    let source = reader
        .source(&state, &[&args.head_repo, &args.base_repo])
        .await;
    let limits = DiffLimits::starting_now();
    let job = BlockingOp::GetInterdiff.on(source.blocking_key(&args.head_repo));
    let task = blocking(&state.blocking, job, move || {
        let scratch = source.open_scratch(&[&args.head_repo, &args.base_repo])?;
        let revisions = source.revisions(&scratch)?;
        let check = |id| revisions.interdiff(id);
        get_interdiff_inner(
            &scratch,
            (check(from_base_id)?, check(from_head_id)?),
            (check(to_base_id)?, check(to_head_id)?),
            limits,
        )
    });
    timeout(DIFF_TIMEOUT, task)
        .await
        .map_err(|_| XrpcError::DiffTimeout)??
        .map(|diffs| {
            XrpcResponse(get_interdiff::GetInterdiffOutput {
                diffs,
                extra_data: Default::default(),
            })
        })
}

fn commit_log_walk<'repo>(
    repo: &'repo gix::Repository,
    ranges: Vec<CheckedRange>,
    deadline: Instant,
) -> Result<crate::history::CommitWalk<'repo>, XrpcError> {
    let mut tips = Vec::new();
    let mut hidden = Vec::new();
    for (from, to) in ranges {
        hidden.extend(from.map(CheckedCommit::id));
        tips.push(to.id());
    }

    range_walk(
        repo,
        &tips,
        &hidden,
        deadline,
        XrpcError::ListCommitsTimeout,
    )
}

struct PathLog {
    path: CanonicalPath,
    filter: Option<(Graph, BloomKey)>,
    #[cfg(test)]
    scanned: std::cell::Cell<usize>,
}

impl PathLog {
    fn new(repo: &gix::Repository, path: CanonicalPath) -> Self {
        let filter = crate::history::commit_graph(repo).and_then(|graph| {
            let settings = crate::history::bloom_settings(repo, &graph)?;
            let key = BloomKey::from_path(path.as_str().as_bytes().as_bstr(), settings);
            Some((graph, key))
        });
        Self {
            path,
            filter,
            #[cfg(test)]
            scanned: Default::default(),
        }
    }

    // a commit without a changed-path filter gets the full lookup
    fn ruled_out_by_filter(&self, id: ObjectId) -> bool {
        let Some((graph, key)) = &self.filter else {
            return false;
        };
        graph
            .commit_by_id(id)
            .and_then(crate::history::bloom_filter)
            .is_some_and(|filter| key.contains(filter) == Some(false))
    }

    fn excludes(&self, repo: &gix::Repository, id: ObjectId) -> anyhow::Result<bool> {
        #[cfg(test)]
        self.scanned.set(self.scanned.get() + 1);
        if self.ruled_out_by_filter(id) {
            return Ok(true);
        }
        let commit = repo.find_commit(id)?;
        let entry = |commit: &gix::Commit<'_>| -> anyhow::Result<_> {
            Ok(commit
                .tree()?
                .lookup_entry_by_path(self.path.as_str())?
                .map(|entry| entry.object_id()))
        };
        let parent = match commit.parent_ids().next() {
            Some(id) => entry(&repo.find_commit(id)?)?,
            None => None,
        };
        Ok(entry(&commit)? == parent)
    }
}

struct CommitPage {
    limit: usize,
    skip: i64,
    include_stats: bool,
}

impl CommitPage {
    fn new(
        limit: Option<i64>,
        skip: Option<i64>,
        include_stats: Option<bool>,
    ) -> Result<Self, XrpcError> {
        let limit = limit.unwrap_or(DEFAULT_LIMIT);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(XrpcError::InvalidRequest(format!(
                "limit must be between 1 and {MAX_LIMIT}"
            )));
        }
        let skip = skip.unwrap_or(0);
        if skip < 0 {
            return Err(XrpcError::InvalidRequest(
                "skip must not be negative".to_owned(),
            ));
        }
        Ok(Self {
            limit: limit as usize,
            skip,
            include_stats: include_stats.unwrap_or(false),
        })
    }
}

fn list_commits_inner(
    repo: &gix::Repository,
    stats: &diff::StatCache,
    ranges: Result<Vec<CheckedRange>, XrpcError>,
    page: CommitPage,
    path_log: Option<&PathLog>,
    deadline: Instant,
) -> Result<Vec<list_commits::Commit>, XrpcError> {
    let exhausted = |commits| {
        if path_log.is_some() {
            Ok(commits)
        } else {
            Err(XrpcError::ListCommitsTimeout)
        }
    };
    let mut walk = match ranges.and_then(|ranges| commit_log_walk(repo, ranges, deadline)) {
        Err(XrpcError::ListCommitsTimeout) => return exhausted(Vec::new()),
        result => result?,
    };
    let mut commits = Vec::with_capacity(page.limit);
    let mut remaining_skip = page.skip;
    let mut stat_resources = None;
    loop {
        let info = match walk.next() {
            Ok(Some(info)) => info,
            Ok(None) => return Ok(commits),
            Err(XrpcError::ListCommitsTimeout) => return exhausted(commits),
            Err(e) => return Err(e),
        };
        if let Some(path_log) = path_log
            && path_log
                .excludes(repo, info.id)
                .map_err(|e| XrpcError::Internal(e.to_string()))?
        {
            continue;
        }
        if remaining_skip > 0 {
            remaining_skip -= 1;
            continue;
        }

        let commit = info
            .object()
            .map_err(|e| XrpcError::Internal(e.to_string()))?;
        let mut row = list_commits::Commit::try_from(GixCommit(&commit))
            .map_err(|e| XrpcError::Internal(e.to_string()))?;
        if page.include_stats {
            let stat = stats.commit(repo, &commit, Deadline(deadline), &mut stat_resources);
            row.stat = stat
                .inspect_err(|_| warn!("commit stat failed"))
                .ok()
                .map(Into::into);
        }
        if Deadline(deadline).expired() {
            return exhausted(commits);
        }
        commits.push(row);
        if commits.len() == page.limit {
            return Ok(commits);
        }
    }
}

#[axum::debug_handler]
pub(crate) async fn list_commits(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<list_commits::ListCommitsRequest>,
) -> Result<XrpcResponse<list_commits::ListCommitsRequest>, XrpcError> {
    let page = CommitPage::new(args.limit, args.skip, args.include_stats)?;
    validate_repos(&args.repos)?;
    let source = reader
        .source(&state, &args.repos.iter().collect::<Vec<_>>())
        .await;
    let stats = state.stats.clone();
    let job = BlockingOp::ListCommits.on(args
        .repos
        .first()
        .map_or(BlockingKey::Unkeyed, |repo| source.blocking_key(repo)));
    blocking(&state.blocking, job, move || {
        let deadline = Instant::now() + LIST_COMMITS_BUDGET;
        let repos: Vec<_> = args.repos.iter().collect();
        let repo = source.open_repos(&repos)?;
        let revisions = source.revisions(&repo)?;
        let ranges = checked_ranges(
            args.ranges.as_deref().unwrap_or_default(),
            deadline,
            |range| revisions.range(range),
        );
        list_commits_inner(&repo, &stats, ranges, page, None, deadline)
    })
    .await?
    .map(|commits| {
        XrpcResponse(list_commits::ListCommitsOutput {
            commits,
            extra_data: Default::default(),
        })
    })
}

fn checked_ranges(
    ranges: &[SmolStr],
    deadline: Instant,
    resolve: impl Fn(&str) -> Result<CheckedRange, XrpcError>,
) -> Result<Vec<CheckedRange>, XrpcError> {
    ranges
        .iter()
        .map(|range| {
            Deadline(deadline)
                .check()
                .map_err(|_| XrpcError::ListCommitsTimeout)?;
            resolve(range)
        })
        .collect()
}

fn list_commits_by_ref_inner(
    revisions: &Revisions<'_>,
    stats: &diff::StatCache,
    ranges: &[SmolStr],
    page: CommitPage,
    path: Option<&str>,
    deadline: Instant,
) -> Result<Vec<list_commits::Commit>, XrpcError> {
    let repo = revisions.git();
    let ranges = match checked_ranges(ranges, deadline, |range| revisions.ref_range(range)) {
        Err(XrpcError::ListCommitsTimeout) if path.is_some() => return Ok(Vec::new()),
        result => result?,
    };
    let path_log = path
        .map(CanonicalPath::new)
        .transpose()?
        .map(|path| PathLog::new(repo, path));
    list_commits_inner(repo, stats, Ok(ranges), page, path_log.as_ref(), deadline)
}

#[axum::debug_handler]
pub(crate) async fn list_commits_by_ref(
    State(state): State<AppState>,
    reader: Reader,
    ExtractXrpc(args): ExtractXrpc<list_commits_by_ref::ListCommitsByRefRequest>,
) -> Result<XrpcResponse<list_commits_by_ref::ListCommitsByRefRequest>, XrpcError> {
    let page = CommitPage::new(args.limit, args.skip, args.include_stats)?;
    let source = reader.source(&state, &[&args.repo]).await;
    let stats = state.stats.clone();
    let job = BlockingOp::ListCommitsByRef.on(source.blocking_key(&args.repo));
    blocking(&state.blocking, job, move || {
        let deadline = Instant::now() + LIST_COMMITS_BUDGET;
        let repo = source.open(&args.repo)?;
        list_commits_by_ref_inner(
            &source.revisions(&repo)?,
            &stats,
            args.ranges.as_deref().unwrap_or_default(),
            page,
            args.path.as_deref(),
            deadline,
        )
    })
    .await?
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
    reader: Reader,
    ExtractXrpc(params): ExtractXrpc<merge_check::MergeCheckRequest>,
) -> Result<XrpcResponse<merge_check::MergeCheckRequest>, XrpcError> {
    let source = reader
        .source(&state, &[&params.target_repo, &params.source_repo])
        .await;
    let job = BlockingOp::MergeCheck.on(source.blocking_key(&params.target_repo));
    blocking(&state.blocking, job, move || {
        let scratch = source.open_scratch(&[&params.target_repo, &params.source_repo])?;
        let revisions = source.revisions(&scratch)?;
        let target = revisions.sha(params.target_commit.as_ref())?.id();
        let source = revisions.sha(params.source_commit.as_ref())?.id();
        crate::merge::merge_check(&scratch, target, source)
            .map(XrpcResponse)
            .map_err(|e| XrpcError::Internal(e.to_string()))
    })
    .await?
}

#[axum::debug_handler]
pub(crate) async fn merge_commit(
    State(state): State<AppState>,
    reader: Reader,
    ExtractAnyServiceAuth(auth): ExtractAnyServiceAuth,
    ExtractXrpc(input): ExtractXrpc<merge_commit::MergeCommitRequest>,
) -> Result<XrpcResponse<merge_commit::MergeCommitRequest>, XrpcError> {
    // 1. validate inputs
    let target_branch = head_ref(input.target.branch.as_str())?;

    let source = reader
        .source(&state, &[&input.target.repo, &input.source.repo])
        .await;
    let repos = (input.target.repo.clone(), input.source.repo.clone());
    let (target, tip) = (input.target.commit, input.source.commit);
    let key = source.blocking_key(&input.target.repo);
    let job = BlockingOp::MergeCommitPrepare.on(key.clone());
    let (scratch, source_commit_id, target_commit_id) = blocking(&state.blocking, job, move || {
        let scratch = source.open_scratch(&[&repos.0, &repos.1])?;
        let revisions = source.revisions(&scratch)?;
        let source = revisions.sha(tip.as_str())?.id();
        let target = revisions.sha(target.as_str())?.id();
        Ok::<_, XrpcError>((scratch, source, target))
    })
    .await??;

    // TODO(boltless): check knot reachability here

    let mut hidden = vec![target_commit_id];
    if input.source.repo == input.target.repo {
        hidden.push(source_commit_id);
    }

    let remote = push_remote(&state, &input.target.repo, &auth).await?;

    let token = auth.raw().to_owned();
    let http = state.http.clone();
    let signing_key = state.commit_signing_key.clone();
    let committer = gix::actor::Signature {
        name: COMMITTER_NAME.into(),
        email: COMMITTER_EMAIL.into(),
        time: gix::date::Time::new(chrono::Utc::now().timestamp(), 0),
    };
    // NOTE: gix's async traits doesn't implement `Send`, so we should basically do a blocking IO
    // while pushing. Not using `gix_transport::blocking_io` because that one is for one-shot and
    // loose connection between handshake & git-receive-pack calls.
    // TODO(boltless): implement `gix_transport::async_io_send` or something like that.
    let runtime = tokio::runtime::Handle::current();
    let job = BlockingOp::MergeCommitPush.on(key);
    let statuses = blocking(&state.blocking, job, move || {
        // 3. merge
        let merged = match input.style {
            merge_commit::MergeCommitStyle::MergeStyleRebase(_style) => {
                scratch.rebase(source_commit_id, target_commit_id, committer, signing_key.as_deref())
            }
            merge_commit::MergeCommitStyle::MergeStyleMerge(style) => scratch.merge(
                source_commit_id,
                target_commit_id,
                commit_template(style.commit, committer, source_commit_id),
                signing_key.as_deref(),
            ),
            merge_commit::MergeCommitStyle::MergeStyleSquash(style) => scratch.squash(
                source_commit_id,
                target_commit_id,
                commit_template(style.commit, committer, source_commit_id),
                signing_key.as_deref(),
            ),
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
        Ok::<_, XrpcError>(statuses)
    })
    .await??;

    if let Some(reason) = statuses.iter().find_map(|s| s.status.as_ref().err()) {
        return Err(XrpcError::PushRejected(reason.to_string()));
    }

    Ok(XrpcResponse(()))
}

#[axum::debug_handler]
pub(crate) async fn delete_branch(
    State(state): State<AppState>,
    reader: Reader,
    ExtractAnyServiceAuth(auth): ExtractAnyServiceAuth,
    ExtractXrpc(input): ExtractXrpc<delete_branch::DeleteBranchRequest>,
) -> Result<XrpcResponse<delete_branch::DeleteBranchRequest>, XrpcError> {
    let refname = head_ref(input.branch.as_str())?;

    let source = reader.source(&state, &[&input.repo]).await;
    let (did, branch) = (input.repo.clone(), input.branch.clone());
    let key = source.blocking_key(&did);
    let job = BlockingOp::DeleteBranchPrepare.on(key.clone());
    let (expected_old, refname) = blocking(&state.blocking, job, move || {
        let repo = source.open(&did)?;
        let reference = repo
            .try_find_reference(refname.as_ref().as_partial_name())
            .map_err(|e| XrpcError::Internal(e.to_string()))?
            .ok_or_else(|| XrpcError::RefNotFound {
                rev: branch.to_string(),
                detail: "the mirror holds no such branch".to_owned(),
            })?;
        // Not peeled: `expected_old` is the value the knot holds for the ref itself, and peeling an
        // annotated tag would name something the knot never wrote there.
        let expected_old = reference
            .target()
            .try_id()
            .ok_or_else(|| {
                XrpcError::InvalidRequest(format!(
                    "{:?} is a symbolic ref, not a branch",
                    branch.as_str()
                ))
            })?
            .to_owned();
        Ok::<_, XrpcError>((expected_old, refname))
    })
    .await??;

    let remote = push_remote(&state, &input.repo, &auth).await?;
    let token = auth.raw().to_owned();
    let http = state.http.clone();
    // NOTE: see note from `merge_commit()`.
    // TODO(boltless): implement `gix_transport::async_io_send` or something like that.
    let runtime = tokio::runtime::Handle::current();
    let job = BlockingOp::DeleteBranchPush.on(key);
    let statuses = blocking(&state.blocking, job, move || {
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
    .await??;

    if let Some(reason) = statuses.iter().find_map(|s| s.status.as_ref().err()) {
        return Err(XrpcError::PushRejected(reason.to_string()));
    }

    Ok(XrpcResponse(()))
}

#[axum::debug_handler]
pub(crate) async fn sync_fork(
    State(state): State<AppState>,
    ExtractAnyServiceAuth(auth): ExtractAnyServiceAuth,
    ExtractXrpc(input): ExtractXrpc<sync_fork::SyncForkRequest>,
) -> Result<XrpcResponse<sync_fork::SyncForkRequest>, XrpcError> {
    let refname = head_ref(input.branch.as_str())?;

    let source = Source::Public(state.layout.clone());
    let key = source.blocking_key(&input.repo);
    let (did, source_did, branch) = (
        input.repo.clone(),
        input.source.clone(),
        input.branch.clone(),
    );
    let job = BlockingOp::SyncForkPrepare.on(key.clone());
    let (tip, scratch, refname) = blocking(&state.blocking, job, move || {
        let upstream = source.open(&source_did)?;
        let tip = upstream
            .try_find_reference(refname.as_ref().as_partial_name())
            .map_err(|e| XrpcError::Internal(e.to_string()))?
            .ok_or_else(|| XrpcError::RefNotFound {
                rev: branch.to_string(),
                detail: "the mirror holds no such branch on the upstream".to_owned(),
            })?
            .peel_to_commit()
            .map_err(|e| XrpcError::Internal(e.to_string()))?
            .id;
        let scratch = source.open_scratch(&[&did, &source_did])?;
        Ok::<_, XrpcError>((tip, scratch, refname))
    })
    .await??;

    let remote = push_remote(&state, &input.repo, &auth).await?;
    let token = auth.raw().to_owned();
    let http = state.http.clone();
    // NOTE: see note from `merge_commit()`.
    // TODO(boltless): implement `gix_transport::async_io_send` or something like that.
    let runtime = tokio::runtime::Handle::current();
    let job = BlockingOp::SyncForkPush.on(key);
    let statuses = blocking(&state.blocking, job, move || {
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
    .await??;

    if let Some(reason) = statuses.iter().find_map(|s| s.status.as_ref().err()) {
        return Err(XrpcError::PushRejected(reason.to_string()));
    }

    Ok(XrpcResponse(()))
}

fn head_ref(branch: &str) -> Result<gix::refs::FullName, XrpcError> {
    gix::refs::FullName::try_from(format!("refs/heads/{branch}"))
        .map_err(|e| XrpcError::InvalidRequest(format!("bad branch name {branch:?}: {e}")))
}

async fn push_remote(state: &AppState, repo: &Did, auth: &Token) -> Result<String, XrpcError> {
    let did = repo.as_str();
    let document = tangled_axum::atproto::resolve_did_doc(state.resolver(), repo)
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
    let aud = &auth.unverified().aud;
    // the push goes to the repo's did route, where the knot also takes a token addressed to the repo
    let addressed = aud.split_once('#').map_or(aud.as_str(), |(did, _)| did);
    if addressed != audience && addressed != did {
        return Err(XrpcError::Unauthorized(format!(
            "the token is audienced to {aud}, but {did} is hosted on {audience}"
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
    use crate::test_git::git;
    use jacquard_common::types::did::Did;
    use knotmirror_git::layout::Layout;
    use std::path::Path;

    const BASE_DID: &str = "did:plc:upstream";
    const HEAD_DID: &str = "did:plc:fork";

    fn rev_parse(dir: &Path, rev: &str) -> String {
        git(dir, &["rev-parse", rev])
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
        let revisions = Revisions::unrestricted(&scratch);
        let base = revisions.diff_base(base_commit)?;
        let head = revisions.sha(head_commit)?;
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
            Revisions::unrestricted(repo)
                .range(range)
                .map(|range| vec![range]),
            CommitPage::new(None, None, None).unwrap(),
            None,
            Instant::now() + Duration::from_secs(60),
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

        let revisions = Revisions::unrestricted(&repo);
        let base = revisions.sha(&base).unwrap();
        let head = revisions.sha(&head).unwrap();
        let commit = crate::routes::reads::merge_base_inner(
            &repo,
            base,
            head,
            Instant::now() + Duration::from_secs(60),
        )
        .unwrap();

        assert_eq!(commit, shared);
        assert!(matches!(
            crate::routes::reads::merge_base_inner(&repo, base, head, Instant::now()),
            Err(XrpcError::MergeBaseTimeout)
        ));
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
    fn interdiff_bounds_both_merge_inputs_before_building_the_rebased_tree() {
        let (root, upstream, fork) = fork_fixture();
        let repo = scratch(root.path(), &[HEAD_DID, BASE_DID]);
        let revisions = Revisions::unrestricted(&repo);
        let upstream = revisions.sha(&upstream).unwrap().id();
        let fork = revisions.sha(&fork).unwrap().id();
        let base = repo
            .find_commit(fork)
            .unwrap()
            .parent_ids()
            .next()
            .unwrap()
            .detach();
        let rebase = |limits| {
            diff::prepare_interdiff(&repo, (base, fork), upstream, limits).map_err(compare_error)
        };
        assert!(matches!(
            rebase(DiffLimits {
                files: 1,
                ..DiffLimits::starting_now()
            }),
            Err(XrpcError::DiffTooLarge { limit: 1 })
        ));
        let tree = rebase(DiffLimits::starting_now()).unwrap();
        for path in ["a.txt", "c.txt", "upstream.txt"] {
            assert!(tree.lookup_entry_by_path(path).unwrap().is_some());
        }
        assert!(tree.lookup_entry_by_path("b.txt").unwrap().is_none());
    }

    #[test]
    fn a_diff_still_running_at_its_deadline_is_refused() {
        let (root, base, _head) = fork_fixture();
        let late = DiffLimits {
            deadline: Deadline(Instant::now() - Duration::from_secs(1)),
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
    use crate::test_git::{git, git_stdin, write_commit_graph};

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
        list_commits_by_ref_inner(
            &Revisions::unrestricted(repo),
            stats,
            &[range.into()],
            CommitPage::new(None, None, Some(include_stats)).unwrap(),
            None,
            far(),
        )
        .unwrap()
    }

    fn far() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    #[test]
    fn commit_page_rejects_invalid_limits_and_negative_skip() {
        for limit in [i64::MIN, 0, MAX_LIMIT + 1, (1 << 32) + 1] {
            assert!(matches!(
                CommitPage::new(Some(limit), None, None),
                Err(XrpcError::InvalidRequest(_))
            ));
        }
        assert!(matches!(
            CommitPage::new(None, Some(-1), None),
            Err(XrpcError::InvalidRequest(_))
        ));
    }

    #[test]
    fn commit_listings_refuse_an_expired_skip_or_stats_request() {
        let (_root, repo) = fixture();
        let oid = repo.head_id().unwrap().detach();
        let stats = diff::StatCache::default();
        for (skip, include_stats) in [(Some(4500), false), (None, true)] {
            let page = || CommitPage::new(None, skip, Some(include_stats)).unwrap();
            let deadline = Instant::now();
            let revisions = Revisions::unrestricted(&repo);
            let ranges = checked_ranges(&[oid.to_smolstr()], deadline, |range| {
                revisions.range(range)
            });
            assert!(matches!(
                list_commits_inner(&repo, &stats, ranges, page(), None, deadline),
                Err(XrpcError::ListCommitsTimeout)
            ));
            assert!(matches!(
                list_commits_by_ref_inner(
                    &revisions,
                    &stats,
                    &["HEAD".into()],
                    page(),
                    None,
                    deadline
                ),
                Err(XrpcError::ListCommitsTimeout)
            ));
        }
        let commit = repo.find_commit(oid).unwrap();
        let mut resources = None;
        assert!(
            stats
                .commit(&repo, &commit, Deadline(Instant::now()), &mut resources)
                .is_err()
        );
        assert!(stats.commits.get(&oid).is_none());
        assert!(resources.is_none());
        let computed = stats
            .commit(&repo, &commit, Deadline(far()), &mut resources)
            .unwrap();
        assert!(resources.is_some());
        let mut resources = None;
        let cached = stats
            .commit(&repo, &commit, Deadline(far()), &mut resources)
            .unwrap();
        assert_eq!(computed, cached);
        assert!(resources.is_none());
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
        deadline: Instant,
    ) -> Vec<list_commits::Commit> {
        let revisions = Revisions::unrestricted(repo);
        let ranges = checked_ranges(
            &[repo.head_id().unwrap().detach().to_smolstr()],
            deadline,
            |range| revisions.range(range),
        );
        list_commits_inner(
            repo,
            &diff::StatCache::default(),
            ranges,
            CommitPage::new(Some(limit), Some(skip), None).unwrap(),
            Some(log),
            deadline,
        )
        .unwrap()
    }

    fn list_path(repo: &gix::Repository, path: &str, skip: i64) -> Vec<String> {
        subjects(path_log(
            repo,
            &PathLog::new(repo, CanonicalPath::new(path).unwrap()),
            skip,
            50,
            far(),
        ))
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

        let revisions = Revisions::unrestricted(&repo);
        let (from, to) = revisions.ref_range("main").unwrap();
        assert!(from.is_none());
        assert_eq!(to.id(), head);
        let (from, to) = revisions.ref_range("HEAD~1..main").unwrap();
        assert_eq!(from.unwrap().id(), parent);
        assert_eq!(to.id(), head);
        assert!(matches!(
            revisions.ref_range("nope"),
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
        let log = PathLog::new(&repo, CanonicalPath::new("a.txt").unwrap());

        assert_eq!(subjects(path_log(&repo, &log, 0, 1, far())), ["edit"]);
        assert_eq!(log.scanned.get(), 2);
    }

    #[test]
    fn a_path_log_past_its_deadline_returns_what_it_has() {
        let (_root, repo) = fixture();
        let log = PathLog::new(&repo, CanonicalPath::new("a.txt").unwrap());

        assert!(path_log(&repo, &log, 0, 50, Instant::now()).is_empty());
        assert_eq!(log.scanned.get(), 0);
    }

    #[test]
    fn a_changed_path_filter_does_not_change_a_path_log() {
        let (root, repo) = fixture();
        let work = root.path().join("work");
        std::fs::create_dir(work.join("src")).unwrap();
        git(&work, &["mv", "c.txt", "src/b"]);
        git(&work, &["commit", "-qm", "nest"]);
        let paths = ["a.txt", "b.txt", "c.txt", "nope.txt", "src/", "/src//b"];
        let without = paths.map(|path| list_path(&repo, path, 0));

        let repo = write_commit_graph(&work);
        let with = paths.map(|path| list_path(&repo, path, 0));
        assert_eq!(with, without);
        assert_eq!(with[0], ["edit", "root"]);
        assert_eq!(with[4], ["nest"]);
        assert_eq!(with[5], ["nest"]);
    }

    #[test]
    fn a_path_log_counts_tree_only_edits_with_a_changed_path_filter() {
        let (root, _repo) = fixture();
        let work = root.path().join("work");
        let empty = git(&work, &["mktree"]);
        let listing = git(&work, &["ls-tree", "HEAD"]);
        let tree = git_stdin(
            &work,
            &["mktree"],
            format!("{listing}\n040000 tree {empty}\tempty\n").as_bytes(),
        );
        let added = git(
            &work,
            &["commit-tree", &tree, "-p", "HEAD", "-m", "empty dir"],
        );
        git(&work, &["update-ref", "HEAD", &added]);

        let repo = write_commit_graph(&work);
        assert_eq!(list_path(&repo, "empty", 0), ["empty dir"]);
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
    fn stats_use_head_attributes_across_a_bare_repo_page() {
        let (root, _) = fixture();
        let work = root.path().join("work");
        std::fs::write(work.join(".gitattributes"), "a.txt -diff\n").unwrap();
        git(&work, &["add", ".gitattributes"]);
        git(&work, &["commit", "-qm", "attributes"]);
        git(root.path(), &["clone", "-q", "--bare", "work", "bare"]);
        let repo = gix::open(root.path().join("bare")).unwrap();
        let stats = diff::StatCache::default();
        assert_eq!(
            counts(&list(&repo, &stats, "HEAD", true)),
            [
                Some((1, 0, 1)),
                Some((1, 0, 1)),
                Some((0, 0, 1)),
                Some((1, 0, 2))
            ]
        );
    }

    #[test]
    fn replaced_trees_bypass_cached_stats() {
        let (root, repo) = fixture();
        let stats = diff::StatCache::default();
        let head_stat = |repo: &gix::Repository| {
            stats
                .commit(
                    repo,
                    &repo.head_commit().unwrap(),
                    Deadline(far()),
                    &mut None,
                )
                .unwrap()
        };
        let original = head_stat(&repo);
        assert_eq!(original.files_changed, 1);
        let work = root.path().join("work");
        git(&work, &["config", "core.useReplaceRefs", "false"]);
        git(&work, &["replace", "HEAD^{tree}", "HEAD~1^{tree}"]);
        assert_eq!(head_stat(&gix::open(work).unwrap()), diff::Stat::default());
        assert_eq!(head_stat(&repo), original);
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
    use crate::test_git::{command, count_loose_objects, git, git_stdin};
    use jacquard_common::types::did::Did;
    use std::path::PathBuf;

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
    /// hand-written `change-id`, which `git commit` cannot produce.
    fn two_mirrors(target_a: &str, source_a: &str) -> Fixture {
        let root = tempfile::tempdir().unwrap();
        let repo_base = root.path().join("repos");
        std::fs::create_dir_all(&repo_base).unwrap();

        let target = root.path().join("target");
        std::fs::create_dir_all(&target).unwrap();
        git(&target, &["init", "-q", "-b", "main"]);
        std::fs::write(target.join("a.txt"), "line1\nline2\nline3\n").unwrap();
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
        let rebase = command(&source, &["rebase", "-q", &onto])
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
    fn merge_and_rebase_sign_every_commit_they_write() {
        let fixture = two_mirrors("line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let key: ssh_key::PrivateKey = ssh_key::private::Ed25519Keypair::from_seed(&[7; 32]).into();
        let fingerprint = key
            .public_key()
            .fingerprint(ssh_key::HashAlg::Sha256)
            .to_smolstr();
        let repo = scratch(&fixture);

        let rebased = repo
            .rebase(fixture.source, fixture.onto, committer(), Some(&key))
            .expect("a clean rebase");
        let merged = repo
            .merge(
                fixture.source,
                fixture.onto,
                CommitTemplate {
                    author: committer(),
                    committer: committer(),
                    message: "merge\n".into(),
                },
                Some(&key),
            )
            .expect("a clean merge");

        let mut written: Vec<_> = repo
            .rev_walk([rebased])
            .with_hidden([fixture.onto])
            .all()
            .unwrap()
            .map(|info| info.unwrap().id)
            .collect();
        assert!(!written.is_empty());
        written.push(merged);
        for id in written {
            let commit = repo.find_commit(id).unwrap();
            let signature = ssh_signature_of(&commit.data, id.kind())
                .unwrap_or_else(|| panic!("{id} carries no valid signature"));
            assert_eq!(signature.fingerprint, fingerprint);
        }
    }

    #[test]
    fn a_cross_mirror_rebase_matches_git_and_keeps_the_change_id() {
        // The target edits the last line, the source the first: a clean three-way merge.
        let fixture = two_mirrors("line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let before: Vec<usize> = [TARGET_DID, SOURCE_DID]
            .iter()
            .map(|did| count_loose_objects(&fixture.objects(did)))
            .collect();

        let repo = scratch(&fixture);
        let tip = repo
            .rebase(fixture.source, fixture.onto, committer(), None)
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
        let fixture = two_mirrors("line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let repo = scratch(&fixture);
        let merged = repo
            .rebase(fixture.source, fixture.onto, committer(), None)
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
        let fixture = two_mirrors("line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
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
        let fixture = two_mirrors("line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let repo = scratch(&fixture);
        let rebased = repo
            .rebase(fixture.source, fixture.onto, committer(), None)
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
        let fixture = two_mirrors("line1\nTARGET\nline3\n", "line1\nSOURCE\nline3\n");
        let repo = scratch(&fixture);
        let err = repo
            .rebase(fixture.source, fixture.onto, committer(), None)
            .expect_err("a conflict");
        assert!(
            matches!(err, MergeError::Conflicts(ref paths) if *paths == ["a.txt"]),
            "{err:?}"
        );
        drop(fixture.root);
    }

    #[test]
    fn a_squash_is_one_commit_on_the_target_with_the_merged_tree() {
        let fixture = two_mirrors("line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let repo = scratch(&fixture);
        let author = gix::actor::Signature {
            name: "A".into(),
            email: "a@example.com".into(),
            time: gix::date::Time::new(1700000000, 0),
        };
        let tip = repo
            .squash(
                fixture.source,
                fixture.onto,
                CommitTemplate {
                    author,
                    committer: committer(),
                    message: "squashed\n".into(),
                },
                None,
            )
            .expect("a clean squash");
        let commit = repo.find_commit(tip).unwrap();
        let decoded = commit.decode().unwrap();
        assert_eq!(decoded.parents().collect::<Vec<_>>(), [fixture.onto]);
        assert_eq!(decoded.tree(), fixture.expected_tree);
        assert_eq!(decoded.author().unwrap().email, "a@example.com");
        assert_eq!(decoded.committer().unwrap().email, COMMITTER_EMAIL);
        assert_eq!(decoded.message, "squashed\n");
        drop(fixture.root);
    }

    #[test]
    fn a_conflicting_squash_names_the_path() {
        let fixture = two_mirrors("line1\nTARGET\nline3\n", "line1\nSOURCE\nline3\n");
        let repo = scratch(&fixture);
        let err = repo
            .squash(
                fixture.source,
                fixture.onto,
                CommitTemplate {
                    author: committer(),
                    committer: committer(),
                    message: "squashed\n".into(),
                },
                None,
            )
            .expect_err("a conflict");
        assert!(
            matches!(err, MergeError::Conflicts(ref paths) if *paths == ["a.txt"]),
            "{err:?}"
        );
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
