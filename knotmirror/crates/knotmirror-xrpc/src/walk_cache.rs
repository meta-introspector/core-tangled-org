use std::collections::{HashMap, hash_map::Entry};
use std::future::Future;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use gix::{
    ObjectId,
    bstr::{BStr, BString},
};
use jacquard_common::types::did::Did;
use lexicons::org_tangled::git::{Commit, Signature};
use quick_cache::{OptionsBuilder, Weighter, sync::Cache};
use tokio::sync::{Semaphore, watch};

use crate::{canonical_path::CanonicalPath, error::XrpcError, gate::Source};

const CACHE_BYTES: u64 = 16 * 1024 * 1024;
const ESTIMATED_ENTRIES: usize = 4_096;
const MAX_FLIGHTS: usize = 256;
const MAX_FOLLOWERS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum WalkKind {
    Tree,
    Entry,
}

#[derive(PartialEq, Eq, Hash)]
pub(crate) struct WalkKey {
    repo: Did,
    head: ObjectId,
    path: CanonicalPath,
    kind: WalkKind,
}

impl WalkKey {
    pub(crate) fn new(
        repo: &gix::Repository,
        did: Did,
        head: ObjectId,
        path: &CanonicalPath,
        kind: WalkKind,
    ) -> Option<Self> {
        (!knot_git::has_replacements(repo)).then(|| Self {
            repo: did,
            head,
            path: path.clone(),
            kind,
        })
    }

    fn parent_tree(&self) -> Option<Self> {
        (self.kind == WalkKind::Entry).then(|| Self {
            repo: self.repo.clone(),
            head: self.head,
            path: self.path.parent(),
            kind: WalkKind::Tree,
        })
    }
}

type Commits = Arc<HashMap<BString, Commit>>;

#[derive(Clone)]
pub(crate) struct CompleteWalk {
    commits: Commits,
    bytes: u64,
}

#[derive(Clone)]
pub(crate) enum WalkResult {
    Complete(CompleteWalk),
    Partial(Commits),
}

impl WalkResult {
    pub(crate) fn new(commits: HashMap<BString, Commit>, complete: bool) -> Self {
        let commits = Arc::new(commits);
        if !complete {
            return Self::Partial(commits);
        }
        let signature_bytes = |s: &Signature| s.name.len() + s.email.len() + s.when.as_str().len();
        let buckets = commits.capacity() * (size_of::<(BString, Commit)>() + 1);
        let bytes = commits.iter().fold(buckets, |bytes, (path, commit)| {
            bytes
                + path.len()
                + commit.hash.len()
                + commit.tree.len()
                + commit.message.len()
                + signature_bytes(&commit.author)
                + signature_bytes(&commit.committer)
        }) as u64;
        Self::Complete(CompleteWalk { commits, bytes })
    }

    pub(crate) fn get(&self, path: impl AsRef<BStr>) -> Option<Commit> {
        self.commits().get(path.as_ref()).cloned()
    }

    fn commits(&self) -> &Commits {
        match self {
            Self::Complete(walk) => &walk.commits,
            Self::Partial(commits) => commits,
        }
    }

    pub(crate) fn complete(&self) -> bool {
        matches!(self, Self::Complete(_))
    }
}

#[derive(Clone)]
struct ByteWeighter;

impl Weighter<Arc<WalkKey>, CompleteWalk> for ByteWeighter {
    fn weight(&self, key: &Arc<WalkKey>, value: &CompleteWalk) -> u64 {
        const OVERHEAD: usize = size_of::<WalkKey>() + size_of::<CompleteWalk>() + 64;
        (OVERHEAD + key.repo.as_str().len() + key.path.as_str().len()) as u64 + value.bytes
    }
}

type Outcome = Result<WalkResult, XrpcError>;
type Completion = Option<Outcome>;
type Flights = HashMap<Arc<WalkKey>, Pending>;

pub(crate) struct WalkCache {
    memo: Cache<Arc<WalkKey>, CompleteWalk, ByteWeighter>,
    flights: Mutex<Flights>,
    waiters: Arc<Semaphore>,
    #[cfg(test)]
    led: AtomicUsize,
}

