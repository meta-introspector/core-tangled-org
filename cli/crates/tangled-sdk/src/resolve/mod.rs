//! Resolve handles and repository names to DIDs.
//!
//! The handlers of the client take DIDs only. Resolve a name to a DID first,
//! then give the DID to [`Tangled::repo`](crate::Tangled::repo) or
//! [`Tangled::user`](crate::Tangled::user).
//!
//! There are three resolvers. Each one is built on the one before it:
//!
//! - A [`Directory`] resolves handles to DIDs, and DIDs to identities.
//!   [`AppviewDirectory`] asks the appview. [`CachedDirectory`] keeps the
//!   results of another directory in a [`Cache`].
//! - A [`RepoDirectory`] resolves repository names to repository DIDs. It uses
//!   a [`CachedDirectory`] for the owner, and keeps its results in the same
//!   cache.
//! - A [`NameResolver`] has both, with one cache. The client has one.
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance();
//!
//! let repo = tangled.resolve_repo("tangled.org", "core").await?;
//! let user = tangled.resolve_user("alice.example.com").await?;
//!
//! let issues = tangled.repo(repo).issues().list().send().await?;
//! # Ok(())
//! # }
//! ```
//!
//! The default cache is a [`MemoryCache`]. To share results between processes,
//! implement [`Cache`] for your store, and give it to the resolver:
//!
//! ```no_run
//! # fn run(redis: impl tangled::resolve::Cache) -> tangled::Result<()> {
//! let resolver = tangled::resolve::NameResolver::new(
//!     tangled::transport::Http::default(),
//!     tangled::DEFAULT_APPVIEW,
//! )?
//! .cache(redis)
//! .policy(tangled::resolve::CachePolicy::default());
//!
//! let tangled = tangled::Tangled::builder().resolver(resolver).build();
//! # Ok(())
//! # }
//! ```

mod cache;

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use futures::future::BoxFuture;

pub use cache::{Cache, CacheKey, CachePolicy, CacheValue, MemoryCache, NoCache};

use crate::client::base_url;
use crate::error::{Error, Result};
use crate::models::identity::ResolveIdentity;
use crate::models::{Identity, Repo};
use crate::transport::Http;
use cache::Inflight;

const LOOKUPS_AT_ONCE: usize = 8;
const INVALID_HANDLE: &str = "handle.invalid";

/// The DID of a repository.
///
/// A repository has its own DID. It is not the DID of its owner. This type
/// keeps the two apart.
///
/// ```
/// let did: tangled::RepoDid = "did:plc:wshs7t2adsemcrrd4snkeqli".parse().unwrap();
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct RepoDid(jacquard_common::types::string::Did);

impl RepoDid {
    /// Uses `did` as the DID of a repository.
    pub fn new(did: jacquard_common::types::string::Did) -> Self {
        Self(did)
    }

    /// Returns the DID.
    pub fn as_did(&self) -> &jacquard_common::types::string::Did {
        &self.0
    }

    /// Returns the DID as text.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl std::ops::Deref for RepoDid {
    type Target = jacquard_common::types::string::Did;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl fmt::Display for RepoDid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.as_str())
    }
}

impl std::str::FromStr for RepoDid {
    type Err = Error;

    fn from_str(raw: &str) -> Result<Self> {
        jacquard_common::types::string::Did::new_owned(raw.trim())
            .map(Self)
            .map_err(|_| Error::invalid("repository DID", raw))
    }
}

impl From<&RepoDid> for RepoDid {
    fn from(did: &RepoDid) -> Self {
        did.clone()
    }
}

impl From<&Repo> for RepoDid {
    fn from(repo: &Repo) -> Self {
        Self(repo.did.clone())
    }
}

impl From<Repo> for RepoDid {
    fn from(repo: Repo) -> Self {
        Self(repo.did)
    }
}

