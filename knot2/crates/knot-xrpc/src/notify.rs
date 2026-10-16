use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use jacquard_common::types::tid::Tid;
use knot_index::Resolved;
use knot_record::chain::{CommitChunk, Op};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{Nsid, RefName, RepoDid, ServiceDid, Syncers, Visibility};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::XrpcState;

const NOTIFY_WRITE: &str = "org.tangled.space.notifyWrite";
const NOTIFY_SPACE_DELETED: &str = "org.tangled.space.notifySpaceDeleted";
const NOTIFY_LEASE_LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";

const COVERED_REF: &str = "refs/knot/notify-covered";

fn covered_ref() -> RefName {
    RefName::new(COVERED_REF).expect("the covered ref name parses")
}
const SWEEP_INTERVAL: Duration = Duration::from_secs(60);
const DELIVERY_TIMEOUT: Duration = Duration::from_secs(10);
const LANE_DEPTH: usize = 256;
const MAX_LAPSED_PER_NOTICE: usize = 100;

fn method(name: &'static str) -> Nsid {
    Nsid::new_static(name).expect("literal NSID parses")
}

pub struct WriteNotice {
    repo: RepoDid,
    rev: Tid,
    prev_rev: Option<Tid>,
    ops: Vec<(Op, Option<Bytes>)>,
    blocks: Bytes,
}

impl WriteNotice {
    pub(crate) fn of(repo: &RepoDid, chunk: &CommitChunk, blocks: Bytes) -> Self {
        Self {
            repo: repo.clone(),
            rev: chunk.rev.clone(),
            prev_rev: chunk.prev_rev.clone(),
            ops: chunk
                .ops
                .iter()
                .map(|op| {
                    let record = op.cid().and_then(|cid| chunk.blocks.get(&cid)).cloned();
                    (op.clone(), record)
                })
                .collect(),
            blocks,
        }
    }

