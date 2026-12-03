use std::ops::ControlFlow;
use std::time::Instant;

use gix::ObjectId;
use gix::bstr::{BStr, ByteSlice as _};
use gix::object::tree::diff::ChangeDetached;
use gix::objs::tree::{EntryKind, EntryMode};
use knot_git::limits::{
    ComparisonBudgetExceeded, Deadline, DeadlineExceeded, DeadlineObjects, allocation_limited,
    deadline_exceeded,
};
use line_numbers::LineNumber;
use quick_cache::sync::GuardResult;
use rustc_hash::{FxHashMap, FxHashSet};
use tracing::info;

/// Blobs larger than this are treated as binary.
const LARGE_FILE_THRESHOLD_BYTES: u64 = 1024 * 1024;
const STAT_CACHE_CAPACITY: usize = 65_536;

#[derive(Debug)]
pub struct FileContent {
    pub(crate) path: String,
    pub(crate) oid: String,
    pub(crate) size: usize,
    pub(crate) is_binary: bool,
    pub(crate) is_submodule: bool,
    /// Raw file bytes, inlined when the `oid` is not fetchable by the client (interdiff's
    /// synthetic rebased tree). `None` for ordinary diffs and for binary/oversized blobs.
    pub(crate) content: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub struct Hunk {
    pub(crate) novel_lhs: FxHashSet<LineNumber>,
    pub(crate) novel_rhs: FxHashSet<LineNumber>,
    pub(crate) lines: Vec<(Option<LineNumber>, Option<LineNumber>)>,
}

#[derive(Debug)]
pub struct Diff {
    pub(crate) lhs_src: FileContent,
    pub(crate) rhs_src: FileContent,
    pub(crate) hunks: Vec<Hunk>,

    /// If the two files do not have exactly the same bytes, the
    /// number of bytes in each file.
    pub(crate) has_byte_changes: Option<(usize, usize)>,
    pub(crate) has_syntactic_changes: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub insertions: u64,
    pub deletions: u64,
    pub files_changed: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct DiffLimits {
    pub(crate) files: usize,
    pub(crate) deadline: Deadline,
}

pub(crate) const MAX_DIFF_FILES: usize = 3_000;
const MAX_RENAME_PAIRS: usize = 2_048;
const MAX_COMPARISON_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("tree diff exceeds its change limit ({0})")]
pub(crate) struct ChangeLimitExceeded(pub usize);

pub struct StatCache {
    pub(crate) commits: quick_cache::sync::Cache<ObjectId, Stat>,
}

impl Default for StatCache {
    fn default() -> Self {
        Self {
            commits: quick_cache::sync::Cache::new(STAT_CACHE_CAPACITY),
        }
    }
}

impl StatCache {
    pub fn commit(
        &self,
        repo: &gix::Repository,
        commit: &gix::Commit<'_>,
        deadline: Deadline,
        resources: &mut Option<gix::diff::blob::Platform>,
    ) -> anyhow::Result<Stat> {
        deadline.check()?;
        if knot_git::has_replacements(repo) {
            return commit_stat(repo, commit, deadline, resources);
        }
        let remaining = deadline.0.saturating_duration_since(Instant::now());
        match self.commits.get_value_or_guard(&commit.id, Some(remaining)) {
            GuardResult::Value(stat) => Ok(stat),
            GuardResult::Guard(guard) => {
                deadline.check()?;
                let stat = commit_stat(repo, commit, deadline, resources)?;
                let _ = guard.insert(stat);
                Ok(stat)
            }
            GuardResult::Timeout => Err(DeadlineExceeded.into()),
        }
    }
}

pub(crate) fn commit_tree<'repo>(commit: &gix::Commit<'repo>) -> anyhow::Result<gix::Tree<'repo>> {
    if commit.tree_id()?.header()?.size() > MAX_COMPARISON_BYTES {
        return Err(ComparisonBudgetExceeded.into());
    }
    Ok(commit.tree()?)
}

