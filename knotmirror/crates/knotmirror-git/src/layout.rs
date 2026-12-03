use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use chrono::{DateTime, Utc};
use itertools::Itertools as _;
use jacquard_common::types::did::Did;

use crate::scratch::TempRepository;

#[derive(Debug, Clone)]
pub struct Layout {
    scan_path: PathBuf,
    tombstones: Arc<RwLock<HashMap<Did, Tombstone>>>,
    mutations: Arc<[Mutex<()>; 64]>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Tombstone {
    pub refs_deleted: bool,
    pub account_inactive: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("repo not found")]
    RepoNotFound,
    #[error("open_scratch requires at least one repo")]
    NotEnoughRepos,
    #[error("scratch repo: {0}")]
    Io(#[from] std::io::Error),
    #[error("init scratch repo: {0}")]
    Init(#[from] gix::init::Error),
    #[error("open scratch repo: {0}")]
    Open(#[from] gix::open::Error),
}

#[derive(Debug, Clone)]
pub struct PrivateLayout {
    root: PathBuf,
    leases: Arc<RwLock<HashMap<Did, Lease>>>,
}

/// a read that outlives its request, like a streamed archive, keeps a clone and checks it
/// as it goes. clones share state, and one revoke reaches all of them
#[derive(Debug, Clone, Default)]
pub struct Lease {
    until_us: Arc<AtomicI64>,
    revoked: Arc<AtomicBool>,
}

impl Lease {
    pub fn ended() -> Self {
        let lease = Self::default();
        lease.revoked.store(true, Ordering::Release);
        lease
    }

    pub fn live(&self, now: DateTime<Utc>) -> bool {
        !self.revoked.load(Ordering::Acquire)
            && now.timestamp_micros() < self.until_us.load(Ordering::Acquire)
    }
}

impl PrivateLayout {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            leases: Arc::default(),
        }
    }

    /// `None` revokes, ending any read that still holds the lease
    pub fn set_lease(&self, repo: &Did, until: Option<DateTime<Utc>>) {
        let mut leases = self
            .leases
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match until {
            Some(until) => leases
                .entry(repo.clone())
                .or_default()
                .until_us
                .store(until.timestamp_micros(), Ordering::Release),
            None => {
                if let Some(lease) = leases.remove(repo) {
                    lease.revoked.store(true, Ordering::Release);
                }
            }
        }
    }

    /// stops new reads, while reads already running keep their lease until it expires
    pub fn release(&self, repo: &Did) {
        self.leases
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(repo);
    }

    pub fn lease(&self, repo: &Did) -> Option<Lease> {
        self.leases
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(repo)
            .cloned()
    }

    pub fn leased(&self, repo: &Did, now: DateTime<Utc>) -> bool {
        self.leases
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(repo)
            .is_some_and(|lease| lease.live(now))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn create_root(&self) -> std::io::Result<()> {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};

        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.root)?;
        std::fs::set_permissions(&self.root, std::fs::Permissions::from_mode(0o700))
    }

    pub fn repo_path(&self, repo: &Did) -> PathBuf {
        self.root.join(repo.as_str())
    }

    pub fn open(&self, repo: &Did) -> Result<gix::Repository, gix::open::Error> {
        gix::open(self.repo_path(repo))
    }

    pub fn remove(&self, repo: &Did) -> std::io::Result<()> {
        remove_directory(&self.repo_path(repo))
    }

    pub fn open_scratch(&self, repo: &Did) -> Result<TempRepository, Error> {
        open_scratch(&[self.repo_path(repo)])
    }
}

impl Layout {
    pub fn new(scan_path: PathBuf) -> Self {
        Self {
            scan_path,
            tombstones: Arc::default(),
            mutations: Arc::new(std::array::from_fn(|_| Mutex::default())),
        }
    }

    pub fn tombstone(&self, repo: &Did, update: impl FnOnce(&mut Tombstone)) {
        self.mutate(repo, || {
            let mut tombstones = self.tombstones.write().unwrap_or_else(|e| e.into_inner());
            update(tombstones.entry(repo.clone()).or_default());
        });
    }

