use std::io::Write as _;
use std::path::PathBuf;

use knot_resource::FileMode;
use knot_storage::{RepoKv, RepoKvKey, StorageError};

pub struct SidecarKv {
    dir: PathBuf,
}

impl SidecarKv {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn sidecar(&self, key: RepoKvKey) -> PathBuf {
        self.dir.join(spec(key).0)
    }
}

impl RepoKv for SidecarKv {
    fn get(&self, key: RepoKvKey) -> Result<Option<Vec<u8>>, StorageError> {
        match std::fs::read(self.sidecar(key)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(backend(error)),
        }
    }

    fn put(&self, key: RepoKvKey, value: &[u8]) -> Result<(), StorageError> {
        let (_, mode) = spec(key);
        knot_resource::atomic_write_bytes(&self.sidecar(key), value, mode)
            .map_err(|error| StorageError::Backend(error.to_string()))
    }

    fn append(&self, key: RepoKvKey, line: &[u8]) -> Result<(), StorageError> {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.sidecar(key))
            .and_then(|mut file| file.write_all(line))
            .map_err(backend)
    }

    fn delete(&self, key: RepoKvKey) -> Result<(), StorageError> {
        match std::fs::remove_file(self.sidecar(key)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(backend(error)),
        }
    }

    fn keys(&self) -> Result<Vec<RepoKvKey>, StorageError> {
        Ok(RepoKvKey::ALL
            .into_iter()
            .filter(|key| self.sidecar(*key).exists())
            .collect())
    }
}

fn backend(error: std::io::Error) -> StorageError {
    StorageError::Backend(error.to_string())
}

fn spec(key: RepoKvKey) -> (&'static str, FileMode) {
    match key {
        RepoKvKey::ImportJob => ("tangled.import.json", FileMode::Inherited),
        RepoKvKey::HandoverJob => ("tangled.handover.json", FileMode::Private),
        RepoKvKey::HandoverDone => ("tangled.handover.done", FileMode::Inherited),
        RepoKvKey::KeepFailed => ("tangled.keep.failed", FileMode::Inherited),
        RepoKvKey::HandoverUnmarked => ("tangled.handover.unmarked", FileMode::Inherited),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_legacy_sidecar_at_right_times_and_dont_leave_cruft() {
        let dir = tempfile::tempdir().unwrap();
        let kv = SidecarKv::new(dir.path());
        assert_eq!(spec(RepoKvKey::ImportJob).0, "tangled.import.json");
        assert_eq!(spec(RepoKvKey::HandoverJob).0, "tangled.handover.json");
        assert_eq!(spec(RepoKvKey::HandoverDone).0, "tangled.handover.done");
        assert_eq!(spec(RepoKvKey::KeepFailed).0, "tangled.keep.failed");
        assert_eq!(
            spec(RepoKvKey::HandoverUnmarked).0,
            "tangled.handover.unmarked"
        );
        RepoKvKey::ALL.into_iter().for_each(|key| {
            let name = spec(key).0;
            kv.put(key, name.as_bytes()).unwrap();
            assert_eq!(kv.get(key).unwrap(), Some(name.as_bytes().to_vec()));
            assert_eq!(
                std::fs::read(dir.path().join(name)).unwrap(),
                name.as_bytes(),
                "bytes appear!"
            );
            #[cfg(unix)]
            if key == RepoKvKey::HandoverJob {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(dir.path().join(name))
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o777, 0o600, "foster knot URL is recorded");
            }
        });
        assert_eq!(kv.keys().unwrap(), RepoKvKey::ALL.to_vec());
        let entries: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries.len(), RepoKvKey::ALL.len(), "no BS left");
    }

    #[test]
    fn on_append_we_append_to_log() {
        let dir = tempfile::tempdir().unwrap();
        let kv = SidecarKv::new(dir.path());
        kv.append(RepoKvKey::KeepFailed, b"3jzfcctlqo2qz did:plc:limpet\n")
            .unwrap();
        kv.append(RepoKvKey::KeepFailed, b"3ka2rvwbvf22z did:plc:whelk\n")
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("tangled.keep.failed")).unwrap(),
            "3jzfcctlqo2qz did:plc:limpet\n3ka2rvwbvf22z did:plc:whelk\n",
            "head lines look normal"
        );
        kv.delete(RepoKvKey::KeepFailed).unwrap();
        kv.delete(RepoKvKey::KeepFailed).unwrap();
        assert_eq!(kv.get(RepoKvKey::KeepFailed).unwrap(), None);
        assert!(kv.keys().unwrap().is_empty());
    }
}
