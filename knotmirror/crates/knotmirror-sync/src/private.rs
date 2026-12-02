use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bobbin_runtime::Clock;
use chrono::{DateTime, TimeDelta, Utc};
use futures::StreamExt as _;
use gix::refs::FullName;
use jacquard_common::types::did::Did;
use knotmirror_db::{Db, DbError, PrivateRepoRow};
use knotmirror_git::layout::PrivateLayout;
use knotmirror_types::{
    HostHints, KnotHost, KnotPolicy, KnotRepoUrl as _, PrivateNotice, ServiceSigner,
};
use thiserror::Error;
use tokio::sync::{Notify, OnceCell, OwnedSemaphorePermit, mpsc};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tracing::{Instrument as _, debug, info, warn};
use url::Url;

use crate::admission::BackfillAdmission;
use crate::runner::{Outcome, Queue, Runner};
use crate::task::{BackfillError, fetch_into, knot_host};
use crate::{Directory, SyncConfig};

mod host;

use self::host::{
    Discovery, KnotAdvertisement, Registration, VouchedKnot, get_json, get_json_within,
};
pub use self::host::{NotifyUpstream, probe_client};

const DESCRIBE_KNOT: &str = "org.tangled.knot.describeKnot";
const LIST_SPACES: &str = "org.tangled.space.listSpaces";
const GET_RECORD: &str = "com.atproto.repo.getRecord";
const FETCH: &str = "org.tangled.git.uploadPack";
const REFS_COLLECTION: &str = "org.tangled.git.refs";
const REFS_RKEY: &str = "self";

const HOST_CONCURRENCY: usize = 4;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
const PAGE_LIMIT: usize = 100;
const SPACES_PER_PAGE: usize = 100;
const LISTING_BUDGET: usize = 64 * 1024 * 1024;
const LISTING_DEADLINE: Duration = Duration::from_secs(120);
const TICK: Duration = Duration::from_secs(60);
// a knot that won't answer keeps repos past the lease, because one blip shouldn't drop them
const UNREACHABLE_GRACE: TimeDelta = TimeDelta::hours(1);
const RENEW_AHEAD: TimeDelta = TimeDelta::minutes(10);

