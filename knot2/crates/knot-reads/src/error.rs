use knot_storage::{ObjectType, StorageError};
use knot_types::Oid;

#[derive(Debug, Clone, thiserror::Error)]
pub enum ReadsError {
    #[error("Object not found: {0}")]
    ObjectNotFound(Oid),
    #[error("Object {oid} is corrupt: {message}")]
    Corrupt { oid: Oid, message: String },
    #[error("Object {oid} is {actual}, not {expected}")]
    ObjectType {
        oid: Oid,
        expected: ObjectType,
        actual: ObjectType,
    },
    #[error("Decode object: {0}")]
    Decode(String),
    #[error("Storage backend: {0}")]
    Backend(String),
    #[error("Revision list: {0}")]
    RevList(String),
    #[error("{0} is more than the max supported depth")]
    DepthExceeded(&'static str),
}

impl From<StorageError> for ReadsError {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::Corruption { oid, message } => ReadsError::Corrupt { oid, message },
            other => ReadsError::Backend(other.to_string()),
        }
    }
}
