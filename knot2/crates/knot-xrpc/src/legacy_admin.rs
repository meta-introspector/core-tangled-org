use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, State};
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use http::HeaderMap;
use serde_json::json;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use knot_runtime::{Clock, HttpTransport};
use knot_types::RepoDid;
use serde::Deserialize;

use crate::error::XrpcError;
use crate::invite_codes::invite_url;
use crate::{XrpcState, basic_credentials, enforce_pre_auth_limit};

pub const CREATE_INVITE_CODE_ROUTE: &str = "/xrpc/org.tangled.temp.server.createInviteCode";
pub const REPAIR_HANDOVER_ROUTE: &str = "/xrpc/org.tangled.temp.server.repairHandover";

const BASIC_USER: &str = "admin";

#[derive(Debug, thiserror::Error)]
#[error("legacy admin secret mustn't be empty")]
pub struct EmptySecret;

#[derive(Clone)]
pub struct LegacyAdminSecret(Zeroizing<String>);

pub(crate) enum LegacyAdminAttempt {
    NotBasic,
    Admitted,
    Denied,
}

impl LegacyAdminSecret {
    pub fn new(value: &str) -> Result<Self, EmptySecret> {
        let value = value.trim();
        match value.is_empty() {
            true => Err(EmptySecret),
            false => Ok(Self(Zeroizing::new(value.to_string()))),
        }
    }

    pub(crate) fn attempt(&self, headers: &HeaderMap) -> LegacyAdminAttempt {
        let Some(value) = headers
            .get(http::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
        else {
            return LegacyAdminAttempt::NotBasic;
        };
        let Some((scheme, _)) = value.split_once(' ') else {
            return LegacyAdminAttempt::NotBasic;
        };
        if !scheme.eq_ignore_ascii_case("Basic") {
            return LegacyAdminAttempt::NotBasic;
        }
        if basic_credentials(value).is_some_and(|credentials| {
            credentials.user.matches(BASIC_USER)
                && bool::from(credentials.password.as_bytes().ct_eq(self.0.as_bytes()))
        }) {
            LegacyAdminAttempt::Admitted
        } else {
            LegacyAdminAttempt::Denied
        }
    }

    pub(crate) fn authorize(&self, headers: &HeaderMap) -> Result<(), XrpcError> {
        match self.attempt(headers) {
            LegacyAdminAttempt::Admitted => Ok(()),
            _ => Err(XrpcError::auth_required("invalid admin creds")),
        }
    }
}

struct LegacyAdmin<H, C> {
    state: Arc<XrpcState<H, C>>,
}

pub fn router<H: HttpTransport, C: Clock>(state: Arc<XrpcState<H, C>>) -> Router {
    let limits = state.byte_limits.body.get();
    let limiter = Arc::clone(&state);
    Router::new()
        .route(CREATE_INVITE_CODE_ROUTE, post(create_invite_code::<H, C>))
        .route(REPAIR_HANDOVER_ROUTE, post(repair_handover::<H, C>))
        .layer(DefaultBodyLimit::max(limits))
        .layer(from_fn_with_state(limiter, enforce_pre_auth_limit::<H, C>))
        .with_state(Arc::new(LegacyAdmin { state }))
}

async fn create_invite_code<H: HttpTransport, C: Clock>(
    State(admin): State<Arc<LegacyAdmin<H, C>>>,
    headers: HeaderMap,
) -> Result<Response, XrpcError> {
    admin.state.legacy_admin_authorize(&headers)?;
    let state = &admin.state;
    let (code, expires_at) = state.invite_codes.mint(&*state.entropy, state.now());
    tracing::info!(
        route = CREATE_INVITE_CODE_ROUTE,
        %expires_at,
        "minted an invite code"
    );
    Ok(Json(json!({
        "code": code,
        "url": invite_url(&state.knot_hostname, &code),
        "expiresAt": crate::out::rfc3339(expires_at, 0),
    }))
    .into_response())
}

#[derive(Deserialize)]
struct RepairInput {
    repo: Option<RepoDid>,
}

/// One repo is repaired in the request; without one, every repo is swept in the background.
async fn repair_handover<H: HttpTransport, C: Clock>(
    State(admin): State<Arc<LegacyAdmin<H, C>>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Response, XrpcError> {
    admin.state.legacy_admin_authorize(&headers)?;
    let input: RepairInput = match body.is_empty() {
        true => RepairInput { repo: None },
        false => crate::decode(&body)?,
    };
    let Some(repo) = input.repo else {
        tokio::spawn(crate::handover::repair_all(Arc::clone(&admin.state)));
        return Ok(Json(json!({ "sweeping": true })).into_response());
    };
    let records = crate::handover::repair(&admin.state, &repo).await?;
    Ok(Json(json!({
        "repo": repo,
        "records": records.map(crate::foster::RecordCount::get),
    }))
    .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    use base64::Engine;

    fn header(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            http::header::AUTHORIZATION,
            value.parse().expect("header is ascii"),
        );
        headers
    }

    fn basic(scheme: &str, user: &str, password: &str) -> HeaderMap {
        let encoded = base64::engine::general_purpose::STANDARD
            .encode(format!("{user}:{password}").as_bytes());
        header(&format!("{scheme} {encoded}"))
    }

    #[test]
    fn a_trimmed_secret_admits_only_the_admin_user_sending_it_exactly() {
        assert!(LegacyAdminSecret::new("   ").is_err());
        let secret = LegacyAdminSecret::new("\tnekomilk2\n").expect("secret is non-empty");

        let admitted =
            ["Basic", "basic", "BASIC"].map(|scheme| basic(scheme, "admin", "nekomilk2"));
        let refused = [
            basic("Basic", "admin", "\tnekomilk2\n"),
            basic("Basic", "admin", "nope"),
            basic("Basic", "root", "nekomilk2"),
            basic("Basic", "admin", ""),
            header("Basic !!!not-base64!!!"),
            header("Bearer nekomilk2"),
            header("nekomilk2"),
            HeaderMap::new(),
        ];
        assert!(
            admitted
                .iter()
                .all(|headers| secret.authorize(headers).is_ok()),
            "authorize admits the trimmed secret under any case of the Basic scheme"
        );
        assert!(
            refused
                .iter()
                .all(|headers| secret.authorize(headers).is_err()),
            "authorize refuses an untrimmed, wrong, empty or malformed credential"
        );
    }

    #[test]
    fn attempt_can_tell_a_basic_header_from_bearer_or_missing() {
        let secret = LegacyAdminSecret::new("nekomilk2").expect("secret is non-empty");

        assert!(matches!(
            secret.attempt(&basic("Basic", "admin", "nekomilk2")),
            LegacyAdminAttempt::Admitted
        ));
        assert!(matches!(
            secret.attempt(&basic("Basic", "admin", "nope")),
            LegacyAdminAttempt::Denied
        ));
        assert!(matches!(
            secret.attempt(&header("Basic !!!not-base64!!!")),
            LegacyAdminAttempt::Denied
        ));
        assert!(matches!(
            secret.attempt(&header("Bearer nekomilk2")),
            LegacyAdminAttempt::NotBasic
        ));
        assert!(matches!(
            secret.attempt(&HeaderMap::new()),
            LegacyAdminAttempt::NotBasic
        ));
    }
}
