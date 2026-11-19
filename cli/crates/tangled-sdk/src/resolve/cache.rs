use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;

use crate::models::{Identity, Repo};

/// A key in a [`Cache`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub enum CacheKey {
    /// The DID of a handle.
    Handle(String),
    /// The identity of a DID.
    Identity(jacquard_common::types::string::Did),
    /// The DID of a repository, by its owner and its name.
    RepoName {
        /// The DID of the owner.
        owner: jacquard_common::types::string::Did,
        /// The name of the repository.
        name: String,
    },
    /// The record of a repository, by the DID of the repository.
    Repo(jacquard_common::types::string::Did),
}

impl fmt::Display for CacheKey {
    /// Writes the key as text, for stores that keep text keys.
    ///
    /// ```
    /// # use tangled::resolve::CacheKey;
    /// assert_eq!(CacheKey::Handle("alice.test".into()).to_string(), "handle/alice.test");
    /// ```
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Handle(handle) => write!(f, "handle/{handle}"),
            Self::Identity(did) => write!(f, "identity/{did}"),
            Self::RepoName { owner, name } => write!(f, "repo-name/{owner}/{name}"),
            Self::Repo(did) => write!(f, "repo/{did}"),
        }
    }
}

/// A value in a [`Cache`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub enum CacheValue {
    /// A DID.
    Did(jacquard_common::types::string::Did),
    /// An identity.
    Identity(Identity),
    /// A repository record.
    Repo(Box<Repo>),
    /// The server said that the thing does not exist.
    Missing,
}

/// How long a [`NameResolver`](super::NameResolver) keeps each result.
///
/// The defaults are the same as the defaults of the Go identity directory of
/// indigo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachePolicy {
    /// How long to keep a result that the server found. The default is one
    /// hour.
    pub hit: Duration,
    /// How long to keep a "not found" result. The default is two minutes.
    pub miss: Duration,
    /// How long to keep an identity whose handle does not resolve back to its
    /// DID. The default is five minutes.
    pub invalid_handle: Duration,
}

impl Default for CachePolicy {
    fn default() -> Self {
        Self {
            hit: Duration::from_secs(60 * 60),
            miss: Duration::from_secs(2 * 60),
            invalid_handle: Duration::from_secs(5 * 60),
        }
    }
}

/// Keeps the results of a [`NameResolver`](super::NameResolver).
///
/// The cache only keeps values. The resolver decides what to keep and for how
/// long. Implement this trait to keep the results in Redis, in a file, or in
/// another store. Errors of the store are the store's concern: return `None`
/// from `get` when you cannot read a value.
///
/// ```
/// use std::collections::HashMap;
/// use std::sync::Mutex;
/// use std::time::Duration;
///
/// use futures::future::BoxFuture;
/// use tangled::resolve::{Cache, CacheKey, CacheValue};
///
/// #[derive(Default)]
/// struct Forever(Mutex<HashMap<String, CacheValue>>);
///
/// impl Cache for Forever {
///     fn get<'a>(&'a self, key: &'a CacheKey) -> BoxFuture<'a, Option<CacheValue>> {
///         Box::pin(async move { self.0.lock().unwrap().get(&key.to_string()).cloned() })
///     }
///
///     fn put(&self, key: CacheKey, value: CacheValue, _ttl: Duration) -> BoxFuture<'_, ()> {
///         Box::pin(async move {
///             self.0.lock().unwrap().insert(key.to_string(), value);
///         })
///     }
///
///     fn purge<'a>(&'a self, key: &'a CacheKey) -> BoxFuture<'a, ()> {
///         Box::pin(async move {
///             self.0.lock().unwrap().remove(&key.to_string());
///         })
///     }
/// }
/// ```
pub trait Cache: Send + Sync + 'static {
    /// Returns the value for `key`, if the cache has one that did not expire.
    fn get<'a>(&'a self, key: &'a CacheKey) -> BoxFuture<'a, Option<CacheValue>>;
    /// Keeps `value` for `key` for the time `ttl`.
    fn put(&self, key: CacheKey, value: CacheValue, ttl: Duration) -> BoxFuture<'_, ()>;
    /// Removes the value for `key`.
    fn purge<'a>(&'a self, key: &'a CacheKey) -> BoxFuture<'a, ()>;
}