fn parent_tree<'repo>(
    repo: &'repo gix::Repository,
    commit: &gix::Commit<'_>,
) -> anyhow::Result<gix::Tree<'repo>> {
    Ok(match commit.parent_ids().next() {
        Some(parent) => commit_tree(&repo.find_commit(parent.detach())?)?,
        None => repo.empty_tree(),
    })
}

fn commit_stat(
    repo: &gix::Repository,
    commit: &gix::Commit<'_>,
    deadline: Deadline,
    resources: &mut Option<gix::diff::blob::Platform>,
) -> anyhow::Result<Stat> {
    let old = parent_tree(repo, commit)?;
    let new = commit_tree(commit)?;
    deadline.check()?;
    let cache = match resources {
        Some(cache) => cache.clone(),
        None => {
            let cache = resource_cache(repo, deadline)?;
            *resources = Some(cache.clone());
            cache
        }
    };
    changes(
        repo,
        &old,
        &new,
        DiffLimits {
            files: MAX_DIFF_FILES,
            deadline,
        },
        cache,
        build_stat,
    )?
    .try_fold(Stat::default(), |acc, s| {
        let s = s?;
        Ok(Stat {
            insertions: acc.insertions + s.insertions,
            deletions: acc.deletions + s.deletions,
            files_changed: acc.files_changed + s.files_changed,
        })
    })
}

/// Diff two trees, yielding one [`Diff`] per changed file (line-level [`Hunk`]s included).
pub(crate) fn diff<'repo>(
    repo: &'repo gix::Repository,
    old_tree: &gix::Tree<'_>,
    new_tree: &gix::Tree<'_>,
    embed_content: bool,
    limits: DiffLimits,
) -> anyhow::Result<impl Iterator<Item = anyhow::Result<Diff>> + 'repo> {
    changes(
        repo,
        old_tree,
        new_tree,
        limits,
        resource_cache(repo, limits.deadline)?,
        move |repo, change, old, new, cache| {
            // Submodules (gitlinks) can't go through the blob pipeline — their commit lives in
            // another repo. Emit the commit oids directly for the caller to compare.
            if is_kind(old, EntryKind::Commit) || is_kind(new, EntryKind::Commit) {
                return Ok(submodule_diff(repo, change, old, new));
            }
            build_diff(repo, change, cache, embed_content)
        },
    )
}

fn changes<'repo, T, F>(
    repo: &'repo gix::Repository,
    old_tree: &gix::Tree<'_>,
    new_tree: &gix::Tree<'_>,
    limits: DiffLimits,
    mut cache: gix::diff::blob::Platform,
    build: F,
) -> anyhow::Result<ChangeIter<'repo, F>>
where
    F: FnMut(
        &gix::Repository,
        &ChangeDetached,
        Option<Side<'_>>,
        Option<Side<'_>>,
        &mut gix::diff::blob::Platform,
    ) -> anyhow::Result<T>,
{
    let changes = changed_files(repo, old_tree, new_tree, &mut cache, limits, None)?;
    cache.filter.options.large_file_threshold_bytes = LARGE_FILE_THRESHOLD_BYTES;
    Ok(ChangeIter {
        repo,
        changes: changes.into_iter(),
        deadline: limits.deadline,
        cache,
        build,
    })
}