    fn body(&self) -> Result<Value, String> {
        let ops = self
            .ops
            .iter()
            .map(|(op, record)| op_json(op, record.as_deref()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut body = json!({
            "space": self.repo,
            "rev": self.rev,
            "ops": ops,
            "blocks": {
                "$bytes": base64::engine::general_purpose::STANDARD_NO_PAD.encode(&self.blocks)
            },
        });
        if let Some(prev) = &self.prev_rev {
            body["prevRev"] = json!(prev);
        }
        Ok(body)
    }
}

fn op_json(op: &Op, record: Option<&[u8]>) -> Result<Value, String> {
    let (collection, rkey) = op
        .key()
        .as_str()
        .split_once('/')
        .ok_or_else(|| format!("chain key {:?} has no collection", op.key()))?;
    let action = match op {
        Op::Create { .. } => "create",
        Op::Update { .. } => "update",
        Op::Delete { .. } => "delete",
    };
    let mut body = json!({ "action": action, "collection": collection, "rkey": rkey });
    if let Some(cid) = op.cid() {
        body["cid"] = json!(cid.to_string());
        let record = record.ok_or_else(|| format!("{} has no record block", op.key()))?;
        body["value"] = crate::atproto::record_value(record).map_err(|error| error.to_string())?;
    }
    if let Some(prev) = op.prev() {
        body["prev"] = json!(prev.to_string());
    }
    Ok(body)
}

pub enum Notice {
    Write(WriteNotice),
    SpaceDeleted(RepoDid),
    LeaseLapsed(Vec<RepoDid>),
}

impl Notice {
    fn method(&self) -> Nsid {
        method(match self {
            Notice::Write(_) => NOTIFY_WRITE,
            Notice::SpaceDeleted(_) => NOTIFY_SPACE_DELETED,
            Notice::LeaseLapsed(_) => NOTIFY_LEASE_LAPSED,
        })
    }

    fn body(&self) -> Result<Value, String> {
        match self {
            Notice::Write(write) => write.body(),
            Notice::SpaceDeleted(repo) => Ok(json!({ "space": repo })),
            Notice::LeaseLapsed(repos) => Ok(json!({ "spaces": repos })),
        }
    }
}

pub struct NotifyQueue {
    notices: mpsc::UnboundedSender<Notice>,
    watching_writes: bool,
    settled: AtomicUsize,
}

impl NotifyQueue {
    pub fn channel(syncers: &Syncers) -> (Arc<Self>, mpsc::UnboundedReceiver<Notice>) {
        let (notices, jobs) = mpsc::unbounded_channel();
        (
            Arc::new(Self {
                notices,
                watching_writes: !recipients(syncers, &method(NOTIFY_WRITE)).is_empty(),
                settled: AtomicUsize::new(0),
            }),
            jobs,
        )
    }

    // callers still hold cob locks so this only queues and never waits on the network
    pub(crate) fn write(&self, notice: WriteNotice) {
        let _ = self.notices.send(Notice::Write(notice));
    }

    pub(crate) fn space_deleted(&self, repo: RepoDid) {
        let _ = self.notices.send(Notice::SpaceDeleted(repo));
    }

    pub(crate) fn lease_lapsed(&self, repos: Vec<RepoDid>) {
        let _ = self.notices.send(Notice::LeaseLapsed(repos));
    }

    // private writes check this to skip copying blocks nobody wants
    pub(crate) fn watching_writes(&self) -> bool {
        self.watching_writes
    }

    // finished deliveries plus notices nobody got so tests can wait on it instead of sleeping
    pub fn settled(&self) -> usize {
        self.settled.load(Ordering::SeqCst)
    }

    fn settle(&self) {
        self.settled.fetch_add(1, Ordering::SeqCst);
    }
}

fn recipients(syncers: &Syncers, method: &Nsid) -> Vec<ServiceDid> {
    syncers
        .iter()
        .filter(|syncer| syncer.allows(method))
        .map(|syncer| syncer.did().clone())
        .collect()
}

struct Delivery {
    method: Nsid,
    body: Value,
}

async fn deliver<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    syncer: &ServiceDid,
    delivery: &Delivery,
) {
    let signer = match state.secrets.signer(&state.knot_did) {
        Ok(signer) => signer,
        Err(error) => {
            tracing::error!(%error, "the knot signer is unavailable, so syncers aren't notified");
            return;
        }
    };
    let sent = state.atproto.notify_syncer(
        &signer,
        &*state.entropy,
        syncer,
        &delivery.method,
        &delivery.body,
    );
    match tokio::time::timeout(DELIVERY_TIMEOUT, sent).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::warn!(%syncer, method = %delivery.method, %error, "a syncer wasn't notified")
        }
        Err(_) => tracing::warn!(%syncer, method = %delivery.method, "a syncer timed out"),
    }
}

// use a queue per syncer, a dead one only blocks itself
struct Lanes {
    senders: HashMap<String, mpsc::Sender<Arc<Delivery>>>,
    tasks: JoinSet<()>,
}

impl Lanes {
    fn send<H: HttpTransport, C: Clock>(
        &mut self,
        state: &Arc<XrpcState<H, C>>,
        syncer: &ServiceDid,
        delivery: &Arc<Delivery>,
    ) {
        let lane = self
            .senders
            .entry(syncer.as_str().to_owned())
            .or_insert_with(|| {
                let (sender, mut queued) = mpsc::channel::<Arc<Delivery>>(LANE_DEPTH);
                let (state, syncer) = (Arc::clone(state), syncer.clone());
                self.tasks.spawn(async move {
                    while let Some(delivery) = queued.recv().await {
                        deliver(&state, &syncer, &delivery).await;
                        state.notify.settle();
                    }
                });
                sender
            });
        if lane.try_send(Arc::clone(delivery)).is_err() {
            tracing::warn!(%syncer, "a syncer's notify lane is full or gone, so it recovers through listRepoOps");
            state.notify.settle();
        }
    }
}

async fn dispatch<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    lanes: &mut Lanes,
    notice: Notice,
) {
    let method = notice.method();
    let syncers = recipients(&state.syncers, &method);
    let uncovered = match &notice {
        Notice::Write(write) => {
            state.index.lease_covers(&write.repo, state.now()) != Resolved::Ready(true)
        }
        Notice::SpaceDeleted(_) | Notice::LeaseLapsed(_) => false,
    };
    if syncers.is_empty() || uncovered {
        state.notify.settle();
        return;
    }
    let body = match notice.body() {
        Ok(body) => body,
        Err(error) => {
            tracing::error!(%error, %method, "a notice wouldn't encode, so no syncer gets it");
            state.notify.settle();
            return;
        }
    };
    let delivery = Arc::new(Delivery { method, body });
    for syncer in &syncers {
        lanes.send(state, syncer, &delivery);
    }
}

