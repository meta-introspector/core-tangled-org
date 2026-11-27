use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use knot_types::RepoDid;
use sha2::{Digest, Sha256};

use crate::types::RepoPrefix;
use crate::{
    ClaimedSize, FreeSpaceFloor, LfsError, LfsOid, LfsSize, LfsStorePath, ObjectRelPath, Pool,
};

pub trait LfsStore: Send + Sync {
    fn put(
        &self,
        pool: Pool,
        repo: &RepoDid,
        oid: &LfsOid,
        size: ClaimedSize,
        body: &mut dyn Read,
    ) -> Result<(), LfsError>;

    fn read(
        &self,
        pool: Pool,
        repo: &RepoDid,
        oid: &LfsOid,
    ) -> Result<Box<dyn Read + Send>, LfsError>;

    fn probe(&self, pool: Pool, repo: &RepoDid, oid: &LfsOid) -> Result<Option<LfsSize>, LfsError>;

    fn touch(&self, pool: Pool, repo: &RepoDid, oid: &LfsOid) -> Result<Option<LfsSize>, LfsError>;
}

// a session is checked when it opens, then before each read, probe and touch,
// and once an upload's body is all in, before the object is committed
pub struct Rechecked<'a> {
    pub store: &'a dyn LfsStore,
    pub still_allowed: &'a (dyn Fn() -> Result<(), LfsError> + Sync),
}

struct RecheckedBody<'a> {
    body: &'a mut dyn Read,
    still_allowed: &'a (dyn Fn() -> Result<(), LfsError> + Sync),
    refused: Option<LfsError>,
}

impl Read for RecheckedBody<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.body.read(buf)?;
        if read == 0
            && !buf.is_empty()
            && let Err(refused) = (self.still_allowed)()
        {
            let error = std::io::Error::other(refused.to_string());
            self.refused = Some(refused);
            return Err(error);
        }
        Ok(read)
    }
}

impl LfsStore for Rechecked<'_> {
    fn put(
        &self,
        pool: Pool,
        repo: &RepoDid,
        oid: &LfsOid,
        size: ClaimedSize,
        body: &mut dyn Read,
    ) -> Result<(), LfsError> {
        let mut body = RecheckedBody {
            body,
            still_allowed: self.still_allowed,
            refused: None,
        };
        let stored = self.store.put(pool, repo, oid, size, &mut body);
        match body.refused {
            Some(refused) => Err(refused),
            None => stored,
        }
    }

    fn read(
        &self,
        pool: Pool,
        repo: &RepoDid,
        oid: &LfsOid,
    ) -> Result<Box<dyn Read + Send>, LfsError> {
        (self.still_allowed)()?;
        self.store.read(pool, repo, oid)
    }

    fn probe(&self, pool: Pool, repo: &RepoDid, oid: &LfsOid) -> Result<Option<LfsSize>, LfsError> {
        (self.still_allowed)()?;
        self.store.probe(pool, repo, oid)
    }

    fn touch(&self, pool: Pool, repo: &RepoDid, oid: &LfsOid) -> Result<Option<LfsSize>, LfsError> {
        (self.still_allowed)()?;
        self.store.touch(pool, repo, oid)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredObject {
    pub oid: LfsOid,
    pub size: LfsSize,
    pub mtime: SystemTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reclaimed {
    Swept(LfsSize),
    Spared,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OrphanSweep {
    pub prefixes: usize,
    pub objects: usize,
    pub bytes: LfsSize,
}

pub(crate) fn expired(now: SystemTime, mtime: SystemTime, grace: Duration) -> bool {
    now.duration_since(mtime)
        .map(|age| age >= grace)
        .unwrap_or(false)
}

const COPY_CHUNK: usize = 64 * 1024;

fn io_at(op: &'static str, path: &Path) -> impl FnOnce(std::io::Error) -> LfsError {
    let path = path.to_path_buf();
    move |source| LfsError::Io { op, path, source }
}

pub(crate) fn for_each_chunk(
    body: &mut dyn Read,
    mut step: impl FnMut(&[u8]) -> Result<(), LfsError>,
) -> Result<(), LfsError> {
    let mut buffer = vec![0u8; COPY_CHUNK];
    std::iter::from_fn(|| match body.read(&mut buffer) {
        Ok(0) => None,
        Ok(count) => Some(step(&buffer[..count])),
        Err(source) if source.kind() == std::io::ErrorKind::Interrupted => Some(Ok(())),
        Err(source) => Some(Err(LfsError::BodyRead { source })),
    })
    .try_for_each(std::convert::identity)
}

fn write_verified(
    declared: &LfsOid,
    size: ClaimedSize,
    body: &mut dyn Read,
    mut sink: impl FnMut(&[u8]) -> Result<(), LfsError>,
) -> Result<(), LfsError> {
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    for_each_chunk(body, |chunk| {
        received += chunk.len() as u64;
        if received > size.get() {
            return Err(LfsError::SizeMismatch {
                declared: size,
                received: LfsSize::new(received),
            });
        }
        hasher.update(chunk);
        sink(chunk)
    })?;
    if received != size.get() {
        return Err(LfsError::SizeMismatch {
            declared: size,
            received: LfsSize::new(received),
        });
    }
    let computed = LfsOid::from_digest(knot_types::Sha256Digest::new(hasher.finalize().into()));
    match computed == *declared {
        true => Ok(()),
        false => Err(LfsError::HashMismatch {
            declared: declared.clone(),
            computed,
        }),
    }
}

fn fsync_dir(path: &Path) -> Result<(), LfsError> {
    std::fs::File::open(path)
        .and_then(|dir| dir.sync_all())
        .map_err(io_at("sync dir", path))
}

fn fsync_chain(root: &Path, leaf: &Path) -> Result<(), LfsError> {
    leaf.ancestors()
        .take_while(|dir| dir.starts_with(root))
        .try_for_each(fsync_dir)
}

const INCOMING_DIR: &str = ".incoming";
const OID_LOCK_STRIPES: usize = 64;

fn set_mtime_now(path: &Path) -> Result<(), LfsError> {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(SystemTime::now()))
        .map_err(io_at("touch mtime", path))
}

fn subdirs(path: &Path) -> Result<Vec<PathBuf>, LfsError> {
    match std::fs::read_dir(path) {
        Ok(entries) => entries
            .map(|entry| {
                entry
                    .map(|entry| entry.path())
                    .map_err(io_at("read dir", path))
            })
            .filter(|entry| entry.as_ref().map(|path| path.is_dir()).unwrap_or(true))
            .collect(),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(source) => Err(io_at("read dir", path)(source)),
    }
}

fn stored_object(path: &Path) -> Result<Option<StoredObject>, LfsError> {
    let Some(oid) = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| LfsOid::new(name).ok())
    else {
        return Ok(None);
    };
    let meta = std::fs::metadata(path).map_err(io_at("stat", path))?;
    let mtime = meta.modified().map_err(io_at("read mtime", path))?;
    Ok(Some(StoredObject {
        oid,
        size: LfsSize::new(meta.len()),
        mtime,
    }))
}

fn is_object_file(path: &Path) -> bool {
    path.is_file()
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| LfsOid::new(name).is_ok())
}

