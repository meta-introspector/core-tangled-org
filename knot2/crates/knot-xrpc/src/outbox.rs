use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use knot_atproto::{Atproto, AtprotoError, PointerAuthorizer, ServiceAuth, SpindleAnswer};
use knot_index::Resolved;
use knot_resource::{FileMode, atomic_write_bytes};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{RepoDid, ServiceDid, UnixSeconds};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, oneshot};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;

use crate::XrpcState;

const FILE: &str = "spindle-outbox.json";

#[derive(Debug, Clone, Copy)]
pub struct OutboxLimits {
    pub backoff_base: Duration,
    pub backoff_cap: Duration,
    pub max_age: Duration,
    pub max_entries: usize,
    pub max_per_spindle: usize,
    pub max_per_repo: usize,
    pub give_up_after: u32,
    pub max_in_flight_per_spindle: usize,
    pub delivery_timeout: Duration,
}

impl Default for OutboxLimits {
    fn default() -> Self {
        Self {
            backoff_base: Duration::from_secs(1),
            backoff_cap: Duration::from_secs(60),
            max_age: Duration::from_secs(3 * 24 * 60 * 60),
            max_entries: 1_000,
            // a tenant's dead spindle can only crowd out its own events
            max_per_spindle: 200,
            // a repo the spindle keeps failing can only crowd out its own events
            max_per_repo: 100,
            // about an hour at the backoff cap, and only if the spindle takes other repos' events meanwhile
            give_up_after: 60,
            max_in_flight_per_spindle: 64,
            // longer than the http client's own timeouts because it only catches what slips past them
            delivery_timeout: Duration::from_secs(120),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct Entry {
    id: u64,
    pub(crate) spindle: ServiceDid,
    pub(crate) repo: RepoDid,
    pub(crate) ref_name: String,
    pub(crate) body: serde_json::Value,
    queued_at: UnixSeconds,
}

struct Backoff {
    failures: u32,
    retry_at: Instant,
    since: Instant,
}

struct Inner {
    entries: VecDeque<Entry>,
    next_id: u64,
    // keyed by the lane's head entry, so its next entry starts over
    backoff: HashMap<u64, Backoff>,
    spindles: HashMap<ServiceDid, Backoff>,
    delivered: HashMap<ServiceDid, Instant>,
    in_flight: HashMap<u64, Instant>,
    // only an entry's first attempt answers, a retry lands after the push output is gone
    pushers: HashMap<u64, oneshot::Sender<Option<String>>>,
    #[cfg(test)]
    writes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// no answer from the spindle itself. all its repos wait unless others still get through
    Unreachable,
    /// the spindle answered but didn't take the event. only its repo waits
    Refused,
    /// a 4xx other than 408 and 429, which a retry can't fix
    Rejected,
}

#[derive(Debug)]
pub(crate) struct Failure {
    error: String,
    kind: Kind,
}

impl Failure {
    pub(crate) fn unreachable(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            kind: Kind::Unreachable,
        }
    }
}

impl From<AtprotoError> for Failure {
    fn from(error: AtprotoError) -> Self {
        let kind = match &error {
            AtprotoError::NotifyEvent { status, .. } => match status.get() {
                408 | 429 | 502..=504 => Kind::Unreachable,
                400..=499 => Kind::Rejected,
                _ => Kind::Refused,
            },
            _ => Kind::Unreachable,
        };
        Self {
            error: error.to_string(),
            kind,
        }
    }
}

/// reloaded from disk in open, so a restart picks the queue back up
pub struct Outbox {
    path: PathBuf,
    limits: OutboxLimits,
    inner: Mutex<Inner>,
    wake: Notify,
}

fn backoff_delay(limits: &OutboxLimits, failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(31);
    limits
        .backoff_base
        .saturating_mul(1u32 << doublings)
        .min(limits.backoff_cap)
}

fn waiting(backoff: Option<&Backoff>, now: Instant) -> bool {
    backoff.is_some_and(|backoff| backoff.retry_at > now)
}

fn record_failure<K: Hash + Eq>(
    limits: &OutboxLimits,
    backoff: &mut HashMap<K, Backoff>,
    key: K,
    since: Instant,
    now: Instant,
) -> (u32, Instant) {
    let backoff = backoff.entry(key).or_insert(Backoff {
        failures: 0,
        retry_at: now,
        since,
    });
    backoff.failures = backoff.failures.saturating_add(1);
    backoff.retry_at = now + backoff_delay(limits, backoff.failures);
    (backoff.failures, backoff.since)
}

// one warning about every ten minutes at the backoff cap
fn worth_warning(failures: u32) -> bool {
    failures == 1 || failures.is_multiple_of(10)
}

impl Outbox {
    pub fn open(dir: &Path, limits: OutboxLimits) -> Arc<Self> {
        let path = dir.join(FILE);
        let entries: VecDeque<Entry> = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::error!(path = %path.display(), %error, "couldn't decode the spindle outbox, starting empty");
                VecDeque::new()
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => VecDeque::new(),
            Err(error) => {
                tracing::error!(path = %path.display(), %error, "couldn't read the spindle outbox, starting empty");
                VecDeque::new()
            }
        };
        let next_id = entries.iter().map(|entry| entry.id + 1).max().unwrap_or(0);
        Arc::new(Self {
            path,
            limits,
            inner: Mutex::new(Inner {
                entries,
                next_id,
                backoff: HashMap::new(),
                spindles: HashMap::new(),
                delivered: HashMap::new(),
                in_flight: HashMap::new(),
                pushers: HashMap::new(),
                #[cfg(test)]
                writes: 0,
            }),
            wake: Notify::new(),
        })
    }

    /// one push's events go in under one write, so a many-ref push costs one fsync
    pub(crate) fn enqueue_all(
        &self,
        spindle: &ServiceDid,
        repo: &RepoDid,
        events: Vec<(String, serde_json::Value)>,
        now: UnixSeconds,
    ) -> Vec<oneshot::Receiver<Option<String>>> {
        if events.is_empty() {
            return Vec::new();
        }
        let mut inner = self.inner.lock().expect("outbox lock isn't poisoned");
        inner.pushers.retain(|_, pusher| !pusher.is_closed());
        let mut replies = Vec::new();
        for (ref_name, body) in events {
            self.make_room(&mut inner, spindle, repo);
            let id = inner.next_id;
            inner.next_id += 1;
            let (pusher, reply) = oneshot::channel();
            inner.pushers.insert(id, pusher);
            replies.push(reply);
            inner.entries.push_back(Entry {
                id,
                spindle: spindle.clone(),
                repo: repo.clone(),
                ref_name,
                body,
                queued_at: now,
            });
        }
        Self::prune_backoff(&mut inner);
        self.persist(&mut inner);
        drop(inner);
        self.wake.notify_one();
        replies
    }

    /// an entry in flight is never the one evicted, so its settle still finds it
    fn make_room(&self, inner: &mut Inner, spindle: &ServiceDid, repo: &RepoDid) {
        let in_spindle = |entry: &Entry| &entry.spindle == spindle;
        let in_lane = |entry: &Entry| in_spindle(entry) && &entry.repo == repo;
        let anywhere = |_: &Entry| true;
        loop {
            let held = |pick: &dyn Fn(&Entry) -> bool| {
                inner.entries.iter().filter(|entry| pick(entry)).count()
            };
            let (pick, why): (&dyn Fn(&Entry) -> bool, &str) =
                if held(&in_lane) >= self.limits.max_per_repo {
                    (&in_lane, "its repo has too many events queued")
                } else if held(&in_spindle) >= self.limits.max_per_spindle {
                    (&in_spindle, "its spindle has too many events queued")
                } else if inner.entries.len() >= self.limits.max_entries {
                    (&anywhere, "the spindle outbox is full")
                } else {
                    return;
                };
            let Some(at) = inner
                .entries
                .iter()
                .position(|entry| pick(entry) && !inner.in_flight.contains_key(&entry.id))
            else {
                return;
            };
            if let Some(dropped) = inner.entries.remove(at) {
                tracing::warn!(
                    repo = dropped.repo.as_str(),
                    ref_name = dropped.ref_name.as_str(),
                    spindle = dropped.spindle.as_str(),
                    "{why}, so its oldest push event is dropped"
                );
            }
        }
    }

    fn prune_backoff(inner: &mut Inner) {
        let queued: HashSet<u64> = inner.entries.iter().map(|entry| entry.id).collect();
        inner.backoff.retain(|id, _| queued.contains(id));
        let spindles: HashSet<&ServiceDid> =
            inner.entries.iter().map(|entry| &entry.spindle).collect();
        inner
            .spindles
            .retain(|spindle, _| spindles.contains(spindle));
        inner
            .delivered
            .retain(|spindle, _| spindles.contains(spindle));
    }

    /// queued pushes for a deleted repo, or one that now points to another spindle, are dropped
    pub(crate) fn drop_unnamed(&self, names: impl Fn(&RepoDid, &ServiceDid) -> Resolved<bool>) {
        let mut inner = self.inner.lock().expect("outbox lock isn't poisoned");
        let unnamed: HashSet<u64> = inner
            .entries
            .iter()
            .filter(|entry| !inner.in_flight.contains_key(&entry.id))
            .filter(|entry| names(&entry.repo, &entry.spindle) == Resolved::Ready(false))
            .map(|entry| entry.id)
            .collect();
        self.drop_named(&mut inner, &unnamed);
    }

    /// a claimed entry only goes out while its repo still points to the spindle. an index that
    /// can't say yet backs off without counting a failure
    pub(crate) fn admit(&self, entry: &Entry, named: Resolved<bool>, now: Instant) -> bool {
        if named == Resolved::Ready(true) {
            return true;
        }
        let mut inner = self.inner.lock().expect("outbox lock isn't poisoned");
        inner.in_flight.remove(&entry.id);
        if named == Resolved::Ready(false) {
            self.drop_named(&mut inner, &HashSet::from([entry.id]));
            return false;
        }
        let (failures, since) = inner
            .backoff
            .get(&entry.id)
            .map_or((0, now), |held| (held.failures, held.since));
        let retry_at = now + self.limits.backoff_base;
        inner.backoff.insert(
            entry.id,
            Backoff {
                failures,
                retry_at,
                since,
            },
        );
        false
    }

    fn drop_named(&self, inner: &mut Inner, unnamed: &HashSet<u64>) {
        if unnamed.is_empty() {
            return;
        }
        for entry in inner
            .entries
            .iter()
            .filter(|entry| unnamed.contains(&entry.id))
        {
            tracing::warn!(
                repo = entry.repo.as_str(),
                ref_name = entry.ref_name.as_str(),
                spindle = entry.spindle.as_str(),
                "the repo no longer names this spindle, so its push event is dropped"
            );
        }
        for id in unnamed {
            if let Some(pusher) = inner.pushers.remove(id) {
                let _ = pusher.send(None);
            }
        }
        inner.entries.retain(|entry| !unnamed.contains(&entry.id));
        Self::prune_backoff(inner);
        self.persist(inner);
    }

    fn drop_entry(&self, inner: &mut Inner, id: u64) {
        inner.entries.retain(|queued| queued.id != id);
        Self::prune_backoff(inner);
        self.persist(inner);
    }

    pub fn queued(&self) -> Vec<(ServiceDid, serde_json::Value)> {
        let inner = self.inner.lock().expect("outbox lock isn't poisoned");
        inner
            .entries
            .iter()
            .map(|entry| (entry.spindle.clone(), entry.body.clone()))
            .collect()
    }

    fn persist(&self, inner: &mut Inner) {
        #[cfg(test)]
        {
            inner.writes += 1;
        }
        let written = serde_json::to_vec(&inner.entries)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                atomic_write_bytes(&self.path, &bytes, FileMode::Inherited)
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = written {
            tracing::error!(path = %self.path.display(), %error, "couldn't write the spindle outbox, so a restart forgets what's queued");
        }
    }

    fn expire(&self, inner: &mut Inner, now: UnixSeconds) {
        let oldest_kept = now.saturating_sub_secs(self.limits.max_age.as_secs() as i64);
        let before = inner.entries.len();
        let in_flight = &inner.in_flight;
        inner.entries.retain(|entry| {
            let fresh = entry.queued_at >= oldest_kept || in_flight.contains_key(&entry.id);
            if !fresh {
                tracing::warn!(
                    repo = entry.repo.as_str(),
                    ref_name = entry.ref_name.as_str(),
                    spindle = entry.spindle.as_str(),
                    "giving up on a push event the spindle never took"
                );
            }
            fresh
        });
        if inner.entries.len() != before {
            Self::prune_backoff(inner);
            self.persist(inner);
        }
    }

    // only the oldest entry per lane goes out because a repo's events stay in order
    pub(crate) fn claim_due(&self, now: Instant, wall: UnixSeconds) -> Vec<Entry> {
        let mut inner = self.inner.lock().expect("outbox lock isn't poisoned");
        self.expire(&mut inner, wall);
        let mut busy: HashMap<&ServiceDid, usize> = HashMap::new();
        for entry in &inner.entries {
            if inner.in_flight.contains_key(&entry.id) {
                *busy.entry(&entry.spindle).or_default() += 1;
            }
        }
        let mut seen = HashSet::new();
        let mut due = Vec::new();
        for entry in &inner.entries {
            let lane = (&entry.spindle, &entry.repo);
            if !seen.insert(lane) || inner.in_flight.contains_key(&entry.id) {
                continue;
            }
            let waiting = waiting(inner.backoff.get(&entry.id), now)
                || waiting(inner.spindles.get(&entry.spindle), now);
            let busy = busy.entry(&entry.spindle).or_default();
            if !waiting && *busy < self.limits.max_in_flight_per_spindle {
                *busy += 1;
                due.push(entry.clone());
            }
        }
        for entry in &due {
            inner.in_flight.insert(entry.id, now);
        }
        due
    }

    /// a claimed entry that never settles keeps its lane blocked for good
    fn settle(&self, entry: &Entry, result: Result<Option<String>, Failure>, now: Instant) {
        let mut inner = self.inner.lock().expect("outbox lock isn't poisoned");
        let claimed_at = inner.in_flight.remove(&entry.id).unwrap_or(now);
        if let Some(pusher) = inner.pushers.remove(&entry.id) {
            let _ = pusher.send(result.as_ref().ok().cloned().flatten());
        }
        if !inner.entries.iter().any(|queued| queued.id == entry.id) {
            return;
        }
        let Failure { error, kind } = match result {
            Ok(_) => {
                inner.spindles.remove(&entry.spindle);
                inner.delivered.insert(entry.spindle.clone(), now);
                self.drop_entry(&mut inner, entry.id);
                return;
            }
            Err(failure) => failure,
        };
        if kind != Kind::Unreachable {
            inner.spindles.remove(&entry.spindle);
        }
        if kind == Kind::Rejected {
            tracing::warn!(
                repo = entry.repo.as_str(),
                ref_name = entry.ref_name.as_str(),
                spindle = entry.spindle.as_str(),
                %error,
                "the spindle rejected the push event, so it's dropped"
            );
            self.drop_entry(&mut inner, entry.id);
            return;
        }
        let since = inner
            .backoff
            .get(&entry.id)
            .map_or(claimed_at, |backoff| backoff.since);
        let others_went_through = inner
            .delivered
            .get(&entry.spindle)
            .is_some_and(|at| *at >= since);
        // an unreachable spindle that took other repos' events meanwhile is only failing this repo
        if kind == Kind::Unreachable && !others_went_through {
            let (failures, since) = record_failure(
                &self.limits,
                &mut inner.spindles,
                entry.spindle.clone(),
                now,
                now,
            );
            if worth_warning(failures) {
                tracing::warn!(
                    spindle = entry.spindle.as_str(),
                    attempts = failures,
                    failing_for_secs = (now - since).as_secs(),
                    %error,
                    "the spindle can't be reached, so its push events wait"
                );
            }
            return;
        }
        let (failures, since) =
            record_failure(&self.limits, &mut inner.backoff, entry.id, since, now);
        if failures >= self.limits.give_up_after && others_went_through {
            tracing::error!(
                repo = entry.repo.as_str(),
                ref_name = entry.ref_name.as_str(),
                spindle = entry.spindle.as_str(),
                attempts = failures,
                failing_for_secs = (now - since).as_secs(),
                queued_at = entry.queued_at.get(),
                %error,
                "the spindle keeps failing this push event while taking others, so it's dropped"
            );
            self.drop_entry(&mut inner, entry.id);
        } else if worth_warning(failures) {
            tracing::warn!(
                repo = entry.repo.as_str(),
                ref_name = entry.ref_name.as_str(),
                spindle = entry.spindle.as_str(),
                attempts = failures,
                failing_for_secs = (now - since).as_secs(),
                %error,
                "the spindle didn't take the push event, retrying"
            );
        }
    }

    /// anything already due was offered to claim_due. only later instants matter
    fn next_retry(&self, now: Instant) -> Option<Instant> {
        let inner = self.inner.lock().expect("outbox lock isn't poisoned");
        inner
            .backoff
            .values()
            .chain(inner.spindles.values())
            .map(|backoff| backoff.retry_at)
            .filter(|at| *at > now)
            .min()
    }
}

pub(crate) async fn deliver<H: HttpTransport, C: Clock>(
    atproto: &Atproto<H, C>,
    auth: &dyn PointerAuthorizer,
    entry: &Entry,
) -> Result<Option<String>, AtprotoError> {
    let answer = atproto
        .notify_spindle(auth, &entry.spindle, entry.body.to_string().into())
        .await?;
    let (pipelines, message) = match answer {
        SpindleAnswer::Answered { pipelines, message } => (pipelines, message),
        SpindleAnswer::Nothing => (Vec::new(), None),
        SpindleAnswer::Malformed(problem) => {
            tracing::warn!(
                spindle = entry.spindle.as_str(),
                problem = problem.as_str(),
                "the spindle's answer to the push wasn't readable, counting it delivered"
            );
            (Vec::new(), None)
        }
    };
    tracing::info!(
        repo = entry.repo.as_str(),
        ref_name = entry.ref_name.as_str(),
        spindle = entry.spindle.as_str(),
        ?pipelines,
        "the spindle heard of the push"
    );
    Ok(message)
}

/// settles a delivery that hangs or panics, otherwise its lane stays claimed
async fn guarded(
    delivery: impl Future<Output = Result<Option<String>, Failure>> + Send + 'static,
    timeout: Duration,
) -> Result<Option<String>, Failure> {
    let task = AbortOnDropHandle::new(tokio::spawn(delivery));
    match tokio::time::timeout(timeout, task).await {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => Err(Failure {
            error: format!("the delivery died: {error}"),
            kind: Kind::Refused,
        }),
        Err(_) => Err(Failure::unreachable("the spindle didn't answer in time")),
    }
}

fn names<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
    spindle: &ServiceDid,
) -> Resolved<bool> {
    state
        .index
        .spindle_of(repo)
        .map(|named| named.is_some_and(|named| named.as_str() == spindle.as_str()))
}

