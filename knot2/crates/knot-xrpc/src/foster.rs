use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::middleware::from_fn_with_state;
use axum::response::Response;
use axum::routing::post;
use http::{HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};

use knot_acl::{ReadGrant, Repos};
use knot_cob::{CobHome, CobStore};
use knot_cobs::{Registry, RepoRef, RepoRegistryCob, deregister_repo};
use knot_index::Resolved;
use knot_runtime::{Clock, HttpLimits, HttpRequest, HttpTransport, ReqwestHttp};
use knot_storage::{RepoKv as _, RepoKvKey};
use knot_types::{CobId, Nsid, RepoDid, ServiceDid};
use url::Url;

use crate::XrpcState;
use crate::error::XrpcError;
use crate::query::ValidatedQuery;
use crate::{enforce_pre_auth_limit, run_blocking};

pub const SEED_ROUTE: &str = "/xrpc/org.tangled.temp.server.seedRepo";
pub const UPLOAD_BLOB_ROUTE: &str = "/xrpc/org.tangled.temp.server.uploadBlob";
pub const ACK_ROUTE: &str = "/xrpc/org.tangled.temp.server.ackHandover";
pub const REMINT_ROUTE: &str = "/xrpc/org.tangled.temp.server.reMintShadow";

const SEEDING_OFF: &str = "fostering is off while this knot moves to its new record store";

const LIAR_UNMARK_PATH: &str = "/xrpc/org.tangled.foster.adminUnmarkLiarAccount";
const LIAR_UNMARK_LXM: &str = "org.tangled.foster.adminUnmarkLiarAccount";
const LIAR_UNMARK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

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
    match state.index.is_fostered(&params.repo_did) {
        Resolved::Ready(true) => {}
        Resolved::Ready(false) => return Err(crate::reads::repo_not_found()),
        Resolved::Warming => return Err(warming()),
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

fn with_registry<T>(
    repos: &Repos,
    knot: &knot_types::KnotId,
    f: impl FnOnce(&CobStore, CobId, &Registry) -> Result<T, XrpcError>,
) -> Result<Option<T>, XrpcError> {
    let meta = repos.open_meta(knot)?;
    let store = CobStore::new(&meta);
    let Some(object) = crate::repos::registry_object(&store)? else {
        return Ok(None);
    };
    let (registry, _) = store.materialize::<RepoRegistryCob>(object)?;
    f(&store, object, &registry).map(Some)
}

fn warming() -> XrpcError {
    XrpcError::warming(
        "registry projection is still getting warmed by lewis' comforting hands, please retry shortly",
    )
}

async fn remint_shadow<H: HttpTransport, C: Clock>(
    State(foster): State<Arc<Foster<H, C>>>,
    headers: HeaderMap,
) -> Result<Response, XrpcError> {
    foster.state.legacy_admin_authorize(&headers)?;
    Err(XrpcError::unsupported(SEEDING_OFF))
}

pub async fn run_retire_gc<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    shutdown: tokio_util::sync::CancellationToken,
    liar: Option<LiarHydrant>,
) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let _first = tick.tick().await;
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = tick.tick() => gc_tick(&state, &liar).await,
        }
    }
}

pub async fn gc_tick<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    liar: &Option<LiarHydrant>,
) {
    let now = state.now();
    const RETIRE_GRACE_SECS: u64 = 3_600;
    let (repos, knot) = (state.repos.clone(), state.knot_did.clone());
    let candidates = run_blocking(move || {
        with_registry(&repos, &knot, |_, _, registry| {
            Ok(registry
                .records()
                .filter_map(|(repo, record)| {
                    record.retired_at.and_then(|at| {
                        u64::try_from(now.get().saturating_sub(at.get()))
                            .is_ok_and(|age| age >= RETIRE_GRACE_SECS)
                            .then(|| repo.clone())
                    })
                })
                .collect::<Vec<_>>())
        })
    })
    .await
    .unwrap_or_else(|error: XrpcError| {
        tracing::error!(%error, "retire GC couldn't read the registry");
        None
    })
    .unwrap_or_default();
    for repo in candidates {
        if let Some(liar) = liar
            && !liar_released(state, liar, &repo).await
        {
            continue;
        }
        if let Err(error) = gc_repo(state, &repo).await {
            tracing::error!(repo = %repo, %error, "retire GC couldn't remove the shadow");
        }
    }
}

async fn liar_released<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    liar: &LiarHydrant,
    repo: &RepoDid,
) -> bool {
    if state
        .repo_kv(&ReadGrant::internal(repo.clone()))
        .is_ok_and(|kv| crate::has(&kv, RepoKvKey::HandoverUnmarked))
    {
        return true;
    }
    match tokio::time::timeout(LIAR_UNMARK_TIMEOUT, release_liar(state, liar, repo)).await {
        Ok(Ok(())) => {
            if let Ok(kv) = state.repo_kv(&ReadGrant::internal(repo.clone()))
                && let Err(error) = kv.put(RepoKvKey::HandoverUnmarked, b"")
            {
                tracing::warn!(
                    repo = %repo,
                    %error,
                    "the liar release marker wouldn't write, so the next sweep asks the liar hydrant again"
                );
            }
            true
        }
        Ok(Err(error)) => {
            tracing::warn!(
                repo = %repo,
                %error,
                "the liar hydrant refused the unmark, so this shadow outlives its grace window"
            );
            false
        }
        Err(_) => {
            tracing::warn!(
                repo = %repo,
                "the liar hydrant unmark timed out, so this shadow outlives its grace window"
            );
            false
        }
    }
}

async fn release_liar<H: HttpTransport, C: Clock>(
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

async fn gc_repo<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) -> Result<(), XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let (repos, knot) = (state.repos.clone(), state.knot_did.clone());
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let lfs_store = state.lfs.store().clone();
    let deleted = repo.clone();
    let home = CobHome::from(&state.knot_did);
    let now = state.now();
    run_blocking(move || {
        let _repo_guard = cob_locks.repo(&deleted);
        let _meta_guard = cob_locks.meta();
        with_registry(&repos, &knot, |store, object, registry| {
            let record = registry
                .record_of(&deleted)
                .ok_or_else(|| XrpcError::not_found("the repo isn't registered on this knot"))?;
            let target = RepoRef {
                owner: record.owner.clone(),
                rkey: record.rkey.clone(),
            };
            repos
                .remove(&deleted)
                .map_err(|error| XrpcError::internal(format!("repo {deleted} couldn't be removed from disk, so it stays registered for the next sweep: {error}")))?;
            deregister_repo(store, &home, object, target, deleted.clone(), &signer, now)?;
            index.refresh_registry().map_err(|error| {
                XrpcError::internal(format!(
                    "repo {deleted} was deregistered but registry projection refresh failed: {error}"
                ))
            })?;
            if let Err(error) = lfs_store.remove(&deleted) {
                tracing::warn!(
                    repo = %deleted,
                    %error,
                    "lfs prefix removal on retire GC failed, orphan sweep will reclaim"
                );
            }
            Ok(())
        })?
        .ok_or_else(|| XrpcError::not_found("no git repos registered on this knot"))
    })
    .await
}
