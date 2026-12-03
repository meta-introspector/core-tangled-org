use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use knot_acl::{Lfs, PushGrant, ReadGrant, RepoLfs, RepoLfsWriter, StillAllowed, Viewer};
use knot_lfs::{
    BATCH_MEDIA_TYPE, BatchAction, BatchActions, BatchObject, BatchObjectError, BatchOperation,
    BatchRequest, BatchResponse, BatchResponseObject, ClaimedSize, LfsError, LfsOid, LfsSize,
    MAX_BATCH_OBJECTS, Pool,
};
use knot_pack::{HaveOids, SocketPeer, WantOids};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, ClonePath, HttpStatus, KnotServiceUrl, RepoDid};
use serde_json::json;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tower::ServiceExt;
use tower_http::services::ServeFile;
use url::Url;

use crate::forks::Upstream;
use crate::{GitTarget, XrpcState};

pub const MAX_BATCH_BYTES: usize = 1024 * 1024;

const IMMUTABLE_CACHE: &str = "public, max-age=31536000, immutable";
const PRIVATE_CACHE: &str = "private, no-store";

const READINESS_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

const PUSH_DENIED: &str = "you aren't authorized to push to this repository";

struct Readiness {
    result: watch::Sender<Option<bool>>,
    probing: Mutex<bool>,
}

pub struct LfsWeb {
    store: Lfs,
    downloads: Arc<Semaphore>,
    readiness: Arc<Readiness>,
}

impl LfsWeb {
    pub fn new(store: Lfs, max_downloads: usize) -> Self {
        let (result, _rx) = watch::channel(None);
        Self {
            store,
            downloads: Arc::new(Semaphore::new(max_downloads)),
            readiness: Arc::new(Readiness {
                result,
                probing: Mutex::new(false),
            }),
        }
    }

    pub async fn ready(&self) -> bool {
        let mut rx = self.readiness.result.subscribe();
        let launch = {
            let mut probing = self.readiness.probing.lock().unwrap();
            match *probing {
                false => {
                    *probing = true;
                    self.readiness.result.send_replace(None);
                    true
                }
                true => false,
            }
        };
        if launch {
            Self::spawn_probe(Arc::clone(&self.readiness), self.store.clone());
        }
        let settled = async {
            match rx.wait_for(Option::is_some).await {
                Ok(seen) => seen.unwrap_or(false),
                Err(_) => false,
            }
        };
        tokio::time::timeout(READINESS_PROBE_TIMEOUT + Duration::from_secs(1), settled)
            .await
            .unwrap_or(false)
    }

    pub(crate) fn open(&self, grant: &ReadGrant) -> RepoLfs {
        self.store.open(grant)
    }

    pub(crate) fn store(&self) -> &Lfs {
        &self.store
    }

    pub(crate) async fn download_permit(&self) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.downloads).acquire_owned().await.ok()
    }

    fn spawn_probe(readiness: Arc<Readiness>, store: Lfs) {
        tokio::spawn(async move {
            let mut guard = ProbeGuard {
                readiness,
                outcome: false,
            };
            let joined = tokio::task::spawn_blocking(move || store.probe_ready()).await;
            let ok = matches!(joined, Ok(Ok(())));
            if !ok {
                tracing::warn!("lfs store readiness probe failed, reporting unready");
            }
            guard.outcome = ok;
        });
    }
}

struct ProbeGuard {
    readiness: Arc<Readiness>,
    outcome: bool,
}

impl Drop for ProbeGuard {
    fn drop(&mut self) {
        *self.readiness.probing.lock().unwrap() = false;
        self.readiness.result.send_replace(Some(self.outcome));
    }
}

pub(crate) fn routes<H: HttpTransport, C: Clock>() -> Router<Arc<XrpcState<H, C>>> {
    let batch = Router::new()
        .route(
            "/{did}/{name}/info/lfs/objects/batch",
            post(batch_named::<H, C>),
        )
        .route("/{did}/info/lfs/objects/batch", post(batch_did::<H, C>))
        .layer(DefaultBodyLimit::max(MAX_BATCH_BYTES));
    let objects = Router::new()
        .route(
            "/{did}/{name}/info/lfs/objects/{oid}",
            get(object_named::<H, C>).put(object_upload_named::<H, C>),
        )
        .route(
            "/{did}/info/lfs/objects/{oid}",
            get(object_did::<H, C>).put(object_upload_did::<H, C>),
        )
        .layer(DefaultBodyLimit::disable());
    batch.merge(objects)
}

fn fail(status: StatusCode, message: &str) -> Response {
    (
        status,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static(BATCH_MEDIA_TYPE),
        )],
        json!({ "message": message }).to_string(),
    )
        .into_response()
}

