use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, Read};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gix::objs::{Find as _, FindHeader as _, Write as _};

use knot_storage::{
    ByteSource, Filter, ObjectStore, ObjectType, PackBudget, ReadLimit, StorageError, TreeDepth,
};
use knot_types::{Oid, RepoPath, UnixSeconds};

pub use knot_reads::{
    Commit, CommitChangeId, CommitOid, CommitRange, EntryKind, Identity, MAX_TREE_DEPTH, Peeled,
    StorageObjects, Tree, TreeEntry, TreeOid, map_kind,
};
use knot_reads::{object_kind, object_type};

use crate::error::{GitError, SelectionLimit};
use crate::repo::Repo;

#[derive(Debug, Clone, Copy)]
pub struct Wants<'a>(&'a [Oid]);

#[derive(Debug, Clone, Copy)]
pub struct Haves<'a>(&'a [Oid]);

#[derive(Debug, Clone, Copy)]
pub struct ShallowCommits<'a>(&'a [Oid]);

impl<'a> Wants<'a> {
    pub fn new(oids: &'a [Oid]) -> Self {
        Self(oids)
    }

    pub fn as_slice(self) -> &'a [Oid] {
        self.0
    }
}

impl<'a> Haves<'a> {
    pub fn new(oids: &'a [Oid]) -> Self {
        Self(oids)
    }

    pub fn as_slice(self) -> &'a [Oid] {
        self.0
    }
}

impl<'a> ShallowCommits<'a> {
    pub fn new(oids: &'a [Oid]) -> Self {
        Self(oids)
    }