#[derive(Debug, Error)]
enum PrivateError {
    #[error(transparent)]
    Knot(#[from] BackfillError),
    #[error("{url}: {error}")]
    Request { url: String, error: String },
    #[error("{url} answered {status}: {error}")]
    Status {
        url: String,
        status: reqwest::StatusCode,
        error: String,
    },
    #[error("{0} sent more than {MAX_BODY_BYTES} bytes")]
    TooLarge(String),
    #[error("{0} ran the listing past {LISTING_BUDGET} bytes")]
    OverBudget(String),
    #[error("decode {url}: {error}")]
    Decode { url: String, error: String },
    #[error("a listing didn't end in {PAGE_LIMIT} pages")]
    Truncated,
    #[error("database: {0}")]
    Db(#[from] DbError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("fetch task panicked")]
    Panicked,
}

pub struct PrivateRuntime {
    pub db: Db,
    pub clock: Arc<dyn Clock>,
    pub cancel: CancellationToken,
    /// only for knots, this one has the address guard
    pub http: reqwest::Client,
    /// from `probe_client`, for the did.json probes
    pub probe: reqwest::Client,
    pub host_hints: Arc<HostHints>,
    /// only for hydrant, no address guard because hydrant is on an internal address
    pub ops: reqwest::Client,
    pub hydrant: Url,
    pub directory: Arc<Directory>,
    pub layout: PrivateLayout,
    pub knot_policy: KnotPolicy,
    /// hydrant lists hostnames with no scheme and they get this one. https outside tests
    pub knot_scheme: &'static str,
    pub signer: Arc<ServiceSigner>,
    pub notify: Option<Arc<NotifyUpstream>>,
    pub notices: mpsc::Receiver<PrivateNotice>,
    pub index_notify: Arc<Notify>,
}

struct Space {
    did: Did,
    expires_at: Option<DateTime<Utc>>,
}

/// a listing cut off by the page limit can't say the spaces it skipped are gone
struct Listing {
    spaces: Vec<Space>,
    complete: bool,
}

/// drops and notices that come after a listing began beat what the listing says
#[derive(Default)]
struct Listings {
    state: Mutex<ListingState>,
    freed: Notify,
}

#[derive(Default)]
struct ListingState {
    /// how long picking up a repo or refreshing a lease waits on a busy knot,
    /// the request timeout in production
    patience: Duration,
    seq: u64,
    dropped: HashMap<Did, u64>,
    named: HashMap<Did, u64>,
    started: Vec<u64>,
    knots: HashSet<String>,
}

struct Run {
    listings: Arc<Listings>,
    knot: Option<String>,
    started: u64,
}

impl Listings {
    fn state(&self) -> std::sync::MutexGuard<'_, ListingState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// a second listing of a knot would only sit waiting on the same slow answer
    fn begin(self: &Arc<Self>, knot: &str) -> Option<Run> {
        let mut state = self.state();
        if !state.knots.insert(knot.to_owned()) {
            return None;
        }
        let started = state.seq;
        state.started.push(started);
        Some(Run {
            listings: self.clone(),
            knot: Some(knot.to_owned()),
            started,
        })
    }

    fn watch(self: &Arc<Self>) -> Run {
        let mut state = self.state();
        let started = state.seq;
        state.started.push(started);
        Run {
            listings: self.clone(),
            knot: None,
            started,
        }
    }

    fn with_patience(patience: Duration) -> Self {
        let listings = Self::default();
        listings.state().patience = patience;
        listings
    }

    /// giving up on a busy knot leaves its repos for a later tick, which can lose the race again
    async fn begin_within(self: &Arc<Self>, knot: &str, clock: &dyn Clock) -> Option<Run> {
        let patience = self.state().patience;
        tokio::select! {
            run = self.begin_when_free(knot) => Some(run),
            () = clock.sleep(patience) => None,
        }
    }

    /// unlike `begin` this waits for a busy knot, because the host round must reach every knot
    async fn begin_when_free(self: &Arc<Self>, knot: &str) -> Run {
        loop {
            let freed = self.freed.notified();
            tokio::pin!(freed);
            freed.as_mut().enable();
            if let Some(run) = self.begin(knot) {
                return run;
            }
            freed.await;
        }
    }

    fn dropped(&self, did: &Did) {
        let mut state = self.state();
        state.seq += 1;
        if !state.started.is_empty() {
            let seq = state.seq;
            state.dropped.insert(did.clone(), seq);
        }
    }

    fn named(&self, did: &Did) {
        let mut state = self.state();
        state.seq += 1;
        if !state.started.is_empty() {
            let seq = state.seq;
            state.named.insert(did.clone(), seq);
        }
    }

    fn dropped_since(&self, did: &Did, started: u64) -> bool {
        self.state()
            .dropped
            .get(did)
            .is_some_and(|seq| *seq > started)
    }

    fn named_since(&self, did: &Did, started: u64) -> bool {
        self.state()
            .named
            .get(did)
            .is_some_and(|seq| *seq > started)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let mut state = self.listings.state();
        if let Some(knot) = &self.knot {
            state.knots.remove(knot);
        }
        if let Some(at) = state.started.iter().position(|s| *s == self.started) {
            state.started.swap_remove(at);
        }
        match state.started.iter().min().copied() {
            Some(oldest) => {
                state.dropped.retain(|_, seq| *seq > oldest);
                state.named.retain(|_, seq| *seq > oldest);
            }
            None => {
                state.dropped.clear();
                state.named.clear();
            }
        }
        drop(state);
        self.listings.freed.notify_waiters();
    }
}

struct HostRound {
    discovery: Discovery,
    synced: HashMap<KnotHost, HostSync>,
}

#[derive(Clone, Copy, Default)]
struct HostSync {
    listed: bool,
    registration_uncertain: bool,
}

struct Shared {
    db: Db,
    clock: Arc<dyn Clock>,
    cancel: CancellationToken,
    http: reqwest::Client,
    ops: reqwest::Client,
    hydrant: Url,
    directory: Arc<Directory>,
    layout: PrivateLayout,
    policy: KnotPolicy,
    scheme: &'static str,
    signer: Arc<ServiceSigner>,
    /// a drop can't land between a sync's row check and its rename because both hold this
    commit: tokio::sync::Mutex<()>,
    /// repos a notice lists that we couldn't pick up yet, asked for again every tick
    wanted: Mutex<HashSet<Did>>,
    /// repos whose db row failed to drop, retried every tick
    dropping: Mutex<HashSet<Did>>,
    /// repos a cut off listing missed, ticks skip them for early renewal and pickups
    /// until the lease runs out or a notice lists them
    unreached: Mutex<HashSet<Did>>,
    hosts: tokio::sync::Mutex<HostRound>,
    notify: Option<Arc<NotifyUpstream>>,
    index_notify: Arc<Notify>,
    listings: Arc<Listings>,
    jobs_done: Notify,
}

pub struct PrivateWorker {
    shared: Arc<Shared>,
    runner: Runner<Shared>,
    inbox: mpsc::Receiver<PrivateNotice>,
    poll_interval: Duration,
    jobs: TaskTracker,
    next_tick: tokio::time::Instant,
}

impl PrivateWorker {
    pub fn new(rt: PrivateRuntime, config: SyncConfig) -> Self {
        let shared = Shared {
            db: rt.db,
            clock: rt.clock,
            cancel: rt.cancel,
            http: rt.http,
            ops: rt.ops,
            hydrant: rt.hydrant,
            directory: rt.directory,
            layout: rt.layout,
            policy: rt.knot_policy,
            scheme: rt.knot_scheme,
            signer: rt.signer,
            commit: tokio::sync::Mutex::new(()),
            wanted: Mutex::new(HashSet::new()),
            dropping: Mutex::new(HashSet::new()),
            unreached: Mutex::new(HashSet::new()),
            hosts: tokio::sync::Mutex::new(HostRound {
                discovery: Discovery::new(rt.probe, rt.host_hints),
                synced: HashMap::new(),
            }),
            notify: rt.notify,
            index_notify: rt.index_notify,
            listings: Arc::new(Listings::with_patience(REQUEST_TIMEOUT)),
            jobs_done: Notify::new(),
        };
        let shared = Arc::new(shared);
        Self {
            next_tick: shared.clock.now_instant() + TICK,
            runner: Runner::new(
                shared.clone(),
                shared.clock.clone(),
                config.concurrency,
                config.per_knot_concurrency,
            ),
            shared,
            inbox: rt.notices,
            poll_interval: config.poll_interval,
            jobs: TaskTracker::new(),
        }
    }

    #[tracing::instrument(skip_all, fields(tangled.visibility = "private"))]
    pub async fn run(mut self) {
        info!("private sync started");
        self.start().await;
        while self.step().await {}
        info!("private sync stopped");
    }

    async fn start(&self) {
        self.shared.remember_leases().await;
        // runs before the loop, or a repo synced in the meantime looks like an orphan
        self.shared.forget_orphans().await;
        self.spawn_job(|shared| async move { shared.sync_hosts().await });
    }

    /// anything that waits on a knot goes in a job, or the loop stalls
    async fn step(&mut self) -> bool {
        if let Err(error) = self.runner.spawn_due().await {
            warn!(%error, "listing repos due for sync failed");
        }
        tokio::select! {
            () = self.shared.cancel.cancelled() => return false,
            notice = self.inbox.recv() => match notice {
                Some(notice) => {
                    self.handle(notice).await;
                    while let Ok(notice) = self.inbox.try_recv() {
                        self.handle(notice).await;
                    }
                }
                None => return false,
            },
            () = self.runner.drained().notified() => {}
            () = self.shared.jobs_done.notified() => {}
            () = self.shared.clock.sleep_until(self.next_tick) => {
                self.on_tick().await;
            }
            () = self.shared.clock.sleep(self.poll_interval) => {}
        }
        true
    }

    async fn on_tick(&mut self) {
        self.shared.drop_pending().await;
        self.shared.retire_published().await;
        self.spawn_job(|shared| async move { shared.sync_hosts().await });
        self.spawn_job(|shared| async move { shared.refresh_expiring().await });
        self.spawn_job(|shared| async move { shared.take_wanted().await });
        self.next_tick = self.shared.clock.now_instant() + TICK;
    }

    async fn handle(&self, notice: PrivateNotice) {
        match notice {
            PrivateNotice::Changed(repos) => {
                let wanted = self.shared.want(repos).await;
                if !wanted.is_empty() {
                    self.spawn_job(|shared| async move { shared.take(wanted).await });
                }
            }
            PrivateNotice::Gone(repos) => {
                for repo in repos {
                    self.shared.wanted().remove(&repo);
                    self.shared.retire(&repo).await;
                }
            }
        }
    }

    fn spawn_job<F, Fut>(&self, job: F)
    where
        F: FnOnce(Arc<Shared>) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let shared = self.shared.clone();
        let job = job(shared.clone());
        self.jobs.spawn(
            async move {
                job.await;
                shared.jobs_done.notify_one();
            }
            .in_current_span(),
        );
    }
}

impl Shared {
    fn now_secs(&self) -> u64 {
        self.clock.now_unix_micros().raw() / 1_000_000
    }

