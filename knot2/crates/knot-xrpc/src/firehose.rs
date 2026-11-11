use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Query, State};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use cid::Cid;
use futures::{SinkExt, StreamExt};
use http::HeaderMap;
use jacquard_common::types::tid::Tid;
use knot_acl::{ReadGrant, Repos};
use knot_events::{
    BatchEnd, EventCursor, EventLog, LogReader, ReplayBounds, ReplayBytes, ReplayEvents, Replayed,
};
use knot_git::{GitError, RefUpdate, Repo};
use knot_index::{Index, PublicRepo, Resolved};
use knot_record::chain::{self, CommitChunk, Emit, MAX_COMMIT_BLOCKS_BYTES, Op, blocks_bytes};
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{
    AccountDid, Datetime, KnotId, Oid, PushOption, PushOptions, RefName, RepoDid, ServiceDid,
    UnixMicros, UnixSeconds, Visibility,
};
use serde::{Deserialize, Serialize};

use crate::XrpcState;
use crate::error::XrpcError;
use crate::notify::{NotifyQueue, WriteNotice};
use crate::out::datetime_of;
use Source::{Chains, Ring};

const DRAIN_BATCH: usize = 100;
const MAX_REPLAY_INDEX_FRAMES: usize = 100_000;
const META_REPLAY_SHARE: usize = MAX_REPLAY_INDEX_FRAMES / 2;
const DRAIN_BYTES: usize = 4 << 20;
const KEEPALIVE: Duration = Duration::from_secs(30);
const WRITE_DEADLINE: Duration = Duration::from_secs(10);
const TRY_AGAIN_LATER: u16 = 1013;
const MAX_PUSH_EDITS: usize = 200;
const MAX_PUSH_OPTIONS: usize = 10;

// the only place that picks a feed by visibility so private writes can't end up in the public log
pub fn feed_of<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    did: &RepoDid,
) -> Arc<dyn Feed> {
    // we can't unsend a frame so a repo we don't know yet stays off the public feed
    let visibility = if *did == state.knot_repo || knot_acl::publicly_readable(&state.index, did) {
        Visibility::Public
    } else {
        Visibility::Private
    };
    feed_for(&state.firehose, &state.notify, visibility)
}

pub(crate) fn feed_for<C: Clock>(
    log: &Arc<EventLog<C>>,
    notify: &Arc<NotifyQueue>,
    visibility: Visibility,
) -> Arc<dyn Feed> {
    match visibility {
        Visibility::Public => Arc::new(PublicFeed(Arc::clone(log))),
        Visibility::Private => Arc::new(PrivateFeed(Arc::clone(notify))),
    }
}

pub trait Feed: Send + Sync {
    fn emit<'a>(&'a self, did: &'a RepoDid, now: UnixSeconds) -> Box<dyn ChainEmit + 'a>;

    // identity and account frames have to go out before the first commit
    fn reserve_birth(&self) -> Birth;

    fn publish_sync(&self, did: &RepoDid, rev: &Tid, commit_bytes: &[u8], now: UnixSeconds);

    fn publish_push(
        &self,
        did: &RepoDid,
        pusher: &AccountDid,
        applied: &[RefUpdate],
        options: &PushOptions,
        signer: &dyn Signer,
        now: UnixSeconds,
    );

    // caller reads lease deadlines before deregistering drops them from the index
    fn publish_deleted(
        &self,
        did: &RepoDid,
        leased: Vec<(ServiceDid, UnixSeconds)>,
        now: UnixSeconds,
    );

    // counts as a publish because the tombstone goes on the firehose and answers getRepoStatus
    fn record_deletion(
        &self,
        meta: &Repo,
        did: &RepoDid,
        deleted_at: UnixMicros,
    ) -> Result<(), XrpcError>;
}

pub trait ChainEmit: Emit {
    fn finish(self: Box<Self>) -> Result<(), UnstampedFrames>;
}

pub struct PublicFeed<C>(Arc<EventLog<C>>);

impl<C: Clock> Feed for PublicFeed<C> {
    fn emit<'a>(&'a self, did: &'a RepoDid, now: UnixSeconds) -> Box<dyn ChainEmit + 'a> {
        Box::new(FirehoseEmit::new(&self.0, did, now))
    }

    fn reserve_birth(&self) -> Birth {
        Birth(Some((self.0.reserve(), self.0.reserve())))
    }

    fn publish_sync(&self, did: &RepoDid, rev: &Tid, commit_bytes: &[u8], now: UnixSeconds) {
        publish_sync(&self.0, did, rev, commit_bytes, now);
    }

    fn publish_push(
        &self,
        did: &RepoDid,
        pusher: &AccountDid,
        applied: &[RefUpdate],
        options: &PushOptions,
        signer: &dyn Signer,
        now: UnixSeconds,
    ) {
        publish_push(&self.0, did, pusher, applied, options, signer, now);
    }

    fn publish_deleted(
        &self,
        did: &RepoDid,
        _leased: Vec<(ServiceDid, UnixSeconds)>,
        now: UnixSeconds,
    ) {
        publish_deleted(&self.0, did, now);
    }

    fn record_deletion(
        &self,
        meta: &Repo,
        did: &RepoDid,
        deleted_at: UnixMicros,
    ) -> Result<(), XrpcError> {
        crate::plc::record_deletion(meta, did, deleted_at)
    }
}

pub struct PrivateFeed(Arc<NotifyQueue>);

impl Feed for PrivateFeed {
    fn emit<'a>(&'a self, did: &'a RepoDid, now: UnixSeconds) -> Box<dyn ChainEmit + 'a> {
        Box::new(PrivateEmit::new(did, now, &self.0))
    }

    fn reserve_birth(&self) -> Birth {
        Birth(None)
    }

    fn publish_sync(&self, _did: &RepoDid, _rev: &Tid, _commit_bytes: &[u8], _now: UnixSeconds) {}

    fn publish_push(
        &self,
        _did: &RepoDid,
        _pusher: &AccountDid,
        _applied: &[RefUpdate],
        _options: &PushOptions,
        _signer: &dyn Signer,
        _now: UnixSeconds,
    ) {
    }

    fn publish_deleted(
        &self,
        did: &RepoDid,
        leased: Vec<(ServiceDid, UnixSeconds)>,
        _now: UnixSeconds,
    ) {
        self.0.space_deleted(did, leased);
    }

    fn record_deletion(
        &self,
        _meta: &Repo,
        _did: &RepoDid,
        _deleted_at: UnixMicros,
    ) -> Result<(), XrpcError> {
        Ok(())
    }
}

pub struct Birth(Option<(knot_events::Reservation, knot_events::Reservation)>);

impl Birth {
    pub fn announce(self, did: &RepoDid, now: UnixSeconds) {
        if let Some((identity, account)) = self.0 {
            fulfill_identity(identity, did, now);
            fulfill_account(account, did, true, None, now);
        }
    }
}

// still frames every commit so the chain on disk matches a public repo's but nothing goes out
pub struct PrivateEmit<'a> {
    did: &'a RepoDid,
    now: UnixSeconds,
    last: Option<UnixMicros>,
    notify: &'a NotifyQueue,
}

impl<'a> PrivateEmit<'a> {
    pub(crate) fn new(did: &'a RepoDid, now: UnixSeconds, notify: &'a NotifyQueue) -> Self {
        Self {
            did,
            now,
            last: None,
            notify,
        }
    }
}

impl Emit for PrivateEmit<'_> {
    fn rev(&mut self, prev: Option<&Tid>) -> Tid {
        let floor = prev
            .map(|prev| UnixMicros::new(prev.timestamp()))
            .max(self.last);
        let wall = self.now.micros();
        let micros = floor.map_or(wall, |floor| wall.max(floor.next()));
        self.last = Some(micros);
        Tid::from_time(micros.get(), 0)
    }

    fn frame(&self, chunk: &CommitChunk) -> Option<Bytes> {
        let (commit, car) = commit_car(self.did, chunk)?;
        Some(commit_frame_of(
            self.did,
            chunk,
            commit,
            car,
            UnixMicros::new(chunk.rev.timestamp()),
            self.now,
        ))
    }

    fn committed(&mut self, chunk: &CommitChunk, frame: Option<Bytes>) {
        if frame.is_none() {
            return;
        }
        if let Some((_, car)) = commit_car(self.did, chunk) {
            self.notify
                .write(WriteNotice::of(self.did, chunk, Bytes::from(car)));
        }
    }
}

