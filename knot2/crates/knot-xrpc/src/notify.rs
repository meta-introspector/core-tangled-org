use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use jacquard_common::types::tid::Tid;
use knot_index::Resolved;
use knot_record::chain::{CommitChunk, Op};
use knot_runtime::{Clock, HttpTransport, NetworkError};
use knot_types::{
    AccountDid, Nsid, RefName, RepoDid, ServiceDid, UnixSeconds, Visibility, WriteNoticeScope,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::XrpcState;

mod registrations;
pub(crate) use registrations::{REGISTER_ROUTE, register};
use registrations::{Recipient, Registrations};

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
const WRITE_RETRIES: [Duration; 2] = [Duration::from_millis(250), Duration::from_millis(500)];
const LANE_DEPTH: usize = 256;
const MAX_SPACES_PER_NOTICE: usize = 1_000;
// same size as bobbin's notice payload limit
const MAX_INLINE_NOTICE_BYTES: usize = 64 * 1024;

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

    fn body(&self, scope: WriteNoticeScope) -> Result<Value, String> {
        let ops = self
            .ops
            .iter()
            .map(|(op, record)| op_json(op, record.as_deref(), scope.values()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut body = json!({
            "space": self.repo,
            "rev": self.rev,
            "ops": ops,
        });
        if scope.blocks() {
            body["blocks"] = json!({
                "$bytes": base64::engine::general_purpose::STANDARD_NO_PAD.encode(&self.blocks)
            });
        }
        if let Some(prev) = &self.prev_rev {
            body["prevRev"] = json!(prev);
        }
        Ok(body)
    }
}

fn op_json(op: &Op, record: Option<&[u8]>, include_value: bool) -> Result<Value, String> {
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
        if include_value {
            let record = record.ok_or_else(|| format!("{} has no record block", op.key()))?;
            body["value"] =
                crate::atproto::record_value(record).map_err(|error| error.to_string())?;
        }
    }
    if let Some(prev) = op.prev() {
        body["prev"] = json!(prev.to_string());
    }
    Ok(body)
}

enum Delivered {
    Yes,
    Partial(BTreeSet<RepoDid>),
    No,
}

impl Delivered {
    fn includes(&self, space: &RepoDid) -> bool {
        match self {
            Self::Yes => true,
            Self::Partial(spaces) => spaces.contains(space),
            Self::No => false,
        }
    }
}

enum Outcome {
    Receipt(oneshot::Sender<Delivered>),
    Grant(Arc<NotifyQueue>, Covered, UnixSeconds),
}

pub(crate) struct Receipt(oneshot::Receiver<Delivered>);

impl Outcome {
    fn report(self, delivered: Delivered) {
        match self {
            Self::Receipt(sender) => {
                let _ = sender.send(delivered);
            }
            Self::Grant(queue, pair, expiry) if delivered.includes(&pair.space) => {
                queue.ungranted().remove(&pair);
                queue.announced().insert(pair, expiry);
            }
            Self::Grant(..) => (),
        }
    }
}

impl Receipt {
    async fn delivered(self) -> Delivered {
        self.0.await.unwrap_or(Delivered::No)
    }
}

pub struct Notice(Job);

enum Job {
    Write(WriteNotice),
    Broadcast(Payload, Vec<ServiceDid>),
    Send(Payload, Recipient, Outcome),
    GrantNow(ServiceDid, RepoDid, UnixSeconds),
    Retired(Vec<Recipient>),
}

enum Payload {
    Write(WriteNotice),
    SpaceDeleted(RepoDid, UnixSeconds),
    LeaseLapsed(Vec<(RepoDid, UnixSeconds)>),
    LeaseGranted(Vec<RepoDid>),
}

impl Payload {
    fn method(&self) -> Nsid {
        method(match self {
            Self::Write(_) => NOTIFY_WRITE,
            Self::SpaceDeleted(..) => NOTIFY_SPACE_DELETED,
            Self::LeaseLapsed(_) => NOTIFY_LEASE_LAPSED,
            Self::LeaseGranted(_) => NOTIFY_LEASE_GRANTED,
        })
    }

    fn delivery(self) -> Result<Delivery, String> {
        let method = self.method();
        let payload = match self {
            Self::Write(write) => {
                let bodies = WriteBodies::new(&write)?;
                DeliveryBody::Write(write.repo, bodies)
            }
            Self::SpaceDeleted(repo, expiry) => {
                DeliveryBody::Delete(encode(&json!({ "space": repo }))?, expiry)
            }
            Self::LeaseLapsed(repos) => {
                let spaces: Vec<_> = repos.iter().map(|(repo, _)| repo).collect();
                DeliveryBody::Lapse(encode(&json!({ "spaces": spaces }))?, repos)
            }
            Self::LeaseGranted(repos) => DeliveryBody::Grant(repos),
        };
        Ok(Delivery { method, payload })
    }
}

fn encode(value: &Value) -> Result<Bytes, String> {
    serde_json::to_vec(value)
        .map(Bytes::from)
        .map_err(|error| error.to_string())
}

pub struct NotifyQueue {
    notices: mpsc::UnboundedSender<Notice>,
    registrations: Registrations,
    settled: AtomicUsize,
    announced: Mutex<Coverage>,
    ungranted: Mutex<BTreeSet<Covered>>,
}

impl NotifyQueue {
    pub fn channel() -> (Arc<Self>, mpsc::UnboundedReceiver<Notice>) {
        let (notices, jobs) = mpsc::unbounded_channel();
        (
            Arc::new(Self {
                notices,
                registrations: Registrations::default(),
                settled: AtomicUsize::new(0),
                announced: Mutex::default(),
                ungranted: Mutex::default(),
            }),
            jobs,
        )
    }

    fn queue(&self, job: Job) {
        let _ = self.notices.send(Notice(job));
    }

    // callers still hold cob locks so this only queues and never waits on the network
    pub(crate) fn write(&self, notice: WriteNotice) {
        self.queue(Job::Write(notice));
    }

    pub(crate) fn space_deleted(&self, repo: &RepoDid, leased: Vec<(ServiceDid, UnixSeconds)>) {
        let mut by_expiry = BTreeMap::<_, Vec<_>>::new();
        for (indexer, expiry) in leased {
            by_expiry.entry(expiry).or_default().push(indexer);
        }
        for (expiry, indexers) in by_expiry {
            self.queue(Job::Broadcast(
                Payload::SpaceDeleted(repo.clone(), expiry),
                indexers,
            ));
        }
    }

    fn send(&self, recipient: Recipient, payload: Payload) -> Receipt {
        let (sender, receiver) = oneshot::channel();
        self.queue(Job::Send(payload, recipient, Outcome::Receipt(sender)));
        Receipt(receiver)
    }

    pub(crate) fn lease_granted_now(
        &self,
        indexer: ServiceDid,
        space: RepoDid,
        expiry: UnixSeconds,
    ) {
        self.queue(Job::GrantNow(indexer, space, expiry));
    }

    fn grant_outcome(
        self: &Arc<Self>,
        recipient: &Recipient,
        space: &RepoDid,
        expiry: UnixSeconds,
    ) -> Outcome {
        let pair = Covered {
            space: space.clone(),
            recipient: recipient.clone(),
        };
        self.ungranted().insert(pair.clone());
        Outcome::Grant(Arc::clone(self), pair, expiry)
    }

    fn retire(&self, retired: Vec<Recipient>) {
        if !retired.is_empty() {
            self.queue(Job::Retired(retired));
        }
    }

    fn announced(&self) -> MutexGuard<'_, Coverage> {
        self.announced
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn take_announced(&self) -> Coverage {
        std::mem::take(&mut *self.announced())
    }

    fn ungranted(&self) -> MutexGuard<'_, BTreeSet<Covered>> {
        self.ungranted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn take_ungranted(&self) -> BTreeSet<Covered> {
        std::mem::take(&mut *self.ungranted())
    }

    pub(crate) fn dropped(&self, indexer: &ServiceDid, repo: RepoDid, expiry: UnixSeconds) {
        self.queue(Job::Broadcast(
            Payload::LeaseLapsed(vec![(repo, expiry)]),
            vec![indexer.clone()],
        ));
    }

    // finished deliveries plus notices nobody got so tests can wait on it instead of sleeping
    pub fn settled(&self) -> usize {
        self.settled.load(Ordering::SeqCst)
    }

    fn settle(&self) {
        self.settled.fetch_add(1, Ordering::SeqCst);
    }
}

fn listed_on(state: &XrpcState<impl HttpTransport, impl Clock>, repo: &RepoDid) -> Vec<ServiceDid> {
    state
        .index
        .indexers_of(repo)
        .ready_or_default()
        .iter()
        .map(|indexer| indexer.did().clone())
        .collect()
}

struct WriteBodies([Bytes; 4]);

impl WriteBodies {
    fn new(write: &WriteNotice) -> Result<Self, String> {
        use WriteNoticeScope::{Bare, Blocks, Full, Values};

        let bare = encode(&write.body(Bare)?)?;
        let mut bodies = std::array::from_fn(|_| bare.clone());
        let blocks_fit = base64::encoded_len(write.blocks.len(), false)
            .is_some_and(|len| len < MAX_INLINE_NOTICE_BYTES);
        for scope in [Values, Blocks, Full] {
            if (!scope.blocks() || blocks_fit)
                && let Ok(inline) = write.body(scope).and_then(|body| encode(&body))
                && inline.len() <= MAX_INLINE_NOTICE_BYTES
            {
                bodies[scope as usize] = inline;
            }
        }
        Ok(Self(bodies))
    }

    fn for_scope(&self, scope: WriteNoticeScope) -> Bytes {
        self.0[scope as usize].clone()
    }
}

struct Delivery {
    method: Nsid,
    payload: DeliveryBody,
}

enum DeliveryBody {
    Write(RepoDid, WriteBodies),
    Delete(Bytes, UnixSeconds),
    Grant(Vec<RepoDid>),
    Lapse(Bytes, Vec<(RepoDid, UnixSeconds)>),
}

fn read_scope(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    repo: &RepoDid,
    did: &AccountDid,
) -> Option<WriteNoticeScope> {
    let Resolved::Ready(Some(entry)) = state.index.indexer_on(repo, did) else {
        return None;
    };
    let default = state.indexers.get(did);
    let methods = || {
        entry
            .lxm()
            .iter()
            .chain(default.into_iter().flat_map(|entry| entry.lxm()))
    };
    methods()
        .any(|method| crate::indexer_may_call(method.as_str()))
        .then(|| {
            WriteNoticeScope::from_methods(|name| methods().any(|method| method.as_str() == name))
        })
}

impl Delivery {
    fn body_for(
        &self,
        state: &XrpcState<impl HttpTransport, impl Clock>,
        indexer: &ServiceDid,
    ) -> Option<(Bytes, Delivered)> {
        let now = state.now();
        let did = AccountDid::from(indexer);
        let private = |repo: &RepoDid| {
            state.index.visibility_of(repo) == Resolved::Ready(Some(Visibility::Private))
        };
        let live = |repo: &RepoDid| state.index.lease_expiry(repo, indexer, now).is_some();
        match &self.payload {
            DeliveryBody::Write(repo, bodies) if private(repo) && live(repo) => {
                let scope = read_scope(state, repo, &did)?;
                Some((bodies.for_scope(scope), Delivered::Yes))
            }
            DeliveryBody::Delete(body, expiry) if *expiry > now => {
                Some((body.clone(), Delivered::Yes))
            }
            DeliveryBody::Grant(repos) => {
                let eligible: Vec<_> = repos
                    .iter()
                    .filter_map(|repo| {
                        if !private(repo) || read_scope(state, repo, &did).is_none() {
                            return None;
                        }
                        let expiry = state.index.lease_expiry(repo, indexer, now)?;
                        Some((repo, crate::out::datetime_of(expiry)))
                    })
                    .collect();
                if eligible.is_empty() {
                    return None;
                }
                let spaces: Vec<_> = eligible.iter().map(|(repo, _)| *repo).collect();
                let leases: Vec<_> = eligible
                    .iter()
                    .map(|(repo, expiry)| json!({ "space": repo, "expiresAt": expiry }))
                    .collect();
                let body = encode(&json!({ "spaces": spaces, "leases": leases })).ok()?;
                let delivered = if eligible.len() == repos.len() {
                    Delivered::Yes
                } else {
                    Delivered::Partial(spaces.into_iter().cloned().collect())
                };
                Some((body, delivered))
            }
            DeliveryBody::Lapse(body, repos) => Self::filtered_spaces(
                body,
                repos.len(),
                repos.iter().filter_map(|(repo, expiry)| {
                    (*expiry > now && private(repo) && !live(repo)).then_some(repo)
                }),
            ),
            _ => None,
        }
    }

    fn filtered_spaces<'a>(
        body: &Bytes,
        original_len: usize,
        eligible: impl Iterator<Item = &'a RepoDid>,
    ) -> Option<(Bytes, Delivered)> {
        let eligible: Vec<_> = eligible.collect();
        if eligible.is_empty() {
            None
        } else if eligible.len() == original_len {
            Some((body.clone(), Delivered::Yes))
        } else {
            let body = serde_json::to_vec(&json!({ "spaces": &eligible })).ok()?;
            Some((
                Bytes::from(body),
                Delivered::Partial(eligible.into_iter().cloned().collect()),
            ))
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum PostError {
    #[error("the knot signer is unavailable: {0}")]
    Signer(String),
    #[error("the endpoint timed out")]
    Timeout,
    #[error(transparent)]
    Transport(#[from] knot_atproto::AtprotoError),
}

impl PostError {
    fn write_retry_delay(&self, backoff: Duration) -> Option<Duration> {
        use knot_atproto::AtprotoError;

        match self {
            Self::Transport(AtprotoError::IndexerRefused {
                status,
                retry_after,
                ..
            }) if matches!(status.get(), 429 | 500..=599) => {
                Some(backoff.max(retry_after.unwrap_or_default()))
            }
            Self::Timeout | Self::Transport(AtprotoError::Network(NetworkError::Timeout(_))) => {
                Some(backoff)
            }
            _ => None,
        }
    }
}

async fn post<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    indexer: &ServiceDid,
    endpoint: &Url,
    method: &Nsid,
    body: Bytes,
    timeout: Duration,
) -> Result<Bytes, PostError> {
    let signer = state
        .secrets
        .signer(&state.knot_did)
        .map_err(|error| PostError::Signer(error.to_string()))?;
    let auth = knot_atproto::ServiceAuth::new(&signer, &*state.entropy);
    let sent = state
        .atproto
        .post_to_indexer(&auth, indexer, endpoint, method, body);
    tokio::time::timeout(timeout, sent)
        .await
        .map_err(|_| PostError::Timeout)?
        .map_err(PostError::from)
}

async fn deliver<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    recipient: &Recipient,
    delivery: &Delivery,
) -> Delivered {
    let registry = &state.notify.registrations;
    let indexer = &recipient.indexer;
    let retries: &[Duration] = if matches!(&delivery.payload, DeliveryBody::Write(..)) {
        &WRITE_RETRIES
    } else {
        &[]
    };
    let mut retries = retries.iter().copied();
    let mut deadline = None;
    let (endpoint, sent, delivered) = loop {
        let endpoint = match registry.endpoint(state, recipient).await {
            Ok(Some(endpoint)) => endpoint,
            Ok(None) => return Delivered::No,
            Err(error) => {
                tracing::warn!(%error, "notify registrations wouldn't read");
                return Delivered::No;
            }
        };
        let Some((body, delivered)) = delivery.body_for(state, indexer) else {
            return Delivered::No;
        };
        let deadline = *deadline.get_or_insert_with(|| Instant::now() + DELIVERY_TIMEOUT);
        let remaining = deadline.saturating_duration_since(Instant::now());
        let sent = if remaining.is_zero() {
            Err(PostError::Timeout)
        } else {
            post(state, indexer, &endpoint, &delivery.method, body, remaining).await
        };
        if let Err(error) = &sent
            && let Some(backoff) = retries.next()
            && let Some(delay) = error.write_retry_delay(backoff)
            && delay < deadline.saturating_duration_since(Instant::now())
        {
            tokio::time::sleep(delay).await;
        } else {
            break (endpoint, sent, delivered);
        }
    };
    if let Err(error) = &sent {
        tracing::warn!(%indexer, %endpoint, method = %delivery.method, %error, "an indexer wasn't notified");
    }
    if !matches!(&sent, Err(PostError::Signer(_)))
        && let Err(error) = registry.heard(state, recipient, sent.is_ok()).await
    {
        tracing::warn!(%error, "notify delivery health wouldn't persist");
    }
    if sent.is_ok() {
        delivered
    } else {
        Delivered::No
    }
}

type Queued = (Arc<Delivery>, Option<Outcome>);

// one lane per registration so a dead instance only blocks itself
struct Lanes {
    senders: BTreeMap<Recipient, mpsc::Sender<Queued>>,
    tasks: JoinSet<()>,
}

impl Lanes {
    fn send<H: HttpTransport, C: Clock>(
        &mut self,
        state: &Arc<XrpcState<H, C>>,
        recipient: Recipient,
        delivery: &Arc<Delivery>,
        outcome: Option<Outcome>,
    ) {
        let lane = self.senders.entry(recipient.clone()).or_insert_with(|| {
            let (sender, mut queued) = mpsc::channel::<Queued>(LANE_DEPTH);
            let (state, recipient) = (Arc::clone(state), recipient.clone());
            self.tasks.spawn(async move {
                while let Some((delivery, outcome)) = queued.recv().await {
                    let delivered = deliver(&state, &recipient, &delivery).await;
                    if let Some(outcome) = outcome {
                        outcome.report(delivered);
                    }
                    state.notify.settle();
                }
            });
            sender
        });
        if lane.try_send((Arc::clone(delivery), outcome)).is_err() {
            tracing::warn!(indexer = %recipient.indexer, "an indexer's notify lane is full or gone, so it recovers through listRepoOps");
            state.notify.settle();
        }
    }
}

async fn dispatch<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    lanes: &mut Lanes,
    notice: Notice,
) {
    let (payload, indexers, audience, grant) = match notice.0 {
        Job::Write(write) => {
            let now = state.now();
            let mut leased = listed_on(state, &write.repo);
            leased.retain(|indexer| {
                state
                    .index
                    .lease_expiry(&write.repo, indexer, now)
                    .is_some()
            });
            (Payload::Write(write), leased, None, None)
        }
        Job::Broadcast(payload, indexers) => (payload, indexers, None, None),
        Job::Send(payload, recipient, outcome) => {
            (payload, Vec::new(), Some((recipient, outcome)), None)
        }
        Job::GrantNow(indexer, space, expiry) => (
            Payload::LeaseGranted(vec![space.clone()]),
            vec![indexer],
            None,
            Some((space, expiry)),
        ),
        Job::Retired(retired) => {
            for recipient in retired {
                lanes.senders.remove(&recipient);
            }
            return;
        }
    };
    let recipients = match audience {
        Some((recipient, outcome)) => {
            if !matches!(
                state.notify.registrations.endpoint(state, &recipient).await,
                Ok(Some(_))
            ) {
                state.notify.settle();
                return;
            }
            vec![(recipient, Some(outcome))]
        }
        None if indexers.is_empty() => {
            state.notify.settle();
            return;
        }
        None => {
            match state
                .notify
                .registrations
                .recipients(state, &indexers)
                .await
            {
                Ok((recipients, unregistered)) => {
                    for _ in 0..unregistered {
                        state.notify.settle();
                    }
                    recipients
                        .into_iter()
                        .map(|recipient| {
                            let outcome = grant.as_ref().map(|(space, expiry)| {
                                state.notify.grant_outcome(&recipient, space, *expiry)
                            });
                            (recipient, outcome)
                        })
                        .collect()
                }
                Err(error) => {
                    tracing::warn!(%error, "notify registrations wouldn't read");
                    state.notify.settle();
                    return;
                }
            }
        }
    };
    if recipients.is_empty() {
        return;
    }
    let method = payload.method();
    let delivery = match payload.delivery() {
        Ok(delivery) => Arc::new(delivery),
        Err(error) => {
            tracing::error!(%error, %method, "a notice wouldn't encode, so no indexer gets it");
            state.notify.settle();
            return;
        }
    };
    for (recipient, outcome) in recipients {
        lanes.send(state, recipient, &delivery, outcome);
    }
}

pub async fn run<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    mut notices: mpsc::UnboundedReceiver<Notice>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut lanes = Lanes {
        senders: BTreeMap::new(),
        tasks: JoinSet::new(),
    };
    loop {
        tokio::select! {
            notice = notices.recv() => match notice {
                Some(notice) => dispatch(&state, &mut lanes, notice).await,
                None => return,
            },
            _ = lanes.tasks.join_next(), if !lanes.tasks.is_empty() => (),
            _ = shutdown.changed() => return,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Covered {
    space: RepoDid,
    #[serde(flatten)]
    recipient: Recipient,
}

type Coverage = BTreeMap<Covered, UnixSeconds>;

fn extend_coverage(covered: &mut Coverage, heard: Coverage) {
    for (pair, expiry) in heard {
        covered
            .entry(pair)
            .and_modify(|known| *known = (*known).max(expiry))
            .or_insert(expiry);
    }
}

#[derive(Serialize, Deserialize)]
struct CoveredLease {
    #[serde(flatten)]
    pair: Covered,
    expires_at: UnixSeconds,
}

fn read_covered(
    state: &XrpcState<impl HttpTransport, impl Clock>,
) -> Result<Option<Coverage>, String> {
    let meta = state
        .repos
        .open_meta(&state.knot_did)
        .map_err(|error| error.to_string())?;
    let stored =
        crate::plc::load::<Value>(&meta, &covered_ref()).map_err(|error| error.to_string())?;
    Ok(stored.map(|stored| {
        serde_json::from_value::<Vec<CoveredLease>>(stored)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "the saved covered set is in an old shape, so it starts empty");
                Vec::new()
            })
            .into_iter()
            .map(|lease| (lease.pair, lease.expires_at))
            .collect()
    }))
}