    fn now(&self) -> DateTime<Utc> {
        DateTime::from_timestamp_micros(self.clock.now_unix_micros().raw() as i64)
            .expect("unix micros should fit into a datetime")
    }

    fn wanted(&self) -> std::sync::MutexGuard<'_, HashSet<Did>> {
        self.wanted.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn dropping(&self) -> std::sync::MutexGuard<'_, HashSet<Did>> {
        self.dropping.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn unreached(&self) -> std::sync::MutexGuard<'_, HashSet<Did>> {
        self.unreached.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn want(&self, repos: Vec<Did>) -> Vec<Did> {
        let mut unheld = Vec::new();
        for repo in repos {
            // a drop takes this same lock and can't land between the notice and the queue
            let _commit = self.commit.lock().await;
            self.listings.named(&repo);
            self.unreached().remove(&repo);
            if self.dropping().remove(&repo) {
                unheld.push(repo);
                continue;
            }
            match self.db.queue_private_repo(&repo).await {
                Ok(true) => {}
                Ok(false) => unheld.push(repo),
                Err(error) => {
                    warn!(%repo, %error, "queueing a sync failed");
                    unheld.push(repo);
                }
            }
        }
        // a notice is news even for a repo already wanted, and every repo it lists without a row
        // gets picked up
        self.wanted().extend(unheld.iter().cloned());
        unheld
    }