pub(crate) fn resource_cache(
    repo: &gix::Repository,
    deadline: Deadline,
) -> anyhow::Result<gix::diff::blob::Platform> {
    use gix::worktree::stack::state::attributes::Source;
    deadline.check()?;
    let attrs = if let Some(index) = repo.try_index()? {
        repo.attributes_only(&index, Source::IdMapping)?
    } else {
        // without an index, gix reads the whole head tree to find attributes
        let index = if let Some(head) = repo.head()?.id() {
            let tree = head.object()?.peel_to_commit()?.tree_id()?;
            let objects = DeadlineObjects::new(repo, deadline);
            let validate = repo.checkout_options(Source::IdMapping)?.validate;
            gix::index::State::from_tree(
                &tree,
                objects.with_budget(0, MAX_COMPARISON_BYTES),
                validate,
            )?
        } else {
            gix::index::State::new(repo.object_hash())
        };
        repo.attributes_only(&index, Source::IdMapping)?
    };
    deadline.check()?;
    Ok(gix::diff::resource_cache(
        repo,
        gix::diff::blob::pipeline::Mode::ToGit,
        attrs.detach(),
        Default::default(),
    )?)
}

fn recover_typed_gix_error(error: gix::diff::tree::Error) -> anyhow::Error {
    let failure = match &error {
        gix::diff::tree::Error::Cancelled => return DeadlineExceeded.into(),
        gix::diff::tree::Error::Failure(failure) => failure,
    };
    if let Some(limit) = failure.downcast_any_ref::<ChangeLimitExceeded>() {
        return ChangeLimitExceeded(limit.0).into();
    }
    if failure.downcast_any_ref::<DeadlineExceeded>().is_some() {
        return DeadlineExceeded.into();
    }
    if failure
        .downcast_any_ref::<ComparisonBudgetExceeded>()
        .is_some()
    {
        return ComparisonBudgetExceeded.into();
    }
    if allocation_limited(&error) {
        return ComparisonBudgetExceeded.into();
    }
    if deadline_exceeded(&error) {
        return DeadlineExceeded.into();
    }
    error.into()
}

fn collect_changes(
    objects: &DeadlineObjects<'_>,
    old: &gix::Tree<'_>,
    new: &gix::Tree<'_>,
    cache: &mut gix::diff::blob::Platform,
    rewrites: Option<gix::diff::Rewrites>,
    limits: DiffLimits,
    file_limit: usize,
) -> anyhow::Result<Vec<ChangeDetached>> {
    let mut files = Vec::new();
    let mut path_bytes = 0;
    let mut dirs = 0;
    let configured_limit = rewrites.map_or(0, |r| r.limit);
    let rewrites = rewrites.map(|mut r| {
        r.limit = if r.limit == 0 {
            MAX_RENAME_PAIRS
        } else {
            r.limit.min(MAX_RENAME_PAIRS)
        };
        let root = r.limit.isqrt();
        r.limit = root + usize::from(root * root < r.limit);
        r
    });
    let outcome = match gix::diff::tree_with_rewrites(
        gix::objs::TreeRefIter::from_bytes(&old.data, old.id.kind()),
        gix::objs::TreeRefIter::from_bytes(&new.data, new.id.kind()),
        cache,
        &mut Default::default(),
        objects,
        |change| -> Result<_, gix::Error> {
            limits.deadline.check().map_err(gix::Error::from_error)?;
            path_bytes += change.location().len() as u64;
            if path_bytes > MAX_COMPARISON_BYTES {
                return Err(gix::Error::from_error(ComparisonBudgetExceeded));
            }
            if change.entry_mode().is_tree() || change.source_entry_mode_and_id().0.is_tree() {
                dirs += 1;
                if dirs > MAX_DIFF_FILES * 4 {
                    return Err(gix::Error::from_error(ComparisonBudgetExceeded));
                }
            } else {
                if files.len() == file_limit {
                    return Err(gix::Error::from_error(ChangeLimitExceeded(limits.files)));
                }
                files.push(change.into_owned());
            }
            Ok(ControlFlow::Continue(()))
        },
        gix::diff::Options::default().with_rewrites(rewrites).into(),
    ) {
        Ok(outcome) => outcome,
        Err(error) => return Err(recover_typed_gix_error(error)),
    };
    limits.deadline.check()?;
    if let Some(outcome) = outcome {
        for skipped in [
            outcome.num_similarity_checks_skipped_for_rename_tracking_due_to_limit,
            outcome.num_similarity_checks_skipped_for_copy_tracking_due_to_limit,
        ] {
            if skipped > 0 && (configured_limit == 0 || skipped <= configured_limit) {
                return Err(ComparisonBudgetExceeded.into());
            }
        }
    }
    Ok(files)
}