impl ChainEmit for PrivateEmit<'_> {
    fn finish(self: Box<Self>) -> Result<(), UnstampedFrames> {
        Ok(())
    }
}

pub struct FirehoseEmit<'a, C: Clock> {
    log: &'a EventLog<C>,
    did: &'a RepoDid,
    now: UnixSeconds,
    reserved: Vec<knot_events::Reservation>,
    frames: Vec<Option<Bytes>>,
}

impl<'a, C: Clock> FirehoseEmit<'a, C> {
    pub(crate) fn new(log: &'a EventLog<C>, did: &'a RepoDid, now: UnixSeconds) -> Self {
        Self {
            log,
            did,
            now,
            reserved: Vec::new(),
            frames: Vec::new(),
        }
    }

    pub fn finish(self) -> Result<(), UnstampedFrames> {
        let (stamped, framed) = (self.reserved.len(), self.frames.len());
        if stamped > framed {
            tracing::warn!(
                stamped,
                framed,
                "chain write stopped after stamping revisions it never committed, withdrawing their reservations, knot bug, please report"
            );
        }
        self.reserved
            .into_iter()
            .zip(self.frames)
            .for_each(|(reservation, frame)| match frame {
                Some(frame) => reservation.fulfill_frame(self.did, frame),
                None => drop(reservation),
            });
        if framed > stamped {
            return Err(UnstampedFrames { stamped, framed });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "chain write committed {framed} commits, but stamped only {stamped} revisions, frames past last stamp have no sequence number, and don't go out, knot bug, please report"
)]
pub struct UnstampedFrames {
    pub stamped: usize,
    pub framed: usize,
}

impl From<UnstampedFrames> for XrpcError {
    fn from(error: UnstampedFrames) -> Self {
        Self::internal(error.to_string())
    }
}

impl<C: Clock> ChainEmit for FirehoseEmit<'_, C> {
    fn finish(self: Box<Self>) -> Result<(), UnstampedFrames> {
        (*self).finish()
    }
}

impl<C: Clock> Emit for FirehoseEmit<'_, C> {
    fn rev(&mut self, prev: Option<&Tid>) -> Tid {
        if let Some(prev) = prev {
            self.log.raise_floor(UnixMicros::new(prev.timestamp()));
        }
        let reservation = self.log.reserve();
        let tid = Tid::from_time(reservation.micros().get(), 0);
        self.reserved.push(reservation);
        tid
    }

    fn frame(&self, chunk: &CommitChunk) -> Option<Bytes> {
        commit_frame(
            self.did,
            chunk,
            UnixMicros::new(chunk.rev.timestamp()),
            self.now,
        )
    }

    fn committed(&mut self, _chunk: &CommitChunk, frame: Option<Bytes>) {
        self.frames.push(frame);
    }
}
fn fulfill_identity(reservation: knot_events::Reservation, did: &RepoDid, now: UnixSeconds) {
    let seq = reservation.micros();
    fulfill(
        reservation,
        did,
        FrameKind::Identity,
        &IdentityMessage {
            seq,
            did: did.clone(),
            time: datetime_of(now),
        },
    );
}

fn fulfill_account(
    reservation: knot_events::Reservation,
    did: &RepoDid,
    active: bool,
    status: Option<&'static str>,
    now: UnixSeconds,
) {
    let seq = reservation.micros();
    fulfill(
        reservation,
        did,
        FrameKind::Account,
        &AccountMessage {
            seq,
            did: did.clone(),
            time: datetime_of(now),
            active,
            status,
        },
    );
}

fn publish_deleted<C: Clock>(log: &EventLog<C>, did: &RepoDid, now: UnixSeconds) {
    fulfill_account(
        log.reserve(),
        did,
        false,
        Some(crate::plc::STATUS_DELETED),
        now,
    );
}

pub(crate) fn account_deleted_frame(did: &RepoDid, deleted_at: UnixMicros) -> Bytes {
    frame(
        FrameKind::Account,
        &AccountMessage {
            seq: deleted_at,
            did: did.clone(),
            time: datetime_of(deleted_at.seconds()),
            active: false,
            status: Some(crate::plc::STATUS_DELETED),
        },
    )
}

fn publish_sync<C: Clock>(
    log: &EventLog<C>,
    did: &RepoDid,
    rev: &Tid,
    commit_bytes: &[u8],
    now: UnixSeconds,
) {
    let commit = match chain::commit_cid(commit_bytes) {
        Ok(cid) => (cid, Bytes::copy_from_slice(commit_bytes)),
        Err(error) => {
            tracing::error!(%error, did = did.as_str(), "missing cid skips the sync frame of the commit this knot signed");
            return;
        }
    };
    let car = knot_record::car_bytes(commit.0, &BTreeMap::from([commit]));
    let reservation = log.reserve();
    let seq = reservation.micros();
    fulfill(
        reservation,
        did,
        FrameKind::Sync,
        &SyncMessage {
            seq,
            did: did.clone(),
            rev: rev.clone(),
            blocks: car,
            time: datetime_of(now),
        },
    );
}

fn publish_push<C: Clock>(
    log: &EventLog<C>,
    did: &RepoDid,
    pusher: &AccountDid,
    applied: &[RefUpdate],
    options: &PushOptions,
    signer: &dyn Signer,
    now: UnixSeconds,
) {
    let options = options.as_slice();
    if applied.len() > MAX_PUSH_EDITS || options.len() > MAX_PUSH_OPTIONS {
        tracing::warn!(
            repo = did.as_str(),
            edits = applied.len(),
            options = options.len(),
            "a push overran what its event can carry, so the frame names only the refs and options that fit"
        );
    }
    let reservation = log.reserve();
    let seq = reservation.micros();
    let unsigned = UnsignedPushEventMessage {
        repo: did,
        pusher,
        edits: applied
            .iter()
            .take(MAX_PUSH_EDITS)
            .map(RefEdit::of)
            .collect(),
        time: datetime_of(now),
        options: (!options.is_empty()).then(|| options.iter().take(MAX_PUSH_OPTIONS).collect()),
    };
    let sig = signer.sign(&encode(&unsigned)).as_bytes().to_vec();
    fulfill(
        reservation,
        did,
        FrameKind::Push,
        &PushEventMessage {
            unsigned: &unsigned,
            seq,
            sig,
        },
    );
}

fn fulfill<M: Serialize>(
    reservation: knot_events::Reservation,
    did: &RepoDid,
    t: FrameKind,
    message: &M,
) {
    reservation.fulfill_frame(did, frame(t, message));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum FrameKind {
    #[serde(rename = "#commit")]
    Commit,
    #[serde(rename = "#sync")]
    Sync,
    #[serde(rename = "#identity")]
    Identity,
    #[serde(rename = "#account")]
    Account,
    #[serde(rename = "#info")]
    Info,
    #[serde(rename = "org.tangled.git.pushEvent")]
    Push,
}

#[derive(Debug, Clone, Copy)]
enum ErrorCode {
    FutureCursor,
}

impl ErrorCode {
    const fn as_str(self) -> &'static str {
        match self {
            Self::FutureCursor => "FutureCursor",
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum InfoCode {
    OutdatedCursor,
    AgedNonCommitCursor,
}

impl InfoCode {
    const fn as_str(self) -> &'static str {
        match self {
            Self::OutdatedCursor => "OutdatedCursor",
            Self::AgedNonCommitCursor => "AgedNonCommitCursor",
        }
    }
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Header {
    op: i64,
    t: FrameKind,
}

#[derive(Serialize)]
struct ErrorHeader {
    op: i64,
}

#[derive(Serialize)]
struct FrameError<'a> {
    error: &'static str,
    message: &'a str,
}

#[derive(Serialize)]
struct FrameInfo<'a> {
    name: &'static str,
    message: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum RepoAction {
    #[serde(rename = "create")]
    Create,
    #[serde(rename = "update")]
    Update,
    #[serde(rename = "delete")]
    Delete,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct RepoOp {
    pub(crate) action: RepoAction,
    pub(crate) path: String,
    pub(crate) cid: Option<Cid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) prev: Option<Cid>,
}
#[derive(Serialize, Deserialize)]
pub(crate) struct CommitMessage {
    pub(crate) seq: UnixMicros,
    rebase: bool,
    #[serde(rename = "tooBig")]
    too_big: bool,
    pub(crate) repo: RepoDid,
    pub(crate) commit: Cid,
    pub(crate) rev: Tid,
    since: Option<Tid>,
    #[serde(with = "serde_bytes")]
    pub(crate) blocks: Vec<u8>,
    pub(crate) ops: Vec<RepoOp>,
    blobs: Vec<Cid>,
    #[serde(rename = "prevData", skip_serializing_if = "Option::is_none")]
    prev_data: Option<Cid>,
    time: Datetime,
}

#[derive(Serialize)]
struct IdentityMessage {
    seq: UnixMicros,
    did: RepoDid,
    time: Datetime,
}

#[derive(Serialize)]
struct AccountMessage<'a> {
    seq: UnixMicros,
    did: RepoDid,
    time: Datetime,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'a str>,
}

#[derive(Serialize)]
struct SyncMessage {
    seq: UnixMicros,
    did: RepoDid,
    rev: Tid,
    #[serde(with = "serde_bytes")]
    blocks: Vec<u8>,
    time: Datetime,
}

#[derive(Serialize)]
struct RefEdit<'a> {
    name: &'a RefName,
    new: Option<&'a Oid>,
    old: Option<&'a Oid>,
}