/// Resolves handles to DIDs, and DIDs to identities.
///
/// The methods return [`Error::NotFound`] when the handle or the DID does not
/// exist. Implement this trait to resolve in a different way, and give it to
/// [`NameResolver::directory`].
pub trait Directory: Send + Sync + 'static {
    /// Resolves a handle to a DID. A DID comes back with no request.
    fn resolve<'a>(
        &'a self,
        handle: &'a str,
    ) -> BoxFuture<'a, Result<jacquard_common::types::string::Did>>;

    /// Gets the identity of a DID.
    fn lookup<'a>(
        &'a self,
        did: &'a jacquard_common::types::string::Did,
    ) -> BoxFuture<'a, Result<Identity>>;

    /// Forgets what the directory knows about a handle or a DID. The default
    /// does nothing.
    fn purge<'a>(&'a self, _identifier: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Resolves many handles. The results are in the same order as `handles`.
    fn resolve_many<'a>(
        &'a self,
        handles: &'a [String],
    ) -> BoxFuture<'a, Vec<Result<jacquard_common::types::string::Did>>> {
        Box::pin(
            futures::stream::iter(handles)
                .map(|handle| self.resolve(handle))
                .buffered(LOOKUPS_AT_ONCE)
                .collect(),
        )
    }

    /// Gets many identities. The results are in the same order as `dids`.
    fn lookup_many<'a>(
        &'a self,
        dids: &'a [jacquard_common::types::string::Did],
    ) -> BoxFuture<'a, Vec<Result<Identity>>> {
        Box::pin(
            futures::stream::iter(dids)
                .map(|did| self.lookup(did))
                .buffered(LOOKUPS_AT_ONCE)
                .collect(),
        )
    }
}

impl<D: Directory + ?Sized> Directory for Arc<D> {
    fn resolve<'a>(
        &'a self,
        handle: &'a str,
    ) -> BoxFuture<'a, Result<jacquard_common::types::string::Did>> {
        (**self).resolve(handle)
    }

    fn lookup<'a>(
        &'a self,
        did: &'a jacquard_common::types::string::Did,
    ) -> BoxFuture<'a, Result<Identity>> {
        (**self).lookup(did)
    }

    fn purge<'a>(&'a self, identifier: &'a str) -> BoxFuture<'a, ()> {
        (**self).purge(identifier)
    }
}

fn normal(identifier: &str) -> String {
    identifier.trim().trim_start_matches('@').to_lowercase()
}

fn as_did(identifier: &str) -> Option<Result<jacquard_common::types::string::Did>> {
    identifier.starts_with("did:").then(|| {
        jacquard_common::types::string::Did::new_owned(identifier)
            .map_err(|_| Error::invalid("did", identifier))
    })
}

/// A [`Directory`] that asks the appview, with
/// `blue.microcosm.identity.resolveMiniDoc`.
#[derive(Clone)]
pub struct AppviewDirectory {
    http: Http,
    appview: String,
}

impl fmt::Debug for AppviewDirectory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppviewDirectory")
            .field("appview", &self.appview)
            .finish_non_exhaustive()
    }
}

impl AppviewDirectory {
    /// Makes a directory that asks `appview`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if `appview` is not a valid service URL.
    pub fn new(http: Http, appview: impl AsRef<str>) -> Result<Self> {
        Ok(Self {
            http,
            appview: base_url(appview.as_ref())?,
        })
    }

    async fn mini_doc(&self, identifier: &str) -> Result<Identity> {
        crate::client::call(
            &self.http,
            &self.appview,
            &ResolveIdentity {
                identifier: identifier.to_owned(),
            },
            &jacquard_common::xrpc::CallOptions::default(),
        )
        .await
        .map_err(|error| {
            if error.is_not_found() || error.status().is_some_and(|s| s.as_u16() == 400) {
                Error::NotFound {
                    what: format!("identity `{identifier}`"),
                }
            } else {
                error
            }
        })
    }
}

impl Directory for AppviewDirectory {
    fn resolve<'a>(
        &'a self,
        handle: &'a str,
    ) -> BoxFuture<'a, Result<jacquard_common::types::string::Did>> {
        Box::pin(async move {
            let handle = normal(handle);
            if let Some(did) = as_did(&handle) {
                return did;
            }
            Ok(self.mini_doc(&handle).await?.did)
        })
    }

    fn lookup<'a>(
        &'a self,
        did: &'a jacquard_common::types::string::Did,
    ) -> BoxFuture<'a, Result<Identity>> {
        Box::pin(self.mini_doc(did.as_str()))
    }
}

