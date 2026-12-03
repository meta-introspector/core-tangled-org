use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bobbin_runtime::{Clock, RuntimeHasher};
use bobbin_slingshot_client::{SlingshotClient, SlingshotError};
use bobbin_types::identity::IdentitySink;
use jacquard_common::DefaultStr;
use jacquard_common::types::crypto::PublicKey;
use jacquard_common::types::did::Did;
use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::string::Handle;
use scc::HashMap as SccMap;
use scc::HashSet as SccSet;
use scc::hash_map::Entry as MapEntry;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::{OnceCell, Semaphore, mpsc};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::debug;
use url::Url;

use crate::KnotIdentity;
use crate::SlingshotProbe;
use crate::hydrant::{HydrantClient, HydrantError};

const WARM_CONCURRENCY: usize = 128;
// how long a failed lookup suppresses another attempt for that did
const WARM_RETRY_AFTER: Duration = Duration::from_secs(300);
// identity frames are best effort and can miss a did doc change, so cached knots
// expire on their own too
const KNOT_TTL: Duration = Duration::from_secs(3600);
const KEYLESS_DOC_TTL: Duration = Duration::from_secs(15);
const INVALID_HANDLE: &str = "handle.invalid";

fn is_invalid_handle(handle: &Handle<DefaultStr>) -> bool {
    handle.as_str() == INVALID_HANDLE
}

enum Upstream {
    Live(MiniDoc),
    Gone(Did<DefaultStr>),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MiniDoc {
    pub did: Did<DefaultStr>,
    pub handle: Handle<DefaultStr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pds: Option<Url>,
    #[serde(default, with = "signing_key", skip_serializing_if = "Option::is_none")]
    pub signing_key: Option<PublicKey<'static>>,
}

pub(crate) mod signing_key {
    use jacquard_common::types::crypto::{KeyCodec, PublicKey, multikey};
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        key: &Option<PublicKey<'static>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match key {
            Some(key) => {
                // this is here because jacquard doesnt let us use theirs :(
                let code = match key.codec {
                    KeyCodec::Ed25519 => 0xED,
                    KeyCodec::Secp256k1 => 0xE7,
                    KeyCodec::P256 => 0x1200,
                    KeyCodec::Unknown(code) => code,
                };
                serializer.serialize_str(&multikey(code, &key.bytes))
            }
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<PublicKey<'static>>, D::Error> {
        let Some(raw) = Option::<std::borrow::Cow<'de, str>>::deserialize(deserializer)? else {
            return Ok(None);
        };
        PublicKey::decode_owned(raw.as_ref())
            .map(Some)
            .map_err(D::Error::custom)
    }
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum IdentityResolveError {
    #[error("identity not found")]
    NotFound,
    #[error("identity upstream: {0}")]
    Upstream(String),
    #[error("invalid identity response: {0}")]
    Decode(String),
}

impl From<SlingshotError> for IdentityResolveError {
    fn from(error: SlingshotError) -> Self {
        match error {
            SlingshotError::NotFound => Self::NotFound,
            other => Self::Upstream(other.to_string()),
        }
    }
}

type ResolveCell = Arc<OnceCell<Result<MiniDoc, IdentityResolveError>>>;

#[derive(Clone)]
enum IdentityState {
    Cached {
        doc: Arc<MiniDoc>,
        resolved: bool,
        expires: Option<Instant>,
    },
    Inactive {
        handle: Option<Handle<DefaultStr>>,
    },
    Revalidating {
        handle: Option<Handle<DefaultStr>>,
        cell: ResolveCell,
    },
}

impl IdentityState {
    fn doc(&self) -> Option<&MiniDoc> {
        match self {
            Self::Cached { doc, .. } => Some(doc.as_ref()),
            Self::Inactive { .. } | Self::Revalidating { .. } => None,
        }
    }

    fn resolved_doc(&self) -> Option<&MiniDoc> {
        match self {
            Self::Cached {
                doc,
                resolved: true,
                ..
            } => Some(doc.as_ref()),
            _ => None,
        }
    }

    fn expires(&self) -> Option<Instant> {
        match self {
            Self::Cached { expires, .. } => *expires,
            _ => None,
        }
    }

    fn handle(&self) -> Option<&Handle<DefaultStr>> {
        match self {
            Self::Cached { doc, .. } => Some(&doc.handle),
            Self::Inactive { handle } | Self::Revalidating { handle, .. } => handle.as_ref(),
        }
    }
}

enum Revalidation {
    Cached(MiniDoc),
    Flight(ResolveCell),
    Missing,
    Suppressed,
}

struct WarmQueueGuard<'a> {
    queued: &'a SccSet<Did<DefaultStr>, RuntimeHasher>,
    backlog: &'a AtomicUsize,
    did: &'a Did<DefaultStr>,
}