fn write_covered(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    covered: &Coverage,
) -> Result<(), String> {
    let pairs: Vec<_> = covered
        .iter()
        .map(|(pair, &expires_at)| CoveredLease {
            pair: pair.clone(),
            expires_at,
        })
        .collect();
    let meta = state
        .repos
        .open_meta(&state.knot_did)
        .map_err(|error| error.to_string())?;
    crate::plc::store(&meta, &covered_ref(), Some(&pairs)).map_err(|error| error.to_string())
}

fn per_recipient<'a>(
    pairs: impl Iterator<Item = (&'a Covered, UnixSeconds)>,
) -> impl Iterator<Item = (Recipient, Vec<(RepoDid, UnixSeconds)>)> {
    let mut grouped: BTreeMap<Recipient, Vec<_>> = BTreeMap::new();
    for (pair, expiry) in pairs {
        grouped
            .entry(pair.recipient.clone())
            .or_default()
            .push((pair.space.clone(), expiry));
    }
    grouped.into_iter().flat_map(|(recipient, repos)| {
        repos
            .chunks(MAX_SPACES_PER_NOTICE)
            .map(|repos| (recipient.clone(), repos.to_vec()))
            .collect::<Vec<_>>()
    })
}

#[derive(Default)]
pub struct SweepMemory {
    stored: Option<Coverage>,
    seen: Option<Coverage>,
    // failed refresh grants to retry even when `previous` still has the pair
    regrant: BTreeSet<Covered>,
}

