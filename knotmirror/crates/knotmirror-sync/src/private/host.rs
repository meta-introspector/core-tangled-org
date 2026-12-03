use std::collections::{HashMap, HashSet, hash_map::Entry};
use std::sync::Arc;
use std::time::Duration;

use bobbin_runtime::Clock;
use futures::{Stream, StreamExt as _, stream};
use knotmirror_types::{
    HostHints, KnotHost, KnotPolicy, NotifyClient, REGISTER_NOTIFY, ServiceSigner,
};
use serde::{Deserialize, de::DeserializeOwned};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};
use url::Url;

use super::{
    DESCRIBE_KNOT, Did, HOST_CONCURRENCY, MAX_BODY_BYTES, PAGE_LIMIT, PrivateError,
    REQUEST_TIMEOUT, TICK, error_name,
};

const REGISTER_TIMEOUT: Duration = Duration::from_secs(15);
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const PROBE_BODY_BYTES: usize = 16 * 1024;
const PROBE_CONCURRENCY: usize = 36;
const PROBES_PER_ROUND: usize = 1024;
const NEGATIVE_RECHECK_SECS: u64 = 24 * 60 * 60;
const MAX_FAILED_RECHECK_SECS: u64 = 6 * 60 * 60;
const FAILED_RECHECK_SECS: u64 = 10 * 60;
const KNOT_SERVICE: &str = "#tangled_knot";

pub(super) enum Registration {
    Accepted { created: bool },
    Refused,
    Uncertain,
}

pub struct NotifyUpstream {
    pub http: reqwest::Client,
    /// from `probe_client`, for the did.json probes
    pub probe: reqwest::Client,
    pub host_hints: Arc<HostHints>,
    pub ops: reqwest::Client,
    pub hydrant: Url,
    pub clock: Arc<dyn Clock>,
    pub policy: KnotPolicy,
    pub scheme: &'static str,
    pub signer: Arc<ServiceSigner>,
    pub notify: Arc<NotifyClient>,
}

impl NotifyUpstream {
    pub async fn run(self: Arc<Self>, cancel: CancellationToken) {
        let mut hosts = Discovery::new(self.probe.clone(), self.host_hints.clone());
        loop {
            let next = self.clock.now_instant() + TICK;
            tokio::select! {
                () = cancel.cancelled() => return,
                () = async {
                    self.register_hosts(&mut hosts).await;
                    self.clock.sleep_until(next).await;
                } => {}
            }
        }
    }

    async fn register_hosts(&self, hosts: &mut Discovery) {
        hosts
            .advertisements(
                &self.http,
                &self.ops,
                &self.hydrant,
                &*self.clock,
                self.policy,
                self.scheme,
            )
            .await
            .for_each_concurrent(HOST_CONCURRENCY, |advertisement| async move {
                match advertisement.vouch(&self.http).await {
                    Ok(knot) => {
                        self.register_notify(&knot).await;
                    }
                    Err(error) => debug!(%error, "knot description could not be verified"),
                }
            })
            .await;
    }

    pub(super) async fn register_notify(&self, knot: &VouchedKnot) -> Registration {
        match tokio::time::timeout(REGISTER_TIMEOUT, self.try_register_notify(knot)).await {
            Ok(Ok(created)) => Registration::Accepted { created },
            Ok(Err(error)) => {
                debug!(knot = %knot.host().url(), %error, "couldn't register for notices");
                match error {
                    PrivateError::Status { status, .. } if status.is_client_error() => {
                        Registration::Refused
                    }
                    _ => Registration::Uncertain,
                }
            }
            Err(_) => {
                debug!(knot = %knot.host().url(), "registering for notices timed out");
                Registration::Uncertain
            }
        }
    }