pub(crate) fn changed_files(
    repo: &gix::Repository,
    old: &gix::Tree<'_>,
    new: &gix::Tree<'_>,
    cache: &mut gix::diff::blob::Platform,
    limits: DiffLimits,
    patch_blob_bytes: Option<u64>,
) -> anyhow::Result<Vec<ChangeDetached>> {
    let objects = DeadlineObjects::new(repo, limits.deadline).with_budget(0, MAX_COMPARISON_BYTES);
    // gix buffers rename candidates before the visitor can stop it. two raw paths can make one rename
    let raw = collect_changes(&objects, old, new, cache, None, limits, limits.files * 2)?;
    let (rewrites, configured) = gix::diff::new_rewrites(&repo.config_snapshot(), true)?;
    let rewrites = if configured {
        rewrites
    } else {
        Some(Default::default())
    };
    if let Some(mut rewrites) = rewrites
        && raw
            .iter()
            .any(|c| matches!(c, ChangeDetached::Addition { .. }))
        && (rewrites.copies.is_some()
            || raw
                .iter()
                .any(|c| matches!(c, ChangeDetached::Deletion { .. })))
    {
        if patch_blob_bytes.is_some() {
            rewrites.track_empty = true;
            rewrites.limit = rewrites.limit.saturating_mul(rewrites.limit);
        }
        let pairs = remaining_rename_pairs(&raw);
        let cap = if rewrites.limit == 0 {
            MAX_RENAME_PAIRS
        } else {
            rewrites.limit.min(MAX_RENAME_PAIRS)
        };
        if pairs > cap && (rewrites.limit == 0 || pairs <= rewrites.limit) {
            return Err(ComparisonBudgetExceeded.into());
        }
        let objects = objects.with_budget(
            patch_blob_bytes.unwrap_or(LARGE_FILE_THRESHOLD_BYTES),
            MAX_COMPARISON_BYTES,
        );
        drop(raw);
        let files = collect_changes(
            &objects,
            old,
            new,
            cache,
            Some(rewrites),
            limits,
            limits.files,
        )?;
        cache.clear_resource_cache();
        return Ok(split_binary_rewrites(repo, files));
    }
    if raw.len() > limits.files {
        return Err(ChangeLimitExceeded(limits.files).into());
    }
    Ok(raw)
}

fn remaining_rename_pairs(raw: &[ChangeDetached]) -> usize {
    let mut by_id: FxHashMap<ObjectId, (usize, usize)> = FxHashMap::default();
    let mut deletions = 0usize;
    let mut additions = 0usize;
    for change in raw {
        match change {
            ChangeDetached::Deletion { id, .. } => {
                deletions += 1;
                by_id.entry(*id).or_default().0 += 1;
            }
            ChangeDetached::Addition { id, .. } => {
                additions += 1;
                by_id.entry(*id).or_default().1 += 1;
            }
            _ => {}
        }
    }
    let exact = by_id.values().map(|(src, dst)| src.min(dst)).sum::<usize>();
    deletions
        .saturating_sub(exact)
        .saturating_mul(additions.saturating_sub(exact))
}

fn split_binary_rewrites(
    repo: &gix::Repository,
    files: Vec<ChangeDetached>,
) -> Vec<ChangeDetached> {
    files
        .into_iter()
        .flat_map(|change| match change {
            ChangeDetached::Rewrite {
                source_location,
                source_entry_mode,
                source_relation,
                source_id,
                similarity: _,
                entry_mode,
                id,
                location,
                relation,
                copy,
            } if source_id != id && (binary_blob(repo, &source_id) || binary_blob(repo, &id)) => {
                let addition = ChangeDetached::Addition {
                    location,
                    relation,
                    entry_mode,
                    id,
                };
                if copy {
                    Vec::from([addition])
                } else {
                    Vec::from([
                        ChangeDetached::Deletion {
                            location: source_location,
                            relation: source_relation,
                            entry_mode: source_entry_mode,
                            id: source_id,
                        },
                        addition,
                    ])
                }
            }
            change => Vec::from([change]),
        })
        .collect()
}

