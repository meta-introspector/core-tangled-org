use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bobbin_knot_proxy::KnotHost;
use bobbin_runtime::visibility::Visibility;
use bobbin_runtime::{Clock, OsEntropy};
use chrono::{DateTime, SecondsFormat};
use futures::future::{BoxFuture, Shared, WeakShared};
use futures::{FutureExt as _, StreamExt as _, TryStreamExt as _};
use jacquard_axum::service_auth::ServiceAuthConfig;
use jacquard_common::types::did::Did;
use jacquard_common::types::did_doc::DidDocument;
use knot_types::WriteNoticeScope;
use knotmirror_db::{NotifyRegistration, NotifySave};
use knotmirror_types::{
    CONFIRM_NOTIFY, KnotPolicy, NotifyClient, OpsEndpoint, PrivateNotice, ProxiedService,
    REGISTER_NOTIFY, ServiceSigner, now_us, random_notify_value,
};
use serde_json::{Value, json};
use service_jwt::Token;
use sha2::{Digest as _, Sha256};
use tangled_axum::atproto::{
    AuthError, ClaimsPolicy, ExtractAnyServiceAuth, ExtractServiceAuthDocument, Method, Verified,
    transient_identity_error,
};
use tracing::warn;

use crate::did_ext::DidDocumentExt as _;
use crate::error::XrpcError;
use crate::gate::{GATED, WRITES};
use crate::{AppState, Directory};

// no git here, only the reads an indexer makes
pub(crate) const READS: &[&str] = &[
    "com.atproto.repo.describeRepo",
    "com.atproto.repo.getRecord",
    "com.atproto.repo.listRecords",
    "com.atproto.sync.getBlocks",
    "com.atproto.sync.getLatestCommit",
    "com.atproto.sync.getRecord",
    "com.atproto.sync.getRepo",
    "org.tangled.space.listRepoOps",
    "org.tangled.space.listSpaces",
];

fn filtered_write(notice: &Value, scope: WriteNoticeScope) -> Bytes {
    let mut notice = notice.clone();
    if let Some(fields) = notice.as_object_mut() {
        fields.retain(|key, _| match key.as_str() {
            "space" | "spaces" | "rev" | "prevRev" | "ops" => true,
            "blocks" => scope.blocks(),
            _ => false,
        });
        match fields.get_mut("ops").and_then(Value::as_array_mut) {
            Some(ops) => {
                ops.retain(Value::is_object);
                for op in ops.iter_mut().filter_map(Value::as_object_mut) {
                    op.retain(|key, _| match key.as_str() {
                        "action" | "collection" | "rkey" | "cid" | "prev" => true,
                        "value" => scope.values(),
                        _ => false,
                    });
                }
            }
            None => {
                fields.remove("ops");
            }
        }
    }
    Bytes::from(notice.to_string())
}

type Kind = fn(Vec<Did>) -> PrivateNotice;

const NOTICES: &[(&str, Kind)] = &[
    (NOTIFY_WRITE, PrivateNotice::Changed),
    ("org.tangled.space.notifySpaceDeleted", PrivateNotice::Gone),
    ("org.tangled.knot.notifyLeaseLapsed", PrivateNotice::Gone),
    (NOTIFY_LEASE_GRANTED, PrivateNotice::Changed),
];

const LIST_PRIVATE_REPOS: &str = "org.tangled.temp.repo.listPrivateRepos";
const DESCRIBE_KNOT: &str = "org.tangled.knot.describeKnot";
const PROXY_HEADER: &str = "atproto-proxy";
const KNOT_ORIGIN_HEADER: &str = "x-tangled-knot-origin";
const NOTIFY_LEASE_GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";
const NOTIFY_WRITE: &str = "org.tangled.space.notifyWrite";
const KNOT_SERVICE: &str = "tangled_knot";
// both run in series inside the knot's 10s notice timeout
const DESCRIBE_TIMEOUT: Duration = Duration::from_secs(3);
const NOTICE_TIMEOUT: Duration = Duration::from_secs(5);
const KNOT_DID_CAPACITY: u64 = 4_096;
const KNOT_DID_TTL: Duration = Duration::from_secs(300);
const KNOT_DID_MAX_BYTES: usize = 64 * 1024;
const RESOLVE_CONCURRENCY: usize = 16;
// matches spaces.maxLength in notifyLeaseGranted/Lapsed and the knot's chunk size
const MAX_NOTICE_SPACES: usize = 1_000;
// room for a bare notice of 200 ops with no blocks
const MAX_NOTICE_BYTES: usize = 256 * 1024;
// describe (3s), resolving (1.5s) and the forward (5s) fit in the knot's 10s timeout, and a 503 makes it resend
const RESOLVE_BUDGET: Duration = Duration::from_millis(1_500);
// bobbin's space sync and deliberi, the services reading through here, both refuse bigger bodies
const MAX_READ_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone)]
struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

type Fetch = BoxFuture<'static, Result<Answer, XrpcError>>;

// callers never share a flight, even though the knot answers the mirror and not them
type FlightKey = (String, String, String);

// identical reads in flight share one call to the knot, which outlives any one waiter
#[derive(Default)]
struct Flights {
    started: AtomicU64,
    running: Mutex<HashMap<FlightKey, (u64, WeakShared<Fetch>)>>,
    #[cfg(test)]
    joined: AtomicU64,
    #[cfg(test)]
    joined_notify: tokio::sync::Notify,
}

impl Flights {
    fn join<F>(self: &Arc<Self>, key: FlightKey, fetch: impl FnOnce() -> F) -> Shared<Fetch>
    where
        F: Future<Output = Result<Answer, XrpcError>> + Send + 'static,
    {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(flight) = running.get(&key).and_then(|(_, flight)| flight.upgrade()) {
            #[cfg(test)]
            self.record_join();
            return flight;
        }
        let id = self.started.fetch_add(1, Ordering::Relaxed);
        let landing = Landing {
            flights: Arc::clone(self),
            key: key.clone(),
            id,
        };
        let fetch = fetch();
        let flight = async move {
            let _landing = landing;
            fetch.await
        }
        .boxed()
        .shared();
        if let Some(weak) = flight.downgrade() {
            running.insert(key, (id, weak));
        }
        #[cfg(test)]
        self.record_join();
        flight
    }

    #[cfg(test)]
    fn record_join(&self) {
        self.joined.fetch_add(1, Ordering::Relaxed);
        self.joined_notify.notify_waiters();
    }

    #[cfg(test)]
    async fn wait_for_joins(&self, count: u64) {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let joined = self.joined_notify.notified();
                if self.joined.load(Ordering::Relaxed) >= count {
                    return;
                }
                joined.await;
            }
        })
        .await
        .unwrap();
    }
}

// leaves the map before the answer is out, so a later read asks the knot again
struct Landing {
    flights: Arc<Flights>,
    key: FlightKey,
    id: u64,
}

impl Drop for Landing {
    fn drop(&mut self) {
        let mut running = self
            .flights
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if running.get(&self.key).is_some_and(|(id, _)| *id == self.id) {
            running.remove(&self.key);
        }
    }
}

