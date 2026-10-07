use std::path::PathBuf;

use knot_git::Repo;
use knot_types::{Oid, UnixSeconds};

use crate::{Options, bitmap, commitgraph, fsio, midx, repack};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    PackRefs,
    ExpireReflog,
    CommitGraph,
    Repack,
    FullRepack,
    MultiPackIndex,
    Bitmap,
}

pub struct Snapshot<'a> {
    repo: &'a Repo,
    opts: &'a Options,
    now: UnixSeconds,
    pub loose: Vec<(Oid, PathBuf)>,
    pub pack_count: usize,
    pub loose_refs: bool,
    pub graph_missing: bool,
    pub bitmap_missing: bool,
}

impl<'a> Snapshot<'a> {
    pub fn take(repo: &'a Repo, opts: &'a Options, now: UnixSeconds) -> Self {
        let objects_dir = repo.objects_dir();
        let pack_count = fsio::pack_idx_paths(&objects_dir).len();
        Self {
            repo,
            opts,
            now,
            loose: fsio::loose_objects(&objects_dir),
            pack_count,
            loose_refs: fsio::has_loose_refs(repo.git().git_dir()),
            graph_missing: opts.commit_graph && pack_count >= 1 && !commitgraph::exists(repo),
            bitmap_missing: opts.bitmap && bitmap::missing(&objects_dir),
        }
    }

    pub fn due(&self, task: Task) -> bool {
        let unpacked = !self.loose.is_empty() || self.pack_count > 1;
        let any = unpacked || self.loose_refs || self.graph_missing || self.bitmap_missing;
        match task {
            Task::PackRefs => self.loose_refs,
            Task::Repack => {
                self.loose.len() > self.opts.loose_threshold.get()
                    || repack::rolls_up(
                        &self.repo.objects_dir(),
                        self.repo.object_format().kind(),
                        self.opts.geometric_factor,
                    )
            }
            Task::FullRepack => {
                fsio::last_full_repack(self.repo.git().git_dir()).is_none_or(|last| {
                    self.now.get().saturating_sub(last.get())
                        >= self.opts.full_repack_interval.get().as_secs() as i64
                })
            }
            Task::MultiPackIndex => midx::is_stale(&self.repo.objects_dir()),
            Task::Bitmap => bitmap::missing(&self.repo.objects_dir()),
            Task::CommitGraph => self.repo.commit_graph_misses_a_tip().unwrap_or(true),
            Task::ExpireReflog => any,
        }
    }
}