    pub fn as_slice(self) -> &'a [Oid] {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileChange {
    Added {
        path: RepoPath,
        oid: Oid,
    },
    Deleted {
        path: RepoPath,
        oid: Oid,
    },
    Modified {
        path: RepoPath,
        old: Oid,
        new: Oid,
    },
    Renamed {
        from: RepoPath,
        to: RepoPath,
        old: Oid,
        new: Oid,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub commits: Vec<Oid>,
    pub changes: Vec<FileChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommitDepth(u32);

impl CommitDepth {
    pub const fn new(depth: u32) -> Self {
        Self(depth)
    }

    const fn deeper(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Deepen {
    pub depth: Option<CommitDepth>,
    pub since: Option<UnixSeconds>,
    pub not: Vec<Oid>,
    pub relative: bool,
}

impl Deepen {
    pub fn is_shallow_request(&self) -> bool {
        self.depth.is_some() || self.since.is_some() || !self.not.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShallowPlan {
    pub commits: Vec<Oid>,
    pub shallow: Vec<Oid>,
    pub unshallow: Vec<Oid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackSelection {
    pub send: Vec<Oid>,
    pub client_has: HashSet<Oid>,
}

#[derive(Clone, Copy)]
pub(crate) struct Accumulator {
    budget: PackBudget,
    count: usize,
    deadline: Option<Instant>,
}

impl Accumulator {
    pub(crate) fn new(budget: PackBudget) -> Self {
        Self {
            budget,
            count: 0,
            deadline: budget.stall().map(|stall| Instant::now() + stall),
        }
    }

    pub(crate) fn tick(&mut self) -> Result<(), GitError> {
        self.count += 1;
        if self.count > self.budget.max_objects().get() {
            return Err(GitError::Selection(SelectionLimit::Objects));
        }
        advance_stall(&mut self.deadline, self.budget.stall())
    }
}

fn advance_stall(deadline: &mut Option<Instant>, stall: Option<Duration>) -> Result<(), GitError> {
    if let (Some(deadline), Some(stall)) = (deadline.as_mut(), stall) {
        let now = Instant::now();
        if now >= *deadline {
            return Err(GitError::Selection(SelectionLimit::Time));
        }
        *deadline = now + stall;
    }
    Ok(())
}

const MAX_LOOSE_HEADER: usize = 64;

const PARALLEL_SELECT_MIN: usize = 4096;

struct SharedAccumulator<'a> {
    counter: &'a AtomicUsize,
    max_objects: usize,
    stall: Option<Duration>,
    deadline: Option<Instant>,
}

impl<'a> SharedAccumulator<'a> {
    fn new(counter: &'a AtomicUsize, budget: &PackBudget) -> Self {
        Self {
            counter,
            max_objects: budget.max_objects().get(),
            stall: budget.stall(),
            deadline: budget.stall().map(|stall| Instant::now() + stall),
        }
    }

    fn tick(&mut self) -> Result<(), GitError> {
        let count = self.counter.fetch_add(1, Ordering::Relaxed) + 1;
        if count > self.max_objects {
            return Err(GitError::Selection(SelectionLimit::Objects));
        }
        advance_stall(&mut self.deadline, self.stall)
    }
}

fn loose_object_path(objects_dir: &Path, oid: Oid) -> PathBuf {
    let hex = oid.to_hex();
    let (shard, rest) = hex.split_at(2);
    objects_dir.join(shard).join(rest)
}

pub(crate) fn signature(identity: &Identity) -> gix::actor::Signature {
    let clean = |raw: &str| raw.replace(['<', '>'], "").trim().to_string();
    gix::actor::Signature {
        name: clean(identity.name.as_str()).into(),
        email: clean(identity.email.as_str()).into(),
        time: gix::date::Time {
            seconds: identity.time.get(),
            offset: identity.offset_seconds,
        },
    }
}

reads_delegates! {
    find_commit(oid: CommitOid) -> Commit,
    find_tree(oid: TreeOid) -> Tree,
    read_blob(oid: Oid) -> Vec<u8>,
    peeled_target(oid: Oid) -> Option<Oid>,
}
impl Repo {
    fn load_object(&self, oid: Oid) -> Result<gix::Object<'_>, GitError> {
        #[cfg(feature = "instrument")]
        crate::instrument::record_read();
        match self.git().try_find_object(oid.object_id()) {
            Ok(Some(object)) => Ok(object),
            Ok(None) => Err(GitError::ObjectNotFound(oid)),
            Err(error) => Err(GitError::Corrupt {
                oid,
                message: error.to_string(),
            }),
        }
    }

    pub fn blob_size(&self, oid: Oid) -> Result<u64, GitError> {
        match self.git().try_find_header(oid.object_id()) {
            Ok(Some(header)) if header.kind() == gix::object::Kind::Blob => Ok(header.size()),
            Ok(Some(header)) => Err(GitError::ObjectType {
                oid,
                expected: ObjectType::Blob,
                actual: object_type(header.kind()),
            }),
            Ok(None) => Err(GitError::ObjectNotFound(oid)),
            Err(error) => Err(GitError::Corrupt {
                oid,
                message: error.to_string(),
            }),
        }
    }

    fn loose_object_path(&self, oid: Oid) -> PathBuf {
        loose_object_path(&self.objects_dir(), oid)
    }

    pub fn remove_loose_object(&self, oid: Oid) -> Result<(), GitError> {
        match std::fs::remove_file(self.loose_object_path(oid)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(GitError::RemoveObject {
                oid,
                message: error.to_string(),
            }),
        }
    }

    pub fn object_store(&self) -> RepoObjects {
        RepoObjects::new(self.git().objects.clone(), self.objects_dir())
    }

    fn graph_tree_and_parents(&self, commit: Oid) -> Option<(gix::ObjectId, Vec<gix::ObjectId>)> {
        let graph = self.commit_graph()?;
        let node = graph.commit_by_id(commit.object_id())?;
        let tree = node.root_tree_id().to_owned();
        let parents = node
            .iter_parents()
            .filter_map(Result::ok)
            .map(|position| graph.commit_at(position).id().to_owned())
            .collect();
        Some((tree, parents))
    }

    pub(crate) fn commit_tree(&self, commit: CommitOid) -> Result<gix::ObjectId, GitError> {
        self.reads()
            .commit_tree(commit)
            .map(TreeOid::object_id)
            .map_err(GitError::from)
    }

    pub fn diff(&self, range: CommitRange) -> Result<Vec<FileChange>, GitError> {
        let old_tree_oid = self.commit_tree(self.peel_to_commit(range.base)?)?;
        let new_tree_oid = self.commit_tree(self.peel_to_commit(range.head)?)?;
        let old_tree = self
            .load_object(Oid::from(old_tree_oid))?
            .try_into_tree()
            .map_err(|error| GitError::Backend(error.to_string()))?;
        let new_tree = self
            .load_object(Oid::from(new_tree_oid))?
            .try_into_tree()
            .map_err(|error| GitError::Backend(error.to_string()))?;

        let mut changes = Vec::new();
        let mut emptied = std::collections::HashMap::new();
        old_tree
            .changes()
            .map_err(|error| GitError::Backend(error.to_string()))?
            .for_each_to_obtain_tree(&new_tree, |change| {
                use gix::object::tree::diff::Change;
                let tree_path = |location: &gix::bstr::BStr| {
                    RepoPath::new(location.to_string())
                        .map_err(|error| GitError::Decode(error.to_string()))
                        .map_err(gix_error::Error::from_error)
                };
                // folders show up as their own entries, but only files are changes, the walk
                // reports what's inside them separately
                let only_folders = match &change {
                    Change::Addition { entry_mode, .. }
                    | Change::Deletion { entry_mode, .. }
                    | Change::Rewrite { entry_mode, .. } => entry_mode.is_tree(),
                    Change::Modification {
                        previous_entry_mode,
                        entry_mode,
                        ..
                    } => previous_entry_mode.is_tree() && entry_mode.is_tree(),
                };
                if only_folders {
                    if let Change::Deletion { location, id, .. } = &change {
                        emptied.insert(tree_path(location)?, Oid::from(id.detach()));
                    }
                    return Ok(ControlFlow::Continue(()));
                }
                let mapped = match change {
                    Change::Addition { location, id, .. } => FileChange::Added {
                        path: tree_path(location)?,
                        oid: Oid::from(id.detach()),
                    },
                    Change::Deletion { location, id, .. } => FileChange::Deleted {
                        path: tree_path(location)?,
                        oid: Oid::from(id.detach()),
                    },
                    // a file that became a folder is gone, what's in the folder comes as additions
                    Change::Modification {
                        location,
                        entry_mode,
                        previous_id,
                        ..
                    } if entry_mode.is_tree() => FileChange::Deleted {
                        path: tree_path(location)?,
                        oid: Oid::from(previous_id.detach()),
                    },
                    Change::Modification {
                        location,
                        previous_id,
                        id,
                        ..
                    } => FileChange::Modified {
                        path: tree_path(location)?,
                        old: Oid::from(previous_id.detach()),
                        new: Oid::from(id.detach()),
                    },
                    Change::Rewrite {
                        source_location,
                        location,
                        source_id,
                        id,
                        ..
                    } => FileChange::Renamed {
                        from: tree_path(source_location)?,
                        to: tree_path(location)?,
                        old: Oid::from(source_id.detach()),
                        new: Oid::from(id.detach()),
                    },
                };
                changes.push(mapped);
                Ok::<_, gix::Error>(ControlFlow::Continue(()))
            })
            .map_err(|error| GitError::Backend(error.to_string()))?;
        // a folder that became a file comes out as the folder's deletion plus the file's
        // addition, which only makes sense together as one change to that path
        Ok(changes
            .into_iter()
            .map(|change| match change {
                FileChange::Added { path, oid } => match emptied.get(&path) {
                    Some(folder) => FileChange::Modified {
                        path,
                        old: *folder,
                        new: oid,
                    },
                    None => FileChange::Added { path, oid },
                },
                change => change,
            })
            .collect())
    }

    pub fn compare(&self, range: CommitRange) -> Result<Comparison, GitError> {
        let commits = self.rev_list(Wants::new(&[range.head]), Haves::new(&[range.base]))?;
        let changes = self.diff(range)?;
        Ok(Comparison { commits, changes })
    }

    pub(crate) fn peel(&self, oid: gix::ObjectId, tags: &mut Vec<Oid>) -> Result<Peeled, GitError> {
        self.reads()
            .peel(Oid::from(oid), tags)
            .map_err(GitError::from)
    }

    pub(crate) fn commit_tree_and_parents(
        &self,
        commit: Oid,
    ) -> Result<(gix::ObjectId, Vec<gix::ObjectId>), GitError> {
        if let Some(found) = self.graph_tree_and_parents(commit) {
            return Ok(found);
        }
        let object = self.load_object(commit)?;
        let actual = object.kind;
        let commit_object = object.try_into_commit().map_err(|_| GitError::ObjectType {
            oid: commit,
            expected: ObjectType::Commit,
            actual: object_type(actual),
        })?;
        let tree = commit_object
            .tree_id()
            .map_err(|error| GitError::Decode(error.to_string()))?
            .detach();
        let parents = commit_object.parent_ids().map(|id| id.detach()).collect();
        Ok((tree, parents))
    }

    fn blob_kept(&self, oid: gix::ObjectId, filter: Filter) -> Result<bool, GitError> {
        match filter {
            Filter::None | Filter::TreeDepth(_) => Ok(true),
            Filter::BlobNone => Ok(false),
            Filter::BlobLimit(limit) => {
                let header = self
                    .git()
                    .try_find_header(oid)
                    .map_err(|error| GitError::Corrupt {
                        oid: Oid::from(oid),
                        message: error.to_string(),
                    })?
                    .ok_or(GitError::ObjectNotFound(Oid::from(oid)))?;
                Ok(header.size() < limit)
            }
        }
    }

    fn scan_tree(
        &self,
        tree: gix::ObjectId,
        seen: &mut HashSet<gix::ObjectId>,
        emit: &mut dyn FnMut(Oid),
        filter: Filter,
        nesting: usize,
        accumulator: &mut Accumulator,
    ) -> Result<(), GitError> {
        if nesting == 0 {
            return Err(GitError::DepthExceeded("tree nesting"));
        }
        if !seen.insert(tree) {
            return Ok(());
        }
        emit(Oid::from(tree));
        accumulator.tick()?;
        if tree == gix::ObjectId::empty_tree(self.git().object_hash()) {
            return Ok(());
        }
        let object = self.load_object(Oid::from(tree))?;
        let decoded = object
            .try_into_tree()
            .map_err(|error| GitError::Decode(error.to_string()))?;
        let decoded = decoded
            .decode()
            .map_err(|error| GitError::Decode(error.to_string()))?;
        decoded.entries.iter().try_for_each(|entry| {
            let oid = entry.oid.to_owned();
            match entry.mode.kind() {
                gix::objs::tree::EntryKind::Tree => {
                    self.scan_tree(oid, seen, emit, filter, nesting - 1, accumulator)
                }
                gix::objs::tree::EntryKind::Commit => Ok(()),
                _ => {
                    if !seen.contains(&oid) && self.blob_kept(oid, filter)? {
                        seen.insert(oid);
                        emit(Oid::from(oid));
                        accumulator.tick()?;
                    }
                    Ok(())
                }
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn scan_tree_depth(
        &self,
        tree: gix::ObjectId,
        remaining: TreeDepth,
        seen: &mut HashSet<gix::ObjectId>,
        expanded: &mut HashMap<gix::ObjectId, TreeDepth>,
        emit: &mut dyn FnMut(Oid),
        nesting: usize,
        accumulator: &mut Accumulator,
    ) -> Result<(), GitError> {
        if nesting == 0 {
            return Err(GitError::DepthExceeded("tree nesting"));
        }
        if remaining.is_exhausted() {
            return Ok(());
        }
        if expanded
            .get(&tree)
            .is_some_and(|deepest| *deepest >= remaining)
        {
            return Ok(());
        }
        expanded.insert(tree, remaining);
        if seen.insert(tree) {
            emit(Oid::from(tree));
            accumulator.tick()?;
        }
        if tree == gix::ObjectId::empty_tree(self.git().object_hash()) {
            return Ok(());
        }
        let object = self.load_object(Oid::from(tree))?;
        let decoded = object
            .try_into_tree()
            .map_err(|error| GitError::Decode(error.to_string()))?;
        let decoded = decoded
            .decode()
            .map_err(|error| GitError::Decode(error.to_string()))?;
        let next = remaining.shallower();
        decoded.entries.iter().try_for_each(|entry| {
            let oid = entry.oid.to_owned();
            match entry.mode.kind() {
                gix::objs::tree::EntryKind::Tree => {
                    self.scan_tree_depth(oid, next, seen, expanded, emit, nesting - 1, accumulator)
                }
                gix::objs::tree::EntryKind::Commit => Ok(()),
                _ => {
                    if !next.is_exhausted() && seen.insert(oid) {
                        emit(Oid::from(oid));
                        accumulator.tick()?;
                    }
                    Ok(())
                }
            }
        })
    }

    fn scan_root_tree(
        &self,
        tree: gix::ObjectId,
        seen: &mut HashSet<gix::ObjectId>,
        expanded: &mut HashMap<gix::ObjectId, TreeDepth>,
        emit: &mut dyn FnMut(Oid),
        filter: Filter,
        accumulator: &mut Accumulator,
    ) -> Result<(), GitError> {
        match filter {
            Filter::TreeDepth(max) => {
                self.scan_tree_depth(tree, max, seen, expanded, emit, MAX_TREE_DEPTH, accumulator)
            }
            _ => self.scan_tree(tree, seen, emit, filter, MAX_TREE_DEPTH, accumulator),
        }
    }

    fn scan_tree_shared(
        &self,
        tree: gix::ObjectId,
        seen: &scc::HashSet<gix::ObjectId>,
        out: &mut Vec<Oid>,
        nesting: usize,
        accumulator: &mut SharedAccumulator,
    ) -> Result<(), GitError> {
        if nesting == 0 {
            return Err(GitError::DepthExceeded("tree nesting"));
        }
        if seen.insert_sync(tree).is_err() {
            return Ok(());
        }
        out.push(Oid::from(tree));
        accumulator.tick()?;
        if tree == gix::ObjectId::empty_tree(self.git().object_hash()) {
            return Ok(());
        }
        let object = self.load_object(Oid::from(tree))?;
        let decoded = object
            .try_into_tree()
            .map_err(|error| GitError::Decode(error.to_string()))?;
        let decoded = decoded
            .decode()
            .map_err(|error| GitError::Decode(error.to_string()))?;
        decoded.entries.iter().try_for_each(|entry| {
            let oid = entry.oid.to_owned();
            match entry.mode.kind() {
                gix::objs::tree::EntryKind::Tree => {
                    self.scan_tree_shared(oid, seen, out, nesting - 1, accumulator)
                }
                gix::objs::tree::EntryKind::Commit => Ok(()),
                _ => {
                    if seen.insert_sync(oid).is_ok() {
                        out.push(Oid::from(oid));
                        accumulator.tick()?;
                    }
                    Ok(())
                }
            }
        })
    }

    fn scan_send_trees(
        &self,
        send: &[(Oid, gix::ObjectId, Vec<gix::ObjectId>)],
        seen: HashSet<gix::ObjectId>,
        mut out: Vec<Oid>,
        budget: PackBudget,
    ) -> Result<Vec<Oid>, GitError> {
        let seen: scc::HashSet<gix::ObjectId> = seen.into_iter().collect();
        let counter = AtomicUsize::new(out.len());
        let path = self.path().to_owned();
        let scan_batch =
            |batch: &[(Oid, gix::ObjectId, Vec<gix::ObjectId>)]| -> Result<Vec<Oid>, GitError> {
                let local = Repo::open(&path)?;
                let mut accumulator = SharedAccumulator::new(&counter, &budget);
                batch.iter().try_fold(
                    Vec::new(),
                    |mut acc, (commit, tree, _)| -> Result<Vec<Oid>, GitError> {
                        if seen.insert_sync(commit.object_id()).is_ok() {
                            acc.push(*commit);
                        }
                        local.scan_tree_shared(
                            *tree,
                            &seen,
                            &mut acc,
                            MAX_TREE_DEPTH,
                            &mut accumulator,
                        )?;
                        Ok(acc)
                    },
                )
            };
        out.extend(knot_resource::map_chunks(send, scan_batch)?);
        Ok(out)
    }
    fn collect_tree(
        &self,
        tree: Oid,
        seen: &mut HashSet<gix::ObjectId>,
        expanded: &mut HashMap<gix::ObjectId, TreeDepth>,
        emit: &mut dyn FnMut(Oid),
        filter: Filter,
        accumulator: &mut Accumulator,
    ) -> Result<(), GitError> {
        match filter {
            Filter::TreeDepth(max) => self.scan_tree_depth(
                tree.object_id(),
                max.deeper(),
                seen,
                expanded,
                emit,
                MAX_TREE_DEPTH,
                accumulator,
            ),
            _ => self.scan_tree(
                tree.object_id(),
                seen,
                emit,
                filter,
                MAX_TREE_DEPTH,
                accumulator,
            ),
        }
    }
    fn collect_blob(
        &self,
        blob: Oid,
        seen: &mut HashSet<gix::ObjectId>,
        emit: &mut dyn FnMut(Oid),
        accumulator: &mut Accumulator,
    ) -> Result<(), GitError> {
        if seen.insert(blob.object_id()) {
            emit(blob);
            accumulator.tick()?;
        }
        Ok(())
    }

    fn collect_object(
        &self,
        oid: Oid,
        seen: &mut HashSet<gix::ObjectId>,
        expanded: &mut HashMap<gix::ObjectId, TreeDepth>,
        emit: &mut dyn FnMut(Oid),
        filter: Filter,
        accumulator: &mut Accumulator,
    ) -> Result<(), GitError> {
        match self.load_object(oid)?.kind {
            gix::object::Kind::Tree => {
                self.collect_tree(oid, seen, expanded, emit, filter, accumulator)
            }
            _ => self.collect_blob(oid, seen, emit, accumulator),
        }
    }

    pub(crate) fn commit_time(&self, commit: gix::ObjectId) -> Result<UnixSeconds, GitError> {
        if let Some(node) = self
            .commit_graph()
            .and_then(|graph| graph.commit_by_id(commit))
        {
            return Ok(UnixSeconds::new(node.committer_timestamp() as i64));
        }
        let object = self.load_object(Oid::from(commit))?;
        let actual = object.kind;
        let commit_object = object.try_into_commit().map_err(|_| GitError::ObjectType {
            oid: Oid::from(commit),
            expected: ObjectType::Commit,
            actual: object_type(actual),
        })?;
        let time = commit_object
            .committer()
            .map_err(|error| GitError::Decode(error.to_string()))?
            .time()
            .map_err(|error| GitError::Decode(error.to_string()))?;
        Ok(UnixSeconds::new(time.seconds))
    }

    pub fn shallow_scan(
        &self,
        wants: Wants<'_>,
        deepen: &Deepen,
        client_shallow: ShallowCommits<'_>,
    ) -> Result<ShallowPlan, GitError> {
        let want_commits: Vec<gix::ObjectId> = wants
            .as_slice()
            .iter()
            .map(|want| self.peel(want.object_id(), &mut Vec::new()))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter_map(|peeled| match peeled {
                Peeled::Commit(commit) => Some(commit.object_id()),
                Peeled::Tree(_) | Peeled::Blob(_) => None,
            })
            .collect();

        let excluded: HashSet<gix::ObjectId> = if deepen.not.is_empty() {
            HashSet::new()
        } else {
            self.rev_list(Wants::new(&deepen.not), Haves::new(&[]))?
                .into_iter()
                .map(Oid::object_id)
                .collect()
        };

        let drop = |oid: gix::ObjectId, depth: CommitDepth| -> Result<bool, GitError> {
            if excluded.contains(&oid) {
                return Ok(true);
            }
            if let Some(max) = deepen.depth
                && depth > max
            {
                return Ok(true);
            }
            if let Some(since) = deepen.since
                && self.commit_time(oid)? < since
            {
                return Ok(true);
            }
            Ok(false)
        };

        let grafts = self.shallow_grafts()?;
        let mut min_depth: HashMap<gix::ObjectId, CommitDepth> = HashMap::new();
        let mut parents_of: HashMap<gix::ObjectId, Vec<gix::ObjectId>> = HashMap::new();
        let mut queue: VecDeque<(gix::ObjectId, CommitDepth)> = want_commits
            .iter()
            .map(|commit| (*commit, CommitDepth::new(1)))
            .collect();
        if deepen.relative {
            client_shallow
                .as_slice()
                .iter()
                .for_each(|oid| queue.push_back((oid.object_id(), CommitDepth::new(0))));
        }
        while let Some((commit, depth)) = queue.pop_front() {
            if drop(commit, depth)? {
                continue;
            }
            if min_depth.get(&commit).is_some_and(|seen| *seen <= depth) {
                continue;
            }
            min_depth.insert(commit, depth);
            let (_, parents) = self.commit_tree_and_parents(Oid::from(commit))?;
            if !grafts.contains(&commit) {
                parents
                    .iter()
                    .for_each(|parent| queue.push_back((*parent, depth.deeper())));
            }
            parents_of.insert(commit, parents);
        }

        let included: HashSet<gix::ObjectId> = min_depth.keys().copied().collect();
        let boundary: HashSet<gix::ObjectId> = included
            .iter()
            .filter(|commit| {
                parents_of
                    .get(*commit)
                    .is_some_and(|parents| parents.iter().any(|parent| !included.contains(parent)))
            })
            .copied()
            .collect();

        let commits: Vec<Oid> = min_depth.keys().map(|oid| Oid::from(*oid)).collect();
        let shallow: Vec<Oid> = boundary.iter().map(|oid| Oid::from(*oid)).collect();
        let unshallow: Vec<Oid> = client_shallow
            .as_slice()
            .iter()
            .filter(|oid| {
                min_depth.contains_key(&oid.object_id()) && !boundary.contains(&oid.object_id())
            })
            .copied()
            .collect();
        Ok(ShallowPlan {
            commits,
            shallow,
            unshallow,
        })
    }

    pub fn select_shallow_objects(
        &self,
        wants: Wants,
        commits: ShallowCommits,
        haves: Haves,
        filter: Filter,
        budget: PackBudget,
    ) -> Result<PackSelection, GitError> {
        let wants = wants.as_slice();
        let commits = commits.as_slice();
        let haves = haves.as_slice();
        let mut accumulator = Accumulator::new(budget);
        let mut seen: HashSet<gix::ObjectId> = HashSet::new();
        let mut expanded: HashMap<gix::ObjectId, TreeDepth> = HashMap::new();
        let mut have_commits: Vec<gix::ObjectId> = Vec::new();
        haves
            .iter()
            .filter(|have| self.contains(**have))
            .try_for_each(|have| -> Result<(), GitError> {
                match self.peel(have.object_id(), &mut Vec::new())? {
                    Peeled::Commit(commit) => {
                        have_commits.push(commit.object_id());
                        let tree = self.commit_tree(commit)?;
                        self.scan_tree(
                            tree,
                            &mut seen,
                            &mut |_| {},
                            Filter::None,
                            MAX_TREE_DEPTH,
                            &mut accumulator,
                        )
                    }
                    Peeled::Tree(tree) => self.collect_tree(
                        tree.oid(),
                        &mut seen,
                        &mut expanded,
                        &mut |_| {},
                        Filter::None,
                        &mut accumulator,
                    ),
                    Peeled::Blob(blob) => {
                        self.collect_blob(blob, &mut seen, &mut |_| {}, &mut accumulator)
                    }
                }
            })?;
        let client_has: HashSet<Oid> = seen
            .iter()
            .copied()
            .chain(have_commits)
            .map(Oid::from)
            .collect();

        let mut want_tags = Vec::new();
        wants.iter().try_for_each(|want| -> Result<(), GitError> {
            self.peel(want.object_id(), &mut want_tags).map(|_| ())
        })?;

        let mut out: Vec<Oid> = Vec::new();
        want_tags
            .iter()
            .try_for_each(|tag| -> Result<(), GitError> {
                if seen.insert(tag.object_id()) {
                    out.push(*tag);
                    accumulator.tick()?;
                }
                Ok(())
            })?;
        commits
            .iter()
            .try_for_each(|commit| -> Result<(), GitError> {
                if seen.insert(commit.object_id()) {
                    out.push(*commit);
                    accumulator.tick()?;
                }
                let (tree, _) = self.commit_tree_and_parents(*commit)?;
                self.scan_root_tree(
                    tree,
                    &mut seen,
                    &mut expanded,
                    &mut |oid| out.push(oid),
                    filter,
                    &mut accumulator,
                )
            })?;
        Ok(PackSelection {
            send: out,
            client_has,
        })
    }

    pub fn select_pack_objects(&self, wants: Wants, haves: Haves) -> Result<Vec<Oid>, GitError> {
        self.select_pack_objects_filtered(wants, haves, Filter::None, PackBudget::unbounded())
            .map(|selection| selection.send)
    }

    pub fn clone_roots(&self, wants: &[Oid], budget: PackBudget) -> Result<Vec<Oid>, GitError> {
        let mut accumulator = Accumulator::new(budget);
        let mut want_tags = Vec::new();
        let mut want_commits = Vec::new();
        let mut want_direct = Vec::new();
        wants.iter().try_for_each(|want| -> Result<(), GitError> {
            match self.peel(want.object_id(), &mut want_tags)? {
                Peeled::Commit(commit) => want_commits.push(commit.oid()),
                Peeled::Tree(tree) => want_direct.push(tree.oid()),
                Peeled::Blob(blob) => want_direct.push(blob),
            }
            Ok(())
        })?;
        let commits =
            self.rev_list_each(Wants::new(&want_commits), Haves::new(&[]), &mut accumulator)?;
        Ok(want_tags
            .into_iter()
            .chain(commits)
            .chain(want_direct)
            .collect())
    }

    pub fn reachable_commits(
        &self,
        tips: &[Oid],
        budget: PackBudget,
    ) -> Result<HashSet<Oid>, GitError> {
        let mut accumulator = Accumulator::new(budget);
        let commits: Vec<Oid> = self
            .peel_to_commits(tips.iter().copied())?
            .into_iter()
            .map(Oid::from)
            .collect();
        Ok(self
            .rev_list_each(Wants::new(&commits), Haves::new(&[]), &mut accumulator)?
            .into_iter()
            .collect())
    }

    fn peel_to_commits(
        &self,
        oids: impl Iterator<Item = Oid>,
    ) -> Result<Vec<gix::ObjectId>, GitError> {
        oids.map(|oid| self.peel(oid.object_id(), &mut Vec::new()))
            .filter_map(|peeled| match peeled {
                Ok(Peeled::Commit(commit)) => Some(Ok(commit.object_id())),
                Ok(Peeled::Tree(_)) | Ok(Peeled::Blob(_)) => None,
                Err(error) => Some(Err(error)),
            })
            .collect()
    }

    pub fn wants_satisfied_by(&self, wants: Wants, haves: Haves) -> Result<bool, GitError> {
        let wants = wants.as_slice();
        let haves = haves.as_slice();
        let commons: HashSet<gix::ObjectId> = self
            .peel_to_commits(haves.iter().copied().filter(|have| self.contains(*have)))?
            .into_iter()
            .collect();
        if commons.is_empty() {
            return Ok(false);
        }
        let oldest = commons
            .iter()
            .map(|commit| self.commit_time(*commit))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .min()
            .unwrap_or(UnixSeconds::new(i64::MIN));
        let grafts = self.shallow_grafts()?;

        let reaches_a_common = |want: gix::ObjectId| -> Result<bool, GitError> {
            let mut seen: HashSet<gix::ObjectId> = HashSet::new();
            let mut queue: VecDeque<gix::ObjectId> = VecDeque::from([want]);
            while let Some(commit) = queue.pop_front() {
                if commons.contains(&commit) {
                    return Ok(true);
                }
                if !seen.insert(commit) || grafts.contains(&commit) {
                    continue;
                }
                if self.commit_time(commit)? < oldest {
                    continue;
                }
                let (_, parents) = self.commit_tree_and_parents(Oid::from(commit))?;
                queue.extend(parents);
            }
            Ok(false)
        };

        self.peel_to_commits(wants.iter().copied())?
            .into_iter()
            .try_fold(true, |all, want| Ok(all && reaches_a_common(want)?))
    }

    pub fn select_pack_objects_filtered(
        &self,
        wants: Wants,
        haves: Haves,
        filter: Filter,
        budget: PackBudget,
    ) -> Result<PackSelection, GitError> {
        self.select_pack_objects_inner(wants, haves, &[], filter, budget)
    }

    pub fn select_pack_objects_client_shallow(
        &self,
        wants: Wants,
        haves: Haves,
        client_shallow: ShallowCommits<'_>,
        filter: Filter,
        budget: PackBudget,
    ) -> Result<PackSelection, GitError> {
        self.select_pack_objects_inner(wants, haves, client_shallow.as_slice(), filter, budget)
    }

    fn select_pack_objects_inner(
        &self,
        wants: Wants,
        haves: Haves,
        client_shallow: &[Oid],
        filter: Filter,
        budget: PackBudget,
    ) -> Result<PackSelection, GitError> {
        let wants = wants.as_slice();
        let haves = haves.as_slice();
        let mut accumulator = Accumulator::new(budget);
        let mut expanded: HashMap<gix::ObjectId, TreeDepth> = HashMap::new();
        let mut want_tags = Vec::new();
        let mut want_commits = Vec::new();
        let mut want_direct = Vec::new();
        wants.iter().try_for_each(|want| -> Result<(), GitError> {
            match self.peel(want.object_id(), &mut want_tags)? {
                Peeled::Commit(commit) => want_commits.push(commit.oid()),
                Peeled::Tree(tree) => want_direct.push(tree.oid()),
                Peeled::Blob(blob) => want_direct.push(blob),
            }
            Ok(())
        })?;

        let mut have_tags = Vec::new();
        let mut have_commits = Vec::new();
        let mut have_direct = Vec::new();
        haves
            .iter()
            .filter(|have| self.contains(**have))
            .try_for_each(|have| -> Result<(), GitError> {
                match self.peel(have.object_id(), &mut have_tags)? {
                    Peeled::Commit(commit) => have_commits.push(commit.oid()),
                    Peeled::Tree(tree) => have_direct.push(tree.oid()),
                    Peeled::Blob(blob) => have_direct.push(blob),
                }
                Ok(())
            })?;

        let grafts = self.shallow_grafts()?;
        let with_grafted_parents =
            |commit: Oid| -> Result<(Oid, gix::ObjectId, Vec<gix::ObjectId>), GitError> {
                let (tree, parents) = self.commit_tree_and_parents(commit)?;
                let parents = match grafts.contains(&commit.object_id()) {
                    true => Vec::new(),
                    false => parents,
                };
                Ok((commit, tree, parents))
            };
        let send: Vec<(Oid, gix::ObjectId, Vec<gix::ObjectId>)> = if client_shallow.is_empty() {
            self.rev_list_each(
                Wants::new(&want_commits),
                Haves::new(&have_commits),
                &mut accumulator,
            )?
            .into_iter()
            .map(with_grafted_parents)
            .collect::<Result<_, _>>()?
        } else {
            self.send_commits_client_shallow(
                &want_commits,
                &have_commits,
                client_shallow,
                &grafts,
                &mut accumulator,
            )?
        };
        let send_set: HashSet<gix::ObjectId> = send
            .iter()
            .map(|(commit, _, _)| commit.object_id())
            .collect();

        let mut uninteresting: HashSet<gix::ObjectId> =
            have_tags.iter().map(|tag| tag.object_id()).collect();
        let boundary_commits: Vec<gix::ObjectId> = have_commits
            .iter()
            .map(|commit| commit.object_id())
            .chain(
                send.iter()
                    .flat_map(|(_, _, parents)| parents.iter().copied())
                    .filter(|parent| !send_set.contains(parent)),
            )
            .collect();
        boundary_commits
            .iter()
            .try_for_each(|commit| -> Result<(), GitError> {
                let (tree, _) = self.commit_tree_and_parents(Oid::from(*commit))?;
                self.scan_tree(
                    tree,
                    &mut uninteresting,
                    &mut |_| {},
                    Filter::None,
                    MAX_TREE_DEPTH,
                    &mut accumulator,
                )
            })?;
        have_direct.iter().try_for_each(|direct| {
            self.collect_object(
                *direct,
                &mut uninteresting,
                &mut expanded,
                &mut |_| {},
                Filter::None,
                &mut accumulator,
            )
        })?;
        let client_has: HashSet<Oid> = uninteresting
            .iter()
            .copied()
            .chain(boundary_commits)
            .map(Oid::from)
            .collect();

        let mut seen = uninteresting;
        let mut out: Vec<Oid> = Vec::new();
        want_tags
            .iter()
            .try_for_each(|tag| -> Result<(), GitError> {
                if seen.insert(tag.object_id()) {
                    out.push(*tag);
                    accumulator.tick()?;
                }
                Ok(())
            })?;
        if matches!(filter, Filter::None)
            && want_direct.is_empty()
            && send.len() >= PARALLEL_SELECT_MIN
        {
            out = self.scan_send_trees(&send, seen, out, accumulator.budget)?;
        } else {
            send.iter()
                .try_for_each(|(commit, tree, _)| -> Result<(), GitError> {
                    if seen.insert(commit.object_id()) {
                        out.push(*commit);
                    }
                    self.scan_root_tree(
                        *tree,
                        &mut seen,
                        &mut expanded,
                        &mut |oid| out.push(oid),
                        filter,
                        &mut accumulator,
                    )
                })?;
            want_direct.iter().try_for_each(|direct| {
                self.collect_object(
                    *direct,
                    &mut seen,
                    &mut expanded,
                    &mut |oid| out.push(oid),
                    filter,
                    &mut accumulator,
                )
            })?;
        }
        Ok(PackSelection {
            send: out,
            client_has,
        })
    }

    fn send_commits_client_shallow(
        &self,
        want_commits: &[Oid],
        have_commits: &[Oid],
        client_shallow: &[Oid],
        grafts: &HashSet<gix::ObjectId>,
        accumulator: &mut Accumulator,
    ) -> Result<Vec<(Oid, gix::ObjectId, Vec<gix::ObjectId>)>, GitError> {
        let shields: HashSet<gix::ObjectId> =
            client_shallow.iter().map(|oid| oid.object_id()).collect();
        let mut uninteresting: HashSet<gix::ObjectId> = HashSet::new();
        let mut stack: Vec<Oid> = have_commits.to_vec();
        while let Some(commit) = stack.pop() {
            if !uninteresting.insert(commit.object_id()) {
                continue;
            }
            accumulator.tick()?;
            if shields.contains(&commit.object_id()) || grafts.contains(&commit.object_id()) {
                continue;
            }
            let (_, parents) = self.commit_tree_and_parents(commit)?;
            stack.extend(parents.iter().map(|parent| Oid::from(*parent)));
        }

        let mut seen: HashSet<gix::ObjectId> = HashSet::new();
        let mut out: Vec<(Oid, gix::ObjectId, Vec<gix::ObjectId>)> = Vec::new();
        let mut stack: Vec<Oid> = want_commits.to_vec();
        while let Some(commit) = stack.pop() {
            if uninteresting.contains(&commit.object_id()) || !seen.insert(commit.object_id()) {
                continue;
            }
            accumulator.tick()?;
            let (tree, parents) = self.commit_tree_and_parents(commit)?;
            let parents = match grafts.contains(&commit.object_id()) {
                true => Vec::new(),
                false => {
                    stack.extend(parents.iter().map(|parent| Oid::from(*parent)));
                    parents
                }
            };
            out.push((commit, tree, parents));
        }
        Ok(out)
    }
}

pub struct RepoObjects {
    objects: Mutex<gix::OdbHandleArc>,
    objects_dir: PathBuf,
}

impl RepoObjects {
    fn new(objects: gix::OdbHandleArc, objects_dir: PathBuf) -> Self {
        Self {
            objects: Mutex::new(objects),
            objects_dir,
        }
    }

    fn with_handle<R>(&self, read: impl FnOnce(&gix::OdbHandleArc) -> R) -> R {
        let handle = self
            .objects
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        read(&handle)
    }

    fn loose_body(
        &self,
        oid: Oid,
    ) -> Result<Option<std::io::BufReader<flate2::read::ZlibDecoder<std::fs::File>>>, StorageError>
    {
        let mut stream = match std::fs::File::open(loose_object_path(&self.objects_dir, oid)) {
            Ok(file) => std::io::BufReader::new(flate2::read::ZlibDecoder::new(file)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(StorageError::Corruption {
                    oid,
                    message: error.to_string(),
                });
            }
        };
        let corrupt = |message: String| StorageError::Corruption { oid, message };
        let mut header = Vec::with_capacity(MAX_LOOSE_HEADER);
        stream
            .by_ref()
            .take(MAX_LOOSE_HEADER as u64)
            .read_until(0, &mut header)
            .map_err(|error| corrupt(error.to_string()))?;
        let known_kind = [&b"blob "[..], b"tree ", b"commit ", b"tag "]
            .into_iter()
            .any(|prefix| header.starts_with(prefix));
        if header.last() != Some(&0) || !known_kind {
            return Err(corrupt("loose obj header isn't normal".to_string()));
        }
        Ok(Some(stream))
    }
}

impl ObjectStore for RepoObjects {
    fn header(&self, oid: &Oid) -> Result<Option<(ObjectType, u64)>, StorageError> {
        self.with_handle(|handle| handle.try_header(&oid.object_id()))
            .map(|found| found.map(|header| (object_type(header.kind), header.size)))
            .map_err(|error| StorageError::Corruption {
                oid: *oid,
                message: error.to_string(),
            })
    }

    fn find(&self, oid: &Oid) -> Result<Option<(ObjectType, Vec<u8>)>, StorageError> {
        let mut buffer = Vec::new();
        match self.find_into(oid, &mut buffer)? {
            Some(kind) => Ok(Some((kind, buffer))),
            None => Ok(None),
        }
    }

    fn find_into(
        &self,
        oid: &Oid,
        buffer: &mut Vec<u8>,
    ) -> Result<Option<ObjectType>, StorageError> {
        buffer.clear();
        self.with_handle(|handle| handle.try_find(&oid.object_id(), buffer))
            .map_err(|error| StorageError::Corruption {
                oid: *oid,
                message: error.to_string(),
            })
            .map(|found| found.map(|data| object_type(data.kind)))
    }

    fn read(&self, oid: &Oid, limit: ReadLimit) -> Result<Option<Vec<u8>>, StorageError> {
        match limit {
            ReadLimit::ENTIRE => self.find(oid).map(|found| found.map(|(_, bytes)| bytes)),
            ReadLimit::AtMost(n) => match self.loose_body(*oid)? {
                Some(stream) => {
                    let mut buffer = Vec::new();
                    stream.take(n).read_to_end(&mut buffer).map_err(|error| {
                        StorageError::Corruption {
                            oid: *oid,
                            message: error.to_string(),
                        }
                    })?;
                    Ok(Some(buffer))
                }
                None => Ok(self.find(oid)?.map(|(_, mut bytes)| {
                    bytes.truncate(usize::try_from(n).unwrap_or(usize::MAX));
                    bytes
                })),
            },
        }
    }

    fn reader(&self, oid: &Oid) -> Result<Option<ByteSource>, StorageError> {
        match self.loose_body(*oid)? {
            Some(stream) => Ok(Some(ByteSource::new(Box::new(stream)))),
            None => Ok(self
                .find(oid)?
                .map(|(_, bytes)| ByteSource::from_vec(bytes))),
        }
    }

    fn put(&self, kind: ObjectType, bytes: &[u8]) -> Result<Oid, StorageError> {
        self.with_handle(Clone::clone)
            .write_buf(object_kind(kind), bytes)
            .map(Oid::from)
            .map_err(|error| StorageError::Backend(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;

    use knot_types::RepoDid;

    use super::*;
    use crate::Layout;

    fn seeded() -> (tempfile::TempDir, Layout, RepoDid) {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let did = RepoDid::new("did:plc:squid").unwrap();
        layout.create(&did).unwrap();
        (dir, layout, did)
    }

    fn absent_oid() -> Oid {
        Oid::from_hex("dead00000000000000000000000000000000beef").unwrap()
    }

    fn drained(store: &dyn ObjectStore, oid: &Oid, because: &str) -> Vec<u8> {
        let mut streamed = Vec::new();
        store
            .reader(oid)
            .unwrap()
            .expect(because)
            .read_to_end(&mut streamed)
            .unwrap();
        streamed
    }

    #[test]
    fn reader_streams_loose_blob_from_another_handle() {
        let (_dir, layout, did) = seeded();
        let content: Vec<u8> = (0..8192u32).map(|byte| byte as u8).collect();
        let repo = layout.open(&did).unwrap();
        let oid = Oid::from(repo.git().write_blob(&content).unwrap().detach());

        let store = layout.open(&did).unwrap().object_store();
        let streamed = drained(
            &store,
            &oid,
            "loose blob comes through using a fresh handle",
        );
        assert_eq!(streamed, content);
    }

    #[test]
    fn reader_streams_any_object_kind() {
        let (_dir, layout, did) = seeded();
        let repo = layout.open(&did).unwrap();
        let blob = repo.git().write_blob(b"seed\n").unwrap().detach();
        let tree = repo
            .git()
            .write_object(gix::objs::Tree {
                entries: vec![gix::objs::tree::Entry {
                    mode: gix::objs::tree::EntryMode::from_bytes(b"100644").unwrap(),
                    filename: "kelp".into(),
                    oid: blob,
                }],
            })
            .unwrap()
            .detach();
        let oid = Oid::from(tree);
        let streamed = drained(
            &repo.object_store(),
            &oid,
            "the trait streams objs, not just blobs",
        );
        let loaded = repo
            .object_store()
            .read(&oid, ReadLimit::ENTIRE)
            .unwrap()
            .expect("the tree should.. exist");
        assert_eq!(streamed, loaded);
        assert!(
            streamed.starts_with(b"100644 kelp\0"),
            "stream starts at the entry after loose header"
        );
    }

    #[test]
    fn corrupt_loose_object_is_a_typed_error_not_a_panic() {
        let (_dir, layout, did) = seeded();
        let repo = layout.open(&did).unwrap();
        let oid = Oid::from(
            repo.git()
                .write_blob(b"hello storage traits\n")
                .unwrap()
                .detach(),
        );
        let loose = repo.loose_object_path(oid);
        std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(&loose, b"this isn't a valid zlib object").unwrap();

        let reopened = layout.open(&did).unwrap();
        assert!(matches!(
            reopened.read_blob(oid),
            Err(GitError::Corrupt { .. })
        ));
        let store: &dyn ObjectStore = &reopened.object_store();
        assert!(matches!(
            store.header(&oid),
            Err(StorageError::Corruption { oid: found, .. }) if found == oid
        ));
        assert!(matches!(
            store.read(&oid, ReadLimit::ENTIRE),
            Err(StorageError::Corruption { oid: found, .. }) if found == oid
        ));
        assert!(matches!(
            store.read(&oid, ReadLimit::AtMost(4)),
            Err(StorageError::Corruption { oid: found, .. }) if found == oid
        ));
        assert!(matches!(
            store.reader(&oid),
            Err(StorageError::Corruption { oid: found, .. }) if found == oid
        ));
    }

    #[test]
    fn missing_object_is_not_found() {
        let (_dir, layout, did) = seeded();
        let repo = layout.open(&did).unwrap();
        let absent = absent_oid();
        assert!(matches!(
            repo.read_blob(absent),
            Err(GitError::ObjectNotFound(_))
        ));
        assert!(repo.object_store().reader(&absent).unwrap().is_none());
    }

    #[test]
    fn object_store_round_trip() {
        let (_dir, layout, did) = seeded();
        let objects = layout.open(&did).unwrap().object_store();
        let store: &dyn ObjectStore = &objects;
        let content = b"low tide exposes the reef".to_vec();

        let oid = store.put(ObjectType::Blob, &content).unwrap();
        assert!(store.contains(&oid).unwrap());
        assert_eq!(
            store.header(&oid).unwrap(),
            Some((ObjectType::Blob, content.len() as u64))
        );
        assert_eq!(
            store.read(&oid, ReadLimit::ENTIRE).unwrap(),
            Some(content.clone())
        );
        let mut buffer = b"stale bytes".to_vec();
        assert_eq!(
            store.find_into(&oid, &mut buffer).unwrap(),
            Some(ObjectType::Blob)
        );
        assert_eq!(buffer, content);
        assert_eq!(
            store.find(&oid).unwrap(),
            Some((ObjectType::Blob, content.clone()))
        );
        assert_eq!(
            store.read(&oid, ReadLimit::AtMost(8)).unwrap(),
            Some(b"low tide".to_vec())
        );
        assert_eq!(
            store.header(&oid).unwrap().map(|(_, size)| size),
            Some(content.len() as u64),
            "reading mustn't mess w/ the header's size"
        );
        let streamed = drained(store, &oid, "blob go in, blob come out");
        assert_eq!(streamed, content);

        let other = layout.open(&did).unwrap().object_store();
        assert_eq!(
            other.read(&oid, ReadLimit::ENTIRE).unwrap(),
            Some(content),
            "smth put in through store goes onto disk not just mem"
        );
    }

    #[test]
    fn object_store_missing_objects_shown_as_none() {
        let (_dir, layout, did) = seeded();
        let store: &dyn ObjectStore = &layout.open(&did).unwrap().object_store();
        let absent = absent_oid();
        assert!(!store.contains(&absent).unwrap());
        assert_eq!(store.header(&absent).unwrap(), None);
        assert_eq!(store.read(&absent, ReadLimit::ENTIRE).unwrap(), None);
        assert!(store.reader(&absent).unwrap().is_none());
        let mut buffer = b"stale bread".to_vec();
        assert_eq!(store.find_into(&absent, &mut buffer).unwrap(), None);
        assert!(buffer.is_empty(), "must clear buffer on miss");
    }

    #[test]
    fn storage_objects_returns_gix_finds() {
        let (_dir, layout, did) = seeded();
        let repo = layout.open(&did).unwrap();
        let content: &[u8] = b"storage traits returns gix reads\n";
        let gix_oid = Oid::from(repo.git().write_blob(content).unwrap().detach());
        let objects = repo.object_store();
        let oid = objects.put(ObjectType::Blob, content).unwrap();
        assert_eq!(
            oid, gix_oid,
            "putting encoded data returns same OId that gix would write too"
        );

        let adapter = StorageObjects::new(Arc::new(objects));
        let header = gix::objs::FindHeader::try_header(&adapter, &oid.object_id())
            .unwrap()
            .expect("the blob we put in has got a header");
        assert_eq!(header.kind, gix::object::Kind::Blob);
        assert_eq!(header.size, content.len() as u64);

        let mut buffer = Vec::new();
        let data = gix::objs::Find::try_find(&adapter, &oid.object_id(), &mut buffer)
            .unwrap()
            .expect("the blob we put in is findable");
        assert_eq!(data.kind, gix::object::Kind::Blob);
        assert_eq!(data.data, content);

        let absent = absent_oid();
        assert!(
            gix::objs::FindHeader::try_header(&adapter, &absent.object_id())
                .unwrap()
                .is_none()
        );
        let mut absent_buffer = Vec::new();
        assert!(
            gix::objs::Find::try_find(&adapter, &absent.object_id(), &mut absent_buffer)
                .unwrap()
                .is_none()
        );
    }
}
