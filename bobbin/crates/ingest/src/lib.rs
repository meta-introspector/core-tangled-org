use std::collections::{HashSet, VecDeque};
use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bobbin_edge_index::{
    AvatarCid, AvatarIndex, ClaimIndex, Coverage, CoverageWatch, EdgeStore, HydrantCursor,
    ParsedCid, PromotionSignal, RecordOutcome, Rejection, RepoTransition, Settlement, Settlements,
    StreamHealth, delete_record_indexes, upsert_record_indexes,
};
use bobbin_languages::{RepoHeads, default_branch_head};
use bobbin_record_lru::{PackedBody, RecordStore};
use bobbin_resolver::{
    HydrantClient, IdentityResolver, NormalizeRepoRefs, decode_record, synthesize_created_at_with,
};
use bobbin_runtime::{
    Clock, Entropy, NetworkError, UnixMicros, WsConn, WsMessage, WsStream, WsTransport,
};
use bobbin_types::edges::{Edge, ExtractError, Record, ticket_edge, ticket_editor};
use bobbin_types::ids::{RepoIdent, SubjectRef, owner_did_from_aturi};
use bobbin_types::org_tangled::actor::profile::{Profile, ProfileRecord};
use bobbin_types::org_tangled::git::refs::{Refs, RefsRecord};
use bobbin_types::org_tangled::repo::manifest::Manifest;
use bobbin_types::record::is_tombstone;
use bobbin_types::search::{SearchSink, SearchableRecord};
use bytes::Bytes;
use futures::StreamExt;
use jacquard_common::types::did::Did;
use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::{AtStrError, AtUri, Cid};
use jacquard_common::types::tid::Tid;
use jacquard_common::xrpc::XrpcResp as _;
use jacquard_common::{DefaultStr, IntoStatic};
use thiserror::Error;
use tokio::sync::broadcast;
use tokio::time::Instant;
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};
use url::Url;

mod analytics;
mod authorship;
mod chunks;
mod frame;
mod metrics;
pub mod moderation;
mod resolver;
mod shadow;
mod wait;
mod warming;
use frame::HydrantStreamErrorFrame;
pub use frame::{AccountFrame, FrameKind, HydrantFrame, IdentityFrame, RecordAction, RecordFrame};
use metrics::{EdgeDrop, FrameDrop};
pub use resolver::{RepoIdResolver, Resolution};
pub use shadow::{WarmingShadowBuffer, WarmingShadowSnapshot};
use warming::ParkedUpsert;
pub use warming::{WarmingBuffer, WarmingBufferSnapshot};

const TANGLED_PREFIX: &str = "sh.tangled.";
const ORG_TANGLED_PREFIX: &str = "org.tangled.";
const RECONNECT_INITIAL_DELAY: Duration = Duration::from_millis(500);
const RECONNECT_MAX_DELAY: Duration = Duration::from_secs(30);
const PING_INTERVAL: Duration = Duration::from_secs(20);
const PONG_TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
// a socket-activated hydrant holds the connect while it restarts, which can take minutes
const RESTART_CONNECT_TIMEOUT: Duration = Duration::from_secs(300);
const HEAD_TIMEOUT: Duration = Duration::from_secs(5);
const READY_SKEW: Duration = Duration::from_secs(60);
const FRAME_CHANNEL_DEPTH: usize = 256;
const CONTROL_CHANNEL_DEPTH: usize = 16;
const READER_HOLD_LIMIT: usize = 64;
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
const IDENTITY_WAIT_POLL: Duration = Duration::from_secs(1);
/// well inside the startup probe's ten minutes
pub const IDENTITY_MAX_WAIT: Duration = Duration::from_secs(180);
const NORMAL_CLOSE: u16 = 1000;
const SERVICE_RESTART_CLOSE: u16 = 1012;
const WARMING_FLUSH_PARALLELISM: usize = 64;
pub const DEFAULT_INGEST_PARALLELISM: NonZeroUsize = match NonZeroUsize::new(16) {
    Some(n) => n,
    None => unreachable!(),
};
pub const DEFAULT_IDLE_PROMOTE_MIN_EVENTS: NonZeroU64 = match NonZeroU64::new(256) {
    Some(n) => n,
    None => unreachable!(),
};

pub use analytics::{Analytics, PosthogConfig};
pub use authorship::TicketAuthorship;
pub use chunks::chunk_frames;
pub use wait::IdentityWait;

/// what ingest does with a record that is past its lexicon's limits
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Validation {
    Off,
    Log,
    #[default]
    Enforce,
}

impl std::str::FromStr for Validation {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "off" => Ok(Self::Off),
            "log" => Ok(Self::Log),
            "enforce" => Ok(Self::Enforce),
            other => Err(format!(
                "validation must be `off`, `log` or `enforce`, got `{other}`"
            )),
        }
    }
}

#[derive(Clone, Debug)]
pub struct IngestConfig {
    pub hydrant_base: Url,
    pub start_cursor: HydrantCursor,
    pub parallelism: NonZeroUsize,
    pub idle_promote_min_events: NonZeroU64,
    pub chunks: bool,
}

impl IngestConfig {
    pub fn new(hydrant_base: Url) -> Self {
        Self {
            hydrant_base,
            start_cursor: HydrantCursor::new(0),
            parallelism: DEFAULT_INGEST_PARALLELISM,
            idle_promote_min_events: DEFAULT_IDLE_PROMOTE_MIN_EVENTS,
            chunks: false,
        }
    }

    /// hydrant refuses a cursor from another stream
    fn stream_url(&self, cursor: HydrantCursor, stream: Option<&str>) -> Result<Url, IngestError> {
        let mut url = websocket_url(&self.hydrant_base)?;
        url.set_path("/stream");
        url.query_pairs_mut()
            .clear()
            .append_pair("cursor", &cursor.raw().to_string());
        if let Some(stream) = stream {
            url.query_pairs_mut().append_pair("stream", stream);
        }
        Ok(url)
    }
}

fn websocket_url(base: &Url) -> Result<Url, IngestError> {
    let mut url = base.clone();
    match url.scheme() {
        "http" => url
            .set_scheme("ws")
            .map_err(|_| IngestError::Url("set ws scheme"))?,
        "https" => url
            .set_scheme("wss")
            .map_err(|_| IngestError::Url("set wss scheme"))?,
        "ws" | "wss" => {}
        other => return Err(IngestError::UnknownScheme(other.to_owned())),
    }
    Ok(url)
}

#[derive(Debug, Error)]
pub enum IngestError {
    #[error("invalid hydrant url: {0}")]
    Url(&'static str),
    #[error("unsupported url scheme: {0}")]
    UnknownScheme(String),
    #[error("network: {0}")]
    Network(#[from] NetworkError),
    #[error("frame decode: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("invalid at-uri synthesized from frame: {0}")]
    InvalidAtUri(#[from] AtStrError),
    #[error("record extraction: {0}")]
    Extract(#[from] ExtractError),
    #[error("hydrant did not respond to ping within {0:?}")]
    PongTimeout(Duration),
    #[error("hydrant did not finish the websocket handshake within {0:?}")]
    ConnectTimeout(Duration),
    #[error("websocket send blocked for at least {0:?}, treating link as dead")]
    SendTimeout(Duration),
    #[error("hydrant disconnected because bobbin's stream consumer fell behind: {message}")]
    ConsumerTooSlow { message: String },
    #[error("hydrant signaled stream error {code}: {message}")]
    HydrantStream { code: String, message: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum DisconnectKind {
    Url,
    UnknownScheme,
    Network,
    Decode,
    InvalidAtUri,
    Extract,
    ConnectTimeout,
    PongTimeout,
    SendTimeout,
    ConsumerTooSlow,
    HydrantStream,
}

impl DisconnectKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Url => "url",
            Self::UnknownScheme => "unknown_scheme",
            Self::Network => "network",
            Self::Decode => "decode",
            Self::InvalidAtUri => "invalid_at_uri",
            Self::Extract => "extract",
            Self::ConnectTimeout => "connect_timeout",
            Self::PongTimeout => "pong_timeout",
            Self::SendTimeout => "send_timeout",
            Self::ConsumerTooSlow => "consumer_too_slow",
            Self::HydrantStream => "hydrant_stream",
        }
    }

    pub fn from_error(err: &IngestError) -> Self {
        match err {
            IngestError::Url(_) => Self::Url,
            IngestError::UnknownScheme(_) => Self::UnknownScheme,
            IngestError::Network(_) => Self::Network,
            IngestError::Decode(_) => Self::Decode,
            IngestError::InvalidAtUri(_) => Self::InvalidAtUri,
            IngestError::Extract(_) => Self::Extract,
            IngestError::ConnectTimeout(_) => Self::ConnectTimeout,
            IngestError::PongTimeout(_) => Self::PongTimeout,
            IngestError::SendTimeout(_) => Self::SendTimeout,
            IngestError::ConsumerTooSlow { .. } => Self::ConsumerTooSlow,
            IngestError::HydrantStream { .. } => Self::HydrantStream,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisconnectSnapshot {
    pub kind: DisconnectKind,
    pub message: String,
    pub at_unix_micros: UnixMicros,
    pub last_cursor: HydrantCursor,
}

#[derive(Default)]
pub struct DisconnectSink {
    last: std::sync::Mutex<Option<DisconnectSnapshot>>,
    count: std::sync::atomic::AtomicU64,
}

impl DisconnectSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&self, snap: DisconnectSnapshot) {
        *self.last.lock().expect("disconnect sink mutex poisoned") = Some(snap);
        self.count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> Option<DisconnectSnapshot> {
        self.last
            .lock()
            .expect("disconnect sink mutex poisoned")
            .clone()
    }

    pub fn count(&self) -> u64 {
        self.count.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SessionOutcome {
    Progressed,
    Empty,
    Restarting,
}

#[derive(Debug)]
struct SessionEnd {
    outcome: SessionOutcome,
    error: Option<IngestError>,
}

pub type RepoClaimedHook = dyn Fn(&Did<DefaultStr>) + Send + Sync;
pub type AccountDeletedHook = dyn Fn(&Did<DefaultStr>) + Send + Sync;

pub struct IngestRuntime<S: SearchSink + 'static> {
    pub store: Arc<EdgeStore>,
    pub claims: Arc<ClaimIndex>,
    pub coverage: Arc<CoverageWatch>,
    pub search: Arc<S>,
    pub records: Arc<dyn RecordStore>,
    pub resolver: Arc<RepoIdResolver>,
    pub identity: Arc<IdentityResolver>,
    pub clock: Arc<dyn Clock>,
    pub entropy: Arc<dyn Entropy>,
    pub stream_health: Arc<StreamHealth>,
    pub ws: Arc<dyn WsTransport>,
    pub hydrant: Option<HydrantClient>,
    pub cancel: CancellationToken,
    pub disconnects: Option<Arc<DisconnectSink>>,
    pub warming_shadow: Option<Arc<WarmingShadowBuffer>>,
    pub warming_buffer: Option<Arc<WarmingBuffer>>,
    pub settlements: Option<Arc<Settlements>>,
    pub on_repo_claimed: Option<Arc<RepoClaimedHook>>,
    pub on_account_deleted: Option<Arc<AccountDeletedHook>>,
    pub analytics: Option<Arc<Analytics>>,
    pub ticket_authorship: Option<Arc<TicketAuthorship>>,
    pub identity_wait: Option<Arc<IdentityWait>>,
    pub heads: Option<Arc<RepoHeads>>,
    pub avatars: Option<Arc<AvatarIndex>>,
    pub validation: Validation,
}

impl<S: SearchSink + 'static> Clone for IngestRuntime<S> {
    fn clone(&self) -> Self {
        Self {
            store: self.store.clone(),
            claims: self.claims.clone(),
            coverage: self.coverage.clone(),
            search: self.search.clone(),
            records: self.records.clone(),
            resolver: self.resolver.clone(),
            identity: self.identity.clone(),
            clock: self.clock.clone(),
            entropy: self.entropy.clone(),
            stream_health: self.stream_health.clone(),
            ws: self.ws.clone(),
            hydrant: self.hydrant.clone(),
            cancel: self.cancel.clone(),
            disconnects: self.disconnects.clone(),
            warming_shadow: self.warming_shadow.clone(),
            warming_buffer: self.warming_buffer.clone(),
            settlements: self.settlements.clone(),
            on_repo_claimed: self.on_repo_claimed.clone(),
            on_account_deleted: self.on_account_deleted.clone(),
            analytics: self.analytics.clone(),
            ticket_authorship: self.ticket_authorship.clone(),
            identity_wait: self.identity_wait.clone(),
            heads: self.heads.clone(),
            avatars: self.avatars.clone(),
            validation: self.validation,
        }
    }
}

impl<S: SearchSink + 'static> IngestRuntime<S> {
    fn pipeline_ctx(&self) -> PipelineCtx<'_, S> {
        PipelineCtx {
            resolver: &self.resolver,
            identity: &self.identity,
            store: &self.store,
            claims: &self.claims,
            coverage: &self.coverage,
            records: &*self.records,
            search: &self.search,
            shadow: self.warming_shadow.as_deref(),
            buffer: self.warming_buffer.as_deref(),
            settlements: self.settlements.as_deref(),
            analytics: self.analytics.as_deref(),
            authorship: self.ticket_authorship.as_deref(),
            identity_wait: self.identity_wait.as_deref(),
            heads: self.heads.as_deref(),
            avatars: self.avatars.as_deref(),
            validation: self.validation,
        }
    }
}

struct PipelineCtx<'a, S: SearchSink + 'static> {
    resolver: &'a RepoIdResolver,
    identity: &'a IdentityResolver,
    store: &'a EdgeStore,
    claims: &'a ClaimIndex,
    coverage: &'a CoverageWatch,
    records: &'a dyn RecordStore,
    search: &'a S,
    shadow: Option<&'a WarmingShadowBuffer>,
    buffer: Option<&'a WarmingBuffer>,
    settlements: Option<&'a Settlements>,
    analytics: Option<&'a Analytics>,
    authorship: Option<&'a TicketAuthorship>,
    identity_wait: Option<&'a IdentityWait>,
    heads: Option<&'a RepoHeads>,
    avatars: Option<&'a AvatarIndex>,
    validation: Validation,
}

impl<S: SearchSink + 'static> PipelineCtx<'_, S> {
    // | and not || because each one starts counting its max wait the first time it's asked
    fn still_waiting(&self) -> bool {
        self.authorship.is_some_and(TicketAuthorship::keep_waiting)
            | self.identity_wait.is_some_and(IdentityWait::keep_waiting)
    }
}

pub async fn run<S: SearchSink + 'static>(
    config: IngestConfig,
    runtime: IngestRuntime<S>,
) -> Result<(), IngestError> {
    let frames = FrameCounter::default();
    let warming_flusher = spawn_warming_flusher(&runtime);
    let author_flusher = spawn_author_flusher(&runtime);
    let identity_flusher = spawn_identity_flusher(&runtime);
    let result = run_inner(config, &runtime, &frames).await;
    for handle in [author_flusher, identity_flusher].into_iter().flatten() {
        handle.abort();
    }
    if let Some(handle) = warming_flusher
        && let Err(join) = handle.await
    {
        warn!(?join, "warming flusher task panicked");
    }
    result
}

async fn run_inner<S: SearchSink + 'static>(
    config: IngestConfig,
    runtime: &IngestRuntime<S>,
    frames: &FrameCounter,
) -> Result<(), IngestError> {
    let mut backoff = RECONNECT_INITIAL_DELAY;
    let mut connect_timeout = CONNECT_TIMEOUT;
    let mut replay_head = None;
    let mut stream = None;
    if config.chunks
        && runtime.coverage.snapshot().events_processed() == 0
        && config.start_cursor.raw() == 0
    {
        replay_head = fetch_replay_head(runtime).await;
        stream = chunks::load(&config, runtime, replay_head).await;
    }
    loop {
        let cursor = next_connect_cursor(runtime.coverage.snapshot(), config.start_cursor);
        let opened = runtime.clock.now_instant();
        runtime
            .stream_health
            .connecting(runtime.clock.now_unix_micros());
        if replay_head.is_none() && !runtime.coverage.snapshot().is_ready() {
            replay_head = fetch_replay_head(runtime).await;
        }
        let SessionEnd { outcome, error } = run_session(
            &config,
            cursor,
            stream.as_deref(),
            replay_head,
            connect_timeout,
            runtime,
            frames,
        )
        .await;
        let open_for = runtime.clock.now_instant().duration_since(opened);
        if runtime.cancel.is_cancelled() {
            info!(
                last_cursor = runtime.coverage.snapshot().last_cursor().raw(),
                "ingest stopped after shutdown signal"
            );
            return Ok(());
        }
        match (outcome, &error) {
            (SessionOutcome::Progressed, None) => info!(
                open_secs = open_for.as_secs(),
                "hydrant stream closed after delivering frames, reconnecting"
            ),
            (SessionOutcome::Empty, None) => warn!(
                open_secs = open_for.as_secs(),
                "hydrant stream closed without delivering frames"
            ),
            (SessionOutcome::Restarting, None) => info!(
                open_secs = open_for.as_secs(),
                "hydrant is restarting, reconnecting"
            ),
            (_, Some(err)) => warn!(
                ?err,
                open_secs = open_for.as_secs(),
                "hydrant stream errored"
            ),
        }
        if let Some(err) = error.as_ref() {
            let kind = DisconnectKind::from_error(err);
            metrics::disconnected(kind);
            if let Some(sink) = runtime.disconnects.as_ref() {
                sink.record(DisconnectSnapshot {
                    kind,
                    message: err.to_string(),
                    at_unix_micros: runtime.clock.now_unix_micros(),
                    last_cursor: runtime.coverage.snapshot().last_cursor(),
                });
            }
        }
        runtime.stream_health.disconnected(
            runtime.clock.now_unix_micros(),
            error.as_ref().map(|err| err.to_string()).as_deref(),
        );
        // only a cold start gets past a stream mismatch
        if let Some(err) = error.filter(
            |err| matches!(err, IngestError::HydrantStream { code, .. } if code == "StreamMismatch"),
        ) {
            return Err(err);
        }
        connect_timeout = CONNECT_TIMEOUT;
        match outcome {
            SessionOutcome::Progressed => backoff = RECONNECT_INITIAL_DELAY,
            SessionOutcome::Restarting => {
                backoff = RECONNECT_INITIAL_DELAY;
                connect_timeout = RESTART_CONNECT_TIMEOUT;
            }
            SessionOutcome::Empty => {
                tokio::select! {
                    biased;
                    _ = runtime.cancel.cancelled() => return Ok(()),
                    _ = runtime.clock.sleep(jittered(backoff, &*runtime.entropy)) => {}
                }
                backoff = (backoff * 2).min(RECONNECT_MAX_DELAY);
            }
        }
    }
}

fn spawn_warming_flusher<S: SearchSink + 'static>(
    runtime: &IngestRuntime<S>,
) -> Option<tokio::task::JoinHandle<()>> {
    runtime.warming_buffer.as_ref()?;
    let rt = runtime.clone();
    Some(tokio::spawn(async move {
        let buffer = rt
            .warming_buffer
            .as_deref()
            .expect("warming flusher only spawns when buffer is set");
        let mut rx = rt.coverage.subscribe();
        let reason = loop {
            if rx.borrow_and_update().is_ready() {
                break FlushReason::Ready;
            }
            tokio::select! {
                biased;
                _ = rt.cancel.cancelled() => break FlushReason::Cancelled,
                res = rx.changed() => match res {
                    Ok(()) => continue,
                    Err(_) => break FlushReason::CoverageDropped,
                },
            }
        };
        flush_warming_buffer(&rt, buffer, reason).await;
    }))
}

fn spawn_author_flusher<S: SearchSink + 'static>(
    runtime: &IngestRuntime<S>,
) -> Option<tokio::task::JoinHandle<()>> {
    let rt = runtime.clone();
    let authorship = rt.ticket_authorship.clone()?;
    Some(tokio::spawn(async move {
        let mut done = authorship.authors().subscribe();
        loop {
            tokio::select! {
                biased;
                _ = rt.cancel.cancelled() => return,
                _ = wait_until(authorship.wait_deadline(), rt.clock.as_ref()) => {}
                repo = done.recv() => match repo {
                    Ok(repo) => authorship.flush(&*rt.search, &repo).await,
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        authorship.flush_idle(&*rt.search).await;
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                },
            }
            if authorship.wait_over() && !waiting_for_identities(&rt) {
                rt.coverage.update(|c| c.force_ready());
                info!(
                    target: "bobbin_ingest::coverage",
                    "ticket authors landed or the wait ran out, promoting coverage to ready",
                );
            }
        }
    }))
}

fn spawn_identity_flusher<S: SearchSink + 'static>(
    runtime: &IngestRuntime<S>,
) -> Option<tokio::task::JoinHandle<()>> {
    let rt = runtime.clone();
    let identities = rt.identity_wait.clone()?;
    Some(tokio::spawn(async move {
        while !rt.coverage.snapshot().is_ready() {
            tokio::select! {
                biased;
                _ = rt.cancel.cancelled() => return,
                _ = rt.clock.sleep(IDENTITY_WAIT_POLL) => {}
            }
            if identities.wait_over() && !waiting_for_authors(&rt) {
                rt.coverage.update(|c| c.force_ready());
                info!(
                    target: "bobbin_ingest::coverage",
                    backlog = identities.backlog(),
                    "identities warmed or the wait ran out, promoting coverage to ready",
                );
            }
        }
    }))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FlushReason {
    Ready,
    Cancelled,
    CoverageDropped,
}

impl FlushReason {
    fn as_str(self) -> &'static str {
        match self {
            FlushReason::Ready => "ready",
            FlushReason::Cancelled => "cancelled",
            FlushReason::CoverageDropped => "coverage_dropped",
        }
    }
}

async fn flush_warming_buffer<S: SearchSink + 'static>(
    runtime: &IngestRuntime<S>,
    buffer: &WarmingBuffer,
    reason: FlushReason,
) {
    let _drain = buffer.drain_lock.lock().await;
    let drained = buffer.drain_for_promote().await;
    if drained.is_empty() {
        return;
    }
    if reason != FlushReason::Ready {
        info!(
            target: "bobbin_ingest::warming",
            abandoned_entries = drained.len(),
            reason = reason.as_str(),
            "abandoning parked items on non-ready flush",
        );
        return;
    }
    let mut unique = HashSet::with_hasher(buffer.hasher().clone());
    let upserts: Vec<_> = drained
        .into_iter()
        .map(|(upsert, deps)| {
            unique.extend(deps);
            upsert
        })
        .collect();
    futures::stream::iter(unique)
        .for_each_concurrent(WARMING_FLUSH_PARALLELISM, |key| async move {
            let _ = runtime.resolver.resolve(&key.owner, &key.rkey).await;
        })
        .await;
    let count = upserts.len();
    finalize_drained(&runtime.pipeline_ctx(), upserts).await;
    info!(
        target: "bobbin_ingest::warming",
        flushed_entries = count,
        reason = reason.as_str(),
        "drained warming buffer",
    );
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FramesDelivered(u64);

#[derive(Clone, Debug, Default)]
struct FrameCounter(Arc<AtomicU64>);

impl FrameCounter {
    fn delivered(&self) -> FramesDelivered {
        FramesDelivered(self.0.load(Ordering::Acquire))
    }

    fn deliver(&self) {
        self.0.fetch_add(1, Ordering::Release);
    }
}

fn promote_if_caught_up<S: SearchSink + 'static>(
    runtime: &IngestRuntime<S>,
    min_events: NonZeroU64,
    delivered: FramesDelivered,
) {
    let snap = runtime.coverage.snapshot();
    if snap.is_ready()
        || snap.events_processed() < min_events.get()
        || runtime.pipeline_ctx().still_waiting()
    {
        return;
    }
    runtime.coverage.update(|c| c.force_ready());
    info!(
        target: "bobbin_ingest::coverage",
        events_processed = snap.events_processed(),
        frames_delivered = delivered.0,
        last_cursor = snap.last_cursor().raw(),
        "a live socket didn't deliver a frame across a keepalive interval, promoting coverage to ready",
    );
}

/// the newest event hydrant holds before we subscribe, so a warming replay can
/// promote the moment it gets there. `None` leaves promotion to the idle check
async fn fetch_replay_head<S: SearchSink + 'static>(
    runtime: &IngestRuntime<S>,
) -> Option<HydrantCursor> {
    let client = runtime.hydrant.as_ref()?;
    let head = tokio::select! {
        biased;
        _ = runtime.cancel.cancelled() => return None,
        res = client.stream_head() => res,
        _ = runtime.clock.sleep(HEAD_TIMEOUT) => {
            warn!(timeout = ?HEAD_TIMEOUT, "hydrant didn't report its stream head, coverage waits for an idle stream");
            return None;
        }
    };
    match head {
        Ok(Some(id)) => {
            info!(
                target: "bobbin_ingest::coverage",
                head = id,
                "coverage promotes once the replay reaches hydrant's stream head",
            );
            Some(HydrantCursor::new(id))
        }
        Ok(None) => {
            debug!(target: "bobbin_ingest::coverage", "hydrant holds no events yet, coverage waits for an idle stream");
            None
        }
        Err(err) => {
            warn!(
                ?err,
                "couldn't read hydrant's stream head, coverage waits for an idle stream"
            );
            None
        }
    }
}