#[derive(Clone, Copy)]
enum Target<'a> {
    Named(&'a crate::OwnerSegment, &'a crate::RepoNameSegment),
    Did(&'a crate::RepoDidSegment),
}

impl Target<'_> {
    fn path_prefix(self) -> String {
        match self {
            Target::Named(owner, name) => format!("{}/{}", owner.as_str(), name.as_str()),
            Target::Did(did) => did.as_str().to_string(),
        }
    }

    fn did_route(self) -> Option<RepoDid> {
        match self {
            Target::Named(..) => None,
            Target::Did(did) => did.repo_did(),
        }
    }

    async fn git_target<H: HttpTransport, C: Clock>(self, state: &XrpcState<H, C>) -> GitTarget {
        match self {
            Target::Named(owner, name) => {
                let owner = crate::resolve_owner_segment(state, owner).await.ok();
                let path = ClonePath::parse(name.as_str());
                match owner.zip(path) {
                    Some((owner, path)) => state.path_target(&owner, &path),
                    None => GitTarget::Path(None),
                }
            }
            Target::Did(did) => match did.repo_did() {
                Some(did) => GitTarget::Did(did),
                None => GitTarget::Path(None),
            },
        }
    }

    async fn resolve<H: HttpTransport, C: Clock>(
        self,
        state: &XrpcState<H, C>,
        viewer: &Viewer,
    ) -> Result<ReadGrant, crate::XrpcError> {
        match self {
            Target::Named(owner, name) => {
                crate::resolve_repo_named(state, owner, name, viewer).await
            }
            Target::Did(did) => crate::resolve_repo_did(state, did, viewer),
        }
    }
}

// a refused held upload answers what a fresh request would now, index faults included
async fn refused_now<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    target: Target<'_>,
    pusher: &AccountDid,
    viewer: &Viewer,
) -> crate::XrpcError {
    let read = match target.resolve(state, viewer).await {
        Ok(read) => read,
        Err(error) => return error,
    };
    match crate::authorize_push(state, pusher, &read, PUSH_DENIED).await {
        Err(error) => error,
        Ok(_) => crate::reads::warming_for("collaborators"),
    }
}

// anon gets the 401 challenge for a missing repo too so private ones can't be probed
async fn readable_grant<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    target: Target<'_>,
    peer: SocketPeer,
    headers: &HeaderMap,
) -> Result<ReadGrant, Box<Response>> {
    let viewer = state
        .git_reader(
            peer,
            headers,
            &target.git_target(state).await,
            knot_pack::ReadKind::Fetch,
        )
        .await
        .map_err(challenge)?;
    let anonymous = !headers.contains_key(header::AUTHORIZATION);
    target.resolve(state, &viewer).await.map_err(|error| {
        match anonymous && error.status() == StatusCode::NOT_FOUND {
            true => challenge(crate::XrpcError::auth_required(
                knot_pack::PackError::Unauthorized.to_string(),
            )),
            false => challenge(error),
        }
    })
}

async fn pushable_grant<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    target: Target<'_>,
    peer: SocketPeer,
    headers: &HeaderMap,
) -> Result<(PushGrant, Viewer), Box<Response>> {
    let did_route = target.did_route();
    let (actor, viewer) = crate::authenticate_pusher(state, peer, headers, did_route.as_ref())
        .await
        .map_err(challenge)?;
    let read = target.resolve(state, &viewer).await.map_err(challenge)?;
    let pushing = crate::authorize_push(state, &actor, &read, PUSH_DENIED)
        .await
        .map_err(challenge)?;
    Ok((pushing, viewer))
}

#[derive(serde::Deserialize)]
#[serde(transparent)]
struct OidSegment(String);

impl OidSegment {
    fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(serde::Deserialize)]
struct RepoObjectParams {
    did: crate::OwnerSegment,
    name: crate::RepoNameSegment,
    oid: OidSegment,
}

#[derive(serde::Deserialize)]
struct DidObjectParams {
    did: crate::RepoDidSegment,
    oid: OidSegment,
}

async fn batch_named<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    Path(crate::RepoPathParams { did, name }): Path<crate::RepoPathParams>,
    peer: SocketPeer,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    serve_batch(&state, Target::Named(&did, &name), peer, &headers, body).await
}

async fn batch_did<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    Path(did): Path<crate::RepoDidSegment>,
    peer: SocketPeer,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    serve_batch(&state, Target::Did(&did), peer, &headers, body).await
}