fn is_shard_nibble(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.len() == 2
                && name
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
}

fn is_object_leaf(dir: &Path) -> bool {
    is_shard_nibble(dir) && dir.parent().is_some_and(is_shard_nibble)
}

fn discover_prefixes(dir: &Path) -> Result<Vec<PathBuf>, LfsError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .map(|entry| {
                entry
                    .map(|entry| entry.path())
                    .map_err(io_at("read dir", dir))
            })
            .collect::<Result<Vec<_>, _>>()?,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(io_at("read dir", dir)(source)),
    };
    if is_object_leaf(dir) && entries.iter().any(|path| is_object_file(path)) {
        return Ok(dir
            .parent()
            .and_then(|shard| shard.parent())
            .map(Path::to_path_buf)
            .into_iter()
            .collect());
    }
    entries
        .iter()
        .filter(|path| path.is_dir())
        .map(|sub| discover_prefixes(sub))
        .collect::<Result<Vec<_>, _>>()
        .map(|nested| nested.into_iter().flatten().collect())
}

fn enumerate_prefix(prefix: &Path) -> Result<Vec<StoredObject>, LfsError> {
    subdirs(prefix)?
        .iter()
        .map(|shard| subdirs(shard))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .map(|nibble| match std::fs::read_dir(&nibble) {
            Ok(entries) => entries
                .map(|entry| {
                    entry
                        .map(|entry| entry.path())
                        .map_err(io_at("read dir", &nibble))
                })
                .collect::<Result<Vec<_>, _>>(),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(source) => Err(io_at("read dir", &nibble)(source)),
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .filter_map(|file| stored_object(&file).transpose())
        .collect()
}

pub struct DiskStore {
    root: LfsStorePath,
    locks: Box<[Mutex<()>]>,
}

impl DiskStore {
    pub fn open(root: LfsStorePath) -> Result<Self, LfsError> {
        let incoming = root.as_path().join(INCOMING_DIR);
        std::fs::create_dir_all(&incoming).map_err(io_at("create dir", &incoming))?;
        std::fs::read_dir(&incoming)
            .map_err(io_at("read dir", &incoming))?
            .try_for_each(|entry| {
                let path = entry.map_err(io_at("read dir", &incoming))?.path();
                match std::fs::remove_file(&path) {
                    Ok(()) => Ok(()),
                    Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(source) => Err(io_at("remove abandoned upload", &path)(source)),
                }
            })?;
        migrate_legacy_prefixes(&root)?;
        let locks = std::iter::repeat_with(|| Mutex::new(()))
            .take(OID_LOCK_STRIPES)
            .collect();
        Ok(Self { root, locks })
    }

    fn object_path(&self, pool: Pool, repo: &RepoDid, oid: &LfsOid) -> Result<PathBuf, LfsError> {
        Ok(self.root.object_path(&ObjectRelPath::new(pool, repo, oid)?))
    }

    fn prefix_path(&self, pool: Pool, repo: &RepoDid) -> Result<PathBuf, LfsError> {
        Ok(self
            .root
            .as_path()
            .join(pool.dir())
            .join(RepoPrefix::new(repo)?.as_path()))
    }

    fn oid_lock(&self, oid: &LfsOid) -> &Mutex<()> {
        let stripe = u8::from_str_radix(&oid.as_str()[0..2], 16).unwrap_or(0) as usize;
        &self.locks[stripe % OID_LOCK_STRIPES]
    }
}

fn migrate_legacy_prefixes(root: &LfsStorePath) -> Result<(), LfsError> {
    let lfs_pool = root.as_path().join(Pool::Lfs.dir());
    let legacy = subdirs(root.as_path())?
        .into_iter()
        .filter(|dir| {
            dir.file_name().is_some_and(|name| {
                !Pool::ALL.iter().any(|pool| name == pool.dir())
                    && name != INCOMING_DIR
                    && name.to_str().is_some_and(is_did_method)
            })
        })
        .collect::<Vec<_>>();
    if legacy.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(&lfs_pool).map_err(io_at("create dir", &lfs_pool))?;
    legacy.iter().try_for_each(|dir| {
        let into = lfs_pool.join(
            dir.file_name()
                .expect("a legacy prefix always has a final component"),
        );
        merge_legacy_dir(dir, &into)?;
        std::fs::remove_dir_all(dir).map_err(io_at("remove migrated prefix", dir))
    })
}

fn is_did_method(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && name
            .chars()
            .all(|rest| rest.is_ascii_lowercase() || rest.is_ascii_digit())
}

fn merge_legacy_dir(from: &Path, into: &Path) -> Result<(), LfsError> {
    std::fs::read_dir(from)
        .map_err(io_at("read legacy prefix", from))?
        .try_for_each(|entry| {
            let entry = entry.map_err(io_at("read legacy entry", from))?;
            let target = into.join(entry.file_name());
            let is_dir = entry
                .file_type()
                .map_err(io_at("stat legacy entry", &target))?
                .is_dir();
            if is_dir {
                std::fs::create_dir_all(&target).map_err(io_at("create dir", &target))?;
                merge_legacy_dir(&entry.path(), &target)
            } else if target.exists() {
                Ok(())
            } else {
                std::fs::rename(entry.path(), &target)
                    .map_err(io_at("migrate object into", &target))
            }
        })
}

impl LfsStore for DiskStore {
    fn put(
        &self,
        pool: Pool,
        repo: &RepoDid,
        oid: &LfsOid,
        size: ClaimedSize,
        body: &mut dyn Read,
    ) -> Result<(), LfsError> {
        let target = self.object_path(pool, repo, oid)?;
        let incoming = self.root.as_path().join(INCOMING_DIR);
        let mut temp = tempfile::Builder::new()
            .prefix("put-")
            .tempfile_in(&incoming)
            .map_err(io_at("create temp under", &incoming))?;
        let temp_path = temp.path().to_path_buf();
        write_verified(oid, size, body, |chunk| {
            temp.as_file_mut()
                .write_all(chunk)
                .map_err(io_at("write", &temp_path))
        })?;
        temp.as_file()
            .sync_all()
            .map_err(io_at("sync", &temp_path))?;
        let parent = target
            .parent()
            .expect("object path always has a shard parent");
        let _guard = self
            .oid_lock(oid)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::fs::create_dir_all(parent).map_err(io_at("create dir", parent))?;
        temp.persist(&target).map_err(|fault| LfsError::Io {
            op: "rename into",
            path: target.clone(),
            source: fault.error,
        })?;
        fsync_chain(self.root.as_path(), parent)
    }

    fn read(
        &self,
        pool: Pool,
        repo: &RepoDid,
        oid: &LfsOid,
    ) -> Result<Box<dyn Read + Send>, LfsError> {
        let path = self.object_path(pool, repo, oid)?;
        match std::fs::File::open(&path) {
            Ok(file) => Ok(Box::new(file)),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                Err(LfsError::NotFound { oid: oid.clone() })
            }
            Err(source) => Err(io_at("open", &path)(source)),
        }
    }

    fn probe(&self, pool: Pool, repo: &RepoDid, oid: &LfsOid) -> Result<Option<LfsSize>, LfsError> {
        Ok(self.object_file(pool, repo, oid)?.map(|(size, _)| size))
    }

    fn touch(&self, pool: Pool, repo: &RepoDid, oid: &LfsOid) -> Result<Option<LfsSize>, LfsError> {
        let path = self.object_path(pool, repo, oid)?;
        let _guard = self
            .oid_lock(oid)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match std::fs::metadata(&path) {
            Ok(meta) => {
                set_mtime_now(&path)?;
                Ok(Some(LfsSize::new(meta.len())))
            }
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(io_at("stat", &path)(source)),
        }
    }
}

impl DiskStore {
    pub fn object_file(
        &self,
        pool: Pool,
        repo: &RepoDid,
        oid: &LfsOid,
    ) -> Result<Option<(LfsSize, PathBuf)>, LfsError> {
        let path = self.object_path(pool, repo, oid)?;
        match std::fs::metadata(&path) {
            Ok(meta) => Ok(Some((LfsSize::new(meta.len()), path))),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(io_at("stat", &path)(source)),
        }
    }

    pub fn probe_ready(&self) -> Result<(), LfsError> {
        let incoming = self.root.as_path().join(INCOMING_DIR);
        tempfile::tempfile_in(&incoming)
            .map(|_| ())
            .map_err(io_at("probe writability under", &incoming))
    }

    pub fn remove_repo(&self, repo: &RepoDid) -> Result<(), LfsError> {
        Pool::ALL.iter().try_for_each(|pool| {
            let prefix = self.prefix_path(*pool, repo)?;
            match std::fs::remove_dir_all(&prefix) {
                Ok(()) => Ok(()),
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(source) => Err(io_at("remove repo prefix", &prefix)(source)),
            }
        })
    }

    pub fn enumerate(&self, pool: Pool, repo: &RepoDid) -> Result<Vec<StoredObject>, LfsError> {
        enumerate_prefix(&self.prefix_path(pool, repo)?)
    }

    pub fn collect_expired(
        &self,
        pool: Pool,
        repo: &RepoDid,
        oid: &LfsOid,
        grace: Duration,
        now: SystemTime,
    ) -> Result<Reclaimed, LfsError> {
        let path = self.object_path(pool, repo, oid)?;
        let _guard = self
            .oid_lock(oid)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let meta = match std::fs::metadata(&path) {
            Ok(meta) => meta,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Reclaimed::Spared);
            }
            Err(source) => return Err(io_at("stat", &path)(source)),
        };
        let mtime = meta.modified().map_err(io_at("read mtime", &path))?;
        if !expired(now, mtime, grace) {
            return Ok(Reclaimed::Spared);
        }
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(Reclaimed::Swept(LfsSize::new(meta.len()))),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(Reclaimed::Spared),
            Err(source) => Err(io_at("remove object", &path)(source)),
        }
    }

    pub fn sweep_unreferenced(
        &self,
        repo: &RepoDid,
        referenced: &HashSet<LfsOid>,
        grace: Duration,
        now: SystemTime,
    ) -> Result<OrphanSweep, LfsError> {
        let doomed: Vec<StoredObject> = self
            .enumerate(Pool::Attachments, repo)?
            .into_iter()
            .filter(|object| !referenced.contains(&object.oid) && expired(now, object.mtime, grace))
            .collect();
        doomed
            .iter()
            .map(|object| self.collect_expired(Pool::Attachments, repo, &object.oid, grace, now))
            .try_fold(OrphanSweep::default(), |acc, outcome| match outcome? {
                Reclaimed::Swept(bytes) => Ok(OrphanSweep {
                    prefixes: acc.prefixes,
                    objects: acc.objects + 1,
                    bytes: acc.bytes.saturating_add(bytes),
                }),
                Reclaimed::Spared => Ok(acc),
            })
    }

    pub fn sweep_orphans(
        &self,
        hosted: &HashSet<RepoDid>,
        grace: Duration,
        now: SystemTime,
    ) -> Result<OrphanSweep, LfsError> {
        let expected: HashSet<PathBuf> = hosted
            .iter()
            .filter_map(|repo| RepoPrefix::new(repo).ok())
            .map(|prefix| prefix.as_path().to_path_buf())
            .collect();
        Pool::ALL
            .iter()
            .map(|pool| {
                let pool_root = self.root.as_path().join(pool.dir());
                let orphans: HashSet<PathBuf> = discover_prefixes(&pool_root)?
                    .into_iter()
                    .filter(|prefix| {
                        prefix
                            .strip_prefix(&pool_root)
                            .ok()
                            .filter(|rel| matches!(rel.components().count(), 2 | 3))
                            .map(|rel| !expected.contains(rel))
                            .unwrap_or(false)
                    })
                    .collect();
                orphans
                    .iter()
                    .map(|prefix| self.reclaim_orphan(prefix, grace, now))
                    .try_fold(OrphanSweep::default(), |acc, outcome| {
                        let outcome = outcome?;
                        Ok(OrphanSweep {
                            prefixes: acc.prefixes + outcome.prefixes,
                            objects: acc.objects + outcome.objects,
                            bytes: acc.bytes.saturating_add(outcome.bytes),
                        })
                    })
            })
            .try_fold(OrphanSweep::default(), |acc, per_pool| {
                let swept = per_pool?;
                Ok(OrphanSweep {
                    prefixes: acc.prefixes + swept.prefixes,
                    objects: acc.objects + swept.objects,
                    bytes: acc.bytes.saturating_add(swept.bytes),
                })
            })
    }

    fn reclaim_orphan(
        &self,
        prefix: &Path,
        grace: Duration,
        now: SystemTime,
    ) -> Result<OrphanSweep, LfsError> {
        let objects = enumerate_prefix(prefix)?;
        let live = objects
            .iter()
            .any(|object| !expired(now, object.mtime, grace));
        if live {
            return Ok(OrphanSweep::default());
        }
        match std::fs::remove_dir_all(prefix) {
            Ok(()) => Ok(OrphanSweep {
                prefixes: 1,
                objects: objects.len(),
                bytes: objects
                    .iter()
                    .map(|object| object.size)
                    .fold(LfsSize::new(0), LfsSize::saturating_add),
            }),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                Ok(OrphanSweep::default())
            }
            Err(source) => Err(io_at("remove orphan prefix", prefix)(source)),
        }
    }
}