fn waiting_for_authors<S: SearchSink + 'static>(runtime: &IngestRuntime<S>) -> bool {
    runtime
        .ticket_authorship
        .as_deref()
        .is_some_and(TicketAuthorship::keep_waiting)
}

fn waiting_for_identities<S: SearchSink + 'static>(runtime: &IngestRuntime<S>) -> bool {
    runtime
        .identity_wait
        .as_deref()
        .is_some_and(IdentityWait::keep_waiting)
}

fn promote_at_head<S: SearchSink + 'static>(runtime: &IngestRuntime<S>, head: HydrantCursor) {
    let snap = runtime.coverage.snapshot();
    if snap.is_ready() || snap.last_cursor() < head || runtime.pipeline_ctx().still_waiting() {
        return;
    }
    runtime.coverage.update(|c| c.force_ready());
    info!(
        target: "bobbin_ingest::coverage",
        events_processed = snap.events_processed(),
        last_cursor = snap.last_cursor().raw(),
        head = head.raw(),
        "the replay reached hydrant's stream head, promoting coverage to ready",
    );
}

fn next_connect_cursor(snapshot: Coverage, start: HydrantCursor) -> HydrantCursor {
    if snapshot.events_processed() == 0 {
        start
    } else {
        HydrantCursor::new(snapshot.last_cursor().raw().saturating_add(1))
    }
}

fn jittered(base: Duration, entropy: &dyn Entropy) -> Duration {
    let base_ms = u64::try_from(base.as_millis()).unwrap_or(u64::MAX);
    let cap_ms = (base_ms / 4).max(1);
    base + Duration::from_millis(entropy.next_u64() % cap_ms)
}

async fn run_session<S: SearchSink + 'static>(
    config: &IngestConfig,
    cursor: HydrantCursor,
    stream: Option<&str>,
    replay_head: Option<HydrantCursor>,
    connect_timeout: Duration,
    runtime: &IngestRuntime<S>,
    frames: &FrameCounter,
) -> SessionEnd {
    let url = match config.stream_url(cursor, stream) {
        Ok(u) => u,
        Err(e) => {
            return SessionEnd {
                outcome: SessionOutcome::Empty,
                error: Some(e),
            };
        }
    };
    info!(%url, "connecting to hydrant /stream");
    let connect = tokio::select! {
        biased;
        _ = runtime.cancel.cancelled() => {
            return SessionEnd { outcome: SessionOutcome::Empty, error: None };
        }
        res = runtime.ws.connect(url) => res.map_err(IngestError::Network),
        _ = runtime.clock.sleep(connect_timeout) => {
            Err(IngestError::ConnectTimeout(connect_timeout))
        }
    };
    let WsConn {
        sink: mut ws_sink,
        stream: ws_stream,
    } = match connect {
        Ok(c) => c,
        Err(e) => {
            return SessionEnd {
                outcome: SessionOutcome::Empty,
                error: Some(e),
            };
        }
    };
    runtime
        .stream_health
        .connected(runtime.clock.now_unix_micros());

    let (frame_tx, processor) = spawn_pipeline(config, runtime, replay_head);

    let (control_tx, mut control_rx) = tokio::sync::mpsc::channel::<WsEvent>(CONTROL_CHANNEL_DEPTH);
    let session_cancel = runtime.cancel.child_token();
    let reader_cancel = session_cancel.clone();
    let reader = tokio::spawn(reader_loop(
        ws_stream,
        frame_tx,
        control_tx,
        frames.clone(),
        reader_cancel,
    ));

    let mut next_ping = runtime.clock.now_instant() + PING_INTERVAL;
    let mut pong_deadline: Option<Instant> = None;
    let mut quiet: Option<FramesDelivered> = None;

    let writer_error: Option<IngestError> = loop {
        tokio::select! {
            biased;
            _ = runtime.cancel.cancelled() => {
                let _ = timed_send(
                    &mut ws_sink,
                    WsMessage::Close { code: NORMAL_CLOSE, reason: "bobbin shutdown".to_owned() },
                ).await;
                break None;
            }
            _ = runtime.clock.sleep_until(next_ping) => {
                next_ping = runtime.clock.now_instant() + PING_INTERVAL;
                if pong_deadline.is_none() {
                    let delivered = frames.delivered();
                    if quiet.replace(delivered) == Some(delivered) {
                        promote_if_caught_up(runtime, config.idle_promote_min_events, delivered);
                    }
                    if let Err(e) = timed_send(&mut ws_sink, WsMessage::Ping(Bytes::new())).await {
                        break Some(e);
                    }
                    pong_deadline = Some(runtime.clock.now_instant() + PONG_TIMEOUT);
                }
            }
            _ = wait_until(pong_deadline, runtime.clock.as_ref()) => {
                break Some(IngestError::PongTimeout(PONG_TIMEOUT));
            }
            evt = control_rx.recv() => {
                let Some(evt) = evt else { break None; };
                match evt {
                    WsEvent::IncomingPing(payload) => {
                        if let Err(e) = timed_send(&mut ws_sink, WsMessage::Pong(payload)).await {
                            break Some(e);
                        }
                    }
                    WsEvent::IncomingPong => {
                        pong_deadline = None;
                    }
                }
            }
        }
    };

    session_cancel.cancel();
    drop(ws_sink);
    drop(control_rx);

    let reader_end = reader.await.unwrap_or(SessionEnd {
        outcome: SessionOutcome::Empty,
        error: None,
    });
    if let Err(join) = processor.await {
        warn!(?join, "frame processor task panicked");
    }
    SessionEnd {
        outcome: reader_end.outcome,
        error: writer_error.or(reader_end.error),
    }
}

/// frames prep in parallel and buffered keeps them in cursor order
fn spawn_pipeline<S: SearchSink + 'static>(
    config: &IngestConfig,
    runtime: &IngestRuntime<S>,
    replay_head: Option<HydrantCursor>,
) -> (
    tokio::sync::mpsc::Sender<HydrantFrame>,
    tokio::task::JoinHandle<()>,
) {
    let (frame_tx, frame_rx) = tokio::sync::mpsc::channel::<HydrantFrame>(FRAME_CHANNEL_DEPTH);
    let parallelism = config.parallelism.get();
    let processor_runtime = runtime.clone();
    let processor = tokio::spawn(async move {
        let cancel = processor_runtime.cancel.clone();
        let prep_rt = processor_runtime.clone();
        let claim_rt = processor_runtime.clone();
        let resolve_rt = processor_runtime.clone();
        let commit_rt = processor_runtime;

        let pipeline = ReceiverStream::new(frame_rx)
            .map(move |frame| prep_stage(frame, prep_rt.clone()))
            .buffered(parallelism)
            .then(move |staged| claim_stage(staged, claim_rt.clone()))
            .map(move |staged| resolve_stage(staged, resolve_rt.clone(), replay_head))
            .buffered(parallelism)
            .for_each(move |staged| {
                commit_stage(staged, commit_rt.clone(), parallelism, replay_head)
            });

        tokio::select! {
            biased;
            _ = cancel.cancelled() => {},
            _ = pipeline => {},
        }
    });
    (frame_tx, processor)
}

async fn timed_send(
    sink: &mut Box<dyn bobbin_runtime::WsSink>,
    msg: WsMessage,
) -> Result<(), IngestError> {
    match tokio::time::timeout(SEND_TIMEOUT, sink.send(msg)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(IngestError::Network(e)),
        Err(_elapsed) => Err(IngestError::SendTimeout(SEND_TIMEOUT)),
    }
}

async fn reader_loop(
    mut ws_stream: Box<dyn WsStream>,
    frame_tx: tokio::sync::mpsc::Sender<HydrantFrame>,
    control_tx: tokio::sync::mpsc::Sender<WsEvent>,
    frames: FrameCounter,
    cancel: CancellationToken,
) -> SessionEnd {
    let mut outcome = SessionOutcome::Empty;
    let mut held: VecDeque<HydrantFrame> = VecDeque::new();

    let error: Option<IngestError> = loop {
        let step = if held.is_empty() {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => ReaderStep::Cancelled,
                msg = ws_stream.next() => ReaderStep::WsMessage(msg),
            }
        } else if held.len() < READER_HOLD_LIMIT {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => ReaderStep::Cancelled,
                permit_result = frame_tx.reserve() => match permit_result {
                    Ok(permit) => {
                        let frame = held
                            .pop_front()
                            .expect("non-empty held when reserve succeeds");
                        permit.send(frame);
                        ReaderStep::Sent
                    }
                    Err(_) => ReaderStep::FrameSinkClosed,
                },
                msg = ws_stream.next() => ReaderStep::WsMessage(msg),
            }
        } else {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => ReaderStep::Cancelled,
                permit_result = frame_tx.reserve() => match permit_result {
                    Ok(permit) => {
                        let frame = held
                            .pop_front()
                            .expect("held at limit when reserve succeeds");
                        permit.send(frame);
                        ReaderStep::Sent
                    }
                    Err(_) => ReaderStep::FrameSinkClosed,
                },
            }
        };

        match step {
            ReaderStep::Cancelled => break None,
            ReaderStep::FrameSinkClosed => break None,
            ReaderStep::Sent => {
                outcome = SessionOutcome::Progressed;
            }
            ReaderStep::WsMessage(msg) => {
                let Some(msg) = msg else {
                    break None;
                };
                let parsed = match msg {
                    Ok(m) => m,
                    Err(e) => break Some(IngestError::Network(e)),
                };
                match parsed {
                    WsMessage::Text(text) => {
                        let frame = match classify_text_frame(&text) {
                            Ok(f) => f,
                            Err(e) => break Some(e),
                        };
                        frames.deliver();
                        held.push_back(frame);
                    }
                    WsMessage::Binary(_) => {
                        debug!("hydrant sent unexpected binary frame, ignoring");
                    }
                    WsMessage::Ping(payload) => {
                        if control_tx
                            .send(WsEvent::IncomingPing(payload))
                            .await
                            .is_err()
                        {
                            break None;
                        }
                    }
                    WsMessage::Pong(_) => {
                        if control_tx.send(WsEvent::IncomingPong).await.is_err() {
                            break None;
                        }
                    }
                    WsMessage::Close { code, reason } => {
                        debug!(code, %reason, "hydrant closed stream");
                        if code == SERVICE_RESTART_CLOSE {
                            outcome = SessionOutcome::Restarting;
                        }
                        break None;
                    }
                }
            }
        }
    };
    SessionEnd { outcome, error }
}

enum ReaderStep {
    Cancelled,
    FrameSinkClosed,
    Sent,
    WsMessage(Option<Result<WsMessage, NetworkError>>),
}

fn classify_text_frame(text: &str) -> Result<HydrantFrame, IngestError> {
    #[derive(serde::Deserialize)]
    struct PeekType<'a> {
        #[serde(rename = "type", borrow)]
        kind: Option<std::borrow::Cow<'a, str>>,
    }
    let is_error_frame = serde_json::from_str::<PeekType>(text)
        .ok()
        .and_then(|p| p.kind)
        .as_deref()
        == Some("error");
    if is_error_frame {
        return match serde_json::from_str::<HydrantStreamErrorFrame>(text) {
            Ok(err_frame) => Err(classify_hydrant_error(err_frame)),
            Err(decode_err) => Err(IngestError::Decode(decode_err)),
        };
    }
    serde_json::from_str::<HydrantFrame>(text).map_err(IngestError::Decode)
}

fn classify_hydrant_error(frame: HydrantStreamErrorFrame) -> IngestError {
    let HydrantStreamErrorFrame { error, message } = frame;
    let message = message.unwrap_or_default();
    match error.as_str() {
        "ConsumerTooSlow" => IngestError::ConsumerTooSlow { message },
        _ => IngestError::HydrantStream {
            code: error,
            message,
        },
    }
}

#[derive(Debug)]
enum WsEvent {
    IncomingPing(Bytes),
    IncomingPong,
}

async fn wait_until(deadline: Option<Instant>, clock: &dyn Clock) {
    match deadline {
        Some(d) => clock.sleep_until(d).await,
        None => std::future::pending::<()>().await,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Regime {
    Replay,
    Live,
    NonRecord,
}

impl Regime {
    fn as_str(self) -> &'static str {
        match self {
            Self::Replay => "replay",
            Self::Live => "live",
            Self::NonRecord => "non_record",
        }
    }
}

struct Pending {
    cursor: HydrantCursor,
    signal: PromotionSignal,
    regime: Regime,
    op: PendingOp,
}

impl Pending {
    // replays keep their stored live flag, so only frames past hydrant's head are new
    fn is_fresh(&self, coverage: Coverage, head: Option<HydrantCursor>) -> bool {
        self.regime == Regime::Live
            && head.map_or(coverage.is_ready() || self.signal.caught_up(), |head| {
                self.cursor > head
            })
    }
}

enum PendingOp {
    Noop,
    Identity(Option<IdentityFrame>),
    Account(Option<AccountFrame>),
    Rejected {
        source: AtUri<DefaultStr>,
        cid: Option<Cid<DefaultStr>>,
        outcome: RecordOutcome,
    },
    Upsert(Box<UpsertPieces>),
    Parked {
        nsid: Nsid<DefaultStr>,
    },
    Delete {
        source: AtUri<DefaultStr>,
        nsid: Nsid<DefaultStr>,
        rev: Tid,
    },
}

struct Prepared {
    pending: Pending,
    prepare_start: Instant,
    prepare_end: Instant,
}

struct Resolved {
    pending: Pending,
    prepare_start: Instant,
    prepare_end: Instant,
    resolve_start: Instant,
    resolve_end: Instant,
}

fn pending_nsid(op: &PendingOp) -> Option<&Nsid<DefaultStr>> {
    match op {
        PendingOp::Upsert(pieces) => Some(&pieces.nsid),
        PendingOp::Delete { nsid, .. } => Some(nsid),
        PendingOp::Parked { nsid, .. } => Some(nsid),
        PendingOp::Noop
        | PendingOp::Identity(_)
        | PendingOp::Account(_)
        | PendingOp::Rejected { .. } => None,
    }
}

fn pending_edge_count(op: &PendingOp) -> u64 {
    match op {
        PendingOp::Upsert(pieces) => pieces.edges.len() as u64,
        _ => 0,
    }
}

async fn prep_stage<S: SearchSink + 'static>(
    frame: HydrantFrame,
    rt: IngestRuntime<S>,
) -> Prepared {
    let now = rt.clock.now_unix_micros();
    let prepare_start = rt.clock.now_instant();
    let ctx = rt.pipeline_ctx();
    let pending = prepare_frame(frame, &ctx, now).await;
    let prepare_end = rt.clock.now_instant();
    Prepared {
        pending,
        prepare_start,
        prepare_end,
    }
}

/// the one stage that writes shared state before commit, so it runs serially
/// repo claims have to land in cursor order or the parallel resolve below reads a half applied rename
async fn claim_stage<S: SearchSink + 'static>(staged: Prepared, rt: IngestRuntime<S>) -> Prepared {
    let ctx = rt.pipeline_ctx();
    let Prepared {
        pending,
        prepare_start,
        prepare_end,
    } = staged;
    Prepared {
        pending: claim_pending(pending, &ctx).await,
        prepare_start,
        prepare_end,
    }
}

async fn claim_pending<S: SearchSink + 'static>(
    pending: Pending,
    ctx: &PipelineCtx<'_, S>,
) -> Pending {
    match &pending.op {
        PendingOp::Upsert(pieces) => {
            let implicit_source = match pieces.parsed {
                Record::Declaration(_) => true,
                Record::GitRefs(_) | Record::Profile(_) => pieces
                    .source
                    .rkey()
                    .is_some_and(|rkey| rkey.as_ref() == "self"),
                _ => false,
            };
            // edge cursors break timestamp ties by source id in arrival order
            if !implicit_source || !pieces.edges.is_empty() {
                ctx.store.intern_source(&pieces.source);
            }
            evict_from_buffer(ctx.buffer, &pieces.source).await;
            // visibility is the ClaimIndex's call now, the resolver only serves legacy at-uri lookups
            if let Record::Repo(repo) = &pieces.parsed {
                claim_repo(&pieces.source, repo, ctx).await;
            }
        }
        PendingOp::Rejected { source, .. } => evict_from_buffer(ctx.buffer, source).await,
        PendingOp::Delete { source, nsid, .. } => {
            evict_from_buffer(ctx.buffer, source).await;
            forget_manifest_resolution(ctx.resolver, source, nsid).await;
        }
        PendingOp::Noop
        | PendingOp::Identity(_)
        | PendingOp::Account(_)
        | PendingOp::Parked { .. } => {}
    }
    pending
}

async fn claim_repo<S: SearchSink + 'static>(
    source: &AtUri<DefaultStr>,
    repo: &Manifest<DefaultStr>,
    ctx: &PipelineCtx<'_, S>,
) {
    let Some(repo_did) = owner_did_from_aturi(source) else {
        return;
    };
    let Ok(slug) = Rkey::new_owned(repo.declaration.name.0.to_lowercase()) else {
        return;
    };
    let ident = RepoIdent::new(repo.declaration.owner.clone(), slug);
    if let Some(shadow) = ctx.shadow {
        shadow.note_observed(&ident.owner, &ident.rkey).await;
    }
    ctx.resolver
        .observe(
            ident.owner.clone(),
            ident.rkey.clone(),
            Some(repo_did),
            None,
            &repo.created_at,
        )
        .await;
    if let Some(buffer) = ctx.buffer.filter(|buffer| !buffer.is_sealed()) {
        let _drain = buffer.drain_lock.lock().await;
        finalize_drained(ctx, buffer.take_observed(&ident.owner, &ident.rkey).await).await;
    }
}

async fn resolve_stage<S: SearchSink + 'static>(
    staged: Prepared,
    rt: IngestRuntime<S>,
    replay_head: Option<HydrantCursor>,
) -> Resolved {
    let resolve_start = rt.clock.now_instant();
    let ctx = rt.pipeline_ctx();
    let pending = resolve_pending(staged.pending, &ctx, replay_head).await;
    let resolve_end = rt.clock.now_instant();
    Resolved {
        pending,
        prepare_start: staged.prepare_start,
        prepare_end: staged.prepare_end,
        resolve_start,
        resolve_end,
    }
}

async fn commit_stage<S: SearchSink + 'static>(
    staged: Resolved,
    rt: IngestRuntime<S>,
    parallelism: usize,
    replay_head: Option<HydrantCursor>,
) {
    let nsid = pending_nsid(&staged.pending.op).cloned();
    let edge_count = pending_edge_count(&staged.pending.op);
    let regime = staged.pending.regime;
    let cursor = staged.pending.cursor.raw();
    let Resolved {
        pending,
        prepare_start,
        prepare_end,
        resolve_start,
        resolve_end,
    } = staged;
    let commit_start = rt.clock.now_instant();
    // runs before commit so deletes can read the cached record before it drops, and only for fresh
    // frames so replays dont resend analytics
    let analytics = rt
        .analytics
        .as_ref()
        .filter(|_| pending.is_fresh(rt.coverage.snapshot(), replay_head));
    let mut repo_event_version = None;
    if let Some(analytics) = analytics {
        match &pending.op {
            PendingOp::Upsert(pieces) => {
                let cid = pieces.cid();
                analytics.observe_upsert(
                    &pieces.source,
                    &pieces.parsed,
                    cid.as_ref(),
                    &pieces.rev,
                    &*rt.records,
                );
                let version = cid.as_ref().map_or(pieces.source.as_ref(), |c| c.as_ref());
                repo_event_version = Some((version.to_owned(), pieces.rev.clone()));
            }
            PendingOp::Delete { source, nsid, rev } => {
                analytics.observe_delete(source, nsid, rev, &*rt.records);
            }
            _ => {}
        }
    }
    let deleted = match &pending.op {
        PendingOp::Account(Some(account)) if account.deleted() => Some(account.did.clone()),
        _ => None,
    };
    let (settled, transitions) = commit_pending(pending, &rt.pipeline_ctx()).await;
    if let Some(on_claimed) = &rt.on_repo_claimed {
        for transition in &transitions {
            on_claimed(&transition.repo);
        }
    }
    if let Some((on_deleted, did)) = rt.on_account_deleted.as_ref().zip(deleted) {
        on_deleted(&did);
    }
    if let Some((analytics, (version, rev))) = analytics.zip(repo_event_version) {
        for transition in &transitions {
            analytics.observe_repo(transition, &version, &rev);
        }
    }
    let commit_end = rt.clock.now_instant();
    if let Some(settled) = &settled {
        metrics::settled(settled);
    }
    if let Some((watch, settled)) = rt.settlements.as_deref().zip(settled) {
        watch.settle(settled);
    }
    if let Some(head) = replay_head {
        promote_at_head(&rt, head);
    }
    tracing::trace!(
        target: "bobbin_ingest::stage",
        cursor,
        regime = regime.as_str(),
        nsid = %nsid.as_ref().map(Nsid::as_str).unwrap_or(""),
        edge_count,
        prepare_us = prepare_end.duration_since(prepare_start).as_micros() as u64,
        queue_resolve_wait_us = resolve_start.duration_since(prepare_end).as_micros() as u64,
        resolve_us = resolve_end.duration_since(resolve_start).as_micros() as u64,
        queue_commit_wait_us = commit_start.duration_since(resolve_end).as_micros() as u64,
        commit_us = commit_end.duration_since(commit_start).as_micros() as u64,
        total_us = commit_end.duration_since(prepare_start).as_micros() as u64,
        parallelism,
        "pipeline stage timings",
    );
}

async fn prepare_frame<S: SearchSink + 'static>(
    frame: HydrantFrame,
    ctx: &PipelineCtx<'_, S>,
    now: UnixMicros,
) -> Pending {
    let cursor = HydrantCursor::new(frame.id);
    let signal = promotion_signal(frame.record.as_ref(), now);
    let regime = match frame.record.as_ref() {
        Some(r) if r.live => Regime::Live,
        Some(_) => Regime::Replay,
        None => Regime::NonRecord,
    };
    let op = match frame.kind {
        FrameKind::Record => prepare_record(frame.record, ctx).await,
        FrameKind::Identity => PendingOp::Identity(frame.identity),
        FrameKind::Account => PendingOp::Account(frame.account),
        FrameKind::Other => {
            debug!(id = frame.id, "ignoring unknown hydrant frame kind");
            PendingOp::Noop
        }
    };
    Pending {
        cursor,
        signal,
        regime,
        op,
    }
}

// someone followed, vouched for or made a collaborator may never write a
// record, so this is the only place bobbin meets them
const PERSON_EDGES: [&str; 3] = [
    "org.tangled.graph.follow",
    "org.tangled.graph.vouch",
    "org.tangled.graph.collaborator.by",
];

async fn prepare_record<S: SearchSink + 'static>(
    record: Option<RecordFrame>,
    ctx: &PipelineCtx<'_, S>,
) -> PendingOp {
    let Some(record) = record else {
        debug!("record-typed frame missing payload, skipping");
        metrics::frame_dropped(FrameDrop::MissingPayload);
        return PendingOp::Noop;
    };
    if !record.collection.as_ref().starts_with(TANGLED_PREFIX)
        && !record.collection.as_ref().starts_with(ORG_TANGLED_PREFIX)
    {
        return PendingOp::Noop;
    }
    // hydrant only announces an identity when it changes, so nothing tells us
    // the handle of an author we first meet through a replayed record
    ctx.identity.warm(&record.did);
    let nsid = record.collection.clone();
    let source = match build_source_uri(&record) {
        Ok(s) => s,
        Err(e) => {
            warn!(?e, "invalid frame source, dropping record");
            metrics::frame_dropped(FrameDrop::InvalidSource);
            return PendingOp::Noop;
        }
    };
    match record.action {
        RecordAction::Create | RecordAction::Update => {
            let validation = ctx.validation;
            let op = tokio::spawn(async move { decode_upsert(record, source, validation) })
                .await
                .unwrap_or_else(|join| std::panic::resume_unwind(join.into_panic()));
            if let PendingOp::Upsert(pieces) = &op {
                for edge in &pieces.edges {
                    if let SubjectRef::Did(did) = &edge.subject
                        && PERSON_EDGES.contains(&edge.kind.as_ref())
                    {
                        ctx.identity.warm(did);
                    }
                }
            }
            op
        }
        RecordAction::Delete => PendingOp::Delete {
            source,
            nsid,
            rev: record.rev,
        },
        RecordAction::Other => {
            debug!(collection = %nsid, "ignoring unknown record action");
            metrics::frame_dropped(FrameDrop::UnknownAction);
            PendingOp::Noop
        }
    }
}