async fn serve_batch<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    target: Target<'_>,
    peer: SocketPeer,
    headers: &HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let lfs = &state.lfs;
    let body = match body {
        Ok(body) => body,
        Err(rejection) => return fail(rejection.status(), &rejection.body_text()),
    };
    let request: BatchRequest = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(error) => {
            return fail(
                StatusCode::UNPROCESSABLE_ENTITY,
                &format!("invalid batch request: {error}"),
            );
        }
    };
    if request.objects.len() > MAX_BATCH_OBJECTS {
        return fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            &format!("batch exceeds {MAX_BATCH_OBJECTS} objects"),
        );
    }
    if !request.transfers.is_empty()
        && !request
            .transfers
            .iter()
            .any(knot_lfs::TransferAdapter::is_basic)
    {
        return fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "no mutually supported transfer adapter, this server serves basic",
        );
    }
    if let Some(algo) = &request.hash_algo
        && !algo.is_sha256()
    {
        return fail(
            StatusCode::CONFLICT,
            &format!("unsupported hash algorithm {:?}", algo.as_str()),
        );
    }
    let base = &state.knot_service_url;
    let path_prefix = target.path_prefix();
    let grant = match request.operation {
        BatchOperation::Upload => pushable_grant(state, target, peer, headers)
            .await
            .map(|(pushing, _)| pushing.read().clone()),
        BatchOperation::Download => readable_grant(state, target, peer, headers).await,
    };
    let grant = match grant {
        Ok(grant) => grant,
        Err(response) => return *response,
    };
    let stored = match probe_all(lfs.open(&grant), &request.objects).await {
        Ok(stored) => stored,
        Err(response) => return *response,
    };
    let objects: Result<Vec<BatchResponseObject>, Box<Response>> = request
        .objects
        .iter()
        .zip(stored)
        .map(|(object, stored)| match request.operation {
            BatchOperation::Upload => upload_action(base, &path_prefix, object, stored),
            BatchOperation::Download => downloadable(base, &path_prefix, object, stored),
        })
        .collect();
    let objects = match objects {
        Ok(objects) => objects,
        Err(response) => return *response,
    };
    let response = BatchResponse {
        transfer: knot_lfs::TransferAdapter::Basic,
        objects,
        hash_algo: Some(knot_lfs::HashAlgo::Sha256),
    };
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static(BATCH_MEDIA_TYPE),
        )],
        serde_json::to_string(&response).expect("batch response always serializes"),
    )
        .into_response()
}

fn challenge(error: crate::XrpcError) -> Box<Response> {
    Box::new(match error.status() {
        StatusCode::UNAUTHORIZED => unauthorized(&error.to_string()),
        _ => fail(error.status(), &error.to_string()),
    })
}

fn unauthorized(message: &str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [
            (header::WWW_AUTHENTICATE, crate::BASIC_CHALLENGE),
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static(BATCH_MEDIA_TYPE),
            ),
        ],
        json!({ "message": message }).to_string(),
    )
        .into_response()
}

fn upload_action(
    base: &KnotServiceUrl,
    path_prefix: &str,
    object: &BatchObject,
    present: Option<LfsSize>,
) -> Result<BatchResponseObject, Box<Response>> {
    Ok(match present {
        Some(size) => BatchResponseObject {
            oid: object.oid.clone(),
            size: ClaimedSize::new(size.get()),
            authenticated: Some(true),
            actions: None,
            error: None,
        },
        None => BatchResponseObject {
            oid: object.oid.clone(),
            size: object.size,
            // I know what you're thinking about putting `authenticated: true`,
            // but trust me TM git-lfs thinks
            // "the href already has credentials on it"
            // and omits the Authorization header from the following PUT req.
            // PUT needs auth so the client would 401, re-run the batch,
            // repeat.
            //
            // Having this be `None` makes git-lfs re-send the header it
            // used on the batch-call in the first place.
            authenticated: None,
            actions: Some(BatchActions {
                download: None,
                upload: Some(BatchAction {
                    href: object_href(base, path_prefix, &object.oid)?,
                }),
            }),
            error: None,
        },
    })
}

async fn probe_all(
    store: RepoLfs,
    objects: &[BatchObject],
) -> Result<Vec<Option<LfsSize>>, Box<Response>> {
    let repo = store.repo().clone();
    let oids: Vec<LfsOid> = objects.iter().map(|object| object.oid.clone()).collect();
    tokio::task::spawn_blocking(move || {
        oids.iter()
            .map(|oid| store.probe(Pool::Lfs, oid))
            .collect::<Result<Vec<_>, _>>()
    })
    .await
    .map_err(|_| {
        Box::new(fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store probe failed",
        ))
    })?
    .map_err(|error| {
        tracing::warn!(repo = repo.as_str(), %error, "lfs store probe failed");
        Box::new(fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store probe failed",
        ))
    })
}