impl<'a> RefEdit<'a> {
    fn of(update: &'a RefUpdate) -> Self {
        match update {
            RefUpdate::Create { name, new } => Self {
                name,
                new: Some(new),
                old: None,
            },
            RefUpdate::Update { name, old, new } => Self {
                name,
                new: Some(new),
                old: Some(old),
            },
            RefUpdate::Delete { name, old } => Self {
                name,
                new: None,
                old: Some(old),
            },
        }
    }
}

#[derive(Serialize)]
struct UnsignedPushEventMessage<'a> {
    repo: &'a RepoDid,
    pusher: &'a AccountDid,
    edits: Vec<RefEdit<'a>>,
    time: Datetime,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<Vec<&'a PushOption>>,
}

#[derive(Serialize)]
struct PushEventMessage<'a> {
    #[serde(flatten)]
    unsigned: &'a UnsignedPushEventMessage<'a>,
    seq: UnixMicros,
    #[serde(with = "serde_bytes")]
    sig: Vec<u8>,
}

fn encode<T: Serialize>(value: &T) -> Bytes {
    Bytes::from(serde_ipld_dagcbor::to_vec(value).expect("frame values encode as dag-cbor"))
}

fn glued<H: serde::Serialize, P: serde::Serialize>(header: &H, payload: &P) -> Bytes {
    let mut out = encode(header).to_vec();
    out.extend_from_slice(&encode(payload));
    Bytes::from(out)
}

fn frame(t: FrameKind, payload: &impl Serialize) -> Bytes {
    glued(&Header { op: 1, t }, payload)
}

#[cfg(test)]
pub(crate) fn commit_blocks(frame: &[u8]) -> Vec<Cid> {
    let mut read = frame;
    let Ok(header) = serde_ipld_dagcbor::de::from_reader_once::<Header, _>(&mut read) else {
        return Vec::new();
    };
    if header.t != FrameKind::Commit {
        return Vec::new();
    }
    serde_ipld_dagcbor::from_slice::<CommitMessage>(read)
        .ok()
        .and_then(|message| knot_record::car_blocks(&message.blocks).ok())
        .map(|car| car.blocks.keys().copied().collect())
        .unwrap_or_default()
}

fn error_frame(code: ErrorCode, message: &str) -> Bytes {
    glued(
        &ErrorHeader { op: -1 },
        &FrameError {
            error: code.as_str(),
            message,
        },
    )
}

fn info_frame(code: InfoCode, message: &str) -> Bytes {
    frame(
        FrameKind::Info,
        &FrameInfo {
            name: code.as_str(),
            message,
        },
    )
}

fn commit_frame(
    did: &RepoDid,
    chunk: &CommitChunk,
    seq: UnixMicros,
    now: UnixSeconds,
) -> Option<Bytes> {
    let (commit_cid, car) = commit_car(did, chunk)?;
    Some(commit_frame_of(did, chunk, commit_cid, car, seq, now))
}

fn commit_car(did: &RepoDid, chunk: &CommitChunk) -> Option<(Cid, Vec<u8>)> {
    let commit_cid = match chain::commit_cid(&chunk.commit) {
        Ok(cid) => cid,
        Err(error) => {
            tracing::error!(%error, did = did.as_str(), "missing cid skips the frame of the chunk this knot signed");
            return None;
        }
    };
    let mut blocks = chunk.blocks.clone();
    blocks.insert(commit_cid, Bytes::from(chunk.commit.clone()));
    Some((commit_cid, knot_record::car_bytes(commit_cid, &blocks)))
}

fn commit_frame_of(
    did: &RepoDid,
    chunk: &CommitChunk,
    commit_cid: Cid,
    car: Vec<u8>,
    seq: UnixMicros,
    now: UnixSeconds,
) -> Bytes {
    frame(
        FrameKind::Commit,
        &CommitMessage {
            seq,
            rebase: false,
            too_big: blocks_bytes(&chunk.blocks) > MAX_COMMIT_BLOCKS_BYTES,
            repo: did.clone(),
            commit: commit_cid,
            rev: chunk.rev.clone(),
            since: chunk.prev_rev.clone(),
            blocks: car,
            ops: chunk
                .ops
                .iter()
                .map(|op| RepoOp {
                    action: match op {
                        Op::Create { .. } => RepoAction::Create,
                        Op::Update { .. } => RepoAction::Update,
                        Op::Delete { .. } => RepoAction::Delete,
                    },
                    path: op.key().as_str().to_owned(),
                    cid: op.cid(),
                    prev: op.prev(),
                })
                .collect(),
            blobs: Vec::new(),
            prev_data: chunk.prev_data,
            time: datetime_of(now),
        },
    )
}

#[derive(serde::Deserialize)]
pub(crate) struct SubscribeQuery {
    cursor: Option<String>,
}

pub(crate) async fn subscribe_repos<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ConnectInfo(socket_peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(query): Query<SubscribeQuery>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let asked = match query.cursor.as_deref() {
        None | Some("") => None,
        Some(raw) => match raw.parse::<i64>() {
            Ok(seq) => Some(seq),
            Err(_) => {
                return XrpcError::invalid_request("cursor must be an integer").into_response();
            }
        },
    };
    let peer = state.proxy_trust.client_peer_of(&headers, socket_peer.ip());
    let Some(permit) = state.subscriber_admission.try_admit(peer) else {
        return XrpcError::overloaded(
            "knot is serving its maximum number of event subscribers, retry shortly",
        )
        .into_response();
    };
    let current = latest(&state.firehose).micros();
    let asked_seq = asked.map(|seq| UnixMicros::new(seq.max(0) as u64));
    if asked_seq.is_some_and(|asked_cursor| future_cursor(&state.firehose, asked_cursor)) {
        let rejection = error_frame(ErrorCode::FutureCursor, "Cursor is ahead of this stream");
        return upgrade.on_upgrade(move |socket| async move {
            close_with(socket, rejection).await;
        });
    }
    let hosted = match (asked_seq, state.index.public_repos()) {
        (None, _) => Vec::new(),
        (Some(_), Resolved::Ready(public)) => public,
        (Some(_), Resolved::Warming) => return crate::reads::warming().into_response(),
    };
    let (knot, repos, log) = (
        state.knot_did.clone(),
        state.repos.clone(),
        Arc::clone(&state.firehose),
    );
    let frame_log = log.frame_log().map(Path::to_owned);
    upgrade.on_upgrade(move |socket| async move {
        let _permit = permit;
        let (cursor, replay, opening) = match asked_seq {
            None => (current, ReplayFeed::empty(), Vec::new()),
            Some(asked_cursor) => {
                let replay = tokio::task::spawn_blocking({
                    let (knot, repos, hosted) = (knot.clone(), repos.clone(), hosted.clone());
                    move || replay_index(knot, repos, &hosted, frame_log.as_deref(), asked_cursor)
                })
                .await
                .unwrap_or_else(|error| {
                    tracing::warn!(
                        %error,
                        "the replay index wouldn't build, so this subscriber starts at the head"
                    );
                    ReplayFeed::empty()
                });
                let mut opening = Vec::new();
                if replay.capped {
                    opening.push(vec![Message::Binary(info_frame(
                        InfoCode::OutdatedCursor,
                        "the replay index keeps a bounded number of frames, and this cursor reached below them; replay starts at the oldest frame kept",
                    ))]);
                }
                if log.lost_before(EventCursor::of_micros(asked_cursor)) {
                    opening.push(vec![Message::Binary(info_frame(
                        InfoCode::AgedNonCommitCursor,
                        "non-commit events this cursor asked for have left the replay window; every commit still replays from the durable chains",
                    ))]);
                }
                let cursor = replay
                    .first_seq()
                    .map_or(asked_cursor, |oldest| oldest.prev().max(asked_cursor));
                (cursor, replay, opening)
            }
        };
        stream(socket, log, cursor, replay, opening).await;
    })
}

