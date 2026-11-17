use std::collections::{HashMap, HashSet};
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
    KnotHost, KnotPolicy, KnotRepoUrl as _, PrivateNotice, ServiceSigner, backoff_us, now_us,
};
use serde::de::DeserializeOwned;
use thiserror::Error;
use tokio::sync::{Notify, Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};
use url::Url;

use crate::admission::BackfillAdmission;
use crate::task::{BackfillError, fetch_into, knot_host};
use crate::{BATCH_SIZE, DEFER_HOLD_US, Directory, SyncConfig};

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
const TICK: Duration = Duration::from_secs(60);
// a knot that won't answer keeps repos past the lease, because one blip shouldn't drop them
const UNREACHABLE_GRACE: TimeDelta = TimeDelta::hours(1);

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
    /// only for hydrant, no address guard because hydrant is on an internal address
    pub ops: reqwest::Client,
    pub hydrant: Url,
    pub directory: Arc<Directory>,
    pub layout: PrivateLayout,
    pub knot_policy: KnotPolicy,
    /// hydrant lists hostnames with no scheme and they get this one. https outside tests
    pub knot_scheme: &'static str,
    pub signer: Arc<ServiceSigner>,
    pub notices: mpsc::Receiver<PrivateNotice>,
}

struct Knot {
    host: KnotHost,
    did: String,
}

struct Space {
    did: Did,
    expires_at: Option<DateTime<Utc>>,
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
    /// repos a notice named that we couldn't take yet, asked for again every tick
    wanted: Mutex<HashSet<Did>>,
    in_flight: scc::HashSet<Did>,
    admission: BackfillAdmission,
    semaphore: Arc<Semaphore>,
    drained: Notify,
}

pub struct PrivateWorker {
    shared: Arc<Shared>,
    inbox: mpsc::Receiver<PrivateNotice>,
    poll_interval: Duration,
    tasks: JoinSet<()>,
}