fn downloadable(
    base: &KnotServiceUrl,
    path_prefix: &str,
    object: &BatchObject,
    stored: Option<LfsSize>,
) -> Result<BatchResponseObject, Box<Response>> {
    Ok(match stored {
        Some(size) => BatchResponseObject {
            oid: object.oid.clone(),
            size: ClaimedSize::new(size.get()),
            authenticated: Some(true),
            actions: Some(BatchActions {
                download: Some(BatchAction {
                    href: object_href(base, path_prefix, &object.oid)?,
                }),
                upload: None,
            }),
            error: None,
        },
        None => BatchResponseObject {
            oid: object.oid.clone(),
            size: object.size,
            authenticated: None,
            actions: None,
            error: Some(BatchObjectError {
                code: HttpStatus::new(404),
                message: "object not found".to_string(),
            }),
        },
    })
}

fn object_href(
    base: &KnotServiceUrl,
    path_prefix: &str,
    oid: &LfsOid,
) -> Result<Url, Box<Response>> {
    Url::parse(&format!(
        "{}/{path_prefix}/info/lfs/objects/{oid}",
        base.as_str()
    ))
    .map_err(|error| {
        Box::new(fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("cannot derive object href: {error}"),
        ))
    })
}

async fn object_named<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    Path(RepoObjectParams { did, name, oid }): Path<RepoObjectParams>,
    peer: SocketPeer,
    request: Request,
) -> Response {
    serve_object(&state, Target::Named(&did, &name), &oid, peer, request).await
}

async fn object_did<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    Path(DidObjectParams { did, oid }): Path<DidObjectParams>,
    peer: SocketPeer,
    request: Request,
) -> Response {
    serve_object(&state, Target::Did(&did), &oid, peer, request).await
}

async fn serve_object<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    target: Target<'_>,
    oid_raw: &OidSegment,
    peer: SocketPeer,
    mut request: Request,
) -> Response {
    let lfs = &state.lfs;
    let Ok(oid) = LfsOid::new(oid_raw.as_str()) else {
        return fail(StatusCode::NOT_FOUND, "object not found");
    };
    let grant = match readable_grant(state, target, peer, request.headers()).await {
        Ok(grant) => grant,
        Err(response) => return *response,
    };
    let repo = grant.repo();
    let located = {
        let store = lfs.open(&grant);
        let oid = oid.clone();
        tokio::task::spawn_blocking(move || store.object_file(Pool::Lfs, &oid)).await
    };
    let (size, path) = match located {
        Ok(Ok(Some((size, path)))) => (size, path),
        Ok(Ok(None)) => return fail(StatusCode::NOT_FOUND, "object not found"),
        Ok(Err(error)) => {
            tracing::warn!(repo = repo.as_str(), oid = oid.as_str(), %error, "lfs store read failed");
            return fail(StatusCode::INTERNAL_SERVER_ERROR, "store read failed");
        }
        Err(_) => return fail(StatusCode::INTERNAL_SERVER_ERROR, "store read failed"),
    };
    let cache = cache_control(state, repo);
    let etag = format!("\"{oid}\"");
    if crate::reads::etag_matches(request.headers(), &etag) {
        return not_modified(&etag, cache);
    }
    crate::reads::reconcile_if_range(&mut request, &etag, None);
    let Some(permit) = lfs.download_permit().await else {
        return fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "server is shutting down, retry shortly",
        );
    };
    let served = ServeFile::new(path)
        .oneshot(request)
        .await
        .map(|response| response.map(Body::new));
    let mut response = match served {
        Ok(response) => response,
        Err(error) => match error {},
    };
    tracing::info!(
        repo = repo.as_str(),
        oid = oid.as_str(),
        size = size.get(),
        status = response.status().as_u16(),
        "lfs object served over http"
    );
    if response.status().is_success() {
        let headers = response.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        );
        headers.insert(header::CACHE_CONTROL, cache);
        if let Ok(value) = HeaderValue::from_str(&etag) {
            headers.insert(header::ETAG, value);
        }
    }
    response.map(|body| PermitBody::wrap(body, permit))
}

async fn object_upload_named<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    Path(RepoObjectParams { did, name, oid }): Path<RepoObjectParams>,
    peer: SocketPeer,
    request: Request,
) -> Response {
    serve_object_upload(&state, Target::Named(&did, &name), &oid, peer, request).await
}

async fn object_upload_did<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    Path(DidObjectParams { did, oid }): Path<DidObjectParams>,
    peer: SocketPeer,
    request: Request,
) -> Response {
    serve_object_upload(&state, Target::Did(&did), &oid, peer, request).await
}

