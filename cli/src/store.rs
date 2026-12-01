use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, anyhow};
use etcetera::BaseStrategy as _;

const PENDING: &str = "pending.json";
const PENDING_LOCK: &str = "pending.lock";
const RESOLVED: &str = "resolved.json";
pub const HANDLE_TTL: Duration = Duration::from_secs(24 * 60 * 60);

fn base() -> anyhow::Result<impl etcetera::BaseStrategy> {
    etcetera::choose_base_strategy().map_err(|_| anyhow!("could not find the home directory"))
}

pub fn dir() -> anyhow::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("TANGLED_CONFIG_DIR") {
        return Ok(PathBuf::from(dir));
    }
    Ok(base()?.config_dir().join("tangled"))
}

pub fn state_dir() -> anyhow::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("TANGLED_STATE_DIR") {
        return Ok(PathBuf::from(dir));
    }
    let base = base()?;
    Ok(base
        .state_dir()
        .unwrap_or_else(|| base.data_dir())
        .join("tangled"))
}

pub fn cache_dir() -> anyhow::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("TANGLED_CACHE_DIR") {
        return Ok(PathBuf::from(dir));
    }
    Ok(base()?.cache_dir().join("tangled"))
}

pub(crate) fn lock_state(name: &str) -> anyhow::Result<File> {
    let dir = state_dir()?;
    fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join(name);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    lock.lock()
        .with_context(|| format!("locking {}", path.display()))?;
    Ok(lock)
}

pub(crate) fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> anyhow::Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join(name);
    let mut staged = tempfile::NamedTempFile::new_in(dir)
        .with_context(|| format!("writing next to {}", path.display()))?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    staged
        .persist(&path)
        .map_err(|error| error.error)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

