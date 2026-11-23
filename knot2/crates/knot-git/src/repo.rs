use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use gix::refs::transaction::{Change, LogChange, PreviousValue, RefEdit, RefLog};
use gix::refs::{FullName, Target};
use knot_cache::{Cache, Moka, Weight};
use knot_storage::{
    AdvertScope, HeadRef, PackBudget, PackHash, RefClass, RefEpoch, RefGeneration, RefRecord,
    RefStore, RefUpdate, RefUpdateError, ReflogUpdate, StorableRepoDid, StorageError,
};
use knot_types::{BranchName, KnotId, ObjectFormat, Oid, OriginUrl, RefName, RepoDid, UnixSeconds};

use crate::error::GitError;
use crate::objects::{Accumulator, Haves, Wants};

const REFLOG_COMMITTER_NAME: &str = "knot";
const REFLOG_COMMITTER_EMAIL: &str = "noreply@knot";
const HEADS_PREFIX: &str = "refs/heads/";
const TAGS_PREFIX: &str = "refs/tags/";
const MAX_SYMREF_DEPTH: usize = 5;
const ADVERT_BYTES_PER_REF: u64 = 128;

fn tuned(mut git: gix::Repository) -> gix::Repository {
    git.object_cache_size_if_unset(knot_resource::object_cache_bytes().get() as usize);
    pin_reflog_identity(&mut git);
    git
}

fn assembled(git: gix::Repository, path: PathBuf) -> Repo {
    Repo {
        git: tuned(git),
        path,
        commit_graph: OnceLock::new(),
        reads: OnceLock::new(),
    }
}

fn pin_reflog_identity(git: &mut gix::Repository) {
    use gix::config::tree::{Committer, Core};
    let mut config = git.config_snapshot_mut();
    let pinned = config.set_value(&Core::LOG_ALL_REF_UPDATES, "true").is_ok()
        && config
            .set_value(&Committer::NAME, REFLOG_COMMITTER_NAME)
            .is_ok()
        && config
            .set_value(&Committer::EMAIL, REFLOG_COMMITTER_EMAIL)
            .is_ok();
    if pinned {
        let _ = config.commit();
    }
}

struct RefState {
    lock: Mutex<()>,
    generation: AtomicU64,
    epoch: RefEpoch,
}

type RefRegistry = Mutex<HashMap<PathBuf, Arc<RefState>>>;

static REF_REGISTRY: LazyLock<RefRegistry> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn next_epoch() -> RefEpoch {
    static EPOCH: AtomicU64 = AtomicU64::new(0);
    RefEpoch::new(EPOCH.fetch_add(1, Ordering::Relaxed))
}

fn ref_state(git_dir: &Path) -> Arc<RefState> {
    let mut states = REF_REGISTRY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Arc::clone(states.entry(git_dir.to_path_buf()).or_insert_with(|| {
        Arc::new(RefState {
            lock: Mutex::new(()),
            generation: AtomicU64::new(0),
            epoch: next_epoch(),
        })
    }))
}

fn forget_ref_state(git_dir: &Path) {
    REF_REGISTRY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(git_dir);
}

type AdvertCache = Moka<(RefEpoch, RefGeneration), Arc<Vec<RefRecord>>>;

static ADVERT_CACHE: LazyLock<Arc<AdvertCache>> = LazyLock::new(|| {
    let cache = Arc::new(Moka::by_weight(
        Weight::new(knot_resource::advert_cache_bytes().get()),
        |refs: &Arc<Vec<RefRecord>>| {
            Weight::new(
                (refs.len() as u64)
                    .max(1)
                    .saturating_mul(ADVERT_BYTES_PER_REF),
            )
        },
    ));
    knot_cache::register(&cache);
    cache
});

pub fn repo_shard(did: &RepoDid) -> Result<PathBuf, GitError> {
    StorableRepoDid::from_did(did)
        .map(|repo| shard_join(&repo))
        .map_err(|_| GitError::UnsafeRepoDid(did.as_str().to_string()))
}

fn shard_join(repo: &StorableRepoDid) -> PathBuf {
    let (method, shard, remainder) = repo.shard_parts();
    PathBuf::from(method).join(shard).join(remainder)
}

fn knot_shard(knot: &KnotId) -> Result<PathBuf, GitError> {
    let did = RepoDid::new(knot.as_str())
        .map_err(|_| GitError::UnsafeRepoDid(knot.as_str().to_string()))?;
    repo_shard(&did)
}

#[derive(Debug, Clone)]
pub struct Layout {
    scan_path: PathBuf,
    head: BranchName,
    reserved: Option<PathBuf>,
    object_format: ObjectFormat,
}

fn default_head() -> BranchName {
    BranchName::new("main").expect("main is a valid branch/bookmark name")
}

impl Layout {
    pub fn new(scan_path: impl Into<PathBuf>) -> Self {
        Self {
            scan_path: scan_path.into(),
            head: default_head(),
            reserved: None,
            object_format: ObjectFormat::default(),
        }
    }

    pub fn with_default_branch(mut self, branch: BranchName) -> Self {
        self.head = branch;
        self
    }

    pub fn with_object_format(mut self, object_format: ObjectFormat) -> Self {
        self.object_format = object_format;
        self
    }

    pub fn reserving_meta(mut self, knot: &KnotId) -> Result<Self, GitError> {
        let reserved = self.meta_path(knot)?;
        self.reserved = Some(reserved);
        Ok(self)
    }

    pub fn repo_path(&self, did: &RepoDid) -> Result<PathBuf, GitError> {
        Ok(self.scan_path.join(repo_shard(did)?))
    }

    pub fn scratch_dir(&self) -> &Path {
        &self.scan_path
    }

    pub fn meta_path(&self, knot: &KnotId) -> Result<PathBuf, GitError> {
        Ok(self.scan_path.join(knot_shard(knot)?))
    }

    pub fn guarded_path(&self, did: &RepoDid) -> Result<PathBuf, GitError> {
        let path = self.repo_path(did)?;
        match &self.reserved {
            Some(reserved) if *reserved == path => {
                Err(GitError::ReservedDid(did.as_str().to_string()))
            }
            _ => Ok(path),
        }
    }

    pub fn open(&self, did: &RepoDid) -> Result<Repo, GitError> {
        Repo::open(self.guarded_path(did)?)
    }

    pub fn create(&self, did: &RepoDid) -> Result<Repo, GitError> {
        self.create_with_format(did, self.object_format)
    }

    pub fn create_with_format(
        &self,
        did: &RepoDid,
        format: ObjectFormat,
    ) -> Result<Repo, GitError> {
        let repo = Repo::create_with_format(self.guarded_path(did)?, format)?;
        repo.set_head(&self.head)?;
        Ok(repo)
    }

    pub fn remove(&self, did: &RepoDid) -> Result<(), GitError> {
        let path = self.guarded_path(did)?;
        forget_ref_state(&path);
        match std::fs::remove_dir_all(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(GitError::Remove {
                path,
                message: error.to_string(),
            }),
        }
    }

    pub fn bootstrap_meta(&self, knot: &KnotId) -> Result<Repo, GitError> {
        init_bare_idempotent(self.meta_path(knot)?)
    }

    /// Every repo directory under the scan path, the reserved meta repo aside.
    pub fn repos(&self) -> std::io::Result<Vec<RepoDid>> {
        let mut repos = Vec::new();
        for method in subdirs(&self.scan_path)? {
            for shard in subdirs(&method)? {
                for remainder in subdirs(&shard)? {
                    let did = [&method, &shard, &remainder]
                        .map(|dir| dir.file_name().unwrap_or_default().to_string_lossy());
                    let Ok(did) = RepoDid::new(format!("did:{}:{}{}", did[0], did[1], did[2]))
                    else {
                        continue;
                    };
                    if self.guarded_path(&did).is_ok_and(|path| path == remainder) {
                        repos.push(did);
                    }
                }
            }
        }
        Ok(repos)
    }
}