async fn serve_object_upload<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    target: Target<'_>,
    oid_raw: &OidSegment,
    peer: SocketPeer,
    request: Request,
) -> Response {
    let lfs = &state.lfs;
    let Ok(oid) = LfsOid::new(oid_raw.as_str()) else {
        return fail(StatusCode::NOT_FOUND, "object not found");
    };
    let (pushing, viewer) = match pushable_grant(state, target, peer, request.headers()).await {
        Ok(granted) => granted,
        Err(response) => return *response,
    };
    let repo = &pushing.repo().clone();
    let pusher = pushing.pusher().clone();
    let Some(size) = content_length(request.headers()) else {
        return fail(
            StatusCode::LENGTH_REQUIRED,
            "content-length is required for an lfs object upload",
        );
    };
    let live = Arc::clone(state);
    let store = lfs
        .store()
        .open_for_push(&pushing)
        .rechecking(Arc::new(move || {
            let acl = knot_acl::KnotAcl::new(&live.admins, live.admission, &live.index);
            knot_acl::still_pushes(&acl, &live.index, &pushing).lfs()
        }));
    let permit = match store.admit(size) {
        Ok(permit) => permit,
        Err(error) => return store_fault(repo, &oid, error),
    };
    let object = oid.clone();
    let landed = {
        use futures::TryStreamExt;
        let reader = tokio_util::io::StreamReader::new(
            request
                .into_body()
                .into_data_stream()
                .map_err(std::io::Error::other),
        );
        tokio::task::spawn_blocking(move || {
            let mut body = tokio_util::io::SyncIoBridge::new(reader);
            let outcome = store.put(Pool::Lfs, &object, size, &mut body);
            drop(permit);
            outcome
        })
        .await
    };
    match landed {
        Ok(Ok(())) => {
            tracing::info!(
                repo = repo.as_str(),
                oid = oid.as_str(),
                size = size.get(),
                "lfs object stored over http"
            );
            StatusCode::OK.into_response()
        }
        Ok(Err(refused)) if refused.refuses_session() => {
            tracing::warn!(
                repo = repo.as_str(),
                oid = oid.as_str(),
                %refused,
                "lfs upload refused while it was held"
            );
            *challenge(refused_now(state, target, &pusher, &viewer).await)
        }
        Ok(Err(error)) => store_fault(repo, &oid, error),
        Err(_) => fail(StatusCode::INTERNAL_SERVER_ERROR, "upload task died"),
    }
}

fn content_length(headers: &HeaderMap) -> Option<ClaimedSize> {
    headers
        .get(header::CONTENT_LENGTH)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(ClaimedSize::new)
}

fn store_fault(repo: &RepoDid, oid: &LfsOid, error: LfsError) -> Response {
    let status = match &error {
        LfsError::HashMismatch { .. } | LfsError::SizeMismatch { .. } => {
            StatusCode::UNPROCESSABLE_ENTITY
        }
        LfsError::SizeLimitExceeded { .. } => StatusCode::PAYLOAD_TOO_LARGE,
        LfsError::FreeSpaceDenied { .. } => StatusCode::INSUFFICIENT_STORAGE,
        LfsError::BodyRead { .. } => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    if status.is_server_error() {
        tracing::warn!(repo = repo.as_str(), oid = oid.as_str(), %error, "lfs object upload failed");
    }
    fail(status, &error.to_string())
}

fn cache_control<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
) -> HeaderValue {
    if knot_acl::publicly_readable(&state.index, repo) {
        HeaderValue::from_static(IMMUTABLE_CACHE)
    } else {
        HeaderValue::from_static(PRIVATE_CACHE)
    }
}

fn not_modified(etag: &str, cache: HeaderValue) -> Response {
    let mut response = StatusCode::NOT_MODIFIED.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, cache);
    if let Ok(value) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, value);
    }
    response
}

pub(crate) fn mirror_fork_objects<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    upstream: Upstream,
    fork: PushGrant,
    still_allowed: StillAllowed,
    wants: WantOids,
    haves: HaveOids,
) -> futures::future::BoxFuture<'static, Result<Vec<LfsOid>, crate::XrpcError>> {
    Box::pin(mirror_fork_objects_inner(
        state,
        upstream,
        fork,
        still_allowed,
        wants,
        haves,
    ))
}