fn replay_index(
    knot: KnotId,
    repos: Repos,
    hosted: &[PublicRepo],
    frame_log: Option<&Path>,
    cursor: UnixMicros,
) -> ReplayFeed {
    let opener = Opener { knot, repos };
    let mut feed = ReplayFeed::empty();
    let sought = frame_log.and_then(|dir| {
        LogReader::seek(dir, cursor).unwrap_or_else(|error| {
            tracing::warn!(%error, "the frame log wouldn't open, so its frames stay unreplayed");
            None
        })
    });
    let logged_from = sought.as_ref().map(|(_, first)| *first);
    feed.reader = sought.map(|(reader, _)| reader);
    if logged_from.is_some_and(|first| cursor >= first) {
        return feed;
    }
    match opener.open(&ReplaySource::Meta) {
        Ok(meta) => {
            feed.sources.push(ReplaySource::Meta);
            index_repo(&mut feed, 0, &meta, cursor, META_REPLAY_SHARE);
            match crate::plc::deleted_accounts(&meta) {
                Ok(accounts) => accounts.into_iter().for_each(|(did, micros)| {
                    if micros > cursor {
                        feed.index.push_back(IndexEntry::Synthesized {
                            micros,
                            frame: account_deleted_frame(&did, micros),
                        });
                    }
                }),
                Err(error) => {
                    tracing::warn!(%error, "deletion tombstones wouldn't read, so deleted repos stay unannounced on replay")
                }
            }
        }
        Err(error) => {
            tracing::warn!(%error, "the meta repo wouldn't open, so its commits stay unreplayed")
        }
    }
    for public in hosted {
        let source = ReplaySource::Repo(public.clone());
        match opener.open(&source) {
            Ok(repo) => {
                let slot = feed.sources.len();
                feed.sources.push(source);
                index_repo(&mut feed, slot, &repo, cursor, MAX_REPLAY_INDEX_FRAMES);
            }
            Err(error) => {
                tracing::warn!(repo = public.repo().as_str(), %error, "a repo wouldn't open, so its commits stay unreplayed")
            }
        }
    }
    let mut index: Vec<IndexEntry> = feed.index.into();
    index.retain(|entry| logged_from.is_none_or(|first| entry.micros() < first));
    index.sort_unstable_by_key(IndexEntry::micros);
    feed.index = index.into();
    feed.opener = Some(opener);
    feed
}

fn index_repo(feed: &mut ReplayFeed, slot: usize, repo: &Repo, cursor: UnixMicros, cap: usize) {
    match chain::tip(repo) {
        Ok(Some(tip)) => {
            if UnixMicros::new(tip.rev.timestamp()) > cursor {
                let budget = cap.saturating_sub(feed.index.len());
                let walked = chain::framed_revs(repo, tip.git, cursor, budget);
                feed.capped |= walked.end == chain::TraversalEnd::Limited;
                feed.index
                    .extend(walked.found.into_iter().map(|(micros, oid)| {
                        IndexEntry::Chain(FrameAt {
                            micros,
                            repo: slot,
                            oid,
                        })
                    }));
            }
        }
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(%error, "a chain wouldn't open, so its commits stay unreplayed")
        }
    }
}

#[derive(Clone)]
struct FrameAt {
    micros: UnixMicros,
    repo: usize,
    oid: Oid,
}

#[derive(Clone)]
enum IndexEntry {
    Chain(FrameAt),
    Synthesized { micros: UnixMicros, frame: Bytes },
}

impl IndexEntry {
    fn micros(&self) -> UnixMicros {
        match self {
            Self::Chain(at) => at.micros,
            Self::Synthesized { micros, .. } => *micros,
        }
    }
}

#[derive(Clone)]
enum ReplaySource {
    Meta,
    Repo(PublicRepo),
}

#[derive(Clone)]
struct Opener {
    knot: KnotId,
    repos: Repos,
}

impl Opener {
    fn open(&self, source: &ReplaySource) -> Result<Repo, GitError> {
        match source {
            ReplaySource::Meta => self.repos.open_meta(&self.knot),
            ReplaySource::Repo(public) => self.repos.open_public(public),
        }
    }
}

struct ReplayFeed {
    opener: Option<Opener>,
    sources: Vec<ReplaySource>,
    index: VecDeque<IndexEntry>,
    reader: Option<LogReader>,
    buffer: VecDeque<(UnixMicros, Bytes)>,
    capped: bool,
    poisoned: bool,
}

impl ReplayFeed {
    fn empty() -> Self {
        Self {
            opener: None,
            sources: Vec::new(),
            index: VecDeque::new(),
            reader: None,
            buffer: VecDeque::new(),
            capped: false,
            poisoned: false,
        }
    }

    fn first_seq(&self) -> Option<UnixMicros> {
        self.index.front().map(IndexEntry::micros)
    }

    fn peek(&self) -> Option<&(UnixMicros, Bytes)> {
        self.buffer.front()
    }

    fn pop(&mut self) -> Option<(UnixMicros, Bytes)> {
        self.buffer.pop_front()
    }

    fn needs_fetch(&self) -> bool {
        self.buffer.is_empty() && (!self.index.is_empty() || self.reader.is_some())
    }

    fn exhausted(&self) -> bool {
        self.buffer.is_empty() && self.index.is_empty() && self.reader.is_none()
    }

    async fn fetch(&mut self) {
        if self.index.is_empty() {
            return self.fetch_logged().await;
        }
        let mut taken = Vec::new();
        while taken.len() < DRAIN_BATCH {
            match self.index.pop_front() {
                Some(at) => taken.push(at),
                None => break,
            }
        }
        let Some(opener) = self.opener.clone().filter(|_| !taken.is_empty()) else {
            return;
        };
        let sources = self.sources.clone();
        let fetched = tokio::task::spawn_blocking(move || {
            let mut slots = taken
                .iter()
                .filter_map(|entry| match entry {
                    IndexEntry::Chain(at) => Some(at.repo),
                    IndexEntry::Synthesized { .. } => None,
                })
                .collect::<Vec<_>>();
            slots.sort_unstable();
            slots.dedup();
            let opened = slots
                .into_iter()
                .filter_map(|slot| match opener.open(&sources[slot]) {
                    Ok(repo) => Some((slot, repo)),
                    Err(error) => {
                        tracing::warn!(%error, "a repo wouldn't reopen for replay");
                        None
                    }
                })
                .collect::<Vec<_>>();
            let mut loaded = Vec::new();
            let mut spent = 0usize;
            let mut split = taken.len();
            let mut failed = false;
            for (position, at) in taken.iter().enumerate() {
                if spent > DRAIN_BYTES && !loaded.is_empty() {
                    split = position;
                    break;
                }
                let (micros, frame) = match at {
                    IndexEntry::Synthesized { micros, frame } => (*micros, frame.clone()),
                    IndexEntry::Chain(chain_at) => {
                        let read = opened
                            .iter()
                            .find(|(slot, _)| *slot == chain_at.repo)
                            .map(|(_, repo)| chain::frame_blob(repo, chain_at.oid));
                        match read {
                            Some(Ok(Some(frame))) => {
                                spent += frame.len();
                                loaded.push((chain_at.micros, frame));
                                continue;
                            }
                            Some(Ok(None)) => {
                                tracing::error!(seq = chain_at.micros.get(), "a promised commit frame is gone from its chain");
                            }
                            Some(Err(error)) => {
                                tracing::error!(seq = chain_at.micros.get(), %error, "a stored frame wouldn't read back");
                            }
                            None => {
                                tracing::error!(seq = chain_at.micros.get(), "a repo wouldn't reopen for its promised frame");
                            }
                        }
                        split = position;
                        failed = true;
                        break;
                    }
                };
                loaded.push((micros, frame));
            }
            (loaded, taken.split_off(split), failed)
        })
        .await;
        match fetched {
            Ok((loaded, rest, failed)) => {
                self.buffer.extend(loaded);
                self.poisoned |= failed;
                for at in rest.into_iter().rev() {
                    self.index.push_front(at);
                }
            }
            Err(error) => {
                tracing::error!(%error, "the replay fetch wouldn't run; ending the replay");
                self.poisoned = true;
            }
        }
    }