/// a private walk lives in its own cache, so it can't answer or evict a public read of the same
/// did and tip. both share the waiting permits, which are request slots
pub(crate) struct Walks {
    public: Arc<WalkCache>,
    private: Arc<WalkCache>,
}

impl Walks {
    pub(crate) fn new(max_waiters: usize) -> Self {
        let waiters = Arc::new(Semaphore::new(max_waiters));
        Self {
            public: Arc::new(WalkCache::new(waiters.clone())),
            private: Arc::new(WalkCache::new(waiters)),
        }
    }

    pub(crate) fn of(&self, source: &Source) -> Arc<WalkCache> {
        match source {
            Source::Public(_) => self.public.clone(),
            Source::Private(_) => self.private.clone(),
        }
    }

    #[cfg(test)]
    pub(crate) fn led(&self) -> (usize, usize) {
        let led = |cache: &WalkCache| cache.led.load(Ordering::SeqCst);
        (led(&self.public), led(&self.private))
    }
}

struct Pending {
    tx: watch::Sender<Completion>,
    deadline: Instant,
}

struct Leader {
    cache: Arc<WalkCache>,
    key: Arc<WalkKey>,
    tx: watch::Sender<Completion>,
}

impl Drop for Leader {
    fn drop(&mut self) {
        self.cache.flights().remove(&self.key);
    }
}

enum Flight {
    Leader(Leader),
    Follower(watch::Receiver<Completion>, Instant),
}

impl WalkCache {
    fn flights(&self) -> MutexGuard<'_, Flights> {
        self.flights.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn new(waiters: Arc<Semaphore>) -> Self {
        let options = OptionsBuilder::new()
            .shards(1)
            .hot_allocation(1.0)
            .estimated_items_capacity(ESTIMATED_ENTRIES)
            .weight_capacity(CACHE_BYTES)
            .build()
            .unwrap();
        Self {
            memo: Cache::with_options(
                options,
                ByteWeighter,
                Default::default(),
                Default::default(),
            ),
            flights: Mutex::default(),
            waiters,
            #[cfg(test)]
            led: AtomicUsize::new(0),
        }
    }

    fn cached_walk(&self, key: &WalkKey, parent: Option<&WalkKey>) -> Option<CompleteWalk> {
        self.memo.get(key).or_else(|| {
            self.memo
                .get(parent?)
                .filter(|walk| walk.commits.contains_key(key.path.as_str().as_bytes()))
        })
    }