async fn mirror_fork_objects_inner<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    upstream: Upstream,
    grant: PushGrant,
    still_allowed: StillAllowed,
    wants: WantOids,
    haves: HaveOids,
) -> Result<Vec<LfsOid>, crate::XrpcError> {
    let state = &state;
    let upstream = &upstream;
    let fork = grant.repo();
    let lfs = &state.lfs;
    let store = lfs.open(grant.read());
    let writer = lfs.store().open_for_push(&grant).rechecking(still_allowed);

    let needed = {
        let repos = state.repos.clone();
        let opening = grant.read().clone();
        let store = store.clone();
        tokio::task::spawn_blocking(move || -> Result<Vec<(LfsOid, ClaimedSize)>, String> {
            let repo = repos.open(&opening).map_err(|error| error.to_string())?;
            knot_lfs::scan_pointers(
                &repo,
                knot_git::Wants::new(wants.as_slice()),
                knot_git::Haves::new(haves.as_slice()),
            )
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|(oid, size)| match store.probe(Pool::Lfs, &oid) {
                Ok(None) => Ok(Some((oid, size))),
                Ok(Some(_)) => Ok(None),
                Err(fault) => Err(fault.to_string()),
            })
            .filter_map(Result::transpose)
            .collect()
        })
        .await
    };
    let needed = match needed {
        Ok(Ok(needed)) => needed,
        Ok(Err(fault)) => {
            tracing::warn!(
                repo = fork.as_str(),
                fault,
                "lfs pointer scan failed on fork"
            );
            return Err(crate::XrpcError::internal("lfs pointer scan failed"));
        }
        Err(_) => {
            return Err(crate::XrpcError::internal("lfs pointer scan task died"));
        }
    };
    if needed.is_empty() {
        return Ok(Vec::new());
    }

    let missing = match upstream {
        Upstream::Local(hosted, _) => {
            let source = lfs.open(hosted);
            let store = writer.clone();
            tokio::task::spawn_blocking(move || {
                needed
                    .into_iter()
                    .filter_map(|(oid, size)| {
                        let copied = store.admit(size).and_then(|_permit| {
                            source
                                .read(Pool::Lfs, &oid)
                                .and_then(|mut body| store.put(Pool::Lfs, &oid, size, &mut body))
                        });
                        match copied {
                            Ok(()) => None,
                            Err(fault) => {
                                tracing::warn!(
                                    source = source.repo().as_str(),
                                    oid = oid.as_str(),
                                    %fault,
                                    "lfs fork copy skipped an object"
                                );
                                Some(oid)
                            }
                        }
                    })
                    .collect()
            })
            .await
            .map_err(|_| crate::XrpcError::internal("lfs fork copy task died"))?
        }
        Upstream::Remote(url, link) => match remote_batch_url(url, link.is_none()) {
            Some(batch_url) => {
                let http = link.as_ref().map_or_else(
                    || Arc::clone(&state.git_http),
                    |link| link.transport(Arc::clone(&state.git_http)),
                );
                use futures::StreamExt;
                let chunks: Vec<Vec<(LfsOid, ClaimedSize)>> = needed
                    .chunks(REMOTE_BATCH_CHUNK)
                    .map(<[(LfsOid, ClaimedSize)]>::to_vec)
                    .collect();
                futures::stream::iter(chunks)
                    .then(|chunk| {
                        fetch_remote_chunk(
                            Arc::clone(&http),
                            writer.clone(),
                            batch_url.clone(),
                            chunk,
                        )
                    })
                    .concat()
                    .await
            }
            None => needed.into_iter().map(|(oid, _)| oid).collect(),
        },
    };
    if !missing.is_empty() {
        tracing::warn!(
            repo = fork.as_str(),
            count = missing.len(),
            "fork upstream couldn't serve every referenced lfs object"
        );
    }
    Ok(missing)
}

const REMOTE_BATCH_CHUNK: usize = 100;

fn remote_batch_url(origin: &Url, add_git_suffix: bool) -> Option<Url> {
    let mut origin = origin.clone();
    origin.set_query(None);
    origin.set_fragment(None);
    let base = origin.as_str().trim_end_matches('/');
    // on other hosts /repo and /repo.git can be different repos. only add .git when asked
    let base = match !add_git_suffix || base.ends_with(".git") {
        true => base.to_string(),
        false => format!("{base}.git"),
    };
    Url::parse(&format!("{base}/info/lfs/objects/batch")).ok()
}