    pub fn restore(&self, repo: &Did, update: impl FnOnce(&mut Tombstone)) {
        self.mutate(repo, || {
            let mut tombstones = self.tombstones.write().unwrap_or_else(|e| e.into_inner());
            if let Some(tombstone) = tombstones.get_mut(repo) {
                update(tombstone);
                if !tombstone.refs_deleted && !tombstone.account_inactive {
                    tombstones.remove(repo);
                }
            }
        });
    }

    pub fn visible(&self, repo: &Did) -> bool {
        let tombstones = self.tombstones.read().unwrap_or_else(|e| e.into_inner());
        !tombstones.contains_key(repo)
    }

    pub fn while_visible<T>(&self, repos: &[&Did], f: impl FnOnce() -> T) -> Result<T, Error> {
        let tombstones = self.tombstones.read().unwrap_or_else(|e| e.into_inner());
        if repos.iter().any(|repo| tombstones.contains_key(*repo)) {
            return Err(Error::RepoNotFound);
        }
        Ok(f())
    }

    pub fn while_writable<T>(&self, repo: &Did, f: impl FnOnce() -> T) -> Option<T> {
        self.mutate(repo, || self.visible(repo).then(f))
    }

    fn mutate<T>(&self, repo: &Did, f: impl FnOnce() -> T) -> T {
        let mut hash = DefaultHasher::new();
        repo.hash(&mut hash);
        let stripe = hash.finish() as usize % self.mutations.len();
        let _guard = self.mutations[stripe]
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        f()
    }

    pub fn cleanup_tombstoned(&self, repo: &Did) -> std::io::Result<()> {
        let quarantines = self.mutate(repo, || {
            if !self.visible(repo) {
                self.detach(repo)?;
            }
            self.quarantines(repo)
        })?;
        for quarantine in quarantines {
            remove_directory(&quarantine)?;
        }
        Ok(())
    }