async fn fetch(request: reqwest::RequestBuilder, knot: String) -> Result<Answer, XrpcError> {
    let upstream_error = |e: reqwest::Error| XrpcError::Upstream(format!("{knot}: {e}"));
    let mut upstream = request.send().await.map_err(upstream_error)?;
    let mut headers = HeaderMap::new();
    for name in [header::CONTENT_TYPE, header::RETRY_AFTER] {
        if let Some(value) = upstream.headers().get(&name) {
            headers.insert(name, value.clone());
        }
    }
    let mut body = Vec::new();
    while let Some(chunk) = upstream.chunk().await.map_err(upstream_error)? {
        if body.len() + chunk.len() > MAX_READ_BYTES {
            return Err(XrpcError::Upstream(format!(
                "{knot} answered with more than {MAX_READ_BYTES} bytes"
            )));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Answer {
        status: upstream.status(),
        headers,
        body: body.into(),
    })
}

pub struct Proxy {
    services: Vec<ProxiedService>,
    notice_readers: BTreeMap<String, WriteNoticeScope>,
    endpoint: Option<reqwest::Url>,
    auth: ServiceAuthConfig<Arc<Directory>>,
    signer: Arc<ServiceSigner>,
    knots: reqwest::Client,
    notify: Option<Arc<NotifyClient>>,
    knot_policy: KnotPolicy,
    clock: Arc<dyn Clock>,
    knot_dids: moka::future::Cache<String, String>,
    flights: Arc<Flights>,
}

impl Proxy {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        services: Vec<ProxiedService>,
        endpoint: Option<reqwest::Url>,
        auth: ServiceAuthConfig<Arc<Directory>>,
        signer: Arc<ServiceSigner>,
        knots: reqwest::Client,
        notify: Option<Arc<NotifyClient>>,
        knot_policy: KnotPolicy,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, String> {
        check_lxm(&services)?;
        let mut notice_readers = BTreeMap::new();
        // reversed so the first declaration for a did is the one kept
        for service in services.iter().rev() {
            let did = service.did.to_string();
            if service
                .lxm
                .iter()
                .any(|lxm| !WRITES.contains(&lxm.as_str()))
            {
                let scope = WriteNoticeScope::from_methods(|method| {
                    service.lxm.iter().any(|lxm| lxm.as_str() == method)
                });
                notice_readers.insert(did, scope);
            } else {
                notice_readers.remove(&did);
            }
        }
        Ok(Self {
            services,
            notice_readers,
            endpoint,
            auth,
            signer,
            knots,
            notify,
            knot_policy,
            clock,
            knot_dids: moka::future::Cache::builder()
                .max_capacity(KNOT_DID_CAPACITY)
                .time_to_live(KNOT_DID_TTL)
                .build(),
            flights: Arc::default(),
        })
    }

    pub(crate) fn indexer_service(&self) -> Option<Value> {
        self.endpoint.as_ref().map(|endpoint| {
            json!([{
                "id": "#tangled_indexer",
                "type": "TangledIndexer",
                "serviceEndpoint": endpoint.as_str(),
            }])
        })
    }

    pub(crate) fn allows(&self, did: &str, method: &str) -> bool {
        self.services.iter().any(|service| {
            service.did.as_str() == did && service.lxm.iter().any(|lxm| lxm.as_str() == method)
        })
    }

    fn now_secs(&self) -> u64 {
        self.clock.now_unix_micros().raw() / 1_000_000
    }

    pub(crate) async fn check_claims(
        &self,
        token: &Token,
        method: &str,
    ) -> Result<Verified<'_>, AuthError> {
        ClaimsPolicy::from(&self.auth)
            .check(token, Method::Is(method), self.clock.now_unix_micros())
            .await
    }

    async fn admit(&self, token: &Token, method: &str) -> Result<(), XrpcError> {
        let unauthorized = |error: AuthError| XrpcError::Unauthorized(error.to_string());
        self.check_claims(token, method)
            .await
            .map_err(unauthorized)?
            .record()
            .await
            .map_err(unauthorized)
    }

    async fn describe_knot_did(&self, knot: &KnotHost) -> Result<String, String> {
        let key = knot.url().as_str().to_owned();
        self.knot_dids
            .try_get_with(key, async {
                let mut url = knot.url().clone();
                url.set_path(&format!("/xrpc/{DESCRIBE_KNOT}"));
                let mut response = self
                    .knots
                    .get(url.clone())
                    .timeout(DESCRIBE_TIMEOUT)
                    .send()
                    .await
                    .map_err(|e| format!("{url}: {e}"))?;
                if !response.status().is_success() {
                    return Err(format!("{url} answered {}", response.status()));
                }
                let mut body = Vec::new();
                while let Some(chunk) = response.chunk().await.map_err(|e| format!("{url}: {e}"))? {
                    if body.len() + chunk.len() > KNOT_DID_MAX_BYTES {
                        return Err(format!("{url} response is too large"));
                    }
                    body.extend_from_slice(&chunk);
                }
                let described: Value =
                    serde_json::from_slice(&body).map_err(|e| format!("{url}: {e}"))?;
                described["did"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "describeKnot leaves out the knot's did".to_owned())
            })
            .await
            .map_err(|error| (*error).clone())
    }

    async fn knot_of(&self, did: &Did) -> Result<KnotHost, XrpcError> {
        let document = tangled_axum::atproto::resolve_did_doc(self.auth.resolver(), did)
            .await
            .map_err(|error| {
                let message = format!("could not resolve {did}: {error}");
                if transient_identity_error(&error) {
                    XrpcError::Unavailable(message)
                } else {
                    XrpcError::InvalidRequest(message)
                }
            })?;
        self.knot_host(did, &document)
    }

    fn knot_host(&self, did: &Did, document: &DidDocument) -> Result<KnotHost, XrpcError> {
        let endpoint = document
            .knot_endpoint()
            .ok_or_else(|| XrpcError::InvalidRequest(format!("{did} declares no knot service")))?;
        self.knot_policy
            .safe_knot_host(endpoint.as_str())
            .map_err(|reason| XrpcError::InvalidRequest(format!("{did}'s knot service {reason}")))
    }

    async fn hosted_on(&self, knot: &KnotHost, spaces: Vec<Did>) -> Result<Vec<Did>, XrpcError> {
        futures::stream::iter(spaces)
            .map(|space| async move {
                match self.knot_of(&space).await {
                    Ok(host) if &host == knot => Some(Ok(space)),
                    Err(error @ XrpcError::Unavailable(_)) => Some(Err(error)),
                    _ => None,
                }
            })
            .buffered(RESOLVE_CONCURRENCY)
            .filter_map(std::future::ready)
            .try_collect()
            .await
    }

    async fn post_to(
        &self,
        did: &str,
        endpoint: &OpsEndpoint,
        method: &str,
        body: Bytes,
        origin: Option<&str>,
    ) -> Result<reqwest::Response, String> {
        self.knot_policy.safe_knot_host(endpoint.as_str())?;
        let url = endpoint.xrpc(method);
        let mut request = self.knots.post(&url);
        if let Some(origin) = origin {
            request = request.header(KNOT_ORIGIN_HEADER, origin);
        }
        let response = request
            .bearer_auth(self.signer.token(did, method, self.now_secs()))
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .timeout(NOTICE_TIMEOUT)
            .send()
            .await
            .map_err(|e| format!("{url}: {e}"))?;
        match response.status() {
            status if status.is_success() => Ok(response),
            status => Err(format!("{url} answered {status}")),
        }
    }

    async fn confirm_endpoint(&self, did: &str, endpoint: &OpsEndpoint, token: &str) -> bool {
        let challenge = random_notify_value(&OsEntropy);
        let body = Bytes::from(json!({ "token": token, "challenge": challenge }).to_string());
        let Ok(mut response) = self
            .post_to(did, endpoint, CONFIRM_NOTIFY, body, None)
            .await
        else {
            return false;
        };
        let mut body = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if body.len() + chunk.len() <= 1024 => {
                    body.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                _ => return false,
            }
        }
        serde_json::from_slice::<Value>(&body).is_ok_and(|body| body["challenge"] == challenge)
    }

    async fn tell(
        &self,
        db: &knotmirror_db::Db,
        registration: NotifyRegistration,
        method: &str,
        body: Bytes,
        origin: Option<&str>,
    ) -> Result<(), String> {
        let result = match OpsEndpoint::parse(&registration.endpoint) {
            Ok(endpoint) => self
                .post_to(&registration.did, &endpoint, method, body, origin)
                .await
                .map(|_| ()),
            Err(error) => Err(error),
        };
        let Err(error) = result else {
            return db
                .record_notify_success(registration.id)
                .await
                .map_err(|error| error.to_string());
        };
        if db
            .record_notify_failure(registration.id, now_us(self.clock.as_ref()))
            .await
            .map_err(|error| error.to_string())?
        {
            Err(error)
        } else {
            Ok(())
        }
    }
}