#[derive(Clone)]
pub struct LfsHandle {
    pub store: std::sync::Arc<DiskStore>,
    pub admission: std::sync::Arc<crate::StoreAdmission>,
}

impl LfsHandle {
    pub fn open(
        root: LfsStorePath,
        max_object: LfsSize,
        free_space_floor: FreeSpaceFloor,
    ) -> Result<Self, LfsError> {
        let admission = crate::StoreAdmission::new(root.clone(), max_object, free_space_floor);
        Ok(Self {
            store: std::sync::Arc::new(DiskStore::open(root)?),
            admission: std::sync::Arc::new(admission),
        })
    }
}

#[derive(Default)]
pub struct MemoryStore {
    objects: Mutex<HashMap<ObjectRelPath, Vec<u8>>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, HashMap<ObjectRelPath, Vec<u8>>> {
        self.objects.lock().expect("lfs memory store lock poisoned")
    }
}

impl LfsStore for MemoryStore {
    fn put(
        &self,
        pool: Pool,
        repo: &RepoDid,
        oid: &LfsOid,
        size: ClaimedSize,
        body: &mut dyn Read,
    ) -> Result<(), LfsError> {
        let rel = ObjectRelPath::new(pool, repo, oid)?;
        let mut bytes = Vec::new();
        write_verified(oid, size, body, |chunk| {
            bytes.extend_from_slice(chunk);
            Ok(())
        })?;
        self.locked().insert(rel, bytes);
        Ok(())
    }

