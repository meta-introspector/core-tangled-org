use std::time::Duration;

use axum::extract::State;
use axum::http::header::{AUTHORIZATION, COOKIE, ORIGIN, REFERER, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, Method};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::post;
use bobbin_runtime::UnixMicros;
use jacquard_axum::service_auth::VerifiedServiceAuth;
use jacquard_common::IntoStatic as _;
use jacquard_common::types::did::Did;
use serde_json::json;
use url::Url;

use crate::auth::Auth;
use crate::{AppState, Routes, XrpcError, no_store, rfc3339_millis};

const X_TANGLED_VIEWER: &str = "x-tangled-viewer";
const COOKIE_NAME: &str = "tangled.api.viewer";
const SEC_FETCH_SITE: &str = "sec-fetch-site";
const CREATE_TOKEN: &str = "org.tangled.temp.viewer.createToken";
const CREATE_SESSION: &str = "org.tangled.temp.viewer.createSession";
const DELETE_SESSION: &str = "org.tangled.temp.viewer.deleteSession";
pub(crate) const DEFAULT_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);

pub(crate) fn server_routes() -> Routes {
    Routes::default().route(&format!("/xrpc/{CREATE_TOKEN}"), post(create_token))
}

pub(crate) fn browser_routes() -> Routes {
    Routes::default()
        .route(&format!("/xrpc/{CREATE_SESSION}"), post(create_session))
        .route(&format!("/xrpc/{DELETE_SESSION}"), post(delete_session))
}

// the token names no method, which is why it can't count on a write
pub(crate) fn named(method: &Method, headers: &HeaderMap, state: &AppState) -> Option<Did> {
    if method != Method::GET || headers.contains_key(AUTHORIZATION) {
        return None;
    }
    let token = match headers.get(X_TANGLED_VIEWER) {
        Some(header) => header.to_str().ok()?,
        None => {
            sent_by_a_viewer_page(headers, state).then_some(())?;
            cookie(headers)?
        }
    };
    let now = state.clock.now_unix_micros().raw() / 1_000_000;
    state.signer.as_deref()?.viewer(token, now)
}

// every page sends the cookie, so the browser's word on who asked decides. a fetch names its page
// in origin. a link or an img sends none, and there a page can hide its referer but can't make
// one up. bobbin's own pages never count because they show repo content
fn sent_by_a_viewer_page(headers: &HeaderMap, state: &AppState) -> bool {
    let origins = &state.viewer_origins;
    if headers.contains_key(ORIGIN) {
        return origins.of(headers).is_some();
    }
    match headers.get(SEC_FETCH_SITE).map(HeaderValue::as_bytes) {
        // the address bar or a bookmark
        Some(b"none") => !origins.is_empty(),
        Some(b"same-site") => {
            referer_origin(headers).is_some_and(|origin| origins.contains(&origin))
        }
        _ => false,
    }
}

fn referer_origin(headers: &HeaderMap) -> Option<HeaderValue> {
    let referer = Url::parse(headers.get(REFERER)?.to_str().ok()?).ok()?;
    HeaderValue::from_str(&referer.origin().ascii_serialization()).ok()
}

fn cookie(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(COOKIE_NAME)?.strip_prefix('='))
}

/// the token and when it expires
fn mint(state: &AppState, auth: &VerifiedServiceAuth<'_>) -> Result<(String, String), XrpcError> {
    let signer = state.signer.as_deref().ok_or(XrpcError::NotImplemented(
        "private_sync.private_key is unset",
    ))?;
    let now = state.clock.now_unix_micros().raw() / 1_000_000;
    let ttl = state.viewer_ttl.as_secs();
    let token = signer.viewer_token(&auth.did().into_static(), now, ttl);
    let expires_at = rfc3339_millis(UnixMicros::new((now + ttl) * 1_000_000));
    Ok((token, expires_at))
}

async fn create_token(
    State(state): State<AppState>,
    Auth(auth): Auth,
) -> Result<Response, XrpcError> {
    let (token, expires_at) = mint(&state, &auth)?;
    Ok(no_store(
        Json(json!({ "token": token, "expiresAt": expires_at })).into_response(),
    ))
}

// behind the lb bobbin can't see its own scheme, the page's tells http dev from prod
fn session(
    headers: &HeaderMap,
    state: &AppState,
    token: &str,
    max_age: u64,
    body: serde_json::Value,
) -> Result<Response, XrpcError> {
    let origin = state.viewer_origins.of(headers).ok_or_else(|| {
        XrpcError::InvalidParams("a viewer session needs one of bobbin's viewer origins".into())
    })?;
    let secure = if origin.as_bytes().starts_with(b"https://") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "{COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/xrpc; Max-Age={max_age}{secure}"
    );
    let cookie = HeaderValue::from_str(&cookie)
        .map_err(|e| XrpcError::Internal(format!("viewer cookie: {e}")))?;
    let mut response = no_store(Json(body).into_response());
    response.headers_mut().insert(SET_COOKIE, cookie);
    Ok(response)
}

async fn create_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Auth(auth): Auth,
) -> Result<Response, XrpcError> {
    let (token, expires_at) = mint(&state, &auth)?;
    let body = json!({ "expiresAt": expires_at });
    session(&headers, &state, &token, state.viewer_ttl.as_secs(), body)
}

async fn delete_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, XrpcError> {
    session(&headers, &state, "", 0, json!({}))
}