fn binary_blob(repo: &gix::Repository, id: &ObjectId) -> bool {
    repo.find_blob(*id)
        .is_ok_and(|blob| knot_git::is_binary(&blob.data))
}

/// Lazy iterator over per-file results produced by a builder callback.
struct ChangeIter<'repo, F> {
    repo: &'repo gix::Repository,
    changes: std::vec::IntoIter<gix::object::tree::diff::ChangeDetached>,
    deadline: Deadline,
    cache: gix::diff::blob::Platform,
    build: F,
}

impl<T, F> Iterator for ChangeIter<'_, F>
where
    F: FnMut(
        &gix::Repository,
        &ChangeDetached,
        Option<Side<'_>>,
        Option<Side<'_>>,
        &mut gix::diff::blob::Platform,
    ) -> anyhow::Result<T>,
{
    type Item = anyhow::Result<T>;

    fn next(&mut self) -> Option<Self::Item> {
        let change = self.changes.next()?;
        Some((|| {
            self.deadline.check()?;
            let (old, new) = sides(&change);
            let result = (self.build)(self.repo, &change, old, new, &mut self.cache)?;
            self.cache.clear_resource_cache_keep_allocation();
            self.deadline.check()?;
            Ok(result)
        })())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Side<'a> {
    pub(crate) path: &'a BStr,
    pub(crate) mode: EntryMode,
    pub(crate) id: ObjectId,
}

pub(crate) fn sides(change: &ChangeDetached) -> (Option<Side<'_>>, Option<Side<'_>>) {
    let side = |path, (mode, id): (EntryMode, &gix::oid)| Side {
        path,
        mode,
        id: id.to_owned(),
    };
    let old = side(change.source_location(), change.source_entry_mode_and_id());
    let new = side(change.location(), change.entry_mode_and_id());
    match change {
        ChangeDetached::Addition { .. } => (None, Some(new)),
        ChangeDetached::Deletion { .. } => (Some(old), None),
        ChangeDetached::Modification { .. } | ChangeDetached::Rewrite { .. } => {
            (Some(old), Some(new))
        }
    }
}

fn is_kind(side: Option<Side<'_>>, kind: EntryKind) -> bool {
    side.is_some_and(|side| side.mode.kind() == kind)
}

/// Build a [`Diff`] for a submodule (gitlink) change: no hunks, both sides carry their commit
/// oid with `is_submodule` set. The caller compares the oids as submodule pointers.
fn submodule_diff(
    repo: &gix::Repository,
    change: &ChangeDetached,
    old: Option<Side<'_>>,
    new: Option<Side<'_>>,
) -> Diff {
    let path = change.location().to_string();
    let side = |s: Option<Side<'_>>| FileContent {
        path: path.clone(),
        oid: s
            .map_or_else(|| ObjectId::null(repo.object_hash()), |side| side.id)
            .to_string(),
        size: 0,
        is_binary: false,
        is_submodule: true,
        content: None,
    };
    Diff {
        lhs_src: side(old),
        rhs_src: side(new),
        hunks: Vec::new(),
        has_byte_changes: None,
        has_syntactic_changes: false,
    }
}