    async fn fetch_logged(&mut self) {
        let Some(mut reader) = self.reader.take() else {
            return;
        };
        let read = tokio::task::spawn_blocking(move || {
            let batch = reader.next_batch(DRAIN_BATCH, DRAIN_BYTES);
            (reader, batch)
        })
        .await;
        match read {
            Ok((reader, Ok(batch))) => {
                if !batch.is_empty() {
                    self.buffer
                        .extend(batch.into_iter().map(|entry| (entry.seq, entry.frame)));
                    self.reader = Some(reader);
                }
            }
            Ok((_, Err(error))) => {
                tracing::error!(%error, "the frame log wouldn't read back; ending the replay");
                self.poisoned = true;
            }
            Err(error) => {
                tracing::error!(%error, "the replay fetch wouldn't run; ending the replay");
                self.poisoned = true;
            }
        }
    }
}

async fn stream<C: Clock>(
    socket: WebSocket,
    log: Arc<EventLog<C>>,
    cursor: UnixMicros,
    replay: ReplayFeed,
    opening: Vec<Vec<Message>>,
) {
    let (sink, input) = socket.split();
    let head = log.subscribe();
    let batches = futures::stream::iter(opening).chain(pump(log, cursor, replay, head));
    let served = batches.fold(Ok(sink), |sink, batch| async move {
        let mut sink = sink?;
        let sent = tokio::time::timeout(
            WRITE_DEADLINE,
            sink.send_all(&mut futures::stream::iter(
                batch.into_iter().map(Ok::<Message, axum::Error>),
            )),
        )
        .await;
        matches!(sent, Ok(Ok(()))).then_some(sink).ok_or(())
    });
    tokio::select! {
        _ = served => {}
        () = until_closed(input) => {}
    }
}

struct Pumping<C: Clock> {
    log: Arc<EventLog<C>>,
    replay: ReplayFeed,
    ring: VecDeque<(UnixMicros, Bytes)>,
    ring_end: BatchEnd,
    cursor: UnixMicros,
    ring_served: bool,
    reported_lost: bool,
    head: tokio::sync::watch::Receiver<EventCursor>,
}

fn future_cursor<C: Clock>(log: &EventLog<C>, cursor: UnixMicros) -> bool {
    cursor > log.last_issued()
}

fn latest<C: Clock>(log: &EventLog<C>) -> EventCursor {
    *log.subscribe().borrow()
}

fn drain_bounds() -> ReplayBounds {
    ReplayBounds::new(
        ReplayEvents::new(DRAIN_BATCH).expect("drain event maximum is nonzero"),
        ReplayBytes::new(DRAIN_BYTES).expect("drain byte maximum is nonzero"),
    )
}

fn pump<C: Clock>(
    log: Arc<EventLog<C>>,
    cursor: UnixMicros,
    replay: ReplayFeed,
    head: tokio::sync::watch::Receiver<EventCursor>,
) -> impl futures::Stream<Item = Vec<Message>> {
    futures::stream::unfold(
        Pumping {
            log,
            replay,
            ring: VecDeque::new(),
            ring_end: BatchEnd::Bounded,
            cursor,
            ring_served: false,
            reported_lost: false,
            head,
        },
        |mut state| async move {
            if state.replay.poisoned && state.replay.buffer.is_empty() {
                return None;
            }
            if state.reported_lost {
                return None;
            }
            if state.ring_served {
                let here = EventCursor::of_micros(state.cursor);
                if state.log.lost_before(here) {
                    state.reported_lost = true;
                    return Some((
                        vec![Message::Binary(info_frame(
                            InfoCode::AgedNonCommitCursor,
                            "frames this cursor still owed have left the replay window; resume live",
                        ))],
                        state,
                    ));
                }
            }
            if state.ring.is_empty() && state.ring_end == BatchEnd::Bounded {
                let Replayed { events, end } = state
                    .log
                    .replay(EventCursor::of_micros(state.cursor), drain_bounds());
                let stamped = events
                    .into_iter()
                    .map(|event| (event.created.micros(), event.frame.clone()));
                state.ring = stamped.collect();
                state.ring_end = end;
            }
            if state.replay.needs_fetch() {
                state.replay.fetch().await;
            }
            let horizon = state.log.pending_horizon();
            let held = state
                .replay
                .peek()
                .is_some_and(|(micros, _)| horizon.is_some_and(|horizon| *micros >= horizon));
            let mut batch = Vec::new();
            let mut bytes = 0usize;
            while batch.len() < DRAIN_BATCH {
                let peeked = if held { None } else { state.replay.peek() };
                let next = match (peeked, state.ring.front()) {
                    (Some((micros, _)), Some((ring_micros, _))) if *ring_micros <= *micros => Ring,
                    (Some(_), _) => Chains,
                    (None, Some(_)) => Ring,
                    (None, None) => break,
                };
                let (micros, message) = match next {
                    Chains => {
                        let (micros, frame) = state.replay.pop().expect("peeked a replay frame");
                        (micros, Message::Binary(frame))
                    }
                    Ring => {
                        let (micros, frame) = state.ring.pop_front().expect("peeked a ring event");
                        state.ring_served = true;
                        (micros, Message::Binary(frame))
                    }
                };
                if micros <= state.cursor {
                    continue;
                }
                state.cursor = micros;
                bytes += match &message {
                    Message::Binary(frame) => frame.len(),
                    _ => 0,
                };
                if bytes > DRAIN_BYTES && !batch.is_empty() {
                    break;
                }
                batch.push(message);
            }
            if !batch.is_empty() {
                return Some((batch, state));
            }
            if held {
                state.ring_end = BatchEnd::Bounded;
                return match tokio::time::timeout(KEEPALIVE, state.head.changed()).await {
                    Err(_) => Some((vec![Message::Ping(Bytes::new())], state)),
                    Ok(_) => Some((Vec::new(), state)),
                };
            }
            let drained = state.replay.exhausted() && state.ring.is_empty();
            if drained && state.ring_end == BatchEnd::CaughtUp {
                let caught_up = EventCursor::of_micros(state.cursor);
                if *state.head.borrow_and_update() <= caught_up {
                    return match tokio::time::timeout(KEEPALIVE, state.head.changed()).await {
                        Err(_) => Some((vec![Message::Ping(Bytes::new())], state)),
                        Ok(_) => Some((Vec::new(), state)),
                    };
                }
                state.ring_end = BatchEnd::Bounded;
                return Some((Vec::new(), state));
            }
            if drained {
                state.ring_end = BatchEnd::Bounded;
            }
            Some((Vec::new(), state))
        },
    )
}

enum Source {
    Chains,
    Ring,
}

async fn until_closed(input: futures::stream::SplitStream<WebSocket>) {
    input
        .filter(|received| futures::future::ready(!matches!(received, Ok(Message::Close(_)))))
        .for_each(|_| futures::future::ready(()))
        .await;
}

async fn close_with(socket: WebSocket, frame: Bytes) {
    let (mut sink, _input) = socket.split();
    let _ = sink.send(Message::Binary(frame)).await;
    let _ = sink
        .send(Message::Close(Some(CloseFrame {
            code: TRY_AGAIN_LATER,
            reason: "reconnect with a fresh cursor".into(),
        })))
        .await;
}

pub const SEQ_REF: &str = "refs/atproto/seq";

fn seq_ref() -> RefName {
    RefName::new(SEQ_REF).expect("the seq ref name is a valid ref name")
}

// a private write never gets a seq, and its time on the floor would show when it happened
pub fn boot_floor(meta: &Repo, repos: &Repos, index: &Index) -> Option<UnixMicros> {
    let Resolved::Ready(public) = index.public_repos() else {
        return None;
    };
    let public: Vec<RepoDid> = public.iter().map(|repo| repo.repo().clone()).collect();
    Some(replay_floor(meta, repos, &public))
}

fn replay_floor(meta: &Repo, repos: &Repos, hosted: &[RepoDid]) -> UnixMicros {
    let mut floor = read_seq(meta).unwrap_or_else(|error| {
        tracing::warn!(%error, "the seq floor wouldn't read, so the firehose starts at the chains");
        UnixMicros::new(0)
    });
    if let Ok(Some((_, rev))) = crate::atproto::chain_store(meta).signed_tip() {
        floor = floor.max(UnixMicros::new(rev.timestamp()));
    }
    for did in hosted {
        match repos.open(&ReadGrant::internal(did.clone())) {
            Ok(repo) => match crate::atproto::chain_store(&repo).signed_tip() {
                Ok(Some((_, rev))) => floor = floor.max(UnixMicros::new(rev.timestamp())),
                Ok(None) => {}
                Err(error) => tracing::warn!(
                    repo = did.as_str(),
                    %error,
                    "a chain wouldn't open for the seq floor, so its revs sit below it"
                ),
            },
            Err(error) => tracing::warn!(
                repo = did.as_str(),
                %error,
                "a repo wouldn't open for the seq floor, so its revs sit below it"
            ),
        }
    }
    floor
}

