use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use jacquard_common::types::tid::Tid;
use knot_index::Resolved;
use knot_record::chain::{CommitChunk, Op};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, Indexers, Nsid, RefName, RepoDid, ServiceDid, Visibility};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::XrpcState;

const NOTIFY_WRITE: &str = "org.tangled.space.notifyWrite";
const NOTIFY_SPACE_DELETED: &str = "org.tangled.space.notifySpaceDeleted";
const NOTIFY_LEASE_LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
const NOTIFY_LEASE_GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";

const COVERED_REF: &str = "refs/knot/notify-covered";

fn covered_ref() -> RefName {
    RefName::new(COVERED_REF).expect("the covered ref name parses")
}
const SWEEP_INTERVAL: Duration = Duration::from_secs(60);
const DELIVERY_TIMEOUT: Duration = Duration::from_secs(10);
const LANE_DEPTH: usize = 256;
const MAX_SPACES_PER_NOTICE: usize = 100;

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
    SpaceDeleted {
        repo: RepoDid,
        indexers: Vec<ServiceDid>,
    },
    LeaseLapsed {
        indexer: ServiceDid,
        repos: Vec<RepoDid>,
    },
    LeaseGranted {
        indexer: ServiceDid,
        repos: Vec<RepoDid>,
    },
}

impl Notice {
    fn method(&self) -> Nsid {
        method(match self {
            Notice::Write(_) => NOTIFY_WRITE,
            Notice::SpaceDeleted { .. } => NOTIFY_SPACE_DELETED,
            Notice::LeaseLapsed { .. } => NOTIFY_LEASE_LAPSED,
            Notice::LeaseGranted { .. } => NOTIFY_LEASE_GRANTED,
        })
    }

    fn body(&self) -> Result<Value, String> {
        match self {
            Notice::Write(write) => write.body(),
            Notice::SpaceDeleted { repo, .. } => Ok(json!({ "space": repo })),
            Notice::LeaseLapsed { repos, .. } | Notice::LeaseGranted { repos, .. } => {
                Ok(json!({ "spaces": repos }))
            }
        }
    }
}

pub struct NotifyQueue {
    notices: mpsc::UnboundedSender<Notice>,
    settled: AtomicUsize,
}

impl NotifyQueue {
    pub fn channel() -> (Arc<Self>, mpsc::UnboundedReceiver<Notice>) {
        let (notices, jobs) = mpsc::unbounded_channel();
        (
            Arc::new(Self {
                notices,
                settled: AtomicUsize::new(0),
            }),
            jobs,
        )
    }

    // callers still hold cob locks so this only queues and never waits on the network
    pub(crate) fn write(&self, notice: WriteNotice) {
        let _ = self.notices.send(Notice::Write(notice));
    }

    pub(crate) fn space_deleted(&self, repo: RepoDid, listed: &Indexers) {
        let indexers = dids(listed);
        let _ = self.notices.send(Notice::SpaceDeleted { repo, indexers });
    }

    pub(crate) fn lease_lapsed(&self, indexer: ServiceDid, repos: Vec<RepoDid>) {
        let _ = self.notices.send(Notice::LeaseLapsed { indexer, repos });
    }

    pub(crate) fn lease_granted(&self, indexer: ServiceDid, repos: Vec<RepoDid>) {
        let _ = self.notices.send(Notice::LeaseGranted { indexer, repos });
    }

    pub(crate) fn dropped(&self, indexer: &ServiceDid, repo: RepoDid) {
        self.lease_lapsed(indexer.clone(), vec![repo]);
    }

    // finished deliveries plus notices nobody got so tests can wait on it instead of sleeping
    pub fn settled(&self) -> usize {
        self.settled.load(Ordering::SeqCst)
    }

    fn settle(&self) {
        self.settled.fetch_add(1, Ordering::SeqCst);
    }
}

fn dids(listed: &Indexers) -> Vec<ServiceDid> {
    listed.iter().map(|indexer| indexer.did().clone()).collect()
}

fn listed_on(state: &XrpcState<impl HttpTransport, impl Clock>, repo: &RepoDid) -> Vec<ServiceDid> {
    dids(&state.index.indexers_of(repo).ready_or_default())
}

struct Delivery {
    method: Nsid,
    body: Value,
}

async fn deliver<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    indexer: &ServiceDid,
    delivery: &Delivery,
) {
    let signer = match state.secrets.signer(&state.knot_did) {
        Ok(signer) => signer,
        Err(error) => {
            tracing::error!(%error, "the knot signer is unavailable, so indexers aren't notified");
            return;
        }
    };
    let sent = state.atproto.notify_indexer(
        &signer,
        &*state.entropy,
        indexer,
        &delivery.method,
        &delivery.body,
    );
    match tokio::time::timeout(DELIVERY_TIMEOUT, sent).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::warn!(%indexer, method = %delivery.method, %error, "an indexer wasn't notified")
        }
        Err(_) => tracing::warn!(%indexer, method = %delivery.method, "an indexer timed out"),
    }
}

// use a queue per indexer, a dead one only blocks itself
struct Lanes {
    senders: HashMap<String, mpsc::Sender<Arc<Delivery>>>,
    tasks: JoinSet<()>,
}

