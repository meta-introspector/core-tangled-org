use std::future::Future;
use std::io::Read;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use futures::TryStreamExt;
use knot_acl::{PushGrant, ReadGrant, Viewer};
use knot_messages::{ErrorKey, HttpMessages};
use knot_pack::{PackError, PackReceiver, ReceivedPack, RepoTarget, SocketPeer};
use knot_receive::{Landed, Push, land};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{ActorId, ObjectFormat, RepoDid};
use tokio_util::io::{StreamReader, SyncIoBridge};

use crate::{XrpcError, XrpcState, authenticate_pusher, authorize_push, run_blocking};

const READ_CHUNK: usize = 64 * 1024;
const ADVERTISEMENT: &str = "application/x-git-receive-pack-advertisement";
const RESULT: &str = "application/x-git-receive-pack-result";

pub(crate) fn routes<H: HttpTransport, C: Clock>() -> Router<Arc<XrpcState<H, C>>> {
    Router::new()
        .route(
            "/{did}/{name}/git-receive-pack",
            post(receive_named::<H, C>),
        )
        .route("/{did}/git-receive-pack", post(receive_did::<H, C>))
        .layer(DefaultBodyLimit::disable())
}

pub fn advertiser<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
) -> Arc<dyn knot_pack::ReceiveAdvertiser> {
    Arc::new(ReceiveGate { state })
}

struct ReceiveGate<H, C> {
    state: Arc<XrpcState<H, C>>,
}

impl<H: HttpTransport, C: Clock> knot_pack::ReceiveAdvertiser for ReceiveGate<H, C> {
    fn advertise(
        &self,
        target: RepoTarget,
        peer: SocketPeer,
        headers: HeaderMap,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + '_>> {
        Box::pin(async move { serve_advertisement(&self.state, target, peer, &headers).await })
    }
}

async fn serve_advertisement<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    target: RepoTarget,
    peer: SocketPeer,
    headers: &HeaderMap,
) -> Response {
    let did_route = match &target {
        RepoTarget::Did(did) => Some(did.clone()),
        RepoTarget::OwnerPath(..) => None,
    };
    let resolve = |viewer: Viewer| async move { resolve_target(state, &target, &viewer) };
    let pushed = authorized_pusher(state, peer, headers, did_route.as_ref(), resolve).await;
    let (pushing, _) = match pushed {
        Ok(authorized) => authorized,
        Err(response) => return *response,
    };
    let repos = state.repos.clone();
    let missing = state.catalog.http.repo_not_found.text();
    let advert = run_blocking(move || {
        let repo = repos
            .open(pushing.read())
            .map_err(|_| XrpcError::not_found(missing))?;
        knot_pack::advertise_receive(&repo).map_err(map_pack)
    })
    .await;
    match advert {
        Ok(body) => git_response(ADVERTISEMENT, body),
        Err(error) => error.into_response(),
    }
}

fn resolve_target<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    target: &RepoTarget,
    viewer: &Viewer,
) -> Result<ReadGrant, XrpcError> {
    crate::git_grant(match target {
        RepoTarget::Did(did) => knot_acl::read_grant(&state.index, did.clone(), viewer),
        RepoTarget::OwnerPath(owner, path) => {
            knot_acl::read_grant_by_path(&state.index, owner, path, viewer)
        }
    })
}

async fn receive_named<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    Path(crate::RepoPathParams { did, name }): Path<crate::RepoPathParams>,
    peer: SocketPeer,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let resolve = |viewer: Viewer| {
        let state = &state;
        let (did, name) = (&did, &name);
        async move { crate::resolve_repo_named(state, did, name, &viewer).await }
    };
    let authorized = match authorized_pusher(&state, peer, &headers, None, resolve).await {
        Ok(authorized) => authorized,
        Err(response) => return *response,
    };
    serve_receive(&state, authorized, body).await
}

async fn receive_did<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    Path(did): Path<crate::RepoDidSegment>,
    peer: SocketPeer,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let resolve = |viewer: Viewer| {
        let (state, did) = (&state, &did);
        async move { crate::resolve_repo_did(state, did, &viewer) }
    };
    let did_route = did.repo_did();
    let authorized =
        match authorized_pusher(&state, peer, &headers, did_route.as_ref(), resolve).await {
            Ok(authorized) => authorized,
            Err(response) => return *response,
        };
    serve_receive(&state, authorized, body).await
}