    async fn sync_hosts(&self) {
        let Ok(mut round) = self.hosts.try_lock() else {
            return;
        };
        let HostRound { discovery, synced } = &mut *round;
        let held = &OnceCell::new();
        let before = std::mem::take(synced);
        let before = &before;
        *synced = discovery
            .advertisements(
                &self.http,
                &self.ops,
                &self.hydrant,
                &*self.clock,
                self.policy,
                self.scheme,
            )
            .await
            .map(|candidate| async move {
                let host = candidate.host().clone();
                let previous = before.get(&host).copied().unwrap_or_default();
                let sync = self.sync_advertised(candidate, previous, held).await;
                (host, sync)
            })
            .buffer_unordered(HOST_CONCURRENCY)
            .collect()
            .await;
        self.retire_published().await;
    }

    async fn sync_advertised(
        &self,
        candidate: KnotAdvertisement,
        previous: HostSync,
        held: &OnceCell<Vec<PrivateRepoRow>>,
    ) -> HostSync {
        if previous.listed && self.notify.is_none() {
            return previous;
        }
        let host = candidate.host().clone();
        let result = async {
            let (run, candidate) = match self.listings.begin(host.url().as_str()) {
                Some(run) => (run, candidate),
                None => {
                    let run = self.listings.begin_when_free(host.url().as_str()).await;
                    (
                        run,
                        KnotAdvertisement::read(&self.http, self.policy, &host).await?,
                    )
                }
            };
            Ok::<_, PrivateError>((run, candidate.vouch(&self.http).await?))
        }
        .await;
        let (run, knot) = match result {
            Ok(proof) => proof,
            Err(error) => {
                debug!(knot = %host.url(), %error, "knot identity could not be verified");
                return HostSync::default();
            }
        };
        let registration = match &self.notify {
            Some(notify) => notify.register_notify(&knot).await,
            None => Registration::Refused,
        };
        // a lost register reply can still stick and make the retry answer `created: false`
        let needs_listing = !previous.listed
            || matches!(registration, Registration::Accepted { created }
            if created || previous.registration_uncertain);
        let listed = if needs_listing {
            let result = async {
                let held = held.get_or_try_init(|| self.db.private_repos()).await?;
                self.sync_host(&knot, held, &run).await
            }
            .await;
            if let Err(error) = result {
                debug!(knot = %host.url(), %error, "no spaces listing, trying again next tick");
                false
            } else {
                true
            }
        } else {
            true
        };
        HostSync {
            listed,
            registration_uncertain: matches!(registration, Registration::Uncertain),
        }
    }

    async fn remember_leases(&self) {
        match self.db.private_repos().await {
            Ok(rows) => rows
                .iter()
                .for_each(|row| self.layout.set_lease(&row.did, row.lease_expires_at)),
            Err(error) => warn!(%error, "listing held repos failed, nothing private is served"),
        }
    }

    /// a crash between the row drop and the file removal in `retire` leaves files behind
    async fn forget_orphans(&self) {
        let held: HashSet<Did> = match self.db.private_repos().await {
            Ok(rows) => rows.into_iter().map(|row| row.did).collect(),
            Err(error) => {
                warn!(%error, "listing held repos failed, leaving the disk alone");
                return;
            }
        };
        let Ok(entries) = std::fs::read_dir(self.layout.root()) else {
            return;
        };
        for entry in entries.flatten() {
            let Some(did) = entry
                .file_name()
                .to_str()
                .and_then(|name| Did::new_owned(name).ok())
            else {
                continue;
            };
            if !held.contains(&did) {
                warn!(repo = %did, "found a repo nothing holds, dropping it");
                self.retire(&did).await;
            }
        }
    }

    async fn retire_published(&self) {
        let published = match self.db.published_private_repos().await {
            Ok(published) => published,
            Err(error) => {
                warn!(%error, "checking for published repos failed");
                return;
            }
        };
        for repo in published {
            info!(%repo, "repo was published, dropping the copy held under a lease");
            self.drop_held(&repo, false).await;
        }
    }