    pub fn quarantined_repos(&self) -> std::io::Result<Vec<Did>> {
        let root = self.quarantine_root();
        let entries = match std::fs::read_dir(root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        Ok(entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter_map(|name| Did::new_owned(name).ok())
            .collect())
    }

    fn detach(&self, repo: &Did) -> std::io::Result<()> {
        let live = self.repo_path(repo);
        if !live.try_exists()? {
            return Ok(());
        }
        let root = self.quarantine_root().join(repo.as_str());
        std::fs::create_dir_all(&root)?;
        let quarantine = tempfile::Builder::new().prefix("repo-").tempdir_in(root)?;
        std::fs::rename(live, quarantine.path().join("repo"))?;
        let _ = quarantine.keep();
        Ok(())
    }

    fn quarantines(&self, repo: &Did) -> std::io::Result<Vec<PathBuf>> {
        let root = self.quarantine_root().join(repo.as_str());
        let entries = match std::fs::read_dir(root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        Ok(entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect())
    }

    fn quarantine_root(&self) -> PathBuf {
        self.scan_path.join(".knot-deleted")
    }

    pub fn root(&self) -> &Path {
        &self.scan_path
    }

    pub fn repo_path(&self, repo: &Did) -> PathBuf {
        // TODO: normalize DID like knot_git::Layout does.
        self.scan_path.join(repo.as_str())
    }

    pub fn open(&self, repo: &Did) -> Result<gix::Repository, Error> {
        Ok(self.while_visible(&[repo], || gix::open(self.repo_path(repo)))??)
    }

    pub fn open_scratch(&self, dids: &[&Did]) -> Result<TempRepository, Error> {
        self.while_visible(dids, || {
            let repos = dids.iter().copied().unique().map(|did| self.repo_path(did));
            open_scratch(&repos.collect::<Vec<_>>())
        })?
    }
}

fn remove_directory(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn open_scratch(repos: &[PathBuf]) -> Result<TempRepository, Error> {
    let Some(first) = repos.first() else {
        return Err(Error::NotEnoughRepos);
    };
    let alternates = repos
        .iter()
        .map(|repo| {
            std::fs::canonicalize(repo.join("objects"))
                .map(|dir| format!("{}\n", dir.display()))
                .map_err(|_| Error::RepoNotFound)
        })
        .collect::<Result<String, _>>()?;

    let object_hash = gix::open(first)?.object_hash();
    let scratch = tempfile::tempdir()?;
    gix::ThreadSafeRepository::init(
        scratch.path(),
        gix::create::Kind::Bare,
        gix::create::Options {
            object_hash: Some(object_hash),
            ..Default::default()
        },
    )?;

    let info_dir = scratch.path().join("objects").join("info");
    std::fs::create_dir_all(&info_dir)?;
    std::fs::write(info_dir.join("alternates"), alternates)?;

    Ok(TempRepository::open(scratch)?)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn did(s: &str) -> Did {
        Did::new_owned(s).unwrap()
    }

    #[test]
    fn repeated_deletes_get_separate_quarantines() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path().to_path_buf());
        let owner = did("did:plc:owner");

        gix::init_bare(layout.repo_path(&owner)).unwrap();
        layout.tombstone(&owner, |t| t.refs_deleted = true);
        layout.mutate(&owner, || layout.detach(&owner)).unwrap();
        let first = layout.quarantines(&owner).unwrap();
        assert_eq!(first.len(), 1);

        layout.restore(&owner, |t| t.refs_deleted = false);
        gix::init_bare(layout.repo_path(&owner)).unwrap();
        layout.tombstone(&owner, |t| t.refs_deleted = true);
        layout.mutate(&owner, || layout.detach(&owner)).unwrap();
        let second = layout.quarantines(&owner).unwrap();
        assert_eq!(second.len(), 2);
        assert!(second.contains(&first[0]));

        layout.cleanup_tombstoned(&owner).unwrap();
        assert!(layout.quarantines(&owner).unwrap().is_empty());
    }

    #[test]
    fn the_private_root_is_created_for_its_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let layout = PrivateLayout::new(dir.path().join("a").join("private"));
        layout.create_root().unwrap();
        layout.create_root().unwrap();
        let mode = std::fs::metadata(layout.root())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn the_public_layout_cannot_open_a_private_repo() {
        let dir = tempfile::tempdir().unwrap();
        let public = Layout::new(dir.path().join("public"));
        let private = PrivateLayout::new(dir.path().join("private"));
        private.create_root().unwrap();
        let owner = did("did:plc:owner");
        gix::init_bare(private.repo_path(&owner)).unwrap();

        assert!(private.open(&owner).is_ok());
        assert!(public.open(&owner).is_err());
    }

    #[test]
    fn a_private_scratch_repo_reads_the_private_repo_only() {
        let dir = tempfile::tempdir().unwrap();
        let public = Layout::new(dir.path().join("public"));
        let private = PrivateLayout::new(dir.path().join("private"));
        private.create_root().unwrap();
        let owner = did("did:plc:owner");
        gix::init_bare(private.repo_path(&owner)).unwrap();

        let scratch = private.open_scratch(&owner).unwrap();
        let alternates =
            std::fs::read_to_string(scratch.git_dir().join("objects/info/alternates")).unwrap();
        let objects = std::fs::canonicalize(private.repo_path(&owner).join("objects")).unwrap();
        assert_eq!(alternates, format!("{}\n", objects.display()));
        assert!(matches!(
            public.open_scratch(&[&owner]),
            Err(Error::RepoNotFound)
        ));
    }

    #[test]
    fn removing_a_private_repo_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let private = PrivateLayout::new(dir.path().to_path_buf());
        let owner = did("did:plc:owner");
        private.remove(&owner).unwrap();
        gix::init_bare(private.repo_path(&owner)).unwrap();
        private.remove(&owner).unwrap();
        assert!(private.open(&owner).is_err());
    }
}