async fn fetch_remote_chunk(
    http: Arc<dyn HttpTransport>,
    fork: RepoLfsWriter,
    batch_url: Url,
    chunk: Vec<(LfsOid, ClaimedSize)>,
) -> Vec<LfsOid> {
    use futures::StreamExt;
    let all_missing = || chunk.iter().map(|(oid, _)| oid.clone()).collect::<Vec<_>>();
    let request_body = BatchRequest {
        operation: BatchOperation::Download,
        transfers: vec![knot_lfs::TransferAdapter::Basic],
        reference: None,
        objects: chunk
            .iter()
            .map(|(oid, size)| knot_lfs::BatchObject {
                oid: oid.clone(),
                size: *size,
            })
            .collect(),
        hash_algo: Some(knot_lfs::HashAlgo::Sha256),
    };
    let body = match serde_json::to_vec(&request_body) {
        Ok(body) => body,
        Err(_) => return all_missing(),
    };
    let mut request = knot_runtime::HttpRequest::post(batch_url.clone(), body.into());
    request.headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(BATCH_MEDIA_TYPE),
    );
    request
        .headers
        .insert(header::ACCEPT, HeaderValue::from_static(BATCH_MEDIA_TYPE));
    let response = match http.execute(request).await {
        Ok(response) if response.status.is_success() => response,
        Ok(response) => {
            tracing::warn!(
                url = batch_url.as_str(),
                status = response.status.as_u16(),
                "upstream lfs batch refused"
            );
            return all_missing();
        }
        Err(fault) => {
            tracing::warn!(url = batch_url.as_str(), %fault, "upstream lfs batch failed");
            return all_missing();
        }
    };
    let parsed: BatchResponse = match serde_json::from_slice(&response.body) {
        Ok(parsed) => parsed,
        Err(_) => {
            tracing::warn!(url = batch_url.as_str(), "upstream lfs batch unparsable");
            return all_missing();
        }
    };
    let declared: BTreeMap<LfsOid, ClaimedSize> = chunk.into_iter().collect();
    let unanswered = unanswered_oids(&declared, &parsed.objects);
    let tagged: Vec<(BatchResponseObject, ClaimedSize)> = parsed
        .objects
        .into_iter()
        .filter_map(|object| {
            declared
                .get(&object.oid)
                .copied()
                .map(|size| (object, size))
        })
        .collect();
    let failed: Vec<LfsOid> = futures::stream::iter(tagged)
        .then(|(object, size)| fetch_remote_object(Arc::clone(&http), fork.clone(), object, size))
        .filter_map(std::future::ready)
        .collect()
        .await;
    unanswered.into_iter().chain(failed).collect()
}

fn unanswered_oids(
    declared: &BTreeMap<LfsOid, ClaimedSize>,
    answered: &[BatchResponseObject],
) -> Vec<LfsOid> {
    let answered: BTreeSet<&LfsOid> = answered.iter().map(|object| &object.oid).collect();
    declared
        .keys()
        .filter(|oid| !answered.contains(oid))
        .cloned()
        .collect()
}

fn href_is_fetchable(url: &Url) -> bool {
    let scheme_ok = matches!(url.scheme(), "http" | "https");
    let host_ok = match url.host() {
        Some(url::Host::Ipv4(ip)) => !knot_runtime::is_blocked_ip(ip.into()),
        Some(url::Host::Ipv6(ip)) => !knot_runtime::is_blocked_ip(ip.into()),
        Some(url::Host::Domain(_)) => true,
        None => false,
    };
    scheme_ok && host_ok && !crate::git_credentials::has_userinfo(url)
}

async fn fetch_remote_object(
    http: Arc<dyn HttpTransport>,
    fork: RepoLfsWriter,
    object: BatchResponseObject,
    declared: ClaimedSize,
) -> Option<LfsOid> {
    let Some(action) = object.actions.and_then(|actions| actions.download) else {
        return Some(object.oid);
    };
    if !href_is_fetchable(&action.href) {
        tracing::warn!(
            oid = object.oid.as_str(),
            "lfs fork download href isn't a public http target"
        );
        return Some(object.oid);
    }
    let permit = match fork.admit(declared) {
        Ok(permit) => permit,
        Err(fault) => {
            tracing::warn!(oid = object.oid.as_str(), %fault, "lfs fork download refused by admission");
            return Some(object.oid);
        }
    };
    let streamed = match http
        .execute_streamed(knot_runtime::HttpRequest::get(action.href))
        .await
    {
        Ok(streamed) if streamed.status.is_success() => streamed,
        _ => return Some(object.oid),
    };
    let landed = {
        use futures::TryStreamExt;
        let reader =
            tokio_util::io::StreamReader::new(streamed.body.map_err(std::io::Error::other));
        let oid = object.oid.clone();
        tokio::task::spawn_blocking(move || {
            let mut body = tokio_util::io::SyncIoBridge::new(reader);
            let outcome = fork.put(Pool::Lfs, &oid, declared, &mut body);
            drop(permit);
            outcome
        })
        .await
    };
    match landed {
        Ok(Ok(())) => None,
        Ok(Err(fault)) => {
            tracing::warn!(oid = object.oid.as_str(), %fault, "lfs fork download failed");
            Some(object.oid)
        }
        Err(_) => Some(object.oid),
    }
}

