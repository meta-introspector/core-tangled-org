use crate::StorageError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RepoKvKey {
    ImportJob,
    HandoverJob,
    HandoverDone,
    KeepFailed,
    HandoverUnmarked,
}

impl RepoKvKey {
    pub const ALL: [RepoKvKey; 5] = [
        RepoKvKey::ImportJob,
        RepoKvKey::HandoverJob,
        RepoKvKey::HandoverDone,
        RepoKvKey::KeepFailed,
        RepoKvKey::HandoverUnmarked,
    ];
}

pub trait RepoKv: Send + Sync {
    fn get(&self, key: RepoKvKey) -> Result<Option<Vec<u8>>, StorageError>;

    fn put(&self, key: RepoKvKey, value: &[u8]) -> Result<(), StorageError>;

    fn append(&self, key: RepoKvKey, line: &[u8]) -> Result<(), StorageError>;

    fn delete(&self, key: RepoKvKey) -> Result<(), StorageError>;

    fn keys(&self) -> Result<Vec<RepoKvKey>, StorageError>;
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use parking_lot::Mutex;

    use super::*;

    struct MapKv(Mutex<BTreeMap<RepoKvKey, Vec<u8>>>);

    impl RepoKv for MapKv {
        fn get(&self, key: RepoKvKey) -> Result<Option<Vec<u8>>, StorageError> {
            let entries = self.0.lock();
            Ok(entries.get(&key).cloned())
        }

        fn put(&self, key: RepoKvKey, value: &[u8]) -> Result<(), StorageError> {
            self.0.lock().insert(key, value.to_vec());
            Ok(())
        }

        fn append(&self, key: RepoKvKey, line: &[u8]) -> Result<(), StorageError> {
            self.0
                .lock()
                .entry(key)
                .or_default()
                .extend_from_slice(line);
            Ok(())
        }

        fn delete(&self, key: RepoKvKey) -> Result<(), StorageError> {
            self.0.lock().remove(&key);
            Ok(())
        }

        fn keys(&self) -> Result<Vec<RepoKvKey>, StorageError> {
            Ok(self.0.lock().keys().copied().collect())
        }
    }

    #[test]
    fn append_should_append_bytes_and_keys_should_list_stored() {
        let kv = MapKv(Mutex::new(BTreeMap::new()));
        kv.put(RepoKvKey::ImportJob, br#"{"state":"queued"}"#)
            .unwrap();
        kv.append(RepoKvKey::KeepFailed, b"3jzfcctlqo2qz did:plc:limpet\n")
            .unwrap();
        kv.append(RepoKvKey::KeepFailed, b"3jzfcctlqo2qz did:plc:whelk\n")
            .unwrap();
        assert_eq!(
            kv.get(RepoKvKey::KeepFailed).unwrap(),
            Some(b"3jzfcctlqo2qz did:plc:limpet\n3jzfcctlqo2qz did:plc:whelk\n".to_vec()),
            "append... appends onto stored bytes, doesn't ever upsert"
        );
        assert_eq!(
            kv.keys().unwrap(),
            vec![RepoKvKey::ImportJob, RepoKvKey::KeepFailed]
        );
        kv.delete(RepoKvKey::ImportJob).unwrap();
        assert_eq!(kv.get(RepoKvKey::ImportJob).unwrap(), None);
        assert_eq!(kv.keys().unwrap(), vec![RepoKvKey::KeepFailed]);
    }
}