fn subdirs(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(|entry| {
                entry
                    .and_then(|entry| Ok(entry.file_type()?.is_dir().then(|| entry.path())))
                    .transpose()
            })
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

// `worktree_stream` builds a `gix_filter::Pipeline`
// out of whatever config it has loaded,
// so a filter command defined in any of those sources
// runs against the tree being archived.
// The repository's own config is then the only source gix reads,
// and mr knot wrote that file when it created the repo under the scan path.
// We pin the trust because gix otherwise works it out from who owns the git dir,
// and it reduces the trust when someone else owns that dir,
// at which point it applies a 16MiB object allocation limit
// and treats the repository's own config sections as untrusted.
// Under isolation no safe.directory entry can restore `Full` trust,
// since gix honors that key from only system/global config.
pub(crate) fn isolated_open_options() -> gix::open::Options {
    gix::open::Options::isolated().with(gix::sec::Trust::Full)
}

pub(crate) fn init_bare_with_format(
    path: &Path,
    format: ObjectFormat,
) -> Result<gix::Repository, String> {
    let object_hash = (format != ObjectFormat::SHA1).then(|| format.kind());
    gix::ThreadSafeRepository::init_opts(
        path,
        gix::create::Kind::Bare,
        gix::create::Options {
            object_hash,
            ..Default::default()
        },
        isolated_open_options(),
    )
    .map(Into::into)
    .map_err(|error| error.to_string())
}

pub(crate) fn nonce_dir(parent: &Path, prefix: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nonce = COUNTER.fetch_add(1, Ordering::Relaxed);
    parent.join(format!("{prefix}{}.{nonce}", std::process::id()))
}

fn staging_path(parent: &Path) -> PathBuf {
    nonce_dir(parent, ".knot-staging.")
}

fn init_bare_idempotent(path: PathBuf) -> Result<Repo, GitError> {
    if let Ok(git) = gix::open_opts(&path, isolated_open_options()) {
        return Ok(assembled(git, path));
    }
    let parent = path.parent().ok_or_else(|| GitError::Create {
        path: path.clone(),
        message: "meta path has no parent directory".to_string(),
    })?;
    std::fs::create_dir_all(parent).map_err(|error| GitError::Create {
        path: path.clone(),
        message: error.to_string(),
    })?;
    let staging = staging_path(parent);
    let _ = std::fs::remove_dir_all(&staging);
    init_bare_with_format(&staging, ObjectFormat::SHA1).map_err(|message| GitError::Create {
        path: staging.clone(),
        message,
    })?;
    match std::fs::rename(&staging, &path) {
        Ok(()) => Repo::open(path),
        Err(_) => {
            let _ = std::fs::remove_dir_all(&staging);
            Repo::open(path)
        }
    }
}

pub struct Repo {
    git: gix::Repository,
    path: PathBuf,
    commit_graph: OnceLock<Option<gix::commitgraph::Graph>>,
    reads: OnceLock<knot_reads::Reads>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackfileUrl(String);

impl PackfileUrl {
    pub fn new(value: impl Into<String>) -> Option<Self> {
        let value = value.into();
        let authority = value
            .strip_prefix("https://")
            .or_else(|| value.strip_prefix("http://"))
            .filter(|rest| !rest.is_empty() && !rest.starts_with('/'));
        (authority.is_some() && !value.chars().any(|c| c.is_whitespace() || c.is_control()))
            .then_some(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackfileUri {
    pub oid: Oid,
    pub pack_hash: PackHash,
    pub uri: PackfileUrl,
}

pub fn is_branch(name: &RefName) -> bool {
    name.as_str().starts_with(HEADS_PREFIX)
}

fn advert_config_key(scope: AdvertScope) -> &'static str {
    match scope {
        AdvertScope::Upload => "uploadpack.hideRefs",
        AdvertScope::Receive => "receive.hideRefs",
    }
}

fn ref_hidden_by(name: &RefName, patterns: &[String]) -> bool {
    patterns.iter().any(|pattern| {
        name.as_str() == pattern || name.as_str().starts_with(&format!("{pattern}/"))
    })
}

pub(crate) fn fsync_if_present(path: &Path) -> Result<(), GitError> {
    knot_resource::fsync_path(path).map_err(|error| GitError::Fsync {
        path: error.path,
        message: error.source.to_string(),
    })
}

impl Repo {
    pub fn open(path: impl Into<PathBuf>) -> Result<Repo, GitError> {
        let path = path.into();
        let git =
            gix::open_opts(&path, isolated_open_options()).map_err(|error| GitError::Open {
                path: path.clone(),
                message: error.to_string(),
            })?;
        Ok(assembled(git, path))
    }

    pub fn create(path: impl Into<PathBuf>) -> Result<Repo, GitError> {
        Self::create_with_format(path, ObjectFormat::default())
    }

    pub fn create_with_format(
        path: impl Into<PathBuf>,
        format: ObjectFormat,
    ) -> Result<Repo, GitError> {
        let path = path.into();
        if path.exists() {
            return Err(GitError::AlreadyExists(path));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| GitError::Create {
                path: path.clone(),
                message: error.to_string(),
            })?;
        }
        let git = init_bare_with_format(&path, format).map_err(|message| GitError::Create {
            path: path.clone(),
            message,
        })?;
        Ok(assembled(git, path))
    }

    pub fn git(&self) -> &gix::Repository {
        &self.git
    }

    pub fn object_format(&self) -> ObjectFormat {
        ObjectFormat::from_kind(self.git.object_hash())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn objects_dir(&self) -> PathBuf {
        self.git.git_dir().join("objects")
    }

    pub fn reads(&self) -> &knot_reads::Reads {
        self.reads.get_or_init(|| {
            let objects: Arc<dyn knot_storage::ObjectStore> = Arc::new(self.object_store());
            let shallow = self
                .git
                .shallow_commits()
                .map_err(|error| knot_reads::ReadsError::Decode(format!("shallow file: {error}")))
                .map(|commits| {
                    commits
                        .map(|list| list.iter().copied().map(Oid::from).collect::<Arc<[Oid]>>())
                        .unwrap_or_else(|| Arc::from(Vec::new()))
                });
            knot_reads::Reads::new(objects)
                .with_graph_loader(self.graph_loader())
                .with_shallow(shallow)
        })
    }

    fn graph_loader(&self) -> Option<knot_reads::GraphLoader> {
        let enabled = self
            .git
            .config_snapshot()
            .boolean("core.commitGraph")
            .unwrap_or(true);
        enabled.then(|| {
            let info = self.objects_dir().join("info");
            Arc::new(move || gix_commitgraph::at(&info).ok()) as knot_reads::GraphLoader
        })
    }

    pub fn set_reference(&self, name: &RefName, target: Oid) -> Result<(), GitError> {
        self.git
            .reference(
                name.as_str(),
                target,
                PreviousValue::Any,
                "update ref to target commit",
            )
            .map_err(|error| GitError::Backend(error.to_string()))?;
        Ok(())
    }

    pub fn references(&self) -> Result<Vec<RefRecord>, GitError> {
        self.git
            .references()
            .map_err(|error| GitError::Backend(error.to_string()))?
            .all()
            .map_err(|error| GitError::Backend(error.to_string()))?
            .filter_map(|reference| {
                let reference = match reference {
                    Ok(reference) => reference,
                    Err(error) => return Some(Err(GitError::Backend(error.to_string()))),
                };
                let raw = reference.name().as_bstr().to_string();
                let target = Oid::from(self.direct_target(&reference, MAX_SYMREF_DEPTH)?);
                let name = RefName::new(raw).ok()?;
                Some(Ok(RefRecord { name, target }))
            })
            .collect()
    }

    pub fn reflog_updates_since(&self, since_seconds: UnixSeconds) -> Vec<ReflogUpdate> {
        let Ok(references) = self.git.references() else {
            return Vec::new();
        };
        let Ok(all) = references.all() else {
            return Vec::new();
        };
        all.filter_map(Result::ok)
            .filter(|reference| {
                let name = reference.name().as_bstr().to_string();
                name.starts_with(HEADS_PREFIX) || name.starts_with(TAGS_PREFIX)
            })
            .flat_map(|reference| self.ref_reflog_since(&reference, since_seconds))
            .collect()
    }

    fn ref_reflog_since(
        &self,
        reference: &gix::Reference<'_>,
        since_seconds: UnixSeconds,
    ) -> Vec<ReflogUpdate> {
        let Ok(name) = RefName::new(reference.name().as_bstr().to_string()) else {
            return Vec::new();
        };
        let mut platform = reference.log_iter();
        let Ok(Some(reverse)) = platform.rev() else {
            return Vec::new();
        };
        reverse
            .filter_map(Result::ok)
            .take_while(|line| UnixSeconds::new(line.signature.time.seconds) >= since_seconds)
            .filter_map(|line| {
                (!line.new_oid.is_null()).then(|| ReflogUpdate {
                    name: name.clone(),
                    old: Some(line.previous_oid)
                        .filter(|previous| !previous.is_null())
                        .map(Oid::from),
                    new: Oid::from(line.new_oid),
                    seconds: UnixSeconds::new(line.signature.time.seconds),
                })
            })
            .collect()
    }

    pub fn retained_oids(
        &self,
        floor: UnixSeconds,
        tip_classes: impl Fn(RefClass) -> bool,
    ) -> Result<HashSet<Oid>, GitError> {
        let mut oids: HashSet<Oid> = self
            .references()?
            .into_iter()
            .filter(|record| tip_classes(RefClass::of(&record.name)))
            .map(|record| record.target)
            .collect();
        self.reflog_updates_since(floor)
            .into_iter()
            .for_each(|update| {
                oids.insert(update.new);
                oids.extend(update.old);
            });
        oids.retain(|oid| self.contains(*oid));
        Ok(oids)
    }

    pub fn find_ref(&self, name: &RefName) -> Result<Option<Oid>, GitError> {
        match self.git.try_find_reference(name.as_str()) {
            Ok(Some(reference)) => Ok(self
                .direct_target(&reference, MAX_SYMREF_DEPTH)
                .map(Oid::from)),
            Ok(None) => Ok(None),
            Err(gix::reference::find::Error::Find(
                gix::refs::file::find::Error::ReadFileContents { source, .. },
            )) if matches!(
                source.kind(),
                std::io::ErrorKind::NotADirectory | std::io::ErrorKind::IsADirectory
            ) =>
            {
                Ok(None)
            }
            Err(error) => Err(GitError::Backend(error.to_string())),
        }
    }

    fn direct_target(&self, reference: &gix::Reference<'_>, depth: usize) -> Option<gix::ObjectId> {
        match (depth, reference.follow()) {
            (_, None) => reference.try_id().map(|id| id.detach()),
            (0, Some(_)) => None,
            (_, Some(Ok(next))) => self.direct_target(&next, depth - 1),
            (_, Some(Err(_))) => None,
        }
    }

    pub(crate) fn commit_graph(&self) -> Option<&gix::commitgraph::Graph> {
        self.commit_graph
            .get_or_init(|| self.git.commit_graph().ok())
            .as_ref()
    }

    pub fn commit_graph_misses_a_tip(&self) -> Result<bool, GitError> {
        let Ok(graph) = self.git.commit_graph() else {
            return Ok(true);
        };
        let in_graph = |oid: Oid| graph.lookup(oid.object_id()).is_some();
        Ok(self.references()?.into_iter().any(|record| {
            !in_graph(record.target)
                && self
                    .peel_to_commit(record.target)
                    .is_ok_and(|tip| !in_graph(tip.oid()))
        }))
    }

    pub fn with_ref_lock<R>(&self, body: impl FnOnce() -> R) -> R {
        let state = ref_state(&self.path);
        let _guard = state
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        body()
    }

    fn locked_value<R>(&self, body: impl FnOnce() -> R) -> (R, RefGeneration) {
        self.with_ref_lock(|| {
            let outcome = body();
            let state = ref_state(&self.path);
            let previous = state.generation.fetch_add(1, Ordering::SeqCst);
            ADVERT_CACHE.invalidate(&(state.epoch, RefGeneration::new(previous)));
            (outcome, RefGeneration::new(previous + 1))
        })
    }

    pub(crate) fn locked<R>(
        &self,
        body: impl FnOnce() -> Result<R, GitError>,
    ) -> Result<R, GitError> {
        self.locked_value(body).0
    }

    pub fn with_ref_txn<R>(&self, body: impl FnOnce(&RefTxn<'_>) -> R) -> R {
        self.locked_value(|| body(&RefTxn { repo: self })).0
    }

    pub fn set_head(&self, branch: &BranchName) -> Result<(), GitError> {
        self.locked(|| self.set_head_locked(branch))
    }

    pub fn has_valid_head(&self) -> Result<bool, GitError> {
        match self.default_branch() {
            Ok(branch) => Ok(self.find_ref(&branch.head_ref())?.is_some()),
            Err(_) => Ok(false),
        }
    }

    pub fn ensure_valid_head(&self, updates: &[RefUpdate]) -> Result<Option<BranchName>, GitError> {
        if self.has_valid_head()? {
            return Ok(None);
        }

        let Some(branch) = updates
            .iter()
            .find_map(|update| update.name().branch_name())
        else {
            return Ok(None);
        };

        self.set_head(&branch)?;
        Ok(Some(branch))
    }

    fn set_head_locked(&self, branch: &BranchName) -> Result<(), GitError> {
        let raw = format!("{HEADS_PREFIX}{}", branch.as_str());
        let target_name =
            FullName::try_from(raw.as_str()).map_err(|error| GitError::Reference {
                name: raw.clone(),
                message: error.to_string(),
            })?;
        let edit = RefEdit {
            change: Change::Update {
                log: LogChange {
                    mode: RefLog::AndReference,
                    force_create_reflog: false,
                    message: "knot set HEAD".into(),
                },
                expected: PreviousValue::Any,
                new: Target::Symbolic(target_name),
            },
            name: FullName::try_from("HEAD").map_err(|error| GitError::Reference {
                name: "HEAD".to_string(),
                message: error.to_string(),
            })?,
            deref: false,
        };
        self.git
            .edit_reference(edit)
            .map_err(|error| GitError::Reference {
                name: "HEAD".to_string(),
                message: error.to_string(),
            })?;
        let git_dir = self.git.git_dir();
        fsync_if_present(&git_dir.join("HEAD"))?;
        fsync_if_present(git_dir)
    }

    fn persist_refs<'a>(
        &self,
        mut names: impl Iterator<Item = &'a RefName>,
    ) -> Result<(), GitError> {
        let git_dir = self.git.git_dir();
        let mut dirs = BTreeSet::from([git_dir.to_path_buf()]);
        names.try_for_each(|name| -> Result<(), GitError> {
            let ref_path = git_dir.join(name.as_str());
            fsync_if_present(&ref_path)?;
            std::iter::successors(ref_path.parent(), |path| path.parent())
                .take_while(|path| path.starts_with(git_dir))
                .for_each(|path| {
                    dirs.insert(path.to_path_buf());
                });
            Ok(())
        })?;
        fsync_if_present(&git_dir.join("packed-refs"))?;
        dirs.iter().try_for_each(|dir| fsync_if_present(dir))
    }

    pub fn origin_url(&self) -> Option<OriginUrl> {
        self.git
            .config_snapshot()
            .string("remote.origin.url")
            .map(|value| OriginUrl::new(value.to_string()))
    }

    pub fn set_origin_url(&self, url: &OriginUrl) -> Result<(), GitError> {
        let path = self.git.git_dir().join("config");
        let report = |message: String| GitError::Config {
            path: path.clone(),
            message,
        };
        let mut file =
            gix::config::File::from_path_no_includes(path.clone(), gix::config::Source::Local)
                .map_err(|error| report(error.to_string()))?;
        file.set_raw_value_by(
            "remote",
            Some(gix::bstr::BStr::new("origin")),
            "url",
            gix::bstr::BStr::new(url.as_str()),
        )
        .map_err(|error| report(error.to_string()))?;
        knot_resource::atomic_write(&path, knot_resource::FileMode::Inherited, |out| {
            file.write_to(out)
                .map_err(|error| report(error.to_string()))
        })?;
        fsync_if_present(self.git.git_dir())
    }

    pub fn branches(&self) -> Result<Vec<RefRecord>, GitError> {
        self.references().map(|records| {
            records
                .into_iter()
                .filter(|record| record.name.as_str().starts_with(HEADS_PREFIX))
                .collect()
        })
    }

    pub fn tags(&self) -> Result<Vec<RefRecord>, GitError> {
        self.references().map(|records| {
            records
                .into_iter()
                .filter(|record| record.name.as_str().starts_with(TAGS_PREFIX))
                .collect()
        })
    }

    pub fn advertised_refs(&self) -> Result<Arc<Vec<RefRecord>>, GitError> {
        let state = ref_state(&self.path);
        let key = (
            state.epoch,
            RefGeneration::new(state.generation.load(Ordering::SeqCst)),
        );
        ADVERT_CACHE
            .get_or_try_insert_with(key, || self.public_refs().map(Arc::new))
            .map_err(|error: Arc<GitError>| GitError::Backend(error.to_string()))
    }

    pub fn public_refs(&self) -> Result<Vec<RefRecord>, GitError> {
        self.references().map(|records| {
            records
                .into_iter()
                .filter(|record| RefClass::of(&record.name).is_public())
                .collect()
        })
    }

    pub fn advertised_refs_for(&self, scope: AdvertScope) -> Result<Vec<RefRecord>, GitError> {
        let patterns = self.hidden_ref_patterns(scope);
        let base = self.advertised_refs()?;
        if patterns.is_empty() {
            return Ok(base.to_vec());
        }
        Ok(base
            .iter()
            .filter(|record| !ref_hidden_by(&record.name, &patterns))
            .cloned()
            .collect())
    }

    pub fn blob_packfile_uris(&self) -> Vec<PackfileUri> {
        let snapshot = self.git.config_snapshot();
        snapshot
            .strings("uploadpack.blobPackfileUri")
            .into_iter()
            .flatten()
            .filter_map(|value| {
                let text = value.to_string();
                let mut parts = text.split_whitespace();
                let oid = Oid::from_hex(parts.next()?).ok()?;
                let pack_hash = PackHash::new(parts.next()?)?;
                let uri = PackfileUrl::new(parts.next()?)?;
                Some(PackfileUri {
                    oid,
                    pack_hash,
                    uri,
                })
            })
            .collect()
    }

    fn hidden_ref_patterns(&self, scope: AdvertScope) -> Vec<String> {
        let snapshot = self.git.config_snapshot();
        ["transfer.hideRefs", advert_config_key(scope)]
            .into_iter()
            .filter_map(|key| snapshot.strings(key))
            .flatten()
            .map(|value| value.to_string())
            .collect()
    }

    pub fn head(&self) -> Option<HeadRef> {
        let name = self.default_branch().ok()?;
        let target = self.find_ref(&name.head_ref()).ok()??;
        Some(HeadRef { name, target })
    }

    pub fn default_branch(&self) -> Result<BranchName, GitError> {
        let symbolic = self
            .git
            .head_name()
            .map_err(|_| head_broken("HEAD brokey"))
            .and_then(|symbolic| symbolic.ok_or_else(|| head_broken("HEAD is detached")))?;
        RefName::new(symbolic.as_bstr().to_string())
            .ok()
            .filter(|name| RefClass::of(name).is_public())
            .and_then(|name| name.branch_name())
            .ok_or_else(|| head_broken("HEAD not tied to a branch"))
    }

    pub fn contains(&self, oid: Oid) -> bool {
        self.git.has_object(oid.object_id())
    }

    pub fn is_shallow(&self) -> bool {
        self.git.is_shallow()
    }

    pub(crate) fn shallow_grafts(&self) -> Result<HashSet<gix::ObjectId>, GitError> {
        Ok(self
            .git
            .shallow_commits()
            .map_err(|error| GitError::Decode(format!("shallow file: {error}")))?
            .map(|commits| commits.iter().copied().collect())
            .unwrap_or_default())
    }

    pub fn rev_list(&self, wants: Wants, haves: Haves) -> Result<Vec<Oid>, GitError> {
        let mut accumulator = Accumulator::new(PackBudget::unbounded());
        self.rev_list_each(wants, haves, &mut accumulator)
    }

    pub(crate) fn rev_list_each(
        &self,
        wants: Wants<'_>,
        haves: Haves<'_>,
        accumulator: &mut Accumulator,
    ) -> Result<Vec<Oid>, GitError> {
        let present: Vec<gix::ObjectId> = haves
            .as_slice()
            .iter()
            .copied()
            .filter(|oid| self.contains(*oid))
            .map(Oid::object_id)
            .collect();
        let mut probe = *accumulator;
        let collected = self
            .git
            .rev_walk(wants.as_slice().iter().copied().map(Oid::object_id))
            .with_hidden(present.iter().copied())
            .all()
            .ok()
            .and_then(|listing| {
                listing
                    .map(|info| {
                        probe.tick()?;
                        info.map(|info| Oid::from(info.id))
                            .map_err(|error| GitError::RevList(error.to_string()))
                    })
                    .collect::<Result<Vec<Oid>, _>>()
                    .ok()
            });
        match collected {
            Some(commits) => {
                *accumulator = probe;
                Ok(commits)
            }
            None => self.rev_list_lenient(wants.as_slice(), &present, accumulator),
        }
    }

    fn rev_list_lenient(
        &self,
        wants: &[Oid],
        hidden_tips: &[gix::ObjectId],
        accumulator: &mut Accumulator,
    ) -> Result<Vec<Oid>, GitError> {
        let mut hidden: HashSet<gix::ObjectId> = HashSet::new();
        let mut stack = hidden_tips.to_vec();
        while let Some(oid) = stack.pop() {
            if hidden.insert(oid)
                && let Ok((_, parents)) = self.commit_tree_and_parents(Oid::from(oid))
            {
                stack.extend(parents);
            }
        }
        let mut visited: HashSet<gix::ObjectId> = HashSet::new();
        let mut commits = Vec::new();
        let mut stack: Vec<gix::ObjectId> = wants.iter().copied().map(Oid::object_id).collect();
        while let Some(oid) = stack.pop() {
            if hidden.contains(&oid) || !visited.insert(oid) {
                continue;
            }
            accumulator.tick()?;
            let (_, parents) = self.commit_tree_and_parents(Oid::from(oid))?;
            commits.push(Oid::from(oid));
            stack.extend(parents);
        }
        Ok(commits)
    }

    fn ref_edit(update: &RefUpdate, via_head: bool) -> Result<RefEdit, GitError> {
        let edited = if via_head {
            "HEAD"
        } else {
            update.name().as_str()
        };
        let name = FullName::try_from(edited).map_err(|error| GitError::Reference {
            name: edited.to_string(),
            message: error.to_string(),
        })?;
        let log = LogChange {
            mode: RefLog::AndReference,
            force_create_reflog: true,
            message: "knot ref update".into(),
        };
        let change = match update {
            RefUpdate::Create { new, .. } => Change::Update {
                log,
                expected: PreviousValue::MustNotExist,
                new: Target::Object(new.object_id()),
            },
            RefUpdate::Update { old, new, .. } => Change::Update {
                log,
                expected: PreviousValue::MustExistAndMatch(Target::Object(old.object_id())),
                new: Target::Object(new.object_id()),
            },
            RefUpdate::Delete { old, .. } => Change::Delete {
                expected: PreviousValue::MustExistAndMatch(Target::Object(old.object_id())),
                log: RefLog::AndReference,
            },
        };
        Ok(RefEdit {
            change,
            name,
            deref: via_head,
        })
    }

    fn updates_head_branch(&self, update: &RefUpdate) -> bool {
        !matches!(update, RefUpdate::Delete { .. })
            && matches!(self.default_branch(), Ok(head) if head.head_ref() == *update.name())
    }

    pub fn update_ref(&self, update: &RefUpdate) -> Result<(), GitError> {
        self.locked(|| self.update_ref_locked(update))
    }

    fn update_ref_locked(&self, update: &RefUpdate) -> Result<(), GitError> {
        self.reject_df_conflicts(std::slice::from_ref(update))?;
        let raw = update.name().as_str().to_string();
        let via_head = self.updates_head_branch(update);
        self.git
            .edit_reference(Self::ref_edit(update, via_head)?)
            .map_err(|error| GitError::Reference {
                name: raw,
                message: error.to_string(),
            })?;
        self.persist_refs(std::iter::once(update.name()))
    }

    pub fn update_refs(&self, updates: &[RefUpdate]) -> Result<(), GitError> {
        self.locked(|| self.update_refs_locked(updates))
    }

    fn name_taken(&self, raw: &str, creates: &HashSet<&str>) -> Result<bool, GitError> {
        match creates.contains(raw) {
            true => Ok(true),
            false => match RefName::new(raw.to_string()) {
                Ok(name) => self.find_ref(&name).map(|found| found.is_some()),
                Err(_) => Ok(false),
            },
        }
    }

    fn blocking_ancestor(
        &self,
        name: &str,
        creates: &HashSet<&str>,
        deletes: &HashSet<&str>,
    ) -> Result<Option<String>, GitError> {
        name.match_indices('/')
            .map(|(at, _)| &name[..at])
            .filter(|ancestor| !deletes.contains(ancestor))
            .map(|ancestor| Ok((ancestor, self.name_taken(ancestor, creates)?)))
            .collect::<Result<Vec<_>, GitError>>()
            .map(|probed| {
                probed
                    .into_iter()
                    .find_map(|(ancestor, taken)| taken.then(|| ancestor.to_string()))
            })
    }

    fn leaf_under(
        &self,
        directory: &str,
        deletes: &HashSet<&str>,
    ) -> Result<Option<String>, GitError> {
        let backend = |error: String| GitError::Backend(error);
        match self
            .git
            .references()
            .map_err(|error| backend(error.to_string()))?
            .prefixed(directory)
        {
            Ok(listing) => Ok(listing
                .filter_map(Result::ok)
                .map(|reference| reference.name().as_bstr().to_string())
                .find(|leaf| !deletes.contains(leaf.as_str()))),
            Err(gix::reference::iter::init::Error::RelativePath(_)) => Ok(self
                .references()?
                .into_iter()
                .map(|record| record.name)
                .find(|name| {
                    name.as_str().starts_with(directory) && !deletes.contains(name.as_str())
                })
                .map(|name| name.as_str().to_string())),
            Err(error) => Err(backend(error.to_string())),
        }
    }

    fn blocked_leaf(
        &self,
        name: &str,
        creates: &HashSet<&str>,
        deletes: &HashSet<&str>,
    ) -> Result<Option<String>, GitError> {
        let directory = format!("{name}/");
        match creates
            .iter()
            .find(|other| other.starts_with(&directory))
            .copied()
        {
            Some(leaf) => Ok(Some(leaf.to_string())),
            None => self.leaf_under(&directory, deletes),
        }
    }

    fn df_conflict(&self, updates: &[RefUpdate]) -> Result<Option<(RefName, String)>, GitError> {
        let creates: HashSet<&str> = updates
            .iter()
            .filter_map(|update| match update {
                RefUpdate::Create { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        let deletes: HashSet<&str> = updates
            .iter()
            .filter_map(|update| match update {
                RefUpdate::Delete { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        updates
            .iter()
            .filter(|update| matches!(update, RefUpdate::Create { .. }))
            .map(|update| {
                let name = update.name().as_str();
                let conflict = match self.blocking_ancestor(name, &creates, &deletes)? {
                    Some(directory) => Some((
                        update.name().clone(),
                        format!("d/f conflict: {directory} blocks {name}"),
                    )),
                    None => self.blocked_leaf(name, &creates, &deletes)?.map(|leaf| {
                        (
                            update.name().clone(),
                            format!("d/f conflict: {name} blocks {leaf}"),
                        )
                    }),
                };
                Ok(conflict)
            })
            .collect::<Result<Vec<_>, GitError>>()
            .map(|found| found.into_iter().flatten().next())
    }

    fn reject_df_conflicts(&self, updates: &[RefUpdate]) -> Result<(), GitError> {
        self.df_conflict(updates)?
            .map_or(Ok(()), |(_, reason)| Err(GitError::AtomicRefs(reason)))
    }

    fn update_refs_locked(&self, updates: &[RefUpdate]) -> Result<(), GitError> {
        self.reject_df_conflicts(updates)?;
        self.apply_updates_locked(updates)
    }

    fn apply_updates_locked(&self, updates: &[RefUpdate]) -> Result<(), GitError> {
        let edits = updates
            .iter()
            .map(|update| {
                let via_head = self.updates_head_branch(update);
                Self::ref_edit(update, via_head)
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.git
            .edit_references(edits)
            .map_err(|error| GitError::AtomicRefs(error.to_string()))?;
        self.persist_refs(updates.iter().map(RefUpdate::name))
    }

    fn cas_conflict(&self, update: &RefUpdate) -> Result<Option<RefName>, GitError> {
        let current = self.find_ref(update.name())?;
        Ok(match update {
            RefUpdate::Create { name, .. } => current.is_some().then(|| name.clone()),
            RefUpdate::Update { name, old, .. } | RefUpdate::Delete { name, old } => {
                (current.as_ref() != Some(old)).then(|| name.clone())
            }
        })
    }

    fn update_store(&self, updates: &[RefUpdate]) -> Result<RefGeneration, RefUpdateError> {
        let (outcome, generation) = self.locked_value(|| {
            if let Some((name, reason)) = self.df_conflict(updates).map_err(storage_error)? {
                return Err(RefUpdateError::Rejected { name, reason });
            }
            updates.iter().try_for_each(|update| {
                self.cas_conflict(update)
                    .map_err(storage_error)?
                    .is_none()
                    .then_some(())
                    .ok_or_else(|| RefUpdateError::CasConflict {
                        name: update.name().clone(),
                    })
            })?;
            self.apply_updates_locked(updates)
                .map_err(|error| RefUpdateError::Storage(storage_error(error)))?;
            Ok(())
        });
        outcome.map(|()| generation)
    }
}

pub struct RefTxn<'a> {
    repo: &'a Repo,
}

impl RefTxn<'_> {
    pub fn update_ref(&self, update: &RefUpdate) -> Result<(), GitError> {
        self.repo.update_ref_locked(update)
    }

    pub fn update_refs(&self, updates: &[RefUpdate]) -> Result<(), GitError> {
        self.repo.update_refs_locked(updates)
    }
}

fn storage_error(error: GitError) -> StorageError {
    StorageError::Backend(error.to_string())
}

fn head_broken(reason: &str) -> GitError {
    GitError::Reference {
        name: "HEAD".to_string(),
        message: reason.to_string(),
    }
}

pub struct RepoRefs {
    repo: Arc<Mutex<Repo>>,
}

impl RepoRefs {
    pub fn shared(repo: Repo) -> Self {
        Self {
            repo: Arc::new(Mutex::new(repo)),
        }
    }

    pub fn with_repo<R>(&self, body: impl FnOnce(&Repo) -> R) -> R {
        let guard = self
            .repo
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        body(&guard)
    }
}

impl RefStore for RepoRefs {
    fn find(&self, name: &RefName) -> Result<Option<Oid>, StorageError> {
        self.with_repo(|repo| repo.find_ref(name))
            .map_err(storage_error)
    }

    fn list(&self) -> Result<Vec<RefRecord>, StorageError> {
        self.with_repo(Repo::references).map_err(storage_error)
    }

    fn advertised(&self, scope: AdvertScope) -> Result<Vec<RefRecord>, StorageError> {
        self.with_repo(|repo| repo.advertised_refs_for(scope))
            .map_err(storage_error)
    }

    fn update(&self, updates: &[RefUpdate]) -> Result<RefGeneration, RefUpdateError> {
        self.with_repo(|repo| repo.update_store(updates))
    }

    fn head(&self) -> Result<Option<HeadRef>, StorageError> {
        Ok(self.with_repo(Repo::head))
    }

    fn set_head(&self, branch: &BranchName) -> Result<(), StorageError> {
        self.with_repo(|repo| repo.set_head(branch))
            .map_err(storage_error)
    }

    fn default_branch(&self) -> Result<BranchName, StorageError> {
        self.with_repo(Repo::default_branch)
            .map_err(|error| StorageError::RepoCorrupt(error.to_string()))
    }

    fn reflogs(&self, since: Option<UnixSeconds>) -> Result<Vec<ReflogUpdate>, StorageError> {
        Ok(self.with_repo(|repo| {
            repo.reflog_updates_since(since.unwrap_or_else(|| UnixSeconds::new(0)))
        }))
    }

    fn cache_token(&self) -> (RefEpoch, RefGeneration) {
        self.with_repo(|repo| {
            let state = ref_state(&repo.path);
            (
                state.epoch,
                RefGeneration::new(state.generation.load(Ordering::SeqCst)),
            )
        })
    }
}

pub fn rename_updates(
    current: &BTreeMap<RefName, Oid>,
    modernize: impl Fn(&RefName) -> Option<RefName>,
) -> (usize, Vec<RefUpdate>) {
    let mut grouped: BTreeMap<RefName, (Oid, Vec<(RefName, Oid)>)> = BTreeMap::new();
    current
        .iter()
        .filter_map(|(name, &old)| {
            let modern = modernize(name)?;
            Some((modern, name.clone(), old))
        })
        .for_each(|(modern, legacy, old)| {
            grouped
                .entry(modern)
                .or_insert_with(|| (old, Vec::new()))
                .1
                .push((legacy, old));
        });
    let renamed = grouped
        .values()
        .map(|(_, legacies)| legacies.len())
        .sum::<usize>();
    let updates = grouped
        .into_iter()
        .flat_map(|(modern, (target, legacies))| {
            let upsert = match current.get(&modern) {
                None => Some(RefUpdate::Create {
                    name: modern.clone(),
                    new: target,
                }),
                Some(&extant) if extant == target => None,
                Some(&extant) => Some(RefUpdate::Update {
                    name: modern.clone(),
                    old: extant,
                    new: target,
                }),
            };
            upsert.into_iter().chain(
                legacies
                    .into_iter()
                    .map(|(name, old)| RefUpdate::Delete { name, old }),
            )
        })
        .collect();
    (renamed, updates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LogLimit, LogSkip};
    use knot_storage::{ObjectStore, ObjectType};

    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";

    fn oid(hex: &str) -> Oid {
        Oid::from_hex(hex).unwrap()
    }

    fn head_ref() -> RefName {
        RefName::new("refs/heads/main").unwrap()
    }

    fn repo() -> (tempfile::TempDir, Layout, RepoDid) {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let did = RepoDid::new("did:plc:squid").unwrap();
        (dir, layout, did)
    }

    fn create(name: RefName, new: &str) -> RefUpdate {
        RefUpdate::Create {
            name,
            new: oid(new),
        }
    }

    fn adjust(name: RefName, old: &str, new: &str) -> RefUpdate {
        RefUpdate::Update {
            name,
            old: oid(old),
            new: oid(new),
        }
    }

    fn remove(name: RefName, old: &str) -> RefUpdate {
        RefUpdate::Delete {
            name,
            old: oid(old),
        }
    }

    fn trait_store() -> (tempfile::TempDir, Layout, RepoDid, RepoRefs) {
        let (dir, layout, did) = repo();
        let refs = RepoRefs::shared(layout.create(&did).unwrap());
        (dir, layout, did, refs)
    }

    fn commit_bytes(tree: Oid, parent: Option<Oid>, when: u32, message: &str) -> Vec<u8> {
        let signature = |role| format!("{role} nel <nel@oyster.cafe> {when} +0000\n");
        format!(
            "tree {}\n{}{}{}\n{message}\n",
            tree.object_id(),
            parent
                .map(|parent| format!("parent {}\n", parent.object_id()))
                .unwrap_or_default(),
            signature("author"),
            signature("committer"),
        )
        .into_bytes()
    }

    #[test]
    fn bad_shallow_file_makes_knot_scream() {
        let (_dir, layout, did) = repo();
        let repo = layout.create(&did).unwrap();
        let store = repo.object_store();
        let empty_tree = store.put(ObjectType::Tree, b"").unwrap();
        let root = store
            .put(
                ObjectType::Commit,
                &commit_bytes(empty_tree, None, 10, "root"),
            )
            .unwrap();
        let second = store
            .put(
                ObjectType::Commit,
                &commit_bytes(empty_tree, Some(root), 20, "second"),
            )
            .unwrap();
        let head = store
            .put(
                ObjectType::Commit,
                &commit_bytes(empty_tree, Some(second), 30, "head"),
            )
            .unwrap();
        repo.update_ref(&create(head_ref(), &head.to_string()))
            .unwrap();
        let head_commit = repo.peel_to_commit(head).unwrap();
        let window = |repo: &Repo| {
            repo.log_window(head_commit, LogSkip::new(0), LogLimit::new(50))
                .unwrap()
                .0
                .iter()
                .map(|commit| commit.id.oid())
                .collect::<Vec<_>>()
        };
        assert_eq!(window(&repo), vec![head, second, root]);

        let info = repo.objects_dir().join("info");
        std::fs::create_dir_all(&info).unwrap();
        gix_commitgraph::write::write_to_info_dir(
            &repo.git().objects.clone(),
            &info,
            None,
            [head.object_id()],
            gix_commitgraph::write::Options {
                object_hash: repo.git().object_hash(),
                bloom_settings: None,
                max_new_filters: None,
                thread_limit: None,
                split: gix_commitgraph::write::Split::No,
            },
            None,
        )
        .unwrap()
        .expect("3-commit chain constructs a graph");
        assert!(gix_commitgraph::at(&info).is_ok());

        assert_eq!(
            window(&repo),
            vec![head, second, root],
            "repo listed once already, uses graph anyway"
        );
        assert_eq!(
            window(&layout.open(&did).unwrap()),
            vec![head, second, root],
            "repo that gets opened after writing should list graph"
        );
        assert_eq!(
            layout.open(&did).unwrap().commit_tree(head_commit).unwrap(),
            empty_tree.object_id()
        );

        std::fs::write(repo.path().join("shallow"), b"not an oid\n").unwrap();
        assert!(matches!(
            layout
                .open(&did)
                .unwrap()
                .log_window(head_commit, LogSkip::new(0), LogLimit::new(50)),
            Err(GitError::Decode(message)) if message.starts_with("shallow file:")
        ));
    }

    #[test]
    fn every_repo_opens_against_its_own_config_and_nothing_ambient() {
        let permissions = isolated_open_options().permissions;
        let config = permissions.config;
        assert!(
            !config.system
                && !config.git
                && !config.user
                && !config.env
                && !config.includes
                && !config.git_binary,
            "a filter driver in ambient config would execute when worktree_stream archives a \
             pushed tree, so we read only the repository's own config: {config:?}"
        );
        assert!(
            !permissions.attributes.system
                && !permissions.attributes.git
                && !permissions.attributes.git_binary,
            "only the archived tree's own .gitattributes may set filter= on a path: {:?}",
            permissions.attributes
        );
        let denied = |permission| matches!(permission, gix::sec::Permission::Deny);
        let env = permissions.env;
        assert!(
            denied(env.xdg_config_home)
                && denied(env.home)
                && denied(env.git_prefix)
                && denied(env.ssh_prefix)
                && denied(env.identity)
                && denied(env.objects)
                && denied(env.http_transport),
            "gix resolves GIT_CONFIG_KEY_n, HOME and XDG_CONFIG_HOME into config that can define a \
             filter driver: {env:?}"
        );
        assert!(
            permissions.is_isolated(),
            "every permission must match the set gix itself calls isolated, including any field a \
             gix upgrade adds that the three checks above don't name: {permissions:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_knot_keeps_full_trust_on_a_git_dir_it_no_longer_owns() {
        const NOBODY: u32 = 65534;
        let (_dir, layout, did) = repo();
        layout.create(&did).unwrap();
        let path = layout.repo_path(&did).unwrap();
        let unreachable_uid = |kind| {
            matches!(
                kind,
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::InvalidInput
            )
        };
        match std::os::unix::fs::chown(&path, Some(NOBODY), None) {
            Err(error) if unreachable_uid(error.kind()) => {
                eprintln!(
                    "skipping the foreign-owner trust check: chown to {NOBODY} needs root and a \
                     uid mapping reaching that far"
                );
                return;
            }
            outcome => outcome.unwrap(),
        }
        assert_eq!(
            layout.open(&did).unwrap().git().git_dir_trust(),
            gix::sec::Trust::Full,
            "reduced trust applies a 16MiB limit to every object allocation"
        );
        assert_eq!(
            gix::open_opts(&path, gix::open::Options::isolated())
                .unwrap()
                .git_dir_trust(),
            gix::sec::Trust::Reduced,
            "gix raised the trust of a git dir owned by another user with no safe.directory entry \
             in reach"
        );
    }

    #[test]
    fn layout_paths_shard_and_stay_within_scan() {
        let layout = Layout::new("/srv/git");
        let cases: &[(&str, &str)] = &[
            ("did:plc:squid", "plc/sq/uid"),
            ("did:web:oyster.cafe", "web/oy/ster.cafe"),
            ("did:web:nel.pet", "web/ne/l.pet"),
        ];
        cases.iter().for_each(|&(raw, suffix)| {
            let path = layout.repo_path(&RepoDid::new(raw).unwrap()).unwrap();
            assert!(path.ends_with(suffix), "{path:?} missing shard {suffix}");
            assert!(path.starts_with("/srv/git"), "{path:?} escaped scan path");
        });
    }

    #[test]
    fn dot_only_did_cannot_escape_scan_path() {
        let layout = Layout::new("/srv/git/scan");
        ["did:plc:....", "did:web:....", "did:plc:...", "did:plc:.."]
            .into_iter()
            .map(|raw| RepoDid::new(raw).unwrap())
            .for_each(|did| {
                assert!(
                    matches!(layout.repo_path(&did), Err(GitError::UnsafeRepoDid(_))),
                    "dot-only method-specific-id must be refused, never resolved to path"
                );
                assert!(matches!(layout.open(&did), Err(GitError::UnsafeRepoDid(_))));
                assert!(matches!(
                    layout.create(&did),
                    Err(GitError::UnsafeRepoDid(_))
                ));
            });

        let real = RepoDid::new("did:web:oyster.cafe").unwrap();
        assert!(
            layout.repo_path(&real).is_ok(),
            "legitimate did:web with dots in its domain must still resolve"
        );
    }

    #[test]
    fn meta_repo_path_is_sharded_and_never_collides() {
        let layout = Layout::new("/srv/git");
        let knot = KnotId::new("did:web:oyster.cafe").unwrap();
        let meta = layout.meta_path(&knot).unwrap();
        assert!(meta.ends_with("web/oy/ster.cafe"));
        ["did:plc:squid", "did:web:nel.pet"]
            .into_iter()
            .map(|raw| RepoDid::new(raw).unwrap())
            .for_each(|did| {
                assert_ne!(layout.repo_path(&did).unwrap(), meta);
            });
    }

    #[test]
    fn bootstrap_meta_creates_then_opens_idempotently() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let knot = KnotId::new("did:web:oyster.cafe").unwrap();

        let created = layout.bootstrap_meta(&knot).unwrap();
        assert!(created.references().unwrap().is_empty());
        assert_eq!(created.path(), layout.meta_path(&knot).unwrap());

        let reopened = layout.bootstrap_meta(&knot).unwrap();
        assert_eq!(reopened.path(), layout.meta_path(&knot).unwrap());
    }

    #[test]
    fn concurrent_bootstrap_meta_converges_for_every_caller() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let knot = KnotId::new("did:web:oyster.cafe").unwrap();
        let meta = layout.meta_path(&knot).unwrap();

        let paths = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    let layout = layout.clone();
                    let knot = knot.clone();
                    scope.spawn(move || {
                        layout
                            .bootstrap_meta(&knot)
                            .map(|repo| repo.path().to_path_buf())
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect::<Vec<_>>()
        });

        assert!(
            paths
                .iter()
                .all(|outcome| matches!(outcome, Ok(path) if path == &meta)),
            "every racing bootstrap must converge on one meta repo, not fail: {paths:?}"
        );
        let reopened = layout.bootstrap_meta(&knot).unwrap();
        assert!(reopened.references().unwrap().is_empty());
    }

    #[test]
    fn reserving_meta_refuses_the_knot_did_for_open_and_create() {
        let dir = tempfile::tempdir().unwrap();
        let knot = KnotId::new("did:web:oyster.cafe").unwrap();
        let layout = Layout::new(dir.path()).reserving_meta(&knot).unwrap();
        layout.bootstrap_meta(&knot).unwrap();

        let knot_as_repo = RepoDid::new("did:web:oyster.cafe").unwrap();
        assert!(matches!(
            layout.open(&knot_as_repo),
            Err(GitError::ReservedDid(_))
        ));
        assert!(matches!(
            layout.create(&knot_as_repo),
            Err(GitError::ReservedDid(_))
        ));

        let ordinary = RepoDid::new("did:plc:squid").unwrap();
        assert!(layout.create(&ordinary).is_ok());
        assert!(layout.open(&ordinary).is_ok());
        assert_eq!(
            layout.repos().unwrap(),
            [ordinary],
            "the walk finds the hosted repo and skips the reserved meta repo"
        );
    }

    #[test]
    fn creating_a_bare_repo_is_sha1_and_rejects_a_second_create() {
        let (_dir, layout, did) = repo();

        let repo = layout.create(&did).unwrap();
        assert!(repo.references().unwrap().is_empty());
        assert!(repo.head().is_none());
        assert_eq!(repo.object_format(), ObjectFormat::SHA1);

        assert!(layout.open(&did).unwrap().references().unwrap().is_empty());
        assert!(matches!(
            layout.create(&did),
            Err(GitError::AlreadyExists(_))
        ));
    }

    #[test]
    fn with_ref_txn_holds_the_ref_lock_across_its_whole_body() {
        use std::sync::Mutex;
        use std::sync::mpsc::channel;

        let (_dir, layout, did) = repo();
        let repo = layout.create(&did).unwrap();
        let contender_repo = layout.open(&did).unwrap();

        let order: Mutex<Vec<&str>> = Mutex::new(Vec::new());
        let order_ref = &order;
        let (contending, observed) = channel();

        std::thread::scope(|scope| {
            repo.with_ref_txn(|_txn| {
                order_ref.lock().unwrap().push("txn-enter");
                scope.spawn(move || {
                    contending.send(()).unwrap();
                    contender_repo.with_ref_lock(|| order_ref.lock().unwrap().push("contender"));
                });
                observed.recv().unwrap();
                std::thread::yield_now();
                order_ref.lock().unwrap().push("txn-exit");
            });
        });

        assert_eq!(
            *order.lock().unwrap(),
            ["txn-enter", "txn-exit", "contender"],
            "object migration runs inside the transaction body, so no other ref-lock holder can observe the half-applied push"
        );
    }

    #[test]
    fn create_with_sha256_object_format_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path()).with_object_format(ObjectFormat::SHA256);
        let did = RepoDid::new("did:plc:squid").unwrap();

        let repo = layout.create(&did).unwrap();
        assert_eq!(repo.object_format(), ObjectFormat::SHA256);
        let oid = Oid::from(repo.git().write_blob(b"hello sha256\n").unwrap().detach());
        assert_eq!(
            oid.to_hex().len(),
            64,
            "sha256 repo names objects with 32-byte digests"
        );

        let reopened = layout.open(&did).unwrap();
        assert_eq!(
            reopened.object_format(),
            ObjectFormat::SHA256,
            "object format survives reopen, read from repo config"
        );
    }

    #[test]
    fn compare_and_swap_governs_every_ref_write() {
        let (_dir, layout, did) = repo();
        let repo = layout.create(&did).unwrap();
        let main = head_ref();

        repo.update_ref(&RefUpdate::Create {
            name: main.clone(),
            new: oid(A),
        })
        .unwrap();
        assert!(
            repo.update_ref(&RefUpdate::Create {
                name: main.clone(),
                new: oid(B),
            })
            .is_err()
        );
        assert!(
            repo.update_ref(&RefUpdate::Update {
                name: main.clone(),
                old: oid(B),
                new: oid(A),
            })
            .is_err()
        );
        repo.update_ref(&RefUpdate::Update {
            name: main.clone(),
            old: oid(A),
            new: oid(B),
        })
        .unwrap();
        let refs = repo.references().unwrap();
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].target, oid(B));

        drop(repo);
        let repo = layout.open(&did).unwrap();
        assert_eq!(
            repo.find_ref(&main).unwrap(),
            Some(oid(B)),
            "update is visible after reopen"
        );

        repo.update_ref(&RefUpdate::Delete {
            name: main.clone(),
            old: oid(B),
        })
        .unwrap();
        assert!(repo.references().unwrap().is_empty());

        let x = RefName::new("refs/heads/x").unwrap();
        let y = RefName::new("refs/heads/y").unwrap();
        repo.update_refs(&[
            RefUpdate::Create {
                name: x.clone(),
                new: oid(A),
            },
            RefUpdate::Create {
                name: y.clone(),
                new: oid(A),
            },
        ])
        .unwrap();
        let result = repo.update_refs(&[
            RefUpdate::Update {
                name: x.clone(),
                old: oid(A),
                new: oid(B),
            },
            RefUpdate::Update {
                name: y.clone(),
                old: oid(B),
                new: oid(A),
            },
        ]);
        assert!(
            result.is_err(),
            "batch with one stale compare-and-swap must fail as a whole"
        );
        assert_eq!(
            repo.find_ref(&x).unwrap(),
            Some(oid(A)),
            "valid edit in failed batch must roll back"
        );
        assert_eq!(repo.find_ref(&y).unwrap(), Some(oid(A)));
    }

    #[test]
    fn ref_writes_leave_a_recoverable_reflog_under_the_knot_identity() {
        let (_dir, layout, did) = repo();
        let repo = layout.create(&did).unwrap();

        let committer = repo
            .git()
            .committer()
            .expect("committer is always pinned so reflog writes never depend on ambient config")
            .expect("pinned committer signature parses");
        assert_eq!(committer.name.to_string(), REFLOG_COMMITTER_NAME);
        assert_eq!(committer.email.to_string(), REFLOG_COMMITTER_EMAIL);

        repo.update_ref(&RefUpdate::Create {
            name: head_ref(),
            new: oid(A),
        })
        .unwrap();
        repo.update_ref(&RefUpdate::Update {
            name: head_ref(),
            old: oid(A),
            new: oid(B),
        })
        .unwrap();
        repo.update_ref(&RefUpdate::Create {
            name: RefName::new("refs/tags/v1").unwrap(),
            new: oid(A),
        })
        .unwrap();

        let logs = repo.git().git_dir().join("logs");
        let branch = std::fs::read_to_string(logs.join("refs/heads/main"))
            .expect("branch update must leave reflog so clobbering push is recoverable");
        assert!(
            branch.contains(A) && branch.contains(B) && branch.contains(REFLOG_COMMITTER_NAME),
            "branch reflog records both tips under knot identity:\n{branch}"
        );
        assert!(
            logs.join("refs/tags/v1").exists(),
            "force_create_reflog must log tags too, not just conventional refs/heads set"
        );

        let updates = repo.reflog_updates_since(UnixSeconds::new(0));
        let head_new: Vec<Oid> = updates
            .iter()
            .filter(|update| update.name == head_ref())
            .map(|update| update.new)
            .collect();
        assert!(
            head_new.contains(&oid(A)) && head_new.contains(&oid(B)),
            "both branch tips are recovered from reflog: {head_new:?}"
        );
        let create = updates
            .iter()
            .find(|update| update.name == head_ref() && update.new == oid(A))
            .unwrap();
        assert_eq!(create.old, None, "branch creation has no previous oid");
        let update = updates
            .iter()
            .find(|update| update.name == head_ref() && update.new == oid(B))
            .unwrap();
        assert_eq!(update.old, Some(oid(A)), "branch update records prior oid");
        assert!(
            updates
                .iter()
                .any(|update| update.name.as_str() == "refs/tags/v1" && update.new == oid(A)),
            "tag update is recovered too"
        );
        assert!(
            repo.reflog_updates_since(UnixSeconds::new(i64::MAX))
                .is_empty(),
            "horizon past every entry filters whole reflog out"
        );
    }

    #[test]
    fn advertisement_hides_reserved_refs_and_tracks_each_change() {
        let (_dir, layout, did) = repo();
        let repo = layout.create(&did).unwrap();
        let main = head_ref();
        let feature = RefName::new("refs/heads/feature").unwrap();

        repo.update_ref(&RefUpdate::Create {
            name: main.clone(),
            new: oid(A),
        })
        .unwrap();
        let first = repo.advertised_refs().unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].name.as_str(), "refs/heads/main");
        assert_eq!(
            repo.advertised_refs().unwrap(),
            first,
            "repeated advertisement with no ref change serves same answer"
        );

        repo.update_ref(&RefUpdate::Create {
            name: RefName::new("refs/cobs/org.tangled.graph.collaborator/limpet").unwrap(),
            new: oid(B),
        })
        .unwrap();
        let advertised = repo.advertised_refs().unwrap();
        assert_eq!(advertised.len(), 1, "cob ref is hidden from advertisement");
        assert_eq!(advertised[0].name.as_str(), "refs/heads/main");
        assert_eq!(repo.references().unwrap().len(), 2);
        assert_eq!(
            RefClass::of(&RefName::new("refs/cobs/x/y").unwrap()),
            RefClass::Cob
        );

        repo.update_ref(&RefUpdate::Create {
            name: feature.clone(),
            new: oid(B),
        })
        .unwrap();
        assert_eq!(
            repo.advertised_refs().unwrap().len(),
            2,
            "ref created after advertisement invalidates cached answer"
        );
        repo.update_ref(&RefUpdate::Delete {
            name: feature,
            old: oid(B),
        })
        .unwrap();
        assert_eq!(
            repo.advertised_refs().unwrap().len(),
            1,
            "delete after advertisement invalidates cached answer"
        );
    }

    #[test]
    fn each_reserved_namespace_covers_its_children_however_the_ref_is_spelled() {
        let cases = [
            ("refs/heads/main", RefClass::Public),
            ("refs/atproto", RefClass::Atproto),
            ("refs/atproto/commit", RefClass::Atproto),
            ("refs/atproto-mirror/commit", RefClass::Public),
            ("refs/cobs", RefClass::Cob),
            ("refs/cobs/org.tangled.knot.member/beef", RefClass::Cob),
            ("refs/cob-checkpoints", RefClass::Checkpoint),
            ("refs/cob-checkpoints/main", RefClass::Checkpoint),
            ("refs/hidden", RefClass::Hidden),
            ("refs/hidden/feature/main", RefClass::Hidden),
            ("refs/tngl", RefClass::Tngl),
            (
                "refs/tngl/keep/did%3aplc%3asquid/org.tangled.review.patch/x/y",
                RefClass::Tngl,
            ),
        ];
        cases.iter().for_each(|(raw, class)| {
            assert_eq!(
                RefClass::of(&RefName::new(*raw).unwrap()),
                *class,
                "{raw}: a namespace must cover its own name and its children"
            );
            assert_eq!(
                RefClass::of_revspec(raw),
                *class,
                "{raw}: an unparsed revspec must classify like a parsed RefName"
            );
            assert_eq!(
                RefClass::of_revspec(raw.strip_prefix("refs/").unwrap()),
                *class,
                "{raw}: the refs/ prefix is optional in a revspec"
            );
        });
    }

    #[test]
    fn every_ref_class_owns_one_namespace_and_the_classifier_maps_it_back() {
        let namespaces: Vec<&str> = RefClass::ALL
            .iter()
            .filter_map(|class| class.namespace())
            .collect();
        assert_eq!(
            namespaces.len(),
            RefClass::ALL.len() - 1,
            "Public is the only class without a namespace"
        );
        assert_eq!(
            namespaces.iter().collect::<HashSet<_>>().len(),
            namespaces.len(),
            "two classes on one namespace would route one class's refs through the other's rule"
        );
        RefClass::ALL
            .iter()
            .filter_map(|class| class.namespace().map(|namespace| (class, namespace)))
            .for_each(|(class, namespace)| {
                assert_eq!(
                    RefClass::of_revspec(namespace),
                    *class,
                    "{namespace}: a class the classifier doesn't know falls through to public"
                );
                assert_eq!(
                    RefClass::of_revspec(&format!("{namespace}/child")),
                    *class,
                    "{namespace}: a namespace must own its children"
                );
                assert_eq!(
                    RefClass::of_revspec(&format!("{namespace}-beside/child")),
                    RefClass::Public,
                    "{namespace}: a prefix match isn't a match, so this name stays public"
                );
            });
    }

    #[test]
    fn knot_writes_its_atproto_chain_and_advertisement_stops_at_main() {
        let (_dir, layout, did) = repo();
        let repo = layout.create(&did).unwrap();
        let chain = RefName::new("refs/atproto/commit").unwrap();
        repo.update_ref(&RefUpdate::Create {
            name: head_ref(),
            new: oid(A),
        })
        .unwrap();
        repo.update_ref(&RefUpdate::Create {
            name: chain.clone(),
            new: oid(B),
        })
        .unwrap();

        assert_eq!(
            repo.find_ref(&chain).unwrap(),
            Some(oid(B)),
            "the reservation is a wire rule, so the knot's own write still reaches the ref"
        );
        assert_eq!(
            repo.advertised_refs()
                .unwrap()
                .iter()
                .map(|record| record.name.as_str().to_string())
                .collect::<Vec<_>>(),
            vec!["refs/heads/main".to_string()],
            "a client can't push to the chain, so the advertisement mustn't offer it"
        );
        std::fs::write(repo.path().join("HEAD"), b"ref: refs/atproto/commit\n").unwrap();
        assert!(
            repo.default_branch()
                .is_err_and(|error| error.to_string().contains("not tied to a branch")),
            "out-of-band state should be seen as corruption otherwise cloning would go all the way to HEAD"
        );
        assert!(!repo.has_valid_head().unwrap());
        assert!(repo.head().is_none());
    }

    #[test]
    fn ensure_valid_head_points_to_first_pushed_branch() {
        let (_dir, layout, did) = repo();
        let repo = layout.create(&did).unwrap();

        // newly created repo has "unborn" HEAD (pointing to refs/heads/main)
        assert!(!repo.has_valid_head().unwrap());
        assert_eq!(repo.default_branch().unwrap().as_str(), "main");

        // pushing non-branch ref (e.g. tag or atproto) must not update HEAD
        let non_branch = RefName::new("refs/tags/v1.0.0").unwrap();
        let tag_updates = vec![RefUpdate::Create {
            name: non_branch.clone(),
            new: oid(A),
        }];
        assert_eq!(repo.ensure_valid_head(&tag_updates).unwrap(), None);
        assert!(repo.head().is_none());

        // pushing first branch is used as HEAD
        let master = RefName::new("refs/heads/master").unwrap();
        let master_updates = vec![RefUpdate::Create {
            name: master.clone(),
            new: oid(A),
        }];
        repo.update_refs(&master_updates).unwrap();

        let adopted = repo.ensure_valid_head(&master_updates).unwrap();
        assert_eq!(adopted, Some(BranchName::new("master").unwrap()));
        assert_eq!(repo.default_branch().unwrap().as_str(), "master");
        assert!(repo.has_valid_head().unwrap());
        assert_eq!(repo.find_ref(&master).unwrap(), Some(oid(A)));
        assert_eq!(
            repo.head(),
            Some(HeadRef {
                name: BranchName::new("master").unwrap(),
                target: oid(A),
            }),
            "HEAD resolves from refs alone, without reading the target object"
        );

        // a branch pushed while HEAD is already valid must not update
        let dev = RefName::new("refs/heads/dev").unwrap();
        let dev_updates = vec![RefUpdate::Create {
            name: dev.clone(),
            new: oid(B),
        }];
        repo.update_refs(&dev_updates).unwrap();
        let adopted_again = repo.ensure_valid_head(&dev_updates).unwrap();
        assert_eq!(adopted_again, None);
        assert_eq!(repo.default_branch().unwrap().as_str(), "master");
        assert!(repo.has_valid_head().unwrap());
    }

    #[test]
    fn a_ref_at_the_bare_namespace_name_blocks_its_children_on_both_write_paths() {
        let (_dir, layout, did) = repo();
        let repo = layout.create(&did).unwrap();
        repo.update_ref(&RefUpdate::Create {
            name: RefName::new("refs/atproto").unwrap(),
            new: oid(A),
        })
        .unwrap();

        let chain = RefUpdate::Create {
            name: RefName::new("refs/atproto/commit").unwrap(),
            new: oid(B),
        };
        [
            repo.update_ref(&chain),
            repo.update_refs(std::slice::from_ref(&chain)),
        ]
        .iter()
        .for_each(|outcome| {
            assert!(
                matches!(outcome, Err(GitError::AtomicRefs(message)) if message.contains("d/f conflict")),
                "gix must refuse the chain write as a d/f conflict, on whichever path the writer \
                 took: {outcome:?}"
            );
        });
    }

    #[test]
    fn the_df_screen_stores_every_name_git_allows_and_refuses_a_relative_path() {
        let (_dir, layout, did) = repo();
        let repo = layout.create(&did).unwrap();
        let awkward = ["refs/heads/a<b", "refs/heads/nul", "refs/heads/quo\"te"];
        awkward.iter().for_each(|raw| {
            let name = RefName::new(*raw).unwrap();
            repo.update_ref(&RefUpdate::Create {
                name: name.clone(),
                new: oid(A),
            })
            .unwrap_or_else(|error| {
                panic!("{raw} is a name git allows, so the d/f screen mustn't refuse it: {error}")
            });
            assert_eq!(repo.find_ref(&name).unwrap(), Some(oid(A)));
        });

        let blocked = RefUpdate::Create {
            name: RefName::new("refs/heads/a<b/deeper").unwrap(),
            new: oid(B),
        };
        assert!(
            matches!(repo.update_ref(&blocked), Err(GitError::AtomicRefs(message)) if message.contains("d/f conflict")),
            "the slow path must also refuse a write into a d/f conflict"
        );
    }

    #[test]
    fn advertisement_reflects_each_update_under_concurrent_readers() {
        let (_dir, layout, did) = repo();
        let repo = layout.create(&did).unwrap();
        let main = head_ref();
        repo.update_ref(&RefUpdate::Create {
            name: main.clone(),
            new: oid(A),
        })
        .unwrap();
        drop(repo);

        let stop = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            (0..4).for_each(|_| {
                scope.spawn(|| {
                    let reader = layout.open(&did).unwrap();
                    while !stop.load(Ordering::Relaxed) {
                        let refs = reader.advertised_refs().unwrap();
                        assert_eq!(refs.len(), 1, "live branch is advertised exactly once");
                        assert!(
                            refs[0].target == oid(A) || refs[0].target == oid(B),
                            "reader must never observe value branch never held"
                        );
                    }
                });
            });

            let writer = layout.open(&did).unwrap();
            (0..64).for_each(|round| {
                let (old, new) = if round % 2 == 0 {
                    (oid(A), oid(B))
                } else {
                    (oid(B), oid(A))
                };
                writer
                    .update_ref(&RefUpdate::Update {
                        name: main.clone(),
                        old,
                        new,
                    })
                    .unwrap();
                assert_eq!(
                    writer.advertised_refs().unwrap()[0].target,
                    new,
                    "advertisement taken after update reflects that update"
                );
            });
            stop.store(true, Ordering::Relaxed);
        });
    }

    #[test]
    fn create_honors_configured_default_branch() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path()).with_default_branch(BranchName::new("trunk").unwrap());
        let repo = layout
            .create(&RepoDid::new("did:plc:squid").unwrap())
            .unwrap();
        assert_eq!(repo.default_branch().unwrap().as_str(), "trunk");
    }

    #[test]
    fn concurrent_create_has_exactly_one_winner() {
        let (_dir, layout, did) = repo();
        layout.create(&did).unwrap();
        let main = head_ref();

        const C: &str = "3333333333333333333333333333333333333333";
        const D: &str = "4444444444444444444444444444444444444444";
        let winners = std::thread::scope(|scope| {
            let handles = [A, B, C, D].map(|hex| {
                let layout = layout.clone();
                let did = did.clone();
                let main = main.clone();
                scope.spawn(move || {
                    layout
                        .open(&did)
                        .unwrap()
                        .update_ref(&RefUpdate::Create {
                            name: main,
                            new: oid(hex),
                        })
                        .is_ok()
                })
            });
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .filter(|created| *created)
                .count()
        });

        assert_eq!(winners, 1, "concurrent creates of one ref mustn't both win");
        assert_eq!(layout.open(&did).unwrap().references().unwrap().len(), 1);
    }

    #[test]
    fn symref_cycle_does_not_overflow_references() {
        let (_dir, layout, did) = repo();
        let repo = layout.create(&did).unwrap();
        let symref = |name: &str, target: &str| RefEdit {
            change: Change::Update {
                log: LogChange {
                    mode: RefLog::AndReference,
                    force_create_reflog: false,
                    message: "cycle".into(),
                },
                expected: PreviousValue::Any,
                new: Target::Symbolic(FullName::try_from(target).unwrap()),
            },
            name: FullName::try_from(name).unwrap(),
            deref: false,
        };
        repo.git()
            .edit_reference(symref("refs/cycle/a", "refs/cycle/b"))
            .unwrap();
        repo.git()
            .edit_reference(symref("refs/cycle/b", "refs/cycle/a"))
            .unwrap();

        let refs = repo.references().unwrap();
        assert!(
            refs.iter()
                .all(|record| !record.name.as_str().starts_with("refs/cycle/")),
            "cyclic symref must be skipped, not resolved"
        );
    }

    #[test]
    fn bad_update_reveals_relevant_bad_ref_and_rolls_back() {
        let (_dir, _layout, _did, refs) = trait_store();
        let store: &dyn RefStore = &refs;
        let main = head_ref();

        store.update(&[create(main.clone(), A)]).unwrap();
        assert!(matches!(
            store.update(&[create(main.clone(), B)]),
            Err(RefUpdateError::CasConflict { name }) if name == main
        ));
        assert!(matches!(
            store.update(&[adjust(main.clone(), B, A)]),
            Err(RefUpdateError::CasConflict { .. })
        ));
        assert!(matches!(
            store.update(&[remove(main.clone(), B)]),
            Err(RefUpdateError::CasConflict { .. })
        ));

        let other = RefName::new("refs/heads/other").unwrap();
        assert!(matches!(
            store.update(&[adjust(main.clone(), B, A), create(other.clone(), A)]),
            Err(RefUpdateError::CasConflict { .. })
        ));
        assert_eq!(
            store.find(&other).unwrap(),
            None,
            "some of stale batch, even if good, doesn't get applied"
        );
        assert_eq!(store.find(&main).unwrap(), Some(oid(A)));

        let topic = RefName::new("refs/heads/topic").unwrap();
        store.update(&[create(topic.clone(), A)]).unwrap();
        let under = RefName::new("refs/heads/topic/edge").unwrap();
        assert!(matches!(
            store.update(&[create(under.clone(), B)]),
            Err(RefUpdateError::Rejected { name, .. }) if name == under
        ));
        assert_eq!(store.find(&topic).unwrap(), Some(oid(A)));
        assert_eq!(
            store.find(&under).unwrap(),
            None,
            "a name under a loose ref is absent, not a backend error"
        );
        assert!(matches!(
            store.update(&[adjust(under.clone(), A, B)]),
            Err(RefUpdateError::CasConflict { name }) if name == under
        ));
        assert!(matches!(
            store.update(&[remove(under.clone(), A)]),
            Err(RefUpdateError::CasConflict { name }) if name == under
        ));

        let broad = RefName::new("refs/heads/whole").unwrap();
        let nested = RefName::new("refs/heads/whole/nest").unwrap();
        assert!(matches!(
            store.update(&[create(broad.clone(), B), create(nested.clone(), B)]),
            Err(RefUpdateError::Rejected { .. })
        ));
        assert_eq!(store.find(&broad).unwrap(), None);
        assert_eq!(store.find(&nested).unwrap(), None);
    }

    #[test]
    fn nuked_and_recreated_repo_appears_w_new_advert() {
        let (_dir, layout, did, first) = trait_store();
        let retired = {
            let store: &dyn RefStore = &first;
            let old = RefName::new("refs/heads/old").unwrap();
            store.update(&[create(old, A)]).unwrap();
            assert_eq!(store.advertised(AdvertScope::Upload).unwrap().len(), 1);
            store.cache_token().0
        };
        let path = layout.repo_path(&did).unwrap();
        let opened_by_path = RepoRefs::shared(Repo::open(&path).unwrap());
        assert_eq!(opened_by_path.cache_token().0, retired);

        layout.remove(&did).unwrap();
        let second: &dyn RefStore = &RepoRefs::shared(layout.create(&did).unwrap());
        let fresh = RefName::new("refs/heads/fresh").unwrap();
        second.update(&[create(fresh.clone(), B)]).unwrap();

        assert_ne!(
            second.cache_token().0,
            retired,
            "recreation of new repo with same DID still creates new epoch"
        );
        assert_ne!(
            opened_by_path.cache_token().0,
            retired,
            "path that opens handle should have same dir's state. therefore shouldn't have nuked epoch"
        );
        assert_eq!(
            second
                .advertised(AdvertScope::Upload)
                .unwrap()
                .iter()
                .map(|record| record.name.as_str())
                .collect::<Vec<_>>(),
            vec![fresh.as_str()],
            "nuked repo doesn't have their cache staying around"
        );
    }
}