    async fn retire(&self, did: &Did) {
        self.drop_held(did, true).await;
    }

    /// a publish lets running reads finish, only a retire revokes the lease
    async fn drop_held(&self, did: &Did, revoke: bool) {
        let _commit = self.commit.lock().await;
        match self.db.drop_private_repo(did).await {
            Ok(_) => {
                self.dropping().remove(did);
            }
            Err(error) => {
                warn!(repo = %did, %error, "dropping the repo's row failed, trying again next tick");
                self.dropping().insert(did.clone());
            }
        }
        self.listings.dropped(did);
        self.unreached().remove(did);
        match revoke {
            true => self.layout.set_lease(did, None),
            false => self.layout.release(did),
        }
        self.remove_files(did);
    }

    async fn drop_pending(&self) {
        let pending: Vec<Did> = self.dropping().iter().cloned().collect();
        for repo in pending {
            if self.dropping().contains(&repo) {
                self.retire(&repo).await;
            }
        }
    }

    async fn retire_unreachable(&self, knot: &str, run: &Run) {
        self.retire_overdue(knot, self.now() - UNREACHABLE_GRACE, run)
            .await;
    }

    async fn retire_overdue(&self, knot: &str, cutoff: DateTime<Utc>, run: &Run) {
        match self.db.overdue_private_repo_dids(knot, cutoff).await {
            Ok(repos) => {
                for repo in repos {
                    self.retire_from(&repo, knot, run).await;
                }
            }
            Err(error) => warn!(knot, %error, "listing overdue repos failed"),
        }
    }

    /// a repo mentioned since the listing began gets asked for again, because the listing
    /// can be stale
    async fn retire_from(&self, did: &Did, knot: &str, run: &Run) {
        let _commit = self.commit.lock().await;
        if self.listings.named_since(did, run.started) {
            self.wanted().insert(did.clone());
            return;
        }
        match self.db.drop_private_repo_from(did, knot).await {
            Ok(true) => {
                self.listings.dropped(did);
                self.unreached().remove(did);
                self.layout.set_lease(did, None);
                self.remove_files(did);
            }
            Ok(false) => {}
            Err(error) => warn!(repo = %did, %error, "dropping the repo's row failed"),
        }
    }

    fn remove_files(&self, did: &Did) {
        if let Err(error) = self.layout.remove(did) {
            warn!(repo = %did, %error, "removing the repo's files failed");
        }
    }

    async fn take_wanted(&self) {
        let unreached = self.unreached().clone();
        let wanted: Vec<Did> = self.wanted().difference(&unreached).cloned().collect();
        self.take(wanted).await;
    }

    async fn take(&self, repos: Vec<Did>) {
        let mut by_knot: HashMap<KnotHost, Vec<Did>> = HashMap::new();
        for repo in repos {
            match knot_host(&self.directory, &repo, self.policy).await {
                Ok(host) => by_knot.entry(host).or_default().push(repo),
                Err(error) => {
                    debug!(%repo, %error, "no knot for the repo yet, trying again next tick")
                }
            }
        }
        futures::stream::iter(by_knot)
            .for_each_concurrent(HOST_CONCURRENCY, |(host, repos)| {
                self.take_from(host, repos)
            })
            .await;
    }

    async fn take_from(&self, host: KnotHost, repos: Vec<Did>) {
        let Some(run) = self
            .listings
            .begin_within(host.url().as_str(), self.clock.as_ref())
            .await
        else {
            debug!(knot = %host.url(), "the knot stayed busy, trying again next tick");
            return;
        };
        let Listing { spaces, complete } = match self.list_at(&host).await {
            Ok(listing) => listing,
            Err(error) => {
                debug!(knot = %host.url(), %error, "no spaces listing, trying again next tick");
                self.retire_unreachable(host.url().as_str(), &run).await;
                return;
            }
        };
        for space in spaces.iter().filter(|space| repos.contains(&space.did)) {
            if self.hold(&host, space, false, &run).await {
                self.wanted().remove(&space.did);
            }
        }
        let listed: HashSet<&Did> = spaces.iter().map(|space| &space.did).collect();
        if !complete {
            let unlisted = repos.iter().filter(|repo| !listed.contains(repo));
            self.unreached().extend(unlisted.cloned());
            return;
        }
        let mut wanted = self.wanted();
        repos
            .iter()
            .filter(|repo| !listed.contains(repo) && !self.listings.named_since(repo, run.started))
            .for_each(|repo| {
                wanted.remove(repo);
            });
    }