    fn read(
        &self,
        pool: Pool,
        repo: &RepoDid,
        oid: &LfsOid,
    ) -> Result<Box<dyn Read + Send>, LfsError> {
        let rel = ObjectRelPath::new(pool, repo, oid)?;
        self.locked()
            .get(&rel)
            .cloned()
            .map(|bytes| Box::new(std::io::Cursor::new(bytes)) as Box<dyn Read + Send>)
            .ok_or_else(|| LfsError::NotFound { oid: oid.clone() })
    }

    fn probe(&self, pool: Pool, repo: &RepoDid, oid: &LfsOid) -> Result<Option<LfsSize>, LfsError> {
        let rel = ObjectRelPath::new(pool, repo, oid)?;
        Ok(self
            .locked()
            .get(&rel)
            .map(|bytes| LfsSize::new(bytes.len() as u64)))
    }

    fn touch(&self, pool: Pool, repo: &RepoDid, oid: &LfsOid) -> Result<Option<LfsSize>, LfsError> {
        self.probe(pool, repo, oid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONTH: Duration = Duration::from_secs(30 * 86_400);
    const GRACE: Duration = Duration::from_secs(14 * 86_400);

    fn oid_of(bytes: &[u8]) -> LfsOid {
        LfsOid::from_digest(knot_types::Sha256Digest::hash(bytes))
    }

    fn disk() -> (DiskStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = DiskStore::open(LfsStorePath::new(dir.path())).unwrap();
        (store, dir)
    }

    fn seed(store: &DiskStore, pool: Pool, repo: &RepoDid, body: &[u8]) -> (LfsOid, LfsSize) {
        let oid = oid_of(body);
        let bytes = body.len() as u64;
        store
            .put(pool, repo, &oid, ClaimedSize::new(bytes), &mut &body[..])
            .unwrap();
        (oid, LfsSize::new(bytes))
    }

    fn backdate(store: &DiskStore, pool: Pool, repo: &RepoDid, oid: &LfsOid, past: Duration) {
        let path = store.object_file(pool, repo, oid).unwrap().unwrap().1;
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() - past)
            .unwrap();
    }

    fn read_back(store: &dyn LfsStore, pool: Pool, repo: &RepoDid, oid: &LfsOid) -> Vec<u8> {
        let mut out = Vec::new();
        store
            .read(pool, repo, oid)
            .unwrap()
            .read_to_end(&mut out)
            .unwrap();
        out
    }

    fn store_contract(store: &dyn LfsStore, pool: Pool) {
        let repo = RepoDid::new("did:plc:squid").unwrap();
        let body: &[u8] = b"lfs media bytes for the round trip";
        let oid = oid_of(body);
        let size = LfsSize::new(body.len() as u64);

        assert_eq!(store.probe(pool, &repo, &oid).unwrap(), None);
        assert!(matches!(
            store.read(pool, &repo, &oid),
            Err(LfsError::NotFound { .. })
        ));

        let claim = ClaimedSize::new(size.get());
        store.put(pool, &repo, &oid, claim, &mut &body[..]).unwrap();
        store.put(pool, &repo, &oid, claim, &mut &body[..]).unwrap();
        assert_eq!(
            store.probe(pool, &repo, &oid).unwrap(),
            Some(size),
            "a re-put of identical bytes is idempotent"
        );

        let other = RepoDid::new("did:plc:limpet").unwrap();
        assert_eq!(store.probe(pool, &other, &oid).unwrap(), None);
        assert!(matches!(
            store.read(pool, &other, &oid),
            Err(LfsError::NotFound { .. })
        ));

        let other = match pool {
            Pool::Lfs => Pool::Attachments,
            Pool::Attachments => Pool::Lfs,
        };
        assert_eq!(
            store.probe(other, &repo, &oid).unwrap(),
            None,
            "Storing a digest in one namespace keeps it out of the other."
        );
    }

    #[test]
    fn every_store_honors_contract_in_each_pool() {
        Pool::ALL.iter().for_each(|pool| {
            store_contract(&MemoryStore::new(), *pool);
            let (store, _dir) = disk();
            store_contract(&store, *pool);
        });
    }

    #[test]
    fn a_body_longer_than_its_declared_size_errors_before_the_end() {
        let store = MemoryStore::new();
        let repo = RepoDid::new("did:plc:squid").unwrap();
        let mut endless = std::io::repeat(0x5a);
        assert!(matches!(
            store.put(
                Pool::Lfs,
                &repo,
                &oid_of(b"whatever"),
                ClaimedSize::new(8),
                &mut endless
            ),
            Err(LfsError::SizeMismatch { .. })
        ));
    }

    #[test]
    fn disk_writes_are_sharded_and_the_boot_sweep_clears_only_temp_files() {
        let (store, dir) = disk();
        let repo = RepoDid::new("did:plc:squid").unwrap();
        let (oid, size) = seed(&store, Pool::Lfs, &repo, b"sharded placement");
        let sharded = dir
            .path()
            .join(".lfs")
            .join("plc/sq/uid")
            .join(&oid.as_str()[0..2])
            .join(&oid.as_str()[2..4])
            .join(oid.as_str());
        assert_eq!(std::fs::read(&sharded).unwrap(), b"sharded placement");

        let method = RepoDid::new("did:incoming:squid").unwrap();
        seed(
            &store,
            Pool::Lfs,
            &method,
            b"an incoming method mustn't alias the temp dir",
        );
        let lfs_method_did = RepoDid::new("did:lfs:squid").unwrap();
        seed(
            &store,
            Pool::Lfs,
            &lfs_method_did,
            b"an lfs method mustn't alias the pool dir",
        );

        let tampered = oid_of(b"a different object");
        assert!(matches!(
            store.put(
                Pool::Lfs,
                &repo,
                &tampered,
                ClaimedSize::new(4),
                &mut &b"nope"[..]
            ),
            Err(LfsError::HashMismatch { .. })
        ));
        assert_eq!(store.probe(Pool::Lfs, &repo, &tampered).unwrap(), None);
        let incoming = dir.path().join(INCOMING_DIR);
        assert!(
            std::fs::read_dir(&incoming).unwrap().next().is_none(),
            "a failed put leaves no files in the incoming dir"
        );

        std::fs::write(incoming.join("put-torn4321"), b"partial bytes from a crash").unwrap();
        let store = DiskStore::open(LfsStorePath::new(dir.path())).unwrap();
        assert!(
            std::fs::read_dir(&incoming).unwrap().next().is_none(),
            "the boot sweep clears abandoned uploads"
        );
        assert_eq!(store.probe(Pool::Lfs, &repo, &oid).unwrap(), Some(size));
        assert_eq!(
            read_back(&store, Pool::Lfs, &repo, &oid),
            b"sharded placement"
        );
    }

    #[test]
    fn opening_moves_legacy_layout_into_lfs_pool_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let repo = RepoDid::new("did:plc:squid").unwrap();
        let body: &[u8] = b"written before namespaces existed";
        let oid = oid_of(body);
        let legacy = dir
            .path()
            .join("plc/sq/uid")
            .join(&oid.as_str()[0..2])
            .join(&oid.as_str()[2..4])
            .join(oid.as_str());
        let stray = dir.path().join("lost+found");
        std::fs::create_dir_all(&stray).unwrap();
        std::fs::write(stray.join("salvage"), b"the filesystem's own business").unwrap();
        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        std::fs::write(&legacy, body).unwrap();

        let store = DiskStore::open(LfsStorePath::new(dir.path())).unwrap();
        assert_eq!(
            store.probe(Pool::Lfs, &repo, &oid).unwrap(),
            Some(LfsSize::new(body.len() as u64))
        );
        assert_eq!(read_back(&store, Pool::Lfs, &repo, &oid), body);
        assert!(
            !legacy.exists(),
            "The old path is gone rather than duplicated."
        );
        assert!(
            stray.join("salvage").exists(),
            "Only DID-method directories are claimed as legacy prefixes."
        );
        let moved = DiskStore::open(LfsStorePath::new(dir.path())).unwrap();
        assert_eq!(
            moved.probe(Pool::Lfs, &repo, &oid).unwrap(),
            Some(LfsSize::new(body.len() as u64)),
            "Second open is a no-op, so a crash mid-migration resumes cleanly."
        );
    }

