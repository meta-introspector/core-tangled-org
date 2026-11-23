use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, MutexGuard};

use knot_types::RepoDid;

const REPO_SHARDS: usize = 64;
const RECORD_INDEX_SHARDS: usize = 256;

pub struct CobLocks {
    meta: Mutex<()>,
    repos: Vec<Mutex<()>>,
    record_indexes: Vec<Mutex<()>>,
}

impl Default for CobLocks {
    fn default() -> Self {
        Self {
            meta: Mutex::new(()),
            repos: (0..REPO_SHARDS).map(|_| Mutex::new(())).collect(),
            record_indexes: (0..RECORD_INDEX_SHARDS).map(|_| Mutex::new(())).collect(),
        }
    }
}

impl CobLocks {
    pub fn meta(&self) -> MutexGuard<'_, ()> {
        self.meta
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn repo(&self, repo: &RepoDid) -> MutexGuard<'_, ()> {
        shard_of(&self.repos, repo)
    }

    pub fn record_index(&self, repo: &RepoDid) -> MutexGuard<'_, ()> {
        shard_of(&self.record_indexes, repo)
    }
}

fn shard_of<'a>(shards: &'a [Mutex<()>], repo: &RepoDid) -> MutexGuard<'a, ()> {
    let mut hasher = DefaultHasher::new();
    repo.as_str().hash(&mut hasher);
    shards[(hasher.finish() as usize) % shards.len()]
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
