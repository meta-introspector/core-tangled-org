use knot_types::{Oid, RefName};

use crate::{PackLimit, StorableRepoDid};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("repo {0} not found")]
    NotFound(StorableRepoDid),
    #[error("another writer won to touch this repo")]
    CasConflict,
    #[error("the storage lock is held by smth else")]
    LockContention,
    #[error("storage quota exhausted")]
    QuotaExceeded,
    #[error("object {oid} is corrupt: {message}")]
    Corruption { oid: Oid, message: String },
    #[error("git repo state is corrupt: {0}")]
    RepoCorrupt(String),
    #[error("{0} isn't available on this storage backend")]
    Unsupported(&'static str),
    #[error("backend failure: {0}")]
    Backend(String),
}

#[derive(Debug, thiserror::Error)]
pub enum RefUpdateError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error("{name} moved after was read, update is therefore stale")]
    CasConflict { name: RefName },
    #[error("{name} rejected: {reason}")]
    Rejected { name: RefName, reason: String },
}

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error("incoming pack exceeds limit of {0}")]
    Limits(PackLimit),
    #[error("incoming pack is malformed: {0}")]
    Corrupt(String),
}
