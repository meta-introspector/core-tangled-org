use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use itertools::Itertools as _;
use jacquard_common::types::did::Did;

use crate::scratch::TempRepository;

#[derive(Debug, Clone)]
pub struct Layout {
    scan_path: PathBuf,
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
        match std::fs::remove_dir_all(self.repo_path(repo)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    pub fn open_scratch(&self, repo: &Did) -> Result<TempRepository, Error> {
        open_scratch(&[self.repo_path(repo)])
    }
}

impl Layout {
    pub fn new(scan_path: PathBuf) -> Self {
        Self { scan_path }
    }

    pub fn repo_path(&self, repo: &Did) -> PathBuf {
        // TODO: normalize DID like knot_git::Layout does.
        self.scan_path.join(repo.as_str())
    }

    pub fn open(&self, repo: &Did) -> Result<gix::Repository, gix::open::Error> {
        gix::open(self.repo_path(repo))
    }

    pub fn open_scratch(&self, dids: &[&Did]) -> Result<TempRepository, Error> {
        let repos = dids.iter().copied().unique().map(|did| self.repo_path(did));
        open_scratch(&repos.collect::<Vec<_>>())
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