fn decode_upsert(
    mut record: RecordFrame,
    source: AtUri<DefaultStr>,
    validation: Validation,
) -> PendingOp {
    let cid = record.cid;
    let Some(raw) = record.record.take() else {
        debug!(collection = %record.collection, "create/update missing record body, clearing cache");
        return rejected(source, cid, Rejection::MissingBody, None);
    };
    if is_tombstone(raw.get().as_bytes()) {
        return PendingOp::Delete {
            source,
            nsid: record.collection,
            rev: record.rev,
        };
    }
    let raw_bytes = raw.get().as_bytes();
    let patched =
        synthesize_created_at_with(raw_bytes, || fallback_rfc3339(&record.rkey, &record.rev));
    let parsed = match decode_record(&record.collection, patched.as_deref().unwrap_or(raw_bytes)) {
        Ok(parsed) => parsed,
        Err(ExtractError::UnknownCollection(name)) => {
            debug!(collection = %name, "unknown sh.tangled.* collection, clearing cache");
            return rejected(
                source,
                cid,
                Rejection::UnknownCollection,
                Some(name.as_str()),
            );
        }
        Err(e) => {
            warn!(?e, collection = %record.collection, "record decode failed, clearing cache");
            return rejected(source, cid, Rejection::Undecodable, Some(&e.to_string()));
        }
    };
    if validation != Validation::Off
        && let Err(e) = parsed.validate()
    {
        if validation == Validation::Enforce {
            debug!(%e, collection = %record.collection, "record past the lexicon's limits, clearing cache");
            return rejected(source, cid, Rejection::Invalid, Some(&e.to_string()));
        }
        warn!(%e, uri = %source, "record past the lexicon's limits, indexing it anyway");
    }
    let edges = match parsed.extract_edges(&source) {
        Ok(es) => es,
        Err(e) => {
            warn!(?e, "edge extraction failed, clearing cache");
            return rejected(source, cid, Rejection::Undecodable, Some(&e.to_string()));
        }
    };
    let body = cid.map(|cid| {
        let bytes = match patched {
            Some(patched) => Bytes::from(patched),
            None => Bytes::from(Box::<str>::from(raw).into_boxed_bytes()),
        };
        PackedBody::pack(cid, bytes)
    });
    PendingOp::Upsert(Box::new(UpsertPieces {
        source,
        nsid: record.collection,
        parsed,
        body,
        rev: record.rev,
        edges,
        first_version: record.action == RecordAction::Create && record.live,
    }))
}

fn rejected(
    source: AtUri<DefaultStr>,
    cid: Option<Cid<DefaultStr>>,
    reason: Rejection,
    detail: Option<&str>,
) -> PendingOp {
    PendingOp::Rejected {
        source,
        cid,
        outcome: RecordOutcome::rejected(reason, detail),
    }
}

fn fallback_rfc3339(rkey: &Rkey<DefaultStr>, rev: &Tid) -> Option<String> {
    let tid = Tid::new(rkey.as_ref()).ok().unwrap_or_else(|| rev.clone());
    Some(tid_time(&tid)?.to_rfc3339_opts(chrono::SecondsFormat::Micros, true))
}

fn tid_time(tid: &Tid) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::from_timestamp_micros(i64::try_from(tid.timestamp()).ok()?)
}

async fn evict_from_buffer(buffer: Option<&WarmingBuffer>, source: &AtUri<DefaultStr>) {
    if let Some(buffer) = buffer
        && !buffer.is_sealed()
    {
        buffer.evict_source(source).await;
    }
}

async fn resolve_pending<S: SearchSink + 'static>(
    pending: Pending,
    ctx: &PipelineCtx<'_, S>,
    replay_head: Option<HydrantCursor>,
) -> Pending {
    let fresh = pending.is_fresh(ctx.coverage.snapshot(), replay_head);
    let op = match pending.op {
        PendingOp::Upsert(pieces) if !pieces.edges.is_empty() => {
            resolve_upsert(ctx, fresh, pieces).await
        }
        other => other,
    };
    Pending { op, ..pending }
}

struct UpsertPieces {
    source: AtUri<DefaultStr>,
    nsid: Nsid<DefaultStr>,
    parsed: Record,
    body: Option<PackedBody>,
    rev: Tid,
    edges: Vec<Edge>,
    first_version: bool,
}

impl UpsertPieces {
    fn cid(&self) -> Option<Cid<DefaultStr>> {
        self.body.as_ref().map(PackedBody::cid)
    }
}

async fn resolve_upsert<S: SearchSink + 'static>(
    ctx: &PipelineCtx<'_, S>,
    fresh: bool,
    mut pieces: Box<UpsertPieces>,
) -> PendingOp {
    if let Some(buffer) = ctx.buffer
        && !ctx.coverage.snapshot().is_ready()
        && !buffer.is_sealed()
    {
        let deps = collect_unresolved_deps(&pieces.edges, ctx.resolver).await;
        if !deps.is_empty() {
            let nsid = pieces.nsid.clone();
            let shadow_deps = ctx.shadow.map(|shadow| (shadow, deps.clone()));
            match buffer.try_park(ParkedUpsert { fresh, pieces }, deps).await {
                Ok(()) => {
                    if let Some((shadow, noted)) = shadow_deps {
                        futures::future::join_all(
                            noted
                                .into_iter()
                                .map(|dep| shadow.note_unresolved(dep.owner, dep.rkey)),
                        )
                        .await;
                    }
                    return PendingOp::Parked { nsid };
                }
                Err(returned) => pieces = returned.pieces,
            }
        }
    }
    pieces.edges = normalize_subjects(pieces.edges, ctx.resolver, ctx.coverage, ctx.shadow).await;
    PendingOp::Upsert(pieces)
}

async fn collect_unresolved_deps(edges: &[Edge], resolver: &RepoIdResolver) -> Vec<RepoIdent> {
    let mut deps = Vec::new();
    for edge in edges {
        let Some((owner, rkey)) = edge.subject.as_uri().and_then(parse_repo_subject_uri) else {
            continue;
        };
        if resolver.cached_resolution(&owner, &rkey).await.is_none() {
            let dep = RepoIdent::new(owner, rkey);
            if !deps.contains(&dep) {
                deps.push(dep);
            }
        }
    }
    deps
}

async fn finalize_drained<S: SearchSink + 'static>(
    ctx: &PipelineCtx<'_, S>,
    drained: Vec<ParkedUpsert>,
) {
    for ParkedUpsert { fresh, mut pieces } in drained {
        if fresh && let Some(analytics) = ctx.analytics {
            analytics.observe_upsert(
                &pieces.source,
                &pieces.parsed,
                pieces.cid().as_ref(),
                &pieces.rev,
                ctx.records,
            );
        }
        pieces.edges = normalize_subjects(pieces.edges, ctx.resolver, ctx.coverage, None).await;
        let (settled, _) = commit_upsert(ctx, *pieces).await;
        metrics::settled(&settled);
        if let Some(watch) = ctx.settlements {
            watch.settle(settled);
        }
    }
}

// hydrant already decoded these cids from car bytes, so garbage here means a bug upstream
fn settle_cid(cid: Option<&Cid<DefaultStr>>) -> Option<ParsedCid> {
    cid.and_then(|c| {
        c.to_ipld()
            .map(ParsedCid::from)
            .inspect_err(|e| warn!(?e, "unparseable frame cid, settling without it"))
            .ok()
    })
}

async fn commit_pending<S: SearchSink + 'static>(
    pending: Pending,
    ctx: &PipelineCtx<'_, S>,
) -> (Option<Settlement>, Vec<RepoTransition>) {
    let mut transitions = Vec::new();
    let (coverage, records) = (ctx.coverage, ctx.records);
    let identity = ctx.identity;
    let Pending {
        cursor,
        signal,
        regime: _,
        op,
    } = pending;
    // the settlement goes out only after its op is applied, so a writer asking
    // about this record sees the same thing a reader would
    let settled = match op {
        PendingOp::Noop | PendingOp::Parked { .. } => None,
        PendingOp::Identity(observed) => {
            if let Some(observed) = observed {
                match observed.handle {
                    Some(handle) => identity.observe(observed.did, handle),
                    None => identity.refresh(&observed.did),
                }
            }
            None
        }
        PendingOp::Account(account) => {
            match account {
                Some(account) if account.active => identity.reactivate(&account.did),
                Some(account) => {
                    // hydrant keeps the records on temporary deactivation and may not send them again
                    if account.deleted() {
                        delete_repo(ctx, &account.did).await;
                    }
                    identity.deactivate(account.did);
                }
                None => {}
            }
            None
        }
        PendingOp::Rejected {
            source,
            cid,
            outcome,
        } => {
            records.remove(&source);
            if let Some(avatars) = ctx.avatars
                && source
                    .collection()
                    .is_some_and(|collection| collection.as_ref() == ProfileRecord::NSID)
            {
                observe_profile(avatars, &source, None);
            }
            Some(Settlement {
                source,
                cid: settle_cid(cid.as_ref()),
                outcome,
            })
        }
        PendingOp::Upsert(pieces) => {
            let (settled, changed) = commit_upsert(ctx, *pieces).await;
            transitions = changed;
            Some(settled)
        }
        PendingOp::Delete { source, nsid, .. } => {
            delete_record(ctx, &source, &nsid).await;
            Some(Settlement {
                source,
                cid: None,
                outcome: RecordOutcome::Deleted,
            })
        }
    };
    let keep_warming = signal.caught_up() && !coverage.snapshot().is_ready() && ctx.still_waiting();
    coverage.update(|c| {
        let advanced = c.advance(cursor);
        if keep_warming {
            advanced
        } else {
            advanced.maybe_promote(signal)
        }
    });
    (settled, transitions)
}

async fn forget_manifest_resolution(
    resolver: &RepoIdResolver,
    source: &AtUri<DefaultStr>,
    nsid: &Nsid<DefaultStr>,
) {
    if nsid.as_ref() == "org.tangled.repo.manifest"
        && let Some(repo_did) = owner_did_from_aturi(source)
        && let Some(ident) = resolver.lookup_by_repo_did(&repo_did).await
    {
        resolver.forget(&ident.owner, &ident.rkey).await;
    }
}

async fn delete_repo<S: SearchSink + 'static>(ctx: &PipelineCtx<'_, S>, did: &Did<DefaultStr>) {
    if let Some(buffer) = ctx.buffer {
        let _drain = buffer.drain_lock.lock().await;
        buffer.evict_repo(did).await;
    }
    let mut sources = ctx.store.sources_by_did(did);
    sources.extend(ctx.claims.declarations_by_owner(did));
    // canonical profiles and refs can be indexed without interning a source id
    for nsid in [ProfileRecord::NSID, RefsRecord::NSID] {
        let source = AtUri::from_parts_owned(did.as_str(), nsid, "self")
            .expect("validated did and static record path");
        if ctx.store.lookup_source(&source).is_none() {
            sources.push(source);
        }
    }
    for source in sources {
        if let Some(nsid) = source.collection().map(IntoStatic::into_static) {
            forget_manifest_resolution(ctx.resolver, &source, &nsid).await;
            delete_record(ctx, &source, &nsid).await;
        }
    }
    // xrpc can cache records that ingest never sees
    ctx.records.remove_repo(did);
}

async fn delete_record<S: SearchSink + 'static>(
    ctx: &PipelineCtx<'_, S>,
    source: &AtUri<DefaultStr>,
    nsid: &Nsid<DefaultStr>,
) {
    if let Some(heads) = ctx.heads
        && nsid.as_str() == RefsRecord::NSID
    {
        observe_head(heads, source, None);
    }
    if let Some(avatars) = ctx.avatars
        && nsid.as_str() == ProfileRecord::NSID
    {
        observe_profile(avatars, source, None);
    }
    delete_record_indexes(ctx.store, ctx.claims, source, nsid);
    ctx.records.remove(source);
    match ctx.authorship {
        Some(authorship) => authorship.remove(ctx.search, source).await,
        None => ctx.search.remove(source).await,
    }
}

async fn commit_upsert<S: SearchSink + 'static>(
    ctx: &PipelineCtx<'_, S>,
    pieces: UpsertPieces,
) -> (Settlement, Vec<RepoTransition>) {
    let cid = settle_cid(pieces.cid().as_ref());
    let UpsertPieces {
        source,
        parsed,
        body,
        edges,
        first_version,
        ..
    } = pieces;
    match body {
        Some(body) => ctx.records.put_packed(source.clone(), body),
        None => ctx.records.remove(&source),
    }
    let origin_edge = ticket_edge(&edges).cloned();
    let transitions = upsert_record_indexes(ctx.store, ctx.claims, &source, edges, &parsed);
    if let (Some(heads), Record::GitRefs(refs)) = (ctx.heads, &parsed) {
        observe_head(heads, &source, Some(refs));
    }
    if let (Some(avatars), Record::Profile(profile)) = (ctx.avatars, &parsed) {
        observe_profile(avatars, &source, Some(profile));
    }
    index_upsert(ctx, &source, parsed, first_version, origin_edge).await;
    (
        Settlement {
            source,
            cid,
            outcome: RecordOutcome::Indexed,
        },
        transitions,
    )
}

fn observe_head(heads: &RepoHeads, source: &AtUri<DefaultStr>, refs: Option<&Refs<DefaultStr>>) {
    let Some(repo) = owner_did_from_aturi(source) else {
        return;
    };
    if source.rkey().is_none_or(|rkey| rkey.as_ref() != "self") {
        return;
    }
    let head = refs.and_then(|refs| default_branch_head(refs.default_branch.as_str(), &refs.refs));
    heads.observe(repo, head);
}

fn observe_profile(
    avatars: &AvatarIndex,
    source: &AtUri<DefaultStr>,
    profile: Option<&Profile<DefaultStr>>,
) {
    let Some(did) = owner_did_from_aturi(source) else {
        return;
    };
    if source.rkey().is_none_or(|rkey| rkey.as_ref() != "self") {
        return;
    }
    let avatar = profile
        .and_then(|profile| profile.avatar.as_ref())
        .and_then(|avatar| avatar.blob().cid().to_ipld().ok())
        .and_then(|cid| AvatarCid::from_ipld(&cid));
    match avatar {
        Some(cid) => avatars.apply(&did, cid),
        None => {
            avatars.remove(&did);
        }
    }
}