#[derive(Clone)]
struct Shared {
    cache: Arc<dyn Cache>,
    policy: CachePolicy,
    inflight: Arc<Inflight>,
}

impl Shared {
    async fn through<T, F>(
        &self,
        key: CacheKey,
        what: impl Fn() -> String,
        fetch: F,
        wrap: impl FnOnce(&T) -> (CacheValue, Duration),
        unwrap: impl Fn(CacheValue) -> Option<T>,
    ) -> Result<T>
    where
        F: Future<Output = Result<T>>,
    {
        let cached = |value: Option<CacheValue>| match value {
            Some(CacheValue::Missing) => Some(Err(Error::NotFound { what: what() })),
            Some(value) => unwrap(value).map(Ok),
            None => None,
        };
        if let Some(found) = cached(self.cache.get(&key).await) {
            return found;
        }
        let slot = self.inflight.slot(&key);
        let guard = slot.lock().await;
        let result = match cached(self.cache.get(&key).await) {
            Some(found) => found,
            None => {
                let result = fetch.await;
                match &result {
                    Ok(found) => {
                        let (value, ttl) = wrap(found);
                        self.cache.put(key.clone(), value, ttl).await;
                    }
                    Err(error) if error.is_not_found() => {
                        self.cache
                            .put(key.clone(), CacheValue::Missing, self.policy.miss)
                            .await;
                    }
                    Err(_) => {}
                }
                result
            }
        };
        drop(guard);
        drop(slot);
        self.inflight.done(&key);
        result
    }
}

/// A [`Directory`] that keeps the results of another directory in a
/// [`Cache`].
///
/// Many lookups of one key at the same time send one request. The cache keeps
/// "not found" results for [`CachePolicy::miss`]. It does not keep other
/// errors.
#[derive(Clone)]
pub struct CachedDirectory {
    inner: Arc<dyn Directory>,
    shared: Shared,
}

impl fmt::Debug for CachedDirectory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CachedDirectory")
            .field("policy", &self.shared.policy)
            .finish_non_exhaustive()
    }
}

impl CachedDirectory {
    /// Keeps the results of `inner` in `cache`.
    pub fn new(inner: impl Directory, cache: Arc<dyn Cache>, policy: CachePolicy) -> Self {
        Self {
            inner: Arc::new(inner),
            shared: Shared {
                cache,
                policy,
                inflight: Arc::default(),
            },
        }
    }

    /// Returns the cache.
    pub fn cache(&self) -> &Arc<dyn Cache> {
        &self.shared.cache
    }

    /// Returns the cache policy.
    pub fn policy(&self) -> CachePolicy {
        self.shared.policy
    }
}

impl Directory for CachedDirectory {
    fn resolve<'a>(
        &'a self,
        handle: &'a str,
    ) -> BoxFuture<'a, Result<jacquard_common::types::string::Did>> {
        Box::pin(async move {
            let handle = normal(handle);
            if let Some(did) = as_did(&handle) {
                return did;
            }
            let hit = self.shared.policy.hit;
            self.shared
                .through(
                    CacheKey::Handle(handle.clone()),
                    || format!("identity `{handle}`"),
                    self.inner.resolve(&handle),
                    |did| (CacheValue::Did(did.clone()), hit),
                    |value| match value {
                        CacheValue::Did(did) => Some(did),
                        _ => None,
                    },
                )
                .await
        })
    }

    fn lookup<'a>(
        &'a self,
        did: &'a jacquard_common::types::string::Did,
    ) -> BoxFuture<'a, Result<Identity>> {
        Box::pin(async move {
            let policy = self.shared.policy;
            self.shared
                .through(
                    CacheKey::Identity(did.clone()),
                    || format!("identity `{did}`"),
                    self.inner.lookup(did),
                    |identity| {
                        let ttl = match identity.handle == INVALID_HANDLE {
                            true => policy.invalid_handle,
                            false => policy.hit,
                        };
                        (CacheValue::Identity(identity.clone()), ttl)
                    },
                    |value| match value {
                        CacheValue::Identity(identity) => Some(identity),
                        _ => None,
                    },
                )
                .await
        })
    }

    fn purge<'a>(&'a self, identifier: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let identifier = normal(identifier);
            let key = match as_did(&identifier) {
                Some(Ok(did)) => CacheKey::Identity(did),
                _ => CacheKey::Handle(identifier.clone()),
            };
            self.shared.cache.purge(&key).await;
            self.inner.purge(&identifier).await;
        })
    }
}

