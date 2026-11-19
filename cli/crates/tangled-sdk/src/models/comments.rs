//! The comment model.

/// A comment, as the appview shows it.
pub use lexicons::org_tangled::feed::CommentView as Comment;

/// The `org.tangled.feed.comment` record, as the lexicon generates it.
pub use lexicons::org_tangled::feed::comment::Comment as CommentRecord;

/// The NSID of the comment collection.
pub const COMMENT_COLLECTION: &str =
    <CommentRecord as jacquard_common::types::collection::Collection>::NSID;