    async fn try_register_notify(&self, knot: &VouchedKnot) -> Result<bool, PrivateError> {
        #[derive(serde::Deserialize)]
        struct Registered {
            created: bool,
        }
        let mut url = knot.host().url().clone();
        url.set_path(&format!("/xrpc/{REGISTER_NOTIFY}"));
        let did = knot.did().as_str();
        let auth = self.signer.token(
            did,
            REGISTER_NOTIFY,
            self.clock.now_unix_micros().raw() / 1_000_000,
        );
        let request = self.http.post(url.clone()).bearer_auth(auth).json(
            &serde_json::json!({ "endpoint": self.notify.endpoint(), "token": self.notify.token(did) }),
        );
        let mut unlimited = usize::MAX;
        let response: Registered = read_json(request, url.as_str(), &mut unlimited).await?;
        Ok(response.created)
    }
}

/// each probe reaches its host once, so a pooled connection would only sit idle holding a file
/// descriptor
pub fn probe_client(builder: reqwest::ClientBuilder) -> reqwest::Result<reqwest::Client> {
    builder.pool_max_idle_per_host(0).build()
}

pub(super) struct Discovery {
    probe: reqwest::Client,
    hints: Arc<HostHints>,
    hosts: HashMap<KnotHost, HostState>,
}

#[derive(Clone, Copy, Default)]
enum Schedule {
    #[default]
    Ready,
    Advertised,
    Failed {
        at: u64,
        delay: u64,
    },
    Negative {
        at: u64,
    },
}

#[derive(Default)]
struct HostState {
    schedule: Schedule,
    known: bool,
    firehose_live: bool,
}

impl HostState {
    fn observe_firehose(&mut self, live: bool) -> bool {
        let recovered = live
            && !self.firehose_live
            && matches!(
                self.schedule,
                Schedule::Failed { .. } | Schedule::Negative { .. }
            );
        if recovered {
            self.schedule = Schedule::Ready;
        }
        self.firehose_live = live;
        recovered
    }

    fn failed(&mut self, now: u64, error: &PrivateError) {
        let definite = match error {
            PrivateError::Status { status, .. } => matches!(
                *status,
                reqwest::StatusCode::NOT_FOUND | reqwest::StatusCode::GONE
            ),
            PrivateError::Decode { .. } => true,
            _ => false,
        };
        if !self.known && definite {
            self.schedule = Schedule::Negative {
                at: now + NEGATIVE_RECHECK_SECS,
            };
            return;
        }
        let delay = match self.schedule {
            Schedule::Failed { delay, .. } if !self.known => {
                (delay * 2).min(MAX_FAILED_RECHECK_SECS)
            }
            _ => FAILED_RECHECK_SECS,
        };
        self.schedule = Schedule::Failed {
            at: now + delay,
            delay,
        };
    }
}

impl Discovery {
    pub(super) fn new(probe: reqwest::Client, hints: Arc<HostHints>) -> Self {
        Self {
            probe,
            hints,
            hosts: HashMap::new(),
        }
    }