/// Resolves repository names to repository DIDs, and gets repository records.
///
/// It resolves the owner with a [`CachedDirectory`], and keeps its own results
/// in the cache of that directory.
#[derive(Clone)]
pub struct RepoDirectory {
    users: CachedDirectory,
    http: Http,
    appview: String,
}

impl fmt::Debug for RepoDirectory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RepoDirectory")
            .field("appview", &self.appview)
            .finish_non_exhaustive()
    }
}

impl RepoDirectory {
    /// Makes a repository directory over `users`. It asks `appview` for the
    /// repositories.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if `appview` is not a valid service URL.
    pub fn new(users: CachedDirectory, http: Http, appview: impl AsRef<str>) -> Result<Self> {
        Ok(Self {
            users,
            http,
            appview: base_url(appview.as_ref())?,
        })
    }

    /// Returns the directory of the owners.
    pub fn users(&self) -> &CachedDirectory {
        &self.users
    }

    /// Resolves a repository to its DID. The owner is a handle or a DID.
    ///
    /// # Errors
    ///
    /// - [`Error::Invalid`] if `owner` is not a handle or a DID, or `name` is
    ///   empty.
    /// - [`Error::NotFound`] if the owner or the repository does not exist.
    pub async fn resolve(&self, owner: &str, name: &str) -> Result<RepoDid> {
        let name = repo_name(name)?;
        let owner_did = self.users.resolve(owner).await?;
        let hit = self.users.shared.policy.hit;
        let shared = self.users.shared.clone();
        shared
            .through(
                CacheKey::RepoName {
                    owner: owner_did.clone(),
                    name: name.to_owned(),
                },
                || described(owner, name),
                async {
                    let repo = self.by_name(&owner_did, name).await?;
                    let did = RepoDid::new(repo.did.clone());
                    self.users
                        .shared
                        .cache
                        .put(
                            CacheKey::Repo(repo.did.clone()),
                            CacheValue::Repo(Box::new(repo)),
                            hit,
                        )
                        .await;
                    Ok(did)
                },
                |did: &RepoDid| (CacheValue::Did(did.as_did().clone()), hit),
                |value| match value {
                    CacheValue::Did(did) => Some(RepoDid::new(did)),
                    _ => None,
                },
            )
            .await
    }

    /// Resolves many repositories, each by its owner and its name. The
    /// results are in the same order as `repos`.
    pub async fn resolve_many<I, O, N>(&self, repos: I) -> Vec<Result<RepoDid>>
    where
        I: IntoIterator<Item = (O, N)>,
        O: AsRef<str>,
        N: AsRef<str>,
    {
        let repos: Vec<(O, N)> = repos.into_iter().collect();
        futures::stream::iter(&repos)
            .map(|(owner, name)| self.resolve(owner.as_ref(), name.as_ref()))
            .buffered(LOOKUPS_AT_ONCE)
            .collect()
            .await
    }

    /// Gets the record of a repository.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`] if the repository does not exist.
    pub async fn lookup(&self, did: &RepoDid) -> Result<Repo> {
        let hit = self.users.shared.policy.hit;
        self.users
            .shared
            .through(
                CacheKey::Repo(did.as_did().clone()),
                || format!("repository {did}"),
                self.by_did(did),
                |repo: &Repo| (CacheValue::Repo(Box::new(repo.clone())), hit),
                |value| match value {
                    CacheValue::Repo(repo) => Some(*repo),
                    _ => None,
                },
            )
            .await
    }