pub fn persist_seq<C: Clock>(log: &EventLog<C>, repos: &Repos, knot: &KnotId) {
    let issued = log.last_issued();
    let meta = match repos.open_meta(knot) {
        Ok(meta) => meta,
        Err(error) => {
            tracing::error!(%error, "the seq floor couldn't persist, the meta repo won't open");
            return;
        }
    };
    let persisted = read_seq(&meta).unwrap_or(UnixMicros::new(0));
    if issued <= persisted {
        return;
    }
    let name = seq_ref();
    let blob = match meta.git().write_blob(issued.get().to_string().as_bytes()) {
        Ok(blob) => blob.detach(),
        Err(error) => {
            tracing::warn!(%error, "the seq floor blob wouldn't write");
            return;
        }
    };
    let update = match meta.find_ref(&name) {
        Ok(Some(old)) => RefUpdate::Update {
            name,
            old,
            new: knot_types::Oid::from(blob),
        },
        Ok(None) => RefUpdate::Create {
            name,
            new: knot_types::Oid::from(blob),
        },
        Err(error) => {
            tracing::warn!(%error, "the seq floor ref wouldn't read");
            return;
        }
    };
    if let Err(error) = meta.update_ref(&update) {
        tracing::warn!(%error, "the seq floor wouldn't advance");
    }
}