    #[test]
    fn opening_merges_partly_stored_legacy_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let repo = RepoDid::new("did:plc:squid").unwrap();
        let rolled_back: &[u8] = b"written by a pre-namespace binary";
        let shared: &[u8] = b"same digest on both sides of the upgrade";
        let rolled_oid = oid_of(rolled_back);
        let shared_oid = oid_of(shared);
        let store = DiskStore::open(LfsStorePath::new(dir.path())).unwrap();
        store
            .put(
                Pool::Lfs,
                &repo,
                &shared_oid,
                ClaimedSize::new(shared.len() as u64),
                &mut &shared[..],
            )
            .unwrap();
        drop(store);

        let shard = |oid: &LfsOid| {
            dir.path()
                .join("plc/sq/uid")
                .join(&oid.as_str()[0..2])
                .join(&oid.as_str()[2..4])
        };
        [(&rolled_oid, rolled_back), (&shared_oid, shared)]
            .iter()
            .for_each(|(oid, body)| {
                let legacy = shard(oid).join(oid.as_str());
                std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
                std::fs::write(&legacy, body).unwrap();
            });

        let merged = DiskStore::open(LfsStorePath::new(dir.path())).unwrap();
        assert_eq!(
            merged.probe(Pool::Lfs, &repo, &rolled_oid).unwrap(),
            Some(LfsSize::new(rolled_back.len() as u64)),
            "The rolled-back object is stored beside the pool's own, so boot survives the collision."
        );
        assert_eq!(
            merged.probe(Pool::Lfs, &repo, &shared_oid).unwrap(),
            Some(LfsSize::new(shared.len() as u64)),
            "The pool stores a shared digest exactly once."
        );
        assert!(
            !dir.path().join("plc").exists(),
            "The legacy prefix is gone rather than left half-migrated."
        );
    }

    #[test]
    fn remove_repo_reclaims_prefix_in_both_namespaces() {
        let (store, _dir) = disk();
        let doomed = RepoDid::new("did:plc:squid").unwrap();
        let neighbor = RepoDid::new("did:plc:squirrel").unwrap();
        let (oid, size) = seed(&store, Pool::Lfs, &doomed, b"prefix removal");
        seed(&store, Pool::Lfs, &neighbor, b"prefix removal");
        seed(&store, Pool::Attachments, &doomed, b"prefix removal");
        store.remove_repo(&doomed).unwrap();
        assert_eq!(store.probe(Pool::Lfs, &doomed, &oid).unwrap(), None);
        assert_eq!(
            store.probe(Pool::Attachments, &doomed, &oid).unwrap(),
            None,
            "The attachments prefix goes with the LFS one."
        );
        assert_eq!(store.probe(Pool::Lfs, &neighbor, &oid).unwrap(), Some(size));
        store.remove_repo(&doomed).unwrap();
    }

    #[test]
    fn collect_touch_and_enumerate_govern_the_sweep_per_object() {
        let (store, _dir) = disk();
        let repo = RepoDid::new("did:plc:squid").unwrap();
        assert!(
            store
                .enumerate(Pool::Lfs, &RepoDid::new("did:plc:limpet").unwrap())
                .unwrap()
                .is_empty(),
            "a missing prefix enumerates to nothing"
        );

        let (stale, stale_size) = seed(&store, Pool::Lfs, &repo, b"long unreferenced");
        let (fresh, _) = seed(&store, Pool::Lfs, &repo, b"still within grace");
        let (vouched, vouched_size) = seed(
            &store,
            Pool::Lfs,
            &repo,
            b"vouched for moments before the sweep",
        );
        backdate(&store, Pool::Lfs, &repo, &stale, MONTH);
        backdate(&store, Pool::Lfs, &repo, &vouched, MONTH);
        let now = SystemTime::now();

        let listed: HashSet<LfsOid> = store
            .enumerate(Pool::Lfs, &repo)
            .unwrap()
            .into_iter()
            .map(|object| object.oid)
            .collect();
        assert_eq!(
            listed,
            HashSet::from([stale.clone(), fresh.clone(), vouched.clone()])
        );

        assert_eq!(
            store
                .collect_expired(Pool::Lfs, &repo, &fresh, GRACE, now)
                .unwrap(),
            Reclaimed::Spared,
            "a fresh object is inside its grace window"
        );
        assert_eq!(
            store
                .collect_expired(Pool::Lfs, &repo, &stale, GRACE, now)
                .unwrap(),
            Reclaimed::Swept(stale_size)
        );
        assert_eq!(store.probe(Pool::Lfs, &repo, &stale).unwrap(), None);
        assert_eq!(
            store
                .collect_expired(Pool::Lfs, &repo, &stale, GRACE, now)
                .unwrap(),
            Reclaimed::Spared,
            "collecting an already-gone object is a no-op"
        );

        assert_eq!(
            store.touch(Pool::Lfs, &repo, &vouched).unwrap(),
            Some(vouched_size)
        );
        assert_eq!(
            store
                .collect_expired(Pool::Lfs, &repo, &vouched, GRACE, SystemTime::now())
                .unwrap(),
            Reclaimed::Spared,
            "the touch bumped the mtime inside the grace window"
        );
        assert_eq!(
            store.probe(Pool::Lfs, &repo, &vouched).unwrap(),
            Some(vouched_size)
        );
    }

    #[test]
    fn attachment_sweep_takes_only_unreferenced_objects_past_grace() {
        let (store, _dir) = disk();
        let repo = RepoDid::new("did:plc:squid").unwrap();
        let (loose, loose_size) = seed(
            &store,
            Pool::Attachments,
            &repo,
            b"uploaded and unreferenced",
        );
        let (referenced, referenced_size) = seed(
            &store,
            Pool::Attachments,
            &repo,
            b"a live record references this",
        );
        let (twin, twin_size) = seed(&store, Pool::Lfs, &repo, b"uploaded and unreferenced");
        backdate(&store, Pool::Attachments, &repo, &loose, MONTH);
        backdate(&store, Pool::Attachments, &repo, &referenced, MONTH);

        let swept = store
            .sweep_unreferenced(
                &repo,
                &HashSet::from([referenced.clone()]),
                GRACE,
                SystemTime::now(),
            )
            .unwrap();
        assert_eq!((swept.objects, swept.bytes), (1, loose_size));
        assert_eq!(store.probe(Pool::Attachments, &repo, &loose).unwrap(), None);
        assert_eq!(
            store.probe(Pool::Attachments, &repo, &referenced).unwrap(),
            Some(referenced_size),
            "Referenced attachment survives any mtime age."
        );
        assert_eq!(
            store.probe(Pool::Lfs, &repo, &twin).unwrap(),
            Some(twin_size),
            "The attachment sweep leaves the LFS namespace alone."
        );
    }
    #[test]
    fn the_orphan_sweep_reclaims_unregistered_prefixes_and_spares_every_other_class() {
        let (store, dir) = disk();
        let hosted = RepoDid::new("did:plc:squid").unwrap();
        let orphan = RepoDid::new("did:plc:limpet").unwrap();
        let fresh = RepoDid::new("did:plc:cuttle").unwrap();
        let short_hosted = RepoDid::new("did:web:ab").unwrap();
        let short_orphan = RepoDid::new("did:web:cd").unwrap();
        assert_eq!(
            RepoPrefix::new(&short_hosted)
                .unwrap()
                .as_path()
                .components()
                .count(),
            2,
            "a short method-specific-id shards to a two-component prefix"
        );

        let (kept, kept_size) = seed(&store, Pool::Lfs, &hosted, b"belongs to a live repo");
        let (doomed, doomed_size) = seed(&store, Pool::Lfs, &orphan, b"repo was deleted");
        let (graced, graced_size) = seed(&store, Pool::Lfs, &fresh, b"deleted repo, but only just");
        let (short_kept, short_kept_size) =
            seed(&store, Pool::Lfs, &short_hosted, b"live short-did object");
        let (short_doomed, short_doomed_size) = seed(
            &store,
            Pool::Lfs,
            &short_orphan,
            b"orphaned short-did media",
        );
        [
            (&hosted, &kept),
            (&orphan, &doomed),
            (&short_hosted, &short_kept),
            (&short_orphan, &short_doomed),
        ]
        .iter()
        .for_each(|(did, oid)| backdate(&store, Pool::Lfs, did, oid, MONTH));

        std::fs::write(
            dir.path().join(".lfs").join(doomed.as_str()),
            b"stray at the wrong depth",
        )
        .unwrap();

        let registry = HashSet::from([hosted.clone(), short_hosted.clone()]);
        let sweep = store
            .sweep_orphans(&registry, GRACE, SystemTime::now())
            .unwrap();

        assert_eq!(sweep.prefixes, 2, "both past-grace orphans are reclaimed");
        assert_eq!(sweep.objects, 2, "one object under each reclaimed prefix");
        assert_eq!(sweep.bytes, doomed_size.saturating_add(short_doomed_size));
        assert_eq!(store.probe(Pool::Lfs, &orphan, &doomed).unwrap(), None);
        assert_eq!(
            store
                .probe(Pool::Lfs, &short_orphan, &short_doomed)
                .unwrap(),
            None
        );
        assert_eq!(
            store.probe(Pool::Lfs, &hosted, &kept).unwrap(),
            Some(kept_size),
            "a hosted prefix is never an orphan"
        );
        assert_eq!(
            store.probe(Pool::Lfs, &short_hosted, &short_kept).unwrap(),
            Some(short_kept_size),
            "a hosted repo shallower than the oid shards survives too"
        );
        assert_eq!(
            store.probe(Pool::Lfs, &fresh, &graced).unwrap(),
            Some(graced_size),
            "Objects from a just-deleted repo stay for the grace window."
        );
    }
}
