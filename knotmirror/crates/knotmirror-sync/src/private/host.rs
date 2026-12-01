use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use bobbin_runtime::Clock;
use futures::StreamExt as _;
use knotmirror_types::jacquard_ext::DidDocumentExt as _;
use knotmirror_types::{KnotHost, KnotPolicy, NotifyClient, REGISTER_NOTIFY, ServiceSigner};
use serde::de::DeserializeOwned;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};
use url::Url;

use super::{
    BackfillError, DESCRIBE_KNOT, Described, Did, Directory, HOST_CONCURRENCY, MAX_BODY_BYTES,
    PAGE_LIMIT, PrivateError, REQUEST_TIMEOUT, TICK, error_name,
};

const REGISTER_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) enum Registration {
    Accepted { created: bool },
    Refused,
    Uncertain,
}

pub struct NotifyUpstream {
    pub http: reqwest::Client,
    pub ops: reqwest::Client,
    pub hydrant: Url,
    pub directory: Arc<Directory>,
    pub clock: Arc<dyn Clock>,
    pub policy: KnotPolicy,
    pub scheme: &'static str,
    pub signer: Arc<ServiceSigner>,
    pub notify: Arc<NotifyClient>,
}

impl NotifyUpstream {
    pub async fn run(self: Arc<Self>, cancel: CancellationToken) {
        let mut hosts = HashSet::new();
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

    async fn register_hosts(&self, hosts: &mut HashSet<String>) {
        match list_hosts(&self.ops, &self.hydrant).await {
            Ok(discovered) => *hosts = discovered,
            Err(error) => warn!(%error, "host discovery failed"),
        }
        futures::stream::iter(hosts.iter())
            .for_each_concurrent(HOST_CONCURRENCY, |hostname| async move {
                if let Some(host) = safe_host(self.policy, self.scheme, hostname) {
                    self.register_notify(&host).await;
                }
            })
            .await;
    }

    pub(super) async fn register_notify(&self, host: &KnotHost) -> Registration {
        match tokio::time::timeout(REGISTER_TIMEOUT, self.try_register_notify(host)).await {
            Ok(Ok(created)) => Registration::Accepted { created },
            Ok(Err(error)) => {
                debug!(knot = %host.url(), %error, "couldn't register for notices");
                match error {
                    PrivateError::Status { status, .. } if status.is_client_error() => {
                        Registration::Refused
                    }
                    _ => Registration::Uncertain,
                }
            }
            Err(_) => {
                debug!(knot = %host.url(), "registering for notices timed out");
                Registration::Uncertain
            }
        }
    }

    async fn try_register_notify(&self, host: &KnotHost) -> Result<bool, PrivateError> {
        #[derive(serde::Deserialize)]
        struct Registered {
            created: bool,
        }
        let knot = vouched_knot(&self.http, &self.directory, self.policy, host).await?;
        let mut url = host.url().clone();
        url.set_path(&format!("/xrpc/{REGISTER_NOTIFY}"));
        let did = knot.as_str();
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

/// any host can claim a knot's did, so check the did doc points back here
pub(super) async fn vouched_knot(
    http: &reqwest::Client,
    directory: &Directory,
    policy: KnotPolicy,
    host: &KnotHost,
) -> Result<Did, PrivateError> {
    let knot: Described = get_json(http, host, DESCRIBE_KNOT, &[], None).await?;
    let document = tangled_axum::atproto::resolve_did_doc(directory, &knot.did)
        .await
        .map_err(|error| BackfillError::Resolve(knot.did.clone(), error.to_string()))?;
    let declared = document
        .knot_endpoint()
        .and_then(|endpoint| policy.safe_knot_host(endpoint.as_str()).ok());
    if declared.as_ref() != Some(host) {
        warn!(knot = %host.url(), did = %knot.did, "the host claims a knot did whose doc points to another host, skipping it");
        return Err(PrivateError::Request {
            url: host.url().to_string(),
            error: "the knot's did doesn't name this endpoint".to_owned(),
        });
    }
    Ok(knot.did)
}

pub(super) fn safe_host(policy: KnotPolicy, scheme: &str, hostname: &str) -> Option<KnotHost> {
    match policy.safe_knot_host(&format!("{scheme}://{hostname}")) {
        Ok(host) => Some(host),
        Err(reason) => {
            debug!(hostname, reason, "host isn't a usable knot");
            None
        }
    }
}

pub(super) async fn list_hosts(
    ops: &reqwest::Client,
    hydrant: &Url,
) -> Result<HashSet<String>, PrivateError> {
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
    let mut hosts = HashSet::new();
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
                .map(|host| host.hostname),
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
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BODY_BYTES {
            return Err(PrivateError::TooLarge(url.to_owned()));
        }
        *budget = budget
            .checked_sub(chunk.len())
            .ok_or_else(|| PrivateError::OverBudget(url.to_owned()))?;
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