    pub(super) async fn advertisements<'a>(
        &'a mut self,
        http: &'a reqwest::Client,
        ops: &reqwest::Client,
        hydrant: &Url,
        clock: &dyn Clock,
        policy: KnotPolicy,
        scheme: &str,
    ) -> impl Stream<Item = KnotAdvertisement> + 'a {
        let window = TICK - PROBE_TIMEOUT;
        let last_start = tokio::time::Instant::now() + window;
        let mut priority = HashSet::new();
        match list_hosts(ops, hydrant, policy, scheme).await {
            Ok(hosts) => {
                self.hosts.retain(|host, _| hosts.contains_key(host));
                for (host, live) in hosts {
                    match self.hosts.entry(host) {
                        Entry::Vacant(entry) => {
                            priority.insert(entry.key().clone());
                            entry.insert(HostState {
                                firehose_live: live,
                                ..Default::default()
                            });
                        }
                        Entry::Occupied(mut entry) => {
                            if entry.get_mut().observe_firehose(live) {
                                priority.insert(entry.key().clone());
                            }
                        }
                    }
                }
            }
            Err(error) => warn!(%error, "host discovery failed"),
        }
        for host in self.hints.take() {
            if let Some(state) = self.hosts.get_mut(&host)
                && !matches!(state.schedule, Schedule::Advertised)
            {
                state.schedule = Schedule::Ready;
                priority.insert(host);
            }
        }

        let now = clock.now_unix_micros().raw() / 1_000_000;
        let mut advertised = Vec::new();
        let mut due = Vec::new();
        for (host, state) in &self.hosts {
            match state.schedule {
                Schedule::Ready => due.push((0, host.clone())),
                Schedule::Advertised => advertised.push(host.clone()),
                Schedule::Failed { at, .. } | Schedule::Negative { at } if at <= now => {
                    due.push((at, host.clone()));
                }
                _ => {}
            }
        }
        due.sort_unstable_by_key(|(at, host)| (!priority.contains(host), *at));
        let probe = self.probe.clone();
        let read = move |http: reqwest::Client, host| async move {
            let result = KnotAdvertisement::read(&http, policy, &host).await;
            (host, result)
        };
        let advertised = stream::iter(advertised)
            .map(move |host| read(http.clone(), host))
            .buffer_unordered(HOST_CONCURRENCY);
        let mut cadence = tokio::time::interval(window / PROBES_PER_ROUND as u32);
        cadence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let unknown = stream::unfold(
            (due.into_iter().take(PROBES_PER_ROUND), cadence),
            move |(mut due, mut cadence)| async move {
                let (_, host) = due.next()?;
                tokio::select! {
                    biased;
                    () = tokio::time::sleep_until(last_start) => None,
                    _ = cadence.tick() => Some((host, (due, cadence))),
                }
            },
        )
        .map(move |host| read(probe.clone(), host))
        .buffer_unordered(PROBE_CONCURRENCY);
        stream::select(advertised, unknown).filter_map(move |(host, result)| {
            let state = self
                .hosts
                .get_mut(&host)
                .expect("round hosts are still tracked");
            let advertisement = match result {
                Ok(knot) => {
                    state.known = true;
                    state.schedule = Schedule::Advertised;
                    Some(knot)
                }
                Err(error) => {
                    state.failed(now, &error);
                    None
                }
            };
            futures::future::ready(advertisement)
        })
    }
}

pub(super) struct KnotAdvertisement {
    host: KnotHost,
    did: Did,
}

impl KnotAdvertisement {
    pub(super) async fn read(
        http: &reqwest::Client,
        policy: KnotPolicy,
        host: &KnotHost,
    ) -> Result<Self, PrivateError> {
        #[derive(Deserialize)]
        struct Document {
            id: Did,
            #[serde(default)]
            service: Vec<Service>,
        }
        #[derive(Deserialize)]
        struct Service {
            id: String,
            #[serde(rename = "type")]
            kind: serde_json::Value,
            #[serde(rename = "serviceEndpoint")]
            endpoint: serde_json::Value,
        }

        policy
            .safe_knot_host(host.url().as_str())
            .map_err(|reason| PrivateError::Request {
                url: host.url().to_string(),
                error: reason.to_owned(),
            })?;
        let mut url = host.url().clone();
        url.set_path("/.well-known/did.json");
        let bad_document = || PrivateError::Decode {
            url: url.to_string(),
            error: "did document does not name a knot at this origin".to_owned(),
        };
        let expected = format!("did:web:{}", host.url().authority().replace(':', "%3A"));
        let mut budget = PROBE_BODY_BYTES;
        let doc: Document = tokio::time::timeout(
            PROBE_TIMEOUT,
            read_json(http.get(url.clone()), url.as_str(), &mut budget),
        )
        .await
        .map_err(|error| PrivateError::Request {
            url: url.to_string(),
            error: error.to_string(),
        })??;
        let service_id = format!("{expected}{KNOT_SERVICE}");
        let names_host = doc.service.iter().any(|service| {
            (service.id == KNOT_SERVICE || service.id == service_id)
                && service.kind == "TangledKnot"
                && service
                    .endpoint
                    .as_str()
                    .is_some_and(|endpoint| Url::parse(endpoint).as_ref() == Ok(host.url()))
        });
        if doc.id.as_str() != expected || !names_host {
            return Err(bad_document());
        }
        Ok(Self {
            host: host.clone(),
            did: doc.id,
        })
    }

