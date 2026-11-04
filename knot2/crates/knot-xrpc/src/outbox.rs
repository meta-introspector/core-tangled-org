use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use knot_atproto::{Atproto, AtprotoError, PointerAuthorizer, ServiceAuth, SpindleAnswer};
use knot_resource::{FileMode, atomic_write_bytes};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{RepoDid, ServiceDid, UnixSeconds};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, oneshot};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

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

/// a repo's events to one spindle go out in order, other repos don't wait on them
type Lane = (ServiceDid, RepoDid);

impl Entry {
    fn lane(&self) -> Lane {
        (self.spindle.clone(), self.repo.clone())
    }
}

struct Backoff {
    failures: u32,
    retry_at: Instant,
}

struct Inner {
    entries: VecDeque<Entry>,
    next_id: u64,
    backoff: HashMap<Lane, Backoff>,
    in_flight: HashSet<Lane>,
    // only an entry's first attempt answers, a retry lands after the push output is gone
    pushers: HashMap<u64, oneshot::Sender<Option<String>>>,
    #[cfg(test)]
    writes: usize,
}

/// a 4xx other than 408 and 429 means the spindle rejected the event itself, so retrying can't help
#[derive(Debug)]
pub(crate) struct Failure {
    error: String,
    permanent: bool,
}

impl Failure {
    pub(crate) fn transient(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            permanent: false,
        }
    }
}