// keep the covered set on a meta ref, or a restart misses lapses and grants from while it was down
pub async fn sweep<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    memory: &mut SweepMemory,
) {
    let registry = &state.notify.registrations;
    let now = state.now();
    let Resolved::Ready(covered) = state.index.covered_pairs(now) else {
        return;
    };
    let registrations = match registry.snapshot(state).await {
        Ok(registrations) => registrations,
        Err(error) => {
            tracing::warn!(%error, "notify registrations wouldn't read");
            return;
        }
    };
    let active: BTreeSet<_> = registrations.values().flatten().collect();
    let pairs = |space: RepoDid, did: ServiceDid| {
        registrations
            .get(&did)
            .into_iter()
            .flatten()
            .map(move |recipient| Covered {
                space: space.clone(),
                recipient: recipient.clone(),
            })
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
    let mut previous = memory
        .seen
        .take()
        .or_else(|| memory.stored.clone())
        .unwrap_or_default();
    let announced = state.notify.take_announced();
    memory.regrant.extend(state.notify.take_ungranted());
    extend_coverage(&mut previous, announced);
    previous.retain(|pair, _| active.contains(&pair.recipient));
    // a pair whose list can't be read stays covered without a grant, or one bad read would lapse it
    let unknown: BTreeSet<Covered> = covered
        .unknown
        .into_iter()
        .flat_map(|(space, indexer)| pairs(space, indexer))
        .filter(|pair| previous.contains_key(pair))
        .collect();
    let covered: Coverage = covered
        .live
        .into_iter()
        .flat_map(|(space, indexer, expiry)| pairs(space, indexer).map(move |pair| (pair, expiry)))
        .collect();
    memory
        .regrant
        .retain(|pair| covered.contains_key(pair) || unknown.contains(pair));
    let mut next = previous.clone();
    let mut lapsed = Vec::new();
    let mut deleted = Vec::new();
    for (pair, &expiry) in &previous {
        if let Some(&renewed) = covered.get(pair) {
            if renewed != expiry {
                next.insert(pair.clone(), renewed);
            }
        } else if unknown.contains(pair) {
            continue;
        } else if expiry <= now {
            next.remove(pair);
        } else if state.index.visibility_of(&pair.space)
            == Resolved::Ready(Some(Visibility::Private))
        {
            lapsed.push((pair, expiry));
        } else if state.index.visibility_of(&pair.space) == Resolved::Ready(None) {
            let receipt = state.notify.send(
                pair.recipient.clone(),
                Payload::SpaceDeleted(pair.space.clone(), expiry),
            );
            deleted.push((pair, receipt));
        } else {
            next.remove(pair);
        }
    }
    let lapsed: Vec<_> = per_recipient(lapsed.into_iter())
        .map(|(recipient, repos)| {
            let receipt = state
                .notify
                .send(recipient.clone(), Payload::LeaseLapsed(repos.clone()));
            (recipient, repos, receipt)
        })
        .collect();
    let ungranted = covered
        .iter()
        .filter(|(pair, _)| !previous.contains_key(*pair) || memory.regrant.contains(*pair))
        .map(|(pair, &expiry)| (pair, expiry));
    let granted: Vec<_> = per_recipient(ungranted)
        .map(|(recipient, repos)| {
            let receipt = state.notify.send(
                recipient.clone(),
                Payload::LeaseGranted(repos.iter().map(|(repo, _)| repo.clone()).collect()),
            );
            (recipient, repos, receipt)
        })
        .collect();
    for (recipient, repos, receipt) in lapsed {
        let delivered = receipt.delivered().await;
        for (space, _) in repos
            .into_iter()
            .filter(|(space, _)| delivered.includes(space))
        {
            next.remove(&Covered {
                space,
                recipient: recipient.clone(),
            });
        }
    }
    for (pair, receipt) in deleted {
        if receipt.delivered().await.includes(&pair.space) {
            next.remove(pair);
        }
    }
    for (recipient, repos, receipt) in granted {
        let delivered = receipt.delivered().await;
        for (space, expiry) in repos
            .into_iter()
            .filter(|(space, _)| delivered.includes(space))
        {
            let pair = Covered {
                space,
                recipient: recipient.clone(),
            };
            memory.regrant.remove(&pair);
            next.insert(pair, expiry);
        }
    }
    let still_covered: BTreeSet<_> = next.keys().map(|pair| &pair.recipient.indexer).collect();
    let unlisted = registrations
        .keys()
        .filter(|did| !still_covered.contains(did));
    match registry.prune(state, unlisted).await {
        Ok(retired) if !retired.is_empty() => {
            let retired: BTreeSet<_> = retired.into_iter().collect();
            next.retain(|pair, _| !retired.contains(&pair.recipient));
        }
        Ok(_) => (),
        Err(error) => tracing::warn!(%error, "unlisted notify registrations wouldn't prune"),
    }
    memory.seen = Some(next.clone());
    if memory.stored.as_ref() != Some(&next) {
        let writing = Arc::clone(state);
        let target = next.clone();
        let written = tokio::task::spawn_blocking(move || write_covered(&writing, &target))
            .await
            .map_err(|error| error.to_string())
            .and_then(|written| written);
        match written {
            Ok(()) => memory.stored = Some(next),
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
            () = shutdown.cancelled() => return keep_announced(&state, memory).await,
            _ = tick.tick() => sweep(&state, &mut memory).await,
        }
    }
}

// a refresh's grant is only in memory until a sweep stores it, and a restart would lose its lapse
async fn keep_announced<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    memory: SweepMemory,
) {
    let announced = state.notify.take_announced();
    if announced.is_empty() {
        return;
    }
    let keeping = Arc::clone(state);
    let kept = tokio::task::spawn_blocking(move || {
        let mut covered = match memory.seen.or(memory.stored) {
            Some(covered) => covered,
            None => read_covered(&keeping)?.unwrap_or_default(),
        };
        extend_coverage(&mut covered, announced);
        write_covered(&keeping, &covered)
    })
    .await
    .map_err(|error| error.to_string())
    .and_then(|kept| kept);
    if let Err(error) = kept {
        tracing::warn!(%error, "the grants since the last sweep wouldn't persist, so their lapses may not go out");
    }
}
