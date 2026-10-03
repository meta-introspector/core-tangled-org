use std::convert::Infallible;
use std::ops::ControlFlow;

use knot_types::{ChangedFiles, ChangedFilesBudget, Listing, Oid, RepoPath};

use crate::error::{GitError, backend};
use crate::objects::EntryKind;
use crate::repo::Repo;

pub use knot_gitcore::{
    BinaryBudget, BinaryDiff, BinarySizes, FilePatch, Hunk, HunkLine, LineCount, LineNumber,
    LineOp, MAX_DIFF_BLOB_BYTES, PatchBody, PatchRange, PatchStatus,
};
use knot_gitcore::Side;

impl Repo {
    fn side_content(&self, side: &Side) -> Result<Vec<u8>, GitError> {
        match knot_gitcore::needs_blob(side) {
            Some(oid) => self.read_blob(oid),
            None => Ok(knot_gitcore::synthesized_content(side)),
        }
    }

    fn side_size(&self, side: &Side) -> Result<Option<u64>, GitError> {
        let blob = knot_gitcore::needs_blob(side)
            .map(|oid| self.blob_size(oid))
            .transpose()?;
        Ok(knot_gitcore::side_size(side, blob))
    }

    fn file_patch(
        &self,
        status: PatchStatus,
        path: RepoPath,
        old: Side,
        new: Side,
        budget: &mut BinaryBudget,
    ) -> Result<FilePatch, GitError> {
        let past = knot_gitcore::past_diff_budget(self.side_size(&old)?, self.side_size(&new)?);
        let body = match past {
            Some(sizes) => PatchBody::Binary(BinaryDiff::Omitted(sizes)),
            None => knot_gitcore::patch_body(
                &old,
                &new,
                &self.side_content(&old)?,
                &self.side_content(&new)?,
                budget,
            )?,
        };
        Ok(knot_gitcore::file_patch(
            status,
            path,
            &old,
            &new,
            self.object_format().null_oid(),
            body,
        ))
    }

    fn diff_trees(&self, range: PatchRange) -> Result<(gix::Tree<'_>, gix::Tree<'_>), GitError> {
        let PatchRange {
            base: old_commit,
            head: new_commit,
        } = range;
        let new_tree = self.root_tree(self.peel_to_commit(new_commit)?)?;
        let old_tree = match old_commit {
            Some(commit) => self.root_tree(self.peel_to_commit(commit)?)?,
            None => self.git().empty_tree(),
        };
        Ok((old_tree, new_tree))
    }

    pub fn changed_paths(&self, range: PatchRange) -> Result<ChangedFiles, GitError> {
        let (old_tree, new_tree) = self.diff_trees(range)?;
        let mut budget = ChangedFilesBudget::new();
        let walked = old_tree
            .changes()
            .map_err(backend)?
            .options(|options| {
                options.track_rewrites(None);
            })
            .for_each_to_obtain_tree(&new_tree, |change| -> Result<ControlFlow<()>, Infallible> {
                use gix::object::tree::diff::Change;
                let (location, is_tree) = match change {
                    Change::Addition {
                        location,
                        entry_mode,
                        ..
                    }
                    | Change::Deletion {
                        location,
                        entry_mode,
                        ..
                    } => (location, entry_mode.is_tree()),
                    Change::Modification {
                        location,
                        previous_entry_mode,
                        entry_mode,
                        ..
                    } => (
                        location,
                        previous_entry_mode.is_tree() || entry_mode.is_tree(),
                    ),
                    Change::Rewrite { .. } => return Ok(ControlFlow::Continue(())),
                };
                match (is_tree, RepoPath::new(location.to_string())) {
                    (true, _) => Ok(ControlFlow::Continue(())),
                    (false, Ok(path)) => Ok(budget.admit(path)),
                    (false, Err(_)) => Ok(budget.truncate()),
                }
            });
        let changed = budget.finish();
        // When the above gives us `Break`,
        // gix doesn't return partial-success
        // but instead `Error::Cancelled`.
        // So if the listing comes out truncated,
        // the "error" in `walked` is our own stop-sign given
        // back at us and we ignore it on purpose.
        // If the listing is complete,
        // nothing ever asked to stop
        // and when `walked` errors out it's actually
        // from the diff itself that we should believe.
        match changed.listing() {
            Listing::Truncated => Ok(changed),
            Listing::Complete => walked.map(|_| changed).map_err(backend),
        }
    }

    pub fn commit_patches(
        &self,
        range: PatchRange,
        budget: &mut BinaryBudget,
    ) -> Result<Vec<FilePatch>, GitError> {
        let (old_tree, new_tree) = self.diff_trees(range)?;
        let mut sides: Vec<(PatchStatus, String, Side, Side)> = Vec::new();
        old_tree
            .changes()
            .map_err(backend)?
            .options(|options| {
                options.track_rewrites(None);
            })
            .for_each_to_obtain_tree(&new_tree, |change| {
                use gix::object::tree::diff::Change;
                match change {
                    Change::Addition {
                        location,
                        id,
                        entry_mode,
                        ..
                    } => sides.push((
                        PatchStatus::Added,
                        location.to_string(),
                        Side::Absent,
                        Side::Present {
                            oid: Oid::from(id.detach()),
                            kind: crate::objects::map_kind(entry_mode.kind()),
                        },
                    )),
                    Change::Deletion {
                        location,
                        id,
                        entry_mode,
                        ..
                    } => sides.push((
                        PatchStatus::Deleted,
                        location.to_string(),
                        Side::Present {
                            oid: Oid::from(id.detach()),
                            kind: crate::objects::map_kind(entry_mode.kind()),
                        },
                        Side::Absent,
                    )),
                    Change::Modification {
                        location,
                        previous_id,
                        id,
                        previous_entry_mode,
                        entry_mode,
                    } => sides.push((
                        PatchStatus::Modified,
                        location.to_string(),
                        Side::Present {
                            oid: Oid::from(previous_id.detach()),
                            kind: crate::objects::map_kind(previous_entry_mode.kind()),
                        },
                        Side::Present {
                            oid: Oid::from(id.detach()),
                            kind: crate::objects::map_kind(entry_mode.kind()),
                        },
                    )),
                    Change::Rewrite { .. } => {}
                }
                Ok::<_, std::convert::Infallible>(std::ops::ControlFlow::Continue(()))
            })
            .map_err(backend)?;

        sides
            .into_iter()
            .filter(|(_, _, old, new)| {
                !matches!(
                    (old, new),
                    (
                        Side::Present {
                            kind: EntryKind::Tree,
                            ..
                        },
                        _
                    ) | (
                        _,
                        Side::Present {
                            kind: EntryKind::Tree,
                            ..
                        }
                    )
                )
            })
            .map(|(status, path, old, new)| {
                let path =
                    RepoPath::new(path).map_err(|error| GitError::Decode(error.to_string()))?;
                self.file_patch(status, path, old, new, budget)
            })
            .collect()
    }
}