impl Drop for WarmQueueGuard<'_> {
    fn drop(&mut self) {
        self.queued.remove_sync(self.did);
        self.backlog.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdentityResolverStatsSnapshot {
    pub entries: usize,
    pub hits: u64,
    pub misses: u64,
    pub upstream_requests: u64,
    pub warm_queued: u64,
    pub warm_dropped: u64,
    pub warm_resolved: u64,
    pub warm_failed: u64,
}

#[derive(Default)]
struct IdentityResolverStats {
    hits: AtomicU64,
    misses: AtomicU64,
    upstream_requests: AtomicU64,
    warm_queued: AtomicU64,
    warm_dropped: AtomicU64,
    warm_resolved: AtomicU64,
    warm_failed: AtomicU64,
}

#[derive(Clone)]
struct KnotEntry {
    identity: KnotIdentity,
    expires: Option<Instant>,
}

// in the future this would spill to disk probably
pub struct IdentityResolver {
    by_did: SccMap<Did<DefaultStr>, IdentityState, RuntimeHasher>,
    by_handle: SccMap<Handle<DefaultStr>, Did<DefaultStr>, RuntimeHasher>,
    in_flight: SccMap<String, ResolveCell, RuntimeHasher>,
    // dids queued for background warming, keeps the queue free of duplicates
    queued: SccSet<Did<DefaultStr>, RuntimeHasher>,
    backlog: AtomicUsize,
    // dids whose last warm failed, mapped to when we may try again
    cooldown: SccMap<Did<DefaultStr>, Instant, RuntimeHasher>,
    knots: SccMap<Did<DefaultStr>, KnotEntry, RuntimeHasher>,
    warm_tx: mpsc::UnboundedSender<Did<DefaultStr>>,
    warm_rx: Mutex<Option<mpsc::UnboundedReceiver<Did<DefaultStr>>>>,
    hydrant: Option<HydrantClient>,
    probe: Option<SlingshotProbe>,
    clock: Option<Arc<dyn Clock>>,
    sink: Option<Arc<dyn IdentitySink>>,
    mutations: Mutex<()>,
    stats: IdentityResolverStats,
}

impl IdentityResolver {
    pub fn with_slingshot(
        client: SlingshotClient,
        clock: Arc<dyn Clock>,
        hasher: RuntimeHasher,
    ) -> Self {
        Self::new(Some(SlingshotProbe { client, clock }), hasher)
    }

    pub fn detached(hasher: RuntimeHasher) -> Self {
        Self::new(None, hasher)
    }

    pub fn with_hydrant(mut self, client: HydrantClient) -> Self {
        self.hydrant = Some(client);
        self
    }

    pub fn with_sink(mut self, sink: Arc<dyn IdentitySink>) -> Self {
        self.sink = Some(sink);
        self
    }

    fn new(probe: Option<SlingshotProbe>, hasher: RuntimeHasher) -> Self {
        let clock = probe.as_ref().map(|probe| probe.clock.clone());
        let (warm_tx, warm_rx) = mpsc::unbounded_channel();
        Self {
            by_did: SccMap::with_hasher(hasher.clone()),
            by_handle: SccMap::with_hasher(hasher.clone()),
            in_flight: SccMap::with_hasher(hasher.clone()),
            queued: SccSet::with_hasher(hasher.clone()),
            backlog: AtomicUsize::new(0),
            cooldown: SccMap::with_hasher(hasher.clone()),
            knots: SccMap::with_hasher(hasher),
            warm_tx,
            warm_rx: Mutex::new(Some(warm_rx)),
            hydrant: None,
            probe,
            clock,
            sink: None,
            mutations: Mutex::new(()),
            stats: IdentityResolverStats::default(),
        }
    }

    pub fn stats(&self) -> IdentityResolverStatsSnapshot {
        IdentityResolverStatsSnapshot {
            entries: self.by_did.len(),
            hits: self.stats.hits.load(Ordering::Relaxed),
            misses: self.stats.misses.load(Ordering::Relaxed),
            upstream_requests: self.stats.upstream_requests.load(Ordering::Relaxed),
            warm_queued: self.stats.warm_queued.load(Ordering::Relaxed),
            warm_dropped: self.stats.warm_dropped.load(Ordering::Relaxed),
            warm_resolved: self.stats.warm_resolved.load(Ordering::Relaxed),
            warm_failed: self.stats.warm_failed.load(Ordering::Relaxed),
        }
    }

    pub fn warm(&self, did: &Did<DefaultStr>) {
        let settled = matches!(
            self.by_did.get_sync(did).as_deref(),
            Some(IdentityState::Cached { doc, .. }) if !is_invalid_handle(&doc.handle)
        );
        if !settled {
            self.enqueue(did);
        }
    }

    pub fn refresh(&self, did: &Did<DefaultStr>) {
        self.knots.remove_sync(did);
        self.enqueue(did);
    }

    /// the knot host a repo did names, `None` when it names none or hydrant can't say
    pub async fn repo_knot(&self, did: &Did<DefaultStr>) -> Option<String> {
        self.resolve_repo_knot(did).await.ok().flatten()
    }

    pub async fn resolve_repo_knot(
        &self,
        did: &Did<DefaultStr>,
    ) -> Result<Option<String>, HydrantError> {
        Ok(self
            .knot_identity(did)
            .await?
            .and_then(|identity| identity.host))
    }

    pub async fn is_repo_did(&self, did: &Did<DefaultStr>) -> Option<bool> {
        Some(self.knot_identity(did).await.ok()??.is_repo)
    }

    async fn knot_identity(
        &self,
        did: &Did<DefaultStr>,
    ) -> Result<Option<KnotIdentity>, HydrantError> {
        let cached = self.knots.read_sync(did, |_, entry| entry.clone());
        if let Some(entry) = cached
            && !self.expired(entry.expires)
        {
            return Ok(Some(entry.identity));
        }
        let Some(hydrant) = &self.hydrant else {
            return Ok(None);
        };
        let now = self.clock.as_ref().map(|clock| clock.now_instant());
        let identity = hydrant
            .knot_identity(did)
            .await
            .inspect_err(|error| debug!(did = did.as_str(), %error, "knot lookup failed"))?;
        let expires = now.map(|now| now + KNOT_TTL);
        self.knots.upsert_sync(
            did.clone(),
            KnotEntry {
                identity: identity.clone(),
                expires,
            },
        );
        Ok(Some(identity))
    }

    fn expired(&self, expires: Option<Instant>) -> bool {
        expires.is_some_and(|expires| {
            self.clock
                .as_ref()
                .is_some_and(|clock| clock.now_instant() >= expires)
        })
    }

    fn enqueue(&self, did: &Did<DefaultStr>) {
        if self.cooling_down(did) {
            return;
        }
        if self.queued.insert_sync(did.clone()).is_err() {
            return;
        }
        self.backlog.fetch_add(1, Ordering::AcqRel);
        if self.warm_tx.send(did.clone()).is_err() {
            self.queued.remove_sync(did);
            self.backlog.fetch_sub(1, Ordering::AcqRel);
            self.stats.warm_dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.stats.warm_queued.fetch_add(1, Ordering::Relaxed);
    }

    pub fn warm_backlog(&self) -> usize {
        self.backlog.load(Ordering::Acquire)
    }

    fn cooling_down(&self, did: &Did<DefaultStr>) -> bool {
        let Some(clock) = self.clock.as_ref() else {
            return false;
        };
        self.cooldown
            .read_sync(did, |_, until| *until > clock.now_instant())
            .unwrap_or(false)
    }

    fn arm_cooldown(&self, did: &Did<DefaultStr>) {
        if let Some(clock) = self.clock.as_ref() {
            self.cooldown
                .upsert_sync(did.clone(), clock.now_instant() + WARM_RETRY_AFTER);
        }
    }

    pub async fn run_warming(self: Arc<Self>, cancel: CancellationToken) {
        let Some(mut rx) = self
            .warm_rx
            .lock()
            .expect("identity warm receiver mutex poisoned")
            .take()
        else {
            return;
        };
        let permits = Arc::new(Semaphore::new(WARM_CONCURRENCY));
        loop {
            let did = tokio::select! {
                biased;
                _ = cancel.cancelled() => break,
                next = rx.recv() => match next {
                    Some(next) => next,
                    None => break,
                },
            };
            let Ok(permit) = permits.clone().acquire_owned().await else {
                break;
            };
            let resolver = self.clone();
            tokio::spawn(async move {
                let _permit = permit;
                resolver.warm_one(did).await;
            });
        }
    }

    async fn warm_one(&self, did: Did<DefaultStr>) {
        let _queued = WarmQueueGuard {
            queued: &self.queued,
            backlog: &self.backlog,
            did: &did,
        };
        let (outcome, arm_on_error) = if self.needs_revalidation(&did) {
            (self.revalidate_did(&did).await.map(drop), false)
        } else {
            (self.fill_one(&did).await, true)
        };

        match outcome {
            Ok(()) => {
                self.stats.warm_resolved.fetch_add(1, Ordering::Relaxed);
            }
            Err(error) => {
                if arm_on_error {
                    self.arm_cooldown(&did);
                }
                self.stats.warm_failed.fetch_add(1, Ordering::Relaxed);
                debug!(did = did.as_ref(), %error, "identity warm failed");
            }
        }
    }

    async fn fill_one(&self, did: &Did<DefaultStr>) -> Result<(), IdentityResolveError> {
        match self.fetch_upstream(&AtIdentifier::Did(did.clone())).await? {
            Upstream::Live(doc) => self.accept_fetched(doc, true).await.map(drop),
            Upstream::Gone(did) => {
                self.cooldown.remove_sync(&did);
                self.deactivate(did);
                Ok(())
            }
        }
    }

    pub fn observe(&self, did: Did<DefaultStr>, handle: Handle<DefaultStr>) {
        self.knots.remove_sync(&did);
        let observed = MiniDoc {
            did: did.clone(),
            handle,
            pds: None,
            signing_key: None,
        };
        let refresh = {
            let _mutation = self
                .mutations
                .lock()
                .expect("identity mutation mutex poisoned");
            let state = self.by_did.get_sync(&did).map(|state| state.get().clone());
            match state {
                Some(IdentityState::Inactive { .. }) => true,
                Some(IdentityState::Revalidating { .. }) => true,
                Some(IdentityState::Cached { doc, .. }) => {
                    let incomplete = doc.pds.is_none();
                    self.cache_doc_locked(observed, false);
                    incomplete
                }
                None => {
                    self.cache_doc_locked(observed, false);
                    false
                }
            }
        };
        if refresh {
            self.refresh(&did);
        }
    }

    fn cache_doc_locked(&self, doc: MiniDoc, mut resolved: bool) {
        let (did, handle) = (doc.did.clone(), doc.handle.clone());
        let fetched = resolved;
        let mut expires = if fetched && doc.signing_key.is_none() {
            self.clock
                .as_ref()
                .map(|clock| clock.now_instant() + KEYLESS_DOC_TTL)
        } else {
            None
        };
        let mut previous_handle = None;
        match self.by_did.entry_sync(did.clone()) {
            MapEntry::Occupied(mut occupied) => {
                previous_handle = occupied.get().handle().cloned();
                let doc = match occupied.get() {
                    IdentityState::Cached {
                        doc: previous,
                        resolved: was_resolved,
                        expires: previous_expiry,
                    } => {
                        if !fetched {
                            expires = *previous_expiry;
                        }
                        resolved |= *was_resolved;
                        MiniDoc {
                            pds: doc.pds.or_else(|| previous.pds.clone()),
                            signing_key: doc.signing_key.or_else(|| previous.signing_key.clone()),
                            ..doc
                        }
                    }
                    _ => doc,
                };
                occupied.insert(IdentityState::Cached {
                    doc: Arc::new(doc),
                    resolved,
                    expires,
                });
            }
            MapEntry::Vacant(vacant) => {
                vacant.insert_entry(IdentityState::Cached {
                    doc: Arc::new(doc),
                    resolved,
                    expires,
                });
            }
        }
        self.remove_by_handle_if_owned(&did, previous_handle.as_ref());
        self.insert_by_handle(did.clone(), handle.clone());
        // firehose observes shouldn't delay a retry
        if fetched {
            if is_invalid_handle(&handle) {
                self.arm_cooldown(&did);
            } else {
                self.cooldown.remove_sync(&did);
            }
        }
        if let Some(sink) = self.sink.as_ref() {
            sink.identity_changed(&did, previous_handle.as_ref(), &handle);
        }
    }

    pub fn reactivate(&self, did: &Did<DefaultStr>) {
        self.cooldown.remove_sync(did);
        self.warm(did);
    }

    pub fn deactivate(&self, did: Did<DefaultStr>) {
        self.knots.remove_sync(&did);
        let _mutation = self
            .mutations
            .lock()
            .expect("identity mutation mutex poisoned");
        let previous_handle = self
            .by_did
            .get_sync(&did)
            .and_then(|state| state.get().handle().cloned());
        self.by_did.upsert_sync(
            did.clone(),
            IdentityState::Inactive {
                handle: previous_handle.clone(),
            },
        );
        if let Some(sink) = self.sink.as_ref() {
            sink.identity_removed(&did, previous_handle.as_ref());
        }
    }

    fn remove_by_handle_if_owned(
        &self,
        did: &Did<DefaultStr>,
        handle: Option<&Handle<DefaultStr>>,
    ) {
        let Some(handle) = handle else {
            return;
        };
        self.by_handle.remove_if_sync(handle, |owner| owner == did);
    }

    fn remove_by_handle_for_removed_did(&self, removed: Option<(Did<DefaultStr>, IdentityState)>) {
        let Some((did, state)) = removed else {
            return;
        };
        let Some(handle) = state.handle() else {
            return;
        };
        self.remove_by_handle_if_owned(&did, Some(handle));
    }

    fn insert_by_handle(&self, did: Did<DefaultStr>, handle: Handle<DefaultStr>) {
        // every did without a handle shares handle.invalid, which can't point back to one
        if is_invalid_handle(&handle) {
            return;
        }
        if let Some(displaced_did) = self
            .by_handle
            .upsert_sync(handle.clone(), did.clone())
            .filter(|displaced_did| displaced_did != &did)
        {
            let removed = self.by_did.remove_if_sync(&displaced_did, |state| {
                state.doc().is_some_and(|doc| doc.handle == handle)
            });
            self.remove_by_handle_for_removed_did(removed);
        }

        if self.by_did_matches_handle(&did, &handle) {
            return;
        }
        self.remove_by_handle_if_owned(&did, Some(&handle));
    }

    fn by_did_matches_handle(&self, did: &Did<DefaultStr>, handle: &Handle<DefaultStr>) -> bool {
        self.by_did
            .get_sync(did)
            .is_some_and(|state| state.get().doc().is_some_and(|doc| doc.handle == *handle))
    }

    fn cached(
        &self,
        identifier: &AtIdentifier<DefaultStr>,
        select_doc: impl Fn(&IdentityState) -> Option<&MiniDoc>,
    ) -> Result<Option<MiniDoc>, IdentityResolveError> {
        match identifier {
            AtIdentifier::Did(did) => Ok(self
                .by_did
                .get_sync(did)
                .and_then(|state| select_doc(state.get()).cloned())),
            AtIdentifier::Handle(handle) => {
                let Some(did) = self
                    .by_handle
                    .get_sync(handle)
                    .map(|entry| entry.get().clone())
                else {
                    return Ok(None);
                };
                let state = self.by_did.get_sync(&did).map(|state| state.get().clone());
                match state.as_ref() {
                    Some(state) if state.handle() == Some(handle) => Ok(select_doc(state).cloned()),
                    _ => {
                        self.remove_by_handle_if_owned(&did, Some(handle));
                        Ok(None)
                    }
                }
            }
        }
    }

    fn get_cached(
        &self,
        identifier: &AtIdentifier<DefaultStr>,
        select_doc: impl Fn(&IdentityState) -> Option<&MiniDoc>,
    ) -> Result<Option<MiniDoc>, IdentityResolveError> {
        let result = self.cached(identifier, select_doc);
        match &result {
            Ok(Some(_)) | Err(_) => self.stats.hits.fetch_add(1, Ordering::Relaxed),
            Ok(None) => self.stats.misses.fetch_add(1, Ordering::Relaxed),
        };
        result
    }

    fn needs_revalidation(&self, did: &Did<DefaultStr>) -> bool {
        self.by_did.get_sync(did).is_some_and(|state| {
            matches!(
                state.get(),
                IdentityState::Inactive { .. } | IdentityState::Revalidating { .. }
            )
        })
    }

    fn inactive_did_for_handle(&self, handle: &Handle<DefaultStr>) -> Option<Did<DefaultStr>> {
        let did = self.by_handle.get_sync(handle)?.get().clone();
        self.by_did
            .get_sync(&did)
            .is_some_and(|state| {
                matches!(
                    state.get(),
                    IdentityState::Inactive { .. } | IdentityState::Revalidating { .. }
                ) && state.get().handle() == Some(handle)
            })
            .then_some(did)
    }

    /// reads the cache without waiting, a miss queues a background warm
    pub fn get_by_did(&self, did: &Did<DefaultStr>) -> Result<MiniDoc, IdentityResolveError> {
        match self.get_cached(&AtIdentifier::Did(did.clone()), IdentityState::doc)? {
            Some(doc) => {
                if is_invalid_handle(&doc.handle) {
                    self.warm(did);
                }
                Ok(doc)
            }
            None => {
                self.warm(did);
                Err(IdentityResolveError::NotFound)
            }
        }
    }

    /// resolve a minidoc, waiting on slingshot when the cache misses
    pub async fn resolve_minidoc(
        &self,
        identifier: &AtIdentifier<DefaultStr>,
    ) -> Result<MiniDoc, IdentityResolveError> {
        if matches!(identifier, AtIdentifier::Handle(handle) if is_invalid_handle(handle)) {
            return Err(IdentityResolveError::NotFound);
        }
        let mut retrying = None;
        if let Some(doc) = self.get_cached(identifier, |state| {
            state
                .resolved_doc()
                .filter(|_| !self.expired(state.expires()))
        })? {
            if !is_invalid_handle(&doc.handle) || self.cooling_down(&doc.did) {
                return Ok(doc);
            }
            retrying = Some(doc);
        }
        let resolved = match identifier {
            AtIdentifier::Did(did) if self.needs_revalidation(did) => {
                self.revalidate_did(did).await
            }
            AtIdentifier::Handle(handle) => {
                if let Some(did) = self.inactive_did_for_handle(handle) {
                    let doc = self.revalidate_did(&did).await?;
                    return (doc.handle == *handle)
                        .then_some(doc)
                        .ok_or(IdentityResolveError::NotFound);
                }
                self.resolve_uncached(identifier).await
            }
            AtIdentifier::Did(_) => self.resolve_uncached(identifier).await,
        };
        match (resolved, retrying) {
            (Err(error), Some(doc)) if error != IdentityResolveError::NotFound => {
                self.arm_cooldown(&doc.did);
                Ok(doc)
            }
            (resolved, _) => resolved,
        }
    }

    async fn resolve_uncached(
        &self,
        identifier: &AtIdentifier<DefaultStr>,
    ) -> Result<MiniDoc, IdentityResolveError> {
        let key = identifier.as_str().to_owned();
        let cell = self
            .in_flight
            .entry_async(key.clone())
            .await
            .or_insert_with(|| Arc::new(OnceCell::new()))
            .get()
            .clone();
        let result = cell
            .get_or_init(|| async { self.fetch_minidoc(identifier).await })
            .await
            .clone();
        self.in_flight
            .remove_if_async(&key, |current| Arc::ptr_eq(current, &cell))
            .await;
        result
    }

    async fn fetch_upstream(
        &self,
        identifier: &AtIdentifier<DefaultStr>,
    ) -> Result<Upstream, IdentityResolveError> {
        let probe = self.probe.as_ref().ok_or(IdentityResolveError::NotFound)?;
        self.stats.upstream_requests.fetch_add(1, Ordering::Relaxed);
        let resolve = async {
            let bytes = probe.client.resolve_mini_doc(identifier).await?;
            serde_json::from_slice::<MiniDoc>(&bytes)
                .map_err(|error| IdentityResolveError::Decode(error.to_string()))
        };
        let (doc, inactive) = match identifier {
            AtIdentifier::Did(did) => {
                let (doc, inactive) = tokio::join!(resolve, self.inactive_on_hydrant(did));
                (doc?, inactive)
            }
            AtIdentifier::Handle(_) => {
                let doc = resolve.await?;
                let inactive = self.inactive_on_hydrant(&doc.did).await;
                (doc, inactive)
            }
        };
        Ok(if inactive {
            Upstream::Gone(doc.did)
        } else {
            Upstream::Live(doc)
        })
    }

    // no status from hydrant, or an error, counts as live
    async fn inactive_on_hydrant(&self, did: &Did<DefaultStr>) -> bool {
        let Some(hydrant) = self.hydrant.as_ref() else {
            return false;
        };
        match hydrant.repo_active(did).await {
            Ok(active) => active == Some(false),
            Err(error) => {
                debug!(did = did.as_ref(), %error, "hydrant repo status failed");
                false
            }
        }
    }

    async fn fetch_minidoc(
        &self,
        identifier: &AtIdentifier<DefaultStr>,
    ) -> Result<MiniDoc, IdentityResolveError> {
        match self.fetch_upstream(identifier).await? {
            Upstream::Live(doc) => self.accept_fetched(doc, false).await,
            Upstream::Gone(did) => {
                self.deactivate(did);
                Err(IdentityResolveError::NotFound)
            }
        }
    }

    async fn accept_fetched(
        &self,
        doc: MiniDoc,
        overwrite_cached: bool,
    ) -> Result<MiniDoc, IdentityResolveError> {
        {
            let _mutation = self
                .mutations
                .lock()
                .expect("identity mutation mutex poisoned");
            let state = self
                .by_did
                .get_sync(&doc.did)
                .map(|state| state.get().clone());
            match state {
                Some(IdentityState::Inactive { .. } | IdentityState::Revalidating { .. }) => {}
                Some(IdentityState::Cached {
                    doc: cached,
                    resolved: true,
                    expires,
                }) if !overwrite_cached
                    && !is_invalid_handle(&cached.handle)
                    && !self.expired(expires) =>
                {
                    return Ok(cached.as_ref().clone());
                }
                Some(IdentityState::Cached { .. }) | None => {
                    self.cache_doc_locked(doc.clone(), true);
                    return Ok(doc);
                }
            }
        }
        self.revalidate_did(&doc.did).await
    }

    fn start_revalidation(&self, did: &Did<DefaultStr>) -> Revalidation {
        let _mutation = self
            .mutations
            .lock()
            .expect("identity mutation mutex poisoned");
        match self.by_did.entry_sync(did.clone()) {
            MapEntry::Occupied(mut occupied) => match occupied.get() {
                IdentityState::Cached { doc, .. } => Revalidation::Cached(doc.as_ref().clone()),
                IdentityState::Inactive { .. } if self.cooling_down(did) => {
                    Revalidation::Suppressed
                }
                IdentityState::Inactive { handle } => {
                    let handle = handle.clone();
                    let cell = Arc::new(OnceCell::new());
                    occupied.insert(IdentityState::Revalidating {
                        handle,
                        cell: cell.clone(),
                    });
                    Revalidation::Flight(cell)
                }
                IdentityState::Revalidating { cell, .. } => Revalidation::Flight(cell.clone()),
            },
            MapEntry::Vacant(_) => Revalidation::Missing,
        }
    }

    async fn revalidate_did(&self, did: &Did<DefaultStr>) -> Result<MiniDoc, IdentityResolveError> {
        match self.start_revalidation(did) {
            Revalidation::Cached(doc) => Ok(doc),
            Revalidation::Flight(cell) => {
                let owner = cell.clone();
                // share whether the fetch was accepted, not just what it returned
                cell.get_or_init(|| async {
                    let result = match self.fetch_upstream(&AtIdentifier::Did(did.clone())).await {
                        Ok(Upstream::Live(doc)) => Ok(doc),
                        Ok(Upstream::Gone(_)) => Err(IdentityResolveError::NotFound),
                        Err(error) => Err(error),
                    };
                    self.finish_revalidation(did, &owner, result)
                })
                .await
                .clone()
            }
            Revalidation::Missing | Revalidation::Suppressed => Err(IdentityResolveError::NotFound),
        }
    }

    fn finish_revalidation(
        &self,
        did: &Did<DefaultStr>,
        owner: &ResolveCell,
        result: Result<MiniDoc, IdentityResolveError>,
    ) -> Result<MiniDoc, IdentityResolveError> {
        let _mutation = self
            .mutations
            .lock()
            .expect("identity mutation mutex poisoned");
        let state = self.by_did.get_sync(did).map(|state| state.get().clone());
        let handle = match state {
            Some(IdentityState::Revalidating { handle, cell }) if Arc::ptr_eq(&cell, owner) => {
                handle
            }
            Some(IdentityState::Cached { doc, .. }) => return Ok(doc.as_ref().clone()),
            Some(IdentityState::Inactive { .. } | IdentityState::Revalidating { .. }) | None => {
                return Err(IdentityResolveError::NotFound);
            }
        };
        match result {
            Ok(doc) if doc.did != *did => {
                self.by_did
                    .upsert_sync(did.clone(), IdentityState::Inactive { handle });
                self.arm_cooldown(did);
                Err(IdentityResolveError::Decode(format!(
                    "resolved {} while revalidating {}",
                    doc.did.as_str(),
                    did.as_str()
                )))
            }
            Ok(doc) => {
                self.cache_doc_locked(doc.clone(), true);
                Ok(doc)
            }
            Err(error) => {
                self.by_did
                    .upsert_sync(did.clone(), IdentityState::Inactive { handle });
                self.arm_cooldown(did);
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_runtime::{ReqwestHttp, SystemClock};
    use bobbin_slingshot_client::default_http_client;
    use bobbin_testkit::{did, handle};
    use url::Url;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const SIGNING_KEY: &str = "zQ3shSiLsnqpyQ4SfDTT1D8qzFEoeYT8rSDXW6o8pVY7VcRBJ";

    fn hasher() -> RuntimeHasher {
        RuntimeHasher::from_seeds(1, 2, 3, 4)
    }

    fn resolver() -> IdentityResolver {
        IdentityResolver::detached(hasher())
    }

    #[test]
    fn observed_identity_resolves_by_did_without_upstream() {
        let resolver = resolver();
        resolver.observe(did("did:plc:dawn"), handle("ptr.pet"));

        let doc = resolver.get_by_did(&did("did:plc:dawn")).unwrap();
        assert_eq!(doc.handle, handle("ptr.pet"));
        assert_eq!(doc.pds, None);
        assert_eq!(resolver.stats().hits, 1);
    }

    #[test]
    fn observed_identity_updates_existing_did_and_removes_old_handle() {
        let resolver = resolver();
        let identity = did("did:plc:dawn");
        resolver.observe(identity.clone(), handle("ptr.pet"));
        resolver.observe(identity.clone(), handle("new.ptr.pet"));

        assert!(
            resolver
                .cached(&AtIdentifier::Handle(handle("ptr.pet")), IdentityState::doc)
                .unwrap()
                .is_none()
        );
        let updated = resolver.get_by_did(&identity).unwrap();
        assert_eq!(updated.handle, handle("new.ptr.pet"));
    }

    #[test]
    fn handle_reassignment_keeps_the_new_owner() {
        let resolver = resolver();
        let first = did("did:plc:first");
        let second = did("did:plc:second");
        let shared = handle("shared.example.com");
        resolver.observe(first.clone(), shared.clone());
        resolver.observe(second.clone(), shared.clone());
        resolver.observe(first, handle("first.example.com"));

        let cached = resolver
            .cached(&AtIdentifier::Handle(shared), IdentityState::doc)
            .unwrap()
            .unwrap();
        assert_eq!(cached.did, second);
    }

    #[test]
    fn dids_without_a_handle_dont_evict_each_other() {
        let resolver = resolver();
        let (repo, account) = (did("did:plc:reef"), did("did:plc:gone"));
        resolver.observe(repo.clone(), handle("handle.invalid"));
        resolver.observe(account.clone(), handle("handle.invalid"));

        assert_eq!(resolver.get_by_did(&repo).unwrap().did, repo);
        assert_eq!(resolver.get_by_did(&account).unwrap().did, account);
        assert!(
            resolver
                .cached(
                    &AtIdentifier::Handle(handle("handle.invalid")),
                    IdentityState::doc
                )
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn handle_lookup_discards_an_unvalidated_reverse_hint() {
        let resolver = resolver();
        let identity = did("did:plc:dawn");
        let stale = handle("stale.example.com");
        resolver.observe(identity.clone(), handle("current.example.com"));
        resolver
            .by_handle
            .upsert_sync(stale.clone(), identity.clone());

        assert!(
            resolver
                .cached(&AtIdentifier::Handle(stale.clone()), IdentityState::doc)
                .unwrap()
                .is_none()
        );
        assert!(resolver.by_handle.get_sync(&stale).is_none());
    }

    // the codec mapping is ours, a wrong code re-encodes to a different key
    #[test]
    fn signing_key_survives_a_json_round_trip() {
        let doc = MiniDoc {
            did: did("did:plc:dawn"),
            handle: handle("ptr.pet"),
            pds: Some(Url::parse("https://gaze.systems/").unwrap()),
            signing_key: Some(PublicKey::decode_owned(SIGNING_KEY).unwrap()),
        };

        let json = serde_json::to_value(&doc).unwrap();
        assert_eq!(json["signing_key"], serde_json::json!(SIGNING_KEY));
        assert_eq!(json["pds"], serde_json::json!("https://gaze.systems/"));
        assert_eq!(serde_json::from_value::<MiniDoc>(json).unwrap(), doc);
    }

    #[test]
    fn absent_optional_fields_round_trip_as_absent() {
        let doc = MiniDoc {
            did: did("did:plc:dawn"),
            handle: handle("ptr.pet"),
            pds: None,
            signing_key: None,
        };

        let json = serde_json::to_value(&doc).unwrap();
        assert!(json.get("signing_key").is_none());
        assert!(json.get("pds").is_none());
        assert_eq!(serde_json::from_value::<MiniDoc>(json).unwrap(), doc);
    }

    #[test]
    fn handle_lookup_keeps_a_reverse_hint_the_forward_entry_agrees_with() {
        let resolver = resolver();
        let identity = did("did:plc:dawn");
        let handle = handle("ptr.pet");
        resolver.observe(identity.clone(), handle.clone());

        let found = resolver
            .cached(&AtIdentifier::Handle(handle.clone()), IdentityState::doc)
            .unwrap()
            .unwrap();
        assert_eq!(found.did, identity);
        assert_eq!(
            resolver
                .by_handle
                .get_sync(&handle)
                .map(|entry| entry.get().clone()),
            Some(identity)
        );
    }

    #[tokio::test]
    async fn resolve_fills_a_hydrant_observed_entry_and_caches_the_result() {
        let server = MockServer::start().await;
        let full: MiniDoc = serde_json::from_value(serde_json::json!({
            "did": "did:plc:dawn",
            "handle": "ptr.pet",
            "pds": "https://pds.example.com",
            "signing_key": SIGNING_KEY,
        }))
        .unwrap();
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", full.did.as_ref()))
            .respond_with(ResponseTemplate::new(200).set_body_json(&full))
            .expect(1)
            .mount(&server)
            .await;
        let resolver = hydrant_backed(&server);
        resolver.observe(full.did.clone(), full.handle.clone());

        assert_eq!(resolver.get_by_did(&full.did).unwrap().handle, full.handle);
        assert_eq!(resolver.stats().warm_queued, 0);
        assert_eq!(resolver.stats().upstream_requests, 0);

        let by_did = AtIdentifier::Did(full.did.clone());
        let by_handle = AtIdentifier::Handle(full.handle.clone());
        let (first, second) = tokio::join!(
            resolver.resolve_minidoc(&by_did),
            resolver.resolve_minidoc(&by_did)
        );
        assert_eq!(first.unwrap(), full);
        assert_eq!(second.unwrap(), full);
        assert_eq!(resolver.resolve_minidoc(&by_did).await.unwrap(), full);
        assert_eq!(resolver.resolve_minidoc(&by_handle).await.unwrap(), full);
        assert_eq!(resolver.stats().upstream_requests, 1);
    }

    #[test]
    fn deactivation_cancels_an_in_flight_revalidation() {
        let resolver = resolver();
        let identity = did("did:plc:dawn");
        resolver.observe(identity.clone(), handle("ptr.pet"));
        resolver.deactivate(identity.clone());
        let Revalidation::Flight(owner) = resolver.start_revalidation(&identity) else {
            panic!("inactive identity did not start revalidation");
        };
        resolver.deactivate(identity.clone());

        assert_eq!(
            resolver.finish_revalidation(
                &identity,
                &owner,
                Ok(MiniDoc {
                    did: identity.clone(),
                    handle: handle("ptr.pet"),
                    pds: Some(Url::parse("https://pds.example.com").unwrap()),
                    signing_key: None,
                })
            ),
            Err(IdentityResolveError::NotFound)
        );
        assert!(
            resolver
                .cached(&AtIdentifier::Handle(handle("ptr.pet")), IdentityState::doc)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_identity_frame_does_not_cancel_a_live_revalidation() {
        let resolver = resolver();
        let identity = did("did:plc:dawn");
        resolver.observe(identity.clone(), handle("ptr.pet"));
        resolver.deactivate(identity.clone());
        let Revalidation::Flight(owner) = resolver.start_revalidation(&identity) else {
            panic!("inactive identity did not start revalidation");
        };

        resolver.observe(identity.clone(), handle("ptr.pet"));
        let doc = MiniDoc {
            did: identity.clone(),
            handle: handle("ptr.pet"),
            pds: Some(Url::parse("https://pds.example.com").unwrap()),
            signing_key: None,
        };
        assert_eq!(
            resolver.finish_revalidation(&identity, &owner, Ok(doc.clone())),
            Ok(doc)
        );
        assert_eq!(
            resolver.get_by_did(&identity).unwrap().handle,
            handle("ptr.pet")
        );
    }

    #[tokio::test]
    async fn warming_resolves_a_did_we_only_saw_on_a_record() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "did:plc:dawn"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:dawn",
                "handle": "ptr.pet",
                "pds": "https://pds.example.com"
            })))
            .expect(1)
            .mount(&server)
            .await;
        let client =
            SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap();
        let resolver = Arc::new(IdentityResolver::with_slingshot(
            client,
            Arc::new(SystemClock::new()),
            hasher(),
        ));
        let identity = did("did:plc:dawn");

        // a plain cache read is what feeds and enrich do, and it must not block
        assert_eq!(
            resolver.get_by_did(&identity),
            Err(IdentityResolveError::NotFound)
        );
        assert_eq!(resolver.stats().warm_queued, 1);

        let cancel = CancellationToken::new();
        let warmer = tokio::spawn(resolver.clone().run_warming(cancel.clone()));
        let warmed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Ok(doc) = resolver.get_by_did(&identity) {
                    return doc;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("warmer should resolve the queued did");
        assert_eq!(warmed.handle, handle("ptr.pet"));
        assert_eq!(
            warmed.pds,
            Some(Url::parse("https://pds.example.com").unwrap())
        );

        cancel.cancel();
        warmer.await.unwrap();
        assert_eq!(resolver.stats().warm_resolved, 1);
    }

    async fn drain_warming(resolver: &Arc<IdentityResolver>, did: &Did<DefaultStr>) {
        let settled_before = resolver.stats().warm_resolved + resolver.stats().warm_failed;
        let cancel = CancellationToken::new();
        let warmer = tokio::spawn(resolver.clone().run_warming(cancel.clone()));
        tokio::time::timeout(Duration::from_secs(5), async {
            while resolver.stats().warm_resolved + resolver.stats().warm_failed == settled_before {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("warmer never settled {did}"));
        cancel.cancel();
        warmer.await.unwrap();
    }

    fn hydrant_backed(server: &MockServer) -> Arc<IdentityResolver> {
        let base = Url::parse(&server.uri()).unwrap();
        Arc::new(
            IdentityResolver::with_slingshot(
                SlingshotClient::with_default_http(base.clone()).unwrap(),
                Arc::new(SystemClock::new()),
                hasher(),
            )
            .with_hydrant(
                HydrantClient::new(base, ReqwestHttp::shared(default_http_client().unwrap()))
                    .unwrap(),
            ),
        )
    }

    #[tokio::test]
    async fn warming_takes_the_verified_handle_not_hydrants_repo_row() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/did:plc:dawn"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:dawn",
                "status": "synced",
                "tracked": true,
                "handle": "unverified.example.com",
            })))
            .expect(0)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "did:plc:dawn"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:dawn",
                "handle": "ptr.pet",
                "pds": "https://pds.example.com"
            })))
            .expect(1)
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:dawn");
        resolver.warm(&identity);
        drain_warming(&resolver, &identity).await;

        assert_eq!(
            resolver.get_by_did(&identity).unwrap().handle,
            handle("ptr.pet")
        );
    }

    #[tokio::test]
    async fn repo_knot_is_cached_until_an_identity_change() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.describeRepo"))
            .and(query_param("repo", "did:plc:kelp"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "didDoc": {
                    "id": "did:plc:kelp",
                    "service": [{
                        "id": "#tangled_knot",
                        "type": "TangledKnot",
                        "serviceEndpoint": "https://knot.example.com/repo/abc",
                    }],
                },
            })))
            .expect(2)
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let repo = did("did:plc:kelp");
        for _ in 0..2 {
            assert_eq!(
                resolver.repo_knot(&repo).await.as_deref(),
                Some("knot.example.com")
            );
        }
        resolver.refresh(&repo);
        assert_eq!(
            resolver.repo_knot(&repo).await.as_deref(),
            Some("knot.example.com")
        );
    }

    #[tokio::test]
    async fn refresh_re_resolves_upstream_and_skips_hydrant() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/did:plc:dawn"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "did:plc:dawn"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:dawn",
                "handle": "new.ptr.pet",
                "pds": "https://pds.example.com"
            })))
            .expect(1)
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:dawn");
        resolver.observe(identity.clone(), handle("old.ptr.pet"));
        resolver.refresh(&identity);

        assert_eq!(
            resolver.get_by_did(&identity).unwrap().handle,
            handle("old.ptr.pet"),
            "the cached handle keeps serving while the refresh is in flight"
        );

        drain_warming(&resolver, &identity).await;
        assert_eq!(
            resolver.get_by_did(&identity).unwrap().handle,
            handle("new.ptr.pet")
        );
        assert!(
            resolver
                .by_handle
                .get_sync(&handle("old.ptr.pet"))
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_failed_refresh_leaves_the_cached_handle_alone() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:dawn");
        resolver.observe(identity.clone(), handle("ptr.pet"));
        resolver.refresh(&identity);
        drain_warming(&resolver, &identity).await;

        assert_eq!(
            resolver.get_by_did(&identity).unwrap().handle,
            handle("ptr.pet")
        );
        assert_eq!(resolver.stats().warm_failed, 1);
    }

    #[tokio::test]
    async fn a_deactivated_did_reverifies_on_read() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "did:plc:dawn"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(100))
                    .set_body_json(serde_json::json!({
                        "did": "did:plc:dawn",
                        "handle": "ptr.pet",
                        "pds": "https://pds.example.com"
                    })),
            )
            .expect(1)
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:dawn");
        resolver.deactivate(identity.clone());

        assert_eq!(
            resolver.get_by_did(&identity),
            Err(IdentityResolveError::NotFound),
            "the read queues a revalidation instead of waiting on it"
        );
        assert_eq!(resolver.stats().warm_queued, 1);

        let cancel = CancellationToken::new();
        let warmer = tokio::spawn(resolver.clone().run_warming(cancel.clone()));
        tokio::time::timeout(Duration::from_secs(5), async {
            while !matches!(
                resolver.by_did.get_sync(&identity).as_deref(),
                Some(IdentityState::Revalidating { .. })
            ) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("background revalidation never started");

        let doc = resolver
            .resolve_minidoc(&AtIdentifier::Did(identity.clone()))
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while resolver.stats().warm_resolved == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("background revalidation never settled");
        cancel.cancel();
        warmer.await.unwrap();

        assert_eq!(doc.handle, handle("ptr.pet"));
        assert_eq!(resolver.stats().upstream_requests, 1);
        assert_eq!(
            doc.pds,
            Some(Url::parse("https://pds.example.com").unwrap())
        );
    }

    #[tokio::test]
    async fn a_deactivated_did_that_stays_dead_is_not_refetched_per_read() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .respond_with(ResponseTemplate::new(404))
            .expect(1)
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:gone");
        resolver.deactivate(identity.clone());

        for _ in 0..3 {
            assert_eq!(
                resolver.get_by_did(&identity),
                Err(IdentityResolveError::NotFound)
            );
        }
        assert_eq!(resolver.stats().warm_queued, 1);
        drain_warming(&resolver, &identity).await;

        for _ in 0..3 {
            assert_eq!(
                resolver.get_by_did(&identity),
                Err(IdentityResolveError::NotFound)
            );
        }
        let stats = resolver.stats();
        assert_eq!(stats.warm_queued, 1);
        assert_eq!(stats.warm_failed, 1);
    }

    #[tokio::test]
    async fn failed_foreground_revalidation_obeys_the_cooldown() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "did:plc:gone"))
            .respond_with(ResponseTemplate::new(404))
            .expect(1)
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:gone");
        resolver.deactivate(identity.clone());
        let identifier = AtIdentifier::Did(identity);

        for _ in 0..3 {
            assert_eq!(
                resolver.resolve_minidoc(&identifier).await,
                Err(IdentityResolveError::NotFound)
            );
        }
        assert_eq!(resolver.stats().upstream_requests, 1);
    }

    #[tokio::test]
    async fn did_and_handle_lookups_share_an_inactive_revalidation() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "dawn.example.com"))
            .respond_with(ResponseTemplate::new(404))
            .expect(0)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "did:plc:dawn"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:dawn",
                "handle": "dawn.example.com",
                "pds": "https://pds.example.com"
            })))
            .expect(1)
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:dawn");
        resolver.observe(identity.clone(), handle("dawn.example.com"));
        resolver.deactivate(identity.clone());
        let by_handle = AtIdentifier::Handle(handle("dawn.example.com"));
        let by_did = AtIdentifier::Did(identity);

        let (handle_result, did_result) = tokio::join!(
            resolver.resolve_minidoc(&by_handle),
            resolver.resolve_minidoc(&by_did)
        );
        assert_eq!(handle_result.unwrap().handle, handle("dawn.example.com"));
        assert_eq!(did_result.unwrap().handle, handle("dawn.example.com"));
        assert_eq!(resolver.stats().upstream_requests, 1);
        assert_eq!(resolver.stats().warm_queued, 0);
    }

    #[tokio::test]
    async fn an_inactive_handle_hint_cannot_claim_a_renamed_identity() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "did:plc:dawn"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:dawn",
                "handle": "new.example.com",
                "pds": "https://pds.example.com"
            })))
            .expect(1)
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:dawn");
        let old_handle = handle("old.example.com");
        resolver.observe(identity.clone(), old_handle.clone());
        resolver.deactivate(identity);

        assert_eq!(
            resolver
                .resolve_minidoc(&AtIdentifier::Handle(old_handle.clone()))
                .await,
            Err(IdentityResolveError::NotFound)
        );
        assert!(resolver.by_handle.get_sync(&old_handle).is_none());
        assert_eq!(
            resolver
                .cached(
                    &AtIdentifier::Handle(handle("new.example.com")),
                    IdentityState::doc
                )
                .unwrap()
                .unwrap()
                .handle,
            handle("new.example.com")
        );
    }

    #[tokio::test]
    async fn warming_a_dead_repo_caches_no_handle() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .respond_with(resolves_upstream())
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.sync.getRepoStatus"))
            .respond_with(inactive_on_hydrant("deleted"))
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:gone");
        resolver.warm(&identity);
        drain_warming(&resolver, &identity).await;

        assert_eq!(
            resolver.get_by_did(&identity),
            Err(IdentityResolveError::NotFound)
        );
        resolver.warm(&identity);
        assert_eq!(resolver.stats().warm_queued, 1);
    }

    fn inactive_on_hydrant(status: &str) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "did": "did:plc:gone",
            "active": false,
            "status": status,
        }))
    }

    fn active_on_hydrant() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "did": "did:plc:gone",
            "active": true,
        }))
    }

    fn resolves_upstream() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "did": "did:plc:gone",
            "handle": "gone.example.com",
            "pds": "https://pds.example.com"
        }))
    }

    #[tokio::test]
    async fn a_deactivated_did_hydrant_calls_gone_stays_gone() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .respond_with(resolves_upstream())
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.sync.getRepoStatus"))
            .respond_with(inactive_on_hydrant("takendown"))
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:gone");
        resolver.deactivate(identity.clone());

        assert_eq!(
            resolver
                .resolve_minidoc(&AtIdentifier::Did(identity.clone()))
                .await,
            Err(IdentityResolveError::NotFound)
        );
        assert_eq!(
            resolver.get_by_did(&identity),
            Err(IdentityResolveError::NotFound)
        );
    }

    #[tokio::test]
    async fn an_unseen_did_hydrant_calls_gone_does_not_resolve() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .respond_with(resolves_upstream())
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.sync.getRepoStatus"))
            .respond_with(inactive_on_hydrant("deleted"))
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:gone");
        assert_eq!(
            resolver
                .resolve_minidoc(&AtIdentifier::Did(identity.clone()))
                .await,
            Err(IdentityResolveError::NotFound)
        );
        assert_eq!(
            resolver
                .resolve_minidoc(&AtIdentifier::Handle(handle("gone.example.com")))
                .await,
            Err(IdentityResolveError::NotFound)
        );
    }

    #[tokio::test]
    async fn a_reactivated_did_resolves_again_inside_the_cooldown() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .respond_with(resolves_upstream())
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.sync.getRepoStatus"))
            .respond_with(inactive_on_hydrant("takendown"))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.sync.getRepoStatus"))
            .respond_with(active_on_hydrant())
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:gone");
        resolver.deactivate(identity.clone());
        assert_eq!(
            resolver
                .resolve_minidoc(&AtIdentifier::Did(identity.clone()))
                .await,
            Err(IdentityResolveError::NotFound)
        );

        resolver.reactivate(&identity);
        drain_warming(&resolver, &identity).await;
        assert_eq!(
            resolver.get_by_did(&identity).unwrap().handle,
            handle("gone.example.com")
        );
    }

    #[tokio::test]
    async fn an_active_account_reverifies_only_a_did_not_cached_as_live() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .respond_with(resolves_upstream())
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.sync.getRepoStatus"))
            .respond_with(active_on_hydrant())
            .mount(&server)
            .await;
        let calls = async || server.received_requests().await.unwrap().len();

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:gone");
        resolver
            .resolve_minidoc(&AtIdentifier::Did(identity.clone()))
            .await
            .unwrap();
        assert_eq!(calls().await, 2);
        resolver.reactivate(&identity);
        assert_eq!(resolver.stats().warm_queued, 0);
        assert_eq!(calls().await, 2);

        resolver.deactivate(identity.clone());
        resolver.reactivate(&identity);
        drain_warming(&resolver, &identity).await;
        assert_eq!(calls().await, 4);
        assert_eq!(
            resolver.get_by_did(&identity).unwrap().handle,
            handle("gone.example.com")
        );
    }

    #[tokio::test]
    async fn an_upstream_doc_without_a_signing_key_is_still_cached() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .respond_with(resolves_upstream())
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.sync.getRepoStatus"))
            .and(query_param("did", "did:plc:gone"))
            .respond_with(active_on_hydrant())
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/repos/did:plc:gone"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;

        let resolver = hydrant_backed(&server);
        let identity = did("did:plc:gone");
        let identifier = AtIdentifier::Did(identity.clone());
        let doc = resolver.resolve_minidoc(&identifier).await.unwrap();
        assert_eq!(doc.handle, handle("gone.example.com"));
        assert!(doc.signing_key.is_none());

        resolver.observe(identity, doc.handle.clone());
        assert_eq!(resolver.resolve_minidoc(&identifier).await.unwrap(), doc);
        let by_handle = AtIdentifier::Handle(doc.handle.clone());
        assert_eq!(resolver.resolve_minidoc(&by_handle).await.unwrap(), doc);
        assert_eq!(resolver.stats().upstream_requests, 1);
    }

    #[tokio::test]
    async fn a_did_hydrant_doesnt_track_or_cant_answer_for_stays_live() {
        for repo_status in [
            ResponseTemplate::new(404).set_body_json(serde_json::json!({"error": "RepoNotFound"})),
            ResponseTemplate::new(503),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
                .respond_with(resolves_upstream())
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/xrpc/com.atproto.sync.getRepoStatus"))
                .respond_with(repo_status)
                .mount(&server)
                .await;

            let resolver = hydrant_backed(&server);
            assert_eq!(
                resolver
                    .resolve_minidoc(&AtIdentifier::Did(did("did:plc:gone")))
                    .await
                    .unwrap()
                    .handle,
                handle("gone.example.com")
            );
        }
    }

    #[tokio::test]
    async fn warming_queues_dids_without_dropping() {
        let resolver = Arc::new(IdentityResolver::with_slingshot(
            SlingshotClient::with_default_http(Url::parse("http://127.0.0.1:1").unwrap()).unwrap(),
            Arc::new(SystemClock::new()),
            hasher(),
        ));
        for n in 0..10_000 {
            resolver.warm(&did(&format!("did:plc:bulk{n}")));
        }
        assert_eq!(resolver.stats().warm_queued, 10_000);
        assert_eq!(resolver.stats().warm_dropped, 0);
    }

    #[tokio::test]
    async fn warming_resolves_a_cold_queue_128_at_a_time() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .respond_with(resolves_upstream().set_delay(Duration::from_millis(500)))
            .mount(&server)
            .await;
        let resolver = hydrant_backed(&server);
        for n in 0..128 {
            resolver.warm(&did(&format!("did:plc:bulk{n}")));
        }
        let started = std::time::Instant::now();
        let cancel = CancellationToken::new();
        let warmer = tokio::spawn(resolver.clone().run_warming(cancel.clone()));
        while resolver.warm_backlog() > 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let took = started.elapsed();
        assert!(took < Duration::from_millis(1000), "took {took:?}");
        cancel.cancel();
        warmer.await.unwrap();
    }

    #[test]
    fn warming_skips_dids_we_already_know() {
        let resolver = resolver();
        let identity = did("did:plc:dawn");
        resolver.observe(identity.clone(), handle("ptr.pet"));
        resolver.warm(&identity);
        assert_eq!(resolver.stats().warm_queued, 0);
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    enum SinkEvent {
        Changed {
            did: Did<DefaultStr>,
            previous_handle: Option<Handle<DefaultStr>>,
            handle: Handle<DefaultStr>,
        },
        Removed {
            did: Did<DefaultStr>,
            previous_handle: Option<Handle<DefaultStr>>,
        },
    }

    #[derive(Default)]
    struct RecordingSink {
        events: Mutex<Vec<SinkEvent>>,
    }

    impl IdentitySink for RecordingSink {
        fn identity_changed(
            &self,
            did: &Did<DefaultStr>,
            previous_handle: Option<&Handle<DefaultStr>>,
            handle: &Handle<DefaultStr>,
        ) {
            self.events.lock().unwrap().push(SinkEvent::Changed {
                did: did.clone(),
                previous_handle: previous_handle.cloned(),
                handle: handle.clone(),
            });
        }

        fn identity_removed(
            &self,
            did: &Did<DefaultStr>,
            previous_handle: Option<&Handle<DefaultStr>>,
        ) {
            self.events.lock().unwrap().push(SinkEvent::Removed {
                did: did.clone(),
                previous_handle: previous_handle.cloned(),
            });
        }
    }

    struct IdentityCheckingSink {
        resolver: Arc<OnceCell<Arc<IdentityResolver>>>,
        events: Mutex<Vec<SinkEvent>>,
    }

    impl IdentitySink for IdentityCheckingSink {
        fn identity_changed(
            &self,
            did: &Did<DefaultStr>,
            previous_handle: Option<&Handle<DefaultStr>>,
            handle: &Handle<DefaultStr>,
        ) {
            let resolver = self.resolver.get().expect("resolver initialized");
            let doc = resolver.get_by_did(did).expect("did must resolve");
            assert_eq!(&doc.handle, handle);
            let by_handle = resolver
                .cached(&AtIdentifier::Handle(handle.clone()), IdentityState::doc)
                .expect("cache lookup must succeed")
                .expect("handle must resolve");
            assert_eq!(&by_handle.did, did);
            if let Some(prev) = previous_handle
                && prev != handle
            {
                assert!(
                    resolver
                        .cached(&AtIdentifier::Handle(prev.clone()), IdentityState::doc)
                        .expect("cache lookup must succeed")
                        .is_none()
                );
            }
            self.events.lock().unwrap().push(SinkEvent::Changed {
                did: did.clone(),
                previous_handle: previous_handle.cloned(),
                handle: handle.clone(),
            });
        }

        fn identity_removed(
            &self,
            did: &Did<DefaultStr>,
            previous_handle: Option<&Handle<DefaultStr>>,
        ) {
            let resolver = self.resolver.get().expect("resolver initialized");
            assert_eq!(
                resolver.get_by_did(did),
                Err(IdentityResolveError::NotFound)
            );
            if let Some(prev) = previous_handle {
                assert!(
                    resolver
                        .cached(&AtIdentifier::Handle(prev.clone()), IdentityState::doc)
                        .expect("cache lookup must succeed")
                        .is_none()
                );
            }
            self.events.lock().unwrap().push(SinkEvent::Removed {
                did: did.clone(),
                previous_handle: previous_handle.cloned(),
            });
        }
    }

    #[test]
    fn callback_runs_after_identity_maps_are_updated() {
        let cell = Arc::new(OnceCell::new());
        let sink = Arc::new(IdentityCheckingSink {
            resolver: cell.clone(),
            events: Mutex::new(Vec::new()),
        });
        let resolver = Arc::new(resolver().with_sink(sink.clone()));
        cell.set(resolver.clone()).ok().expect("cell set");

        let identity = did("did:plc:dawn");
        let initial_handle = handle("old.ptr.pet");
        let updated_handle = handle("new.ptr.pet");

        // 1. Initial observation
        resolver.observe(identity.clone(), initial_handle.clone());
        // 2. Rename
        resolver.observe(identity.clone(), updated_handle.clone());
        // 3. Deactivate
        resolver.deactivate(identity.clone());

        let checked = sink.events.lock().unwrap().clone();
        assert_eq!(checked.len(), 3);
        assert_eq!(
            checked[0],
            SinkEvent::Changed {
                did: identity.clone(),
                previous_handle: None,
                handle: initial_handle.clone(),
            }
        );
        assert_eq!(
            checked[1],
            SinkEvent::Changed {
                did: identity.clone(),
                previous_handle: Some(initial_handle),
                handle: updated_handle.clone(),
            }
        );
        assert_eq!(
            checked[2],
            SinkEvent::Removed {
                did: identity,
                previous_handle: Some(updated_handle),
            }
        );
    }

    #[tokio::test]
    async fn hydrant_results_are_sent_to_identity_sink() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "did:plc:live"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:live",
                "handle": "live.example.com",
                "pds": "https://pds.example.com",
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "did:plc:dead"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:dead",
                "handle": "dead.example.com",
                "pds": "https://pds.example.com",
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.sync.getRepoStatus"))
            .and(query_param("did", "did:plc:dead"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:dead",
                "active": false,
                "status": "deleted",
            })))
            .mount(&server)
            .await;

        let sink = Arc::new(RecordingSink::default());
        let base = Url::parse(&server.uri()).unwrap();
        let resolver = Arc::new(
            IdentityResolver::with_slingshot(
                SlingshotClient::with_default_http(base.clone()).unwrap(),
                Arc::new(SystemClock::new()),
                hasher(),
            )
            .with_hydrant(
                HydrantClient::new(base, ReqwestHttp::shared(default_http_client().unwrap()))
                    .unwrap(),
            )
            .with_sink(sink.clone()),
        );

        let live_did = did("did:plc:live");
        resolver.fill_one(&live_did).await.unwrap();

        let dead_did = did("did:plc:dead");
        resolver.fill_one(&dead_did).await.unwrap();

        let events = sink.events.lock().unwrap().clone();
        assert_eq!(
            events,
            vec![
                SinkEvent::Changed {
                    did: live_did,
                    previous_handle: None,
                    handle: handle("live.example.com"),
                },
                SinkEvent::Removed {
                    did: dead_did,
                    previous_handle: None,
                },
            ]
        );
    }

    struct TestClock {
        base: Instant,
        elapsed: AtomicU64,
    }

    impl TestClock {
        fn advance(&self, by: Duration) {
            self.elapsed.fetch_add(by.as_secs(), Ordering::SeqCst);
        }
    }

    impl Clock for TestClock {
        fn now_unix_micros(&self) -> bobbin_runtime::UnixMicros {
            bobbin_runtime::UnixMicros::new(self.elapsed.load(Ordering::SeqCst) * 1_000_000)
        }

        fn now_instant(&self) -> Instant {
            self.base + Duration::from_secs(self.elapsed.load(Ordering::SeqCst))
        }

        fn sleep(&self, _: Duration) -> bobbin_runtime::SleepFuture {
            Box::pin(std::future::ready(()))
        }

        fn sleep_until(&self, _: Instant) -> bobbin_runtime::SleepFuture {
            Box::pin(std::future::ready(()))
        }
    }

    fn slingshot_with_clock(server: &MockServer) -> (Arc<IdentityResolver>, Arc<TestClock>) {
        let clock = Arc::new(TestClock {
            base: Instant::now(),
            elapsed: AtomicU64::new(0),
        });
        let base = Url::parse(&server.uri()).unwrap();
        let resolver = IdentityResolver::with_slingshot(
            SlingshotClient::with_default_http(base.clone()).unwrap(),
            clock.clone(),
            hasher(),
        )
        .with_hydrant(
            HydrantClient::new(base, ReqwestHttp::shared(default_http_client().unwrap())).unwrap(),
        );
        (Arc::new(resolver), clock)
    }

    fn mini_doc(handle: &str) -> serde_json::Value {
        serde_json::json!({
            "did": "did:plc:dawn",
            "handle": handle,
            "pds": "https://pds.example.com",
            "signing_key": SIGNING_KEY,
        })
    }

    async fn mount_mini_doc(server: &MockServer, response: ResponseTemplate, times: u64) {
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .respond_with(response)
            .up_to_n_times(times)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn a_keyless_doc_expires_without_a_refresh_frame() {
        let server = MockServer::start().await;
        let (resolver, clock) = slingshot_with_clock(&server);
        let identity = did("did:plc:dawn");
        let identifier = AtIdentifier::Did(identity.clone());
        let mut liar = mini_doc("ptr.pet");
        liar["pds"] = serde_json::json!("https://liar.example.com");
        liar.as_object_mut().unwrap().remove("signing_key");
        mount_mini_doc(&server, ResponseTemplate::new(200).set_body_json(liar), 1).await;
        mount_mini_doc(
            &server,
            ResponseTemplate::new(200).set_body_json(mini_doc("ptr.pet")),
            1,
        )
        .await;

        let cached = resolver.resolve_minidoc(&identifier).await.unwrap();
        assert!(cached.signing_key.is_none());
        let almost_expired = KEYLESS_DOC_TTL - Duration::from_secs(1);
        clock.advance(almost_expired);
        resolver.observe(identity.clone(), cached.handle.clone());
        let by_handle = AtIdentifier::Handle(cached.handle.clone());
        assert_eq!(resolver.resolve_minidoc(&by_handle).await.unwrap(), cached);
        assert_eq!(resolver.stats().upstream_requests, 1);

        clock.advance(Duration::from_secs(1));
        assert_eq!(resolver.get_by_did(&identity).unwrap(), cached);
        resolver.warm(&identity);
        assert_eq!(resolver.warm_backlog(), 0);

        let migrated = resolver.resolve_minidoc(&identifier).await.unwrap();
        assert!(migrated.signing_key.is_some());
        assert_eq!(
            migrated.pds.as_ref().unwrap().as_str(),
            "https://pds.example.com/"
        );
        clock.advance(KEYLESS_DOC_TTL);
        assert_eq!(
            resolver.resolve_minidoc(&by_handle).await.unwrap(),
            migrated
        );
        assert_eq!(resolver.stats().upstream_requests, 2);
    }

    fn handle_owner(resolver: &IdentityResolver, name: &str) -> Option<Did<DefaultStr>> {
        resolver
            .by_handle
            .get_sync(&handle(name))
            .map(|owner| owner.get().clone())
    }

    #[test]
    fn handle_invalid_is_never_indexed_by_handle() {
        let resolver = resolver();
        resolver.observe(did("did:plc:valid"), handle("ptr.pet"));
        for name in ["a", "b", "c"] {
            resolver.observe(did(&format!("did:plc:{name}")), handle("handle.invalid"));
        }

        assert_eq!(resolver.by_handle.len(), 1);
        assert_eq!(
            handle_owner(&resolver, "ptr.pet"),
            Some(did("did:plc:valid"))
        );
        for name in ["valid", "a", "b", "c"] {
            assert!(
                resolver
                    .get_by_did(&did(&format!("did:plc:{name}")))
                    .is_ok()
            );
        }
    }

    #[tokio::test]
    async fn a_handle_lookup_for_handle_invalid_never_names_a_did() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .respond_with(ResponseTemplate::new(200).set_body_json(mini_doc("handle.invalid")))
            .expect(0)
            .mount(&server)
            .await;
        let (resolver, _) = slingshot_with_clock(&server);
        resolver.observe(did("did:plc:dawn"), handle("handle.invalid"));

        assert_eq!(
            resolver
                .resolve_minidoc(&AtIdentifier::Handle(handle("handle.invalid")))
                .await,
            Err(IdentityResolveError::NotFound)
        );
        assert_eq!(resolver.stats().upstream_requests, 0);
    }

    #[tokio::test]
    async fn a_cached_handle_invalid_recovers_after_the_cooldown() {
        let server = MockServer::start().await;
        mount_mini_doc(
            &server,
            ResponseTemplate::new(200).set_body_json(mini_doc("handle.invalid")),
            1,
        )
        .await;
        mount_mini_doc(
            &server,
            ResponseTemplate::new(200).set_body_json(mini_doc("ptr.pet")),
            1,
        )
        .await;
        let (resolver, clock) = slingshot_with_clock(&server);
        let identity = did("did:plc:dawn");
        let by_did = AtIdentifier::Did(identity.clone());

        let first = resolver.resolve_minidoc(&by_did).await.unwrap();
        assert_eq!(first.handle, handle("handle.invalid"));
        clock.advance(WARM_RETRY_AFTER - Duration::from_secs(1));
        for _ in 0..3 {
            assert_eq!(resolver.resolve_minidoc(&by_did).await.unwrap(), first);
        }
        assert_eq!(resolver.stats().upstream_requests, 1);

        clock.advance(Duration::from_secs(1));
        let recovered = resolver.resolve_minidoc(&by_did).await.unwrap();
        assert_eq!(recovered.handle, handle("ptr.pet"));
        assert_eq!(recovered.pds, first.pds);
        assert_eq!(recovered.signing_key, first.signing_key);
        assert_eq!(resolver.get_by_did(&identity).unwrap(), recovered);
        assert_eq!(handle_owner(&resolver, "ptr.pet"), Some(identity));
        assert_eq!(resolver.resolve_minidoc(&by_did).await.unwrap(), recovered);
        assert_eq!(resolver.stats().upstream_requests, 2);
    }

    #[tokio::test]
    async fn a_handle_invalid_that_stays_invalid_is_retried_once_per_cooldown() {
        let server = MockServer::start().await;
        mount_mini_doc(
            &server,
            ResponseTemplate::new(200).set_body_json(mini_doc("handle.invalid")),
            1,
        )
        .await;
        mount_mini_doc(&server, ResponseTemplate::new(500), 1).await;
        mount_mini_doc(
            &server,
            ResponseTemplate::new(200).set_body_json(mini_doc("handle.invalid")),
            1,
        )
        .await;
        let (resolver, clock) = slingshot_with_clock(&server);
        let by_did = AtIdentifier::Did(did("did:plc:dawn"));
        let first = resolver.resolve_minidoc(&by_did).await.unwrap();

        clock.advance(WARM_RETRY_AFTER);
        for _ in 0..3 {
            assert_eq!(resolver.resolve_minidoc(&by_did).await.unwrap(), first);
        }
        assert_eq!(resolver.stats().upstream_requests, 2);

        clock.advance(WARM_RETRY_AFTER);
        for _ in 0..3 {
            assert_eq!(resolver.resolve_minidoc(&by_did).await.unwrap(), first);
        }
        assert_eq!(resolver.stats().upstream_requests, 3);
    }

    #[tokio::test]
    async fn a_handle_invalid_account_that_goes_inactive_stops_resolving() {
        let server = MockServer::start().await;
        mount_mini_doc(
            &server,
            ResponseTemplate::new(200).set_body_json(mini_doc("handle.invalid")),
            2,
        )
        .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.sync.getRepoStatus"))
            .respond_with(inactive_on_hydrant("takendown"))
            .mount(&server)
            .await;
        let (resolver, clock) = slingshot_with_clock(&server);
        let identity = did("did:plc:dawn");
        let by_did = AtIdentifier::Did(identity.clone());
        resolver.cache_doc_locked(
            serde_json::from_value(mini_doc("handle.invalid")).unwrap(),
            true,
        );

        clock.advance(WARM_RETRY_AFTER);
        assert_eq!(
            resolver.resolve_minidoc(&by_did).await,
            Err(IdentityResolveError::NotFound)
        );
        assert_eq!(
            resolver.get_by_did(&identity),
            Err(IdentityResolveError::NotFound)
        );
    }

    #[tokio::test]
    async fn reading_a_handle_invalid_queues_one_warm_per_cooldown() {
        let server = MockServer::start().await;
        mount_mini_doc(
            &server,
            ResponseTemplate::new(200).set_body_json(mini_doc("handle.invalid")),
            1,
        )
        .await;
        mount_mini_doc(
            &server,
            ResponseTemplate::new(200).set_body_json(mini_doc("ptr.pet")),
            1,
        )
        .await;
        let (resolver, clock) = slingshot_with_clock(&server);
        let identity = did("did:plc:dawn");
        resolver.observe(identity.clone(), handle("handle.invalid"));

        for _ in 0..3 {
            assert_eq!(
                resolver.get_by_did(&identity).unwrap().handle,
                handle("handle.invalid")
            );
        }
        assert_eq!(resolver.stats().warm_queued, 1);
        resolver.warm_one(identity.clone()).await;
        assert_eq!(resolver.stats().warm_resolved, 1);

        for _ in 0..3 {
            resolver.get_by_did(&identity).unwrap();
        }
        assert_eq!(resolver.stats().warm_queued, 1);

        clock.advance(WARM_RETRY_AFTER);
        assert_eq!(
            resolver.get_by_did(&identity).unwrap().handle,
            handle("handle.invalid")
        );
        assert_eq!(resolver.stats().warm_queued, 2);
        resolver.warm_one(identity.clone()).await;

        let recovered = resolver.get_by_did(&identity).unwrap();
        assert_eq!(recovered.handle, handle("ptr.pet"));
        assert_eq!(
            recovered.pds,
            Some(Url::parse("https://pds.example.com").unwrap())
        );
        assert_eq!(handle_owner(&resolver, "ptr.pet"), Some(identity));
        assert_eq!(resolver.stats().warm_queued, 2);
    }

    #[test]
    fn an_identity_frame_without_a_handle_replaces_the_handle_and_keeps_the_pds() {
        let resolver = resolver();
        let identity = did("did:plc:dawn");
        let pds = Url::parse("https://pds.example.com").unwrap();
        resolver.cache_doc_locked(
            MiniDoc {
                did: identity.clone(),
                handle: handle("ptr.pet"),
                pds: Some(pds.clone()),
                signing_key: None,
            },
            true,
        );

        resolver.observe(identity.clone(), handle("handle.invalid"));
        let doc = resolver.get_by_did(&identity).unwrap();
        assert_eq!(doc.handle, handle("handle.invalid"));
        assert_eq!(doc.pds, Some(pds));
        assert_eq!(handle_owner(&resolver, "ptr.pet"), None);
        assert_eq!(resolver.stats().warm_queued, 1);

        resolver.observe(identity.clone(), handle("ptr.pet"));
        assert_eq!(
            resolver.get_by_did(&identity).unwrap().handle,
            handle("ptr.pet")
        );
        assert_eq!(handle_owner(&resolver, "ptr.pet"), Some(identity));
    }
}