/// A [`Cache`] that keeps no values.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoCache;

impl Cache for NoCache {
    fn get<'a>(&'a self, _key: &'a CacheKey) -> BoxFuture<'a, Option<CacheValue>> {
        Box::pin(async { None })
    }

    fn put(&self, _key: CacheKey, _value: CacheValue, _ttl: Duration) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }

    fn purge<'a>(&'a self, _key: &'a CacheKey) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

/// A [`Cache`] in the memory of the process.
///
/// When the cache is full, it removes the expired values first, then the value
/// that expires first.
///
/// ```
/// let cache = tangled::resolve::MemoryCache::new(10_000);
/// ```
#[derive(Debug)]
pub struct MemoryCache {
    capacity: usize,
    entries: Mutex<HashMap<CacheKey, (CacheValue, Instant)>>,
}

impl MemoryCache {
    /// Makes a cache that keeps at most `capacity` values.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<CacheKey, (CacheValue, Instant)>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Default for MemoryCache {
    fn default() -> Self {
        Self::new(10_000)
    }
}

impl Cache for MemoryCache {
    fn get<'a>(&'a self, key: &'a CacheKey) -> BoxFuture<'a, Option<CacheValue>> {
        Box::pin(async move {
            let mut entries = self.lock();
            match entries.get(key) {
                Some((value, expires)) if *expires > Instant::now() => Some(value.clone()),
                Some(_) => {
                    entries.remove(key);
                    None
                }
                None => None,
            }
        })
    }

    fn put(&self, key: CacheKey, value: CacheValue, ttl: Duration) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let now = Instant::now();
            let mut entries = self.lock();
            if entries.len() >= self.capacity && !entries.contains_key(&key) {
                entries.retain(|_, (_, expires)| *expires > now);
                if entries.len() >= self.capacity
                    && let Some(first) = entries
                        .iter()
                        .min_by_key(|(_, (_, expires))| *expires)
                        .map(|(key, _)| key.clone())
                {
                    entries.remove(&first);
                }
            }
            entries.insert(key, (value, now + ttl));
        })
    }

    fn purge<'a>(&'a self, key: &'a CacheKey) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.lock().remove(key);
        })
    }
}

#[derive(Default)]
pub(crate) struct Inflight(Mutex<HashMap<CacheKey, Arc<futures::lock::Mutex<()>>>>);

impl Inflight {
    pub(crate) fn slot(&self, key: &CacheKey) -> Arc<futures::lock::Mutex<()>> {
        let mut slots = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Arc::clone(slots.entry(key.clone()).or_default())
    }

    pub(crate) fn done(&self, key: &CacheKey) {
        let mut slots = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slots
            .get(key)
            .is_some_and(|slot| Arc::strong_count(slot) == 1)
        {
            slots.remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn did(raw: &str) -> jacquard_common::types::string::Did {
        jacquard_common::types::string::Did::new_owned(raw).unwrap()
    }

    #[test]
    fn values_expire() {
        futures::executor::block_on(async {
            let cache = MemoryCache::new(10);
            let key = CacheKey::Handle("a.test".into());
            cache
                .put(
                    key.clone(),
                    CacheValue::Did(did("did:plc:a")),
                    Duration::ZERO,
                )
                .await;
            assert_eq!(cache.get(&key).await, None);
            cache
                .put(key.clone(), CacheValue::Missing, Duration::from_secs(60))
                .await;
            assert_eq!(cache.get(&key).await, Some(CacheValue::Missing));
            cache.purge(&key).await;
            assert_eq!(cache.get(&key).await, None);
        });
    }

    #[test]
    fn a_full_cache_drops_the_first_to_expire() {
        futures::executor::block_on(async {
            let cache = MemoryCache::new(2);
            let key = |name: &str| CacheKey::Handle(name.into());
            cache
                .put(key("a"), CacheValue::Missing, Duration::from_secs(10))
                .await;
            cache
                .put(key("b"), CacheValue::Missing, Duration::from_secs(60))
                .await;
            cache
                .put(key("c"), CacheValue::Missing, Duration::from_secs(60))
                .await;
            assert_eq!(cache.get(&key("a")).await, None);
            assert!(cache.get(&key("b")).await.is_some());
            assert!(cache.get(&key("c")).await.is_some());
        });
    }
}