    /// Forgets the DID of a repository, by its owner and its name.
    pub async fn purge(&self, owner: &str, name: &str) {
        if let Ok(owner) = self.users.resolve(owner).await {
            let key = CacheKey::RepoName {
                owner,
                name: name.trim().to_owned(),
            };
            self.users.shared.cache.purge(&key).await;
        }
    }

    /// Forgets the record of a repository.
    pub async fn purge_record(&self, did: &RepoDid) {
        let key = CacheKey::Repo(did.as_did().clone());
        self.users.shared.cache.purge(&key).await;
    }

    async fn by_name(
        &self,
        owner: &jacquard_common::types::string::Did,
        name: &str,
    ) -> Result<Repo> {
        let output = crate::client::call(
            &self.http,
            &self.appview,
            &lexicons::org_tangled::repo::get_repo_by_name::GetRepoByName {
                owner: owner.clone(),
                name: jacquard_common::SmolStr::new(name),
            },
            &jacquard_common::xrpc::CallOptions::default(),
        )
        .await
        .map_err(|error| not_found(error, described(owner.as_str(), name)))?;
        let manifest = serde_json::to_value(&output.value).unwrap_or_default();
        let mut repo = Repo::from_parts(
            output.uri,
            output.cid,
            output.knot.as_deref(),
            manifest,
            Some(name),
        )?;
        repo.owner.get_or_insert(owner.clone());
        Ok(repo)
    }

    async fn by_did(&self, did: &RepoDid) -> Result<Repo> {
        let output = crate::client::call(
            &self.http,
            &self.appview,
            &lexicons::org_tangled::repo::get_repo_by_repo_did::GetRepoByRepoDid {
                repo_did: did.as_did().clone(),
            },
            &jacquard_common::xrpc::CallOptions::default(),
        )
        .await
        .map_err(|error| not_found(error, format!("repository {did}")))?;
        let manifest = serde_json::to_value(&output.value).unwrap_or_default();
        Repo::from_parts(
            output.uri,
            output.cid,
            output.knot.as_deref(),
            manifest,
            None,
        )
    }
}

fn repo_name(name: &str) -> Result<&str> {
    let name = name.trim();
    match name.is_empty() {
        true => Err(Error::invalid("repository name", name)),
        false => Ok(name),
    }
}

fn described(owner: &str, name: &str) -> String {
    format!("repository `{name}` of `{owner}`")
}

fn not_found(error: Error, what: String) -> Error {
    if error.is_not_found() {
        Error::NotFound { what }
    } else {
        error
    }
}

/// Resolves users and repositories, with one cache.
///
/// The client has one. Get it with
/// [`Tangled::resolver`](crate::Tangled::resolver), or set your own with
/// [`TangledBuilder::resolver`](crate::TangledBuilder::resolver).
#[derive(Clone)]
pub struct NameResolver {
    http: Http,
    appview: String,
    directory: Arc<dyn Directory>,
    repos: RepoDirectory,
}

impl fmt::Debug for NameResolver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NameResolver")
            .field("appview", &self.appview)
            .field("policy", &self.repos.users.shared.policy)
            .finish_non_exhaustive()
    }
}

impl NameResolver {
    /// Makes a resolver that asks `appview`, with a [`MemoryCache`] and the
    /// default [`CachePolicy`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if `appview` is not a valid service URL.
    pub fn new(http: Http, appview: impl AsRef<str>) -> Result<Self> {
        let appview = base_url(appview.as_ref())?;
        let directory: Arc<dyn Directory> =
            Arc::new(AppviewDirectory::new(http.clone(), &appview)?);
        Self::assemble(
            http,
            appview,
            directory,
            Arc::new(MemoryCache::default()),
            CachePolicy::default(),
        )
    }

    fn assemble(
        http: Http,
        appview: String,
        directory: Arc<dyn Directory>,
        cache: Arc<dyn Cache>,
        policy: CachePolicy,
    ) -> Result<Self> {
        let users = CachedDirectory::new(Arc::clone(&directory), cache, policy);
        let repos = RepoDirectory::new(users, http.clone(), &appview)?;
        Ok(Self {
            http,
            appview,
            directory,
            repos,
        })
    }

