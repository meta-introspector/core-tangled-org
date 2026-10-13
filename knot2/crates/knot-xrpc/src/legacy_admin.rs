use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use http::HeaderMap;
use serde_json::json;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use knot_cobs::{Grant, MembersChange, Removal};
use knot_runtime::{Clock, HttpTransport};

use crate::blocklist::{ban_account, unban_account};
use crate::cob::Authorized;
use crate::error::XrpcError;
use crate::invite_codes::invite_url;
use crate::members::{commit_members, offer_membership};
use crate::{XrpcState, basic_credentials, decode, enforce_pre_auth_limit};

#[derive(serde::Deserialize)]
struct SubjectInput {
    subject: knot_types::AccountDid,
}
pub const ADD_MEMBER_ROUTE: &str = "/admin/addMember";
pub const CREATE_INVITE_CODE_ROUTE: &str = "/xrpc/org.tangled.temp.server.createInviteCode";
pub const TEMP_ADD_MEMBER_ROUTE: &str = "/xrpc/org.tangled.temp.server.addMember";
pub const REMOVE_MEMBER_ROUTE: &str = "/xrpc/org.tangled.temp.server.removeMember";
pub const BAN_USER_ROUTE: &str = "/xrpc/org.tangled.temp.server.banUser";
pub const UNBAN_USER_ROUTE: &str = "/xrpc/org.tangled.temp.server.unbanUser";

const BASIC_USER: &str = "admin";

#[derive(Debug, thiserror::Error)]
#[error("legacy admin secret mustn't be empty")]
pub struct EmptySecret;

pub struct LegacyAdminSecret(Zeroizing<String>);

impl LegacyAdminSecret {
    pub fn new(value: &str) -> Result<Self, EmptySecret> {
        let value = value.trim();
        match value.is_empty() {
            true => Err(EmptySecret),
            false => Ok(Self(Zeroizing::new(value.to_string()))),
        }
    }

    fn authorize(&self, headers: &HeaderMap) -> Result<(), XrpcError> {
        let denied = || XrpcError::auth_required("invalid admin credentials");
        let credentials = headers
            .get(http::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(basic_credentials)
            .ok_or_else(denied)?;
        let admitted = credentials.user.matches(BASIC_USER)
            && bool::from(credentials.password.as_bytes().ct_eq(self.0.as_bytes()));
        match admitted {
            true => Ok(()),
            false => Err(denied()),
        }
    }
}

struct LegacyAdmin<H, C> {
    state: Arc<XrpcState<H, C>>,
    secret: LegacyAdminSecret,
}

pub fn router<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    secret: LegacyAdminSecret,
) -> Router {
    let limits = state.byte_limits.body.get();
    let limiter = Arc::clone(&state);
    Router::new()
        .route(ADD_MEMBER_ROUTE, post(add_member::<H, C>))
        .route(TEMP_ADD_MEMBER_ROUTE, post(add_member::<H, C>))
        .route(REMOVE_MEMBER_ROUTE, post(remove_member::<H, C>))
        .route(BAN_USER_ROUTE, post(ban_user::<H, C>))
        .route(UNBAN_USER_ROUTE, post(unban_user::<H, C>))
        .route(CREATE_INVITE_CODE_ROUTE, post(create_invite_code::<H, C>))
        .layer(DefaultBodyLimit::max(limits))
        .layer(from_fn_with_state(limiter, enforce_pre_auth_limit::<H, C>))
        .with_state(Arc::new(LegacyAdmin { state, secret }))
}

async fn add_member<H: HttpTransport, C: Clock>(
    State(admin): State<Arc<LegacyAdmin<H, C>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    admin.secret.authorize(&headers)?;
    let SubjectInput { subject } = decode(&body)?;
    tracing::warn!(
        route = ADD_MEMBER_ROUTE,
        %subject,
        "legacy shared-secret admin path is still in use"
    );
    offer_membership(
        &admin.state,
        Grant {
            subject,
            added_by: admin.state.service_owner.clone(),
            created_at: admin.state.now(),
        },
    )
    .await
}

async fn remove_member<H: HttpTransport, C: Clock>(
    State(admin): State<Arc<LegacyAdmin<H, C>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    admin.secret.authorize(&headers)?;
    let SubjectInput { subject } = decode(&body)?;
    tracing::info!(route = REMOVE_MEMBER_ROUTE, %subject, "removing a member");
    commit_members(
        &admin.state,
        Authorized::by_decree(MembersChange::Remove(Removal { subject })),
        admin.state.now(),
    )
    .await
}

async fn ban_user<H: HttpTransport, C: Clock>(
    State(admin): State<Arc<LegacyAdmin<H, C>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    admin.secret.authorize(&headers)?;
    let SubjectInput { subject } = decode(&body)?;
    tracing::info!(route = BAN_USER_ROUTE, %subject, "banning an account");
    ban_account(&admin.state, subject, admin.state.service_owner.clone()).await
}

async fn unban_user<H: HttpTransport, C: Clock>(
    State(admin): State<Arc<LegacyAdmin<H, C>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    admin.secret.authorize(&headers)?;
    let SubjectInput { subject } = decode(&body)?;
    tracing::info!(route = UNBAN_USER_ROUTE, %subject, "unbanning an account");
    unban_account(&admin.state, subject).await
}

fn rfc3339(at: knot_types::UnixSeconds) -> Result<String, XrpcError> {
    chrono::DateTime::from_timestamp(at.get(), 0)
        .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .ok_or_else(|| XrpcError::internal("invite expiry is outside the rfc3339 range"))
}

async fn create_invite_code<H: HttpTransport, C: Clock>(
    State(admin): State<Arc<LegacyAdmin<H, C>>>,
    headers: HeaderMap,
) -> Result<Response, XrpcError> {
    admin.secret.authorize(&headers)?;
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
        "expiresAt": rfc3339(expires_at)?,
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
}