/// Count the changed lines of a single file; submodules count as a changed file with no lines.
fn build_stat(
    repo: &gix::Repository,
    change: &ChangeDetached,
    old: Option<Side<'_>>,
    new: Option<Side<'_>>,
    cache: &mut gix::diff::blob::Platform,
) -> anyhow::Result<Stat> {
    use gix::diff::blob::Diff as BlobDiff;
    use gix::diff::blob::platform::prepare_diff::Operation;
    use gix::prelude::TreeDiffChangeExt as _;

    let mut stat = Stat {
        files_changed: 1,
        ..Stat::default()
    };
    if is_kind(old, EntryKind::Commit) || is_kind(new, EntryKind::Commit) {
        return Ok(stat);
    }
    let blob = change.attach(repo, repo).diff(cache)?;
    let out = blob
        .resource_cache
        .prepare_diff()
        .map_err(gix::Error::from)?;
    if let Operation::InternalDiff {
        algorithm,
        change: text,
    } = out.operation
    {
        let input = text.patch_input();
        for hunk in BlobDiff::compute(algorithm, &input).hunks() {
            stat.deletions += hunk.before.len() as u64;
            stat.insertions += hunk.after.len() as u64;
        }
    }
    Ok(stat)
}

/// Build the [`Diff`] for a single changed file.
fn build_diff(
    repo: &gix::Repository,
    change: &gix::object::tree::diff::ChangeDetached,
    cache: &mut gix::diff::blob::Platform,
    embed_content: bool,
) -> anyhow::Result<Diff> {
    use gix::diff::blob::Diff as BlobDiff;
    use gix::diff::blob::platform::prepare_diff::Operation;
    use gix::diff::blob::platform::resource::Data;
    use gix::prelude::TreeDiffChangeExt as _;

    let change = change.attach(repo, repo);
    let blob = change.diff(cache)?;
    let out = blob
        .resource_cache
        .prepare_diff()
        .map_err(gix::Error::from)?;

    // Per-side file metadata, derived from the prepared resources.
    let side =
        |res: &gix::diff::blob::platform::Resource<'_>, embed_content: bool| -> FileContent {
            let (size, is_binary, content) = match res.data {
                // Only textual buffers carry inlinable bytes; binary/missing sides fall back to oid.
                Data::Buffer { buf, .. } => (buf.len(), false, embed_content.then(|| buf.to_vec())),
                Data::Binary { size } => (size as usize, true, None),
                Data::Missing => (0, false, None),
            };
            FileContent {
                path: res.rela_path.to_string(),
                oid: res.id.map_or_else(
                    || ObjectId::null(repo.object_hash()).to_string(),
                    |id| id.to_string(),
                ),
                size,
                is_binary,
                is_submodule: false,
                content,
            }
        };
    let mut lhs_src = side(&out.old, embed_content);
    let mut rhs_src = side(&out.new, false);

    let has_byte_changes = if lhs_src.size == rhs_src.size && out.old.id == out.new.id {
        None
    } else {
        Some((lhs_src.size, rhs_src.size))
    };

    let hunks = match out.operation {
        Operation::InternalDiff {
            algorithm,
            change: text,
        } => {
            let input = text.patch_input();
            let mut d = BlobDiff::compute(algorithm, &input);
            d.postprocess_lines(&input);
            d.hunks()
                .map(|h| {
                    let before: Vec<LineNumber> = h.before.clone().map(LineNumber).collect();
                    let after: Vec<LineNumber> = h.after.clone().map(LineNumber).collect();
                    let n = before.len().max(after.len());
                    let lines = (0..n)
                        .map(|i| (before.get(i).copied(), after.get(i).copied()))
                        .collect();
                    Hunk {
                        novel_lhs: before.iter().copied().collect(),
                        novel_rhs: after.iter().copied().collect(),
                        lines,
                    }
                })
                .collect()
        }
        Operation::SourceOrDestinationIsBinary => {
            lhs_src.is_binary = true;
            rhs_src.is_binary = true;
            Vec::new()
        }
        Operation::NeitherExists => Vec::new(),
        Operation::ExternalCommand { .. } => unreachable!("we disabled that"),
    };

    Ok(Diff {
        lhs_src,
        rhs_src,
        hunks,
        has_byte_changes,
        has_syntactic_changes: false,
    })
}

