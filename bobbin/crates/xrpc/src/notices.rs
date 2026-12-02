use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::routing::post;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bobbin_runtime::visibility::Visibility;
use bobbin_space_sync::{MirrorNotice, NOTICE_METHODS, Notices, NotifyRegistration};
use jacquard_common::types::did::Did;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Auth, Verified};
use crate::{AppState, Routes, XrpcError};

const KNOT_ORIGIN_HEADER: &str = "x-tangled-knot-origin";

#[derive(Clone)]
pub(crate) struct MirrorNotices {
    pub(crate) mirror: Did,
    pub(crate) registration: Arc<NotifyRegistration>,
    pub(crate) notices: Notices,
}

pub(crate) fn routes() -> Routes {
    let router = Routes::default().route("/xrpc/org.tangled.space.confirmNotify", post(confirm));
    NOTICE_METHODS.iter().fold(router, |router, &method| {
        router.route(
            &format!("/xrpc/{method}"),
            post(
                move |State(state): State<AppState>,
                      Auth(auth): Auth,
                      headers: axum::http::HeaderMap,
                      Json(body): Json<Value>| {
                    notice(state, method, auth, headers, body)
                },
            ),
        )
    })
}

#[derive(Deserialize)]
struct ConfirmNotify {
    token: String,
    challenge: String,
}

async fn confirm(
    State(state): State<AppState>,
    Auth(auth): Auth,
    Json(input): Json<ConfirmNotify>,
) -> Result<Json<Value>, XrpcError> {
    let notices = from_mirror(&state, &auth)?;
    if input.token != notices.registration.token() {
        return Err(XrpcError::AuthRequired("unknown notice token".to_owned()));
    }
    if input.challenge.len() > 128
        || !URL_SAFE_NO_PAD
            .decode(&input.challenge)
            .is_ok_and(|bytes| !bytes.is_empty())
    {
        return Err(XrpcError::InvalidParams(
            "invalid notice challenge".to_owned(),
        ));
    }
    Ok(Json(json!({"challenge": input.challenge})))
}

fn from_mirror<'a>(state: &'a AppState, auth: &Verified) -> Result<&'a MirrorNotices, XrpcError> {
    let Some(notices) = state.mirror_notices.as_ref() else {
        return Err(XrpcError::NotImplemented(
            "private sync doesn't go through the mirror",
        ));
    };
    if auth.did().as_str() != notices.mirror.as_str() {
        return Err(XrpcError::AuthRequired(format!(
            "notices come from the mirror, not {}",
            auth.did()
        )));
    }
    Ok(notices)
}

async fn notice(
    state: AppState,
    method: &'static str,
    auth: Verified,
    headers: axum::http::HeaderMap,
    body: Value,
) -> Result<Json<Value>, XrpcError> {
    let notices = from_mirror(&state, &auth)?;
    let origin = headers
        .get(KNOT_ORIGIN_HEADER)
        .and_then(|value| value.to_str().ok());
    let notice = MirrorNotice::new(method, body, origin);
    if !notice.spaces().is_empty() {
        Visibility::Private.resolve();
    }
    // the knot resends lease notices when it gets a 502
    notices
        .notices
        .relay(notice)
        .await
        .map_err(|error| XrpcError::UpstreamUnavailable(error.to_string()))?;
    Ok(Json(json!({})))
}