    fn rebuild(
        self,
        directory: Arc<dyn Directory>,
        cache: Arc<dyn Cache>,
        policy: CachePolicy,
    ) -> Self {
        let users = CachedDirectory::new(Arc::clone(&directory), cache, policy);
        let repos = RepoDirectory {
            users,
            http: self.http.clone(),
            appview: self.appview.clone(),
        };
        Self {
            directory,
            repos,
            ..self
        }
    }

    /// Keeps the results in `cache`.
    #[must_use]
    pub fn cache(self, cache: impl Cache) -> Self {
        self.shared_cache(Arc::new(cache))
    }

    /// Keeps the results in a cache that you share with other resolvers.
    #[must_use]
    pub fn shared_cache(self, cache: Arc<dyn Cache>) -> Self {
        let directory = Arc::clone(&self.directory);
        let policy = self.repos.users.shared.policy;
        self.rebuild(directory, cache, policy)
    }

    /// Sets how long the cache keeps each result.
    #[must_use]
    pub fn policy(self, policy: CachePolicy) -> Self {
        let directory = Arc::clone(&self.directory);
        let cache = Arc::clone(&self.repos.users.shared.cache);
        self.rebuild(directory, cache, policy)
    }

    /// Resolves handles with `directory`. The resolver keeps its results in
    /// the cache.
    #[must_use]
    pub fn directory(self, directory: impl Directory) -> Self {
        let cache = Arc::clone(&self.repos.users.shared.cache);
        let policy = self.repos.users.shared.policy;
        self.rebuild(Arc::new(directory), cache, policy)
    }

    /// Returns the cached directory of the users.
    pub fn users(&self) -> &CachedDirectory {
        &self.repos.users
    }

    /// Returns the repository directory.
    pub fn repos(&self) -> &RepoDirectory {
        &self.repos
    }

    /// Resolves a handle to a DID. A DID comes back with no request.
    ///
    /// # Errors
    ///
    /// - [`Error::Invalid`] if `user` starts with `did:` but is not a DID.
    /// - [`Error::NotFound`] if the handle does not exist.
    pub async fn resolve_user(&self, user: &str) -> Result<jacquard_common::types::string::Did> {
        self.repos.users.resolve(user).await
    }

