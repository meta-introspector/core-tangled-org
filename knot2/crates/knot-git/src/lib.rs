macro_rules! reads_delegates {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty),* $(,)?) => {
        impl Repo {
            $(
                pub fn $name(&self, $($arg: $ty),*) -> Result<$ret, GitError> {
                    self.reads().$name($($arg),*).map_err(GitError::from)
                }
            )*
        }
    };
}

mod archive;
mod base85;
mod bitmap;
mod error;
#[cfg(feature = "instrument")]
pub mod instrument;
mod kv;
pub mod limits;
mod maintenance;
mod objects;
mod patch;
mod patch_apply;
mod patch_parse;
mod reads;
mod repo;
mod staging;

pub use archive::{ArchiveFormat, ArchiveLimit, ArchivePrefix, BoundedSpool, TreePrefix};
pub use bitmap::{
    BitmapIndex, count_commits, open_bitmap_index, reachable_via_bitmap, unreachable_via_bitmap,
    verbatim_clone_pack, write_bitmap, write_midx_bitmap,
};
pub use error::{GitError, SelectionLimit};
pub use knot_reads::{
    AnnotatedTag, BranchInfo, BranchTip, LastCommit, LogLimit, LogSkip, PatchRange, PathEntry,
    SizedEntry, Submodule, TagInfo,
};
pub use knot_storage::{
    AdvertScope, ByteSource, Filter, HeadRef, ObjectStore, ObjectType, PackBudget, PackHash,
    ReadLimit, RefClass, RefEpoch, RefGeneration, RefRecord, RefUpdate, ReflogUpdate, TreeDepth,
};
pub use kv::SidecarKv;
pub use maintenance::{PackRefsReport, ReflogReport};
pub use objects::{
    Commit, CommitChangeId, CommitDepth, CommitOid, CommitRange, Comparison, Deepen, EntryKind,
    FileChange, Haves, Identity, MAX_TREE_DEPTH, PackSelection, RepoObjects, ShallowCommits,
    ShallowPlan, StorageObjects, Tree, TreeEntry, TreeOid, Wants,
};
pub use patch::{
    BinaryBudget, BinaryDiff, BinarySizes, FilePatch, Hunk, HunkLine, LineCount, LineNumber,
    LineOp, MAX_DIFF_BLOB_BYTES, PatchBody, PatchStatus, is_binary, literal_block, subproject_line,
};
pub use patch_apply::{
    ApplyError, ApplyOutcome, Conflict, ConflictReason, NewCommit, PatchApplier, StagedAction,
    StagedChange,
};
pub use patch_parse::{
    FileIntent, MailPatch, ParsedFile, PatchParseError, PatchPayload, is_format_patch,
    parse_mailbox, parse_mailbox_bounded, parse_patch, parse_patch_bounded,
};
pub use reads::{BlameHunk, commit_graph, has_replacements};
pub use repo::{
    Layout, PackfileUri, PackfileUrl, RefTxn, Repo, RepoRefs, is_branch, rename_updates, repo_shard,
};
pub use staging::{INCOMING_PREFIX, Staging};

#[doc(hidden)]
pub mod fuzz {
    pub fn patch(data: &[u8]) {
        let text = String::from_utf8_lossy(data);
        let _ = crate::is_format_patch(&text);
        let _ = crate::parse_patch(&text);
        let _ = crate::parse_mailbox(&text);
        let mid = data.len() / 2;
        let _ = crate::patch_apply::apply_delta(&data[..mid], &data[mid..]);
    }
}
