use std::time::Instant;

use gix::bstr::ByteSlice;
use knot_types::{Oid, RepoPath};

use crate::error::{GitError, backend};
use crate::objects::Commit;
use crate::repo::Repo;
use crate::{
    BranchInfo, CommitOid, LastCommit, LogLimit, LogSkip, PathEntry, SizedEntry, Submodule,
    TagInfo, TreeOid,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameHunk {
    pub start: u32,
    pub lines: u32,
    pub commit: Oid,
}
#[derive(Debug, thiserror::Error)]
#[error("blame computation deadline exceeded")]
struct BlameDeadline {
    // gix's transparent boxed find error forwards only this source.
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

fn allocation_limited(error: &(dyn std::error::Error + 'static)) -> bool {
    caused_by::<gix_odb::loose::find::Error>(error, |error| {
        matches!(error, gix_odb::loose::find::Error::OutOfMemory { .. })
    }) || caused_by::<gix_odb::pack::data::decode::Error>(error, |error| {
        matches!(error, gix_odb::pack::data::decode::Error::OutOfMemory)
    })
}

fn blame_error(error: impl std::error::Error + 'static, max_object_bytes: Option<u64>) -> GitError {
    if caused_by::<BlameDeadlineMarker>(&error, |_| true) {
        GitError::BlameTimedOut
    } else if let Some(limit) = max_object_bytes.filter(|_| allocation_limited(&error)) {
        GitError::BlameObjectTooLarge { limit }
    } else {
        backend(error)
    }
}

fn blame_file(
    git: &gix::Repository,
    commit: Oid,
    path: &RepoPath,
    max_object_bytes: Option<u64>,
    deadline: Option<Instant>,
) -> Result<Vec<BlameHunk>, GitError> {
    let file_path = path.as_str().as_bytes().as_bstr();
    let outcome = match deadline {
        Some(deadline) => {
            let cache = git.commit_graph_if_enabled().map_err(backend)?;
            let mut resource_cache = git.diff_resource_cache_for_tree_diff().map_err(backend)?;
            let options = gix::blame::Options {
                diff_algorithm: git.diff_algorithm().map_err(backend)?,
                rewrites: Some(gix::diff::Rewrites::default()),
                ..Default::default()
            };
            gix::blame::file(
                DeadlineObjects { git, deadline },
                commit.object_id(),
                cache,
                &mut resource_cache,
                file_path,
                options,
            )
            .map_err(|error| blame_error(error, max_object_bytes))?
        }
        None => {
            let options = gix::repository::blame_file::Options {
                rewrites: Some(gix::diff::Rewrites::default()),
                ..Default::default()
            };
            git.blame_file(file_path, commit.object_id(), options)
                .map_err(|error| blame_error(error, max_object_bytes))?
        }
    };
    Ok(outcome
        .entries
        .into_iter()
        .map(|entry| BlameHunk {
            start: entry.start_in_blamed_file + 1,
            lines: entry.len.get(),
            commit: Oid::from(entry.commit_id),
        })
        .collect())
}

reads_delegates! {
    peel_to_commit(oid: Oid) -> CommitOid,
    commits_between(base: CommitOid, head: CommitOid, limit: LogLimit) -> Vec<CommitOid>,
    log_window(start: CommitOid, skip: LogSkip, limit: LogLimit) -> (Vec<Commit>, usize),
    log_window_bounded(start: CommitOid, skip: LogSkip, limit: LogLimit) -> Vec<Commit>,
    log_past_bounded(start: CommitOid, past: CommitOid, limit: LogLimit) -> Option<Vec<Commit>>,
    merge_base(one: CommitOid, two: CommitOid) -> Option<CommitOid>,
    entry_at(commit: CommitOid, path: &RepoPath) -> Option<PathEntry>,
    tree_entries_at(commit: CommitOid, path: Option<&RepoPath>) -> Option<Vec<SizedEntry>>,
    tree_entries(tree: TreeOid) -> Vec<SizedEntry>,
    last_commits(
        start: CommitOid,
        dir: Option<&RepoPath>,
        names: &[String],
        deadline: Option<Instant>
    ) -> std::collections::HashMap<String, LastCommit>,
    submodules(commit: CommitOid) -> Vec<Submodule>,
}
impl Repo {
    pub fn resolve_revision(&self, spec: &str) -> Option<Oid> {
        if spec.is_empty() || spec.contains('\0') {
            return None;
        }
        self.git()
            .rev_parse_single(spec.as_bytes())
            .ok()
            .map(|id| Oid::from(id.detach()))
    }

    // For security purposes.
    // Without this, anyone who knows an oid can read objects from
    // a deleted branch/ unreferenced push.
    //
    // COBs and forky staging refs aren't counted ofc.
    //
    // Oh btw to that end `advertised_refs()` *isn't* what upload-pack "advertises":
    // upload-pack uses
    // `advertised_refs_for(AdvertScope::Upload)` which also omits
    // refs matching `transfer.hideRefs`/`uploadpack.hideRefs`.
    pub fn reachable_from_public(&self, target: CommitOid) -> Result<bool, GitError> {
        let tips: Vec<Oid> = self
            .advertised_refs()?
            .iter()
            .map(|record| record.target)
            .collect();
        self.reads()
            .reachable_from_public(&tips, target)
            .map_err(GitError::from)
    }

    pub fn branch_list(&self) -> Result<Vec<BranchInfo>, GitError> {
        self.branches()?
            .into_iter()
            .filter_map(|record| record.name.branch_name().map(|name| (name, record.target)))
            .map(|(name, target)| {
                self.reads()
                    .branch_tip(target)
                    .map(|tip| BranchInfo { name, tip })
                    .map_err(GitError::from)
            })
            .collect()
    }

    pub fn tag_list(&self) -> Result<Vec<TagInfo>, GitError> {
        self.tags()?
            .into_iter()
            .filter_map(|record| record.name.tag_name().map(|name| (name, record.target)))
            .map(|(name, target)| self.reads().tag_info(name, target).map_err(GitError::from))
            .collect()
    }

    pub(crate) fn root_tree(&self, commit: CommitOid) -> Result<gix::Tree<'_>, GitError> {
        let root = self.reads().commit_tree(commit).map_err(GitError::from)?;
        self.git().find_tree(root.object_id()).map_err(backend)
    }

    pub fn blame_file(&self, commit: Oid, path: &RepoPath) -> Result<Vec<BlameHunk>, GitError> {
        blame_file(self.git(), commit, path, None, None)
    }

    fn blame_repo(&self, max_object_bytes: u64) -> Result<gix::Repository, GitError> {
        gix::open_opts(
            self.path(),
            crate::repo::isolated_open_options()
                .config_overrides([format!("gitoxide.objects.allocLimit={max_object_bytes}")]),
        )
        .map_err(|error| GitError::Open {
            path: self.path().to_path_buf(),
            message: error.to_string(),
        })
    }

    pub fn blame_file_bounded(
        &self,
        commit: Oid,
        path: &RepoPath,
        max_object_bytes: u64,
        deadline: Instant,
    ) -> Result<Vec<BlameHunk>, GitError> {
        blame_file(
            &self.blame_repo(max_object_bytes)?,
            commit,
            path,
            Some(max_object_bytes),
            Some(deadline),
        )
    }
}