impl Lanes {
    fn send<H: HttpTransport, C: Clock>(
        &mut self,
        state: &Arc<XrpcState<H, C>>,
        indexer: &ServiceDid,
        delivery: &Arc<Delivery>,
    ) {
        let lane = self
            .senders
            .entry(indexer.as_str().to_owned())
            .or_insert_with(|| {
                let (sender, mut queued) = mpsc::channel::<Arc<Delivery>>(LANE_DEPTH);
                let (state, indexer) = (Arc::clone(state), indexer.clone());
                self.tasks.spawn(async move {
                    while let Some(delivery) = queued.recv().await {
                        deliver(&state, &indexer, &delivery).await;
                        state.notify.settle();
                    }
                });
                sender
            });
        if lane.try_send(Arc::clone(delivery)).is_err() {
            tracing::warn!(%indexer, "an indexer's notify lane is full or gone, so it recovers through listRepoOps");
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
    let indexers = match &notice {
        Notice::Write(write) => {
            let now = state.now();
            let mut leased = listed_on(state, &write.repo);
            leased.retain(|indexer| {
                state
                    .index
                    .lease_expiry(&write.repo, indexer, now)
                    .is_some()
            });
            leased
        }
        Notice::SpaceDeleted { indexers, .. } => indexers.clone(),
        Notice::LeaseLapsed { indexer, .. } | Notice::LeaseGranted { indexer, .. } => {
            vec![indexer.clone()]
        }
    };
    if indexers.is_empty() {
        state.notify.settle();
        return;
    }
    let body = match notice.body() {
        Ok(body) => body,
        Err(error) => {
            tracing::error!(%error, %method, "a notice wouldn't encode, so no indexer gets it");
            state.notify.settle();
            return;
        }
    };
    let delivery = Arc::new(Delivery { method, body });
    for indexer in &indexers {
        lanes.send(state, indexer, &delivery);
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

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Covered {
    space: RepoDid,
    indexer: ServiceDid,
}

// an old shape reads as empty and loses the lapses it held
fn read_covered(
    state: &XrpcState<impl HttpTransport, impl Clock>,
) -> Result<Option<BTreeSet<Covered>>, String> {
    let meta = state
        .repos
        .open_meta(&state.knot_did)
        .map_err(|error| error.to_string())?;
    let stored =
        crate::plc::load::<Value>(&meta, &covered_ref()).map_err(|error| error.to_string())?;
    Ok(stored.map(|stored| {
        serde_json::from_value::<Vec<Covered>>(stored)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "the saved covered set is in an old shape, so it starts empty");
                Vec::new()
            })
            .into_iter()
            .collect()
    }))
}

fn write_covered(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    covered: &BTreeSet<Covered>,
) -> Result<(), String> {
    let pairs: Vec<&Covered> = covered.iter().collect();
    let meta = state
        .repos
        .open_meta(&state.knot_did)
        .map_err(|error| error.to_string())?;
    crate::plc::store(&meta, &covered_ref(), Some(&pairs)).map_err(|error| error.to_string())
}

// public repos don't lapse, and deleted or blocked ones were already told. an entry whose editor
// lost access still counts here, because nobody told that indexer it stopped
fn lapse_notice_for(state: &XrpcState<impl HttpTransport, impl Clock>, pair: &Covered) -> bool {
    state.index.visibility_of(&pair.space) == Resolved::Ready(Some(Visibility::Private))
        && matches!(
            state
                .index
                .indexer_entry(&pair.space, &AccountDid::from(&pair.indexer)),
            Resolved::Ready(Some(_))
        )
}

fn per_indexer<'a>(
    pairs: impl Iterator<Item = &'a Covered>,
) -> impl Iterator<Item = (ServiceDid, Vec<RepoDid>)> {
    let mut grouped: BTreeMap<ServiceDid, Vec<RepoDid>> = BTreeMap::new();
    pairs.for_each(|pair| {
        grouped
            .entry(pair.indexer.clone())
            .or_default()
            .push(pair.space.clone());
    });
    grouped.into_iter().flat_map(|(indexer, repos)| {
        repos
            .chunks(MAX_SPACES_PER_NOTICE)
            .map(|repos| (indexer.clone(), repos.to_vec()))
            .collect::<Vec<_>>()
    })
}

#[derive(Default)]
pub struct SweepMemory {
    stored: Option<BTreeSet<Covered>>,
    seen: Option<BTreeSet<Covered>>,
}

// keep the covered set on a meta ref, or a restart misses lapses and grants from while it was down
pub async fn sweep<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    memory: &mut SweepMemory,
) {
    let Resolved::Ready(covered) = state.index.covered_pairs(state.now()) else {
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
                tracing::warn!(%error, "the covered repos wouldn't read, retrying before reporting anything");
                return;
            }
        }
    }
    let previous = memory
        .seen
        .take()
        .or_else(|| memory.stored.clone())
        .unwrap_or_default();
    // a pair whose indexer list won't load stays covered because we can't tell if it lapsed
    let unknown = covered
        .unknown
        .into_iter()
        .map(|(space, indexer)| Covered { space, indexer })
        .filter(|pair| previous.contains(pair));
    let covered: BTreeSet<Covered> = covered
        .live
        .into_iter()
        .map(|(space, indexer, _)| Covered { space, indexer })
        .chain(unknown)
        .collect();
    let lapsed = previous
        .difference(&covered)
        .filter(|pair| lapse_notice_for(state, pair));
    for (indexer, repos) in per_indexer(lapsed) {
        state.notify.lease_lapsed(indexer, repos);
    }
    for (indexer, repos) in per_indexer(covered.difference(&previous)) {
        state.notify.lease_granted(indexer, repos);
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