async fn serve_receive<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    (pushing, viewer): (PushGrant, Viewer),
    body: Body,
) -> Response {
    let knot_actor = match state.secrets.public_key(&state.knot_did) {
        Ok(public) => ActorId::from_secp256k1(public.as_bytes()),
        Err(error) => return XrpcError::from(error).into_response(),
    };

    let format = {
        let repos = state.repos.clone();
        let target = pushing.read().clone();
        let missing = state.catalog.http.repo_not_found.text();
        match run_blocking(move || {
            repos
                .open(&target)
                .map(|repo| repo.object_format())
                .map_err(|_| XrpcError::not_found(missing))
        })
        .await
        {
            Ok(format) => format,
            Err(error) => return error.into_response(),
        }
    };

    let _receive_permit = state.slots.receive.acquire().await;

    let received = {
        let scratch = state.repos.scratch_dir().to_path_buf();
        let limits = state.pack_limits;
        let limit = state.byte_limits.pack;
        let catalog = Arc::clone(&state.catalog);
        let reader = StreamReader::new(body.into_data_stream().map_err(std::io::Error::other));
        run_blocking(move || {
            drain_pack(
                SyncIoBridge::new(reader),
                &scratch,
                limit,
                limits,
                format,
                &catalog.http,
            )
        })
        .await
    };
    let received = match received {
        Ok(received) => received,
        Err(error) => return error.into_response(),
    };
    if received.is_empty() {
        return git_response(RESULT, Vec::new());
    }

    let live = Arc::clone(state);
    let landed = land(Push {
        repos: &state.repos,
        grant: &pushing,
        still_pushes: Arc::new(move |grant: &PushGrant| {
            let acl = knot_acl::KnotAcl::new(&live.admins, live.admission, &live.index);
            knot_acl::still_pushes(&acl, &live.index, grant)
        }),
        received,
        limits: state.pack_limits,
        knot_actor,
        index: &state.index,
        atproto: &state.atproto,
        resolve_slots: &state.slots.resolve,
        appview: &state.appview,
        maintenance: &state.maintenance,
        hostname: &state.knot_hostname,
        catalog: Arc::clone(&state.catalog),
        ref_surface: Some(Arc::new(crate::RefProjection {
            state: Arc::clone(state),
        })),
    })
    .await;
    match landed {
        Ok(Landed::Report(framed)) => git_response(RESULT, framed),
        Ok(Landed::Refused(recheck)) => {
            tracing::warn!(
                repo = pushing.repo().as_str(),
                ?recheck,
                "HTTP push refused while it was held"
            );
            refused_now(state, &pushing, &viewer).await.into_response()
        }
        Err(error) => {
            tracing::warn!(repo = pushing.repo().as_str(), %error, "HTTP receive-pack failed");
            error.into_response()
        }
    }
}

// a refused held push answers what a fresh request would now, index faults included
async fn refused_now<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    pushing: &PushGrant,
    viewer: &Viewer,
) -> XrpcError {
    let target = RepoTarget::Did(pushing.repo().clone());
    let read = match resolve_target(state, &target, viewer) {
        Ok(read) => read,
        Err(error) => return error,
    };
    let denied = state.catalog.http.push_denied.text();
    match crate::authorize_push(state, pushing.pusher(), &read, &denied).await {
        Err(error) => error,
        Ok(_) => crate::reads::warming_for("collaborators"),
    }
}

fn drain_pack<R: Read>(
    mut reader: R,
    scratch: &std::path::Path,
    limit: knot_pack::MaxWireBytes,
    limits: knot_pack::PackLimits,
    format: ObjectFormat,
    messages: &HttpMessages,
) -> Result<ReceivedPack, XrpcError> {
    let mut receiver = PackReceiver::new(scratch, limit, limits, format.kind())
        .map_err(|error| XrpcError::internal(format!("Receive staging failed: {error}")))?;
    let mut buffer = [0u8; READ_CHUNK];
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| XrpcError::invalid_request(format!("Receive read error: {error}")))?;
        if read == 0 {
            break;
        }
        if receiver
            .write(&buffer[..read])
            .map_err(|error| map_receive_read(error, messages))?
        {
            break;
        }
    }
    receiver
        .finish()
        .map_err(|error| map_receive_read(error, messages))
}

async fn authorized_pusher<H, C, F>(
    state: &Arc<XrpcState<H, C>>,
    peer: SocketPeer,
    headers: &HeaderMap,
    did_route: Option<&RepoDid>,
    resolve: impl FnOnce(Viewer) -> F,
) -> Result<(PushGrant, Viewer), Box<Response>>
where
    H: HttpTransport,
    C: Clock,
    F: Future<Output = Result<ReadGrant, XrpcError>>,
{
    let (actor, viewer) = authenticate_pusher(state, peer, headers, did_route)
        .await
        .map_err(|error| Box::new(challenge(error)))?;
    let read = resolve(viewer.clone())
        .await
        .map_err(|error| Box::new(error.into_response()))?;
    let denied = state.catalog.http.push_denied.text();
    authorize_push(state, &actor, &read, &denied)
        .await
        .map(|pushing| (pushing, viewer))
        .map_err(|error| Box::new(error.into_response()))
}

fn challenge(error: XrpcError) -> Response {
    if error.status() == StatusCode::UNAUTHORIZED {
        (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, crate::BASIC_CHALLENGE)],
            error.to_string(),
        )
            .into_response()
    } else {
        error.into_response()
    }
}

fn git_response(content_type: &'static str, body: Vec<u8>) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        body,
    )
        .into_response()
}

fn map_pack(error: PackError) -> XrpcError {
    XrpcError::named(error.http_status(), "PackError", error.to_string())
}

fn map_receive_read(error: knot_pack::ReceiveReadError, messages: &HttpMessages) -> XrpcError {
    match error {
        knot_pack::ReceiveReadError::TooLarge => {
            XrpcError::request_too_large(messages.push_too_large.text())
        }
        knot_pack::ReceiveReadError::Truncated => {
            XrpcError::invalid_request(messages.receive_ended_early.text())
        }
        knot_pack::ReceiveReadError::Pack(error) => XrpcError::invalid_request(
            messages
                .malformed_pack
                .line(|ErrorKey::Error| error.to_string()),
        ),
        knot_pack::ReceiveReadError::Io(error) => {
            XrpcError::internal(format!("Receive I/O error: {error}"))
        }
    }
}