impl From<AtprotoError> for Failure {
    fn from(error: AtprotoError) -> Self {
        let permanent = matches!(
            &error,
            AtprotoError::NotifyEvent { status, .. }
                if (400..500).contains(&status.get()) && ![408, 429].contains(&status.get())
        );
        Self {
            error: error.to_string(),
            permanent,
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
                in_flight: HashSet::new(),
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

    fn make_room(&self, inner: &mut Inner, spindle: &ServiceDid, repo: &RepoDid) {
        let in_lane = |entry: &Entry| &entry.spindle == spindle && &entry.repo == repo;
        let held = inner
            .entries
            .iter()
            .filter(|entry| &entry.spindle == spindle)
            .count();
        let held_by_repo = inner.entries.iter().filter(|entry| in_lane(entry)).count();
        if held_by_repo >= self.limits.max_per_repo {
            if let Some(at) = inner.entries.iter().position(in_lane) {
                Self::evict(inner, at, "its repo has too many events queued");
            }
        } else if held >= self.limits.max_per_spindle {
            if let Some(at) = inner
                .entries
                .iter()
                .position(|entry| &entry.spindle == spindle)
            {
                Self::evict(inner, at, "its spindle has too many events queued");
            }
        } else if inner.entries.len() >= self.limits.max_entries {
            Self::evict(inner, 0, "the spindle outbox is full");
        }
    }

    fn evict(inner: &mut Inner, at: usize, why: &str) {
        if let Some(dropped) = inner.entries.remove(at) {
            tracing::warn!(
                repo = dropped.repo.as_str(),
                ref_name = dropped.ref_name.as_str(),
                spindle = dropped.spindle.as_str(),
                "{why}, so its oldest push event is dropped"
            );
        }
    }

    /// a lane with nothing queued has nothing left to back off from
    fn prune_backoff(inner: &mut Inner) {
        let queued: HashSet<Lane> = inner.entries.iter().map(Entry::lane).collect();
        inner.backoff.retain(|lane, _| queued.contains(lane));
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
        inner.entries.retain(|entry| {
            let fresh = entry.queued_at >= oldest_kept;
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
    fn claim_due(&self, now: Instant, wall: UnixSeconds) -> Vec<Entry> {
        let mut inner = self.inner.lock().expect("outbox lock isn't poisoned");
        self.expire(&mut inner, wall);
        let mut seen = HashSet::new();
        let mut due = Vec::new();
        for entry in &inner.entries {
            let lane = entry.lane();
            let waiting = inner
                .backoff
                .get(&lane)
                .is_some_and(|backoff| backoff.retry_at > now);
            if !waiting && !inner.in_flight.contains(&lane) && !seen.contains(&lane) {
                due.push(entry.clone());
            }
            seen.insert(lane);
        }
        for entry in &due {
            inner.in_flight.insert(entry.lane());
        }
        due
    }

    /// a claimed entry that never settles keeps its lane blocked for good
    fn settle(&self, entry: &Entry, result: Result<Option<String>, Failure>, now: Instant) {
        let mut inner = self.inner.lock().expect("outbox lock isn't poisoned");
        let lane = entry.lane();
        inner.in_flight.remove(&lane);
        if let Some(pusher) = inner.pushers.remove(&entry.id) {
            let _ = pusher.send(result.as_ref().ok().cloned().flatten());
        }
        match result {
            Ok(_) => {
                inner.entries.retain(|queued| queued.id != entry.id);
                inner.backoff.remove(&lane);
                self.persist(&mut inner);
            }
            Err(Failure {
                error,
                permanent: true,
            }) => {
                tracing::warn!(
                    repo = entry.repo.as_str(),
                    ref_name = entry.ref_name.as_str(),
                    spindle = entry.spindle.as_str(),
                    %error,
                    "the spindle rejected the push event, so it's dropped"
                );
                inner.entries.retain(|queued| queued.id != entry.id);
                Self::prune_backoff(&mut inner);
                self.persist(&mut inner);
            }
            Err(Failure { error, .. }) => {
                tracing::warn!(
                    repo = entry.repo.as_str(),
                    ref_name = entry.ref_name.as_str(),
                    spindle = entry.spindle.as_str(),
                    %error,
                    "the spindle didn't take the push event, retrying"
                );
                let failures = inner
                    .backoff
                    .get(&lane)
                    .map_or(0, |backoff| backoff.failures)
                    .saturating_add(1);
                let retry_at = now + backoff_delay(&self.limits, failures);
                inner.backoff.insert(lane, Backoff { failures, retry_at });
            }
        }
    }

    fn next_retry(&self) -> Option<Instant> {
        let inner = self.inner.lock().expect("outbox lock isn't poisoned");
        let queued: HashSet<Lane> = inner.entries.iter().map(Entry::lane).collect();
        inner
            .backoff
            .iter()
            .filter(|(lane, _)| {
                // a claimed one is waiting on its delivery, not on this timer
                !inner.in_flight.contains(*lane) && queued.contains(*lane)
            })
            .map(|(_, backoff)| backoff.retry_at)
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
        SpindleAnswer::Scheduled { pipelines, message } => (pipelines, message),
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

async fn attempt<H: HttpTransport, C: Clock>(state: Arc<XrpcState<H, C>>, entry: Entry) {
    let result = match state.secrets.signer(&state.knot_did) {
        Ok(signer) => {
            let auth = ServiceAuth::new(&signer, state.entropy.as_ref());
            deliver(&state.atproto, &auth, &entry)
                .await
                .map_err(Failure::from)
        }
        Err(error) => Err(Failure::transient(format!(
            "the signing key wouldn't load: {error}"
        ))),
    };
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
        let wall = state.now();
        for entry in outbox.claim_due(Instant::now(), wall) {
            deliveries.spawn(attempt(Arc::clone(&state), entry));
        }
        let idle = async {
            match outbox.next_retry() {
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
    }

    fn spindles(failures: usize, down_host: Option<&'static str>) -> Spindles {
        let attempts = Arc::new(AtomicUsize::new(0));
        let taken = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(ManualClock::new(UnixMicros::new(
            START_SECS as u64 * 1_000_000,
        )));
        let responder: Responder = {
            let (attempts, taken) = (Arc::clone(&attempts), Arc::clone(&taken));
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
                let answer = serde_json::json!({ "ci": { "pipelines": ["3kabc"], "message": format!("follow {ref_name}") } });
                taken.lock().unwrap().push((host, ref_name));
                Ok(reply(200, answer.to_string()))
            })
        };
        let atproto = Atproto::new(
            FakeHttp::new(responder),
            Arc::clone(&clock),
            KnotId::new("did:web:knot.test").unwrap(),
            PlcDirectory::new(url::Url::parse("https://plc.directory/").unwrap()).unwrap(),
        );
        Spindles {
            atproto,
            attempts,
            taken,
            clock,
        }
    }

    fn outbox(dir: &Path) -> Arc<Outbox> {
        Outbox::open(dir, limits())
    }

    async fn pump(outbox: &Outbox, world: &Spindles, now: Instant) -> Option<Instant> {
        loop {
            let due = outbox.claim_due(now, world.atproto.now().seconds());
            if due.is_empty() {
                return outbox.next_retry();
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
        outbox.settle(&first[0], Err(Failure::transient("500")), t0);
        outbox.settle(&first[1], Ok(None), t0);

        enqueue_repo(&outbox, SPINDLE, squid, &["refs/heads/b"], START_SECS);
        assert_eq!(
            refs(&outbox.claim_due(t0, wall)),
            ["refs/heads/b"],
            "the other repo's next push goes out while the stuck one backs off"
        );
        assert_eq!(outbox.next_retry(), Some(t0 + Duration::from_secs(1)));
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
        outbox.settle(&first[0], Err(Failure::transient("down")), t0);
        assert!(outbox.claim_due(t0, wall).is_empty(), "backing off");

        let retry = outbox.claim_due(t0 + Duration::from_secs(1), wall);
        assert_eq!(refs(&retry), ["refs/heads/first"]);
        outbox.settle(&retry[0], Ok(None), t0);
        assert_eq!(refs(&outbox.claim_due(t0, wall)), ["refs/heads/second"]);
    }

    #[test]
    fn an_outbox_file_from_before_per_repo_ordering_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let old = serde_json::json!([{
            "id": 7,
            "spindle": SPINDLE,
            "repo": "did:plc:squid",
            "ref_name": "refs/heads/main",
            "body": { "event": { "ref": "refs/heads/main" } },
            "queued_at": START_SECS,
        }]);
        std::fs::write(dir.path().join(FILE), old.to_string()).unwrap();
        let outbox = outbox(dir.path());
        assert_eq!(queued_refs(&outbox), ["refs/heads/main"]);
        let due = outbox.claim_due(Instant::now(), UnixSeconds::new(START_SECS));
        assert_eq!(due[0].id, 7);
        assert_eq!(outbox.inner.lock().unwrap().next_id, 8);
    }

    #[test]
    fn a_retry_already_claimed_doesnt_set_the_next_wakeup() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        enqueue(&outbox, SPINDLE, "refs/heads/main", START_SECS);
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        let first = outbox.claim_due(t0, wall);
        outbox.settle(&first[0], Err(Failure::transient("down")), t0);
        let retry_at = t0 + Duration::from_secs(1);
        assert_eq!(outbox.next_retry(), Some(retry_at));

        assert_eq!(outbox.claim_due(retry_at, wall).len(), 1);
        assert_eq!(
            outbox.next_retry(),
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
            let failure = Failure::from(AtprotoError::NotifyEvent {
                spindle: spindle(SPINDLE),
                status: HttpStatus::new(status),
            });
            outbox.settle(&entry, Err(failure), Instant::now());
            assert_eq!(outbox.queued().len() == 1, kept, "status {status}");
        }
    }

    #[test]
    fn backoff_is_forgotten_once_a_spindle_has_nothing_queued() {
        let dir = tempfile::tempdir().unwrap();
        let outbox = outbox(dir.path());
        let (t0, wall) = (Instant::now(), UnixSeconds::new(START_SECS));
        let backoff_len = || outbox.inner.lock().unwrap().backoff.len();
        enqueue(&outbox, SPINDLE, "refs/heads/expires", START_SECS);
        let entry = outbox.claim_due(t0, wall).remove(0);
        outbox.settle(&entry, Err(Failure::transient("down")), t0);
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
        outbox.settle(&entry, Err(Failure::transient("down")), t0);
        enqueue_all(
            &outbox,
            OTHER,
            &["refs/heads/1", "refs/heads/2"],
            START_SECS,
        );
        assert!(outbox.inner.lock().unwrap().backoff.is_empty());
    }
}