/// Compute the two trees whose diff is the interdiff between an old patch
/// version (`from_base..from_head`) and a new one (`to_base..to_head`).
///
/// Rebase `from_base..from_head` onto `to_base` and return rebased tree so
/// caller can diff between `rebased_tree` and `to_head.tree`
pub(crate) fn prepare_interdiff<'repo>(
    repo: &'repo gix::Repository,
    (from_base_id, from_head_id): (ObjectId, ObjectId),
    to_base_id: ObjectId,
    limits: DiffLimits,
) -> anyhow::Result<gix::Tree<'repo>> {
    limits.deadline.check()?;
    let base = commit_tree(&repo.find_commit(from_base_id)?)?;
    let ours = commit_tree(&repo.find_commit(to_base_id)?)?;
    let theirs = commit_tree(&repo.find_commit(from_head_id)?)?;
    if base.id == ours.id {
        return Ok(theirs);
    }
    if base.id == theirs.id || ours.id == theirs.id {
        return Ok(ours);
    }

    let objects = DeadlineObjects::new(repo, limits.deadline).with_budget(0, MAX_COMPARISON_BYTES);
    let mut cache = resource_cache(repo, limits.deadline)?;
    let options: gix::merge::plumbing::tree::Options = repo.tree_merge_options()?.into();
    for side in [&ours, &theirs] {
        let raw = collect_changes(
            &objects,
            &base,
            side,
            &mut cache,
            None,
            limits,
            limits.files,
        )?;
        if options
            .rewrites
            .is_some_and(|r| r.limit == 0 || r.limit > MAX_RENAME_PAIRS)
        {
            let additions = raw
                .iter()
                .filter(|c| matches!(c, ChangeDetached::Addition { .. }))
                .count();
            if additions * (raw.len() - additions) > MAX_RENAME_PAIRS {
                return Err(ComparisonBudgetExceeded.into());
            }
        }
    }
    let objects = objects.with_budget(LARGE_FILE_THRESHOLD_BYTES, MAX_COMPARISON_BYTES);
    let mut merge = repo.merge_resource_cache(Default::default())?;
    let labels = gix::merge::blob::builtin_driver::text::Labels {
        ancestor: Some("from.base".as_bytes().as_bstr()),
        current: Some("to.base".as_bytes().as_bstr()),
        other: Some("from.head".as_bytes().as_bstr()),
    };
    let mut outcome = gix::merge::plumbing::tree(
        &base.id,
        &ours.id,
        &theirs.id,
        labels,
        &objects,
        |buf| -> Result<_, gix::Error> {
            limits.deadline.check().map_err(gix::Error::from_error)?;
            Ok(repo.write_blob(buf)?.detach())
        },
        &mut Default::default(),
        &mut cache,
        &mut merge,
        Default::default(),
        options,
    )?;

    if !outcome.conflicts.is_empty() {
        info!(
            conflicts = outcome.conflicts.len(),
            "interdiff rebase produced conflicts; tree contains conflict markers"
        );
    }

    let validate = repo
        .checkout_options(gix::worktree::stack::state::attributes::Source::IdMapping)?
        .validate;
    let rebased_id = outcome.tree.write(|tree| -> anyhow::Result<_> {
        for entry in &tree.entries {
            limits.deadline.check()?;
            gix::validate::path::component(
                entry.filename.as_ref(),
                entry
                    .mode
                    .is_link()
                    .then_some(gix::validate::path::component::Mode::Symlink),
                validate,
            )?;
            anyhow::ensure!(
                entry.mode.is_commit() || repo.has_object(entry.oid),
                "missing object {}",
                entry.oid
            );
        }
        Ok(repo.write_object(tree)?.detach())
    })?;
    limits.deadline.check()?;
    Ok(repo.find_tree(rebased_id)?)
}