fn read_seq(meta: &Repo) -> Result<UnixMicros, String> {
    let oid = meta
        .find_ref(&seq_ref())
        .map_err(|error| error.to_string())?
        .ok_or("no seq ref yet")?;
    let object = meta
        .git()
        .find_object(oid.object_id())
        .map_err(|error| error.to_string())?;
    std::str::from_utf8(&object.detach().data)
        .map_err(|error| error.to_string())?
        .trim()
        .parse::<u64>()
        .map(UnixMicros::new)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jacquard_common::types::tid::Ticker;
    use knot_runtime::ManualClock;

    const DID: &str = "did:web:knot.example";

    #[derive(serde::Deserialize)]
    struct OpProbe {
        action: String,
        path: String,
        cid: Option<Cid>,
    }

    #[derive(serde::Deserialize)]
    struct CommitProbe {
        seq: u64,
        rebase: bool,
        #[serde(rename = "tooBig")]
        too_big: bool,
        repo: String,
        commit: Cid,
        rev: String,
        ops: Vec<OpProbe>,
    }

    fn log() -> EventLog<ManualClock> {
        EventLog::new(
            ManualClock::new(UnixMicros::new(1_700_000_000_000_000)),
            ReplayBounds::new(
                ReplayEvents::new(64).unwrap(),
                ReplayBytes::new(16 << 20).unwrap(),
            ),
        )
    }

    type Rig = (
        tempfile::TempDir,
        knot_git::Layout,
        knot_types::RepoDid,
        Repo,
        knot_runtime::K256Signer,
    );

    fn rig() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let layout = knot_git::Layout::new(dir.path());
        let did = knot_types::RepoDid::new("did:plc:squid").unwrap();
        let repo = layout.create(&did).unwrap();
        let signer = knot_runtime::K256Signer::from_slice(&[9u8; 32]).unwrap();
        (dir, layout, did, repo, signer)
    }

    const COLLECTION: &str = "org.tangled.test.record";

    fn collection() -> knot_types::RecordCollection {
        knot_types::RecordCollection::new(COLLECTION).unwrap()
    }

    #[derive(serde::Serialize)]
    struct Fixture {
        #[serde(rename = "$type")]
        record_type: &'static str,
        #[serde(rename = "createdAt")]
        created_at: i64,
    }

    fn records(count: usize) -> BTreeMap<knot_types::MstKey, knot_types::RecordBody> {
        (0..count)
            .map(|n| {
                (
                    knot_types::MstKey::new(format!("{COLLECTION}/record{n}")).unwrap(),
                    knot_types::RecordBody::new(
                        serde_ipld_dagcbor::to_vec(&Fixture {
                            record_type: COLLECTION,
                            created_at: n as i64,
                        })
                        .unwrap(),
                    )
                    .unwrap(),
                )
            })
            .collect()
    }

    fn did() -> knot_types::RepoDid {
        knot_types::RepoDid::new(DID).unwrap()
    }

    fn header_t(frame: &[u8]) -> String {
        let mut read = frame;
        let header: serde_json::Value =
            serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
        header["t"].as_str().unwrap().to_owned()
    }

    type Pump<S> = std::pin::Pin<Box<S>>;

    async fn drained<S: futures::Stream<Item = Vec<Message>>>(
        pumped: &mut Pump<S>,
        millis: u64,
    ) -> Vec<Message> {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(millis);
        let mut seen = Vec::new();
        while let Ok(batch) = tokio::time::timeout_at(deadline, pumped.as_mut().next()).await {
            match batch {
                Some(batch) => seen.extend(batch),
                None => break,
            }
        }
        seen
    }

    async fn next_binary<S: futures::Stream<Item = Vec<Message>>>(pumped: &mut Pump<S>) -> Bytes {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                for message in pumped
                    .as_mut()
                    .next()
                    .await
                    .expect("the pump keeps serving")
                {
                    if let Message::Binary(frame) = message {
                        return frame;
                    }
                }
            }
        })
        .await
        .expect("a frame arrives within the timeout")
    }

    fn binary_quiet(seen: &[Message]) -> bool {
        seen.iter()
            .all(|message| !matches!(message, Message::Binary(_)))
    }

    #[test]
    fn an_emitted_chunk_frames_with_the_rev_itself_as_the_seq() {
        let (_dir, _layout, _did, repo, signer) = rig();
        let log = log();
        let did = did();
        let mut emit = FirehoseEmit::new(&log, &did, UnixSeconds::new(1_000));
        let chunks = futures::executor::block_on(chain::materialize(
            &repo,
            &did,
            &chain::in_tree(records(1)),
            &signer,
            &mut emit,
            UnixSeconds::new(1),
        ))
        .unwrap();
        emit.finish().unwrap();
        let [event] = &log.replay(EventCursor::START, drain_bounds()).events[..] else {
            panic!("the emitted chunk reaches the ring");
        };
        let mut read = &event.frame[..];
        let header: serde_json::Value =
            serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
        assert_eq!(header["op"], 1);
        assert_eq!(header["t"], "#commit");
        let payload: CommitProbe = serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
        assert_eq!(payload.repo, DID);
        assert_eq!(
            payload.seq,
            chunks[0].rev.timestamp(),
            "the seq is the microsecond field of the commit's own rev"
        );
        assert_eq!(
            payload.seq,
            event.created.micros().get(),
            "the ring cursor and the seq agree"
        );
        assert_eq!(payload.rev, chunks[0].rev.to_string());
        assert_eq!(
            payload.commit,
            chain::commit_cid(&chunks[0].commit).unwrap()
        );
        assert_eq!(payload.ops[0].action, "create");
        assert_eq!(payload.ops[0].path, format!("{COLLECTION}/record0"));
        assert_eq!(payload.ops[0].cid, chunks[0].ops[0].cid());
        assert!(!payload.rebase && !payload.too_big);
        let tip = chain::tip(&repo).unwrap().unwrap();
        assert_eq!(
            chain::frame_blob(&repo, tip.git).unwrap().as_deref(),
            Some(&event.frame[..]),
            "the chain stores the same bytes the ring serves"
        );
    }

    #[test]
    fn unframeable_chunk_is_skipped_and_cursor_stands() {
        let log = log();
        let did = did();
        let mut emit = FirehoseEmit::new(&log, &did, UnixSeconds::new(1_000));
        let broken = CommitChunk {
            commit: vec![0xff, 0xff, 0xff, 0xff],
            rev: Emit::rev(&mut emit, None),
            prev_rev: None,
            data: knot_record::cid_of(b"x"),
            prev_data: None,
            ops: Vec::new(),
            blocks: BTreeMap::new(),
        };
        assert!(
            Emit::frame(&emit, &broken).is_none(),
            "Emit::frame answers None for a chunk missing its cid"
        );
        emit.finish().unwrap();
        assert!(
            log.replay(EventCursor::START, drain_bounds())
                .events
                .is_empty(),
            "an unframeable chunk publishes nothing"
        );
        assert_eq!(
            *log.subscribe().borrow(),
            EventCursor::START,
            "a skipped frame advances nothing"
        );
    }

    #[tokio::test]
    async fn the_seq_climbs_back_above_the_chains_after_a_hard_kill() {
        let (_dir, layout, did, repo, signer) = rig();
        let knot = knot_types::KnotId::new("did:web:knot.test").unwrap();
        let meta = layout.bootstrap_meta(&knot).unwrap();
        let repos = Repos::new(layout);
        let first = log();
        {
            let mut emit = FirehoseEmit::new(&first, &did, UnixSeconds::new(1));
            let chunks = chain::materialize(
                &repo,
                &did,
                &chain::in_tree(records(1)),
                &signer,
                &mut emit,
                UnixSeconds::new(1),
            )
            .await
            .unwrap();
            emit.finish().unwrap();
            publish_deleted(&first, &did, UnixSeconds::new(1));
            persist_seq(&first, &repos, &knot);
            assert!(
                chunks[0].rev.timestamp() < first.last_issued().get(),
                "a non-commit event sits above the commit seqs"
            );
        }
        drop(first);
        let floor = replay_floor(&meta, &repos, std::slice::from_ref(&did));
        assert!(
            floor.get() >= chain::tip(&repo).unwrap().unwrap().rev.timestamp(),
            "the floor covers every rev the chains hold"
        );
        let stepped_back = EventLog::new(
            ManualClock::new(UnixMicros::new(1_700_000_000_000_000 - 10_000_000)),
            drain_bounds(),
        )
        .with_boot_floor(floor);
        let persisted = stepped_back.last_issued();
        assert!(
            !future_cursor(&stepped_back, persisted),
            "a cursor at the persisted high-water mark is not the future"
        );
        assert!(
            future_cursor(&stepped_back, persisted.next()),
            "one past the high-water mark is the future"
        );
        let mut emit = FirehoseEmit::new(&stepped_back, &did, UnixSeconds::new(2));
        chain::sync(
            &repo,
            &did,
            std::slice::from_ref(&collection()),
            &chain::in_tree(records(2)),
            &signer,
            &mut emit,
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        emit.finish().unwrap();
        let replayed = stepped_back.replay(EventCursor::START, drain_bounds());
        let last = replayed
            .events
            .last()
            .expect("the changed records published");
        assert!(
            last.created.micros().get() > floor.get(),
            "no seq is ever reissued, not even under a backward clock"
        );
    }

    #[tokio::test]
    async fn a_pending_reservation_gates_chain_frames_behind_it() {
        let (_dir, layout, did, repo, signer) = rig();
        let did = &did;
        let log = Arc::new(log());
        let beneath = log.reserve();
        let reserved = std::thread::scope(|scope| {
            let log = log.as_ref();
            scope
                .spawn(move || {
                    let mut emit = FirehoseEmit::new(log, did, UnixSeconds::new(1));
                    futures::executor::block_on(chain::materialize(
                        &repo,
                        did,
                        &chain::in_tree(records(1)),
                        &signer,
                        &mut emit,
                        UnixSeconds::new(1),
                    ))
                    .unwrap();
                    std::mem::take(&mut emit.reserved)
                })
                .join()
                .unwrap()
        });
        let replay = replay_index(
            knot_types::KnotId::new("did:web:knot.test").unwrap(),
            Repos::new(layout),
            std::slice::from_ref(&PublicRepo::assumed(did.clone())),
            None,
            UnixMicros::new(0),
        );
        let mut pumped = Box::pin(pump(
            Arc::clone(&log),
            UnixMicros::new(0),
            replay,
            log.subscribe(),
        ));
        assert!(
            binary_quiet(&drained(&mut pumped, 300).await),
            "no frame crosses the horizon while a reservation beneath it is pending"
        );
        fulfill_identity(beneath, did, UnixSeconds::new(1));
        assert_eq!(header_t(&next_binary(&mut pumped).await), "#identity");
        assert!(
            binary_quiet(&drained(&mut pumped, 300).await),
            "the commit stays behind its own pending reservation"
        );
        drop(reserved);
        assert_eq!(header_t(&next_binary(&mut pumped).await), "#commit");
    }

    #[tokio::test]
    async fn a_lost_stored_frame_ends_the_replay_without_serving_its_seq() {
        let (_dir, layout, rigged, repo, signer) = rig();
        let path = repo.path().to_path_buf();
        tokio::task::spawn_blocking(move || {
            futures::executor::block_on(chain::materialize(
                &Repo::open(&path).unwrap(),
                &did(),
                &chain::in_tree(records(1)),
                &signer,
                &mut Ticker::new(),
                UnixSeconds::new(1),
            ))
            .unwrap();
        })
        .await
        .unwrap();
        let tip = chain::tip(&repo).unwrap().unwrap();
        assert!(
            chain::unframed_tip(&repo).unwrap().is_some(),
            "the ticker write leaves an unframed tip"
        );
        let mut feed = ReplayFeed {
            opener: Some(Opener {
                knot: knot_types::KnotId::new("did:web:knot.test").unwrap(),
                repos: Repos::new(layout),
            }),
            sources: vec![ReplaySource::Repo(PublicRepo::assumed(rigged))],
            index: VecDeque::from([IndexEntry::Chain(FrameAt {
                micros: UnixMicros::new(tip.rev.timestamp()),
                repo: 0,
                oid: tip.git,
            })]),
            reader: None,
            buffer: VecDeque::new(),
            capped: false,
            poisoned: false,
        };
        feed.fetch().await;
        assert!(feed.poisoned, "an unreadable frame poisons the feed");
        assert!(
            feed.pop().is_none(),
            "no frame answers at a seq whose stored commit wouldn't read"
        );
        assert!(
            !feed.index.is_empty(),
            "the unread frame stays queued for the consumer's next attempt"
        );
    }

    #[tokio::test]
    async fn a_cursor_below_the_ring_replays_from_the_frame_log_then_goes_live() {
        let dir = tempfile::tempdir().unwrap();
        let log = Arc::new(
            EventLog::new(
                ManualClock::new(UnixMicros::new(1_700_000_000_000_000)),
                ReplayBounds::new(
                    ReplayEvents::new(1).unwrap(),
                    ReplayBytes::new(16 << 20).unwrap(),
                ),
            )
            .with_frame_log(dir.path())
            .unwrap(),
        );
        let did = did();
        publish_push(
            &log,
            &did,
            &AccountDid::new("did:plc:octopus").unwrap(),
            &[],
            &PushOptions::new([]),
            &knot_runtime::K256Signer::from_slice(&[7u8; 32]).unwrap(),
            UnixSeconds::new(1),
        );
        let seen = log.last_issued();
        fulfill_account(log.reserve(), &did, true, None, UnixSeconds::new(1));
        fulfill_identity(log.reserve(), &did, UnixSeconds::new(1));
        assert!(
            log.lost_before(EventCursor::of_micros(seen)),
            "the one-event ring dropped the frames after the cursor"
        );
        let (reader, first) = LogReader::seek(dir.path(), seen).unwrap().unwrap();
        assert_eq!(first, seen, "the log starts at the first frame it took");
        let replay = ReplayFeed {
            reader: Some(reader),
            ..ReplayFeed::empty()
        };
        let mut pumped = Box::pin(pump(Arc::clone(&log), seen, replay, log.subscribe()));
        let replayed: Vec<String> = drained(&mut pumped, 300)
            .await
            .iter()
            .filter_map(|message| match message {
                Message::Binary(frame) => Some(header_t(frame)),
                _ => None,
            })
            .collect();
        assert_eq!(
            replayed,
            ["#account", "#identity"],
            "each frame serves once, in order"
        );
        fulfill_account(
            log.reserve(),
            &did,
            false,
            Some("deleted"),
            UnixSeconds::new(2),
        );
        assert_eq!(header_t(&next_binary(&mut pumped).await), "#account");
    }

    #[tokio::test]
    async fn a_cursor_below_the_frame_log_replays_the_chains_then_the_log() {
        let (dir, layout, did, repo, signer) = rig();
        let unlogged = log();
        let mut emit = FirehoseEmit::new(&unlogged, &did, UnixSeconds::new(1));
        chain::materialize(
            &repo,
            &did,
            &chain::in_tree(records(1)),
            &signer,
            &mut emit,
            UnixSeconds::new(1),
        )
        .await
        .unwrap();
        emit.finish().unwrap();
        let frames = dir.path().join("firehose");
        let logged = Arc::new(
            log()
                .with_frame_log(&frames)
                .unwrap()
                .with_boot_floor(unlogged.last_issued()),
        );
        fulfill_account(logged.reserve(), &did, true, None, UnixSeconds::new(2));
        let replay = replay_index(
            knot_types::KnotId::new("did:web:knot.test").unwrap(),
            Repos::new(layout),
            std::slice::from_ref(&PublicRepo::assumed(did.clone())),
            Some(&frames),
            UnixMicros::new(0),
        );
        let mut pumped = Box::pin(pump(
            Arc::clone(&logged),
            UnixMicros::new(0),
            replay,
            logged.subscribe(),
        ));
        let replayed: Vec<String> = drained(&mut pumped, 300)
            .await
            .iter()
            .filter_map(|message| match message {
                Message::Binary(frame) => Some(header_t(frame)),
                _ => None,
            })
            .collect();
        assert_eq!(
            replayed,
            ["#commit", "#account"],
            "the chain frame below the log, then the logged frame once"
        );
    }

    #[test]
    fn push_events_verify_against_the_signing_key_over_the_sigless_encoding() {
        let log = log();
        let signer = knot_runtime::K256Signer::from_slice(&[7u8; 32]).unwrap();
        let did = RepoDid::new("did:plc:squid").unwrap();
        let pusher = AccountDid::new("did:plc:octopus").unwrap();
        let applied = [
            RefUpdate::Create {
                name: RefName::new("refs/heads/main").unwrap(),
                new: Oid::from_hex("1111111111111111111111111111111111111111").unwrap(),
            },
            RefUpdate::Delete {
                name: RefName::new("refs/heads/gone").unwrap(),
                old: Oid::from_hex("2222222222222222222222222222222222222222").unwrap(),
            },
        ];
        let options = PushOptions::new([PushOption::new("verbose-ci").unwrap()]);
        publish_push(
            &log,
            &did,
            &pusher,
            &applied,
            &options,
            &signer,
            UnixSeconds::new(1_700_000_000),
        );

        let [event] = &log.replay(EventCursor::START, drain_bounds()).events[..] else {
            panic!("the push event reaches the ring");
        };
        let mut read = &event.frame[..];
        let header: Header = serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
        assert_eq!(header.t, FrameKind::Push);
        let ipld_core::ipld::Ipld::Map(mut payload) =
            serde_ipld_dagcbor::from_slice::<ipld_core::ipld::Ipld>(read).unwrap()
        else {
            panic!("a push event payload is a map");
        };
        let Some(ipld_core::ipld::Ipld::Bytes(sig)) = payload.remove("sig") else {
            panic!("a push event carries sig bytes");
        };
        assert_eq!(sig.len(), 64, "secp256k1 signatures are 64 compact bytes");
        assert!(
            matches!(
                payload.remove("seq"),
                Some(ipld_core::ipld::Ipld::Integer(_))
            ),
            "a push event still carries seq on the wire, just outside the signature"
        );
        assert!(
            payload.contains_key("options"),
            "the signed bytes cover the push options"
        );

        let unsigned = serde_ipld_dagcbor::to_vec(&ipld_core::ipld::Ipld::Map(payload)).unwrap();
        assert!(
            knot_runtime::verify(
                &signer.public_key(),
                &unsigned,
                &knot_runtime::Signature::from_bytes(sig),
            ),
            "sig must cover the dag-cbor of this very message with the seq and sig keys \
                absent, which is what a consumer reconstructs"
        );
    }

    #[test]
    fn push_event_signatures_survive_a_relay_reassigning_seq() {
        let log = log();
        let signer = knot_runtime::K256Signer::from_slice(&[7u8; 32]).unwrap();
        publish_push(
            &log,
            &RepoDid::new("did:plc:squid").unwrap(),
            &AccountDid::new("did:plc:octopus").unwrap(),
            &[RefUpdate::Create {
                name: RefName::new("refs/heads/main").unwrap(),
                new: Oid::from_hex("1111111111111111111111111111111111111111").unwrap(),
            }],
            &PushOptions::new([]),
            &signer,
            UnixSeconds::new(1_700_000_000),
        );

        let [event] = &log.replay(EventCursor::START, drain_bounds()).events[..] else {
            panic!("the push event reaches the ring");
        };
        let mut read = &event.frame[..];
        let _: Header = serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
        let ipld_core::ipld::Ipld::Map(mut payload) =
            serde_ipld_dagcbor::from_slice::<ipld_core::ipld::Ipld>(read).unwrap()
        else {
            panic!("a push event payload is a map");
        };

        // what a relay does to a frame before passing it on
        payload.insert("seq".to_owned(), ipld_core::ipld::Ipld::Integer(9_001));

        let Some(ipld_core::ipld::Ipld::Bytes(sig)) = payload.remove("sig") else {
            panic!("a push event carries sig bytes");
        };
        payload.remove("seq");
        assert!(
            knot_runtime::verify(
                &signer.public_key(),
                &serde_ipld_dagcbor::to_vec(&ipld_core::ipld::Ipld::Map(payload)).unwrap(),
                &knot_runtime::Signature::from_bytes(sig),
            ),
            "a re-sequenced frame must still verify, or the event cannot cross a relay"
        );
    }

    #[test]
    fn a_private_repo_keeps_its_revs_rising() {
        let (_dir, _layout, _did, repo, signer) = rig();
        let did = did();
        let notify = NotifyQueue::channel().0;
        let mut emit = PrivateEmit::new(&did, UnixSeconds::new(1_000), &notify);
        let first = futures::executor::block_on(chain::materialize(
            &repo,
            &did,
            &chain::in_tree(records(1)),
            &signer,
            &mut emit,
            UnixSeconds::new(1),
        ))
        .unwrap();
        // the clock goes backwards here but the rev still has to move forward
        let mut emit = PrivateEmit::new(&did, UnixSeconds::new(1), &notify);
        let second = futures::executor::block_on(chain::sync(
            &repo,
            &did,
            &[knot_types::RecordCollection::new(COLLECTION).unwrap()],
            &chain::in_tree(records(3)),
            &signer,
            &mut emit,
            UnixSeconds::new(2),
        ))
        .unwrap();
        let revs: Vec<u64> = first
            .iter()
            .chain(&second)
            .map(|chunk| chunk.rev.timestamp())
            .collect();
        assert!(revs.len() > 1);
        assert!(revs.windows(2).all(|pair| pair[0] < pair[1]), "{revs:?}");
    }
}