    /// renewing instead of upserting keeps a repo that moved to another knot where it is
    async fn hold(&self, host: &KnotHost, space: &Space, held_here: bool, run: &Run) -> bool {
        self.unreached().remove(&space.did);
        if space.expires_at.is_some_and(|expiry| expiry <= self.now()) {
            self.retire_from(&space.did, host.url().as_str(), run).await;
            return false;
        }
        let knot = host.url().as_str();
        let _commit = self.commit.lock().await;
        if self.listings.dropped_since(&space.did, run.started) {
            return false;
        }
        let held = async {
            if held_here {
                if !self
                    .db
                    .renew_private_repo(&space.did, knot, space.expires_at)
                    .await?
                {
                    return Ok(false);
                }
            } else {
                self.db
                    .upsert_private_repo(&space.did, knot, space.expires_at)
                    .await?;
            }
            self.dropping().remove(&space.did);
            self.layout.set_lease(&space.did, space.expires_at);
            self.db.queue_private_repo(&space.did).await
        }
        .await;
        match held {
            Ok(held) => held,
            Err(error) => {
                warn!(repo = %space.did, %error, "taking the repo failed");
                false
            }
        }
    }

    async fn sync_host(
        &self,
        knot: &VouchedKnot,
        held: &[PrivateRepoRow],
        run: &Run,
    ) -> Result<(), PrivateError> {
        let host = knot.host();
        let Listing { spaces, complete } = match self.list_spaces(knot).await {
            Ok(listing) => listing,
            Err(error) => {
                self.retire_unreachable(host.url().as_str(), run).await;
                return Err(error);
            }
        };
        let here: HashSet<&Did> = held
            .iter()
            .filter(|row| row.knot == host.url().as_str())
            .map(|row| &row.did)
            .collect();
        let mut listed = HashSet::new();
        for space in &spaces {
            let held_here = here.contains(&space.did);
            // any knot can list any repo, but only the one its did doc points to
            // can hand us a new one
            if !held_here && !self.lives_on(host, &space.did).await {
                continue;
            }
            listed.insert(&space.did);
            if held_here && self.moved_off(host, &space.did).await {
                self.queue_moved(&space.did).await;
                continue;
            }
            self.hold(host, space, held_here, run).await;
        }
        if complete {
            for repo in here.difference(&listed) {
                debug!(repo = %repo, "the knot stopped listing the repo, dropping it");
                self.retire_from(repo, host.url().as_str(), run).await;
            }
        } else {
            let unlisted = here.difference(&listed).map(|repo| (*repo).clone());
            self.unreached().extend(unlisted);
            self.retire_overdue(host.url().as_str(), self.now(), run)
                .await;
        }
        Ok(())
    }

    async fn lives_on(&self, host: &KnotHost, did: &Did) -> bool {
        knot_host(&self.directory, did, self.policy)
            .await
            .is_ok_and(|home| &home == host)
    }

    /// a did doc that can't be read counts as not moved
    async fn moved_off(&self, host: &KnotHost, did: &Did) -> bool {
        knot_host(&self.directory, did, self.policy)
            .await
            .is_ok_and(|home| &home != host)
    }

    /// the old knot can't renew a moved repo, which gets queued for its new knot
    async fn queue_moved(&self, did: &Did) {
        if let Err(error) = self.db.queue_private_repo(did).await {
            warn!(repo = %did, %error, "queueing a moved repo failed");
        }
    }

    /// knots send no notice when a lease renews
    async fn refresh_expiring(&self) {
        let now = self.now();
        let rows = match self.db.private_repos().await {
            Ok(rows) => rows,
            Err(error) => {
                warn!(%error, "listing held repos failed");
                return;
            }
        };
        let unreached = self.unreached().clone();
        let mut by_knot: HashMap<String, Vec<Did>> = HashMap::new();
        for row in rows {
            if row.lease_expires_at.is_some_and(|expiry| {
                expiry <= now || expiry <= now + RENEW_AHEAD && !unreached.contains(&row.did)
            }) {
                by_knot.entry(row.knot).or_default().push(row.did);
            }
        }
        futures::stream::iter(by_knot)
            .for_each_concurrent(HOST_CONCURRENCY, |(knot, repos)| {
                self.refresh_knot(knot, repos, now)
            })
            .await;
    }