pub(crate) fn read_json<T: for<'de> serde::Deserialize<'de>>(
    path: &Path,
) -> anyhow::Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .with_context(|| format!("reading {}", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

pub(crate) fn remove(path: &Path) -> anyhow::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct Pending {
    did: String,
    attestations: Vec<tangled::write::PendingAttestation>,
}

struct PendingQueue {
    dir: PathBuf,
    _lock: File,
}

impl PendingQueue {
    fn open() -> anyhow::Result<Self> {
        let dir = state_dir()?;
        fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(PENDING_LOCK))
            .context("opening the attestation queue lock")?;
        lock.lock().context("locking the attestation queue")?;
        Ok(Self { dir, _lock: lock })
    }

    fn read(&self) -> anyhow::Result<Vec<Pending>> {
        Ok(read_json(&self.dir.join(PENDING))?.unwrap_or_default())
    }

    fn write(&self, all: &[Pending]) -> anyhow::Result<()> {
        write_atomic(&self.dir, PENDING, &serde_json::to_vec_pretty(all)?)
    }
}

pub fn load_pending(did: &str) -> anyhow::Result<Vec<tangled::write::PendingAttestation>> {
    let queue = PendingQueue::open()?;
    Ok(queue
        .read()?
        .into_iter()
        .filter(|entry| entry.did == did)
        .flat_map(|entry| entry.attestations)
        .collect())
}

pub fn update_pending<F>(did: &str, change: F) -> anyhow::Result<()>
where
    F: FnOnce(&mut Vec<tangled::write::PendingAttestation>),
{
    let queue = PendingQueue::open()?;
    let mut all = queue.read()?;
    let mut mine: Vec<tangled::write::PendingAttestation> = all
        .iter_mut()
        .filter(|entry| entry.did == did)
        .flat_map(|entry| std::mem::take(&mut entry.attestations))
        .collect();
    change(&mut mine);
    all.retain(|entry| entry.did != did && !entry.attestations.is_empty());
    if !mine.is_empty() {
        all.push(Pending {
            did: did.to_owned(),
            attestations: mine,
        });
    }
    queue.write(&all)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct DiskEntry {
    value: tangled::resolve::CacheValue,
    expires: u64,
}

pub fn resolve_policy() -> tangled::resolve::CachePolicy {
    let hit = std::env::var("TANGLED_HANDLE_TTL")
        .ok()
        .and_then(|secs| secs.parse::<u64>().ok())
        .map_or(HANDLE_TTL, Duration::from_secs);
    tangled::resolve::CachePolicy {
        hit,
        ..tangled::resolve::CachePolicy::default()
    }
}

#[derive(Debug, Default)]
pub struct DiskCache {
    dir: Option<PathBuf>,
    entries: std::sync::Mutex<BTreeMap<String, DiskEntry>>,
}

impl DiskCache {
    pub fn load() -> Self {
        let dir = cache_dir().ok();
        let mut entries: BTreeMap<String, DiskEntry> = dir
            .as_ref()
            .and_then(|dir| read_json(&dir.join(RESOLVED)).ok().flatten())
            .unwrap_or_default();
        entries.retain(|_, entry| !matches!(entry.value, tangled::resolve::CacheValue::Missing));
        Self {
            dir,
            entries: std::sync::Mutex::new(entries),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, DiskEntry>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn save(&self, entries: &mut BTreeMap<String, DiskEntry>) {
        let now = now_secs();
        entries.retain(|_, entry| entry.expires > now);
        if let Some(dir) = &self.dir
            && let Ok(bytes) = serde_json::to_vec(&*entries)
        {
            let _ = write_atomic(dir, RESOLVED, &bytes);
        }
    }
}

impl tangled::resolve::Cache for DiskCache {
    fn get<'a>(
        &'a self,
        key: &'a tangled::resolve::CacheKey,
    ) -> futures::future::BoxFuture<'a, Option<tangled::resolve::CacheValue>> {
        Box::pin(async move {
            let entries = self.lock();
            let entry = entries.get(&key.to_string())?;
            (entry.expires > now_secs()).then(|| entry.value.clone())
        })
    }

    fn put(
        &self,
        key: tangled::resolve::CacheKey,
        value: tangled::resolve::CacheValue,
        ttl: Duration,
    ) -> futures::future::BoxFuture<'_, ()> {
        Box::pin(async move {
            if matches!(value, tangled::resolve::CacheValue::Missing) {
                return;
            }
            let mut entries = self.lock();
            entries.insert(
                key.to_string(),
                DiskEntry {
                    value,
                    expires: now_secs().saturating_add(ttl.as_secs()),
                },
            );
            self.save(&mut entries);
        })
    }

    fn purge<'a>(
        &'a self,
        key: &'a tangled::resolve::CacheKey,
    ) -> futures::future::BoxFuture<'a, ()> {
        Box::pin(async move {
            let mut entries = self.lock();
            if entries.remove(&key.to_string()).is_some() {
                self.save(&mut entries);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use tangled::resolve::Cache as _;

    use super::*;

    #[test]
    fn disk_cache_keeps_values_until_they_expire() {
        let dir = tempfile::tempdir().unwrap();
        let cache = DiskCache {
            dir: Some(dir.path().to_owned()),
            entries: std::sync::Mutex::default(),
        };
        let key = tangled::resolve::CacheKey::Handle("a.test".into());
        let did = tangled::Did::new_owned("did:plc:a").unwrap();
        futures::executor::block_on(async {
            cache
                .put(
                    key.clone(),
                    tangled::resolve::CacheValue::Did(did.clone()),
                    Duration::from_secs(60),
                )
                .await;
            assert_eq!(
                cache.get(&key).await,
                Some(tangled::resolve::CacheValue::Did(did))
            );
            let again = DiskCache {
                dir: Some(dir.path().to_owned()),
                entries: std::sync::Mutex::new(
                    read_json(&dir.path().join(RESOLVED)).unwrap().unwrap(),
                ),
            };
            assert!(again.get(&key).await.is_some());
            let missing = tangled::resolve::CacheKey::Handle("gone.test".into());
            cache
                .put(
                    missing.clone(),
                    tangled::resolve::CacheValue::Missing,
                    Duration::from_secs(60),
                )
                .await;
            assert_eq!(cache.get(&missing).await, None);
            let stored: BTreeMap<String, DiskEntry> =
                read_json(&dir.path().join(RESOLVED)).unwrap().unwrap();
            assert!(!stored.contains_key(&missing.to_string()));
        });
    }
}
