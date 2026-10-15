use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{DidService, Nsid, RepoDid};

use crate::XrpcState;
use crate::authorize_push;
use crate::decode;
use crate::error::XrpcError;
use crate::reads::require_hosted;
use knot_atproto::{JwtNonce, RepoTokenExpiry};

pub(crate) const MINT_TOKEN_ROUTE: &str = "/xrpc/org.tangled.repo.mintToken";

const MINT_DENIED: &str = "A repo token grants the same authority as a push, and \
     you aren't on the roster; please ask the repo owner to add you as a collaborator, \
     or a knot admin to act for you.";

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
    let authed = state
        .authenticate_write_for_repo(&headers, &method, &repo)
        .await?;
    let (actor, viewer) = crate::actor_and_viewer(authed);
    let hosted = require_hosted(&state, repo, &viewer)?;
    let repo = hosted.repo();
    authorize_push(&state, &actor, &hosted, MINT_DENIED).await?;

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
