use std::sync::Arc;

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use jacquard_axum::service_auth::{ExtractServiceAuth, VerifiedServiceAuth};
use jacquard_common::types::did::Did;
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::{AppState, XrpcError};

const NOTICES: &[&str] = &[
    "org.tangled.space.notifyWrite",
    "org.tangled.space.notifySpaceDeleted",
    "org.tangled.knot.notifyLeaseLapsed",
    "org.tangled.knot.notifyLeaseGranted",
];

#[derive(Clone)]
pub(crate) struct MirrorNotices {
    pub(crate) mirror: Did,
    pub(crate) wake: Arc<Notify>,
}

pub(crate) fn routes() -> Router<AppState> {
    NOTICES.iter().fold(Router::new(), |router, &method| {
        router.route(
            &format!("/xrpc/{method}"),
            post(
                move |State(state): State<AppState>,
                      ExtractServiceAuth(auth): ExtractServiceAuth| {
                    notice(state, method, auth)
                },
            ),
        )
    })
}

// body is ignored, a notice only says when to look and the sync reads the knot itself
async fn notice(
    state: AppState,
    method: &str,
    auth: VerifiedServiceAuth<'static>,
) -> Result<Json<Value>, XrpcError> {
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
    if auth.lxm().is_none_or(|lxm| lxm.as_str() != method) {
        return Err(XrpcError::AuthRequired(format!(
            "the token isn't for {method}"
        )));
    }
    notices.wake.notify_one();
    Ok(Json(json!({})))
}