    pub(super) fn host(&self) -> &KnotHost {
        &self.host
    }

    pub(super) async fn vouch(self, http: &reqwest::Client) -> Result<VouchedKnot, PrivateError> {
        #[derive(Deserialize)]
        struct Described {
            did: Did,
        }
        let described: Described = get_json(http, &self.host, DESCRIBE_KNOT, &[], None).await?;
        if described.did != self.did {
            return Err(PrivateError::Request {
                url: self.host.url().to_string(),
                error: "knot description differs from its did document".to_owned(),
            });
        }
        Ok(VouchedKnot(self))
    }
}

pub(super) struct VouchedKnot(KnotAdvertisement);

impl VouchedKnot {
    pub(super) fn host(&self) -> &KnotHost {
        self.0.host()
    }

    pub(super) fn did(&self) -> &Did {
        &self.0.did
    }
}

async fn list_hosts(
    ops: &reqwest::Client,
    hydrant: &Url,
    policy: KnotPolicy,
    scheme: &str,
) -> Result<HashMap<KnotHost, bool>, PrivateError> {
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
    let mut hosts = HashMap::new();
    let mut cursor: Option<String> = None;
    for _ in 0..PAGE_LIMIT {
        let mut url = hydrant.clone();
        url.set_path("/xrpc/com.atproto.sync.listHosts");
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("limit", "1000");
            if let Some(cursor) = cursor.as_deref() {
                pairs.append_pair("cursor", cursor);
            }
        }
        let mut unlimited = usize::MAX;
        let page: Page = read_json(ops.get(url.clone()), url.as_str(), &mut unlimited).await?;
        hosts.extend(
            page.hosts
                .into_iter()
                .filter(|host| host.status.as_deref() != Some("banned"))
                .filter_map(|host| {
                    let knot = policy
                        .safe_knot_host(&format!("{scheme}://{}", host.hostname))
                        .ok()?;
                    let live = matches!(host.status.as_deref(), Some("active" | "throttled"));
                    Some((knot, live))
                }),
        );
        cursor = page.cursor;
        if cursor.is_none() {
            return Ok(hosts);
        }
    }
    Err(PrivateError::Truncated)
}

pub(super) async fn get_json<T: DeserializeOwned>(
    http: &reqwest::Client,
    host: &KnotHost,
    nsid: &str,
    query: &[(&str, &str)],
    token: Option<String>,
) -> Result<T, PrivateError> {
    let mut unlimited = usize::MAX;
    get_json_within(http, host, nsid, query, token, &mut unlimited).await
}

pub(super) async fn get_json_within<T: DeserializeOwned>(
    http: &reqwest::Client,
    host: &KnotHost,
    nsid: &str,
    query: &[(&str, &str)],
    token: Option<String>,
    budget: &mut usize,
) -> Result<T, PrivateError> {
    let mut url = host.url().clone();
    url.set_path(&format!("/xrpc/{nsid}"));
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    let mut request = http.get(url.clone());
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    read_json(request, url.as_str(), budget).await
}

async fn read_json<T: DeserializeOwned>(
    request: reqwest::RequestBuilder,
    url: &str,
    budget: &mut usize,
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
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(PrivateError::TooLarge(url.to_owned()));
        }
        *budget = budget
            .checked_sub(chunk.len())
            .ok_or_else(|| PrivateError::OverBudget(url.to_owned()))?;
        body.extend_from_slice(&chunk);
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
