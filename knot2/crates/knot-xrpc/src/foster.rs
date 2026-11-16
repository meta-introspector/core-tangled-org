use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::middleware::from_fn_with_state;
use axum::response::Response;
use axum::routing::post;
use http::{HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};

use knot_acl::ReadGrant;
use knot_index::Resolved;
use knot_runtime::{Clock, HttpLimits, HttpRequest, HttpTransport, ReqwestHttp};
use knot_types::{Nsid, RepoDid, ServiceDid};
use url::Url;

use crate::XrpcState;
use crate::enforce_pre_auth_limit;
use crate::error::XrpcError;
use crate::query::ValidatedQuery;

pub const SEED_ROUTE: &str = "/xrpc/org.tangled.temp.server.seedRepo";
pub const UPLOAD_BLOB_ROUTE: &str = "/xrpc/org.tangled.temp.server.uploadBlob";
pub const ACK_ROUTE: &str = "/xrpc/org.tangled.temp.server.ackHandover";
pub const REMINT_ROUTE: &str = "/xrpc/org.tangled.temp.server.reMintShadow";

const SEEDING_OFF: &str = "fostering is off while this knot moves to its new record store";

const LIAR_UNMARK_PATH: &str = "/xrpc/org.tangled.foster.adminUnmarkLiarAccount";
const LIAR_UNMARK_LXM: &str = "org.tangled.foster.adminUnmarkLiarAccount";

#[derive(Clone, Debug)]
pub struct LiarHydrant {
    url: Url,
    http: ReqwestHttp,
}

impl LiarHydrant {
    pub fn new(raw: &str) -> Result<Self, String> {
        let url = Url::parse(raw).map_err(|_| format!("liar hydrant url {raw} isn't a url"))?;
        if !hydrant_is_trusted(&url) {
            return Err(format!(
                "liar hydrant url {raw} must be https, or http to a private address. a foster \
                 only reports its retires over tls, or over a network it shares with the hydrant"
            ));
        }
        let http = ReqwestHttp::new(HttpLimits {
            block_private_addresses: false,
            ..HttpLimits::default()
        })
        .map_err(|error| format!("the liar hydrant client wouldn't build: {error}"))?;
        Ok(Self { url, http })
    }

    fn unmark_url(&self) -> Url {
        let mut url = self.url.clone();
        url.path_segments_mut()
            .expect("an http url always has segments")
            .extend(LIAR_UNMARK_PATH.trim_start_matches('/').split('/'));
        url
    }

    fn audience(&self) -> ServiceDid {
        let host = self.url.host_str().unwrap_or_default();
        let port = self
            .url
            .port()
            .map(|port| format!("%3A{port}"))
            .unwrap_or_default();
        ServiceDid::new(format!("did:web:{host}{port}"))
            .expect("a url host mints a did:web service did")
    }
}

fn hydrant_is_trusted(url: &Url) -> bool {
    match url.scheme() {
        "https" => true,
        "http" => match url.host() {
            Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unique_local(),
            None => false,
        },
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecordCount(usize);

impl RecordCount {
    pub(crate) const fn new(records: usize) -> Self {
        Self(records)
    }

    pub const fn get(self) -> usize {
        self.0
    }
}

struct Foster<H, C> {
    state: Arc<XrpcState<H, C>>,
}

pub fn router<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    _skip_knot_service: bool,
    _skip_origin_checks: bool,
    _liar: Option<LiarHydrant>,
) -> Router {
    let limits = state.byte_limits.patch.get();
    let limiter = Arc::clone(&state);
    Router::new()
        .route(SEED_ROUTE, post(seed_repo::<H, C>))
        .route(ACK_ROUTE, post(ack_handover))
        .route(REMINT_ROUTE, post(remint_shadow::<H, C>))
        .route(
            UPLOAD_BLOB_ROUTE,
            post(upload_blob::<H, C>).layer(DefaultBodyLimit::max(
                knot_record::attachment::MAX_UPLOAD_BYTES as usize + 1024,
            )),
        )
        .layer(DefaultBodyLimit::max(limits))
        .layer(from_fn_with_state(limiter, enforce_pre_auth_limit::<H, C>))
        .with_state(Arc::new(Foster { state }))
}

async fn seed_repo<H: HttpTransport, C: Clock>(
    State(foster): State<Arc<Foster<H, C>>>,
    headers: HeaderMap,
) -> Result<Response, XrpcError> {
    foster.state.legacy_admin_authorize(&headers)?;
    Err(XrpcError::unsupported(SEEDING_OFF))
}

#[derive(Deserialize)]
struct UploadBlobParams {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
}

async fn upload_blob<H: HttpTransport, C: Clock>(
    State(foster): State<Arc<Foster<H, C>>>,
    headers: HeaderMap,
    ValidatedQuery(params): ValidatedQuery<UploadBlobParams>,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let state = &foster.state;
    state.legacy_admin_authorize(&headers)?;
    match state.index.owner_of(&params.repo_did) {
        Resolved::Ready(Some(_)) => {}
        Resolved::Ready(None) => return Err(crate::reads::repo_not_found()),
        Resolved::Warming => return Err(crate::reads::warming()),
    }
    let store = state
        .lfs
        .store()
        .open_internal(&ReadGrant::internal(params.repo_did));
    crate::blobs::store_upload(state, store, &headers, body).await
}

async fn ack_handover() -> Result<Response, XrpcError> {
    Err(XrpcError::unsupported(SEEDING_OFF))
}

async fn remint_shadow<H: HttpTransport, C: Clock>(
    State(foster): State<Arc<Foster<H, C>>>,
    headers: HeaderMap,
) -> Result<Response, XrpcError> {
    foster.state.legacy_admin_authorize(&headers)?;
    Err(XrpcError::unsupported(SEEDING_OFF))
}

pub async fn release_liar<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    liar: &LiarHydrant,
    repo: &RepoDid,
) -> Result<(), String> {
    let signer = state
        .secrets
        .signer(&state.knot_did)
        .map_err(|error| error.to_string())?;
    let method = Nsid::new_static(LIAR_UNMARK_LXM).expect("the unmark nsid is a literal nsid");
    let token = knot_atproto::mint_service_jwt(
        &signer,
        &state.knot_did,
        &liar.audience(),
        &method,
        state.now(),
    );
    let body = serde_json::json!({"dids": [repo.as_str()]})
        .to_string()
        .into_bytes();
    let mut request = HttpRequest::post(liar.unmark_url(), Bytes::from(body));
    let value = HeaderValue::from_str(&format!("Bearer {token}"))
        .map_err(|error| format!("the unmark token wouldn't become a header: {error}"))?;
    request.headers.insert(http::header::AUTHORIZATION, value);
    let response = liar
        .http
        .execute(request)
        .await
        .map_err(|error| format!("the liar hydrant is unreachable: {error}"))?;
    response
        .status
        .is_success()
        .then_some(())
        .ok_or_else(|| format!("the liar hydrant returned {}", response.status))
}