    /// Resolves many handles. The results are in the same order as `users`.
    pub async fn resolve_users<I>(
        &self,
        users: I,
    ) -> Vec<Result<jacquard_common::types::string::Did>>
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        let users: Vec<String> = users.into_iter().map(Into::into).collect();
        self.repos.users.resolve_many(&users).await
    }

    /// Gets the identity of a DID.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`] if the DID does not exist.
    pub async fn lookup_user(&self, did: &jacquard_common::types::string::Did) -> Result<Identity> {
        self.repos.users.lookup(did).await
    }

    /// Gets many identities. The results are in the same order as `dids`.
    pub async fn lookup_users(
        &self,
        dids: &[jacquard_common::types::string::Did],
    ) -> Vec<Result<Identity>> {
        self.repos.users.lookup_many(dids).await
    }

    /// Resolves a repository to its DID. The owner is a handle or a DID.
    ///
    /// # Errors
    ///
    /// - [`Error::Invalid`] if `owner` is not a handle or a DID, or `name` is
    ///   empty.
    /// - [`Error::NotFound`] if the owner or the repository does not exist.
    pub async fn resolve_repo(&self, owner: &str, name: &str) -> Result<RepoDid> {
        self.repos.resolve(owner, name).await
    }

    /// Resolves many repositories, each by its owner and its name. The
    /// results are in the same order as `repos`.
    pub async fn resolve_repos<I, O, N>(&self, repos: I) -> Vec<Result<RepoDid>>
    where
        I: IntoIterator<Item = (O, N)>,
        O: AsRef<str>,
        N: AsRef<str>,
    {
        self.repos.resolve_many(repos).await
    }

    /// Gets the record of a repository.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`] if the repository does not exist.
    pub async fn lookup_repo(&self, did: &RepoDid) -> Result<Repo> {
        self.repos.lookup(did).await
    }

    /// Forgets what the resolver knows about a handle or a DID.
    pub async fn purge_user(&self, user: &str) {
        self.repos.users.purge(user).await;
    }

    /// Forgets the DID of a repository, by its owner and its name.
    pub async fn purge_repo(&self, owner: &str, name: &str) {
        self.repos.purge(owner, name).await;
    }

    /// Forgets the record of a repository.
    pub async fn purge_repo_record(&self, did: &RepoDid) {
        self.repos.purge_record(did).await;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn did(raw: &str) -> jacquard_common::types::string::Did {
        jacquard_common::types::string::Did::new_owned(raw).unwrap()
    }

    #[derive(Default)]
    struct Counting {
        calls: AtomicUsize,
    }

    impl Directory for Counting {
        fn resolve<'a>(
            &'a self,
            handle: &'a str,
        ) -> BoxFuture<'a, Result<jacquard_common::types::string::Did>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                futures_timer::Delay::new(Duration::from_millis(20)).await;
                match handle {
                    "gone.test" => Err(Error::NotFound {
                        what: handle.to_owned(),
                    }),
                    "flaky.test" => Err(Error::invalid("handle", handle)),
                    _ => Ok(did("did:plc:alice")),
                }
            })
        }

        fn lookup<'a>(
            &'a self,
            did: &'a jacquard_common::types::string::Did,
        ) -> BoxFuture<'a, Result<Identity>> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                Ok(Identity {
                    did: did.clone(),
                    handle: INVALID_HANDLE.to_owned(),
                    pds: "https://pds.test".to_owned(),
                    signing_key: None,
                })
            })
        }
    }

    fn cached(inner: Arc<Counting>) -> CachedDirectory {
        CachedDirectory::new(
            inner,
            Arc::new(MemoryCache::new(100)),
            CachePolicy::default(),
        )
    }

    #[test]
    fn hits_and_misses_are_kept() {
        futures::executor::block_on(async {
            let inner = Arc::new(Counting::default());
            let directory = cached(Arc::clone(&inner));
            assert_eq!(
                directory.resolve("@Alice.test").await.unwrap(),
                did("did:plc:alice")
            );
            assert_eq!(
                directory.resolve("alice.test").await.unwrap(),
                did("did:plc:alice")
            );
            assert!(
                directory
                    .resolve("gone.test")
                    .await
                    .unwrap_err()
                    .is_not_found()
            );
            assert!(
                directory
                    .resolve("gone.test")
                    .await
                    .unwrap_err()
                    .is_not_found()
            );
            assert_eq!(inner.calls.load(Ordering::SeqCst), 2);
        });
    }

    #[test]
    fn other_errors_are_not_kept() {
        futures::executor::block_on(async {
            let inner = Arc::new(Counting::default());
            let directory = cached(Arc::clone(&inner));
            assert!(directory.resolve("flaky.test").await.is_err());
            assert!(directory.resolve("flaky.test").await.is_err());
            assert_eq!(inner.calls.load(Ordering::SeqCst), 2);
        });
    }

    #[test]
    fn a_did_needs_no_request() {
        futures::executor::block_on(async {
            let inner = Arc::new(Counting::default());
            let directory = cached(Arc::clone(&inner));
            assert_eq!(
                directory.resolve("did:plc:bob").await.unwrap(),
                did("did:plc:bob")
            );
            assert_eq!(inner.calls.load(Ordering::SeqCst), 0);
        });
    }

    #[test]
    fn lookups_at_the_same_time_send_one_request() {
        futures::executor::block_on(async {
            let inner = Arc::new(Counting::default());
            let directory = cached(Arc::clone(&inner));
            let handles: Vec<String> = (0..20).map(|_| "alice.test".to_owned()).collect();
            let results = directory.resolve_many(&handles).await;
            assert!(results.iter().all(Result::is_ok));
            assert_eq!(inner.calls.load(Ordering::SeqCst), 1);
        });
    }
}
