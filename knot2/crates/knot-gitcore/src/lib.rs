mod archive;
pub mod base85;
mod error;
mod objects;
mod patch;
mod quote;
mod reads;
mod refs;

pub use archive::{ArchiveFormat, ArchiveLimit, ArchivePrefix, TreePrefix};
pub use error::{CoreError, backend};
pub use objects::{
    Commit, CommitChangeId, CommitRange, EntryKind, Identity, ObjectKind, ParsedTag, Tree,
    TreeEntry, commit_parents, commit_time, commit_tree, identity, map_kind, null_oid,
    parse_commit, parse_tag, parse_tree,
};
pub use patch::{
    BinaryBudget, BinaryDiff, BinarySizes, FilePatch, Hunk, HunkLine, LineCount, LineNumber,
    LineOp, MAX_DIFF_BLOB_BYTES, PatchBody, PatchRange, PatchStatus, Side, encode_binary,
    file_patch, is_binary, needs_blob, past_diff_budget, patch_body, side_size, subproject_line,
    synthesized_content, text_hunks,
};
pub use quote::quote_path;
pub use reads::{
    AnnotatedTag, BranchInfo, BranchTip, LastCommit, LogLimit, LogSkip, PathEntry, SizedEntry,
    Submodule, TagInfo, branch_tip, gitmodules, subject_line, tag_info,
};
pub use refs::{
    CHECKPOINT_PREFIX, HEADS_PREFIX, HIDDEN_PREFIX, RESERVED_PREFIX, TAGS_PREFIX, is_branch,
    is_hidden, is_public_ref, is_reserved, screens_reserved,
};