pub(crate) fn publish_commit(
    mut emit: Box<dyn ChainEmit + '_>,
    did: &RepoDid,
    committed: &knot_cob2::Committed,
) {
    match commit_chunk(committed) {
        Ok(chunk) => {
            let frame = Emit::frame(&*emit, &chunk);
            Emit::committed(&mut *emit, &chunk, frame);
        }
        Err(error) => {
            tracing::error!(%error, did = did.as_str(), "the commit landed, but its #commit frame wouldn't build, so it doesn't go out");
        }
    }
    if let Err(error) = emit.finish() {
        tracing::error!(%error, did = did.as_str(), "the commit landed, but its #commit frame doesn't go out");
    }
}

fn commit_chunk(committed: &knot_cob2::Committed) -> Result<CommitChunk, XrpcError> {
    let blocks = futures::executor::block_on(committed.firehose_blocks())?;
    let ops = committed
        .ops
        .iter()
        .map(|op| {
            let key = knot_types::MstKey::new(op.address.to_string())
                .map_err(|error| XrpcError::internal(error.to_string()))?;
            Ok(match (op.prev, op.cid) {
                (None, Some(cid)) => Some(Op::Create { key, cid }),
                (Some(prev), Some(cid)) => Some(Op::Update { key, cid, prev }),
                (Some(prev), None) => Some(Op::Delete { key, prev }),
                (None, None) => None,
            })
        })
        .filter_map(Result::transpose)
        .collect::<Result<_, XrpcError>>()?;
    Ok(CommitChunk {
        commit: committed.commit.to_vec(),
        rev: committed.rev.clone(),
        prev_rev: committed.since.clone(),
        data: committed.data,
        prev_data: committed.prev_data,
        ops,
        blocks,
    })
}
