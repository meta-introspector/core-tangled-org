use std::path::PathBuf;

use knot_git::Repo;
use knot_types::Oid;

use crate::{Options, bitmap, commitgraph, fsio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    PackRefs,
    ExpireReflog,
    CommitGraph,
    Repack,
    Prune,
    MultiPackIndex,
    Bitmap,
}

pub struct Snapshot {
    pub loose: Vec<(Oid, PathBuf)>,
    pub pack_count: usize,
    pub loose_refs: bool,
    pub graph_missing: bool,
    pub bitmap_missing: bool,
}

impl Snapshot {
    pub fn take(repo: &Repo, opts: &Options) -> Self {
        let objects_dir = repo.objects_dir();
        let pack_count = fsio::pack_idx_paths(&objects_dir).len();
        Self {
            loose: fsio::loose_objects(&objects_dir),
            pack_count,
            loose_refs: fsio::has_loose_refs(repo.git().git_dir()),
            graph_missing: opts.commit_graph && pack_count >= 1 && !commitgraph::exists(repo),
            bitmap_missing: opts.bitmap && pack_count == 1 && !bitmap::exists(&objects_dir),
        }
    }

    pub fn due(&self, task: Task) -> bool {
        let unpacked = !self.loose.is_empty() || self.pack_count > 1;
        let any = unpacked || self.loose_refs || self.graph_missing || self.bitmap_missing;
        match task {
            Task::PackRefs => self.loose_refs,
            Task::Repack | Task::Prune => unpacked,
            Task::ExpireReflog | Task::CommitGraph | Task::MultiPackIndex | Task::Bitmap => any,
        }
    }
}
