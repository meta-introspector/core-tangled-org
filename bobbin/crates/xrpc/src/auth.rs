use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::response::{IntoResponse as _, Response};
use jacquard_axum::service_auth::{self as verify, ServiceAuth as _, VerifiedServiceAuth};
use jacquard_common::service_auth;

use crate::{AppState, XrpcError};

/// [`verify::ExtractServiceAuth`] that refuses a wrong aud, an expired token or another
/// method's lxm before resolving the issuer
pub struct ExtractServiceAuth(pub VerifiedServiceAuth<'static>);

/// [`verify::ExtractOptionalServiceAuth`] with the checks of [`ExtractServiceAuth`]
pub struct ExtractOptionalServiceAuth(pub Option<VerifiedServiceAuth<'static>>);

impl FromRequestParts<AppState> for ExtractServiceAuth {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        check_claims(parts, state).map_err(XrpcError::into_response)?;
        verify::ExtractServiceAuth::from_request_parts(parts, state)
            .await
            .map(|verify::ExtractServiceAuth(auth)| Self(auth))
            .map_err(verify::ServiceAuthError::into_response)
    }
}

impl FromRequestParts<AppState> for ExtractOptionalServiceAuth {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        check_claims(parts, state).map_err(XrpcError::into_response)?;
        verify::ExtractOptionalServiceAuth::from_request_parts(parts, state)
            .await
            .map(|verify::ExtractOptionalServiceAuth(auth)| Self(auth))
            .map_err(verify::ServiceAuthError::into_response)
    }
}

/// a header that isn't a bearer token is left for jacquard to refuse
fn check_claims(parts: &Parts, state: &AppState) -> Result<(), XrpcError> {
    let Some(token) = parts
        .headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
    else {
        return Ok(());
    };
    let refused = |e: service_auth::ServiceAuthError| XrpcError::AuthRequired(e.to_string());
    let parsed = service_auth::parse_jwt(token).map_err(refused)?;
    let claims = parsed.claims();
    claims
        .validate(&state.service_did(), state.allowed_services())
        .map_err(refused)?;
    tangled_axum::atproto::check_issuer(&claims.iss)
        .map_err(|e| XrpcError::AuthRequired(e.to_string()))?;
    let method = parts.uri.path().strip_prefix("/xrpc/").unwrap_or_default();
    match claims.lxm.as_ref().map(|lxm| lxm.as_str()) {
        Some(lxm) if lxm == method => Ok(()),
        Some(lxm) => Err(XrpcError::AuthRequired(format!(
            "the token's lxm is {lxm}, not {method}"
        ))),
        None => Err(XrpcError::AuthRequired(format!(
            "the token has no lxm, and {method} needs one"
        ))),
    }
}
