use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use knot_acl::ReadGrant;
use knot_index::Resolved;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, DidService, Nsid, RepoDid};

use crate::XrpcState;
use crate::authorize_push;
use crate::decode;
use crate::error::XrpcError;
use crate::reads::{require_hosted, warming};
use knot_atproto::{JwtNonce, RepoTokenExpiry};

pub(crate) const MINT_TOKEN_ROUTE: &str = "/xrpc/org.tangled.repo.mintToken";

const MINT_DENIED: &str = "A repo token grants the same authority as a push, and \
     you aren't on the roster; please ask the repo owner to add you as a collaborator, \
     or a knot admin to act for you.";

const WRONG_SPINDLE: &str = "A read token only goes to the spindle this repo names.";

// spindle's routes that only read, listed by name because a prefix match would let a new write route in
const SPINDLE_REPO_READS: &[&str] = &[
    "org.tangled.ci.getPipeline",
    "org.tangled.ci.getWorkflowDefinition",
    "org.tangled.ci.listWorkflowDefinitions",
    "org.tangled.ci.queryPipelines",
    "org.tangled.ci.subscribePipelineLogs",
];

#[derive(serde::Deserialize)]
struct MintTokenInput {
    repo: RepoDid,
    aud: DidService,
    lxm: Nsid,
    exp: i64,
}

#[derive(serde::Serialize)]
struct MintTokenOutput {
    token: knot_atproto::ServiceJwt,
}

async fn pusher<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
) -> Result<(AccountDid, ReadGrant), XrpcError> {
    let authed = state
        .authenticate_write_for_repo(headers, method, &repo)
        .await?;
    let (actor, viewer) = crate::actor_and_viewer(authed);
    let hosted = require_hosted(state, repo, &viewer)?;
    authorize_push(state, &actor, &hosted, MINT_DENIED).await?;
    Ok((actor, hosted))
}

async fn reader_of_spindle<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    aud: &DidService,
) -> Result<(AccountDid, ReadGrant), XrpcError> {
    let (actor, viewer) = state
        .authenticate_reader_for_repo(headers, method, &repo)
        .await?;
    let hosted = require_hosted(state, repo, &viewer)?;
    match state.index.spindle_of(hosted.repo()) {
        Resolved::Ready(Some(named)) if named.as_str() == aud.as_str() => Ok((actor, hosted)),
        Resolved::Ready(_) => Err(XrpcError::forbidden(WRONG_SPINDLE)),
        Resolved::Warming => Err(warming()),
    }
}

pub(crate) async fn mint_token<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let MintTokenInput {
        repo,
        aud,
        lxm,
        exp,
    } = decode(&body)?;
    let (actor, hosted) = if SPINDLE_REPO_READS.contains(&lxm.as_str()) {
        reader_of_spindle(&state, &headers, &method, repo, &aud).await?
    } else {
        pusher(&state, &headers, &method, repo).await?
    };
    let repo = hosted.repo();

    let now = state.now();
    let expires_at = RepoTokenExpiry::mint(exp, now)
        .map_err(|rejected| XrpcError::invalid_request(rejected.to_string()))?;

    let mut entropy = [0u8; 16];
    state.entropy.fill(&mut entropy);
    let nonce = JwtNonce::from_entropy(entropy);

    let signer = state.secrets.signer(&state.knot_did)?;
    let token = knot_atproto::mint_repo_token(
        &signer,
        knot_atproto::RepoTokenRequest {
            repo,
            audience: &aud,
            method: &lxm,
            nonce: &nonce,
            controller: &actor,
            now,
            expires_at,
        },
    );

    tracing::info!(
        route = MINT_TOKEN_ROUTE,
        repo = repo.as_str(),
        actor = actor.as_str(),
        jti = nonce.as_str(),
        aud = aud.as_str(),
        lxm = lxm.as_str(),
        "minted a repo token"
    );

    Ok(Json(MintTokenOutput { token }).into_response())
}
