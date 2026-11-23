use std::sync::Arc;

use knot_types::ObjectFormat;

use crate::{ObjectStore, PackStore, RefStore, RepoKv, StorableRepoDid, StorageError};

pub struct RepoStores {
    pub refs: Arc<dyn RefStore>,
    pub objects: Arc<dyn ObjectStore>,
    pub packs: Arc<dyn PackStore>,
    pub kv: Arc<dyn RepoKv>,
}

#[allow(clippy::double_must_use)]
#[async_trait::async_trait]
pub trait Storage: Send + Sync {
    async fn open(&self, repo: &StorableRepoDid) -> Result<RepoStores, StorageError>;

    async fn create(
        &self,
        repo: &StorableRepoDid,
        format: ObjectFormat,
    ) -> Result<RepoStores, StorageError>;

    async fn remove(&self, repo: &StorableRepoDid) -> Result<(), StorageError>;

    async fn probe(&self, repo: &StorableRepoDid) -> Result<bool, StorageError>;

    async fn repos(&self) -> Result<Vec<StorableRepoDid>, StorageError>;

    async fn recover(&self) -> Result<usize, StorageError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn _the_facade_stays_dyn_callable(storage: Arc<dyn Storage>) -> Arc<dyn Storage> {
        storage
    }
}