async fn index_upsert<S: SearchSink + 'static>(
    ctx: &PipelineCtx<'_, S>,
    source: &AtUri<DefaultStr>,
    parsed: Record,
    first_version: bool,
    origin_edge: Option<Edge>,
) {
    let editor = match &parsed {
        Record::Ticket(ticket) => Some(ticket_editor(ticket)),
        _ => None,
    };
    let Some(searchable) = SearchableRecord::try_from_record(parsed) else {
        return;
    };
    let Some(searchable) = searchable.normalize(ctx.resolver).await else {
        return;
    };
    let doc = searchable.to_search_doc(source);
    match (ctx.authorship, editor) {
        (Some(authorship), Some(editor)) => {
            authorship
                .index(ctx.search, source, doc, editor, first_version, origin_edge)
                .await;
        }
        _ => ctx.search.upsert(doc).await,
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
async fn handle_frame<S: SearchSink + 'static>(
    frame: HydrantFrame,
    store: &EdgeStore,
    claims: &ClaimIndex,
    coverage: &CoverageWatch,
    search: &S,
    records: &dyn RecordStore,
    resolver: &RepoIdResolver,
    clock: &dyn Clock,
    now: UnixMicros,
) {
    let _ = clock;
    let identity = IdentityResolver::detached(bobbin_runtime::RuntimeHasher::default());
    let ctx = PipelineCtx {
        resolver,
        identity: &identity,
        store,
        claims,
        coverage,
        records,
        search,
        shadow: None,
        buffer: None,
        settlements: None,
        analytics: None,
        authorship: None,
        identity_wait: None,
        heads: None,
        avatars: None,
        validation: Validation::default(),
    };
    let pending = claim_pending(prepare_frame(frame, &ctx, now).await, &ctx).await;
    let pending = resolve_pending(pending, &ctx, None).await;
    commit_pending(pending, &ctx).await;
}

fn promotion_signal(record: Option<&RecordFrame>, now: UnixMicros) -> PromotionSignal {
    PromotionSignal {
        rev_micros: record.map(|r| r.rev.timestamp()),
        now_micros: now.raw(),
        skew_micros: READY_SKEW.as_micros() as u64,
    }
}

async fn normalize_subjects(
    edges: Vec<Edge>,
    resolver: &RepoIdResolver,
    coverage: &CoverageWatch,
    shadow: Option<&WarmingShadowBuffer>,
) -> Vec<Edge> {
    let warming = shadow.is_some() && !coverage.snapshot().is_ready();
    futures::stream::iter(edges)
        .filter_map(|edge| async move {
            let Some(uri) = edge.subject.as_uri() else {
                return Some(edge);
            };
            let Some((owner, rkey)) = parse_repo_subject_uri(uri) else {
                return Some(edge);
            };
            if warming
                && let Some(shadow) = shadow
                && resolver.cached_resolution(&owner, &rkey).await.is_none()
            {
                shadow
                    .note_unresolved(owner.clone(), rkey.clone())
                    .await;
            }
            match resolver.resolve(&owner, &rkey).await {
                Resolution::Mapped(repo_did) => Some(Edge {
                    subject: SubjectRef::Did(repo_did),
                    ..edge
                }),
                Resolution::NoRepoDid => {
                    warn!(
                        target: "bobbin_ingest::normalize",
                        kind = %edge.kind,
                        owner = owner.as_ref(),
                        rkey = rkey.as_ref(),
                        source = edge.source.as_ref(),
                        "dropping edge: target repo has no repoDid, no canonical DID subject available",
                    );
                    metrics::edge_dropped(EdgeDrop::NoRepoDid);
                    None
                }
                Resolution::Unresolvable => {
                    warn!(
                        target: "bobbin_ingest::normalize",
                        kind = %edge.kind,
                        owner = owner.as_ref(),
                        rkey = rkey.as_ref(),
                        source = edge.source.as_ref(),
                        "dropping edge: repo unresolvable, rkey-form subject will not match bare-DID queries",
                    );
                    metrics::edge_dropped(EdgeDrop::RepoUnresolvable);
                    None
                }
            }
        })
        .collect()
        .await
}

fn parse_repo_subject_uri(uri: &AtUri<DefaultStr>) -> Option<(Did<DefaultStr>, Rkey<DefaultStr>)> {
    let collection = uri.collection()?;
    if collection.as_ref() != "sh.tangled.repo" {
        return None;
    }
    let AtIdentifier::Did(authority) = uri.authority() else {
        return None;
    };
    let rkey = uri.rkey()?;
    let owner = Did::new_owned(authority.as_ref()).ok()?;
    let rkey = Rkey::new_owned(rkey.as_ref()).ok()?;
    Some((owner, rkey))
}

fn build_source_uri(r: &RecordFrame) -> Result<AtUri<DefaultStr>, IngestError> {
    Ok(AtUri::from_parts_owned(
        r.did.as_ref(),
        r.collection.as_ref(),
        r.rkey.as_ref(),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_edge_index::{Coverage, TicketStateKind};
    use bobbin_knot_proxy::TicketAuthors;
    use bobbin_record_lru::{CacheCapacity, LruRecordStore, NoopRecordStore, RecordStore};
    use bobbin_runtime::{OsEntropy, RuntimeHasher, SystemClock, WsConnectFuture, WsTransport};
    use bobbin_slingshot_client::SlingshotClient;
    use bobbin_testkit::{at, rkey};
    use bobbin_types::record::RecordBody;
    use bobbin_types::search::NoopSearchSink;
    use jacquard_common::types::datetime::Datetime;
    use jacquard_common::types::handle::Handle;
    use jacquard_common::types::nsid::Nsid;
    use jacquard_common::types::tid::Tid;
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const VALID_CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";

    struct ScriptedWs(std::sync::Mutex<Option<WsConn>>);

    impl ScriptedWs {
        fn undialed() -> Arc<dyn WsTransport> {
            Arc::new(Self(std::sync::Mutex::new(None)))
        }

        fn dialing(conn: WsConn) -> Arc<dyn WsTransport> {
            Arc::new(Self(std::sync::Mutex::new(Some(conn))))
        }
    }

    impl WsTransport for ScriptedWs {
        fn connect(&self, url: Url) -> WsConnectFuture {
            let conn = self.0.lock().expect("scripted ws lock").take();
            Box::pin(async move {
                conn.ok_or_else(|| {
                    NetworkError::Connect(format!("no scripted stream left for {url}"))
                })
            })
        }
    }

    enum Backlog {
        Drained,
        Delivering(u64),
    }

    struct PongingSink {
        ws: tokio::sync::mpsc::Sender<Result<WsMessage, NetworkError>>,
        backlog: Backlog,
    }

    impl bobbin_runtime::WsSink for PongingSink {
        fn send<'a>(&'a mut self, msg: WsMessage) -> bobbin_runtime::WsSendFuture<'a> {
            Box::pin(async move {
                let WsMessage::Ping(payload) = msg else {
                    return Ok(());
                };
                let next = match &mut self.backlog {
                    Backlog::Drained => None,
                    Backlog::Delivering(id) => {
                        *id += 1;
                        Some(*id)
                    }
                };
                let closed = || NetworkError::Connect("scripted stream closed".to_owned());
                if let Some(id) = next {
                    self.ws.send(other_frame(id)).await.map_err(|_| closed())?;
                }
                self.ws
                    .send(Ok(WsMessage::Pong(payload)))
                    .await
                    .map_err(|_| closed())
            })
        }
    }

    fn did_subj(s: &str) -> SubjectRef {
        SubjectRef::Did(Did::new_owned(s).unwrap())
    }

    #[allow(clippy::type_complexity)]
    fn fresh() -> (
        Arc<EdgeStore>,
        Arc<ClaimIndex>,
        Arc<CoverageWatch>,
        Arc<RepoIdResolver>,
    ) {
        (
            Arc::new(EdgeStore::new(RuntimeHasher::default())),
            Arc::new(ClaimIndex::new()),
            Arc::new(CoverageWatch::new()),
            Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
        )
    }

    fn now() -> UnixMicros {
        SystemClock::new().now_unix_micros()
    }

    fn sys_clock() -> SystemClock {
        SystemClock::new()
    }

    fn detached_identity() -> IdentityResolver {
        IdentityResolver::detached(RuntimeHasher::default())
    }

    async fn drain_identity_warming(identity: &Arc<IdentityResolver>) {
        let settled_before = identity.stats().warm_resolved + identity.stats().warm_failed;
        let cancel = CancellationToken::new();
        let warmer = tokio::spawn(identity.clone().run_warming(cancel.clone()));
        tokio::time::timeout(Duration::from_secs(5), async {
            while identity.stats().warm_resolved + identity.stats().warm_failed == settled_before {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("identity warmer never settled");
        cancel.cancel();
        warmer.await.unwrap();
    }

    fn parse_frame(value: serde_json::Value) -> HydrantFrame {
        let text = serde_json::to_string(&value).expect("serialize fixture");
        serde_json::from_str(&text).expect("deserialize fixture")
    }

    fn fresh_tid() -> Tid {
        Tid::now_0()
    }

    #[tokio::test]
    async fn ignores_non_tangled_collections() {
        let (store, claims, cov, resolver) = fresh();
        let frame: HydrantFrame = parse_frame(json!({
            "id": 1,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:nel",
                "rev": fresh_tid().as_str(),
                "collection": "app.bsky.feed.post",
                "rkey": "abcabcabcabcz",
                "action": "create",
                "record": {"$type": "app.bsky.feed.post", "text": "hi"}
            }
        }));
        handle_frame(
            frame,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert_eq!(store.key_count(), 0);
        assert_eq!(cov.snapshot().events_processed(), 1);
    }

    #[tokio::test]
    async fn create_then_delete_round_trips_a_star() {
        let (store, claims, cov, resolver) = fresh();
        let create: HydrantFrame = parse_frame(json!({
            "id": 10,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:olaren",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": "abcabcabcabcz",
                "action": "create",
                "record": {
                    "$type": "org.tangled.feed.star",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                }
            }
        }));
        handle_frame(
            create,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        let key = bobbin_types::ids::EdgeKey::new(
            Nsid::new_static("org.tangled.feed.star").unwrap(),
            did_subj("did:plc:abalone"),
        );
        assert_eq!(store.count(&key), 1);

        let delete: HydrantFrame = parse_frame(json!({
            "id": 11,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:olaren",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": "abcabcabcabcz",
                "action": "delete",
                "record": null
            }
        }));
        handle_frame(
            delete,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert_eq!(store.count(&key), 0);
    }

    #[tokio::test]
    async fn a_tombstoned_reaction_is_deleted() {
        let (store, claims, cov, resolver) = fresh();
        let feed = async |frame: HydrantFrame| {
            handle_frame(
                frame,
                &store,
                &claims,
                &cov,
                &NoopSearchSink,
                &NoopRecordStore,
                &resolver,
                &sys_clock(),
                now(),
            )
            .await
        };
        const TICKET: &str = "at://did:plc:nel/org.tangled.track.ticket/abcabcabcabcy";
        feed(star_frame(
            "org.tangled.feed.reaction",
            "create",
            json!({
                "$type": "org.tangled.feed.reaction",
                "subject": {"uri": TICKET, "cid": VALID_CID},
                "reaction": "👍",
                "createdAt": "2026-05-01T00:00:00Z",
            }),
        ))
        .await;
        let key = bobbin_types::ids::EdgeKey::new(
            Nsid::new_static("org.tangled.feed.reaction").unwrap(),
            SubjectRef::Uri(AtUri::new_static(TICKET).unwrap()),
        );
        assert_eq!(store.count(&key), 1);

        feed(star_frame(
            "org.tangled.feed.reaction",
            "update",
            json!({"$type": "org.tangled.cob.tombstone", "editor": "did:plc:nel"}),
        ))
        .await;
        assert_eq!(store.count(&key), 0);
    }

    #[tokio::test]
    async fn update_replaces_prior_edges() {
        let (store, claims, cov, resolver) = fresh();
        let mk = |subject_did: &Did<DefaultStr>, id: u64| -> HydrantFrame {
            parse_frame(json!({
                "id": id,
                "type": "record",
                "record": {
                    "live": false,
                    "did": "did:plc:olaren",
                    "rev": fresh_tid().as_str(),
                    "collection": "org.tangled.feed.star",
                    "rkey": "abcabcabcabcz",
                    "action": "update",
                    "record": {
                        "$type": "org.tangled.feed.star",
                        "createdAt": "2026-05-01T00:00:00Z",
                        "subject": {"$type": "org.tangled.feed.star#repo", "identity": subject_did.as_ref()}
                    }
                }
            }))
        };
        handle_frame(
            mk(&Did::new_owned("did:plc:abalone").unwrap(), 1),
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        handle_frame(
            mk(&Did::new_owned("did:plc:uni").unwrap(), 2),
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;

        let kind = Nsid::new_static("org.tangled.feed.star").unwrap();
        let old = bobbin_types::ids::EdgeKey::new(kind.clone(), did_subj("did:plc:abalone"));
        let new = bobbin_types::ids::EdgeKey::new(kind, did_subj("did:plc:uni"));
        assert_eq!(store.count(&old), 0);
        assert_eq!(store.count(&new), 1);
    }

    #[test]
    fn replayed_live_frames_are_not_fresh_until_the_tip() {
        let pending = |regime, cursor, rev_micros| Pending {
            cursor: HydrantCursor::new(cursor),
            signal: PromotionSignal {
                rev_micros: Some(rev_micros),
                now_micros: 1_000_000_000,
                skew_micros: 1_000_000,
            },
            regime,
            op: PendingOp::Noop,
        };
        let warming = Coverage::default();
        let ready = warming.force_ready();
        let head = Some(HydrantCursor::new(10));
        assert!(!pending(Regime::Live, 10, 999_999_999).is_fresh(ready, head));
        assert!(pending(Regime::Live, 11, 1).is_fresh(warming, head));
        assert!(!pending(Regime::Replay, 11, 999_999_999).is_fresh(ready, head));
        // without a head it falls back to coverage and the rev
        assert!(!pending(Regime::Live, 1, 1).is_fresh(warming, None));
        assert!(pending(Regime::Live, 1, 999_999_999).is_fresh(warming, None));
        assert!(pending(Regime::Live, 1, 1).is_fresh(ready, None));
    }

    #[tokio::test]
    async fn prepare_frame_tags_regime_from_live_flag() {
        let (store, claims, cov, resolver) = fresh();
        let search = NoopSearchSink;
        let records = NoopRecordStore;
        let identity = detached_identity();
        let ctx = PipelineCtx {
            resolver: &resolver,
            identity: &identity,
            store: &store,
            claims: &claims,
            coverage: &cov,
            records: &records,
            search: &search,
            shadow: None,
            buffer: None,
            settlements: None,
            analytics: None,
            authorship: None,
            identity_wait: None,
            heads: None,
            avatars: None,
            validation: Validation::default(),
        };
        let mk = |live: bool| -> HydrantFrame {
            parse_frame(json!({
                "id": 1,
                "type": "record",
                "record": {
                    "live": live,
                    "did": "did:plc:olaren",
                    "rev": fresh_tid().as_str(),
                    "collection": "org.tangled.feed.star",
                    "rkey": "abcabcabcabcz",
                    "action": "create",
                    "record": {
                        "$type": "org.tangled.feed.star",
                        "createdAt": "2026-05-01T00:00:00Z",
                        "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                    }
                }
            }))
        };
        let live_pending = prepare_frame(mk(true), &ctx, now()).await;
        assert_eq!(live_pending.regime, Regime::Live);
        let replay_pending = prepare_frame(mk(false), &ctx, now()).await;
        assert_eq!(replay_pending.regime, Regime::Replay);

        let identity: HydrantFrame = parse_frame(json!({
            "id": 9,
            "type": "identity",
        }));
        let id_pending = prepare_frame(identity, &ctx, now()).await;
        assert_eq!(id_pending.regime, Regime::NonRecord);
    }

    #[tokio::test]
    async fn create_with_cid_warms_record_lru() {
        let (store, claims, cov, resolver) = fresh();
        let lru = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        let frame: HydrantFrame = parse_frame(json!({
            "id": 1,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:olaren",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": "abcabcabcabcz",
                "action": "create",
                "cid": VALID_CID,
                "record": {
                    "$type": "org.tangled.feed.star",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                }
            }
        }));
        let source =
            AtUri::new_owned("at://did:plc:olaren/org.tangled.feed.star/abcabcabcabcz").unwrap();
        handle_frame(
            frame,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &lru,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        let cached = lru.get(&source).expect("hydrant cid must seed the lru");
        assert_eq!(cached.cid.as_ref(), VALID_CID);
        let parsed: serde_json::Value = serde_json::from_slice(&cached.value).unwrap();
        assert_eq!(parsed["subject"]["identity"], "did:plc:abalone");
    }

    #[tokio::test]
    async fn create_without_cid_clears_record_lru() {
        let (store, claims, cov, resolver) = fresh();
        let lru = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        let source =
            AtUri::new_owned("at://did:plc:olaren/org.tangled.feed.star/abcabcabcabcz").unwrap();
        let cid: Cid<DefaultStr> = VALID_CID.parse().unwrap();
        lru.put(
            source.clone(),
            Arc::new(RecordBody {
                uri: source.clone(),
                cid,
                value: bytes::Bytes::from_static(b"{\"stale\":true}"),
            }),
        );
        let frame: HydrantFrame = parse_frame(json!({
            "id": 1,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:olaren",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": "abcabcabcabcz",
                "action": "update",
                "record": {
                    "$type": "org.tangled.feed.star",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                }
            }
        }));
        handle_frame(
            frame,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &lru,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert!(
            lru.get(&source).is_none(),
            "missing cid means we cannot trust the body, so the lru must be cleared",
        );
    }

    #[tokio::test]
    async fn delete_evicts_record_lru() {
        let (store, claims, cov, resolver) = fresh();
        let lru = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        let source =
            AtUri::new_owned("at://did:plc:olaren/org.tangled.feed.star/abcabcabcabcz").unwrap();
        let cid: Cid<DefaultStr> = VALID_CID.parse().unwrap();
        lru.put(
            source.clone(),
            Arc::new(RecordBody {
                uri: source.clone(),
                cid,
                value: bytes::Bytes::from_static(b"{}"),
            }),
        );
        let frame: HydrantFrame = parse_frame(json!({
            "id": 1,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:olaren",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": "abcabcabcabcz",
                "action": "delete",
                "record": null
            }
        }));
        handle_frame(
            frame,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &lru,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert!(lru.get(&source).is_none());
    }

    #[tokio::test]
    async fn live_recent_event_promotes_coverage_to_ready() {
        let (store, claims, cov, resolver) = fresh();
        assert!(!cov.snapshot().is_ready());
        let frame: HydrantFrame = parse_frame(json!({
            "id": 99,
            "type": "record",
            "record": {
                "live": true,
                "did": "did:plc:olaren",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": "abcabcabcabcz",
                "action": "create",
                "record": {
                    "$type": "org.tangled.feed.star",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                }
            }
        }));
        handle_frame(
            frame,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert!(cov.snapshot().is_ready());
        assert_eq!(cov.snapshot().last_cursor(), HydrantCursor::new(99));
    }

    #[tokio::test]
    async fn live_but_stale_rev_does_not_promote() {
        let (store, claims, cov, resolver) = fresh();
        let stale_tid = Tid::from_time(1_000_000, 0);
        let frame: HydrantFrame = parse_frame(json!({
            "id": 7,
            "type": "record",
            "record": {
                "live": true,
                "did": "did:plc:olaren",
                "rev": stale_tid.as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": "abcabcabcabcz",
                "action": "create",
                "record": {
                    "$type": "org.tangled.feed.star",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                }
            }
        }));
        handle_frame(
            frame,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert!(!cov.snapshot().is_ready());
        assert!(matches!(cov.snapshot(), Coverage::Warming { .. }));
    }

    #[test]
    fn classify_consumer_too_slow_frame_returns_typed_variant() {
        let text = r#"{"type":"error","error":"ConsumerTooSlow","message":"stream socket send blocked for at least 30 seconds"}"#;
        match classify_text_frame(text) {
            Err(IngestError::ConsumerTooSlow { message }) => {
                assert!(
                    message.contains("30 seconds"),
                    "message field preserved verbatim, got: {message}"
                );
            }
            other => panic!("expected ConsumerTooSlow variant, got: {other:?}"),
        }
    }

    #[test]
    fn classify_unknown_hydrant_error_falls_back_to_generic_variant() {
        let text = r#"{"type":"error","error":"NewFutureCode","message":"some new failure mode"}"#;
        match classify_text_frame(text) {
            Err(IngestError::HydrantStream { code, message }) => {
                assert_eq!(code, "NewFutureCode");
                assert_eq!(message, "some new failure mode");
            }
            other => panic!("expected HydrantStream variant, got: {other:?}"),
        }
    }

    #[test]
    fn classify_error_frame_without_message_uses_empty_string() {
        let text = r#"{"type":"error","error":"ConsumerTooSlow"}"#;
        match classify_text_frame(text) {
            Err(IngestError::ConsumerTooSlow { message }) => assert!(message.is_empty()),
            other => panic!("expected ConsumerTooSlow with empty message, got: {other:?}"),
        }
    }

    #[test]
    fn classify_normal_record_frame_unchanged() {
        let text = r#"{"id":42,"type":"record"}"#;
        let frame = classify_text_frame(text).expect("normal record frame must parse");
        assert_eq!(frame.id, 42);
        assert_eq!(frame.kind, FrameKind::Record);
    }

    #[test]
    fn classify_hydrant_identity_and_account_frames() {
        for text in [
            r#"{"id":1,"type":"account","account":{"did":"did:web:guestbook.gaze.systems","active":true,"status":"desynchronized"}}"#,
            r#"{"id":2,"type":"identity","identity":{"did":"did:web:guestbook.gaze.systems","handle":"guestbook.gaze.systems"}}"#,
            r#"{"id":43,"type":"identity","identity":{"did":"did:plc:olaren"}}"#,
            r#"{"id":44,"type":"account","account":{"did":"did:plc:olaren","active":false}}"#,
        ] {
            let frame = classify_text_frame(text)
                .unwrap_or_else(|e| panic!("hydrant frame must parse: {text} -> {e:?}"));
            assert!(frame.identity.is_some() || frame.account.is_some());
        }
    }

    #[test]
    fn classify_garbage_object_returns_decode_error() {
        let text = r#"{"random":"object","without":"required fields"}"#;
        match classify_text_frame(text) {
            Err(IngestError::Decode(_)) => {}
            other => panic!("expected Decode error, got: {other:?}"),
        }
    }

    struct ScriptedWsStream {
        messages: std::collections::VecDeque<Result<WsMessage, NetworkError>>,
    }

    impl WsStream for ScriptedWsStream {
        fn next<'a>(&'a mut self) -> bobbin_runtime::WsMessageFuture<'a> {
            let msg = self.messages.pop_front();
            Box::pin(async move { msg })
        }
    }

    #[tokio::test]
    async fn reader_loop_surfaces_consumer_too_slow_from_error_frame() {
        let mut messages = std::collections::VecDeque::new();
        messages.push_back(Ok(WsMessage::Text(
            r#"{"type":"error","error":"ConsumerTooSlow","message":"stream delivery blocked"}"#
                .to_owned(),
        )));
        let stream: Box<dyn WsStream> = Box::new(ScriptedWsStream { messages });
        let (frame_tx, _frame_rx) = tokio::sync::mpsc::channel::<HydrantFrame>(FRAME_CHANNEL_DEPTH);
        let (control_tx, _control_rx) =
            tokio::sync::mpsc::channel::<WsEvent>(CONTROL_CHANNEL_DEPTH);
        let cancel = CancellationToken::new();

        let end = reader_loop(
            stream,
            frame_tx,
            control_tx,
            FrameCounter::default(),
            cancel,
        )
        .await;

        match end.error {
            Some(IngestError::ConsumerTooSlow { message }) => {
                assert_eq!(message, "stream delivery blocked");
            }
            other => panic!("expected ConsumerTooSlow SessionEnd error, got: {other:?}"),
        }
        assert_eq!(end.outcome, SessionOutcome::Empty);
    }

    #[tokio::test]
    async fn reader_loop_surfaces_unknown_hydrant_error_distinctly() {
        let mut messages = std::collections::VecDeque::new();
        messages.push_back(Ok(WsMessage::Text(
            r#"{"type":"error","error":"NewFutureCode","message":"new mode"}"#.to_owned(),
        )));
        let stream: Box<dyn WsStream> = Box::new(ScriptedWsStream { messages });
        let (frame_tx, _frame_rx) = tokio::sync::mpsc::channel::<HydrantFrame>(FRAME_CHANNEL_DEPTH);
        let (control_tx, _control_rx) =
            tokio::sync::mpsc::channel::<WsEvent>(CONTROL_CHANNEL_DEPTH);
        let cancel = CancellationToken::new();

        let end = reader_loop(
            stream,
            frame_tx,
            control_tx,
            FrameCounter::default(),
            cancel,
        )
        .await;

        match end.error {
            Some(IngestError::HydrantStream { code, message }) => {
                assert_eq!(code, "NewFutureCode");
                assert_eq!(message, "new mode");
            }
            other => panic!("expected HydrantStream SessionEnd error, got: {other:?}"),
        }
    }

    struct ChannelWsStream {
        rx: tokio::sync::mpsc::Receiver<Result<WsMessage, NetworkError>>,
    }

    impl WsStream for ChannelWsStream {
        fn next<'a>(&'a mut self) -> bobbin_runtime::WsMessageFuture<'a> {
            Box::pin(async move { self.rx.recv().await })
        }
    }

    fn star_frame_text(id: u64, rkey: &Rkey<DefaultStr>) -> String {
        json!({
            "id": id,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:olaren",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": rkey.as_ref(),
                "action": "create",
                "record": {
                    "$type": "org.tangled.feed.star",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                }
            }
        })
        .to_string()
    }

    #[tokio::test]
    async fn pong_forwards_promptly_when_frame_channel_is_full() {
        let (ws_tx, ws_rx) = tokio::sync::mpsc::channel::<Result<WsMessage, NetworkError>>(8);
        let stream: Box<dyn WsStream> = Box::new(ChannelWsStream { rx: ws_rx });
        let (frame_tx, frame_rx) = tokio::sync::mpsc::channel::<HydrantFrame>(1);
        let (control_tx, mut control_rx) =
            tokio::sync::mpsc::channel::<WsEvent>(CONTROL_CHANNEL_DEPTH);
        let cancel = CancellationToken::new();

        let prefill: HydrantFrame = parse_frame(json!({
            "id": 0,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:olaren",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": "prefilrkey001",
                "action": "create",
                "record": {
                    "$type": "org.tangled.feed.star",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                }
            }
        }));
        frame_tx
            .try_send(prefill)
            .expect("depth-1 frame channel must accept the prefill");

        let reader_handle = tokio::spawn(reader_loop(
            stream,
            frame_tx.clone(),
            control_tx.clone(),
            FrameCounter::default(),
            cancel.clone(),
        ));

        ws_tx
            .send(Ok(WsMessage::Text(star_frame_text(
                1,
                &rkey("starrkeyaa001"),
            ))))
            .await
            .unwrap();
        ws_tx.send(Ok(WsMessage::Pong(Bytes::new()))).await.unwrap();

        let pong_event = tokio::time::timeout(Duration::from_millis(500), control_rx.recv())
            .await
            .expect("pong must surface inside 500ms even when frame_tx is saturated. A reader blocked on a frame send would never poll the next ws message")
            .expect("control_tx was not closed");
        assert!(
            matches!(pong_event, WsEvent::IncomingPong),
            "first control event must be the pong, not a held text",
        );

        let too_slow =
            "{\"type\":\"error\",\"error\":\"ConsumerTooSlow\",\"message\":\"saturated\"}"
                .to_string();
        ws_tx.send(Ok(WsMessage::Text(too_slow))).await.unwrap();

        let end = tokio::time::timeout(Duration::from_secs(1), reader_handle)
            .await
            .expect("reader must exit promptly once ConsumerTooSlow is read")
            .expect("reader task must not panic");
        match end.error {
            Some(IngestError::ConsumerTooSlow { message }) => assert_eq!(message, "saturated"),
            other => panic!("expected ConsumerTooSlow disconnect, got: {other:?}"),
        }

        drop(frame_rx);
    }

    #[tokio::test]
    async fn reader_drains_held_frames_once_processor_catches_up() {
        let (ws_tx, ws_rx) = tokio::sync::mpsc::channel::<Result<WsMessage, NetworkError>>(8);
        let stream: Box<dyn WsStream> = Box::new(ChannelWsStream { rx: ws_rx });
        let (frame_tx, mut frame_rx) = tokio::sync::mpsc::channel::<HydrantFrame>(1);
        let (control_tx, _control_rx) =
            tokio::sync::mpsc::channel::<WsEvent>(CONTROL_CHANNEL_DEPTH);
        let cancel = CancellationToken::new();

        let prefill: HydrantFrame = parse_frame(json!({
            "id": 0,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:olaren",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": "prefilrkey001",
                "action": "create",
                "record": {
                    "$type": "org.tangled.feed.star",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                }
            }
        }));
        frame_tx.try_send(prefill).unwrap();

        let reader_handle = tokio::spawn(reader_loop(
            stream,
            frame_tx.clone(),
            control_tx,
            FrameCounter::default(),
            cancel.clone(),
        ));

        ws_tx
            .send(Ok(WsMessage::Text(star_frame_text(
                1,
                &rkey("heldrkeyaa001"),
            ))))
            .await
            .unwrap();
        ws_tx
            .send(Ok(WsMessage::Text(star_frame_text(
                2,
                &rkey("heldrkeyaa002"),
            ))))
            .await
            .unwrap();

        let _drained_prefill = frame_rx.recv().await.expect("prefilled frame drains");
        let first = tokio::time::timeout(Duration::from_millis(500), frame_rx.recv())
            .await
            .expect("first held frame must reach frame_rx after slot opens")
            .expect("frame_tx still open");
        assert_eq!(first.id, 1);
        let second = tokio::time::timeout(Duration::from_millis(500), frame_rx.recv())
            .await
            .expect("second held frame must reach frame_rx after slot opens")
            .expect("frame_tx still open");
        assert_eq!(second.id, 2);

        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(1), reader_handle)
            .await
            .expect("reader must stop after cancel");
    }

    #[test]
    fn first_connect_uses_configured_start_cursor() {
        let start = HydrantCursor::new(42);
        assert_eq!(next_connect_cursor(Coverage::default(), start), start);
    }

    #[test]
    fn reconnect_resumes_strictly_after_last_seen() {
        let snap = Coverage::default().advance(HydrantCursor::new(7));
        assert_eq!(
            next_connect_cursor(snap, HydrantCursor::new(0)),
            HydrantCursor::new(8),
        );
    }

    #[test]
    fn reconnect_overrides_configured_start() {
        let snap = Coverage::default().advance(HydrantCursor::new(100));
        assert_eq!(
            next_connect_cursor(snap, HydrantCursor::new(50)),
            HydrantCursor::new(101),
        );
    }

    #[test]
    fn first_connect_uses_start_even_when_first_frame_id_would_be_zero() {
        let start = HydrantCursor::new(7);
        let snap = Coverage::default();
        assert_eq!(snap.last_cursor(), HydrantCursor::new(0));
        assert_eq!(snap.events_processed(), 0);
        assert_eq!(next_connect_cursor(snap, start), start);
    }

    #[test]
    fn reconnect_after_processing_id_zero_advances_to_one() {
        let snap = Coverage::default().advance(HydrantCursor::new(0));
        assert_eq!(snap.events_processed(), 1);
        assert_eq!(
            next_connect_cursor(snap, HydrantCursor::new(99)),
            HydrantCursor::new(1),
            "events_processed disambiguates 'never seen' from 'saw id 0'",
        );
    }

    #[tokio::test]
    async fn identity_frame_advances_cursor_only() {
        let (store, claims, cov, resolver) = fresh();
        let frame: HydrantFrame = parse_frame(json!({
            "id": 5,
            "type": "identity",
            "identity": {
                "did": "did:plc:olaren",
                "handle": "olaren.dev",
                "is_active": true,
                "status": "active"
            }
        }));
        handle_frame(
            frame,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert_eq!(store.key_count(), 0);
        assert_eq!(cov.snapshot().last_cursor(), HydrantCursor::new(5));
        assert!(!cov.snapshot().is_ready());
    }

    #[tokio::test]
    async fn identity_frames_refresh_incomplete_docs_and_observe_complete_ones() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "did:plc:cached"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "did": "did:plc:cached",
                "handle": "cached.example.com",
                "pds": "https://cached-pds.example.com"
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", "did:plc:inactive"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "did": "did:plc:inactive",
                "handle": "inactive.example.com",
                "pds": "https://inactive-pds.example.com"
            })))
            .expect(1)
            .mount(&server)
            .await;

        let (store, claims, coverage, resolver) = fresh();
        let identity = Arc::new(IdentityResolver::with_slingshot(
            SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
        ));
        let records = NoopRecordStore;
        let search = NoopSearchSink;
        let ctx = PipelineCtx {
            resolver: &resolver,
            identity: &identity,
            store: &store,
            claims: &claims,
            coverage: &coverage,
            records: &records,
            search: &search,
            shadow: None,
            buffer: None,
            settlements: None,
            analytics: None,
            authorship: None,
            identity_wait: None,
            heads: None,
            avatars: None,
            validation: Validation::default(),
        };
        let apply = async |frame: HydrantFrame| {
            let pending = prepare_frame(frame, &ctx, now()).await;
            let pending = resolve_pending(pending, &ctx, None).await;
            commit_pending(pending, &ctx).await;
        };

        let cached = Did::new_static("did:plc:cached").unwrap();
        identity
            .resolve_minidoc(&AtIdentifier::Did(cached.clone()))
            .await
            .unwrap();
        apply(parse_frame(json!({
            "id": 1,
            "type": "identity",
            "identity": {"did": "did:plc:cached", "handle": "renamed.example.com"}
        })))
        .await;
        let cached_doc = identity.get_by_did(&cached).unwrap();
        assert_eq!(cached_doc.handle.as_ref(), "renamed.example.com");
        assert_eq!(
            cached_doc.pds,
            Some(Url::parse("https://cached-pds.example.com").unwrap())
        );
        assert_eq!(identity.stats().warm_queued, 0);

        let inactive = Did::new_static("did:plc:inactive").unwrap();
        identity.deactivate(inactive.clone());
        apply(parse_frame(json!({
            "id": 2,
            "type": "identity",
            "identity": {"did": "did:plc:inactive", "handle": "frame.example.com"}
        })))
        .await;
        assert_eq!(identity.stats().warm_queued, 1);
        drain_identity_warming(&identity).await;

        let rehydrated = identity.get_by_did(&inactive).unwrap();
        assert_eq!(rehydrated.handle.as_ref(), "inactive.example.com");
        assert_eq!(
            rehydrated.pds,
            Some(Url::parse("https://inactive-pds.example.com").unwrap())
        );
    }

    #[tokio::test]
    async fn refs_records_report_the_default_branch_head() {
        let (store, claims, coverage, resolver) = fresh();
        let identity = detached_identity();
        let records = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        let (search, heads) = (NoopSearchSink, RepoHeads::new());
        let repo = Did::new_static("did:plc:repo").unwrap();
        let ctx = PipelineCtx {
            resolver: &resolver,
            identity: &identity,
            store: &store,
            claims: &claims,
            coverage: &coverage,
            records: &records,
            search: &search,
            shadow: None,
            buffer: None,
            settlements: None,
            analytics: None,
            authorship: None,
            identity_wait: None,
            heads: Some(&heads),
            avatars: None,
            validation: Validation::default(),
        };
        let apply = async |frame: HydrantFrame| {
            let pending = prepare_frame(frame, &ctx, now()).await;
            let pending = claim_pending(pending, &ctx).await;
            let pending = resolve_pending(pending, &ctx, None).await;
            commit_pending(pending, &ctx).await;
        };
        let refs = |id: u64, action: &str| {
            parse_frame(json!({
                "id": id,
                "type": "record",
                "record": {
                    "live": true,
                    "did": "did:plc:repo",
                    "rev": fresh_tid().as_str(),
                    "collection": "org.tangled.git.refs",
                    "rkey": "self",
                    "action": action,
                    "cid": VALID_CID,
                    "record": {
                        "$type": "org.tangled.git.refs",
                        "defaultBranch": "main",
                        "refs": {"$bytes": "NGEwZGU3ODY1OGE1MmExMjU2ODYxOWRjMTRjNjRmOTU1NjIxOWZhOCByZWZzL2hlYWRzL2Rldgo4MTE1OGUyMDBmZjdlNTIwYTIwYjVlNzUwNTk2MGNlZTRmMzVlNGIzIHJlZnMvaGVhZHMvbWFpbgo="}
                    }
                }
            }))
        };

        let create = refs(1, "create");
        let record = create.record.as_ref().unwrap();
        let timestamp = fallback_rfc3339(&record.rkey, &record.rev).unwrap();
        apply(create).await;
        let source = at("at://did:plc:repo/org.tangled.git.refs/self");
        assert_eq!(store.lookup_source(&source), None);
        let cached = records.get(&source).unwrap();
        let body: serde_json::Value = serde_json::from_slice(&cached.value).unwrap();
        assert_eq!(cached.cid.as_ref(), VALID_CID);
        assert_eq!(body["createdAt"], timestamp);
        assert_eq!(body["defaultBranch"], "main");
        let observed = heads.take();
        assert_eq!(
            observed[&repo].map(|head| head.to_string()).as_deref(),
            Some("81158e200ff7e520a20b5e7505960cee4f35e4b3"),
        );

        let mut without_cid = refs(2, "update");
        without_cid.record.as_mut().unwrap().cid = None;
        apply(without_cid).await;
        assert!(records.get(&source).is_none());

        apply(parse_frame(json!({
            "id": 3,
            "type": "record",
            "record": {
                "live": true,
                "did": "did:plc:repo",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.git.refs",
                "rkey": "self",
                "action": "delete"
            }
        })))
        .await;
        assert_eq!(heads.take()[&repo], None);
    }

    #[tokio::test]
    async fn profile_records_keep_the_avatar_index() {
        let (store, claims, coverage, resolver) = fresh();
        let identity = detached_identity();
        let (records, search) = (NoopRecordStore, NoopSearchSink);
        let avatars = AvatarIndex::new(&store);
        let ctx = PipelineCtx {
            resolver: &resolver,
            identity: &identity,
            store: &store,
            claims: &claims,
            coverage: &coverage,
            records: &records,
            search: &search,
            shadow: None,
            buffer: None,
            settlements: None,
            analytics: None,
            authorship: None,
            identity_wait: None,
            heads: None,
            avatars: Some(&avatars),
            validation: Validation::default(),
        };
        let apply = async |frame: HydrantFrame| {
            let pending = prepare_frame(frame, &ctx, now()).await;
            let pending = claim_pending(pending, &ctx).await;
            let pending = resolve_pending(pending, &ctx, None).await;
            commit_pending(pending, &ctx).await;
        };
        const PNG: &str = "bafkreigh2akiscaildc7gnvtklbsfhdgwz72eolmpckbqr5ej26byp3uli";
        const JPEG: &str = "bafkreiedx5qqvn3xuvybdystmk5mgjvfokzfwvz7syhmtjmrb27opaotym";
        let profile = |id: u64, action: &str, value: serde_json::Value| {
            parse_frame(json!({
                "id": id,
                "type": "record",
                "record": {
                    "live": true,
                    "did": "did:plc:pic",
                    "rev": fresh_tid().as_str(),
                    "collection": "org.tangled.actor.profile",
                    "rkey": "self",
                    "action": action,
                    "cid": VALID_CID,
                    "record": value
                }
            }))
        };
        let with_avatar = |cid: &str| {
            json!({
                "$type": "org.tangled.actor.profile",
                "avatar": {
                    "$type": "blob",
                    "ref": { "$link": cid },
                    "mimeType": "image/png",
                    "size": 1234
                }
            })
        };
        let pic = Did::new_static("did:plc:pic").unwrap();
        let held = || {
            avatars.get(&pic).map(|cid| {
                Cid::<DefaultStr>::new_owned(cid.as_bytes())
                    .unwrap()
                    .as_str()
                    .to_owned()
            })
        };

        apply(profile(1, "create", with_avatar(PNG))).await;
        assert_eq!(
            store.lookup_source(&at("at://did:plc:pic/org.tangled.actor.profile/self")),
            None
        );
        assert_eq!(held().as_deref(), Some(PNG));

        apply(profile(2, "update", with_avatar(JPEG))).await;
        assert_eq!(held().as_deref(), Some(JPEG));

        apply(profile(
            3,
            "update",
            json!({ "$type": "org.tangled.actor.profile", "description": "no picture" }),
        ))
        .await;
        assert_eq!(held(), None);

        apply(profile(4, "update", with_avatar(PNG))).await;
        apply(profile(
            5,
            "update",
            json!({
                "$type": "org.tangled.actor.profile",
                "avatar": { "cid": JPEG, "mimeType": "image/png" }
            }),
        ))
        .await;
        assert_eq!(
            held(),
            None,
            "a legacy blob without $type counts as no avatar"
        );

        apply(profile(6, "update", with_avatar(PNG))).await;
        apply(parse_frame(json!({
            "id": 7,
            "type": "record",
            "record": {
                "live": true,
                "did": "did:plc:pic",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.actor.profile",
                "rkey": "self",
                "action": "delete"
            }
        })))
        .await;
        assert_eq!(held(), None);
        assert!(avatars.is_empty());
    }

    #[tokio::test]
    async fn identity_and_account_frames_drive_the_identity_resolver() {
        let (store, claims, coverage, resolver) = fresh();
        let identity = detached_identity();
        let records = NoopRecordStore;
        let search = NoopSearchSink;
        let ctx = PipelineCtx {
            resolver: &resolver,
            identity: &identity,
            store: &store,
            claims: &claims,
            coverage: &coverage,
            records: &records,
            search: &search,
            shadow: None,
            buffer: None,
            settlements: None,
            analytics: None,
            authorship: None,
            identity_wait: None,
            heads: None,
            avatars: None,
            validation: Validation::default(),
        };
        let olaren = Did::new_static("did:plc:olaren").unwrap();
        let apply = async |frame: HydrantFrame| {
            let pending = prepare_frame(frame, &ctx, now()).await;
            let pending = resolve_pending(pending, &ctx, None).await;
            commit_pending(pending, &ctx).await;
        };

        apply(parse_frame(json!({
            "id": 5,
            "type": "identity",
            "identity": {"did": "did:plc:olaren", "handle": "olaren.dev"}
        })))
        .await;
        let doc = identity
            .get_by_did(&olaren)
            .expect("identity frame should seed the resolver");
        assert_eq!(doc.handle.as_ref(), "olaren.dev");

        apply(parse_frame(json!({
            "id": 6,
            "type": "identity",
            "identity": {"did": "did:plc:olaren"}
        })))
        .await;
        let kept = identity
            .get_by_did(&olaren)
            .expect("a missing handle must not drop the cached one");
        assert_eq!(kept.handle.as_ref(), "olaren.dev");

        apply(parse_frame(json!({
            "id": 7,
            "type": "identity",
            "identity": {"did": "did:plc:olaren", "handle": "olaren.dev"}
        })))
        .await;
        apply(parse_frame(json!({
            "id": 8,
            "type": "account",
            "account": {"did": "did:plc:olaren", "active": false, "status": "deactivated"}
        })))
        .await;
        assert_eq!(
            identity.get_by_did(&olaren),
            Err(bobbin_resolver::IdentityResolveError::NotFound),
            "an inactive account frame is the only liveness signal hydrant sends",
        );
    }

    #[tokio::test]
    async fn an_active_account_frame_reverifies_the_did() {
        let (store, claims, coverage, resolver) = fresh();
        let identity = IdentityResolver::with_slingshot(
            bobbin_slingshot_client::SlingshotClient::with_default_http(
                url::Url::parse("http://127.0.0.1:1/").unwrap(),
            )
            .unwrap(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
        );
        let records = NoopRecordStore;
        let search = NoopSearchSink;
        let ctx = PipelineCtx {
            resolver: &resolver,
            identity: &identity,
            store: &store,
            claims: &claims,
            coverage: &coverage,
            records: &records,
            search: &search,
            shadow: None,
            buffer: None,
            settlements: None,
            analytics: None,
            authorship: None,
            identity_wait: None,
            heads: None,
            avatars: None,
            validation: Validation::default(),
        };
        let apply = async |frame: HydrantFrame| {
            let pending = prepare_frame(frame, &ctx, now()).await;
            let pending = resolve_pending(pending, &ctx, None).await;
            commit_pending(pending, &ctx).await;
        };

        apply(parse_frame(json!({
            "id": 1,
            "type": "account",
            "account": {"did": "did:plc:olaren", "active": false, "status": "takendown"}
        })))
        .await;
        assert_eq!(identity.stats().warm_queued, 0);
        apply(parse_frame(json!({
            "id": 2,
            "type": "account",
            "account": {"did": "did:plc:olaren", "active": true}
        })))
        .await;
        assert_eq!(identity.stats().warm_queued, 1);
    }

    #[tokio::test]
    async fn replayed_records_warm_their_author_and_who_they_name() {
        let (store, claims, coverage, resolver) = fresh();
        // a real clock, so the warm queue is live instead of inert
        let identity = IdentityResolver::with_slingshot(
            bobbin_slingshot_client::SlingshotClient::with_default_http(
                url::Url::parse("http://127.0.0.1:1/").unwrap(),
            )
            .unwrap(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
        );
        let records = NoopRecordStore;
        let search = NoopSearchSink;
        let ctx = PipelineCtx {
            resolver: &resolver,
            identity: &identity,
            store: &store,
            claims: &claims,
            coverage: &coverage,
            records: &records,
            search: &search,
            shadow: None,
            buffer: None,
            settlements: None,
            analytics: None,
            authorship: None,
            identity_wait: None,
            heads: None,
            avatars: None,
            validation: Validation::default(),
        };
        let star = |id: u64, rkey: &str| {
            parse_frame(json!({
                "id": id,
                "type": "record",
                "record": {
                    "live": false,
                    "did": "did:plc:nel",
                    "rev": fresh_tid().as_str(),
                    "collection": "org.tangled.feed.star",
                    "rkey": rkey,
                    "action": "create",
                    "record": {
                        "$type": "org.tangled.feed.star",
                        "createdAt": "2026-05-01T00:00:00Z",
                        "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                    }
                }
            }))
        };
        let apply = async |frame: HydrantFrame| {
            let pending = prepare_frame(frame, &ctx, now()).await;
            let pending = resolve_pending(pending, &ctx, None).await;
            commit_pending(pending, &ctx).await;
        };

        apply(star(1, "abcabcabcabcz")).await;
        assert!(store.key_count() > 0, "the record must land in the index");
        assert_eq!(
            identity.stats().warm_queued,
            1,
            "a replayed record is the only announcement of its author",
        );

        apply(star(2, "abcabcabcabcy")).await;
        assert_eq!(
            identity.stats().warm_queued,
            1,
            "the queue dedups, so a busy author costs one lookup",
        );
        apply(parse_frame(json!({
            "id": 3,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:nel",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.graph.follow",
                "rkey": "did:plc:bailey",
                "action": "create",
                "record": {"$type": "org.tangled.graph.follow", "createdAt": "2026-05-01T00:00:00Z"}
            }
        })))
        .await;
        assert_eq!(
            identity.stats().warm_queued,
            2,
            "who a follow names may never write a record of their own",
        );
    }

    #[tokio::test]
    async fn records_from_known_authors_queue_no_warm() {
        let (store, claims, coverage, resolver) = fresh();
        let identity = IdentityResolver::with_slingshot(
            bobbin_slingshot_client::SlingshotClient::with_default_http(
                url::Url::parse("http://127.0.0.1:1/").unwrap(),
            )
            .unwrap(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
        );
        identity.observe(
            Did::new_static("did:plc:nel").unwrap(),
            Handle::new_static("nel.dev").unwrap(),
        );
        let records = NoopRecordStore;
        let search = NoopSearchSink;
        let ctx = PipelineCtx {
            resolver: &resolver,
            identity: &identity,
            store: &store,
            claims: &claims,
            coverage: &coverage,
            records: &records,
            search: &search,
            shadow: None,
            buffer: None,
            settlements: None,
            analytics: None,
            authorship: None,
            identity_wait: None,
            heads: None,
            avatars: None,
            validation: Validation::default(),
        };
        let pending = prepare_frame(
            parse_frame(json!({
                "id": 1,
                "type": "record",
                "record": {
                    "live": false,
                    "did": "did:plc:nel",
                    "rev": fresh_tid().as_str(),
                    "collection": "org.tangled.feed.star",
                    "rkey": "abcabcabcabcz",
                    "action": "create",
                    "record": {
                        "$type": "org.tangled.feed.star",
                        "createdAt": "2026-05-01T00:00:00Z",
                        "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                    }
                }
            })),
            &ctx,
            now(),
        )
        .await;
        let pending = resolve_pending(pending, &ctx, None).await;
        commit_pending(pending, &ctx).await;
        assert_eq!(identity.stats().warm_queued, 0);
    }

    #[tokio::test]
    async fn account_frame_advances_cursor_only() {
        let (store, claims, cov, resolver) = fresh();
        let frame: HydrantFrame = parse_frame(json!({
            "id": 6,
            "type": "account",
            "account": {"did": "did:plc:olaren", "active": true}
        }));
        handle_frame(
            frame,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert_eq!(store.key_count(), 0);
        assert_eq!(cov.snapshot().last_cursor(), HydrantCursor::new(6));
    }

    #[tokio::test]
    async fn account_delete_removes_only_records_from_that_did() {
        use bobbin_types::edges::{REACTION_KIND, TICKET_ISSUE_KIND};
        use bobbin_types::ids::{EdgeKey, nsid_static};

        let (store, claims, coverage, resolver) = fresh();
        let identity = detached_identity();
        let records = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        let search = LedgerSink::default();
        let avatars = AvatarIndex::new(&store);
        let ctx = PipelineCtx {
            resolver: &resolver,
            identity: &identity,
            store: &store,
            claims: &claims,
            coverage: &coverage,
            records: &records,
            search: &search,
            shadow: None,
            buffer: None,
            settlements: None,
            analytics: None,
            authorship: None,
            identity_wait: None,
            heads: None,
            avatars: Some(&avatars),
            validation: Validation::default(),
        };
        let apply = async |mut frame: HydrantFrame| {
            frame.id = coverage.snapshot().last_cursor().raw() + 1;
            let pending = claim_pending(prepare_frame(frame, &ctx, now()).await, &ctx).await;
            let pending = resolve_pending(pending, &ctx, None).await;
            commit_pending(pending, &ctx).await;
        };
        let nel = Did::new_static("did:plc:nel").unwrap();
        let repo = Did::new_static("did:plc:abalone").unwrap();
        let profile = at("at://did:plc:nel/org.tangled.actor.profile/self");
        let manifest = at("at://did:plc:abalone/org.tangled.repo.manifest/self");
        let ticket = at("at://did:plc:nel/org.tangled.track.ticket/1");
        let repo_ticket = at("at://did:plc:abalone/org.tangled.track.ticket/1");
        let star = at(STAR_URI);
        let other_star = at("at://did:plc:nelind/org.tangled.feed.star/abcabcabcabcz");
        let follow = at("at://did:plc:nel/org.tangled.graph.follow/did:plc:nelind");
        let reaction = at("at://did:plc:nel/org.tangled.feed.reaction/abcabcabcabcz");
        let declaration = at("at://did:plc:nel/org.tangled.repo.declaration/abalone");
        let cached_only = at("at://did:plc:nel/example.extra.record/1");

        let star_body = json!({
            "$type": "org.tangled.feed.star",
            "createdAt": "2026-05-01T00:00:00Z",
            "subject": {"$type": "org.tangled.feed.star#repo", "identity": repo}
        });
        let create = |uri: &AtUri<DefaultStr>, body: serde_json::Value| {
            parse_frame(json!({
                "id": 1,
                "type": "record",
                "record": {
                    "live": false,
                    "did": owner_did_from_aturi(uri).unwrap(),
                    "collection": uri.collection().unwrap(),
                    "rkey": uri.rkey().unwrap(),
                    "rev": fresh_tid().as_str(),
                    "action": "create",
                    "cid": VALID_CID,
                    "record": body,
                }
            }))
        };
        for mut frame in [
            manifest_frame(repo.as_str(), json!({})),
            declaration_frame(nel.as_str(), "abalone", repo.as_str()),
            ticket_frame(repo.as_str(), "1"),
            ticket_frame(nel.as_str(), "1"),
            create(
                &profile,
                json!({
                    "$type": "org.tangled.actor.profile",
                    "avatar": { "$type": "blob", "ref": {
                        "$link": "bafkreigh2akiscaildc7gnvtklbsfhdgwz72eolmpckbqr5ej26byp3uli"
                    }, "mimeType": "image/png", "size": 1234 }
                }),
            ),
            create(
                &follow,
                json!({ "$type": "org.tangled.graph.follow", "createdAt": "2026-05-01T00:00:00Z" }),
            ),
            create(
                &reaction,
                json!({
                    "$type": REACTION_KIND,
                    "subject": { "uri": repo_ticket, "cid": VALID_CID },
                    "reaction": "👍",
                    "createdAt": "2026-05-01T00:00:00Z"
                }),
            ),
        ] {
            frame.record.as_mut().unwrap().cid = Some(VALID_CID.parse().unwrap());
            apply(frame).await;
        }
        apply(create(&other_star, star_body.clone())).await;
        apply(create(&star, star_body)).await;
        records.put_packed(
            cached_only.clone(),
            PackedBody::pack(VALID_CID.parse().unwrap(), Bytes::from_static(b"{}")),
        );

        let star_key = EdgeKey::new(
            nsid_static("org.tangled.feed.star"),
            did_subj(repo.as_str()),
        );
        let follow_key = EdgeKey::new(
            nsid_static("org.tangled.graph.follow"),
            did_subj("did:plc:nelind"),
        );
        let follow_by = EdgeKey::new(
            nsid_static("org.tangled.graph.follow.by"),
            did_subj(nel.as_str()),
        );
        let reaction_key = EdgeKey::new(
            nsid_static(REACTION_KIND),
            SubjectRef::Uri(repo_ticket.clone()),
        );
        let issue_key = |did: &Did<DefaultStr>| {
            EdgeKey::new(nsid_static(TICKET_ISSUE_KIND), did_subj(did.as_str()))
        };
        let issue_count = |did| {
            store
                .count_ticket_state(&issue_key(did), TicketStateKind::Open)
                .count
                .get()
        };
        let account = |active, status| {
            parse_frame(json!({
                "id": 1, "type": "account", "account": {"did": nel, "active": active, "status": status}
            }))
        };
        let gone = [
            &profile,
            &ticket,
            &star,
            &follow,
            &reaction,
            &declaration,
            &cached_only,
        ];
        let kept = [&other_star, &manifest, &repo_ticket];

        apply(account(false, Some("deactivated"))).await;
        apply(account(true, None)).await;
        assert!(
            gone.iter()
                .chain(&kept)
                .all(|uri| records.get(uri).is_some())
        );
        assert!(avatars.get(&nel).is_some());
        assert!(claims.is_claimed(&manifest));
        assert_eq!(store.count_distinct_authors(&star_key), 2);
        assert_eq!(store.count(&follow_key), 1);
        assert_eq!(store.count(&follow_by), 1);
        assert_eq!(store.reaction_summaries(&reaction_key, 0).len(), 1);
        assert_eq!(issue_count(&nel), 1);
        assert_eq!(issue_count(&repo), 1);
        let before = search.ops();
        for uri in [&profile, &ticket, &manifest, &repo_ticket] {
            assert!(
                before
                    .iter()
                    .any(|op| matches!(op, IndexOp::Upsert { uri: indexed, .. } if indexed == uri))
            );
        }
        assert!(!before.iter().any(|op| matches!(op, IndexOp::Remove(_))));

        apply(account(false, Some("deleted"))).await;
        assert!(gone.iter().all(|uri| records.get(uri).is_none()));
        assert!(kept.iter().all(|uri| records.get(uri).is_some()));
        assert!(avatars.get(&nel).is_none());
        assert!(!claims.is_claimed(&manifest));
        assert_eq!(store.count_distinct_authors(&star_key), 1);
        assert_eq!(store.sources_for(&star_key), vec![other_star.clone()]);
        assert_eq!(store.count(&follow_key), 0);
        assert_eq!(store.count(&follow_by), 0);
        assert!(store.reaction_summaries(&reaction_key, 0).is_empty());
        assert_eq!(issue_count(&nel), 0);
        assert_eq!(issue_count(&repo), 1);
        let removed = search.ops();
        for uri in [profile, ticket] {
            assert!(removed.contains(&IndexOp::Remove(uri)));
        }
        assert!(removed.iter().all(|op| matches!(op, IndexOp::Remove(uri) if owner_did_from_aturi(uri).as_ref() == Some(&nel))));
        assert_eq!(coverage.snapshot().last_cursor(), HydrantCursor::new(12));
    }

    #[tokio::test]
    async fn unknown_frame_kind_advances_cursor_without_panic() {
        let (store, claims, cov, resolver) = fresh();
        let frame: HydrantFrame = parse_frame(json!({"id": 8, "type": "future_event"}));
        assert_eq!(frame.kind, FrameKind::Other);
        handle_frame(
            frame,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert_eq!(cov.snapshot().last_cursor(), HydrantCursor::new(8));
    }

    fn fresh_runtime(cancel: CancellationToken) -> IngestRuntime<NoopSearchSink> {
        IngestRuntime {
            store: Arc::new(EdgeStore::new(RuntimeHasher::default())),
            claims: Arc::new(ClaimIndex::new()),
            coverage: Arc::new(CoverageWatch::new()),
            search: Arc::new(NoopSearchSink),
            records: Arc::new(NoopRecordStore) as Arc<dyn RecordStore>,
            resolver: Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
            identity: Arc::new(IdentityResolver::detached(RuntimeHasher::default())),
            clock: Arc::new(SystemClock::new()),
            entropy: Arc::new(OsEntropy),
            stream_health: Arc::new(StreamHealth::new()),
            ws: ScriptedWs::undialed(),
            hydrant: None,
            cancel,
            disconnects: None,
            warming_shadow: None,
            warming_buffer: None,
            settlements: None,
            on_repo_claimed: None,
            on_account_deleted: None,
            analytics: None,
            ticket_authorship: None,
            identity_wait: None,
            heads: None,
            avatars: None,
            validation: Validation::default(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_token_short_circuits_reconnect_sleep() {
        let cfg = IngestConfig::new(Url::parse("ws://127.0.0.1:1").unwrap());
        let cancel = CancellationToken::new();
        let runtime = fresh_runtime(cancel.clone());
        let task = tokio::spawn(async move { run(cfg, runtime).await });
        tokio::time::advance(Duration::from_millis(10)).await;
        cancel.cancel();
        let outcome = tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .expect("ingest must stop within timeout once cancel fires");
        assert!(matches!(outcome, Ok(Ok(()))), "got {outcome:?}");
    }

    struct HangingWs;

    impl WsTransport for HangingWs {
        fn connect(&self, _url: Url) -> WsConnectFuture {
            Box::pin(std::future::pending::<Result<WsConn, NetworkError>>())
        }
    }

    /// one second at a time: a timer registered while the clock is jumping ahead
    /// would otherwise be scheduled past the jump and never fire
    async fn advance_secs(seconds: u64) {
        for _ in 0..seconds {
            tokio::time::advance(Duration::from_secs(1)).await;
            for _ in 0..4 {
                tokio::task::yield_now().await;
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_handshake_that_never_answers_is_retried_instead_of_wedging_the_stream() {
        let cfg = IngestConfig::new(Url::parse("ws://127.0.0.1:1").expect("hydrant url"));
        let cancel = CancellationToken::new();
        let mut runtime = fresh_runtime(cancel.clone());
        runtime.ws = Arc::new(HangingWs);
        let disconnects = Arc::new(DisconnectSink::new());
        runtime.disconnects = Some(disconnects.clone());
        let task = tokio::spawn(async move { run(cfg, runtime).await });
        tokio::task::yield_now().await;

        advance_secs(CONNECT_TIMEOUT.as_secs() + 2).await;
        assert_eq!(
            disconnects.count(),
            1,
            "a connect that never answers must give up and report itself",
        );

        advance_secs(RECONNECT_MAX_DELAY.as_secs() + CONNECT_TIMEOUT.as_secs() + 2).await;
        assert!(
            disconnects.count() >= 2,
            "a hung connect must not keep the ingest from trying again, got {} attempts",
            disconnects.count(),
        );
        assert_eq!(
            disconnects.snapshot().map(|s| s.kind),
            Some(DisconnectKind::ConnectTimeout),
        );

        cancel.cancel();
        let outcome = tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .expect("ingest must stop within timeout once cancel fires");
        assert!(matches!(outcome, Ok(Ok(()))), "got {outcome:?}");
    }

    /// connects wait in the listen backlog until back_at, like socket activation
    struct RestartingHydrant {
        dials: std::sync::atomic::AtomicUsize,
        back_at: tokio::time::Instant,
        connected: Arc<std::sync::atomic::AtomicBool>,
    }

    struct QuietStream;

    impl WsStream for QuietStream {
        fn next<'a>(&'a mut self) -> bobbin_runtime::WsMessageFuture<'a> {
            Box::pin(std::future::pending())
        }
    }

    impl WsTransport for RestartingHydrant {
        fn connect(&self, _url: Url) -> WsConnectFuture {
            let first = self.dials.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
            let (back_at, connected) = (self.back_at, self.connected.clone());
            Box::pin(async move {
                if first {
                    let close = WsMessage::Close {
                        code: SERVICE_RESTART_CLOSE,
                        reason: "hydrant is restarting".to_owned(),
                    };
                    return Ok(WsConn {
                        sink: Box::new(OkSink),
                        stream: Box::new(ScriptedWsStream {
                            messages: VecDeque::from([Ok(close)]),
                        }),
                    });
                }
                tokio::time::sleep_until(back_at).await;
                connected.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(WsConn {
                    sink: Box::new(OkSink),
                    stream: Box::new(QuietStream),
                })
            })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_restart_close_waits_out_a_slow_hydrant_on_one_connect() {
        let cfg = IngestConfig::new(Url::parse("ws://127.0.0.1:1").expect("hydrant url"));
        let cancel = CancellationToken::new();
        let mut runtime = fresh_runtime(cancel.clone());
        let down = CONNECT_TIMEOUT * 4;
        let hydrant = Arc::new(RestartingHydrant {
            dials: Default::default(),
            back_at: tokio::time::Instant::now() + down,
            connected: Default::default(),
        });
        runtime.ws = hydrant.clone();
        let disconnects = Arc::new(DisconnectSink::new());
        runtime.disconnects = Some(disconnects.clone());
        let task = tokio::spawn(async move { run(cfg, runtime).await });
        tokio::task::yield_now().await;

        advance_secs(down.as_secs() + 2).await;
        assert!(
            hydrant.connected.load(std::sync::atomic::Ordering::SeqCst),
            "the reconnect must reach hydrant once it's back"
        );
        assert_eq!(
            hydrant.dials.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "the reconnect after a restart close must wait, not time out and dial again",
        );
        assert_eq!(disconnects.count(), 0);

        cancel.cancel();
        let outcome = tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .expect("ingest must stop within timeout once cancel fires");
        assert!(matches!(outcome, Ok(Ok(()))), "got {outcome:?}");
    }

    struct Keepalives {
        coverage: Arc<CoverageWatch>,
        cancel: CancellationToken,
        session: tokio::task::JoinHandle<SessionEnd>,
    }

    fn keepalives(backlog: Backlog) -> Keepalives {
        let (ws, ws_rx) = tokio::sync::mpsc::channel(8);
        let cancel = CancellationToken::new();
        let mut runtime = fresh_runtime(cancel.clone());
        runtime.ws = ScriptedWs::dialing(WsConn {
            sink: Box::new(PongingSink { ws, backlog }),
            stream: Box::new(ChannelWsStream { rx: ws_rx }),
        });
        runtime
            .coverage
            .update(|c| c.advance(HydrantCursor::new(1)));
        let coverage = runtime.coverage.clone();
        let mut cfg = IngestConfig::new(Url::parse("ws://127.0.0.1:1").expect("hydrant url"));
        cfg.idle_promote_min_events = NonZeroU64::new(1).expect("one event is nonzero");
        let session = tokio::spawn(async move {
            run_session(
                &cfg,
                HydrantCursor::new(0),
                None,
                None,
                CONNECT_TIMEOUT,
                &runtime,
                &FrameCounter::default(),
            )
            .await
        });
        Keepalives {
            coverage,
            cancel,
            session,
        }
    }

    async fn promoted_within(k: &Keepalives, intervals: u32) -> bool {
        let mut coverage = k.coverage.subscribe();
        tokio::time::timeout(
            PING_INTERVAL * intervals,
            coverage.wait_for(|c| c.is_ready()),
        )
        .await
        .is_ok()
    }

    fn other_frame(id: u64) -> Result<WsMessage, NetworkError> {
        Ok(WsMessage::Text(
            json!({"id": id, "type": "future_event"}).to_string(),
        ))
    }

    #[tokio::test(start_paused = true)]
    async fn a_socket_answering_keepalives_without_a_frame_promotes_coverage() {
        let idle = keepalives(Backlog::Drained);
        assert!(
            promoted_within(&idle, 4).await,
            "the socket answers keepalives and doesn't deliver a record, so the ingest is at the tip",
        );
        idle.cancel.cancel();
        idle.session.await.expect("session panicked");
    }

    #[tokio::test(start_paused = true)]
    async fn a_socket_delivering_a_record_every_keepalive_stays_warming() {
        let busy = keepalives(Backlog::Delivering(1));
        assert!(
            !promoted_within(&busy, 8).await,
            "a record arrives in every interval, so the ingest is behind the tip",
        );
        busy.cancel.cancel();
        busy.session.await.expect("session panicked");
    }

    struct HeadResponder {
        status: http::StatusCode,
        head: serde_json::Value,
        paths: std::sync::Mutex<Vec<String>>,
    }

    impl bobbin_runtime::MemHttpResponder for HeadResponder {
        fn respond(
            &self,
            request: &bobbin_runtime::HttpRequest,
        ) -> bobbin_runtime::MemHttpResponse {
            self.paths
                .lock()
                .unwrap()
                .push(request.url.path().to_owned());
            let body = if self.status == http::StatusCode::OK {
                bobbin_runtime::MemHttpBody::ok_json(json!({ "id": self.head }).to_string().into())
            } else {
                bobbin_runtime::MemHttpBody::status_only(self.status)
            };
            bobbin_runtime::MemHttpResponse {
                latency: Duration::ZERO,
                result: Ok(body),
            }
        }
    }

    struct HeadReplay {
        coverage: Arc<CoverageWatch>,
        responder: Arc<HeadResponder>,
        cancel: CancellationToken,
        task: tokio::task::JoinHandle<Result<(), IngestError>>,
    }

    /// a cold ingest against a hydrant that answers `/stream/head` with `head`
    /// (or `status`) and replays frames `1..=frames` before going quiet
    fn head_replay(status: http::StatusCode, head: serde_json::Value, frames: u64) -> HeadReplay {
        head_replay_with(status, head, replay_frames(frames), |_| {})
    }

    fn replay_frames(frames: u64) -> Vec<Result<WsMessage, NetworkError>> {
        (1..=frames).map(other_frame).collect()
    }

    fn head_replay_with(
        status: http::StatusCode,
        head: serde_json::Value,
        frames: Vec<Result<WsMessage, NetworkError>>,
        tweak: impl FnOnce(&mut IngestRuntime<NoopSearchSink>),
    ) -> HeadReplay {
        let (ws, ws_rx) = tokio::sync::mpsc::channel(16);
        frames
            .into_iter()
            .for_each(|frame| ws.try_send(frame).expect("room for the replay"));
        let cancel = CancellationToken::new();
        let mut runtime = fresh_runtime(cancel.clone());
        tweak(&mut runtime);
        runtime.ws = ScriptedWs::dialing(WsConn {
            sink: Box::new(PongingSink {
                ws,
                backlog: Backlog::Drained,
            }),
            stream: Box::new(ChannelWsStream { rx: ws_rx }),
        });
        let responder = Arc::new(HeadResponder {
            status,
            head,
            paths: std::sync::Mutex::new(Vec::new()),
        });
        let http =
            bobbin_runtime::MemHttpTransport::shared(responder.clone(), runtime.clock.clone());
        runtime.hydrant = Some(
            HydrantClient::new(Url::parse("ws://127.0.0.1:1").expect("hydrant url"), http)
                .expect("hydrant client"),
        );
        let coverage = runtime.coverage.clone();
        let cfg = IngestConfig::new(Url::parse("ws://127.0.0.1:1").expect("hydrant url"));
        let task = tokio::spawn(async move { run(cfg, runtime).await });
        HeadReplay {
            coverage,
            responder,
            cancel,
            task,
        }
    }

    async fn stop(replay: HeadReplay) {
        replay.cancel.cancel();
        let outcome = replay.task.await.expect("ingest panicked");
        assert!(matches!(outcome, Ok(())), "got {outcome:?}");
    }

    struct TestChunk {
        first: u64,
        last: u64,
        body: Bytes,
        sha256: String,
        latency: Duration,
    }

    fn test_chunk(first: u64, last: u64, ids: std::ops::RangeInclusive<u64>) -> TestChunk {
        let events: Vec<(u64, Vec<u8>)> = ids
            .map(|id| {
                let event = json!({
                    "did": "did:plc:abalone", "rev": "3mabcdefghijk", "live": false,
                    "rkey": "3mabcdefghijk", "action": "delete", "collection": "app.bsky.feed.post",
                });
                (id, serde_ipld_dagcbor::to_vec(&event).unwrap())
            })
            .collect();
        let body = crate::chunks::star_chunk("s1", first, last, &events);
        let sha256 = {
            use sha2::Digest as _;
            sha2::Sha256::digest(&body)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        TestChunk {
            first,
            last,
            body,
            sha256,
            latency: Duration::ZERO,
        }
    }

    struct ChunkResponder {
        head: u64,
        chunks: Vec<TestChunk>,
        /// per chunk, not total
        failures: usize,
        fetches: std::sync::Mutex<std::collections::HashMap<String, usize>>,
    }

    impl bobbin_runtime::MemHttpResponder for ChunkResponder {
        fn respond(
            &self,
            request: &bobbin_runtime::HttpRequest,
        ) -> bobbin_runtime::MemHttpResponse {
            let path = request.url.path();
            let json = |value: serde_json::Value| {
                bobbin_runtime::MemHttpBody::ok_json(value.to_string().into())
            };
            let mut latency = Duration::ZERO;
            let body = match path {
                "/stream/head" => json(json!({ "id": self.head })),
                "/stream/manifest" => json(json!({
                    "stream": "s1",
                    "generation": 1,
                    "through": self.chunks.last().map(|c| c.last),
                    "chunks": self.chunks.iter().map(|c| json!({
                        "first": c.first,
                        "last": c.last,
                        "events": 0,
                        "bytes": c.body.len(),
                        "sha256": c.sha256,
                    })).collect::<Vec<_>>(),
                })),
                _ => match path
                    .strip_prefix("/stream/chunk/")
                    .and_then(|sha| self.chunks.iter().find(|c| c.sha256 == sha))
                {
                    Some(chunk) => {
                        latency = chunk.latency;
                        let mut fetches = self.fetches.lock().unwrap();
                        let fetched = fetches.entry(chunk.sha256.clone()).or_default();
                        *fetched += 1;
                        if *fetched > self.failures {
                            bobbin_runtime::MemHttpBody::ok_json(chunk.body.clone())
                        } else {
                            bobbin_runtime::MemHttpBody::status_only(
                                http::StatusCode::SERVICE_UNAVAILABLE,
                            )
                        }
                    }
                    // a wrong hash still serves the first chunk's bytes and the ingest has to catch it
                    None if path.starts_with("/stream/chunk/") => {
                        bobbin_runtime::MemHttpBody::ok_json(self.chunks[0].body.clone())
                    }
                    None => bobbin_runtime::MemHttpBody::status_only(http::StatusCode::NOT_FOUND),
                },
            };
            bobbin_runtime::MemHttpResponse {
                latency,
                result: Ok(body),
            }
        }
    }

    struct RecordingWs {
        urls: std::sync::Mutex<Vec<Url>>,
        inner: Arc<dyn WsTransport>,
    }

    impl WsTransport for RecordingWs {
        fn connect(&self, url: Url) -> WsConnectFuture {
            self.urls.lock().unwrap().push(url.clone());
            self.inner.connect(url)
        }
    }

    struct ChunkedStart {
        coverage: Arc<CoverageWatch>,
        ws: Arc<RecordingWs>,
        cancel: CancellationToken,
        task: tokio::task::JoinHandle<Result<(), IngestError>>,
    }

    fn chunked_start(
        chunks: Vec<TestChunk>,
        failures: usize,
        head: u64,
        live: Vec<Result<WsMessage, NetworkError>>,
    ) -> ChunkedStart {
        let (ws, ws_rx) = tokio::sync::mpsc::channel(16);
        live.into_iter()
            .for_each(|msg| ws.try_send(msg).expect("room for the stream"));
        let cancel = CancellationToken::new();
        let mut runtime = fresh_runtime(cancel.clone());
        let recording = Arc::new(RecordingWs {
            urls: std::sync::Mutex::new(Vec::new()),
            inner: ScriptedWs::dialing(WsConn {
                sink: Box::new(PongingSink {
                    ws,
                    backlog: Backlog::Drained,
                }),
                stream: Box::new(ChannelWsStream { rx: ws_rx }),
            }),
        });
        runtime.ws = recording.clone();
        let responder = Arc::new(ChunkResponder {
            head,
            chunks,
            failures,
            fetches: std::sync::Mutex::default(),
        });
        let http = bobbin_runtime::MemHttpTransport::shared(responder, runtime.clock.clone());
        runtime.hydrant = Some(
            HydrantClient::new(Url::parse("ws://127.0.0.1:1").expect("hydrant url"), http)
                .expect("hydrant client"),
        );
        let coverage = runtime.coverage.clone();
        let mut cfg = IngestConfig::new(Url::parse("ws://127.0.0.1:1").expect("hydrant url"));
        cfg.chunks = true;
        let task = tokio::spawn(async move { run(cfg, runtime).await });
        ChunkedStart {
            coverage,
            ws: recording,
            cancel,
            task,
        }
    }

    impl ChunkedStart {
        async fn ready_at(self, cursor: u64) -> (u64, Vec<String>) {
            self.coverage
                .subscribe()
                .wait_for(|c| c.is_ready() && c.last_cursor() == HydrantCursor::new(cursor))
                .await
                .expect("coverage watch outlives the ingest");
            let events = self.coverage.snapshot().events_processed();
            let queries = self
                .ws
                .urls
                .lock()
                .unwrap()
                .iter()
                .map(|url| url.query().unwrap_or_default().to_owned())
                .collect();
            self.cancel.cancel();
            assert!(matches!(self.task.await.unwrap(), Ok(())));
            (events, queries)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_cold_start_streams_on_from_where_the_chunks_end() {
        let chunks = vec![test_chunk(0, 5, 1..=3)];
        let start = chunked_start(chunks, 0, 7, vec![other_frame(6), other_frame(7)]);
        let (_, connected) = start.ready_at(7).await;
        assert_eq!(connected, vec!["cursor=6&stream=s1"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_chunk_that_fails_its_hash_leaves_the_replay_to_the_stream() {
        let live = (1..=7).map(other_frame).collect();
        let mut chunk = test_chunk(0, 5, 1..=3);
        chunk.sha256 = "not the hash".to_owned();
        let start = chunked_start(vec![chunk], 0, 7, live);
        assert_eq!(start.ready_at(7).await, (7, vec!["cursor=0".to_owned()]));
    }

    #[tokio::test(start_paused = true)]
    async fn chunks_fetched_at_once_apply_in_order() {
        let chunks = (0..8u64)
            .map(|n| TestChunk {
                latency: Duration::from_millis(10 * (8 - n)),
                ..test_chunk(n * 4, n * 4 + 3, n * 4 + 1..=n * 4 + 3)
            })
            .collect();
        let started = tokio::time::Instant::now();
        let start = chunked_start(chunks, 0, 33, vec![other_frame(32), other_frame(33)]);
        let (events, connected) = start.ready_at(33).await;
        // one at a time would take 360ms, over the 150ms bound
        assert!(started.elapsed() < Duration::from_millis(150));
        // 3 per chunk, 2 live, and 1 step to where the chunks end
        assert_eq!(events, 8 * 3 + 2 + 1);
        assert_eq!(connected, vec!["cursor=32&stream=s1"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_chunk_that_fails_a_fetch_is_fetched_again() {
        let chunks = vec![test_chunk(0, 3, 1..=3), test_chunk(4, 5, 4..=5)];
        let start = chunked_start(chunks, 2, 7, vec![other_frame(6), other_frame(7)]);
        let (_, connected) = start.ready_at(7).await;
        assert_eq!(connected, vec!["cursor=6&stream=s1"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_that_isnt_the_chunks_ends_the_ingest() {
        let refusal = json!({
            "type": "error",
            "error": "StreamMismatch",
            "message": "cursor is from stream s1, this is s2",
        });
        let chunks = vec![test_chunk(0, 5, 1..=3)];
        let start = chunked_start(chunks, 0, 7, vec![Ok(WsMessage::Text(refusal.to_string()))]);
        let outcome = tokio::time::timeout(RECONNECT_INITIAL_DELAY * 64, start.task)
            .await
            .expect("the ingest kept reconnecting to a stream that isn't its own")
            .expect("ingest panicked");
        assert!(
            matches!(&outcome, Err(IngestError::HydrantStream { code, .. }) if code == "StreamMismatch"),
            "got {outcome:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_replay_reaching_the_hydrant_head_promotes_without_waiting_for_idle() {
        let replay = head_replay(http::StatusCode::OK, json!(3), 3);
        let started = tokio::time::Instant::now();
        let mut coverage = replay.coverage.subscribe();
        coverage
            .wait_for(|c| c.is_ready())
            .await
            .expect("coverage watch outlives the ingest");
        assert!(
            started.elapsed() < PING_INTERVAL,
            "promotion came from the head, not the idle keepalive check, took {:?}",
            started.elapsed(),
        );
        assert_eq!(
            replay.coverage.snapshot().last_cursor(),
            HydrantCursor::new(3)
        );
        assert_eq!(
            *replay.responder.paths.lock().unwrap(),
            vec!["/stream/head"]
        );
        stop(replay).await;
    }

    struct MiniDocResponder(http::StatusCode);

    impl bobbin_runtime::MemHttpResponder for MiniDocResponder {
        fn respond(&self, _: &bobbin_runtime::HttpRequest) -> bobbin_runtime::MemHttpResponse {
            let body = if self.0 == http::StatusCode::OK {
                bobbin_runtime::MemHttpBody::ok_json(
                    json!({
                        "did": "did:plc:abalone",
                        "handle": "abalone.example.com",
                        "pds": "https://pds.example.com",
                    })
                    .to_string()
                    .into(),
                )
            } else {
                bobbin_runtime::MemHttpBody::status_only(self.0)
            };
            bobbin_runtime::MemHttpResponse {
                latency: Duration::ZERO,
                result: Ok(body),
            }
        }
    }

    fn replay_warming_an_identity(lookup: http::StatusCode) -> (HeadReplay, Arc<IdentityResolver>) {
        replay_warming_an_identity_through(lookup, replay_frames(3))
    }

    fn replay_warming_an_identity_through(
        lookup: http::StatusCode,
        frames: Vec<Result<WsMessage, NetworkError>>,
    ) -> (HeadReplay, Arc<IdentityResolver>) {
        let mut identity = None;
        let replay = head_replay_with(http::StatusCode::OK, json!(3), frames, |rt| {
            let http = bobbin_runtime::MemHttpTransport::shared(
                Arc::new(MiniDocResponder(lookup)),
                rt.clock.clone(),
            );
            rt.identity = Arc::new(IdentityResolver::with_slingshot(
                bobbin_slingshot_client::SlingshotClient::new(
                    Url::parse("http://127.0.0.1:1").expect("slingshot url"),
                    http,
                )
                .expect("slingshot client"),
                rt.clock.clone(),
                RuntimeHasher::default(),
            ));
            rt.identity
                .warm(&Did::new_owned("did:plc:abalone").unwrap());
            rt.identity_wait = Some(IdentityWait::new(
                rt.identity.clone(),
                rt.clock.clone(),
                IDENTITY_MAX_WAIT,
            ));
            identity = Some(rt.identity.clone());
        });
        (replay, identity.expect("tweak ran"))
    }

    #[tokio::test(start_paused = true)]
    async fn coverage_waits_for_the_identity_warm_queue_to_drain() {
        let (replay, identity) = replay_warming_an_identity(http::StatusCode::OK);
        let mut coverage = replay.coverage.subscribe();
        assert!(
            tokio::time::timeout(Duration::from_secs(60), coverage.wait_for(|c| c.is_ready()))
                .await
                .is_err(),
            "an identity is still queued to warm",
        );
        assert_eq!(
            replay.coverage.snapshot().last_cursor(),
            HydrantCursor::new(3)
        );
        let cancel = CancellationToken::new();
        let warmer = tokio::spawn(identity.clone().run_warming(cancel.clone()));
        tokio::time::timeout(Duration::from_secs(5), coverage.wait_for(|c| c.is_ready()))
            .await
            .expect("promotes once the queue drains")
            .expect("coverage watch outlives the ingest");
        assert_eq!(identity.stats().warm_resolved, 1);
        cancel.cancel();
        warmer.await.unwrap();
        stop(replay).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_recent_record_waits_for_the_identity_warm_queue_to_drain() {
        let recent = json!({
            "id": 3,
            "type": "record",
            "record": {
                "live": true,
                "did": "did:plc:olaren",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": "abcabcabcabcz",
                "action": "create",
                "record": {
                    "$type": "org.tangled.feed.star",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                }
            }
        });
        let frames = vec![
            other_frame(1),
            other_frame(2),
            Ok(WsMessage::Text(recent.to_string())),
        ];
        let (replay, identity) = replay_warming_an_identity_through(http::StatusCode::OK, frames);
        let mut coverage = replay.coverage.subscribe();
        assert!(
            tokio::time::timeout(Duration::from_secs(60), coverage.wait_for(|c| c.is_ready()))
                .await
                .is_err(),
            "a record at the tip doesn't skip the identity wait",
        );
        assert_eq!(
            replay.coverage.snapshot().last_cursor(),
            HydrantCursor::new(3)
        );
        let cancel = CancellationToken::new();
        let warmer = tokio::spawn(identity.clone().run_warming(cancel.clone()));
        tokio::time::timeout(Duration::from_secs(5), coverage.wait_for(|c| c.is_ready()))
            .await
            .expect("promotes once the queue drains")
            .expect("coverage watch outlives the ingest");
        cancel.cancel();
        warmer.await.unwrap();
        stop(replay).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_lookup_leaves_the_queue_without_promoting_coverage() {
        let (replay, identity) =
            replay_warming_an_identity(http::StatusCode::INTERNAL_SERVER_ERROR);
        let mut coverage = replay.coverage.subscribe();
        let cancel = CancellationToken::new();
        let warmer = tokio::spawn(identity.clone().run_warming(cancel.clone()));
        tokio::time::timeout(Duration::from_secs(5), async {
            while identity.stats().warm_failed == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the lookup settles");
        assert_eq!(identity.warm_backlog(), 0);
        assert!(
            tokio::time::timeout(Duration::from_secs(60), coverage.wait_for(|c| c.is_ready()))
                .await
                .is_err(),
            "nothing resolved, so an empty queue doesn't make the cache warm",
        );
        tokio::time::timeout(
            IDENTITY_MAX_WAIT + Duration::from_secs(5),
            coverage.wait_for(|c| c.is_ready()),
        )
        .await
        .expect("promotes once the max wait is over")
        .expect("coverage watch outlives the ingest");
        cancel.cancel();
        warmer.await.unwrap();
        stop(replay).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_warm_queue_that_never_drains_keeps_coverage_warming_only_for_the_max_wait() {
        let (replay, identity) = replay_warming_an_identity(http::StatusCode::OK);
        let mut coverage = replay.coverage.subscribe();
        let started = tokio::time::Instant::now();
        coverage
            .wait_for(|c| c.is_ready())
            .await
            .expect("coverage watch outlives the ingest");
        let waited = started.elapsed();
        assert!(
            waited >= IDENTITY_MAX_WAIT && waited < IDENTITY_MAX_WAIT + Duration::from_secs(5),
            "waited {waited:?}",
        );
        assert_eq!(identity.warm_backlog(), 1);
        stop(replay).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_replay_short_of_the_hydrant_head_stays_warming() {
        let replay = head_replay(http::StatusCode::OK, json!(4), 3);
        assert!(
            tokio::time::timeout(
                PING_INTERVAL * 4,
                replay.coverage.subscribe().wait_for(|c| c.is_ready())
            )
            .await
            .is_err(),
            "frame 4 never arrived, so the replay hasn't delivered what hydrant held",
        );
        assert_eq!(replay.coverage.snapshot().events_processed(), 3);
        stop(replay).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_hydrant_without_a_head_leaves_promotion_to_the_idle_check() {
        for (status, head) in [
            (http::StatusCode::NOT_FOUND, json!(null)),
            (http::StatusCode::OK, json!(null)),
        ] {
            let replay = head_replay(status, head, 3);
            assert!(
                tokio::time::timeout(
                    PING_INTERVAL * 4,
                    replay.coverage.subscribe().wait_for(|c| c.is_ready())
                )
                .await
                .is_err(),
                "no head and fewer than the idle minimum of events must stay warming ({status})",
            );
            assert_eq!(
                replay.coverage.snapshot().events_processed(),
                3,
                "a missing head must not keep the stream from replaying ({status})",
            );
            stop(replay).await;
        }
    }

    #[tokio::test]
    async fn a_quiet_socket_leaves_a_cold_ingest_warming() {
        let runtime = fresh_runtime(CancellationToken::new());
        runtime
            .coverage
            .update(|c| c.advance(HydrantCursor::new(1)));
        promote_if_caught_up(
            &runtime,
            DEFAULT_IDLE_PROMOTE_MIN_EVENTS,
            FramesDelivered(0),
        );
        assert!(
            !runtime.coverage.snapshot().is_ready(),
            "a stream one event in just connected, so the default 256-event minimum leaves it warming",
        );
    }

    #[test]
    fn jittered_stays_within_one_quarter_of_base() {
        let base = Duration::from_secs(1);
        let cap = base + Duration::from_millis(250);
        let entropy = OsEntropy;
        (0..50).for_each(|_| {
            let j = jittered(base, &entropy);
            assert!(j >= base, "jitter must not undershoot");
            assert!(j <= cap, "jitter must not exceed +25%, got {:?}", j);
        });
    }

    #[tokio::test]
    async fn explicit_subject_did_skips_normalization() {
        let (store, claims, cov, resolver) = fresh();
        let star: HydrantFrame = parse_frame(json!({
            "id": 1,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:olaren",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.feed.star",
                "rkey": "abcabcabcabcz",
                "action": "create",
                "record": {
                    "$type": "org.tangled.feed.star",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"}
                }
            }
        }));
        handle_frame(
            star,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        let key = bobbin_types::ids::EdgeKey::new(
            Nsid::new_static("org.tangled.feed.star").unwrap(),
            did_subj("did:plc:abalone"),
        );
        assert_eq!(store.count(&key), 1);
    }

    fn ticket_frame(repo: &str, rkey: &str) -> HydrantFrame {
        parse_frame(json!({
            "id": 1,
            "type": "record",
            "record": {
                "live": false,
                "did": repo,
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.track.ticket",
                "rkey": rkey,
                "action": "create",
                "record": {
                    "$type": "org.tangled.track.ticket",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "title": { "$type": "org.tangled.markup.markdown#inline", "text": "bug" },
                    "state": "open"
                }
            }
        }))
    }

    #[tokio::test]
    async fn ticket_keys_on_its_repo_with_its_own_state() {
        let (store, claims, cov, resolver) = fresh();
        handle_frame(
            ticket_frame("did:plc:abalone", "1"),
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        let key = bobbin_types::ids::EdgeKey::new(
            Nsid::new_static(bobbin_types::edges::TICKET_ISSUE_KIND).unwrap(),
            did_subj("did:plc:abalone"),
        );
        assert_eq!(store.count(&key), 1);
        assert_eq!(
            store
                .count_ticket_state(&key, TicketStateKind::Open)
                .count
                .get(),
            1,
            "hydrant ingest materializes the ticket's state",
        );
    }

    #[derive(Default)]
    struct RecordingSearchSink {
        docs: tokio::sync::Mutex<Vec<bobbin_types::search::SearchDoc>>,
    }

    impl SearchSink for RecordingSearchSink {
        async fn upsert(&self, doc: bobbin_types::search::SearchDoc) {
            self.docs.lock().await.push(doc);
        }
        async fn remove(&self, _uri: &AtUri<DefaultStr>) {}
    }

    #[tokio::test]
    async fn search_index_keys_tickets_on_their_repo() {
        let (store, claims, cov, resolver) = fresh();
        let search = RecordingSearchSink::default();
        handle_frame(
            ticket_frame("did:plc:abalone", "1"),
            &store,
            &claims,
            &cov,
            &search,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        let docs = search.docs.lock().await;
        assert_eq!(docs.len(), 1, "ticket should produce one search doc");
        assert_eq!(
            docs[0].repo,
            Some(Did::new_owned("did:plc:abalone").unwrap())
        );
    }

    #[tokio::test]
    async fn manifest_lists_under_its_owner_once_declared() {
        let (store, claims, cov, resolver) = fresh();
        let key = bobbin_types::ids::EdgeKey::new(
            Nsid::new_static("org.tangled.repo.manifest").unwrap(),
            did_subj("did:plc:nel"),
        );
        handle_frame(
            manifest_frame("did:plc:abalone", json!({})),
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert!(
            store.sources_for(&key).is_empty(),
            "nobody declared the repo yet"
        );
        handle_frame(
            declaration_frame("did:plc:nel", "abalone", "did:plc:abalone"),
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        let owner = Did::new_owned("did:plc:nel").unwrap();
        let ident =
            bobbin_types::ids::RepoIdent::new(owner.clone(), Rkey::new_owned("abalone").unwrap());
        assert_eq!(
            resolver.lookup_by_name(&owner, "abalone").await,
            Some(ident.clone())
        );
        assert_eq!(
            resolver
                .lookup_by_repo_did(&Did::new_owned("did:plc:abalone").unwrap())
                .await,
            Some(ident),
        );
        assert_eq!(
            store.sources_for(&key),
            vec![AtUri::new_owned("at://did:plc:abalone/org.tangled.repo.manifest/self").unwrap()],
            "the repo lists under its declared owner, not the repo account",
        );
    }

    fn declaration_frame(owner: &str, slug: &str, repo: &str) -> HydrantFrame {
        parse_frame(json!({
            "id": 2,
            "type": "record",
            "record": {
                "live": false,
                "did": owner,
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.repo.declaration",
                "rkey": slug,
                "action": "create",
                "record": {
                    "$type": "org.tangled.repo.declaration",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "repo": repo
                }
            }
        }))
    }

    #[tokio::test]
    async fn renamed_manifest_hides_until_the_new_owner_declares_it() {
        let (store, claims, cov, resolver) = fresh();
        macro_rules! feed {
            ($id:expr, $frame:expr) => {{
                let mut frame = $frame;
                frame.id = $id;
                handle_frame(
                    frame,
                    &store,
                    &claims,
                    &cov,
                    &NoopSearchSink,
                    &NoopRecordStore,
                    &resolver,
                    &sys_clock(),
                    now(),
                )
                .await
            }};
        }
        let manifest =
            AtUri::new_owned("at://did:plc:abalone/org.tangled.repo.manifest/self").unwrap();
        let listed = |subject: SubjectRef| {
            store.sources_for(&bobbin_types::ids::EdgeKey::new(
                Nsid::new_static("org.tangled.repo.manifest").unwrap(),
                subject,
            ))
        };

        feed!(1, manifest_frame("did:plc:abalone", json!({})));
        feed!(
            2,
            declaration_frame("did:plc:nel", "abalone", "did:plc:abalone")
        );
        assert_eq!(listed(did_subj("did:plc:nel")), vec![manifest.clone()]);
        assert_eq!(
            store.lookup_source(&at("at://did:plc:nel/org.tangled.repo.declaration/abalone")),
            None,
        );

        feed!(
            3,
            manifest_frame(
                "did:plc:abalone",
                json!({ "declaration": { "owner": "did:plc:bob", "name": "bar" } }),
            )
        );
        assert!(listed(did_subj("did:plc:nel")).is_empty());
        assert!(listed(did_subj("did:plc:bob")).is_empty());
        assert!(listed(SubjectRef::Global).is_empty());
        assert_eq!(
            claims.repo_by_name(&Did::new_owned("did:plc:nel").unwrap(), "abalone"),
            None
        );

        feed!(
            4,
            declaration_frame("did:plc:bob", "bar", "did:plc:abalone")
        );
        assert!(listed(did_subj("did:plc:nel")).is_empty());
        assert_eq!(listed(did_subj("did:plc:bob")), vec![manifest.clone()]);
        assert_eq!(listed(SubjectRef::Global), vec![manifest.clone()]);
        assert_eq!(
            claims
                .repo_by_name(&Did::new_owned("did:plc:bob").unwrap(), "bar")
                .as_deref(),
            Some("did:plc:abalone")
        );

        // the old owner cleaning up their stale declaration leaves the repo alone
        feed!(
            5,
            parse_frame(json!({
                "id": 5,
                "type": "record",
                "record": {
                    "live": false,
                    "did": "did:plc:nel",
                    "rev": fresh_tid().as_str(),
                    "collection": "org.tangled.repo.declaration",
                    "rkey": "abalone",
                    "action": "delete"
                }
            }))
        );
        assert_eq!(listed(did_subj("did:plc:bob")), vec![manifest]);
    }

    #[tokio::test]
    async fn org_collaborator_indexes_without_attestation() {
        let (store, claims, cov, resolver) = fresh();
        let frame = parse_frame(json!({
            "id": 1,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:abalone",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.graph.collaborator",
                "rkey": "did:plc:nel",
                "action": "create",
                "record": {
                    "$type": "org.tangled.graph.collaborator",
                    "createdAt": "2026-05-01T00:00:00Z"
                }
            }
        }));
        handle_frame(
            frame,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        let by = bobbin_types::ids::EdgeKey::new(
            Nsid::new_static("org.tangled.graph.collaborator.by").unwrap(),
            did_subj("did:plc:nel"),
        );
        assert_eq!(store.count(&by), 1);
    }

    fn manifest_frame(repo: &str, extra: serde_json::Value) -> HydrantFrame {
        let mut record = json!({
            "$type": "org.tangled.repo.manifest",
            "createdAt": "2026-05-01T00:00:00Z",
            "declaration": { "owner": "did:plc:nel", "name": "abalone" }
        });
        record
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        parse_frame(json!({
            "id": 1,
            "type": "record",
            "record": {
                "live": false,
                "did": repo,
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.repo.manifest",
                "rkey": "self",
                "action": "create",
                "record": record
            }
        }))
    }

    #[tokio::test]
    async fn fork_record_edges_against_its_source() {
        let (store, claims, cov, resolver) = fresh();
        handle_frame(
            manifest_frame(
                "did:plc:olaren",
                json!({ "source": { "$type": "org.tangled.repo.defs#sourceTangled", "did": "did:plc:abalone" } }),
            ),
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        handle_frame(
            declaration_frame("did:plc:nel", "abalone", "did:plc:olaren"),
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        let key = bobbin_types::ids::EdgeKey::new(
            Nsid::new_static(bobbin_types::edges::REPO_SOURCE_EDGE_KIND).unwrap(),
            did_subj("did:plc:abalone"),
        );
        assert_eq!(store.count(&key), 1);
    }

    #[tokio::test]
    async fn delete_repo_record_evicts_resolver_cache() {
        let (store, claims, cov, resolver) = fresh();
        let owner = Did::new_owned("did:plc:nel").unwrap();
        let rkey = Rkey::new_owned("abalone").unwrap();
        handle_frame(
            manifest_frame("did:plc:abalone", json!({})),
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert!(
            resolver.cached_resolution(&owner, &rkey).await.is_some(),
            "observe must seed the cache",
        );
        let delete: HydrantFrame = parse_frame(json!({
            "id": 2,
            "type": "record",
            "record": {
                "live": false,
                "did": "did:plc:abalone",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.repo.manifest",
                "rkey": "self",
                "action": "delete"
            }
        }));
        handle_frame(
            delete,
            &store,
            &claims,
            &cov,
            &NoopSearchSink,
            &NoopRecordStore,
            &resolver,
            &sys_clock(),
            now(),
        )
        .await;
        assert!(
            resolver.cached_resolution(&owner, &rkey).await.is_none(),
            "deleting the manifest must clear the resolver cache so future observes are not blocked by a stale Authoritative entry",
        );
        assert_eq!(
            resolver.lookup_by_name(&owner, "abalone").await,
            None,
            "a deleted repo must stop answering on its url",
        );
    }

    #[tokio::test]
    async fn cancel_short_circuits_a_hung_ws_connect() {
        let _listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind sink listener");
        let port = _listener.local_addr().expect("local addr").port();
        let cfg =
            IngestConfig::new(Url::parse(&format!("ws://127.0.0.1:{port}")).expect("hydrant url"));
        let cancel = CancellationToken::new();
        let runtime = fresh_runtime(cancel.clone());
        let task = tokio::spawn(async move { run(cfg, runtime).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel();
        let outcome = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("cancel must short-circuit the hung ws connect");
        assert!(matches!(outcome, Ok(Ok(()))), "got {outcome:?}");
    }

    #[tokio::test]
    async fn run_session_returns_after_remote_close_when_outer_cancel_unfired() {
        let cfg = IngestConfig::new(Url::parse("ws://127.0.0.1:1").unwrap());
        let cancel = CancellationToken::new();
        let mut runtime = fresh_runtime(cancel.clone());
        runtime.ws = ScriptedWs::dialing(WsConn {
            sink: Box::new(OkSink),
            stream: Box::new(ScriptedWsStream {
                messages: VecDeque::from([Ok(WsMessage::Close {
                    code: 1000,
                    reason: "bye".to_owned(),
                })]),
            }),
        });

        let res = tokio::time::timeout(
            Duration::from_secs(3),
            run_session(
                &cfg,
                HydrantCursor::new(0),
                None,
                None,
                CONNECT_TIMEOUT,
                &runtime,
                &FrameCounter::default(),
            ),
        )
        .await;
        assert!(
            res.is_ok(),
            "run_session must return after a remote Close even when outer cancel never fires - regression for a session-scoped task hanging on the parent token",
        );
    }

    struct HangingSink;
    impl bobbin_runtime::WsSink for HangingSink {
        fn send<'a>(&'a mut self, _: WsMessage) -> bobbin_runtime::WsSendFuture<'a> {
            Box::pin(std::future::pending())
        }
    }

    #[tokio::test(start_paused = true)]
    async fn timed_send_surfaces_send_timeout_when_sink_pends_forever() {
        let mut sink: Box<dyn bobbin_runtime::WsSink> = Box::new(HangingSink);
        let task =
            tokio::spawn(async move { timed_send(&mut sink, WsMessage::Ping(Bytes::new())).await });
        tokio::time::advance(SEND_TIMEOUT + Duration::from_secs(1)).await;
        let result = task.await.expect("task panicked");
        match result {
            Err(IngestError::SendTimeout(d)) => assert_eq!(d, SEND_TIMEOUT),
            other => panic!(
                "expected SendTimeout, got {other:?}. A bare ws_sink.send.await would hang forever on a half-dead socket and starve the writer's pong-deadline arm",
            ),
        }
    }

    struct OkSink;
    impl bobbin_runtime::WsSink for OkSink {
        fn send<'a>(&'a mut self, _: WsMessage) -> bobbin_runtime::WsSendFuture<'a> {
            Box::pin(async move { Ok(()) })
        }
    }

    #[tokio::test]
    async fn timed_send_returns_ok_when_sink_succeeds_promptly() {
        let mut sink: Box<dyn bobbin_runtime::WsSink> = Box::new(OkSink);
        let result = timed_send(&mut sink, WsMessage::Ping(Bytes::new())).await;
        assert!(matches!(result, Ok(())), "got {result:?}");
    }

    #[test]
    fn classify_error_frame_with_id_dispatches_as_error_not_unknown_kind() {
        let text = r#"{"id":42,"type":"error","error":"ConsumerTooSlow","message":"slow"}"#;
        match classify_text_frame(text) {
            Err(IngestError::ConsumerTooSlow { message }) => assert_eq!(message, "slow"),
            other => panic!(
                "type=\"error\" must dispatch to the error path even when id is present, got: {other:?}"
            ),
        }
    }

    #[tokio::test]
    async fn buffered_pipeline_preserves_cursor_order_under_resolve_latency_skew() {
        use bobbin_record_lru::RecordStore;
        use bobbin_types::record::RecordBody;
        use std::sync::Mutex;

        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/xrpc/com.atproto.repo.getRecord"))
            .respond_with(
                wiremock::ResponseTemplate::new(404).set_delay(Duration::from_millis(150)),
            )
            .mount(&server)
            .await;

        let client = bobbin_slingshot_client::SlingshotClient::with_default_http(
            Url::parse(&server.uri()).unwrap(),
        )
        .unwrap();
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let resolver = Arc::new(RepoIdResolver::with_slingshot(
            client,
            clock.clone(),
            RuntimeHasher::default(),
        ));

        let owner = Did::new_owned("did:plc:nel").unwrap();
        let abalone = Did::new_owned("did:plc:abalone").unwrap();
        let fast_rkeys: [Rkey<DefaultStr>; 2] = [rkey("fastrkeyaa01"), rkey("fastrkeyaa02")];
        let slow_rkeys: [Rkey<DefaultStr>; 2] = [rkey("slowrkeyaa01"), rkey("slowrkeyaa02")];
        for r in &fast_rkeys {
            resolver
                .observe(
                    owner.clone(),
                    r.clone(),
                    Some(abalone.clone()),
                    None,
                    &Datetime::raw_str("2026-05-01T00:00:00Z"),
                )
                .await;
        }

        #[derive(Default)]
        struct Capturing {
            urls: Mutex<Vec<AtUri<DefaultStr>>>,
        }
        impl RecordStore for Capturing {
            fn get(&self, _uri: &AtUri<DefaultStr>) -> Option<Arc<RecordBody>> {
                None
            }
            fn put(&self, uri: AtUri<DefaultStr>, _body: Arc<RecordBody>) {
                self.urls.lock().unwrap().push(uri);
            }
            fn remove(&self, _uri: &AtUri<DefaultStr>) {}
            fn remove_repo(&self, _did: &Did<DefaultStr>) {}
        }
        let capturing = Arc::new(Capturing::default());

        let runtime: IngestRuntime<NoopSearchSink> = IngestRuntime {
            store: Arc::new(EdgeStore::new(RuntimeHasher::default())),
            claims: Arc::new(ClaimIndex::new()),
            coverage: Arc::new(CoverageWatch::new()),
            search: Arc::new(NoopSearchSink),
            records: capturing.clone() as Arc<dyn RecordStore>,
            resolver,
            identity: Arc::new(IdentityResolver::detached(RuntimeHasher::default())),
            clock,
            entropy: Arc::new(OsEntropy),
            stream_health: Arc::new(StreamHealth::new()),
            ws: ScriptedWs::undialed(),
            hydrant: None,
            cancel: CancellationToken::new(),
            disconnects: None,
            warming_shadow: None,
            warming_buffer: None,
            settlements: None,
            on_repo_claimed: None,
            on_account_deleted: None,
            analytics: None,
            ticket_authorship: None,
            identity_wait: None,
            heads: None,
            avatars: None,
            validation: Validation::default(),
        };

        let parallelism = 4usize;
        let (frame_tx, frame_rx) = tokio::sync::mpsc::channel::<HydrantFrame>(64);
        let pipeline_rt = runtime.clone();
        let pipeline = tokio::spawn(async move {
            let prep_rt = pipeline_rt.clone();
            let resolve_rt = pipeline_rt.clone();
            let commit_rt = pipeline_rt;
            ReceiverStream::new(frame_rx)
                .then(move |frame| prep_stage(frame, prep_rt.clone()))
                .map(move |staged| resolve_stage(staged, resolve_rt.clone(), None))
                .buffered(parallelism)
                .for_each(move |staged| commit_stage(staged, commit_rt.clone(), parallelism, None))
                .await;
        });

        let mk = |id: u64, idx: u64, repo_rkey: &Rkey<DefaultStr>| -> HydrantFrame {
            parse_frame(json!({
                "id": id,
                "type": "record",
                "record": {
                    "live": false,
                    "did": "did:plc:olaren",
                    "rev": fresh_tid().as_str(),
                    "collection": "org.tangled.feed.star",
                    "rkey": format!("starrkeya{idx:04}"),
                    "action": "create",
                    "cid": VALID_CID,
                    "record": {
                        "$type": "org.tangled.feed.star",
                        "createdAt": "2026-05-01T00:00:00Z",
                        "subject": {
                            "$type": "org.tangled.feed.star#record",
                            "record": {
                                "uri": format!("at://did:plc:nel/sh.tangled.repo/{}", repo_rkey.as_ref()),
                                "cid": VALID_CID,
                            },
                        },
                    }
                }
            }))
        };

        frame_tx.send(mk(1, 1, &slow_rkeys[0])).await.unwrap();
        frame_tx.send(mk(2, 2, &fast_rkeys[0])).await.unwrap();
        frame_tx.send(mk(3, 3, &slow_rkeys[1])).await.unwrap();
        frame_tx.send(mk(4, 4, &fast_rkeys[1])).await.unwrap();
        drop(frame_tx);

        pipeline.await.unwrap();

        let captured = capturing.urls.lock().unwrap();
        let rkeys: Vec<String> = captured
            .iter()
            .filter_map(|uri| uri.rkey().map(|r| r.as_ref().to_owned()))
            .collect();
        assert_eq!(
            rkeys,
            vec![
                "starrkeya0001".to_owned(),
                "starrkeya0002".to_owned(),
                "starrkeya0003".to_owned(),
                "starrkeya0004".to_owned(),
            ],
            "buffered(N) must preserve cursor order even when resolves complete out of order, with ~150ms slow vs cache-hit fast as the latency skew here",
        );
        assert_eq!(runtime.coverage.snapshot().last_cursor().raw(), 4);
    }

    fn settling_runtime(watch: &Arc<Settlements>) -> IngestRuntime<NoopSearchSink> {
        IngestRuntime {
            settlements: Some(watch.clone()),
            analytics: None,
            ticket_authorship: None,
            identity_wait: None,
            heads: None,
            avatars: None,
            validation: Validation::default(),
            ..fresh_runtime(CancellationToken::new())
        }
    }

    async fn run_stages(frame: HydrantFrame, rt: &IngestRuntime<NoopSearchSink>) {
        let staged = prep_stage(frame, rt.clone()).await;
        let staged = claim_stage(staged, rt.clone()).await;
        let staged = resolve_stage(staged, rt.clone(), None).await;
        commit_stage(staged, rt.clone(), 1, None).await;
    }

    #[tokio::test]
    async fn public_claim_notifies_after_indexing_in_either_arrival_order() {
        let owner = Did::new_owned("did:plc:nel").unwrap();
        let repo = Did::new_owned("did:plc:abalone").unwrap();
        for manifest_first in [false, true] {
            let mut runtime = fresh_runtime(CancellationToken::new());
            let claims = runtime.claims.clone();
            let claimed = Arc::new(std::sync::Mutex::new(Vec::new()));
            let heard = claimed.clone();
            let owner = owner.clone();
            runtime.on_repo_claimed = Some(Arc::new(move |did| {
                assert_eq!(claims.repo_by_name(&owner, "abalone").as_ref(), Some(did));
                heard.lock().unwrap().push(did.clone());
            }));
            let manifest = manifest_frame("did:plc:abalone", json!({ "visibility": "public" }));
            let declaration = declaration_frame("did:plc:nel", "abalone", "did:plc:abalone");
            let [mut first, mut second] = if manifest_first {
                [manifest, declaration]
            } else {
                [declaration, manifest]
            };
            first.id = 1;
            second.id = 2;
            run_stages(first, &runtime).await;
            assert!(claimed.lock().unwrap().is_empty());
            run_stages(second, &runtime).await;
            assert_eq!(*claimed.lock().unwrap(), std::slice::from_ref(&repo));
        }
    }

    #[tokio::test]
    async fn only_a_deleted_account_reaches_the_account_deleted_hook() {
        let mut runtime = fresh_runtime(CancellationToken::new());
        let deleted = Arc::new(std::sync::Mutex::new(Vec::new()));
        let heard = deleted.clone();
        runtime.on_account_deleted = Some(Arc::new(move |did| {
            heard.lock().unwrap().push(did.clone());
        }));
        let statuses = [
            (true, None),
            (false, Some("deactivated")),
            (false, Some("takendown")),
            (false, Some("deleted")),
        ];
        for (id, (active, status)) in statuses.into_iter().enumerate() {
            let frame = parse_frame(json!({
                "id": id + 1,
                "type": "account",
                "account": {"did": "did:plc:nel", "active": active, "status": status}
            }));
            run_stages(frame, &runtime).await;
        }
        assert_eq!(
            *deleted.lock().unwrap(),
            [Did::new_static("did:plc:nel").unwrap()]
        );
    }

    fn published(watch: &Arc<Settlements>, uri: &str) -> Option<RecordOutcome> {
        match watch.watch(&AtUri::new_owned(uri).unwrap(), None) {
            bobbin_edge_index::Watch::Settled(s) => Some(s.outcome),
            bobbin_edge_index::Watch::Waiting(..) => None,
        }
    }

    fn star_frame(collection: &str, action: &str, body: serde_json::Value) -> HydrantFrame {
        parse_frame(json!({
            "id": 1,
            "type": "record",
            "record": {
                "live": true,
                "did": "did:plc:nel",
                "rev": fresh_tid().as_str(),
                "collection": collection,
                "rkey": "abcabcabcabcz",
                "action": action,
                "cid": VALID_CID,
                "record": body,
            }
        }))
    }

    const STAR_URI: &str = "at://did:plc:nel/org.tangled.feed.star/abcabcabcabcz";

    #[tokio::test]
    async fn an_indexed_record_is_published_as_indexed() {
        let watch = Arc::new(Settlements::new());
        let rt = settling_runtime(&watch);
        let frame = star_frame(
            "org.tangled.feed.star",
            "create",
            json!({
                "$type": "org.tangled.feed.star",
                "createdAt": "2026-05-01T00:00:00Z",
                "subject": {"$type": "org.tangled.feed.star#repo", "identity": "did:plc:abalone"},
            }),
        );
        run_stages(frame, &rt).await;
        assert_eq!(published(&watch, STAR_URI), Some(RecordOutcome::Indexed));
    }

    #[tokio::test]
    async fn a_deleted_record_is_published_as_deleted() {
        let watch = Arc::new(Settlements::new());
        let rt = settling_runtime(&watch);
        let frame = star_frame("org.tangled.feed.star", "delete", json!(null));
        run_stages(frame, &rt).await;
        assert_eq!(published(&watch, STAR_URI), Some(RecordOutcome::Deleted));
    }

    #[tokio::test]
    async fn a_collection_bobbin_does_not_index_is_published_as_rejected() {
        let watch = Arc::new(Settlements::new());
        let rt = settling_runtime(&watch);
        let frame = star_frame(
            "sh.tangled.nonsense",
            "create",
            json!({"$type": "sh.tangled.nonsense"}),
        );
        run_stages(frame, &rt).await;
        let got = published(&watch, "at://did:plc:nel/sh.tangled.nonsense/abcabcabcabcz")
            .expect("published");
        assert_eq!(got.rejection(), Some(Rejection::UnknownCollection));
        assert_eq!(got.detail(), Some("sh.tangled.nonsense"));
    }

    #[tokio::test]
    async fn a_record_that_will_not_decode_is_published_as_rejected() {
        let watch = Arc::new(Settlements::new());
        let rt = settling_runtime(&watch);
        let frame = star_frame(
            "org.tangled.feed.star",
            "create",
            json!({"$type": "org.tangled.feed.star", "subject": 17}),
        );
        run_stages(frame, &rt).await;
        let got = published(&watch, STAR_URI).expect("published");
        assert_eq!(got.rejection(), Some(Rejection::Undecodable));
        // the writer gets the bad value back and what was expected there
        let detail = got.detail().unwrap_or_default();
        assert!(detail.contains("17"), "detail was {detail:?}");
        assert!(detail.contains("StarSubject"), "detail was {detail:?}");
    }

    #[tokio::test]
    async fn a_comment_past_the_lexicon_limit_is_published_as_invalid() {
        const COMMENT_URI: &str = "at://did:plc:nel/org.tangled.feed.comment/abcabcabcabcz";
        let comment = |text: String| {
            star_frame(
                "org.tangled.feed.comment",
                "create",
                json!({
                    "$type": "org.tangled.feed.comment",
                    "subject": {
                        "uri": "at://did:plc:nel/org.tangled.track.ticket/abcabcabcabcy",
                        "cid": VALID_CID,
                    },
                    "body": { "$type": "org.tangled.markup.markdown", "text": text },
                    "createdAt": "2026-05-01T00:00:00Z",
                }),
            )
        };
        let watch = Arc::new(Settlements::new());
        let rt = settling_runtime(&watch);
        run_stages(comment("a".repeat(65_536)), &rt).await;
        let got = published(&watch, COMMENT_URI).expect("published");
        assert_eq!(
            got.rejection(),
            None,
            "a comment at the limit indexes: {got:?}"
        );

        let watch = Arc::new(Settlements::new());
        let rt = settling_runtime(&watch);
        run_stages(comment("a".repeat(65_537)), &rt).await;
        let got = published(&watch, COMMENT_URI).expect("published");
        assert_eq!(got.rejection(), Some(Rejection::Invalid));
        let detail = got.detail().unwrap_or_default();
        assert!(detail.contains("65537"), "detail was {detail:?}");
    }

    #[tokio::test]
    async fn validation_decides_what_happens_to_a_record_past_its_limits() {
        const REACTION_URI: &str = "at://did:plc:nel/org.tangled.feed.reaction/abcabcabcabcz";
        let reaction = || {
            star_frame(
                "org.tangled.feed.reaction",
                "create",
                json!({
                    "$type": "org.tangled.feed.reaction",
                    "subject": {
                        "uri": "at://did:plc:nel/org.tangled.track.ticket/abcabcabcabcy",
                        "cid": VALID_CID,
                    },
                    "reaction": "👍👍",
                    "createdAt": "2026-05-01T00:00:00Z",
                }),
            )
        };
        for (validation, rejection) in [
            (Validation::Enforce, Some(Rejection::Invalid)),
            (Validation::Log, None),
            (Validation::Off, None),
        ] {
            let watch = Arc::new(Settlements::new());
            let rt = IngestRuntime {
                validation,
                ..settling_runtime(&watch)
            };
            run_stages(reaction(), &rt).await;
            let got = published(&watch, REACTION_URI).expect("published");
            assert_eq!(got.rejection(), rejection, "{validation:?}");
        }
    }

    // bobbin never sees these, so a writer waiting on one has to be told no by
    // the endpoint rather than left hanging
    #[tokio::test]
    async fn a_foreign_collection_publishes_nothing() {
        let watch = Arc::new(Settlements::new());
        let rt = settling_runtime(&watch);
        let frame = star_frame(
            "app.bsky.feed.post",
            "create",
            json!({"$type": "app.bsky.feed.post", "text": "hi"}),
        );
        run_stages(frame, &rt).await;
        assert_eq!(
            published(&watch, "at://did:plc:nel/app.bsky.feed.post/abcabcabcabcz"),
            None,
        );
    }

    // a parked record is not visible yet, so it must not claim to be indexed
    // until its deps land
    #[tokio::test]
    async fn a_parked_record_publishes_nothing_until_it_drains() {
        let watch = Arc::new(Settlements::new());
        let buffer = Arc::new(WarmingBuffer::new(RuntimeHasher::default()));
        let rt = IngestRuntime {
            warming_buffer: Some(buffer),
            records: Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
            ..settling_runtime(&watch)
        };
        let frame = star_frame(
            "org.tangled.feed.star",
            "create",
            json!({
                "$type": "org.tangled.feed.star",
                "createdAt": "2026-05-01T00:00:00Z",
                "subject": {
                    "$type": "org.tangled.feed.star#record",
                    "record": {
                        "uri": "at://did:plc:olaren/sh.tangled.repo/reporkeyabcde",
                        "cid": VALID_CID,
                    },
                },
            }),
        );
        let raw = frame
            .record
            .as_ref()
            .unwrap()
            .record
            .as_ref()
            .unwrap()
            .get()
            .to_owned();
        run_stages(frame, &rt).await;
        assert_eq!(published(&watch, STAR_URI), None);
        assert!(rt.records.get(&at(STAR_URI)).is_none());

        let repo = parse_frame(json!({
            "id": 2,
            "type": "record",
            "record": {
                "live": true,
                "did": "did:plc:hydrant",
                "rev": fresh_tid().as_str(),
                "collection": "org.tangled.repo.manifest",
                "rkey": "self",
                "action": "create",
                "cid": VALID_CID,
                "record": {
                    "$type": "org.tangled.repo.manifest",
                    "createdAt": "2026-05-01T00:00:00Z",
                    "declaration": { "owner": "did:plc:olaren", "name": "reporkeyabcde" },
                }
            }
        }));
        run_stages(repo, &rt).await;
        assert_eq!(published(&watch, STAR_URI), Some(RecordOutcome::Indexed));
        let cached = rt.records.get(&at(STAR_URI)).unwrap();
        assert_eq!(cached.cid.as_ref(), VALID_CID);
        assert_eq!(cached.value.as_ref(), raw.as_bytes());
    }

    #[derive(Debug, PartialEq)]
    enum IndexOp {
        Upsert {
            uri: AtUri<DefaultStr>,
            author: Option<Did<DefaultStr>>,
            state: String,
        },
        Remove(AtUri<DefaultStr>),
    }

    #[derive(Default)]
    struct LedgerSink {
        ops: std::sync::Mutex<Vec<IndexOp>>,
    }

    impl LedgerSink {
        fn ops(&self) -> Vec<IndexOp> {
            std::mem::take(&mut *self.ops.lock().unwrap())
        }

        fn upserts(&self) -> usize {
            let ops = self.ops.lock().unwrap();
            ops.iter()
                .filter(|op| matches!(op, IndexOp::Upsert { .. }))
                .count()
        }
    }

    impl SearchSink for LedgerSink {
        async fn upsert(&self, doc: bobbin_types::search::SearchDoc) {
            self.ops.lock().unwrap().push(IndexOp::Upsert {
                uri: doc.uri,
                author: doc.author,
                state: doc.ticket.map(|t| t.state).unwrap_or_default(),
            });
        }

        async fn remove(&self, uri: &AtUri<DefaultStr>) {
            self.ops.lock().unwrap().push(IndexOp::Remove(uri.clone()));
        }
    }

    const TICKET_REPO: &str = "did:plc:abalone";
    const MAINTAINER: &str = "did:plc:maintainer";

    fn ticket_uri(rkey: &str) -> AtUri<DefaultStr> {
        AtUri::from_parts_owned(TICKET_REPO, "org.tangled.track.ticket", rkey).unwrap()
    }

    fn ticket_repo() -> Did<DefaultStr> {
        Did::new_static(TICKET_REPO).unwrap()
    }

    struct Frames {
        id: u64,
        live: bool,
        action: &'static str,
        editor: Option<&'static str>,
        state: &'static str,
    }

    impl Frames {
        fn backfilled_create(editor: &'static str) -> Self {
            Self {
                id: 1,
                live: false,
                action: "create",
                editor: Some(editor),
                state: "open",
            }
        }

        fn live_create(editor: &'static str) -> Self {
            Self {
                live: true,
                ..Self::backfilled_create(editor)
            }
        }

        fn update(editor: &'static str, state: &'static str) -> Self {
            Self {
                id: 2,
                live: true,
                action: "update",
                editor: Some(editor),
                state,
            }
        }

        fn frame(&self, rkey: &str) -> HydrantFrame {
            let mut record = json!({
                "$type": "org.tangled.track.ticket",
                "createdAt": "2026-05-01T00:00:00Z",
                "title": { "$type": "org.tangled.markup.markdown#inline", "text": "bug" },
                "state": self.state,
            });
            if let Some(editor) = self.editor {
                record["x-tngl-editor"] = json!(editor);
            }
            parse_frame(json!({
                "id": self.id,
                "type": "record",
                "record": {
                    "live": self.live,
                    "did": TICKET_REPO,
                    "rev": fresh_tid().as_str(),
                    "collection": "org.tangled.track.ticket",
                    "rkey": rkey,
                    "action": self.action,
                    "cid": VALID_CID,
                    "record": record,
                }
            }))
        }

        fn delete(id: u64) -> Self {
            Self {
                id,
                live: true,
                action: "delete",
                editor: None,
                state: "open",
            }
        }
    }

    struct Authored {
        rt: IngestRuntime<LedgerSink>,
        sink: Arc<LedgerSink>,
        authors: Arc<TicketAuthors>,
        mirror: MockServer,
    }

    fn origin_page(origins: &[(&str, &str)]) -> serde_json::Value {
        json!({
            "repo": TICKET_REPO,
            "collection": "org.tangled.track.ticket",
            "origins": origins
                .iter()
                .map(|(rkey, author)| json!({
                    "rkey": rkey,
                    "author": author,
                    "changeId": "abc",
                    "createdAt": "2026-05-01T00:00:00Z",
                }))
                .collect::<Vec<_>>(),
        })
    }

    impl Authored {
        async fn new(max_wait: Duration, max_held: usize) -> Self {
            let mirror = MockServer::start().await;
            let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
            let proxy = bobbin_knot_proxy::MirrorProxy::new(
                &Url::parse(&mirror.uri()).unwrap(),
                clock.clone(),
                RuntimeHasher::default(),
            )
            .unwrap();
            let authors = TicketAuthors::new(
                Some(Arc::new(proxy)),
                clock.clone(),
                RuntimeHasher::default(),
                bobbin_knot_proxy::FillConfig {
                    max_wait,
                    ..Default::default()
                },
            );
            let sink = Arc::new(LedgerSink::default());
            let fresh = fresh_runtime(CancellationToken::new());
            let rt = IngestRuntime {
                store: fresh.store.clone(),
                claims: fresh.claims,
                coverage: fresh.coverage,
                search: sink.clone(),
                records: fresh.records,
                resolver: fresh.resolver,
                identity: fresh.identity,
                clock: clock.clone(),
                entropy: fresh.entropy,
                stream_health: fresh.stream_health,
                ws: fresh.ws,
                hydrant: None,
                cancel: fresh.cancel,
                disconnects: None,
                warming_shadow: None,
                warming_buffer: None,
                settlements: None,
                on_repo_claimed: None,
                on_account_deleted: None,
                analytics: None,
                ticket_authorship: Some(TicketAuthorship::new(
                    authors.clone(),
                    fresh.store.clone(),
                    clock,
                    max_held,
                )),
                identity_wait: None,
                heads: None,
                avatars: None,
                validation: Validation::default(),
            };
            Self {
                rt,
                sink,
                authors,
                mirror,
            }
        }

        async fn mirror_answers(&self, response: ResponseTemplate) {
            Mock::given(method("GET"))
                .and(path("/xrpc/org.tangled.temp.repo.listRecordOrigins"))
                .respond_with(response)
                .mount(&self.mirror)
                .await;
        }

        async fn mirror_calls(&self) -> usize {
            self.mirror.received_requests().await.unwrap().len()
        }

        async fn feed(&self, rkey: &str, frames: Frames) {
            self.feed_at(frames.frame(rkey), None).await;
        }

        async fn feed_at(&self, frame: HydrantFrame, head: Option<HydrantCursor>) {
            let staged = prep_stage(frame, self.rt.clone()).await;
            let staged = claim_stage(staged, self.rt.clone()).await;
            let staged = resolve_stage(staged, self.rt.clone(), head).await;
            commit_stage(staged, self.rt.clone(), 1, head).await;
        }

        async fn wait_for_upserts(&self, count: usize) {
            tokio::time::timeout(Duration::from_secs(10), async {
                while self.sink.upserts() < count {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("the held docs never reached the index");
        }
    }

    fn listed_under(t: &Authored, author: &str) -> u64 {
        let key = bobbin_types::ids::EdgeKey::new(
            Nsid::new_static(bobbin_types::edges::TICKET_ISSUE_BY_KIND).unwrap(),
            did_subj(author),
        );
        t.rt.store.count(&key)
    }

    fn upsert(rkey: &str, author: &str, state: &str) -> IndexOp {
        IndexOp::Upsert {
            uri: ticket_uri(rkey),
            author: Some(Did::new_owned(author).unwrap()),
            state: state.to_owned(),
        }
    }

    #[tokio::test]
    async fn a_live_create_names_its_author_without_asking_the_mirror() {
        let t = Authored::new(Duration::from_secs(1), 100).await;
        t.feed("t1", Frames::live_create("did:plc:alice")).await;
        assert_eq!(t.sink.ops(), vec![upsert("t1", "did:plc:alice", "open")]);
        assert_eq!(
            t.authors.get(&ticket_uri("t1")).unwrap().as_ref(),
            "did:plc:alice"
        );
        assert_eq!(t.mirror_calls().await, 0);
        assert_eq!(listed_under(&t, "did:plc:alice"), 1);
        assert_eq!(listed_under(&t, TICKET_REPO), 0);
    }

    #[tokio::test]
    async fn a_maintainers_update_keeps_the_original_author_in_search() {
        let t = Authored::new(Duration::from_secs(1), 100).await;
        t.feed("t1", Frames::live_create("did:plc:alice")).await;
        t.feed("t1", Frames::update(MAINTAINER, "closed")).await;
        assert_eq!(
            t.sink.ops(),
            vec![
                upsert("t1", "did:plc:alice", "open"),
                upsert("t1", "did:plc:alice", "closed"),
            ]
        );
        assert_eq!(t.mirror_calls().await, 0);
        assert_eq!(listed_under(&t, "did:plc:alice"), 1);
        assert_eq!(listed_under(&t, MAINTAINER), 0, "the closer opened nothing");
    }

    #[tokio::test]
    async fn a_ticket_without_an_editor_is_authored_by_its_repo() {
        let t = Authored::new(Duration::from_secs(1), 100).await;
        let frames = Frames {
            editor: None,
            ..Frames::backfilled_create("unused")
        };
        t.feed("t1", frames).await;
        assert_eq!(t.sink.ops(), vec![upsert("t1", TICKET_REPO, "open")]);
        assert_eq!(
            t.mirror_calls().await,
            0,
            "nothing to fill for a pds ticket"
        );
        assert_eq!(listed_under(&t, TICKET_REPO), 1);
    }

    #[tokio::test]
    async fn backfilled_tickets_wait_for_one_fill_per_repo() {
        let t = Authored::new(Duration::from_secs(5), 100).await;
        t.mirror_answers(
            ResponseTemplate::new(200)
                .set_body_json(origin_page(&[
                    ("t1", "did:plc:alice"),
                    ("t2", "did:plc:bob"),
                ]))
                .set_delay(Duration::from_millis(200)),
        )
        .await;
        let flusher = spawn_author_flusher(&t.rt).unwrap();
        t.feed("t1", Frames::backfilled_create(MAINTAINER)).await;
        t.feed("t2", Frames::backfilled_create(MAINTAINER)).await;
        assert!(t.sink.ops().is_empty(), "held until the fill lands");
        assert_eq!(
            listed_under(&t, MAINTAINER),
            0,
            "never under a provisional author"
        );

        t.wait_for_upserts(2).await;
        let mut ops = t.sink.ops();
        ops.sort_by_key(|op| format!("{op:?}"));
        assert_eq!(
            ops,
            vec![
                upsert("t1", "did:plc:alice", "open"),
                upsert("t2", "did:plc:bob", "open"),
            ]
        );
        assert_eq!(t.mirror_calls().await, 1);
        assert_eq!(listed_under(&t, "did:plc:alice"), 1);
        assert_eq!(listed_under(&t, "did:plc:bob"), 1);
        assert_eq!(listed_under(&t, MAINTAINER), 0);
        flusher.abort();
    }

    #[tokio::test]
    async fn a_delete_unlists_the_ticket_from_its_author() {
        let t = Authored::new(Duration::from_secs(1), 100).await;
        t.feed("t1", Frames::live_create("did:plc:alice")).await;
        assert_eq!(listed_under(&t, "did:plc:alice"), 1);
        t.feed("t1", Frames::delete(2)).await;
        assert_eq!(listed_under(&t, "did:plc:alice"), 0);
    }

    #[tokio::test]
    async fn a_newer_version_replaces_the_held_doc() {
        let t = Authored::new(Duration::from_secs(5), 100).await;
        t.mirror_answers(
            ResponseTemplate::new(200)
                .set_body_json(origin_page(&[("t1", "did:plc:alice")]))
                .set_delay(Duration::from_millis(200)),
        )
        .await;
        let flusher = spawn_author_flusher(&t.rt).unwrap();
        t.feed("t1", Frames::backfilled_create(MAINTAINER)).await;
        t.feed("t1", Frames::update(MAINTAINER, "closed")).await;

        t.wait_for_upserts(1).await;
        assert_eq!(t.sink.ops(), vec![upsert("t1", "did:plc:alice", "closed")]);
        flusher.abort();
    }

    #[tokio::test]
    async fn a_version_indexed_straight_away_drops_the_stale_held_doc() {
        let t = Authored::new(Duration::from_secs(5), 100).await;
        t.mirror_answers(
            ResponseTemplate::new(200)
                .set_body_json(origin_page(&[("t1", "did:plc:alice")]))
                .set_delay(Duration::from_millis(300)),
        )
        .await;
        let flusher = spawn_author_flusher(&t.rt).unwrap();
        t.feed("t1", Frames::backfilled_create(MAINTAINER)).await;
        t.authors
            .remember(&ticket_uri("t1"), Did::new_owned("did:plc:alice").unwrap());
        t.feed("t1", Frames::update(MAINTAINER, "closed")).await;

        t.authors.wait(&ticket_repo(), Duration::from_secs(5)).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(t.sink.ops(), vec![upsert("t1", "did:plc:alice", "closed")]);
        flusher.abort();
    }

    #[tokio::test]
    async fn a_delete_drops_the_held_doc() {
        let t = Authored::new(Duration::from_secs(5), 100).await;
        t.mirror_answers(
            ResponseTemplate::new(200)
                .set_body_json(origin_page(&[("t1", "did:plc:alice")]))
                .set_delay(Duration::from_millis(200)),
        )
        .await;
        let flusher = spawn_author_flusher(&t.rt).unwrap();
        t.feed("t1", Frames::backfilled_create(MAINTAINER)).await;
        t.feed("t1", Frames::delete(2)).await;

        t.authors.wait(&ticket_repo(), Duration::from_secs(5)).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(t.sink.ops(), vec![IndexOp::Remove(ticket_uri("t1"))]);
        flusher.abort();
    }

    #[tokio::test]
    async fn a_failing_mirror_leaves_provisional_authors_after_the_wait() {
        let t = Authored::new(Duration::from_millis(500), 100).await;
        t.mirror_answers(ResponseTemplate::new(503)).await;
        let flusher = spawn_author_flusher(&t.rt).unwrap();
        t.feed("t1", Frames::backfilled_create(MAINTAINER)).await;
        assert!(t.sink.ops().is_empty());

        t.wait_for_upserts(1).await;
        assert_eq!(t.sink.ops(), vec![upsert("t1", MAINTAINER, "open")]);
        assert!(t.authors.get(&ticket_uri("t1")).is_none());
        assert_eq!(listed_under(&t, MAINTAINER), 1, "listed under its editor");
        flusher.abort();
    }

    #[tokio::test]
    async fn past_the_held_cap_a_provisional_doc_is_indexed_at_once() {
        let t = Authored::new(Duration::from_secs(5), 1).await;
        t.mirror_answers(
            ResponseTemplate::new(200)
                .set_body_json(origin_page(&[
                    ("t1", "did:plc:alice"),
                    ("t2", "did:plc:bob"),
                ]))
                .set_delay(Duration::from_millis(300)),
        )
        .await;
        t.feed("t1", Frames::backfilled_create(MAINTAINER)).await;
        t.feed("t2", Frames::backfilled_create(MAINTAINER)).await;
        assert_eq!(t.sink.ops(), vec![upsert("t2", MAINTAINER, "open")]);
        assert_eq!(
            listed_under(&t, MAINTAINER),
            1,
            "t2 under its editor, t1 still held"
        );
    }

    fn warming_head_frame(rkey: &str) -> HydrantFrame {
        Frames::backfilled_create(MAINTAINER).frame(rkey)
    }

    #[tokio::test]
    async fn promotion_waits_for_a_running_fill() {
        let t = Authored::new(Duration::from_secs(5), 100).await;
        t.mirror_answers(
            ResponseTemplate::new(200)
                .set_body_json(origin_page(&[("t1", "did:plc:alice")]))
                .set_delay(Duration::from_millis(300)),
        )
        .await;
        let flusher = spawn_author_flusher(&t.rt).unwrap();
        t.feed_at(warming_head_frame("t1"), Some(HydrantCursor::new(1)))
            .await;
        assert!(
            !t.rt.coverage.snapshot().is_ready(),
            "the replay reached the head but a fill is running"
        );

        let mut coverage = t.rt.coverage.subscribe();
        tokio::time::timeout(Duration::from_secs(10), coverage.wait_for(|c| c.is_ready()))
            .await
            .expect("coverage never promoted")
            .unwrap();
        assert_eq!(t.sink.ops(), vec![upsert("t1", "did:plc:alice", "open")]);
        flusher.abort();
    }

    #[tokio::test]
    async fn promotion_gives_up_after_the_wait() {
        let t = Authored::new(Duration::from_millis(600), 100).await;
        t.mirror_answers(ResponseTemplate::new(503)).await;
        let flusher = spawn_author_flusher(&t.rt).unwrap();
        t.feed_at(warming_head_frame("t1"), Some(HydrantCursor::new(1)))
            .await;
        assert!(!t.rt.coverage.snapshot().is_ready());

        let started = Instant::now();
        let mut coverage = t.rt.coverage.subscribe();
        tokio::time::timeout(Duration::from_secs(10), coverage.wait_for(|c| c.is_ready()))
            .await
            .expect("coverage never promoted")
            .unwrap();
        assert!(
            started.elapsed() >= Duration::from_millis(200),
            "retries ran first"
        );
        flusher.abort();
    }
}