    async fn refresh_knot(&self, knot: String, repos: Vec<Did>, now: DateTime<Utc>) {
        let Some(run) = self.listings.begin_within(&knot, self.clock.as_ref()).await else {
            return;
        };
        let listing = match KnotHost::parse(&knot) {
            Ok(host) => self.list_at(&host).await.map(|listing| (host, listing)),
            Err(error) => Err(PrivateError::Request {
                url: knot.clone(),
                error: error.to_string(),
            }),
        };
        let (host, Listing { spaces, complete }) = match listing {
            Ok(listing) => listing,
            Err(error) => {
                debug!(knot, %error, "no spaces listing for expired leases, trying again next tick");
                self.retire_unreachable(&knot, &run).await;
                return;
            }
        };
        let listed: HashMap<Did, Option<DateTime<Utc>>> = spaces
            .into_iter()
            .map(|space| (space.did, space.expires_at))
            .collect();
        for repo in repos {
            match listed.get(&repo) {
                Some(&expires_at) if expires_at.is_none_or(|expiry| expiry > now) => {
                    self.unreached().remove(&repo);
                    if self.moved_off(&host, &repo).await {
                        self.queue_moved(&repo).await;
                        continue;
                    }
                    let _commit = self.commit.lock().await;
                    if self.listings.dropped_since(&repo, run.started) {
                        continue;
                    }
                    match self.db.renew_private_repo(&repo, &knot, expires_at).await {
                        Ok(true) => self.layout.set_lease(&repo, expires_at),
                        Ok(false) => {}
                        Err(error) => warn!(%repo, %error, "recording the renewed lease failed"),
                    }
                }
                None if !complete => {
                    self.unreached().insert(repo);
                }
                _ => {
                    debug!(%repo, "lease ran out and its knot didn't renew it, dropping the repo");
                    self.retire_from(&repo, &knot, &run).await;
                }
            }
        }
        if !complete {
            self.retire_overdue(&knot, self.now(), &run).await;
        }
    }

    async fn sync_repo(
        &self,
        row: &PrivateRepoRow,
        admission: &BackfillAdmission,
    ) -> Result<Outcome<()>, PrivateError> {
        let sync = self.listings.watch();
        let host = knot_host(&self.directory, &row.did, self.policy).await?;
        if host.url().as_str() != row.knot {
            debug!(repo = %row.did, "repo moved to another knot, dropping it");
            self.retire(&row.did).await;
            self.wanted().insert(row.did.clone());
            return Ok(Outcome::Dropped);
        }
        let Some(_knot_permit) = admission.try_acquire(host.url()).await else {
            return Ok(Outcome::Deferred);
        };

        let default_branch = self.default_branch(&host, &row.did).await?;
        let branch = FullName::try_from(format!("refs/heads/{default_branch}"))
            .map_err(|e| BackfillError::MalformedRefs(e.to_string()))?;
        let token = self.signer.token(row.did.as_str(), FETCH, self.now_secs());
        let url = host.repo_url(row.did.as_str());
        let live = self.layout.repo_path(&row.did);
        let staging = if live.exists() {
            None
        } else {
            Some(
                tempfile::Builder::new()
                    .prefix(knot_git::INCOMING_PREFIX)
                    .tempdir_in(self.layout.root())?,
            )
        };
        let target = staging
            .as_ref()
            .map_or_else(|| live.clone(), |dir| dir.path().to_owned());
        let span = tracing::Span::current();
        let fetched = tokio::task::spawn_blocking(move || {
            span.in_scope(|| fetch_into(&url, &target, None, branch, Some(&token)))
        })
        .await
        .map_err(|_| PrivateError::Panicked)?;

        let _commit = self.commit.lock().await;
        // a drop and a new hold on the same knot still pass the db check
        if !self.db.has_private_repo_from(&row.did, &row.knot).await?
            || self.listings.dropped_since(&row.did, sync.started)
        {
            // a fetch into a live repo can put files back after a drop, failed or not
            self.layout.remove(&row.did)?;
            return Ok(Outcome::Dropped);
        }
        let head = fetched?.map(|oid| oid.to_string());
        if let Some(staging) = staging {
            std::fs::rename(staging.path(), &live)?;
        }
        self.db
            .mark_private_synced(row, &default_branch, head.as_deref())
            .await?;
        Ok(Outcome::Landed(()))
    }

    async fn default_branch(&self, host: &KnotHost, did: &Did) -> Result<String, PrivateError> {
        #[derive(serde::Deserialize)]
        struct Record {
            value: Refs,
        }
        #[derive(serde::Deserialize)]
        struct Refs {
            #[serde(rename = "defaultBranch")]
            default_branch: String,
        }
        let token = self.signer.token(did.as_str(), GET_RECORD, self.now_secs());
        let record: Record = get_json(
            &self.http,
            host,
            GET_RECORD,
            &[
                ("repo", did.as_str()),
                ("collection", REFS_COLLECTION),
                ("rkey", REFS_RKEY),
            ],
            Some(token),
        )
        .await?;
        Ok(record.value.default_branch)
    }

    async fn list_at(&self, host: &KnotHost) -> Result<Listing, PrivateError> {
        let knot = KnotAdvertisement::read(&self.http, self.policy, host)
            .await?
            .vouch(&self.http)
            .await?;
        self.list_spaces(&knot).await
    }

