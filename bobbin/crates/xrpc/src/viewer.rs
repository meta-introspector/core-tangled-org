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

pub(crate) const X_TANGLED_VIEWER: &str = "x-tangled-viewer";
const COOKIE_NAME: &str = "tangled.api.viewer";
// a browser refuses this prefix with a domain, which keeps a sibling subdomain from planting one
const HOST_COOKIE_NAME: &str = "__Host-tangled.api.viewer";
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
    if method != Method::GET {
        return None;
    }
    reader(headers, state).map(|(_, did)| did)
}

/// who a read is for and the token naming them. enrich takes it too because it only reads
pub(crate) fn reader<'a>(headers: &'a HeaderMap, state: &AppState) -> Option<(&'a str, Did)> {
    if headers.contains_key(AUTHORIZATION) {
        return None;
    }
    let token = match headers.get(X_TANGLED_VIEWER) {
        Some(header) => header.to_str().ok()?,
        None => cookie(headers, cookie_for_the_page(headers, state)?)?,
    };
    let now = state.clock.now_unix_micros().raw() / 1_000_000;
    let did = state.signer.as_deref()?.viewer(token, now)?;
    Some((token, did))
}

// every page sends the cookie, so the browser's word on who asked decides. a fetch names its page
// in origin. a link or an img sends none, and there a page can hide its referer but can't make
// one up. bobbin's own pages never count because they show repo content
fn cookie_for_the_page(headers: &HeaderMap, state: &AppState) -> Option<&'static str> {
    let origins = &state.viewer_origins;
    if headers.contains_key(ORIGIN) {
        return origins.of(headers).map(cookie_name);
    }
    match headers.get(SEC_FETCH_SITE).map(HeaderValue::as_bytes) {
        // the address bar or a bookmark, with no page to tell http dev from prod
        Some(b"none") => (!origins.is_empty()).then_some(HOST_COOKIE_NAME),
        Some(b"same-site") => referer_origin(headers)
            .filter(|origin| origins.contains(origin))
            .map(|origin| cookie_name(&origin)),
        _ => None,
    }
}

fn cookie_name(origin: &HeaderValue) -> &'static str {
    if origin.as_bytes().starts_with(b"https://") {
        HOST_COOKIE_NAME
    } else {
        COOKIE_NAME
    }
}

fn referer_origin(headers: &HeaderMap) -> Option<HeaderValue> {
    let referer = Url::parse(headers.get(REFERER)?.to_str().ok()?).ok()?;
    HeaderValue::from_str(&referer.origin().ascii_serialization()).ok()
}

// two of the same name mean one was planted, and nothing tells which
fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().strip_prefix(name)?.strip_prefix('='));
    let value = values.next()?;
    values.next().is_none().then_some(value)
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
    let cookie = match cookie_name(origin) {
        HOST_COOKIE_NAME => format!(
            "{HOST_COOKIE_NAME}={token}; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age={max_age}"
        ),
        _ => {
            format!("{COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/xrpc; Max-Age={max_age}")
        }
    };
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