pub(crate) async fn attempt<H: HttpTransport, C: Clock>(state: Arc<XrpcState<H, C>>, entry: Entry) {
    // a switch or delete can land between the claim and this send
    let named = names(&state, &entry.repo, &entry.spindle);
    if !state.outbox.admit(&entry, named, Instant::now()) {
        state.outbox.wake.notify_one();
        return;
    }
    let delivery = {
        let (state, entry) = (Arc::clone(&state), entry.clone());
        async move {
            let signer = state.secrets.signer(&state.knot_did).map_err(|error| {
                Failure::unreachable(format!("the signing key wouldn't load: {error}"))
            })?;
            let auth = ServiceAuth::new(&signer, state.entropy.as_ref());
            deliver(&state.atproto, &auth, &entry)
                .await
                .map_err(Failure::from)
        }
    };
    let result = guarded(delivery, state.outbox.limits.delivery_timeout).await;
    state.outbox.settle(&entry, result, Instant::now());
    state.outbox.wake.notify_one();
}

/// spawned, so a slow spindle can't stall the loop for the others
pub async fn run<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    shutdown: CancellationToken,
) {
    let outbox = Arc::clone(&state.outbox);
    let mut deliveries = JoinSet::new();
    loop {
        let (now, wall) = (Instant::now(), state.now());
        outbox.drop_unnamed(|repo, spindle| names(&state, repo, spindle));
        for entry in outbox.claim_due(now, wall) {
            deliveries.spawn(attempt(Arc::clone(&state), entry));
        }
        let next = outbox.next_retry(now);
        let idle = async {
            match next {
                Some(at) => tokio::time::sleep_until(at.into()).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = outbox.wake.notified() => {}
            () = idle => {}
            _ = deliveries.join_next(), if !deliveries.is_empty() => {}
            () = shutdown.cancelled() => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use knot_atproto::{PlcDirectory, PointerAuth};
    use knot_runtime::{FakeHttp, HttpRequest, HttpResponse, ManualClock, NetworkError};
    use knot_types::{HttpStatus, KnotId, UnixMicros};

    use super::*;

    struct NoAuth;

    impl PointerAuthorizer for NoAuth {
        fn authorize(
            &self,
            _request: &mut HttpRequest,
            _ctx: &PointerAuth<'_>,
        ) -> Result<(), AtprotoError> {
            Ok(())
        }
    }

    const SPINDLE: &str = "did:web:spindle.test";
    const OTHER: &str = "did:web:other.test";
    const START_SECS: i64 = 1_000_000;

    type Responder = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, NetworkError> + Send + Sync>;

    fn limits() -> OutboxLimits {
        OutboxLimits {
            backoff_base: Duration::from_secs(1),
            backoff_cap: Duration::from_secs(5),
            max_age: Duration::from_secs(100),
            max_entries: 10,
            max_per_spindle: 10,
            max_per_repo: 10,
            give_up_after: 100,
            max_in_flight_per_spindle: 10,
            delivery_timeout: Duration::from_secs(5),
        }
    }

    fn spindle(did: &str) -> ServiceDid {
        ServiceDid::new(did).unwrap()
    }

    fn enqueue(outbox: &Outbox, to: &str, ref_name: &str, now: i64) {
        enqueue_all(outbox, to, &[ref_name], now);
    }

    fn enqueue_all(
        outbox: &Outbox,
        to: &str,
        ref_names: &[&str],
        now: i64,
    ) -> Vec<oneshot::Receiver<Option<String>>> {
        enqueue_repo(outbox, to, "did:plc:squid", ref_names, now)
    }

    fn enqueue_repo(
        outbox: &Outbox,
        to: &str,
        repo: &str,
        ref_names: &[&str],
        now: i64,
    ) -> Vec<oneshot::Receiver<Option<String>>> {
        let events = ref_names
            .iter()
            .map(|name| {
                (
                    name.to_string(),
                    serde_json::json!({ "event": { "ref": name } }),
                )
            })
            .collect();
        outbox.enqueue_all(
            &spindle(to),
            &RepoDid::new(repo).unwrap(),
            events,
            UnixSeconds::new(now),
        )
    }

    fn answered(status: u16) -> Failure {
        Failure::from(AtprotoError::NotifyEvent {
            spindle: spindle(SPINDLE),
            status: HttpStatus::new(status),
        })
    }

    fn refs(due: &[Entry]) -> Vec<&str> {
        due.iter().map(|entry| entry.ref_name.as_str()).collect()
    }

    fn doc(host: &str) -> HttpResponse {
        let body = serde_json::json!({
            "id": format!("did:web:{host}"),
            "service": [{
                "id": "#tangled_spindle",
                "type": "TangledSpindle",
                "serviceEndpoint": format!("https://{host}"),
            }],
        });
        reply(200, body.to_string())
    }

    fn reply(status: u16, body: String) -> HttpResponse {
        HttpResponse {
            status: http::StatusCode::from_u16(status).unwrap(),
            headers: http::HeaderMap::new(),
            body: body.into(),
        }
    }

    struct Spindles {
        atproto: Atproto<FakeHttp<Responder>, Arc<ManualClock>>,
        attempts: Arc<AtomicUsize>,
        taken: Arc<Mutex<Vec<(String, String)>>>,
        clock: Arc<ManualClock>,
        answer: Arc<Mutex<Option<serde_json::Value>>>,
    }

    fn spindles(failures: usize, down_host: Option<&'static str>) -> Spindles {
        let attempts = Arc::new(AtomicUsize::new(0));
        let taken = Arc::new(Mutex::new(Vec::new()));
        let answer = Arc::new(Mutex::new(None));
        let clock = Arc::new(ManualClock::new(UnixMicros::new(
            START_SECS as u64 * 1_000_000,
        )));
        let responder: Responder = {
            let (attempts, taken, answer) = (
                Arc::clone(&attempts),
                Arc::clone(&taken),
                Arc::clone(&answer),
            );
            Box::new(move |request| {
                let host = request.url.host_str().unwrap().to_string();
                if request.method == http::Method::GET {
                    return Ok(doc(&host));
                }
                let seen = attempts.fetch_add(1, Ordering::SeqCst);
                if seen < failures || down_host == Some(host.as_str()) {
                    return Ok(reply(503, String::new()));
                }
                let body: serde_json::Value =
                    serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
                let ref_name = body["event"]["ref"].as_str().unwrap().to_string();
                let answer = answer.lock().unwrap().clone().unwrap_or_else(|| {
                    serde_json::json!({ "ci": { "pipelines": ["3kabc"], "message": format!("follow {ref_name}") } })
                });
                taken.lock().unwrap().push((host, ref_name));
                Ok(reply(200, answer.to_string()))
            })
        };
        let atproto = Atproto::new(
            FakeHttp::new(responder),
            Arc::clone(&clock),
            KnotId::new("did:web:knot.test").unwrap(),
            PlcDirectory::new(url::Url::parse("https://plc.directory/").unwrap()).unwrap(),
            Some(
                knot_atproto::Slingshot::new("https://index.tangled.network".parse().unwrap())
                    .unwrap(),
            ),
        );
        Spindles {
            atproto,
            attempts,
            taken,
            clock,
            answer,
        }
    }

    fn outbox(dir: &Path) -> Arc<Outbox> {
        Outbox::open(dir, limits())
    }

    async fn pump(outbox: &Outbox, world: &Spindles, now: Instant) -> Option<Instant> {
        loop {
            let due = outbox.claim_due(now, world.atproto.now().seconds());
            if due.is_empty() {
                return outbox.next_retry(now);
            }
            let results = futures::future::join_all(
                due.iter()
                    .map(|entry| deliver(&world.atproto, &NoAuth, entry)),
            )
            .await;
            for (entry, result) in due.iter().zip(results) {
                outbox.settle(entry, result.map_err(Failure::from), now);
            }
        }
    }

    fn queued_refs(outbox: &Outbox) -> Vec<String> {
        outbox
            .queued()
            .iter()
            .map(|(_, body)| body["event"]["ref"].as_str().unwrap().to_string())
            .collect()
    }

    #[tokio::test]
    async fn the_pusher_hears_what_the_spindle_said_on_the_first_attempt() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        let world = spindles(0, None);
        let mut replies = enqueue_all(&outbox, SPINDLE, &["refs/heads/main"], START_SECS);
        pump(&outbox, &world, Instant::now()).await;
        assert_eq!(
            replies.remove(0).await.unwrap(),
            Some("follow refs/heads/main".to_string())
        );
        assert_eq!(world.taken.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_pusher_hears_a_spindle_that_scheduled_nothing_but_has_something_to_say() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        let world = spindles(0, None);
        let said = [
            (
                serde_json::json!({ "ci": { "message": "error: ci.yml: missing engine" } }),
                Some("error: ci.yml: missing engine"),
            ),
            (
                serde_json::json!({ "ci": { "pipelines": [], "message": "no pipelines to compile" } }),
                Some("no pipelines to compile"),
            ),
            (serde_json::json!({ "ci": { "pipelines": [] } }), None),
            (serde_json::json!({}), None),
        ];
        for (answer, expected) in said {
            *world.answer.lock().unwrap() = Some(answer);
            let mut replies = enqueue_all(&outbox, SPINDLE, &["refs/heads/main"], START_SECS);
            pump(&outbox, &world, Instant::now()).await;
            assert_eq!(
                replies.remove(0).await.unwrap(),
                expected.map(str::to_string)
            );
        }
    }

    #[tokio::test]
    async fn a_failed_first_attempt_tells_the_pusher_nothing_and_the_retry_still_delivers_once() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        let world = spindles(1, None);
        let mut replies = enqueue_all(&outbox, SPINDLE, &["refs/heads/main"], START_SECS);
        let t0 = Instant::now();
        pump(&outbox, &world, t0).await;
        assert_eq!(replies.remove(0).await.unwrap(), None);
        pump(&outbox, &world, t0 + Duration::from_secs(1)).await;
        assert_eq!(world.attempts.load(Ordering::SeqCst), 2);
        assert_eq!(world.taken.lock().unwrap().len(), 1);
        assert!(outbox.queued().is_empty());
    }

    #[test]
    fn backoff_doubles_up_to_the_cap() {
        let delays: Vec<u64> = (1..=6)
            .map(|failures| backoff_delay(&limits(), failures).as_secs())
            .collect();
        assert_eq!(delays, [1, 2, 4, 5, 5, 5]);
        assert_eq!(backoff_delay(&limits(), u32::MAX), limits().backoff_cap);
    }

    #[tokio::test]
    async fn a_queued_event_survives_a_restart_and_is_then_delivered() {
        let dir = tempfile::tempdir().unwrap();
        enqueue(&outbox(dir.path()), SPINDLE, "refs/heads/main", START_SECS);
        let world = spindles(0, None);

        let reopened = outbox(dir.path());
        assert_eq!(
            reopened.queued().len(),
            1,
            "the entry is still on disk after a reopen"
        );
        pump(&reopened, &world, Instant::now()).await;

        assert_eq!(
            *world.taken.lock().unwrap(),
            [("spindle.test".to_string(), "refs/heads/main".to_string())]
        );
        assert!(
            outbox(dir.path()).queued().is_empty(),
            "delivery is persisted too"
        );
    }

    #[tokio::test]
    async fn a_failing_spindle_is_retried_with_growing_delays_until_it_answers_2xx() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        enqueue(&outbox, SPINDLE, "refs/heads/main", START_SECS);
        let world = spindles(3, None);
        let t0 = Instant::now();
        let secs = Duration::from_secs;

        let next = pump(&outbox, &world, t0).await;
        assert_eq!(next, Some(t0 + secs(1)));
        pump(&outbox, &world, t0 + secs(0)).await;
        assert_eq!(
            world.attempts.load(Ordering::SeqCst),
            1,
            "no retry before its delay"
        );

        let next = pump(&outbox, &world, t0 + secs(1)).await;
        assert_eq!(next, Some(t0 + secs(3)));
        let next = pump(&outbox, &world, t0 + secs(3)).await;
        assert_eq!(next, Some(t0 + secs(7)));
        assert_eq!(world.attempts.load(Ordering::SeqCst), 3);

        let next = pump(&outbox, &world, t0 + secs(7)).await;
        assert_eq!(next, None);
        assert_eq!(world.attempts.load(Ordering::SeqCst), 4);
        assert!(outbox.queued().is_empty());
        assert_eq!(world.taken.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn an_event_the_spindle_never_took_is_dropped_after_the_age_limit() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        enqueue(&outbox, SPINDLE, "refs/heads/old", START_SECS);
        enqueue(&outbox, SPINDLE, "refs/heads/young", START_SECS + 50);
        let world = spindles(0, None);
        // the old one is 120s old, past the 100s max age, the young one is 70s
        world.clock.advance(Duration::from_secs(120));
        pump(&outbox, &world, Instant::now()).await;
        assert_eq!(
            *world.taken.lock().unwrap(),
            [("spindle.test".to_string(), "refs/heads/young".to_string())],
            "only the old event is given up on"
        );
    }

    #[test]
    fn a_full_outbox_drops_its_oldest_event() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                max_entries: 2,
                ..limits()
            },
        );
        for name in ["refs/heads/a", "refs/heads/b", "refs/heads/c"] {
            enqueue(&outbox, SPINDLE, name, START_SECS);
        }
        let kept = queued_refs(&outbox);
        assert_eq!(kept, ["refs/heads/b", "refs/heads/c"]);
    }

    #[tokio::test]
    async fn a_stuck_spindle_blocks_only_its_own_events_and_keeps_them_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        enqueue(&outbox, SPINDLE, "refs/heads/first", START_SECS);
        enqueue(&outbox, SPINDLE, "refs/heads/second", START_SECS);
        enqueue(&outbox, OTHER, "refs/heads/elsewhere", START_SECS);
        let world = spindles(0, Some("spindle.test"));
        let t0 = Instant::now();

        pump(&outbox, &world, t0).await;
        assert_eq!(
            *world.taken.lock().unwrap(),
            [("other.test".to_string(), "refs/heads/elsewhere".to_string())],
            "the healthy spindle still gets its event"
        );
        assert_eq!(
            world.attempts.load(Ordering::SeqCst),
            2,
            "the stuck spindle was tried once, on its oldest event only"
        );
        let left = queued_refs(&outbox);
        assert_eq!(left, ["refs/heads/first", "refs/heads/second"]);
    }

    #[test]
    fn a_claimed_event_waits_while_the_index_cant_say_who_its_spindle_is() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        enqueue(&outbox, SPINDLE, "refs/heads/main", START_SECS);
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        let claimed = outbox.claim_due(t0, wall).remove(0);
        assert!(!outbox.admit(&claimed, Resolved::Warming, t0));
        assert_eq!(
            outbox.inner.lock().unwrap().backoff[&claimed.id].failures,
            0
        );
        assert_eq!(queued_refs(&outbox), ["refs/heads/main"], "it stays queued");
        assert!(
            outbox.claim_due(t0, wall).is_empty(),
            "and isn't claimed straight back"
        );
        let again = outbox.claim_due(t0 + limits().backoff_base, wall);
        assert_eq!(refs(&again), ["refs/heads/main"]);
        assert!(outbox.admit(&again[0], Resolved::Ready(true), t0));
    }

    #[test]
    fn a_claimed_event_whose_repo_stopped_naming_its_spindle_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        enqueue(&outbox, SPINDLE, "refs/heads/main", START_SECS);
        enqueue(&outbox, SPINDLE, "refs/heads/next", START_SECS);
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        let claimed = outbox.claim_due(t0, wall).remove(0);
        assert!(!outbox.admit(&claimed, Resolved::Ready(false), t0));
        assert_eq!(queued_refs(&outbox), ["refs/heads/next"]);
    }

    #[test]
    fn a_spindle_with_a_delivery_in_flight_doesnt_hold_up_another_one() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        enqueue(&outbox, SPINDLE, "refs/heads/slow-1", START_SECS);
        enqueue(&outbox, SPINDLE, "refs/heads/slow-2", START_SECS);
        enqueue(&outbox, OTHER, "refs/heads/fast-1", START_SECS);
        enqueue(&outbox, OTHER, "refs/heads/fast-2", START_SECS);
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));

        let first = outbox.claim_due(t0, wall);
        assert_eq!(refs(&first), ["refs/heads/slow-1", "refs/heads/fast-1"]);
        outbox.settle(&first[1], Ok(None), t0);

        let second = outbox.claim_due(t0, wall);
        assert_eq!(
            refs(&second),
            ["refs/heads/fast-2"],
            "the fast spindle moves on while the slow one is still in flight and keeps its order"
        );
    }

    #[test]
    fn a_repo_the_spindle_keeps_failing_doesnt_hold_up_another_repos_pushes() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        let (stuck, squid) = ("did:plc:stuck", "did:plc:squid");
        enqueue_repo(&outbox, SPINDLE, stuck, &["refs/heads/stuck"], START_SECS);
        enqueue_repo(&outbox, SPINDLE, squid, &["refs/heads/a"], START_SECS);
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));

        let first = outbox.claim_due(t0, wall);
        assert_eq!(refs(&first), ["refs/heads/stuck", "refs/heads/a"]);
        outbox.settle(&first[0], Err(answered(500)), t0);
        outbox.settle(&first[1], Ok(None), t0);

        enqueue_repo(&outbox, SPINDLE, squid, &["refs/heads/b"], START_SECS);
        assert_eq!(
            refs(&outbox.claim_due(t0, wall)),
            ["refs/heads/b"],
            "the other repo's next push goes out while the stuck one backs off"
        );
        assert_eq!(outbox.next_retry(t0), Some(t0 + Duration::from_secs(1)));
    }

    #[test]
    fn a_repos_events_wait_on_its_earlier_ones_in_flight_or_backing_off() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        enqueue(&outbox, SPINDLE, "refs/heads/first", START_SECS);
        enqueue(&outbox, SPINDLE, "refs/heads/second", START_SECS);
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));

        let first = outbox.claim_due(t0, wall);
        assert_eq!(refs(&first), ["refs/heads/first"]);
        assert!(outbox.claim_due(t0, wall).is_empty(), "in flight");
        outbox.settle(&first[0], Err(Failure::unreachable("down")), t0);
        assert!(outbox.claim_due(t0, wall).is_empty(), "backing off");

        let retry = outbox.claim_due(t0 + Duration::from_secs(1), wall);
        assert_eq!(refs(&retry), ["refs/heads/first"]);
        outbox.settle(&retry[0], Ok(None), t0);
        assert_eq!(refs(&outbox.claim_due(t0, wall)), ["refs/heads/second"]);
    }

    #[test]
    fn an_outbox_file_from_before_per_repo_ordering_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let old_entry = |id: u64, repo: &str, ref_name: &str| {
            serde_json::json!({
                "id": id,
                "spindle": SPINDLE,
                "repo": repo,
                "ref_name": ref_name,
                "body": { "event": { "ref": ref_name } },
                "queued_at": START_SECS,
            })
        };
        let old = serde_json::json!([
            old_entry(6, "did:plc:stuck", "refs/heads/stuck"),
            old_entry(7, "did:plc:squid", "refs/heads/main"),
        ]);
        std::fs::write(dir.path().join(FILE), old.to_string()).unwrap();
        let outbox = outbox(dir.path());
        let due = outbox.claim_due(Instant::now(), UnixSeconds::new(START_SECS));
        assert_eq!(
            refs(&due),
            ["refs/heads/stuck", "refs/heads/main"],
            "a stuck head from before the restart doesn't hold up the other repo"
        );
        assert_eq!(outbox.inner.lock().unwrap().next_id, 8);
    }

    #[test]
    fn only_an_answer_from_the_spindle_itself_is_about_the_event() {
        let kind = |error: AtprotoError| Failure::from(error).kind;
        for (status, expected) in [
            (500, Kind::Refused),
            (501, Kind::Refused),
            (502, Kind::Unreachable),
            (503, Kind::Unreachable),
            (504, Kind::Unreachable),
            (408, Kind::Unreachable),
            (429, Kind::Unreachable),
            (400, Kind::Rejected),
            (404, Kind::Rejected),
        ] {
            assert_eq!(answered(status).kind, expected, "status {status}");
        }
        let document_gone = knot_atproto::ResolveError::Status {
            status: HttpStatus::new(404),
        };
        assert_eq!(kind(document_gone.into()), Kind::Unreachable);
        let timeout = NetworkError::Timeout("slow".to_string());
        assert_eq!(kind(timeout.into()), Kind::Unreachable);
    }

    #[test]
    fn an_unreachable_spindle_holds_all_its_repos_and_gives_up_on_none() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                give_up_after: 2,
                ..limits()
            },
        );
        enqueue_repo(&outbox, SPINDLE, "did:plc:a", &["refs/heads/a"], START_SECS);
        enqueue(&outbox, OTHER, "refs/heads/elsewhere", START_SECS);
        let (mut now, wall) = (Instant::now(), UnixSeconds::new(START_SECS));

        let first = outbox.claim_due(now, wall);
        outbox.settle(&first[0], Err(Failure::unreachable("down")), now);
        outbox.settle(&first[1], Ok(None), now);
        enqueue_repo(&outbox, SPINDLE, "did:plc:b", &["refs/heads/b"], START_SECS);
        assert!(
            outbox.claim_due(now, wall).is_empty(),
            "b waits on the spindle too"
        );
        for _ in 0..10 {
            now = outbox.next_retry(now).unwrap();
            for entry in outbox.claim_due(now, wall) {
                outbox.settle(&entry, Err(Failure::unreachable("down")), now);
            }
        }
        assert_eq!(queued_refs(&outbox), ["refs/heads/a", "refs/heads/b"]);
    }

    #[test]
    fn a_spindle_refusing_everything_holds_each_repo_back_alone_and_gives_up_on_none() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                give_up_after: 2,
                ..limits()
            },
        );
        enqueue_repo(&outbox, SPINDLE, "did:plc:a", &["refs/heads/a"], START_SECS);
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        let a = outbox.claim_due(t0, wall);
        outbox.settle(&a[0], Err(answered(500)), t0);

        enqueue_repo(&outbox, SPINDLE, "did:plc:b", &["refs/heads/b"], START_SECS);
        let b = outbox.claim_due(t0, wall);
        assert_eq!(refs(&b), ["refs/heads/b"], "a's refusal doesn't hold up b");
        outbox.settle(&b[0], Err(answered(500)), t0);

        let mut now = t0;
        for _ in 0..10 {
            now = outbox.next_retry(now).unwrap();
            for entry in outbox.claim_due(now, wall) {
                outbox.settle(&entry, Err(answered(500)), now);
            }
        }
        assert_eq!(
            queued_refs(&outbox),
            ["refs/heads/a", "refs/heads/b"],
            "nothing went through, so it may be the spindle and not the repos"
        );
    }

    #[test]
    fn a_push_event_the_spindle_keeps_refusing_while_taking_others_is_given_up() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                give_up_after: 3,
                ..limits()
            },
        );
        let stuck = "did:plc:stuck";
        enqueue_repo(
            &outbox,
            SPINDLE,
            stuck,
            &["refs/heads/1", "refs/heads/2"],
            START_SECS,
        );
        enqueue_repo(
            &outbox,
            SPINDLE,
            "did:plc:squid",
            &["refs/heads/a"],
            START_SECS,
        );
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));

        let first = outbox.claim_due(t0, wall);
        outbox.settle(&first[0], Err(answered(500)), t0);
        outbox.settle(&first[1], Ok(None), t0);
        let mut now = t0;
        for _ in 0..2 {
            now = outbox.next_retry(now).unwrap();
            let retry = outbox.claim_due(now, wall);
            assert_eq!(refs(&retry), ["refs/heads/1"]);
            outbox.settle(&retry[0], Err(answered(500)), now);
        }
        assert_eq!(queued_refs(&outbox), ["refs/heads/2"]);
        let next = outbox.claim_due(now, wall);
        assert_eq!(
            refs(&next),
            ["refs/heads/2"],
            "the repo's next event starts over"
        );
        outbox.settle(&next[0], Err(answered(500)), now);
        assert_eq!(queued_refs(&outbox), ["refs/heads/2"]);
    }

    #[test]
    fn a_repo_the_spindle_times_out_on_doesnt_pause_its_other_repos() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                give_up_after: 3,
                ..limits()
            },
        );
        enqueue_repo(
            &outbox,
            SPINDLE,
            "did:plc:slow",
            &["refs/heads/slow"],
            START_SECS,
        );
        enqueue(&outbox, SPINDLE, "refs/heads/a", START_SECS);
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        let secs = Duration::from_secs;

        let first = outbox.claim_due(t0, wall);
        outbox.settle(&first[1], Ok(None), t0 + secs(1));
        outbox.settle(&first[0], Err(answered(504)), t0 + secs(2));
        enqueue(&outbox, SPINDLE, "refs/heads/b", START_SECS);
        let next = outbox.claim_due(t0 + secs(2), wall);
        assert_eq!(refs(&next), ["refs/heads/b"], "the spindle isn't paused");
        outbox.settle(&next[0], Ok(None), t0 + secs(2));

        let mut now = t0 + secs(2);
        for _ in 0..2 {
            now = outbox.next_retry(now).unwrap();
            let retry = outbox.claim_due(now, wall);
            assert_eq!(refs(&retry), ["refs/heads/slow"]);
            outbox.settle(&retry[0], Err(Failure::unreachable("timed out")), now);
        }
        assert!(
            outbox.queued().is_empty(),
            "the slow repo's event is given up"
        );
    }

    #[test]
    fn a_repo_isnt_charged_for_the_time_its_spindle_was_down() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                give_up_after: 2,
                ..limits()
            },
        );
        enqueue_repo(&outbox, SPINDLE, "did:plc:a", &["refs/heads/a"], START_SECS);
        enqueue_repo(&outbox, SPINDLE, "did:plc:b", &["refs/heads/b"], START_SECS);
        let (mut now, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        for _ in 0..5 {
            for entry in outbox.claim_due(now, wall) {
                outbox.settle(&entry, Err(Failure::unreachable("down")), now);
            }
            now = outbox.next_retry(now).unwrap();
        }
        let back = outbox.claim_due(now, wall);
        assert_eq!(refs(&back), ["refs/heads/a", "refs/heads/b"]);
        outbox.settle(&back[1], Ok(None), now);
        outbox.settle(&back[0], Err(answered(500)), now);
        assert_eq!(queued_refs(&outbox), ["refs/heads/a"]);
    }

    #[test]
    fn a_repos_next_event_doesnt_inherit_a_dropped_ones_failures() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                give_up_after: 3,
                ..limits()
            },
        );
        let stuck = "did:plc:stuck";
        enqueue_repo(
            &outbox,
            SPINDLE,
            stuck,
            &["refs/heads/1", "refs/heads/2"],
            START_SECS,
        );
        enqueue(&outbox, SPINDLE, "refs/heads/a", START_SECS);
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));

        let first = outbox.claim_due(t0, wall);
        outbox.settle(&first[0], Err(answered(500)), t0);
        outbox.settle(&first[1], Ok(None), t0);
        let now = outbox.next_retry(t0).unwrap();
        let retry = outbox.claim_due(now, wall);
        outbox.settle(&retry[0], Err(answered(500)), now);
        let now = outbox.next_retry(now).unwrap();
        let rejected = outbox.claim_due(now, wall);
        outbox.settle(&rejected[0], Err(answered(404)), now);

        let next = outbox.claim_due(now, wall);
        assert_eq!(refs(&next), ["refs/heads/2"], "no wait left over from 1");
        outbox.settle(&next[0], Err(answered(500)), now);
        assert_eq!(queued_refs(&outbox), ["refs/heads/2"], "nor its attempts");
    }

    #[test]
    fn a_full_repo_evicts_its_oldest_event_that_isnt_in_flight() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                max_per_repo: 2,
                ..limits()
            },
        );
        enqueue_all(
            &outbox,
            SPINDLE,
            &["refs/heads/1", "refs/heads/2"],
            START_SECS,
        );
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        let first = outbox.claim_due(t0, wall);
        enqueue(&outbox, SPINDLE, "refs/heads/3", START_SECS);
        assert_eq!(queued_refs(&outbox), ["refs/heads/1", "refs/heads/3"]);
        outbox.settle(&first[0], Ok(None), t0);
        assert_eq!(refs(&outbox.claim_due(t0, wall)), ["refs/heads/3"]);
    }

    #[test]
    fn a_claimed_event_outlives_its_age_until_it_settles() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        enqueue_all(
            &outbox,
            SPINDLE,
            &["refs/heads/1", "refs/heads/2"],
            START_SECS,
        );
        let t0 = Instant::now();
        outbox.claim_due(t0, UnixSeconds::new(START_SECS));
        assert!(
            outbox
                .claim_due(t0, UnixSeconds::new(START_SECS + 1_000))
                .is_empty()
        );
        assert_eq!(queued_refs(&outbox), ["refs/heads/1"]);
    }

    #[test]
    fn an_outbox_over_lowered_limits_shrinks_back_under_them() {
        let dir = tempfile::tempdir().unwrap();
        let flood = [
            "refs/heads/1",
            "refs/heads/2",
            "refs/heads/3",
            "refs/heads/4",
        ];
        enqueue_all(&outbox(dir.path()), SPINDLE, &flood, START_SECS);
        let reopened = Outbox::open(
            dir.path(),
            OutboxLimits {
                max_per_repo: 2,
                ..limits()
            },
        );
        enqueue(&reopened, SPINDLE, "refs/heads/5", START_SECS);
        assert_eq!(queued_refs(&reopened), ["refs/heads/4", "refs/heads/5"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_delivery_stops_its_task() {
        let held = Arc::new(());
        let task_holds = Arc::clone(&held);
        let delivery = guarded(
            async move {
                let _held = task_holds;
                std::future::pending().await
            },
            Duration::from_secs(5),
        );
        let _ = tokio::time::timeout(Duration::from_secs(1), delivery).await;
        tokio::task::yield_now().await;
        assert_eq!(Arc::strong_count(&held), 1);
    }

    #[test]
    fn a_spindle_only_gets_so_many_deliveries_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                max_in_flight_per_spindle: 2,
                ..limits()
            },
        );
        for repo in ["did:plc:a", "did:plc:b", "did:plc:c"] {
            enqueue_repo(&outbox, SPINDLE, repo, &["refs/heads/main"], START_SECS);
        }
        enqueue(&outbox, OTHER, "refs/heads/elsewhere", START_SECS);
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        let first = outbox.claim_due(t0, wall);
        let repos: Vec<&str> = first.iter().map(|entry| entry.repo.as_str()).collect();
        assert_eq!(repos, ["did:plc:a", "did:plc:b", "did:plc:squid"]);
        outbox.settle(&first[0], Ok(None), t0);
        let next = outbox.claim_due(t0, wall);
        assert_eq!(next[0].repo.as_str(), "did:plc:c");
    }

    #[tokio::test(start_paused = true)]
    async fn a_delivery_that_hangs_settles_as_unreachable() {
        let hung = guarded(std::future::pending(), Duration::from_secs(5)).await;
        assert_eq!(hung.unwrap_err().kind, Kind::Unreachable);
    }

    #[tokio::test]
    async fn a_delivery_that_panics_settles_as_refused() {
        let died = guarded(
            async { panic!("a bug in the delivery") },
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(died.unwrap_err().kind, Kind::Refused);
    }

    #[test]
    fn a_retry_already_claimed_doesnt_set_the_next_wakeup() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        enqueue(&outbox, SPINDLE, "refs/heads/main", START_SECS);
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        let first = outbox.claim_due(t0, wall);
        outbox.settle(&first[0], Err(Failure::unreachable("down")), t0);
        let retry_at = t0 + Duration::from_secs(1);
        assert_eq!(outbox.next_retry(t0), Some(retry_at));

        assert_eq!(outbox.claim_due(retry_at, wall).len(), 1);
        assert_eq!(
            outbox.next_retry(retry_at),
            None,
            "a past instant would wake run() in a loop until the delivery returns"
        );
    }

    #[test]
    fn a_pushs_events_cost_one_queue_write() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        enqueue_all(
            &outbox,
            SPINDLE,
            &["refs/heads/a", "refs/heads/b", "refs/heads/c"],
            START_SECS,
        );
        assert_eq!(outbox.inner.lock().unwrap().writes, 1);
        assert_eq!(queued_refs(&outbox).len(), 3);
    }

    #[test]
    fn a_flooding_spindle_only_evicts_its_own_events() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                max_per_spindle: 3,
                ..limits()
            },
        );
        enqueue(&outbox, OTHER, "refs/heads/theirs", START_SECS);
        let flood = [
            "refs/heads/1",
            "refs/heads/2",
            "refs/heads/3",
            "refs/heads/4",
            "refs/heads/5",
        ];
        enqueue_all(&outbox, SPINDLE, &flood, START_SECS);
        assert_eq!(
            queued_refs(&outbox),
            [
                "refs/heads/theirs",
                "refs/heads/3",
                "refs/heads/4",
                "refs/heads/5"
            ]
        );
    }

    #[test]
    fn a_flooding_repo_only_evicts_its_own_events() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                max_per_spindle: 4,
                max_per_repo: 2,
                ..limits()
            },
        );
        enqueue_repo(
            &outbox,
            SPINDLE,
            "did:plc:other",
            &["refs/heads/theirs"],
            START_SECS,
        );
        let flood = [
            "refs/heads/1",
            "refs/heads/2",
            "refs/heads/3",
            "refs/heads/4",
        ];
        enqueue_all(&outbox, SPINDLE, &flood, START_SECS);
        assert_eq!(
            queued_refs(&outbox),
            ["refs/heads/theirs", "refs/heads/3", "refs/heads/4"]
        );
    }

    #[tokio::test]
    async fn a_4xx_answer_drops_the_event_but_503_429_and_408_keep_it() {
        for (status, kept) in [
            (400, false),
            (404, false),
            (408, true),
            (429, true),
            (503, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let outbox = outbox(dir.path());
            enqueue(&outbox, SPINDLE, "refs/heads/main", START_SECS);
            let entry = outbox
                .claim_due(Instant::now(), UnixSeconds::new(START_SECS))
                .remove(0);
            outbox.settle(&entry, Err(answered(status)), Instant::now());
            assert_eq!(outbox.queued().len() == 1, kept, "status {status}");
        }
    }

    #[test]
    fn backoff_is_forgotten_once_a_spindle_has_nothing_queued() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        let backoff_len = || {
            let inner = outbox.inner.lock().unwrap();
            inner.backoff.len() + inner.spindles.len()
        };
        enqueue(&outbox, SPINDLE, "refs/heads/expires", START_SECS);
        let entry = outbox.claim_due(t0, wall).remove(0);
        outbox.settle(&entry, Err(Failure::unreachable("down")), t0);
        assert_eq!(backoff_len(), 1);
        outbox.claim_due(t0, UnixSeconds::new(START_SECS + 1_000));
        assert_eq!(backoff_len(), 0, "expiry took its last entry");
    }

    #[test]
    fn backoff_is_forgotten_when_eviction_takes_a_spindles_last_event() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = Outbox::open(
            dir.path(),
            OutboxLimits {
                max_entries: 2,
                ..limits()
            },
        );
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        enqueue(&outbox, SPINDLE, "refs/heads/old", START_SECS);
        let entry = outbox.claim_due(t0, wall).remove(0);
        outbox.settle(&entry, Err(Failure::unreachable("down")), t0);
        enqueue_all(
            &outbox,
            OTHER,
            &["refs/heads/1", "refs/heads/2"],
            START_SECS,
        );
        assert!(outbox.inner.lock().unwrap().spindles.is_empty());
    }
}