    pub(crate) async fn get_or_walk(
        self: &Arc<Self>,
        key: WalkKey,
        deadline: Instant,
        walk: impl Future<Output = Outcome> + Send + 'static,
    ) -> Outcome {
        let parent = key.parent_tree();
        if let Some(walk) = self.cached_walk(&key, parent.as_ref()) {
            return Ok(WalkResult::Complete(walk));
        }
        let _waiting = self
            .waiters
            .try_acquire()
            .map_err(|_| XrpcError::Busy("walk"))?;
        let flight = {
            let mut flights = self.flights();
            // a walk can finish between the memo lookup and this lock
            if let Some(walk) = self.cached_walk(&key, parent.as_ref()) {
                return Ok(WalkResult::Complete(walk));
            }
            let at_capacity = flights.len() >= MAX_FLIGHTS;
            let key = Arc::new(key);
            match flights.entry(key.clone()) {
                Entry::Occupied(entry) if entry.get().tx.receiver_count() < MAX_FOLLOWERS => {
                    let pending = entry.get();
                    Flight::Follower(pending.tx.subscribe(), pending.deadline)
                }
                Entry::Vacant(entry) if !at_capacity => {
                    let (tx, _) = watch::channel(None);
                    entry.insert(Pending {
                        tx: tx.clone(),
                        deadline,
                    });
                    Flight::Leader(Leader {
                        cache: self.clone(),
                        key,
                        tx,
                    })
                }
                _ => return Err(XrpcError::Busy("walk")),
            }
        };
        match flight {
            Flight::Leader(leader) => tokio::spawn(async move {
                #[cfg(test)]
                leader.cache.led.fetch_add(1, Ordering::SeqCst);
                let result = walk.await;
                if let Ok(WalkResult::Complete(walk)) = &result {
                    leader.cache.memo.insert(leader.key.clone(), walk.clone());
                }
                leader.tx.send_replace(Some(result.clone()));
                result
            })
            .await
            .map_err(|error| XrpcError::Internal(error.to_string()))?,
            Flight::Follower(mut rx, deadline) => {
                drop(walk);
                match tokio::time::timeout_at(deadline.into(), rx.wait_for(Option::is_some)).await {
                    Ok(Ok(result)) => result.as_ref().unwrap().clone(),
                    Ok(Err(_)) => Err(XrpcError::Internal("walk worker stopped".to_owned())),
                    Err(_) => Ok(WalkResult::new(HashMap::new(), false)),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{pin::Pin, time::Duration};

    use super::*;
    use futures_lite::future::poll_once;
    use tokio::sync::oneshot;

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(30)
    }

    async fn parked<F: Future>(request: F) -> Pin<Box<F>> {
        let mut request = Box::pin(request);
        assert!(poll_once(&mut request).await.is_none());
        request
    }

    fn cache() -> Arc<WalkCache> {
        Arc::new(WalkCache::new(Arc::new(Semaphore::new(2))))
    }

    fn key() -> WalkKey {
        WalkKey {
            repo: Did::raw("did:plc:walk-cache".into()),
            head: ObjectId::from_hex(b"1234567890123456789012345678901234567890").unwrap(),
            path: CanonicalPath::new("dir").unwrap(),
            kind: WalkKind::Tree,
        }
    }

    fn commit() -> Commit {
        let who = serde_json::json!({"name": "n", "email": "e", "when": "2024-01-01T00:00:00Z"});
        serde_json::from_value(serde_json::json!({
            "hash": "h", "tree": "t", "author": who, "committer": who, "message": "m",
        }))
        .unwrap()
    }

    async fn complete() -> Outcome {
        Ok(WalkResult::new(HashMap::new(), true))
    }

    async fn unexpected_walk() -> Outcome {
        panic!("no second walk expected")
    }

    #[tokio::test]
    async fn memo_caches_only_complete_walks() {
        let cache = cache();
        let partial = cache
            .get_or_walk(key(), deadline(), async move {
                Ok(WalkResult::new(HashMap::new(), false))
            })
            .await
            .unwrap();
        assert!(!partial.complete());
        assert!(cache.memo.get(&key()).is_none());

        let first = cache
            .get_or_walk(key(), deadline(), complete())
            .await
            .unwrap();
        let hit = cache
            .get_or_walk(key(), deadline(), unexpected_walk())
            .await
            .unwrap();
        assert!(first.complete());
        assert!(Arc::ptr_eq(first.commits(), hit.commits()));
    }

    #[tokio::test]
    async fn a_tree_walk_answers_entries_at_any_depth() {
        let cache = cache();
        let key_at = |path: &str, kind| WalkKey {
            path: CanonicalPath::new(path).unwrap(),
            kind,
            ..key()
        };
        let walked = HashMap::from([(BString::from("a/b/c"), commit())]);
        let tree = cache
            .get_or_walk(key_at("a/b", WalkKind::Tree), deadline(), async move {
                Ok(WalkResult::new(walked, true))
            })
            .await
            .unwrap();
        let hit = cache
            .get_or_walk(
                key_at("a/b/c", WalkKind::Entry),
                deadline(),
                unexpected_walk(),
            )
            .await
            .unwrap();
        assert!(Arc::ptr_eq(tree.commits(), hit.commits()));

        let miss = cache
            .get_or_walk(key_at("a/b/d", WalkKind::Entry), deadline(), complete())
            .await
            .unwrap();
        assert!(!Arc::ptr_eq(tree.commits(), miss.commits()));
    }

    #[tokio::test]
    async fn concurrent_and_disconnected_requests_share_one_walk() {
        let cache = cache();
        let (finish, wait) = oneshot::channel::<()>();
        let leader = parked(cache.get_or_walk(key(), deadline(), async move {
            wait.await.unwrap();
            complete().await
        }))
        .await;
        let follower = parked(cache.get_or_walk(key(), deadline(), unexpected_walk())).await;
        finish.send(()).unwrap();
        let result = leader.await.unwrap();
        let shared = follower.await.unwrap();
        assert!(Arc::ptr_eq(result.commits(), shared.commits()));
        assert!(cache.flights().is_empty());

        let disconnected = tests::cache();
        let (finish, wait) = oneshot::channel::<()>();
        let leader = parked(disconnected.get_or_walk(key(), deadline(), async move {
            wait.await.unwrap();
            complete().await
        }))
        .await;
        drop(leader);
        let follower = parked(disconnected.get_or_walk(key(), deadline(), unexpected_walk())).await;
        finish.send(()).unwrap();
        let shared = follower.await.unwrap();
        let hit = disconnected
            .get_or_walk(key(), deadline(), unexpected_walk())
            .await
            .unwrap();
        assert!(Arc::ptr_eq(shared.commits(), hit.commits()));
        assert!(disconnected.flights().is_empty());
    }

    #[tokio::test]
    async fn failed_or_panicking_walk_notifies_followers_and_can_be_retried() {
        let cache = cache();
        let (finish, wait) = oneshot::channel::<()>();
        let leader = parked(cache.get_or_walk(key(), deadline(), async move {
            wait.await.unwrap();
            Err(XrpcError::Busy("long"))
        }))
        .await;
        let follower = parked(cache.get_or_walk(key(), deadline(), unexpected_walk())).await;
        finish.send(()).unwrap();
        assert!(matches!(leader.await, Err(XrpcError::Busy("long"))));
        assert!(matches!(follower.await, Err(XrpcError::Busy("long"))));
        assert!(cache.flights().is_empty());

        let (finish, wait) = oneshot::channel::<()>();
        let leader = parked(cache.get_or_walk(key(), deadline(), async move {
            wait.await.unwrap();
            panic!("failed walk");
        }))
        .await;
        let follower = parked(cache.get_or_walk(key(), deadline(), unexpected_walk())).await;
        finish.send(()).unwrap();
        assert!(matches!(leader.await, Err(XrpcError::Internal(_))));
        assert!(matches!(follower.await, Err(XrpcError::Internal(_))));
        assert!(cache.flights().is_empty());
        assert!(
            cache
                .get_or_walk(key(), deadline(), complete())
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn followers_do_not_wait_past_the_workers_deadline() {
        let cache = cache();
        let (finish, wait) = oneshot::channel();
        let leader = parked(cache.get_or_walk(key(), Instant::now(), async move {
            wait.await.unwrap();
            complete().await
        }))
        .await;
        let follower = cache.get_or_walk(key(), deadline(), unexpected_walk());
        let partial = tokio::time::timeout(Duration::from_secs(1), follower)
            .await
            .expect("follower inherited the expired deadline")
            .unwrap();
        assert!(!partial.complete());
        assert!(cache.memo.get(&key()).is_none());
        finish.send(()).unwrap();
        assert!(leader.await.is_ok());
    }

    #[tokio::test]
    async fn parked_requests_are_limited_across_all_walks() {
        let cache = cache();
        let (finish, wait) = oneshot::channel();
        let leader = parked(cache.get_or_walk(key(), deadline(), async move {
            wait.await.unwrap();
            complete().await
        }))
        .await;
        let follower = parked(cache.get_or_walk(key(), deadline(), unexpected_walk())).await;
        let other = WalkKey {
            path: CanonicalPath::new("other").unwrap(),
            ..key()
        };
        assert!(matches!(
            cache
                .get_or_walk(other, deadline(), unexpected_walk())
                .await,
            Err(XrpcError::Busy("walk"))
        ));
        finish.send(()).unwrap();
        assert!(leader.await.is_ok());
        assert!(follower.await.is_ok());
    }

    #[tokio::test]
    async fn a_single_walk_can_use_most_of_the_memo() {
        let cache = cache();
        let large = cache
            .get_or_walk(key(), deadline(), async move {
                Ok(WalkResult::Complete(CompleteWalk {
                    commits: Arc::default(),
                    bytes: CACHE_BYTES - 1024,
                }))
            })
            .await
            .unwrap();
        let hit = cache
            .get_or_walk(key(), deadline(), unexpected_walk())
            .await
            .unwrap();
        assert!(Arc::ptr_eq(large.commits(), hit.commits()));
    }
}