// a typo should stop the mirror at boot, not turn up as a 401 later
fn check_lxm(services: &[ProxiedService]) -> Result<(), String> {
    for service in services {
        if let Some(lxm) = service.lxm.iter().find(|lxm| {
            !READS.contains(&lxm.as_str())
                && !GATED.contains(&lxm.as_str())
                && lxm.as_str() != LIST_PRIVATE_REPOS
        }) {
            return Err(format!(
                "{} lists {lxm}, which the mirror doesn't proxy",
                service.did
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn nsids() -> impl Iterator<Item = &'static str> {
    READS
        .iter()
        .copied()
        .chain([LIST_PRIVATE_REPOS, REGISTER_NOTIFY, CONFIRM_NOTIFY])
        .chain(NOTICES.iter().map(|(method, _)| *method))
}

pub(crate) fn routes(router: Router<AppState>) -> Router<AppState> {
    let router = READS.iter().fold(router, |router, &method| {
        router.route(
            &format!("/xrpc/{method}"),
            get(
                move |State(state): State<AppState>,
                      auth: ExtractAnyServiceAuth,
                      headers: HeaderMap,
                      uri: Uri| read(state, method, auth, headers, uri),
            ),
        )
    });
    let router = router.route(
        &format!("/xrpc/{LIST_PRIVATE_REPOS}"),
        get(list_private_repos),
    );
    let body_limit = DefaultBodyLimit::max(4 * 1024);
    let router = router
        .route(
            &format!("/xrpc/{REGISTER_NOTIFY}"),
            post(register_notify).layer(body_limit),
        )
        .route(
            &format!("/xrpc/{CONFIRM_NOTIFY}"),
            post(confirm_notify).layer(body_limit),
        );
    NOTICES.iter().fold(router, |router, &(method, kind)| {
        router.route(
            &format!("/xrpc/{method}"),
            post(
                move |State(state): State<AppState>,
                      auth: ExtractServiceAuthDocument,
                      body: Bytes| { notice(state, method, kind, auth, body) },
            )
            .layer(DefaultBodyLimit::max(MAX_NOTICE_BYTES)),
        )
    })
}

fn proxy(state: &AppState) -> Result<&Proxy, XrpcError> {
    state
        .proxy
        .as_deref()
        .ok_or_else(|| XrpcError::NotFound("the mirror doesn't proxy private repos".to_owned()))
}

async fn read(
    state: AppState,
    method: &'static str,
    ExtractAnyServiceAuth(token): ExtractAnyServiceAuth,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, XrpcError> {
    let proxy = proxy(&state)?;
    proxy.admit(&token, method).await?;
    let claims = token.unverified();
    let service = proxy
        .services
        .iter()
        .find(|service| service.did.as_str() == claims.iss.as_str())
        .ok_or_else(|| {
            XrpcError::Unauthorized(format!(
                "{} doesn't read private repos through the mirror",
                claims.iss
            ))
        })?;
    if !service.lxm.iter().any(|lxm| lxm.as_str() == method) {
        return Err(XrpcError::Unauthorized(format!(
            "{} can't call {method} through the mirror",
            claims.iss
        )));
    }
    let target = headers
        .get(PROXY_HEADER)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| {
            XrpcError::InvalidRequest(format!("no {PROXY_HEADER} header names a knot"))
        })?;
    let knot_did = match target.split_once('#') {
        Some((did, KNOT_SERVICE)) => Did::new_owned(did)
            .map_err(|e| XrpcError::InvalidRequest(format!("{PROXY_HEADER}: {e}")))?,
        _ => {
            return Err(XrpcError::InvalidRequest(format!(
                "{PROXY_HEADER} has to name a did and its #{KNOT_SERVICE} service"
            )));
        }
    };
    let knot = proxy.knot_of(&knot_did).await?;

    let mut url = knot.url().clone();
    url.set_path(&format!("/xrpc/{method}"));
    url.set_query(uri.query());
    let subject = match method {
        "org.tangled.space.listRepoOps" => "space",
        method if method.starts_with("com.atproto.sync.") => "did",
        _ => "repo",
    };
    if method == "org.tangled.space.listSpaces"
        || url
            .query_pairs()
            .filter(|(key, _)| key == subject)
            .filter_map(|(_, value)| Did::new_owned(value.as_ref()).ok())
            .any(|repo| state.private.leased(&repo, state.clock.as_ref()))
    {
        Visibility::Private.resolve();
    }
    let key = (
        claims.iss.as_str().to_owned(),
        knot_did.to_string(),
        url.to_string(),
    );
    let answer = proxy
        .flights
        .join(key, || {
            let token = proxy
                .signer
                .token(knot_did.as_str(), method, proxy.now_secs());
            let request = proxy.knots.get(url).bearer_auth(token);
            let hints = state.host_hints.clone();
            async move {
                let answer = fetch(request, knot_did.to_string()).await?;
                if answer.status.is_success() {
                    hints.note(knot);
                }
                Ok(answer)
            }
        })
        .await?;

    let mut response = Response::builder()
        .status(answer.status)
        .header(header::CACHE_CONTROL, "no-store");
    for (name, value) in &answer.headers {
        response = response.header(name, value);
    }
    response
        .body(Body::from(answer.body))
        .map_err(|e| XrpcError::Internal(e.to_string()))
}

// services hold their private repos in memory only, which is why they call this after a restart
async fn list_private_repos(
    State(state): State<AppState>,
    ExtractAnyServiceAuth(token): ExtractAnyServiceAuth,
    Query(params): Query<Vec<(String, String)>>,
) -> Result<Response, XrpcError> {
    let proxy = proxy(&state)?;
    proxy.admit(&token, LIST_PRIVATE_REPOS).await?;
    let claims = token.unverified();
    if !proxy.allows(claims.iss.as_str(), LIST_PRIVATE_REPOS) {
        return Err(XrpcError::Unauthorized(format!(
            "{} can't list the mirror's private repos",
            claims.iss
        )));
    }
    let param = |name: &str| {
        params
            .iter()
            .find_map(|(key, value)| (key == name).then_some(value.as_str()))
    };
    let limit = match param("limit") {
        Some(raw) => raw
            .parse::<i64>()
            .map_err(|_| XrpcError::InvalidRequest("limit isn't a number".to_owned()))?,
        None => 500,
    }
    .clamp(1, 1000);
    let now = DateTime::from_timestamp_micros(now_us(state.clock.as_ref()))
        .ok_or_else(|| XrpcError::Internal("invalid clock time".into()))?;
    Visibility::Private.resolve();
    let rows = state
        .db
        .leased_private_repos_after(param("cursor"), limit, now)
        .await
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    let spaces: Vec<Value> = rows
        .iter()
        .map(|row| {
            let mut space = json!({ "uri": row.did.as_str() });
            if let Some(expiry) = row.lease_expires_at {
                space["expiresAt"] = json!(expiry.to_rfc3339_opts(SecondsFormat::Secs, true));
            }
            space
        })
        .collect();
    let mut body = json!({ "spaces": spaces });
    if let Some(last) = rows.last().filter(|_| rows.len() as i64 == limit) {
        body["cursor"] = json!(last.did.as_str());
    }
    Response::builder()
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body.to_string()))
        .map_err(|e| XrpcError::Internal(e.to_string()))
}

fn registration_body(body: &Bytes) -> Result<Value, XrpcError> {
    serde_json::from_slice(body)
        .map_err(|_| XrpcError::InvalidRequest("registration body isn't json".to_owned()))
}

fn registration_secret<'a>(body: &'a Value, key: &str) -> Result<(&'a str, Vec<u8>), XrpcError> {
    body[key]
        .as_str()
        .filter(|field| !field.is_empty() && field.len() <= 128)
        .and_then(|field| {
            URL_SAFE_NO_PAD
                .decode(field)
                .ok()
                .map(|bytes| (field, bytes))
        })
        .ok_or_else(|| XrpcError::InvalidRequest(format!("{key} must be unpadded base64url")))
}

async fn register_notify(
    State(state): State<AppState>,
    ExtractAnyServiceAuth(auth): ExtractAnyServiceAuth,
    body: Bytes,
) -> Result<Json<Value>, XrpcError> {
    let proxy = proxy(&state)?;
    proxy.admit(&auth, REGISTER_NOTIFY).await?;
    let claims = auth.unverified();
    let did = claims.iss.as_str();
    if !proxy.notice_readers.contains_key(did) {
        return Err(XrpcError::Unauthorized(format!(
            "{did} doesn't read private repos through the mirror"
        )));
    }
    let body = registration_body(&body)?;
    let endpoint = body["endpoint"]
        .as_str()
        .filter(|endpoint| endpoint.len() <= 2048)
        .ok_or_else(|| XrpcError::InvalidRequest("registration needs an endpoint".to_owned()))?;
    let endpoint = OpsEndpoint::parse(endpoint).map_err(XrpcError::InvalidRequest)?;
    proxy
        .knot_policy
        .safe_knot_host(endpoint.as_str())
        .map_err(|reason| XrpcError::InvalidRequest(format!("endpoint {reason}")))?;
    let (token, bytes) = registration_secret(&body, "token")?;
    let token_hash = Sha256::digest(bytes);
    let previous = state
        .db
        .notify_registration_version(did, endpoint.as_str(), &token_hash)
        .await
        .map_err(|error| XrpcError::Internal(error.to_string()))?;
    if previous.is_some_and(|(_, same_token)| same_token) {
        return Ok(Json(json!({ "created": false })));
    }
    if !proxy.confirm_endpoint(did, &endpoint, token).await {
        return Err(XrpcError::InvalidRequest(
            "endpoint did not confirm registration".to_owned(),
        ));
    }
    let saved = state
        .db
        .save_notify_registration(
            did,
            endpoint.as_str(),
            &token_hash,
            previous.map(|(id, _)| id),
        )
        .await
        .map_err(|error| XrpcError::Internal(error.to_string()))?;
    match saved {
        NotifySave::Created => Ok(Json(json!({ "created": true }))),
        NotifySave::Unchanged => Ok(Json(json!({ "created": false }))),
        NotifySave::Full => Err(XrpcError::InvalidRequest(
            "too many notify registrations".to_owned(),
        )),
        NotifySave::Superseded => Err(XrpcError::Unavailable(
            "registration changed during confirmation".to_owned(),
        )),
    }
}

async fn confirm_notify(
    State(state): State<AppState>,
    ExtractAnyServiceAuth(auth): ExtractAnyServiceAuth,
    body: Bytes,
) -> Result<Json<Value>, XrpcError> {
    let proxy = proxy(&state)?;
    proxy.admit(&auth, CONFIRM_NOTIFY).await?;
    let body = registration_body(&body)?;
    let (_, token) = registration_secret(&body, "token")?;
    let (challenge, _) = registration_secret(&body, "challenge")?;
    let claims = auth.unverified();
    if !proxy
        .notify
        .as_ref()
        .is_some_and(|notify| notify.confirms(claims.iss.as_str(), &token))
    {
        return Err(XrpcError::Unauthorized(
            "token was not issued to this caller".to_owned(),
        ));
    }
    Ok(Json(json!({ "challenge": challenge })))
}

async fn notice(
    state: AppState,
    method: &'static str,
    kind: Kind,
    ExtractServiceAuthDocument(token, document): ExtractServiceAuthDocument,
    body: Bytes,
) -> Result<Json<Value>, XrpcError> {
    let proxy = proxy(&state)?;
    proxy.admit(&token, method).await?;
    let claims = token.unverified();
    let iss = Did::new_owned(&claims.iss)
        .map_err(|e| XrpcError::Unauthorized(format!("{} isn't a did: {e}", claims.iss)))?;
    let knot = proxy.knot_host(&iss, &document)?;
    if proxy.describe_knot_did(&knot).await.as_deref() != Ok(iss.as_str()) {
        return Err(XrpcError::Unauthorized(format!(
            "{} hosts none of the repos the notice names",
            claims.iss
        )));
    }

    let mut notice: Value = serde_json::from_slice(&body)
        .map_err(|e| XrpcError::InvalidRequest(format!("the notice isn't json: {e}")))?;
    if !notice["space"].is_null() && !notice["spaces"].is_null() {
        return Err(XrpcError::InvalidRequest(
            "a notice cannot carry both space and spaces".to_owned(),
        ));
    }
    let raw: Vec<&Value> = match (&notice["space"], &notice["spaces"]) {
        (space @ Value::String(_), _) => vec![space],
        (_, Value::Array(spaces)) => spaces.iter().collect(),
        _ => Vec::new(),
    };
    if raw.len() > MAX_NOTICE_SPACES {
        return Err(XrpcError::InvalidRequest(format!(
            "a notice names at most {MAX_NOTICE_SPACES} spaces"
        )));
    }
    let count = raw.len();
    let named: Vec<Did> = raw
        .into_iter()
        .filter_map(|space| Did::new_owned(space.as_str()?).ok())
        .collect();

    // drops fall back to our db because a deleted repo's did doc can already be gone
    let mut hosted = tokio::time::timeout(RESOLVE_BUDGET, proxy.hosted_on(&knot, named.clone()))
        .await
        .map_err(|_| {
            XrpcError::Unavailable("resolving the notice's repos took too long".to_owned())
        })??;
    if matches!(kind(Vec::new()), PrivateNotice::Gone(_)) {
        let unhosted: Vec<Did> = named
            .into_iter()
            .filter(|space| !hosted.contains(space))
            .collect();
        for space in unhosted {
            let held = state
                .db
                .has_private_repo_from(&space, knot.url().as_str())
                .await;
            if held.unwrap_or(false) {
                hosted.push(space);
            }
        }
    }
    if hosted.is_empty() {
        return Err(XrpcError::Unauthorized(format!(
            "{} hosts none of the repos the notice names",
            claims.iss
        )));
    }
    Visibility::Private.resolve();
    let body = if hosted.len() == count {
        body
    } else {
        warn!(
            knot = %claims.iss,
            method,
            dropped = count - hosted.len(),
            "a notice named repos its knot doesn't host"
        );
        notice["spaces"] = json!(hosted.iter().map(Did::as_str).collect::<Vec<_>>());
        Bytes::from(notice.to_string())
    };

    let grant = (method == NOTIFY_LEASE_GRANTED).then(|| {
        let spaces: Vec<_> = hosted.iter().map(Did::as_str).collect();
        let hosted: HashSet<_> = spaces.iter().copied().collect();
        let leases: Vec<_> = notice["leases"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|lease| {
                let space = lease["space"].as_str()?;
                let expires_at = lease["expiresAt"].as_str()?;
                hosted
                    .contains(space)
                    .then(|| json!({ "space": space, "expiresAt": expires_at }))
            })
            .collect();
        let mut grant = json!({ "spaces": spaces });
        if !leases.is_empty() {
            grant["leases"] = json!(leases);
        }
        Bytes::from(grant.to_string())
    });
    state.host_hints.note(knot.clone());
    if let Some(private) = &state.private_notices {
        private
            .try_send(kind(hosted))
            .map_err(|_| XrpcError::Upstream("the mirror is behind on notices".to_owned()))?;
    }

    let services: Vec<_> = proxy.notice_readers.keys().map(String::as_str).collect();
    let registrations = state
        .db
        .notify_registrations(&services)
        .await
        .map_err(|error| XrpcError::Upstream(error.to_string()))?;
    let origin = (method == NOTIFY_WRITE || grant.is_some()).then(|| knot.url().as_str());
    let body = if let Some(grant) = grant {
        grant
    } else if method == NOTIFY_WRITE {
        body
    } else {
        let field = if notice["space"].is_string() {
            "space"
        } else {
            "spaces"
        };
        Bytes::from(json!({ (field): notice[field] }).to_string())
    };
    let filtered = <[OnceLock<Bytes>; 3]>::default();
    let failed: Vec<_> =
        futures::future::join_all(registrations.into_iter().filter_map(|registration| {
            let &scope = proxy.notice_readers.get(&registration.did)?;
            let body = if method != NOTIFY_WRITE || scope == WriteNoticeScope::Full {
                body.clone()
            } else {
                filtered[scope as usize]
                    .get_or_init(|| filtered_write(&notice, scope))
                    .clone()
            };
            Some(proxy.tell(&state.db, registration, method, body, origin))
        }))
        .await
        .into_iter()
        .filter_map(Result::err)
        .collect();
    if !failed.is_empty() {
        // a 502 makes the knot resend lease notices on its next sweep
        return Err(XrpcError::Upstream(failed.join(", ")));
    }
    Ok(Json(json!({})))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use axum::Router;
    use axum::extract::{Path, State};
    use axum::http::{HeaderMap, StatusCode, Uri};
    use axum::routing::get;
    use bobbin_runtime::{Clock, OsEntropy, ReqwestHttp, SleepFuture, SystemClock, UnixMicros};
    use jacquard_axum::service_auth::ServiceAuthConfig;
    use jacquard_common::deps::fluent_uri::Uri as BaseUri;
    use jacquard_common::service_auth::{PublicKey, parse_jwt, verify_signature};
    use jacquard_common::types::did::Did;
    use jacquard_common::types::nsid::Nsid;
    use jacquard_identity::JacquardResolver;
    use jacquard_identity::resolver::PlcSource;
    use knotmirror_db::test_support::test_db;
    use knotmirror_types::{
        KnotHost, KnotPolicy, NotifyClient, OpsEndpoint, PrivateNotice, ProxiedService,
    };
    use serde_json::{Value, json};
    use sha2::Digest as _;

    use super::{CONFIRM_NOTIFY as CONFIRM, Flights, REGISTER_NOTIFY as REGISTER};
    use crate::{AppState, ServiceSigner};

    const GET_RECORD: &str = "com.atproto.repo.getRecord";
    const GET_REPO: &str = "com.atproto.sync.getRepo";
    const LIST_REPO_OPS: &str = "org.tangled.space.listRepoOps";
    const BURST: usize = 8;
    const GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";
    const BOBBIN_TOKEN: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    const PRIVATE_QUEUE: usize = 4;

    fn plc(name: &str) -> String {
        format!("did:plc:{name:x<24}")
    }

    fn now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    pub(crate) struct TestClock {
        unix_micros: AtomicU64,
        instant_offset_secs: AtomicU64,
    }

    impl TestClock {
        pub(crate) fn new() -> Self {
            Self {
                unix_micros: AtomicU64::new(SystemClock::new().now_unix_micros().raw()),
                instant_offset_secs: AtomicU64::new(0),
            }
        }

        pub(crate) fn advance(&self, seconds: u64) {
            self.unix_micros
                .fetch_add(seconds * 1_000_000, Ordering::Relaxed);
        }

        pub(crate) fn advance_monotonic(&self, seconds: u64) {
            self.instant_offset_secs
                .fetch_add(seconds, Ordering::Relaxed);
        }
    }

    impl Clock for TestClock {
        fn now_unix_micros(&self) -> UnixMicros {
            UnixMicros::new(self.unix_micros.load(Ordering::Relaxed))
        }

        fn now_instant(&self) -> tokio::time::Instant {
            tokio::time::Instant::now()
                + Duration::from_secs(self.instant_offset_secs.load(Ordering::Relaxed))
        }

        fn sleep(&self, duration: Duration) -> SleepFuture {
            Box::pin(tokio::time::sleep(duration))
        }

        fn sleep_until(&self, deadline: tokio::time::Instant) -> SleepFuture {
            self.sleep(deadline.saturating_duration_since(self.now_instant()))
        }
    }

    struct Actor {
        did: String,
        signer: ServiceSigner,
    }

    impl Actor {
        fn new(name: &str, seed: u8) -> Self {
            let did = plc(name);
            let mut key = vec![0x81, 0x26];
            key.extend_from_slice(&[seed; 32]);
            let encoded = format!("z{}", bs58::encode(key).into_string());
            let signer =
                ServiceSigner::new(Did::new_owned(did.as_str()).unwrap(), &encoded, &OsEntropy)
                    .unwrap();
            Self { did, signer }
        }

        fn token(&self, audience: &str, lxm: &str) -> String {
            self.signer.token(audience, lxm, now())
        }

        fn signed(&self, token: &str) -> (String, String, String) {
            let document = self.signer.did_document();
            let multikey = document["verificationMethod"][0]["publicKeyMultibase"]
                .as_str()
                .unwrap();
            let bytes = bs58::decode(multikey.strip_prefix('z').unwrap())
                .into_vec()
                .unwrap();
            let key =
                PublicKey::from_k256_bytes(bytes.strip_prefix(&[0xe7, 0x01]).unwrap()).unwrap();
            let jwt = parse_jwt(token).unwrap();
            verify_signature(&jwt, &key).unwrap();
            let claims = jwt.claims();
            (
                claims.iss.as_str().to_owned(),
                claims.aud.as_str().to_owned(),
                claims.lxm.as_ref().unwrap().as_str().to_owned(),
            )
        }
    }

    #[derive(Clone, Default)]
    struct Heard(
        Arc<Mutex<Vec<(String, String, Value)>>>,
        Arc<Mutex<Vec<String>>>,
        Arc<tokio::sync::RwLock<()>>,
    );

    impl Heard {
        fn take(&self) -> Vec<(String, String, Value)> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }

        fn count(&self) -> usize {
            self.0.lock().unwrap().len()
        }
    }

    async fn listen(
        State((heard, status)): State<(Heard, StatusCode)>,
        uri: Uri,
        headers: HeaderMap,
        body: String,
    ) -> (StatusCode, HeaderMap, axum::Json<Value>) {
        let token = headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .unwrap_or_default()
            .to_owned();
        for origin in headers.get_all("x-tangled-knot-origin") {
            heard
                .1
                .lock()
                .unwrap()
                .push(origin.to_str().unwrap().to_owned());
        }
        let body = serde_json::from_str(&body).unwrap_or(Value::Null);
        let call = {
            let mut calls = heard.0.lock().unwrap();
            calls.push((uri.to_string(), token, body));
            calls.len()
        };
        let _open = heard.2.read().await;
        let mut answer = HeaderMap::new();
        if status == StatusCode::TOO_MANY_REQUESTS {
            answer.insert("retry-after", "7".parse().unwrap());
        }
        (
            status,
            answer,
            axum::Json(json!({ "value": { "text": "from the knot" }, "call": call })),
        )
    }

    async fn serve(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        url
    }

    async fn fake(status: StatusCode) -> String {
        let heard = Heard::default();
        serve(Router::new().fallback(listen).with_state((heard, status))).await
    }

    async fn fake_bobbin(status: StatusCode, confirm: bool) -> (String, Heard) {
        let heard = Heard::default();
        let url = serve(
            Router::new()
                .route(
                    &format!("/xrpc/{CONFIRM}"),
                    axum::routing::post(move |axum::Json(body): axum::Json<Value>| async move {
                        let challenge = if confirm && body["token"] == BOBBIN_TOKEN {
                            body["challenge"].clone()
                        } else {
                            json!(BOBBIN_TOKEN)
                        };
                        axum::Json(json!({"challenge": challenge}))
                    }),
                )
                .fallback(listen)
                .with_state((heard.clone(), status)),
        )
        .await;
        (url, heard)
    }

    async fn fake_knot(status: StatusCode, did: &str) -> (String, Heard) {
        let heard = Heard::default();
        let did = did.to_owned();
        let url = serve(
            Router::new()
                .route(
                    "/xrpc/org.tangled.knot.describeKnot",
                    get(move || {
                        let did = did.clone();
                        async move { axum::Json(json!({ "did": did })) }
                    }),
                )
                .fallback(listen)
                .with_state((heard.clone(), status)),
        )
        .await;
        (url, heard)
    }

    fn knot_service(endpoint: &str) -> Value {
        json!([{ "id": "#tangled_knot", "type": "TangledKnot", "serviceEndpoint": endpoint }])
    }

    struct World {
        url: String,
        slow: Arc<Mutex<HashSet<String>>>,
        limited: Arc<Mutex<HashMap<String, usize>>>,
        clock: Arc<TestClock>,
        mirror: Actor,
        bobbin: Actor,
        knot: Actor,
        down_knot: Actor,
        knot_heard: Heard,
        lookups: Arc<Mutex<HashMap<String, usize>>>,
        bobbin_heard: Heard,
        notify: Arc<NotifyClient>,
        private: Mutex<tokio::sync::mpsc::Receiver<PrivateNotice>>,
        docs: Arc<Mutex<HashMap<String, Value>>>,
        hosted: String,
        elsewhere: String,
        knot_url: String,
        host_hints: Arc<knotmirror_types::HostHints>,
        flights: Arc<Flights>,
        _repos: tempfile::TempDir,
    }

    async fn world() -> World {
        world_on(None, true).await
    }

    async fn notify_world(down: bool) -> Option<World> {
        let db = test_db().await?;
        let mut world = world_on(Some(db), true).await;
        let (endpoint, heard) = fake_bobbin(StatusCode::OK, true).await;
        assert_eq!(
            world.register(&endpoint).await,
            (StatusCode::OK, json!({"created": true}))
        );
        world.bobbin_heard = heard;
        if down {
            let (endpoint, _) = fake_bobbin(StatusCode::SERVICE_UNAVAILABLE, true).await;
            assert_eq!(
                world.register(&endpoint).await,
                (StatusCode::OK, json!({"created": true}))
            );
        }
        Some(world)
    }

    async fn world_on(db: Option<knotmirror_db::Db>, private_sync: bool) -> World {
        world_on_with_lxm(db, private_sync, &[]).await
    }

    async fn world_on_with_lxm(
        db: Option<knotmirror_db::Db>,
        private_sync: bool,
        listed_lxm: &[&str],
    ) -> World {
        let docs: Arc<Mutex<HashMap<String, Value>>> = Arc::default();
        let slow: Arc<Mutex<HashSet<String>>> = Arc::default();
        let limited: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
        let lookups: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
        type Plc = (
            Arc<Mutex<HashMap<String, Value>>>,
            Arc<Mutex<HashSet<String>>>,
            Arc<Mutex<HashMap<String, usize>>>,
            Arc<Mutex<HashMap<String, usize>>>,
        );
        let plc_url = serve(
            Router::new()
                .route(
                    "/{did}",
                    get(
                        |State((docs, slow, limited, lookups)): State<Plc>,
                         Path(did): Path<String>| async move {
                            *lookups.lock().unwrap().entry(did.clone()).or_default() += 1;
                            if let Some(left) = limited.lock().unwrap().get_mut(&did) {
                                if *left == 0 {
                                    return Err(StatusCode::TOO_MANY_REQUESTS);
                                }
                                *left -= 1;
                            }
                            if slow.lock().unwrap().contains(&did) {
                                tokio::time::sleep(Duration::from_secs(3)).await;
                            }
                            docs.lock()
                                .unwrap()
                                .get(&did)
                                .cloned()
                                .map(axum::Json)
                                .ok_or(StatusCode::NOT_FOUND)
                        },
                    ),
                )
                .with_state((docs.clone(), slow.clone(), limited.clone(), lookups.clone())),
        )
        .await;
        let (mirror, bobbin, knot) = (
            Actor::new("mirror", 1),
            Actor::new("bobbin", 2),
            Actor::new("knot", 3),
        );
        let (stranger, other_knot, listed) = (
            Actor::new("stranger", 4),
            Actor::new("otherknot", 5),
            Actor::new("listed", 6),
        );
        let down_knot = Actor::new("downknot", 7);

        let (knot_url, knot_heard) = fake_knot(StatusCode::OK, &knot.did).await;
        let (other_knot_url, _) = fake_knot(StatusCode::OK, &other_knot.did).await;
        let down_url = fake(StatusCode::SERVICE_UNAVAILABLE).await;
        let (hosted, elsewhere) = (plc("hosted"), plc("elsewhere"));
        {
            let mut docs = docs.lock().unwrap();
            for actor in [&mirror, &bobbin, &stranger, &listed] {
                docs.insert(actor.did.clone(), actor.signer.did_document());
            }
            for (actor, url) in [
                (&knot, &knot_url),
                (&other_knot, &other_knot_url),
                (&down_knot, &down_url),
            ] {
                let mut document = actor.signer.did_document();
                document["service"] = knot_service(url);
                docs.insert(actor.did.clone(), document);
            }
            for (repo, url) in [(&hosted, &knot_url), (&elsewhere, &other_knot_url)] {
                docs.insert(
                    repo.clone(),
                    json!({
                        "@context": ["https://www.w3.org/ns/did/v1"],
                        "id": repo,
                        "service": knot_service(&format!("{url}/repo/x")),
                    }),
                );
            }
        }

        let http = reqwest::Client::new();
        let directory = Arc::new(
            JacquardResolver::new(ReqwestHttp::new(http.clone()), Default::default())
                .with_plc_source(PlcSource::PlcDirectory {
                    base: BaseUri::parse(format!("{plc_url}/").as_str())
                        .unwrap()
                        .to_owned(),
                }),
        );
        let services = vec![
            ProxiedService {
                did: Did::new_owned(bobbin.did.as_str()).unwrap(),
                lxm: super::READS
                    .iter()
                    .chain([&super::LIST_PRIVATE_REPOS])
                    .map(|lxm| Nsid::new_owned(lxm).unwrap())
                    .collect(),
            },
            ProxiedService {
                did: Did::new_owned(listed.did.as_str()).unwrap(),
                lxm: listed_lxm
                    .iter()
                    .map(|lxm| Nsid::new_owned(lxm).unwrap())
                    .collect(),
            },
        ];
        let repos = tempfile::tempdir().unwrap();
        let (private_notices, private) = tokio::sync::mpsc::channel(PRIVATE_QUEUE);
        let db = db.unwrap_or_else(|| {
            let pool = sqlx::postgres::PgPoolOptions::new()
                .connect_lazy("postgres://localhost/unused")
                .unwrap();
            knotmirror_db::Db::from_pool(pool)
        });
        let endpoint = "https://mirror.example";
        let notify = Arc::new(NotifyClient::new(
            OpsEndpoint::parse(endpoint).unwrap(),
            &mirror.signer,
        ));
        let clock = Arc::new(TestClock::new());
        let state = AppState::new(
            db,
            Arc::new(repos.path().to_owned()),
            http.clone(),
            ServiceAuthConfig::new(Did::new_owned(mirror.did.as_str()).unwrap(), directory),
            KnotPolicy {
                allow_private: true,
                require_https: false,
            },
            clock.clone(),
            None,
            1 << 20,
            1 << 20,
        )
        .with_signer(Arc::new(Actor::new("mirror", 1).signer), None)
        .with_proxy(
            services,
            Some(reqwest::Url::parse(endpoint).unwrap()),
            Some(notify.clone()),
        )
        .unwrap();
        let state = if private_sync {
            state.with_private_notices(private_notices)
        } else {
            state
        };
        let flights = state.proxy.as_ref().unwrap().flights.clone();
        World {
            host_hints: state.host_hints.clone(),
            flights,
            url: serve(crate::router(state)).await,
            slow,
            limited,
            clock,
            mirror,
            bobbin,
            knot,
            down_knot,
            knot_heard,
            lookups,
            bobbin_heard: Heard::default(),
            notify,
            private: Mutex::new(private),
            docs,
            hosted,
            elsewhere,
            knot_url: format!("{knot_url}/"),
            _repos: repos,
        }
    }

    impl World {
        fn proxy_to_knot(&self) -> String {
            format!("{}#tangled_knot", self.knot.did)
        }

        async fn read(&self, token: &str, proxy: Option<&str>) -> (StatusCode, Value) {
            let response = self.read_response(token, proxy).await;
            let status = response.status();
            (status, response.json().await.unwrap_or(Value::Null))
        }

        async fn read_response(&self, token: &str, proxy: Option<&str>) -> reqwest::Response {
            self.read_rkey(token, proxy, "self").await
        }

        async fn read_rkey(
            &self,
            token: &str,
            proxy: Option<&str>,
            rkey: &str,
        ) -> reqwest::Response {
            self.read_query(
                token,
                proxy,
                GET_RECORD,
                &[
                    ("repo", self.hosted.as_str()),
                    ("collection", "a.b.c"),
                    ("rkey", rkey),
                ],
            )
            .await
        }

        async fn read_query(
            &self,
            token: &str,
            proxy: Option<&str>,
            method: &str,
            query: &[(&str, &str)],
        ) -> reqwest::Response {
            let url =
                reqwest::Url::parse_with_params(&format!("{}/xrpc/{method}", self.url), query)
                    .unwrap();
            let mut request = reqwest::Client::new().get(url).bearer_auth(token);
            if let Some(proxy) = proxy {
                request = request.header("atproto-proxy", proxy);
            }
            request.send().await.unwrap()
        }

        async fn register(&self, endpoint: &str) -> (StatusCode, Value) {
            self.register_as(&self.bobbin, endpoint).await
        }

        async fn register_as(&self, actor: &Actor, endpoint: &str) -> (StatusCode, Value) {
            let response = reqwest::Client::new()
                .post(format!("{}/xrpc/{REGISTER}", self.url))
                .bearer_auth(actor.token(&self.mirror.did, REGISTER))
                .json(&json!({"endpoint": endpoint, "token": BOBBIN_TOKEN}))
                .send()
                .await
                .unwrap();
            (response.status(), response.json().await.unwrap())
        }

        async fn notify(&self, from: &Actor, spaces: &[&str]) -> StatusCode {
            self.notify_with(GRANTED, from, spaces).await
        }

        async fn notify_with(&self, method: &str, from: &Actor, spaces: &[&str]) -> StatusCode {
            reqwest::Client::new()
                .post(format!("{}/xrpc/{method}", self.url))
                .bearer_auth(from.signer.token(
                    &self.mirror.did,
                    method,
                    self.clock.now_unix_micros().raw() / 1_000_000,
                ))
                .json(&json!({ "spaces": spaces }))
                .send()
                .await
                .unwrap()
                .status()
        }

        async fn list_private(
            &self,
            token: &str,
            query: &[(&str, &str)],
        ) -> (StatusCode, Option<String>, Value) {
            let url = reqwest::Url::parse_with_params(
                &format!("{}/xrpc/{}", self.url, super::LIST_PRIVATE_REPOS),
                query,
            )
            .unwrap();
            let response = reqwest::Client::new()
                .get(url)
                .bearer_auth(token)
                .send()
                .await
                .unwrap();
            let status = response.status();
            let cache = response
                .headers()
                .get("cache-control")
                .map(|value| value.to_str().unwrap().to_owned());
            (status, cache, response.json().await.unwrap_or(Value::Null))
        }

        async fn list_ops(&self, token: &str) -> StatusCode {
            let url = reqwest::Url::parse_with_params(
                &format!("{}/xrpc/{LIST_REPO_OPS}", self.url),
                [("space", self.hosted.as_str())],
            )
            .unwrap();
            reqwest::Client::new()
                .get(url)
                .bearer_auth(token)
                .header("atproto-proxy", self.proxy_to_knot())
                .send()
                .await
                .unwrap()
                .status()
        }

        fn lookups_of(&self, actor: &Actor) -> usize {
            self.lookups
                .lock()
                .unwrap()
                .get(&actor.did)
                .copied()
                .unwrap_or_default()
        }

        fn queued(&self) -> Vec<PrivateNotice> {
            let mut private = self.private.lock().unwrap();
            std::iter::from_fn(|| private.try_recv().ok()).collect()
        }
    }

    #[tokio::test]
    async fn a_listed_service_reads_through_to_the_knot_as_the_mirror() {
        let world = world().await;
        let token = world.bobbin.token(&world.mirror.did, GET_RECORD);
        let (status, body) = world.read(&token, Some(&world.proxy_to_knot())).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["value"]["text"], "from the knot");
        assert_eq!(
            world.host_hints.take(),
            [KnotHost::parse(&world.knot_url).unwrap()].into()
        );

        let heard = world.knot_heard.take();
        assert_eq!(heard.len(), 1);
        let (uri, token, _) = &heard[0];
        assert_eq!(
            uri,
            &format!(
                "/xrpc/{GET_RECORD}?repo={}&collection=a.b.c&rkey=self",
                world.hosted.replace(':', "%3A")
            )
        );
        assert_eq!(
            world.mirror.signed(token),
            (
                world.mirror.did.clone(),
                world.knot.did.clone(),
                GET_RECORD.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn the_mirror_refuses_reads_it_shouldnt_pass_on() {
        let world = world().await;
        let (stranger, listed) = (Actor::new("stranger", 4), Actor::new("listed", 6));
        let proxy = world.proxy_to_knot();
        let replayed = world.bobbin.token(&world.mirror.did, GET_RECORD);
        assert_eq!(world.read(&replayed, Some(&proxy)).await.0, StatusCode::OK);
        world.knot_heard.take();

        let cases = [
            (
                "an unlisted caller",
                stranger.token(&world.mirror.did, GET_RECORD),
                Some(proxy.clone()),
                StatusCode::UNAUTHORIZED,
            ),
            (
                "a service without it in its lxm",
                listed.token(&world.mirror.did, GET_RECORD),
                Some(proxy.clone()),
                StatusCode::UNAUTHORIZED,
            ),
            (
                "a token meant for the knot",
                world.bobbin.token(&world.knot.did, GET_RECORD),
                Some(proxy.clone()),
                StatusCode::UNAUTHORIZED,
            ),
            (
                "a token for another method",
                world
                    .bobbin
                    .token(&world.mirror.did, "com.atproto.sync.getRepo"),
                Some(proxy.clone()),
                StatusCode::UNAUTHORIZED,
            ),
            (
                "a replayed token",
                replayed,
                Some(proxy.clone()),
                StatusCode::UNAUTHORIZED,
            ),
            (
                "no knot named",
                world.bobbin.token(&world.mirror.did, GET_RECORD),
                None,
                StatusCode::BAD_REQUEST,
            ),
            (
                "a service that isn't a knot",
                world.bobbin.token(&world.mirror.did, GET_RECORD),
                Some(format!("{}#atproto_pds", world.knot.did)),
                StatusCode::BAD_REQUEST,
            ),
            (
                "a did that isn't a knot",
                world.bobbin.token(&world.mirror.did, GET_RECORD),
                Some(format!("{}#tangled_knot", world.bobbin.did)),
                StatusCode::BAD_REQUEST,
            ),
        ];
        for (name, token, proxy, expected) in cases {
            let (status, body) = world.read(&token, proxy.as_deref()).await;
            assert_eq!(status, expected, "{name}: {body}");
        }
        assert!(
            world.knot_heard.take().is_empty(),
            "a refused read reached the knot"
        );

        let git = reqwest::Client::new()
            .post(format!("{}/xrpc/org.tangled.git.uploadPack", world.url))
            .bearer_auth(
                world
                    .bobbin
                    .token(&world.mirror.did, "org.tangled.git.uploadPack"),
            )
            .header("atproto-proxy", &proxy)
            .send()
            .await
            .unwrap();
        assert_eq!(git.status(), StatusCode::NOT_FOUND, "git isn't proxied");
    }

    #[tokio::test]
    async fn a_proxied_read_is_never_cacheable_even_when_the_knot_fails() {
        let world = world().await;
        for (knot, status) in [
            (&world.knot, StatusCode::OK),
            (&world.down_knot, StatusCode::SERVICE_UNAVAILABLE),
        ] {
            let token = world.bobbin.token(&world.mirror.did, GET_RECORD);
            let proxy = format!("{}#tangled_knot", knot.did);
            let response = world.read_response(&token, Some(&proxy)).await;
            assert_eq!(response.status(), status);
            assert_eq!(response.headers()["cache-control"], "no-store", "{status}");
        }
    }

    #[tokio::test]
    async fn a_burst_of_proxied_reads_fetches_the_callers_key_once() {
        let world = world().await;
        let reads = (0..BURST).map(|_| {
            let token = world.bobbin.token(&world.mirror.did, LIST_REPO_OPS);
            let world = &world;
            async move { world.list_ops(&token).await }
        });
        for status in futures::future::join_all(reads).await {
            assert_eq!(status, StatusCode::OK);
        }
        assert_eq!(world.lookups_of(&world.bobbin), 1);
        assert_eq!(
            world.lookups_of(&world.knot),
            BURST,
            "a knot's document is read fresh"
        );
    }

    async fn eventually(done: impl Fn() -> bool) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    type Reply = (StatusCode, Option<String>, Value);

    impl World {
        async fn knot_answering(&self, name: &str, seed: u8, status: StatusCode) -> (Actor, Heard) {
            let knot = Actor::new(name, seed);
            let (url, heard) = fake_knot(status, &knot.did).await;
            let mut document = knot.signer.did_document();
            document["service"] = knot_service(&url);
            self.docs.lock().unwrap().insert(knot.did.clone(), document);
            (knot, heard)
        }

        // holds the knot's answers until every read has asked for it
        async fn held_reads(
            &self,
            knot: &Actor,
            heard: &Heard,
            method: &str,
            reads: &[(&Actor, &str)],
        ) -> Vec<Reply> {
            let held = heard.2.write().await;
            let joined = self.flights.joined.load(Ordering::Relaxed);
            let proxy = format!("{}#tangled_knot", knot.did);
            let answers = futures::future::join_all(reads.iter().map(|(caller, rkey)| {
                let token = caller.token(&self.mirror.did, method);
                let proxy = Some(proxy.as_str());
                async move {
                    let response = match method {
                        GET_RECORD => self.read_rkey(&token, proxy, rkey).await,
                        GET_REPO => {
                            self.read_query(&token, proxy, method, &[("did", self.hosted.as_str())])
                                .await
                        }
                        _ => unreachable!(),
                    };
                    let retry_after = response
                        .headers()
                        .get("retry-after")
                        .map(|value| value.to_str().unwrap().to_owned());
                    (
                        response.status(),
                        retry_after,
                        response.json().await.unwrap(),
                    )
                }
            }));
            let release = async {
                eventually(|| self.lookups_of(knot) == reads.len()).await;
                self.flights
                    .wait_for_joins(joined + reads.len() as u64)
                    .await;
                drop(held);
            };
            tokio::join!(answers, release).0
        }
    }

    #[tokio::test]
    async fn identical_reads_in_flight_share_one_call_to_the_knot() {
        let world = world().await;
        let answers = world
            .held_reads(
                &world.knot,
                &world.knot_heard,
                GET_RECORD,
                &[(&world.bobbin, "self"); BURST],
            )
            .await;
        assert_eq!(world.knot_heard.count(), 1);
        assert_eq!(answers[0].0, StatusCode::OK);
        assert_eq!(answers[0].2["value"]["text"], "from the knot");
        assert!(
            answers.iter().all(|answer| answer == &answers[0]),
            "{answers:?}"
        );
    }

    #[tokio::test]
    async fn ten_initial_snapshots_share_one_get_repo_at_the_knot() {
        let world = world().await;
        let answers = world
            .held_reads(
                &world.knot,
                &world.knot_heard,
                GET_REPO,
                &[(&world.bobbin, ""); 10],
            )
            .await;
        assert!(answers.iter().all(|answer| answer.0 == StatusCode::OK));
        let requests = world.knot_heard.take();
        assert_eq!(requests.len(), 1);
        assert!(requests[0].0.starts_with(&format!("/xrpc/{GET_REPO}?")));
    }

    #[tokio::test]
    async fn a_knots_refusal_reaches_every_read_waiting_on_it() {
        let world = world().await;
        let (busy, heard) = world
            .knot_answering("busyknot", 8, StatusCode::TOO_MANY_REQUESTS)
            .await;
        let answers = world
            .held_reads(&busy, &heard, GET_RECORD, &[(&world.bobbin, "self"); BURST])
            .await;
        assert_eq!(heard.count(), 1);
        assert_eq!(answers[0].0, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(answers[0].1.as_deref(), Some("7"));
        assert!(
            answers.iter().all(|answer| answer == &answers[0]),
            "{answers:?}"
        );
    }

    #[tokio::test]
    async fn reads_from_other_callers_or_for_other_records_ask_the_knot_themselves() {
        let world = world_on_with_lxm(None, true, &[GET_RECORD]).await;
        let listed = Actor::new("listed", 6);
        let answers = world
            .held_reads(
                &world.knot,
                &world.knot_heard,
                GET_RECORD,
                &[
                    (&world.bobbin, "self"),
                    (&listed, "self"),
                    (&world.bobbin, "other"),
                ],
            )
            .await;
        assert_eq!(world.knot_heard.count(), 3);
        let calls: HashSet<_> = answers
            .iter()
            .map(|answer| answer.2["call"].clone())
            .collect();
        assert_eq!(calls.len(), 3, "{answers:?}");
    }

    #[tokio::test]
    async fn a_read_after_another_finished_asks_the_knot_again() {
        let world = world().await;
        let mut calls = Vec::new();
        for _ in 0..2 {
            let token = world.bobbin.token(&world.mirror.did, GET_RECORD);
            let (status, body) = world.read(&token, Some(&world.proxy_to_knot())).await;
            assert_eq!(status, StatusCode::OK);
            calls.push(body["call"].clone());
        }
        assert_eq!(world.knot_heard.count(), 2);
        assert_ne!(calls[0], calls[1]);
    }

    fn answered(call: u8) -> Result<super::Answer, crate::error::XrpcError> {
        Ok(super::Answer {
            status: StatusCode::OK,
            headers: HeaderMap::new(),
            body: axum::body::Bytes::from(vec![call]),
        })
    }

    fn flight_key() -> super::FlightKey {
        (
            plc("bobbin"),
            plc("knot"),
            "http://knot.example/xrpc/a.b.c".to_owned(),
        )
    }

    #[tokio::test]
    async fn a_flight_outlives_the_read_that_started_it() {
        let flights = Arc::new(super::Flights::default());
        let (land, landed) = tokio::sync::oneshot::channel::<()>();
        let mut first = flights.join(flight_key(), || async move {
            landed.await.unwrap();
            answered(1)
        });
        let second = flights.join(flight_key(), || std::future::ready(answered(2)));
        assert!(futures::poll!(&mut first).is_pending());
        drop(first);
        land.send(())
            .expect("the flight was dropped with the read that started it");
        assert_eq!(second.await.unwrap().body.as_ref(), [1]);
        assert!(flights.running.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_finished_flight_is_never_joined() {
        let flights = Arc::new(super::Flights::default());
        let first = flights.join(flight_key(), || std::future::ready(answered(1)));
        assert_eq!(first.clone().await.unwrap().body.as_ref(), [1]);
        let second = flights.join(flight_key(), || std::future::ready(answered(2)));
        assert_eq!(second.await.unwrap().body.as_ref(), [2]);
        drop(first);
    }

    #[tokio::test]
    async fn a_burst_of_pushes_fetches_the_pushers_key_once() {
        let world = world().await;
        let pusher = Actor::new("stranger", 4);
        let deletes = (0..BURST).map(|_| {
            reqwest::Client::new()
                .post(format!(
                    "{}/xrpc/org.tangled.temp.git.deleteBranch",
                    world.url
                ))
                .bearer_auth(pusher.token(&world.knot.did, crate::routes::git::PUSH_NSID))
                .json(&json!({ "repo": world.hosted, "branch": "main" }))
                .send()
        });
        for response in futures::future::join_all(deletes).await {
            assert_ne!(response.unwrap().status(), StatusCode::UNAUTHORIZED);
        }
        assert_eq!(world.lookups_of(&pusher), 1);
    }

    #[tokio::test]
    async fn a_rotated_key_costs_a_proxied_read_one_refetch_and_a_forged_one_none() {
        let world = world().await;
        let forger = Actor::new("bobbin", 9);
        let forged = || forger.token(&world.mirror.did, LIST_REPO_OPS);
        let lookups = || world.lookups_of(&world.bobbin);

        let token = world.bobbin.token(&world.mirror.did, LIST_REPO_OPS);
        assert_eq!(world.list_ops(&token).await, StatusCode::OK);
        assert_eq!(world.list_ops(&forged()).await, StatusCode::UNAUTHORIZED);
        assert_eq!(lookups(), 1, "a bad signature just after a fetch refetched");

        let rotated = Actor::new("bobbin", 12);
        let document = rotated.signer.did_document();
        world
            .docs
            .lock()
            .unwrap()
            .insert(rotated.did.clone(), document);
        world
            .clock
            .advance_monotonic(crate::issuer_keys::REFETCH_AFTER.as_secs());
        let token = rotated.token(&world.mirror.did, LIST_REPO_OPS);
        assert_eq!(world.list_ops(&token).await, StatusCode::OK);
        assert_eq!(lookups(), 2);
        for _ in 0..3 {
            assert_eq!(world.list_ops(&forged()).await, StatusCode::UNAUTHORIZED);
        }
        let old = world.bobbin.token(&world.mirror.did, LIST_REPO_OPS);
        assert_eq!(world.list_ops(&old).await, StatusCode::UNAUTHORIZED);
        assert_eq!(lookups(), 2, "bad signatures refetched within the window");
    }

    #[tokio::test]
    async fn only_a_service_that_lists_the_method_learns_the_private_repos() {
        // a request past the checks would 500 here, because the db is a lazy pool to an unused url
        let world = world().await;
        let list = super::LIST_PRIVATE_REPOS;
        let (stranger, listed) = (Actor::new("stranger", 4), Actor::new("listed", 6));
        let cases = [
            ("a stranger", stranger.token(&world.mirror.did, list)),
            (
                "a service without it in its lxm",
                listed.token(&world.mirror.did, list),
            ),
            (
                "a token for another method",
                world.bobbin.token(&world.mirror.did, GET_RECORD),
            ),
            (
                "a token meant for the knot",
                world.bobbin.token(&world.knot.did, list),
            ),
        ];
        for (name, token) in cases {
            let (status, _, body) = world.list_private(&token, &[]).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{name}: {body}");
        }
    }

    #[tokio::test]
    async fn a_listed_service_pages_through_only_live_private_leases_uncached() {
        let Some(db) = test_db().await else { return };
        let expiry = chrono::DateTime::from_timestamp(4_000_000_000, 0).unwrap();
        let held = [plc("a"), plc("c"), plc("e")];
        let expired = chrono::DateTime::from_timestamp(1, 0).unwrap();
        for (repo, expires_at) in [
            (held[0].clone(), Some(expiry)),
            (plc("b"), None),
            (held[1].clone(), Some(expiry)),
            (plc("d"), Some(expired)),
            (held[2].clone(), Some(expiry)),
        ] {
            db.upsert_private_repo(
                &Did::new_owned(repo.as_str()).unwrap(),
                "https://knot.example",
                expires_at,
            )
            .await
            .unwrap();
        }
        let world = world_on(Some(db), true).await;

        let mut spaces = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..held.len() + 1 {
            let token = world
                .bobbin
                .token(&world.mirror.did, super::LIST_PRIVATE_REPOS);
            let mut query = vec![("limit", "2")];
            query.extend(cursor.as_deref().map(|cursor| ("cursor", cursor)));
            let (status, cache, body) = world.list_private(&token, &query).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(cache.as_deref(), Some("no-store"));
            spaces.extend(body["spaces"].as_array().unwrap().iter().cloned());
            cursor = body["cursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(
            spaces,
            vec![
                json!({ "uri": held[0], "expiresAt": "2096-10-02T07:06:40Z" }),
                json!({ "uri": held[1], "expiresAt": "2096-10-02T07:06:40Z" }),
                json!({ "uri": held[2], "expiresAt": "2096-10-02T07:06:40Z" }),
            ]
        );
    }

    #[test]
    fn a_method_the_mirror_doesnt_proxy_fails_at_boot() {
        let service = |lxm: &str| ProxiedService {
            did: Did::new_owned("did:web:bobbin.example").unwrap(),
            lxm: vec![Nsid::new_owned(lxm).unwrap()],
        };
        assert!(super::check_lxm(&[service(GET_RECORD)]).is_ok());
        assert!(super::check_lxm(&[service("org.tangled.temp.git.getTree")]).is_ok());
        assert!(super::check_lxm(&[service("org.tangled.git.uploadPack")]).is_err());
        assert!(super::check_lxm(&[service("sh.tangled.git.temp.listIndexedLanguages")]).is_err());
    }

    #[tokio::test]
    async fn a_mirror_token_only_confirms_for_its_knot_and_method() {
        let world = world().await;
        let token = world.notify.token(&world.knot.did);
        let challenge = BOBBIN_TOKEN;
        for (actor, audience, method, expected) in [
            (&world.knot, &world.mirror.did, CONFIRM, StatusCode::OK),
            (
                &world.bobbin,
                &world.mirror.did,
                CONFIRM,
                StatusCode::UNAUTHORIZED,
            ),
            (
                &world.knot,
                &world.bobbin.did,
                CONFIRM,
                StatusCode::UNAUTHORIZED,
            ),
            (
                &world.knot,
                &world.mirror.did,
                GRANTED,
                StatusCode::UNAUTHORIZED,
            ),
        ] {
            let response = reqwest::Client::new()
                .post(format!("{}/xrpc/{CONFIRM}", world.url))
                .bearer_auth(actor.token(audience, method))
                .json(&json!({"token": token, "challenge": challenge}))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), expected);
            if expected == StatusCode::OK {
                assert_eq!(
                    response.json::<Value>().await.unwrap(),
                    json!({"challenge": challenge})
                );
            }
        }
    }

    #[tokio::test]
    async fn two_instances_of_bobbin_get_the_notice_but_an_unconfirmed_one_does_not() {
        let Some(db) = test_db().await else { return };
        let world = world_on(Some(db), false).await;
        let (first, first_heard) = fake_bobbin(StatusCode::OK, true).await;
        let (second, second_heard) = fake_bobbin(StatusCode::OK, true).await;
        let (unconfirmed, unconfirmed_heard) = fake_bobbin(StatusCode::OK, false).await;
        assert_eq!(
            world.register(&first).await,
            (StatusCode::OK, json!({"created": true}))
        );
        assert_eq!(
            world.register(&format!("{first}/")).await,
            (StatusCode::OK, json!({"created": false}))
        );
        assert_eq!(
            world.register(&second).await,
            (StatusCode::OK, json!({"created": true}))
        );
        assert_eq!(
            world.register(&unconfirmed).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            world.notify(&world.knot, &[&world.hosted]).await,
            StatusCode::OK
        );
        for heard in [first_heard, second_heard] {
            let requests = heard.take();
            let [(uri, token, body)] = requests.as_slice() else {
                panic!("expected one grant, got {} requests", requests.len());
            };
            assert_eq!(uri, &format!("/xrpc/{GRANTED}"));
            assert_eq!(body, &json!({"spaces": [world.hosted]}));
            assert_eq!(
                world.mirror.signed(token),
                (
                    world.mirror.did.clone(),
                    world.bobbin.did.clone(),
                    GRANTED.to_owned()
                )
            );
        }
        assert!(unconfirmed_heard.take().is_empty());
        assert!(world.queued().is_empty());
    }

    #[tokio::test]
    async fn a_notice_reaches_every_service_with_only_the_repos_its_knot_hosts() {
        let Some(world) = notify_world(false).await else {
            return;
        };
        let expiry = "2031-01-01T00:00:00Z";
        let status = reqwest::Client::new()
            .post(format!("{}/xrpc/{GRANTED}", world.url))
            .bearer_auth(world.knot.token(&world.mirror.did, GRANTED))
            .header("x-tangled-knot-origin", "https://not-the-knot.example/")
            .json(&json!({
                "spaces": [world.hosted, world.elsewhere],
                "leases": [
                    { "space": world.hosted, "expiresAt": expiry },
                    { "space": world.elsewhere, "expiresAt": expiry },
                ],
            }))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            world.bobbin_heard.1.lock().unwrap().as_slice(),
            std::slice::from_ref(&world.knot_url),
        );
        assert_eq!(
            world.host_hints.take(),
            [KnotHost::parse(&world.knot_url).unwrap()].into()
        );

        let heard = world.bobbin_heard.take();
        assert_eq!(heard.len(), 1);
        let (uri, token, body) = &heard[0];
        assert_eq!(uri, &format!("/xrpc/{GRANTED}"));
        assert_eq!(
            body,
            &json!({
                "spaces": [world.hosted],
                "leases": [{ "space": world.hosted, "expiresAt": expiry }],
            })
        );
        assert_eq!(
            world.mirror.signed(token),
            (
                world.mirror.did.clone(),
                world.bobbin.did.clone(),
                GRANTED.to_owned()
            )
        );
        let hosted = Did::new_owned(world.hosted.as_str()).unwrap();
        assert_eq!(world.queued(), vec![PrivateNotice::Changed(vec![hosted])]);
    }

    #[tokio::test]
    async fn a_service_with_no_read_methods_cannot_register_or_receive_private_notices() {
        for lxm in [&[][..], super::WRITES] {
            let Some(db) = test_db().await else { return };
            let world = world_on_with_lxm(Some(db.clone()), false, lxm).await;
            let listed = Actor::new("listed", 6);
            let (endpoint, heard) = fake_bobbin(StatusCode::OK, true).await;
            let (status, _) = world.register_as(&listed, &endpoint).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED);

            let endpoint = OpsEndpoint::parse(&endpoint).unwrap();
            let hash = super::Sha256::digest([0; 32]);
            db.save_notify_registration(&listed.did, endpoint.as_str(), &hash, None)
                .await
                .unwrap();
            assert_eq!(
                world.notify(&world.knot, &[&world.hosted]).await,
                StatusCode::OK
            );
            assert!(heard.take().is_empty());
        }
    }

    #[tokio::test]
    async fn a_write_relay_includes_only_the_data_the_receiver_can_read() {
        for (method, values, blocks) in [
            ("com.atproto.repo.describeRepo", false, false),
            (GET_RECORD, true, false),
            ("com.atproto.sync.getBlocks", false, true),
        ] {
            let Some(db) = test_db().await else { return };
            let world = world_on_with_lxm(Some(db), false, &[method]).await;
            let listed = Actor::new("listed", 6);
            let (endpoint, heard) = fake_bobbin(StatusCode::OK, true).await;
            let (bobbin, bobbin_heard) = fake_bobbin(StatusCode::OK, true).await;
            assert_eq!(world.register(&bobbin).await.0, StatusCode::OK);
            assert_eq!(
                world.register_as(&listed, &endpoint).await.0,
                StatusCode::OK
            );

            let method = super::NOTIFY_WRITE;
            let body = json!({
                "space": world.hosted,
                "ops": [{"cid": "record", "value": {"a": 1}, "unknown": {"a": 1}}],
                "blocks": {"$bytes": "Y2Fy"},
                "unknown": {"a": 1},
            });
            assert_eq!(
                reqwest::Client::new()
                    .post(format!("{}/xrpc/{method}", world.url))
                    .bearer_auth(world.knot.token(&world.mirror.did, method))
                    .json(&body)
                    .send()
                    .await
                    .unwrap()
                    .status(),
                StatusCode::OK
            );
            let heard = heard.take();
            assert_eq!(heard.len(), 1);
            let delivered = &heard[0].2;
            assert_eq!(delivered["space"], world.hosted);
            assert_eq!(delivered["ops"][0]["cid"], "record");
            assert_eq!(delivered["ops"][0].get("value").is_some(), values);
            assert_eq!(delivered.get("blocks").is_some(), blocks);
            assert!(delivered.get("unknown").is_none());
            assert!(delivered["ops"][0].get("unknown").is_none());
            let full = bobbin_heard.take();
            assert_eq!(full.len(), 1);
            assert_eq!(full[0].2, body);
        }
    }

    #[tokio::test]
    async fn a_relayed_write_names_the_verified_knot_not_the_input_header() {
        let Some(world) = notify_world(false).await else {
            return;
        };
        let method = "org.tangled.space.notifyWrite";
        let status = reqwest::Client::new()
            .post(format!("{}/xrpc/{method}", world.url))
            .bearer_auth(world.knot.token(&world.mirror.did, method))
            .header("x-tangled-knot-origin", "https://not-the-knot.example/")
            .json(&json!({"space": world.hosted}))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(status, StatusCode::OK);
        assert_eq!(*world.bobbin_heard.1.lock().unwrap(), [world.knot_url]);
    }

    #[tokio::test]
    async fn a_large_bare_write_notice_is_taken_and_an_oversized_one_refused() {
        let Some(world) = notify_world(false).await else {
            return;
        };
        let method = "org.tangled.space.notifyWrite";
        let post = |body: &Value| {
            reqwest::Client::new()
                .post(format!("{}/xrpc/{method}", world.url))
                .bearer_auth(world.knot.token(&world.mirror.did, method))
                .json(body)
                .send()
        };
        let cid = format!("bafyrei{}", "a".repeat(52));
        let ops: Vec<_> = (0..200)
            .map(|n| {
                json!({
                    "action": "update",
                    "collection": "org.tangled.track.ticket",
                    "rkey": format!("did:plc:{n:03}{}", "a".repeat(219)),
                    "cid": cid,
                    "prev": cid,
                })
            })
            .collect();
        let bare = json!({
            "space": world.hosted,
            "rev": "3kelpkelpkelp",
            "prevRev": "3kelpkelpkelo",
            "ops": ops,
        });
        assert_eq!(post(&bare).await.unwrap().status(), StatusCode::OK);
        let heard = world.bobbin_heard.take();
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0].2, bare);
        let hosted = Did::new_owned(world.hosted.as_str()).unwrap();
        assert_eq!(world.queued(), vec![PrivateNotice::Changed(vec![hosted])]);

        let inlined = json!({
            "space": world.hosted,
            "rev": "3kelpkelpkelq",
            "ops": [],
            "blocks": { "$bytes": "A".repeat(512 * 1024) },
        });
        assert_eq!(
            post(&inlined).await.unwrap().status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert!(world.bobbin_heard.take().is_empty());
        assert!(world.queued().is_empty());
    }

    #[tokio::test]
    async fn a_notice_about_repos_the_sender_doesnt_host_goes_nowhere() {
        let Some(world) = notify_world(false).await else {
            return;
        };
        assert_eq!(
            world.notify(&world.knot, &[&world.elsewhere]).await,
            StatusCode::UNAUTHORIZED
        );
        let bobbin = Actor::new("bobbin", 2);
        assert_eq!(
            world.notify(&bobbin, &[&world.hosted]).await,
            StatusCode::BAD_REQUEST,
            "a service without a knot isn't a sender"
        );
        assert!(world.bobbin_heard.take().is_empty());
        assert!(world.queued().is_empty());
        assert!(world.host_hints.take().is_empty());
    }

    #[tokio::test]
    async fn a_notice_cannot_smuggle_unhosted_spaces_beside_a_hosted_space() {
        let Some(world) = notify_world(false).await else {
            return;
        };
        for method in [
            "org.tangled.space.notifyWrite",
            "org.tangled.knot.notifyLeaseLapsed",
        ] {
            let status = reqwest::Client::new()
                .post(format!("{}/xrpc/{method}", world.url))
                .bearer_auth(world.knot.token(&world.mirror.did, method))
                .json(&json!({
                    "space": world.hosted,
                    "spaces": [world.elsewhere],
                }))
                .send()
                .await
                .unwrap()
                .status();
            assert_eq!(status, StatusCode::BAD_REQUEST, "{method}");
            assert!(
                world.bobbin_heard.take().is_empty(),
                "{method} forwarded smuggled spaces"
            );
            assert!(
                world.queued().is_empty(),
                "{method} queued notice with both space and spaces"
            );
        }
    }

    #[tokio::test]
    async fn a_did_pointing_at_another_knots_endpoint_cannot_forge_notices() {
        let Some(world) = notify_world(false).await else {
            return;
        };
        let spoofer = Actor::new("spoofer", 9);
        let mut doc = spoofer.signer.did_document();
        doc["service"] = knot_service(&world.knot_url);
        world.docs.lock().unwrap().insert(spoofer.did.clone(), doc);

        let missing = plc("missing");
        for method in [
            "org.tangled.knot.notifyLeaseLapsed",
            "org.tangled.space.notifySpaceDeleted",
            "org.tangled.space.notifyWrite",
            GRANTED,
        ] {
            let private = world.notify_with(method, &spoofer, &[&world.hosted]).await;
            let absent = world.notify_with(method, &spoofer, &[&missing]).await;
            assert_eq!(private, StatusCode::UNAUTHORIZED, "{method}");
            assert_eq!(private, absent, "{method} leaked existence");
            assert!(world.bobbin_heard.take().is_empty(), "{method}");
            assert!(world.queued().is_empty(), "{method}");
        }
    }

    #[tokio::test]
    async fn a_notice_naming_more_spaces_than_a_knot_sends_is_refused() {
        let Some(world) = notify_world(false).await else {
            return;
        };
        let others: Vec<String> = (0..1_000).map(|n| plc(&format!("other{n}"))).collect();
        let mut spaces: Vec<&str> = others.iter().map(String::as_str).collect();
        spaces[0] = world.hosted.as_str();
        assert_eq!(world.notify(&world.knot, &spaces).await, StatusCode::OK);
        assert_eq!(world.bobbin_heard.take().len(), 1);
        world.queued();

        let extra = plc("extra");
        spaces.push(extra.as_str());
        assert_eq!(
            world.notify(&world.knot, &spaces).await,
            StatusCode::BAD_REQUEST
        );
        assert!(world.bobbin_heard.take().is_empty());
        assert!(world.queued().is_empty());
    }

    #[tokio::test]
    async fn a_write_notice_fetches_the_issuer_document_once() {
        let Some(world) = notify_world(false).await else {
            return;
        };
        world
            .limited
            .lock()
            .unwrap()
            .insert(world.knot.did.clone(), 2);
        assert_eq!(
            world
                .notify_with(
                    "org.tangled.space.notifyWrite",
                    &world.knot,
                    &[&world.hosted]
                )
                .await,
            StatusCode::OK
        );
        assert_eq!(2 - world.limited.lock().unwrap()[&world.knot.did], 1);
    }

    #[tokio::test]
    async fn a_notice_with_a_throttled_did_lookup_stays_owed() {
        let world = world().await;
        for (did, successful_lookups) in [(&world.knot.did, 0), (&world.hosted, 0)] {
            {
                let mut limited = world.limited.lock().unwrap();
                limited.clear();
                limited.insert(did.to_owned(), successful_lookups);
            }
            assert_eq!(
                world
                    .notify_with(
                        "org.tangled.space.notifyWrite",
                        &world.knot,
                        &[&world.hosted]
                    )
                    .await,
                StatusCode::SERVICE_UNAVAILABLE,
                "DID {did} after {successful_lookups} successful lookups"
            );
            assert!(world.queued().is_empty());
        }
    }

    #[tokio::test]
    async fn a_notice_waits_for_a_slow_resolver_and_goes_through_once_it_is_fast() {
        let Some(world) = notify_world(false).await else {
            return;
        };
        world.slow.lock().unwrap().insert(world.hosted.clone());
        assert_eq!(
            world.notify(&world.knot, &[&world.hosted]).await,
            StatusCode::SERVICE_UNAVAILABLE,
            "a notice whose repos can't be resolved in time stays owed"
        );
        assert!(world.bobbin_heard.take().is_empty());
        assert!(world.queued().is_empty());

        world.slow.lock().unwrap().clear();
        assert_eq!(
            world.notify(&world.knot, &[&world.hosted]).await,
            StatusCode::OK
        );
        assert_eq!(world.bobbin_heard.take().len(), 1);
        let hosted = Did::new_owned(world.hosted.as_str()).unwrap();
        assert_eq!(world.queued(), vec![PrivateNotice::Changed(vec![hosted])]);
    }

    #[tokio::test]
    async fn a_url_that_is_down_fails_the_notice_so_the_knot_sends_it_again() {
        let Some(world) = notify_world(true).await else {
            return;
        };
        assert_eq!(
            world.notify(&world.knot, &[&world.hosted]).await,
            StatusCode::BAD_GATEWAY
        );
        assert_eq!(
            world.bobbin_heard.take().len(),
            1,
            "the url that is up still heard it"
        );
    }

    #[tokio::test]
    async fn a_dead_receiver_stops_causing_a_retry_after_one_hour() {
        let Some(world) = notify_world(true).await else {
            return;
        };
        for (advance, expected) in [
            (0, StatusCode::BAD_GATEWAY),
            (59 * 60, StatusCode::BAD_GATEWAY),
            (60, StatusCode::OK),
            (60 * 60, StatusCode::OK),
        ] {
            world.clock.advance(advance);
            assert_eq!(world.notify(&world.knot, &[&world.hosted]).await, expected);
            assert_eq!(world.bobbin_heard.take().len(), 1);
        }
    }

    #[tokio::test]
    async fn a_notice_tells_the_mirrors_own_sync_what_changed() {
        let Some(world) = notify_world(false).await else {
            return;
        };
        let hosted = Did::new_owned(world.hosted.as_str()).unwrap();
        for (method, expected) in [
            (
                "org.tangled.space.notifyWrite",
                PrivateNotice::Changed(vec![hosted.clone()]),
            ),
            (GRANTED, PrivateNotice::Changed(vec![hosted.clone()])),
            (
                "org.tangled.knot.notifyLeaseLapsed",
                PrivateNotice::Gone(vec![hosted.clone()]),
            ),
            (
                "org.tangled.space.notifySpaceDeleted",
                PrivateNotice::Gone(vec![hosted.clone()]),
            ),
        ] {
            let status = world
                .notify_with(method, &world.knot, &[&world.hosted])
                .await;
            assert_eq!(status, StatusCode::OK, "{method}");
            assert_eq!(world.queued(), vec![expected], "{method}");
        }
    }

    #[tokio::test]
    async fn a_drop_reaches_the_sync_from_the_knot_it_holds_the_repo_from_once_the_did_is_gone() {
        let Some(db) = test_db().await else { return };
        let deleted = plc("deleted");
        let did = Did::new_owned(deleted.as_str()).unwrap();
        let world = world_on(Some(db.clone()), true).await;
        db.upsert_private_repo(&did, &world.knot_url, None)
            .await
            .unwrap();

        for method in [
            "org.tangled.space.notifySpaceDeleted",
            "org.tangled.knot.notifyLeaseLapsed",
        ] {
            let status = world.notify_with(method, &world.knot, &[&deleted]).await;
            assert_eq!(status, StatusCode::OK, "{method}");
            assert_eq!(world.queued(), vec![PrivateNotice::Gone(vec![did.clone()])]);
        }

        let other_knot = Actor::new("otherknot", 5);
        let status = world
            .notify_with(
                "org.tangled.knot.notifyLeaseLapsed",
                &other_knot,
                &[&deleted],
            )
            .await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "another knot can't drop it"
        );
        let status = world.notify(&world.knot, &[&deleted]).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "nor can a grant name it");
        assert_eq!(world.queued(), vec![]);
    }

    #[tokio::test]
    async fn a_sync_that_is_behind_fails_the_notice_so_the_knot_sends_it_again() {
        let Some(world) = notify_world(false).await else {
            return;
        };
        for _ in 0..PRIVATE_QUEUE {
            assert_eq!(
                world.notify(&world.knot, &[&world.hosted]).await,
                StatusCode::OK
            );
        }
        assert_eq!(
            world.notify(&world.knot, &[&world.hosted]).await,
            StatusCode::BAD_GATEWAY
        );
        assert_eq!(world.queued().len(), PRIVATE_QUEUE);
    }

    #[tokio::test]
    async fn the_did_document_keeps_the_indexer_marker() {
        let world = world().await;
        let document: Value = reqwest::get(format!("{}/.well-known/did.json", world.url))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(document["id"], world.mirror.did);
        assert_eq!(
            document["service"],
            json!([{
                "id": "#tangled_indexer",
                "type": "TangledIndexer",
                "serviceEndpoint": "https://mirror.example/",
            }])
        );
    }
}