enum Synced {
    Landed,
    Deferred,
    Dropped,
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
            in_flight: scc::HashSet::new(),
            admission: BackfillAdmission::new(config.concurrency, config.per_knot_concurrency),
            semaphore: Arc::new(Semaphore::new(config.concurrency)),
            drained: Notify::new(),
        };
        Self {
            shared: Arc::new(shared),
            inbox: rt.notices,
            poll_interval: config.poll_interval,
            tasks: JoinSet::new(),
        }
    }

    pub async fn run(mut self) -> Result<(), crate::SyncError> {
        info!("private sync started");
        self.round().await;
        let mut next_tick = self.shared.clock.now_instant() + TICK;
        loop {
            self.spawn_due().await?;
            tokio::select! {
                () = self.shared.cancel.cancelled() => break,
                notice = self.inbox.recv() => match notice {
                    Some(notice) => {
                        self.handle(notice).await;
                        while let Ok(notice) = self.inbox.try_recv() {
                            self.handle(notice).await;
                        }
                    }
                    None => break,
                },
                () = self.shared.drained.notified() => {}
                () = self.shared.clock.sleep_until(next_tick) => {
                    self.tick().await;
                    next_tick = self.shared.clock.now_instant() + TICK;
                }
                () = self.shared.clock.sleep(self.poll_interval) => {}
            }
        }
        info!("private sync stopped");
        Ok(())
    }

    pub async fn handle(&self, notice: PrivateNotice) {
        self.shared.handle(notice).await;
    }

    pub async fn round(&self) {
        self.shared.round().await;
    }

    pub async fn tick(&self) {
        self.shared.tick().await;
    }

    pub async fn spawn_due(&mut self) -> Result<(), crate::SyncError> {
        while self.tasks.try_join_next().is_some() {}
        let due = self
            .shared
            .db
            .pending_private_repos(now_us(&*self.shared.clock), BATCH_SIZE)
            .await?;
        for row in due {
            if self.shared.in_flight.contains_sync(&row.did) {
                continue;
            }
            let Ok(permit) = self.shared.semaphore.clone().try_acquire_owned() else {
                break;
            };
            if self.shared.in_flight.insert_sync(row.did.clone()).is_err() {
                break;
            }
            let shared = self.shared.clone();
            self.tasks.spawn(async move {
                let _permit = permit;
                shared.sync(row).await;
            });
        }
        Ok(())
    }

    pub async fn idle(&mut self) {
        while self.tasks.join_next().await.is_some() {}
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

    async fn handle(&self, notice: PrivateNotice) {
        match notice {
            PrivateNotice::Changed(repos) => {
                for repo in repos {
                    match self.db.queue_private_repo(&repo).await {
                        Ok(true) => {}
                        Ok(false) => {
                            self.wanted().insert(repo);
                        }
                        Err(error) => {
                            warn!(%repo, %error, "queueing a sync failed");
                            self.wanted().insert(repo);
                        }
                    }
                }
                self.take_wanted().await;
            }
            PrivateNotice::Gone(repos) => {
                for repo in repos {
                    self.wanted().remove(&repo);
                    self.retire(&repo).await;
                }
            }
        }
    }

    async fn tick(&self) {
        self.retire_published().await;
        self.refresh_expired().await;
        self.take_wanted().await;
    }

    async fn round(&self) {
        self.forget_orphans().await;
        let hosts = match self.list_hosts().await {
            Ok(hosts) => hosts,
            Err(error) => {
                warn!(%error, "host discovery failed");
                return;
            }
        };
        let held = match self.db.private_repos().await {
            Ok(held) => held,
            Err(error) => {
                warn!(%error, "listing held repos failed");
                return;
            }
        };
        futures::stream::iter(hosts)
            .for_each_concurrent(HOST_CONCURRENCY, |host| self.sync_host(host, &held))
            .await;
        self.retire_published().await;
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
            self.retire(&repo).await;
        }
    }

    async fn retire(&self, did: &Did) {
        let _commit = self.commit.lock().await;
        if let Err(error) = self.db.drop_private_repo(did).await {
            warn!(repo = %did, %error, "dropping the repo's row failed");
        }
        self.remove_files(did);
    }

    /// for drops a knot's listing asks for, which can be older than a move to another knot
    async fn retire_from(&self, did: &Did, knot: &str) {
        let _commit = self.commit.lock().await;
        match self.db.drop_private_repo_from(did, knot).await {
            Ok(true) => self.remove_files(did),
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
        let wanted: Vec<Did> = self.wanted().iter().cloned().collect();
        let mut by_knot: HashMap<KnotHost, Vec<Did>> = HashMap::new();
        for repo in wanted {
            match knot_host(&self.directory, &repo, self.policy).await {
                Ok(host) => by_knot.entry(host).or_default().push(repo),
                Err(error) => {
                    debug!(%repo, %error, "no knot for the repo yet, trying again next tick")
                }
            }
        }
        for (host, repos) in by_knot {
            let spaces = match self.knot(host.clone()).await {
                Ok(knot) => self.list_spaces(&knot).await,
                Err(error) => Err(error),
            };
            let spaces = match spaces {
                Ok(spaces) => spaces,
                Err(error) => {
                    debug!(knot = %host.url(), %error, "no spaces listing, trying again next tick");
                    continue;
                }
            };
            for space in spaces.iter().filter(|space| repos.contains(&space.did)) {
                if self.hold(&host, space, false).await {
                    self.wanted().remove(&space.did);
                }
            }
            let listed: HashSet<&Did> = spaces.iter().map(|space| &space.did).collect();
            let mut wanted = self.wanted();
            repos
                .iter()
                .filter(|repo| !listed.contains(repo))
                .for_each(|repo| {
                    wanted.remove(repo);
                });
        }
    }

    /// renewing instead of upserting keeps a repo that moved to another knot where it is
    async fn hold(&self, host: &KnotHost, space: &Space, held_here: bool) -> bool {
        if space.expires_at.is_some_and(|expiry| expiry <= self.now()) {
            self.retire_from(&space.did, host.url().as_str()).await;
            return false;
        }
        let knot = host.url().as_str();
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

    async fn sync_host(&self, hostname: String, held: &[PrivateRepoRow]) {
        let host = match self
            .policy
            .safe_knot_host(&format!("{}://{hostname}", self.scheme))
        {
            Ok(host) => host,
            Err(reason) => {
                debug!(hostname, reason, "host isn't a usable knot");
                return;
            }
        };
        let spaces = match self.knot(host.clone()).await {
            Ok(knot) => self.list_spaces(&knot).await,
            Err(error) => Err(error),
        };
        let spaces = match spaces {
            Ok(spaces) => spaces,
            Err(error) => {
                debug!(hostname, %error, "no spaces listing, skipping the host");
                return;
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
            // any knot can list any repo, but only the one its did doc names can hand us a new one
            if !held_here && !self.lives_on(&host, &space.did).await {
                continue;
            }
            listed.insert(&space.did);
            self.hold(&host, space, held_here).await;
        }
        for repo in here.difference(&listed) {
            debug!(repo = %repo, "the knot stopped listing the repo, dropping it");
            self.retire_from(repo, host.url().as_str()).await;
        }
    }

    async fn lives_on(&self, host: &KnotHost, did: &Did) -> bool {
        knot_host(&self.directory, did, self.policy)
            .await
            .is_ok_and(|home| &home == host)
    }

    /// expired leases are checked with the knot, because renewals never send a notice
    async fn refresh_expired(&self) {
        let now = self.now();
        let rows = match self.db.private_repos().await {
            Ok(rows) => rows,
            Err(error) => {
                warn!(%error, "listing held repos failed");
                return;
            }
        };
        let mut by_knot: HashMap<String, Vec<(Did, DateTime<Utc>)>> = HashMap::new();
        for row in rows {
            if let Some(expiry) = row.lease_expires_at.filter(|expiry| *expiry <= now) {
                by_knot.entry(row.knot).or_default().push((row.did, expiry));
            }
        }
        for (knot, repos) in by_knot {
            let listing = match KnotHost::parse(&knot) {
                Ok(host) => match self.knot(host).await {
                    Ok(knot) => self.list_spaces(&knot).await,
                    Err(error) => Err(error),
                },
                Err(error) => Err(PrivateError::Request {
                    url: knot.clone(),
                    error: error.to_string(),
                }),
            };
            let listed: HashMap<Did, Option<DateTime<Utc>>> = match listing {
                Ok(spaces) => spaces
                    .into_iter()
                    .map(|space| (space.did, space.expires_at))
                    .collect(),
                Err(error) => {
                    debug!(knot, %error, "no spaces listing for expired leases, trying again next tick");
                    for (repo, expiry) in repos {
                        if expiry + UNREACHABLE_GRACE <= now {
                            self.retire_from(&repo, &knot).await;
                        }
                    }
                    continue;
                }
            };
            for (repo, _) in repos {
                match listed.get(&repo) {
                    Some(&expires_at) if expires_at.is_none_or(|expiry| expiry > now) => {
                        if let Err(error) =
                            self.db.renew_private_repo(&repo, &knot, expires_at).await
                        {
                            warn!(%repo, %error, "recording the renewed lease failed");
                        }
                    }
                    _ => {
                        debug!(%repo, "lease ran out and its knot didn't renew it, dropping the repo");
                        self.retire_from(&repo, &knot).await;
                    }
                }
            }
        }
    }

    async fn sync(self: Arc<Self>, row: PrivateRepoRow) {
        let outcome = self.sync_repo(&row).await;
        let outcome = match outcome {
            Ok(Synced::Landed) => "landed",
            Ok(Synced::Deferred) => {
                self.record(
                    self.db
                        .defer_private_repo(&row, now_us(&*self.clock) + DEFER_HOLD_US)
                        .await,
                );
                "deferred"
            }
            Ok(Synced::Dropped) => "dropped",
            Err(error) => {
                info!(repo = %row.did, %error, "private sync failed");
                let retry_after = now_us(&*self.clock) + backoff_us(row.retry_count);
                self.record(
                    self.db
                        .mark_private_failed(&row, &error.to_string(), retry_after)
                        .await,
                );
                "failed"
            }
        };
        debug!(repo = %row.did, outcome, "private sync finished");
        let _ = self.in_flight.remove_sync(&row.did);
        self.drained.notify_one();
    }

    fn record(&self, written: Result<(), DbError>) {
        if let Err(error) = written {
            warn!(%error, "recording the sync outcome failed");
        }
    }

    async fn sync_repo(&self, row: &PrivateRepoRow) -> Result<Synced, PrivateError> {
        let host = knot_host(&self.directory, &row.did, self.policy).await?;
        if host.url().as_str() != row.knot {
            debug!(repo = %row.did, "repo moved to another knot, dropping it");
            self.retire(&row.did).await;
            return Ok(Synced::Dropped);
        }
        let Some(_knot_permit) = self.admission.try_acquire(host.url()).await else {
            return Ok(Synced::Deferred);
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
        let fetched = tokio::task::spawn_blocking(move || {
            fetch_into(&url, &target, None, branch, Some(&token))
        })
        .await
        .map_err(|_| PrivateError::Panicked)?;

        let _commit = self.commit.lock().await;
        if !self.db.has_private_repo(&row.did).await? {
            // a fetch into a live repo can put files back after a drop, failed or not
            self.layout.remove(&row.did)?;
            return Ok(Synced::Dropped);
        }
        fetched?;
        if let Some(staging) = staging {
            std::fs::rename(staging.path(), &live)?;
        }
        self.db.mark_private_synced(row, &default_branch).await?;
        Ok(Synced::Landed)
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
        let record: Record = self
            .get_json(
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

    async fn knot(&self, host: KnotHost) -> Result<Knot, PrivateError> {
        #[derive(serde::Deserialize)]
        struct Described {
            did: String,
        }
        let described: Described = self.get_json(&host, DESCRIBE_KNOT, &[], None).await?;
        Ok(Knot {
            host,
            did: described.did,
        })
    }

    async fn list_spaces(&self, knot: &Knot) -> Result<Vec<Space>, PrivateError> {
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
        let mut spaces = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..PAGE_LIMIT {
            let mut query = vec![("limit", "100")];
            if let Some(cursor) = cursor.as_deref() {
                query.push(("cursor", cursor));
            }
            // the token audience is the knot's did because listSpaces names no repo
            let token = self.signer.token(&knot.did, LIST_SPACES, self.now_secs());
            let page: Page = self
                .get_json(&knot.host, LIST_SPACES, &query, Some(token))
                .await?;
            spaces.extend(page.spaces.into_iter().filter_map(|view| {
                Some(Space {
                    did: Did::new_owned(&view.uri).ok()?,
                    expires_at: view
                        .expires_at
                        .and_then(|at| DateTime::parse_from_rfc3339(&at).ok())
                        .map(|at| at.with_timezone(&Utc)),
                })
            }));
            cursor = page.cursor;
            if cursor.is_none() {
                return Ok(spaces);
            }
        }
        Err(PrivateError::Truncated)
    }

    async fn list_hosts(&self) -> Result<Vec<String>, PrivateError> {
        #[derive(serde::Deserialize)]
        struct Page {
            #[serde(default)]
            hosts: Vec<Host>,
            cursor: Option<String>,
        }
        #[derive(serde::Deserialize)]
        struct Host {
            hostname: String,
            status: Option<String>,
        }
        let mut hosts = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..PAGE_LIMIT {
            let mut url = self.hydrant.clone();
            url.set_path("/xrpc/com.atproto.sync.listHosts");
            {
                let mut pairs = url.query_pairs_mut();
                pairs.append_pair("limit", "1000");
                if let Some(cursor) = cursor.as_deref() {
                    pairs.append_pair("cursor", cursor);
                }
            }
            let page: Page = self
                .read_json(self.ops.get(url.clone()), url.as_str())
                .await?;
            hosts.extend(
                page.hosts
                    .into_iter()
                    .filter(|host| host.status.as_deref() != Some("banned"))
                    .map(|host| host.hostname),
            );
            cursor = page.cursor;
            if cursor.is_none() {
                return Ok(hosts);
            }
        }
        Err(PrivateError::Truncated)
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        host: &KnotHost,
        nsid: &str,
        query: &[(&str, &str)],
        token: Option<String>,
    ) -> Result<T, PrivateError> {
        let mut url = host.url().clone();
        url.set_path(&format!("/xrpc/{nsid}"));
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let mut request = self.http.get(url.clone());
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        self.read_json(request, url.as_str()).await
    }

    async fn read_json<T: DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
        url: &str,
    ) -> Result<T, PrivateError> {
        let request_error = |error: reqwest::Error| PrivateError::Request {
            url: url.to_owned(),
            error: error.to_string(),
        };
        let mut response = request
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(request_error)?;
        let status = response.status();
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(request_error)? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_BODY_BYTES {
                return Err(PrivateError::TooLarge(url.to_owned()));
            }
        }
        if !status.is_success() {
            return Err(PrivateError::Status {
                url: url.to_owned(),
                status,
                error: error_name(&body),
            });
        }
        serde_json::from_slice(&body).map_err(|e| PrivateError::Decode {
            url: url.to_owned(),
            error: e.to_string(),
        })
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
