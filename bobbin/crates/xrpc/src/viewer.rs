use std::time::Duration;

use axum::extract::State;
use axum::response::{IntoResponse, Json, Response};
use axum::routing::post;
use bobbin_runtime::UnixMicros;
use jacquard_common::IntoStatic as _;
use serde_json::json;

use crate::auth::Auth;
use crate::{AppState, Routes, XrpcError, no_store, rfc3339_millis};

const CREATE_TOKEN: &str = "org.tangled.temp.viewer.createToken";
pub(crate) const DEFAULT_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub(crate) fn routes() -> Routes {
    Routes::default().route(&format!("/xrpc/{CREATE_TOKEN}"), post(create_token))
}

async fn create_token(
    State(state): State<AppState>,
    Auth(auth): Auth,
) -> Result<Response, XrpcError> {
    let signer = state.signer.as_deref().ok_or(XrpcError::NotImplemented(
        "private_sync.private_key is unset",
    ))?;
    let now = state.clock.now_unix_micros().raw() / 1_000_000;
    let ttl = state.viewer_ttl.as_secs();
    let token = signer.viewer_token(&auth.did().into_static(), now, ttl);
    let expires_at = rfc3339_millis(UnixMicros::new((now + ttl) * 1_000_000));
    Ok(no_store(
        Json(json!({ "token": token, "expiresAt": expires_at })).into_response(),
    ))
}