    async fn list_spaces(&self, knot: &VouchedKnot) -> Result<Listing, PrivateError> {
        let host = knot.host();
        #[derive(serde::Deserialize)]
        struct Page {
            #[serde(default)]
            spaces: Vec<View>,
            cursor: Option<String>,
        }
        #[derive(serde::Deserialize)]
        struct View {
            uri: String,
            #[serde(rename = "expiresAt")]
            expires_at: Option<String>,
        }
        let deadline = self.clock.now_instant() + LISTING_DEADLINE;
        let limit = SPACES_PER_PAGE.to_string();
        let mut budget = LISTING_BUDGET;
        let mut spaces = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..PAGE_LIMIT {
            let mut query = vec![("limit", limit.as_str())];
            if let Some(cursor) = cursor.as_deref() {
                query.push(("cursor", cursor));
            }
            // the token audience is the knot's did because listSpaces isn't for any one repo
            let token = self
                .signer
                .token(knot.did().as_str(), LIST_SPACES, self.now_secs());
            let page: Page = get_json_within(
                &self.http,
                host,
                LIST_SPACES,
                &query,
                Some(token),
                &mut budget,
            )
            .await?;
            if page.spaces.len() > SPACES_PER_PAGE {
                return Err(PrivateError::Decode {
                    url: host.url().to_string(),
                    error: format!(
                        "{} spaces in a page of {SPACES_PER_PAGE}",
                        page.spaces.len()
                    ),
                });
            }
            spaces.extend(page.spaces.into_iter().filter_map(|view| {
                let did = Did::new_owned(&view.uri).ok()?;
                let expires_at = DateTime::parse_from_rfc3339(view.expires_at.as_deref()?)
                    .ok()?
                    .with_timezone(&Utc);
                Some(Space {
                    did,
                    expires_at: Some(expires_at),
                })
            }));
            cursor = page.cursor;
            if cursor.is_none() {
                return Ok(Listing {
                    spaces,
                    complete: true,
                });
            }
            if self.clock.now_instant() > deadline {
                warn!(knot = %host.url(), "the spaces listing ran past {LISTING_DEADLINE:?}, keeping what it listed");
                return Ok(Listing {
                    spaces,
                    complete: false,
                });
            }
        }
        warn!(knot = %host.url(), "the spaces listing didn't end in {PAGE_LIMIT} pages, using what it named");
        Ok(Listing {
            spaces,
            complete: false,
        })
    }
}

impl Queue for Shared {
    type Row = PrivateRepoRow;
    type Landed = ();
    type Error = PrivateError;

    fn did(row: &PrivateRepoRow) -> &Did {
        &row.did
    }

    fn retry_count(row: &PrivateRepoRow) -> i32 {
        row.retry_count
    }

    async fn due(&self, now_us: i64, limit: i64) -> Result<Vec<PrivateRepoRow>, DbError> {
        self.db.pending_private_repos(now_us, limit).await
    }

    async fn sync(
        &self,
        row: &PrivateRepoRow,
        admission: &BackfillAdmission,
        _permit: OwnedSemaphorePermit,
    ) -> Result<Outcome<()>, PrivateError> {
        self.sync_repo(row, admission).await
    }

    /// the row is marked in `sync_repo`, because the rename and the mark share the commit lock
    async fn landed(&self, _row: &PrivateRepoRow, _landed: &()) -> Result<(), DbError> {
        self.index_notify.notify_one();
        Ok(())
    }

    async fn deferred(&self, row: &PrivateRepoRow, retry_after_us: i64) -> Result<(), DbError> {
        self.db.defer_private_repo(row, retry_after_us).await
    }

    async fn failed(
        &self,
        row: &PrivateRepoRow,
        error: &str,
        retry_after_us: i64,
    ) -> Result<(), DbError> {
        self.db
            .mark_private_failed(row, error, retry_after_us)
            .await
    }

    fn finished(
        &self,
        row: &PrivateRepoRow,
        result: Result<&Outcome<()>, &PrivateError>,
        _elapsed: Duration,
    ) {
        match result {
            Ok(Outcome::Landed(())) => debug!(repo = %row.did, "private sync landed"),
            Ok(Outcome::Deferred) => debug!(repo = %row.did, "private sync deferred"),
            Ok(Outcome::Dropped) => debug!(repo = %row.did, "private sync dropped"),
            Err(error) => info!(repo = %row.did, %error, "private sync failed"),
        }
    }
}

fn error_name(body: &[u8]) -> String {
    #[derive(serde::Deserialize)]
    struct Body {
        error: String,
    }
    serde_json::from_slice::<Body>(body).map_or_else(|_| String::new(), |body| body.error)
}

#[cfg(test)]
mod tests;