pub(crate) struct PermitBody {
    body: Body,
    _permit: OwnedSemaphorePermit,
}

impl PermitBody {
    pub(crate) fn wrap(body: Body, permit: OwnedSemaphorePermit) -> Body {
        Body::new(Self {
            body,
            _permit: permit,
        })
    }
}

impl http_body::Body for PermitBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        std::pin::Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.body.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_remote_batch_endpoint_matches_git_lfs_derivation() {
        let plain = Url::parse("https://nel.pet/did:web:witchcraft.systems/anemone").unwrap();
        assert_eq!(
            remote_batch_url(&plain, true).unwrap().as_str(),
            "https://nel.pet/did:web:witchcraft.systems/anemone.git/info/lfs/objects/batch"
        );
        assert_eq!(
            remote_batch_url(&plain, false).unwrap().as_str(),
            "https://nel.pet/did:web:witchcraft.systems/anemone/info/lfs/objects/batch"
        );
        let suffixed = Url::parse("https://nel.pet/did:plc:cuttle.git").unwrap();
        assert_eq!(
            remote_batch_url(&suffixed, true).unwrap().as_str(),
            "https://nel.pet/did:plc:cuttle.git/info/lfs/objects/batch"
        );
        let trailing = Url::parse("https://nel.pet/did:plc:cuttle/").unwrap();
        assert_eq!(
            remote_batch_url(&trailing, true).unwrap().as_str(),
            "https://nel.pet/did:plc:cuttle.git/info/lfs/objects/batch"
        );
        let decorated = Url::parse("https://nel.pet/did:plc:cuttle?ref=main#readme").unwrap();
        assert_eq!(
            remote_batch_url(&decorated, true).unwrap().as_str(),
            "https://nel.pet/did:plc:cuttle.git/info/lfs/objects/batch"
        );
    }

    #[test]
    fn oids_absent_from_upstream_batch_count_as_missing() {
        let stored = LfsOid::from_digest(knot_types::Sha256Digest::hash(b"stored"));
        let ignored = LfsOid::from_digest(knot_types::Sha256Digest::hash(b"ignored"));
        let declared: BTreeMap<LfsOid, ClaimedSize> = [
            (stored.clone(), ClaimedSize::new(4)),
            (ignored.clone(), ClaimedSize::new(7)),
        ]
        .into_iter()
        .collect();
        let answered = vec![BatchResponseObject {
            oid: stored,
            size: ClaimedSize::new(4),
            authenticated: None,
            actions: None,
            error: None,
        }];
        assert_eq!(unanswered_oids(&declared, &answered), vec![ignored.clone()]);
        assert_eq!(
            unanswered_oids(&declared, &[]).len(),
            2,
            "an empty upstream response must leave every oid missing"
        );
    }

    #[test]
    fn a_stale_if_range_drops_the_range_for_a_full_response() {
        use axum::http::Request as HttpRequest;
        let etag = "\"6c17f2007cbe934aee6e309b28b2fba3c119d98be6ea4156da3aa3173456ad16\"";

        let mut matching = HttpRequest::builder()
            .header(header::IF_RANGE, etag)
            .header(header::RANGE, "bytes=0-9")
            .body(Body::empty())
            .unwrap();
        crate::reads::reconcile_if_range(&mut matching, etag, None);
        assert!(matching.headers().get(header::IF_RANGE).is_none());
        assert!(
            matching.headers().get(header::RANGE).is_some(),
            "a matching validator keeps the range for a 206"
        );

        let mut stale = HttpRequest::builder()
            .header(header::IF_RANGE, "\"stale\"")
            .header(header::RANGE, "bytes=0-9")
            .body(Body::empty())
            .unwrap();
        crate::reads::reconcile_if_range(&mut stale, etag, None);
        assert!(stale.headers().get(header::IF_RANGE).is_none());
        assert!(
            stale.headers().get(header::RANGE).is_none(),
            "a stale validator drops the range so the client gets the whole object"
        );
    }

    #[test]
    fn revalidation_matches_the_oid_etag() {
        let etag = "\"6c17f2007cbe934aee6e309b28b2fba3c119d98be6ea4156da3aa3173456ad16\"";
        let holds = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::IF_NONE_MATCH, HeaderValue::from_str(value).unwrap());
            crate::reads::etag_matches(&headers, etag)
        };
        assert!(holds(etag));
        assert!(holds(&format!("W/{etag}")));
        assert!(holds(&format!("\"other\", {etag}")));
        assert!(holds("*"));
        assert!(!holds("\"other\""));
        let absent = HeaderMap::new();
        assert!(!crate::reads::etag_matches(&absent, etag));
    }
}