pub async fn run<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    mut notices: mpsc::UnboundedReceiver<Notice>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut lanes = Lanes {
        senders: HashMap::new(),
        tasks: JoinSet::new(),
    };
    loop {
        tokio::select! {
            notice = notices.recv() => match notice {
                Some(notice) => dispatch(&state, &mut lanes, notice).await,
                None => return,
            },
            _ = shutdown.changed() => return,
        }
    }
}

fn read_covered(
    state: &XrpcState<impl HttpTransport, impl Clock>,
) -> Result<Option<BTreeSet<RepoDid>>, String> {
    let meta = state
        .repos
        .open_meta(&state.knot_did)
        .map_err(|error| error.to_string())?;
    let stored = crate::plc::load::<Vec<RepoDid>>(&meta, &covered_ref())
        .map_err(|error| error.to_string())?;
    Ok(stored.map(|repos| repos.into_iter().collect()))
}

fn write_covered(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    covered: &BTreeSet<RepoDid>,
) -> Result<(), String> {
    let repos: Vec<&RepoDid> = covered.iter().collect();
    let meta = state
        .repos
        .open_meta(&state.knot_did)
        .map_err(|error| error.to_string())?;
    crate::plc::store(&meta, &covered_ref(), Some(&repos)).map_err(|error| error.to_string())
}

// public repos are still readable and deleted ones already got their own notice
fn lapsed_for_real(state: &XrpcState<impl HttpTransport, impl Clock>, repo: &RepoDid) -> bool {
    state.index.visibility_of(repo) == Resolved::Ready(Some(Visibility::Private))
}

#[derive(Default)]
pub struct SweepMemory {
    stored: Option<BTreeSet<RepoDid>>,
    seen: Option<BTreeSet<RepoDid>>,
}

// the covered set is kept on a meta ref so lapses from while the knot was down still get reported
pub async fn sweep<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    memory: &mut SweepMemory,
) {
    let Resolved::Ready(covered) = state.index.covered_private_repos(state.now()) else {
        return;
    };
    if memory.stored.is_none() {
        let reading = Arc::clone(state);
        let read = tokio::task::spawn_blocking(move || read_covered(&reading))
            .await
            .map_err(|error| error.to_string())
            .and_then(|read| read);
        match read {
            Ok(stored) => memory.stored = Some(stored.unwrap_or_default()),
            Err(error) => {
                tracing::warn!(%error, "the covered repos wouldn't read, will retry before reporting any lapse");
                return;
            }
        }
    }
    let previous = memory
        .seen
        .take()
        .or_else(|| memory.stored.clone())
        .unwrap_or_default();
    // a repo whose readers won't load stays covered because we can't tell if it lapsed
    let unknown = covered
        .unknown
        .into_iter()
        .filter(|repo| previous.contains(repo));
    let covered: BTreeSet<RepoDid> = covered
        .live
        .into_iter()
        .map(|(repo, _)| repo)
        .chain(unknown)
        .collect();
    let lapsed: Vec<RepoDid> = previous
        .difference(&covered)
        .filter(|repo| lapsed_for_real(state, repo))
        .cloned()
        .collect();
    for repos in lapsed.chunks(MAX_LAPSED_PER_NOTICE) {
        state.notify.lease_lapsed(repos.to_vec());
    }
    memory.seen = Some(covered.clone());
    if memory.stored.as_ref() != Some(&covered) {
        let writing = Arc::clone(state);
        let target = covered.clone();
        let written = tokio::task::spawn_blocking(move || write_covered(&writing, &target))
            .await
            .map_err(|error| error.to_string())
            .and_then(|written| written);
        match written {
            Ok(()) => memory.stored = Some(covered),
            Err(error) => {
                tracing::warn!(%error, "the covered repos wouldn't persist, will retry");
            }
        }
    }
}

pub async fn run_sweeper<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    shutdown: CancellationToken,
) {
    let mut tick = tokio::time::interval(SWEEP_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let _first = tick.tick().await;
    let mut memory = SweepMemory::default();
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = tick.tick() => sweep(&state, &mut memory).await,
        }
    }
}
