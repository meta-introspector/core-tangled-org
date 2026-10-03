// variants carry the same display text as their knot_git::GitError
// counterparts so error bodies stay identical on either backend
#[derive(Debug, Clone, thiserror::Error)]
pub enum CoreError {
    #[error("{0} exceeds maximum supported depth")]
    DepthExceeded(&'static str),
    #[error("revision walk: {0}")]
    RevWalk(String),
    #[error("object not found: {0}")]
    ObjectNotFound(knot_types::Oid),
    #[error("object {oid} is corrupt: {message}")]
    Corrupt {
        oid: knot_types::Oid,
        message: String,
    },
    #[error("object {oid} isn't {expected}")]
    ObjectType {
        oid: knot_types::Oid,
        expected: &'static str,
    },
    #[error("decode object: {0}")]
    Decode(String),
    #[error("git backend: {0}")]
    Backend(String),
}

pub fn backend(error: impl std::fmt::Display) -> CoreError {
    CoreError::Backend(error.to_string())
}
