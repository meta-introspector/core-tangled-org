use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use bobbin_space_sync::SpaceNotice;
use jacquard_axum::service_auth::{ExtractServiceAuth, VerifiedServiceAuth};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::{AppState, XrpcError};

type Kind = fn(Vec<Did<DefaultStr>>) -> SpaceNotice;

const NOTICES: &[(&str, Kind)] = &[
    ("org.tangled.space.notifyWrite", SpaceNotice::Changed),
    ("org.tangled.knot.notifyLeaseGranted", SpaceNotice::Changed),
    ("org.tangled.space.notifySpaceDeleted", SpaceNotice::Gone),
    ("org.tangled.knot.notifyLeaseLapsed", SpaceNotice::Gone),
];

#[derive(Clone)]
pub(crate) struct MirrorNotices {
    pub(crate) mirror: Did,
    pub(crate) notices: mpsc::Sender<SpaceNotice>,
}

pub(crate) fn routes() -> Router<AppState> {
    NOTICES
        .iter()
        .fold(Router::new(), |router, &(method, kind)| {
            router.route(
                &format!("/xrpc/{method}"),
                post(
                    move |State(state): State<AppState>,
                          ExtractServiceAuth(auth): ExtractServiceAuth,
                          Json(body): Json<Value>| {
                        notice(state, method, kind, auth, body)
                    },
                ),
            )
        })
}

// only the spaces a notice names are used, the records always come from the knot
async fn notice(
    state: AppState,
    method: &str,
    kind: Kind,
    auth: VerifiedServiceAuth<'static>,
    body: Value,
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
    let spaces = match (&body["space"], &body["spaces"]) {
        (space @ Value::String(_), _) => vec![space],
        (_, Value::Array(spaces)) => spaces.iter().collect(),
        _ => Vec::new(),
    }
    .into_iter()
    .filter_map(|space| Did::new_owned(space.as_str()?).ok())
    .collect();
    // a 502 here fails the knot's call through the mirror, and the knot resends lease notices
    notices.notices.try_send(kind(spaces)).map_err(|_| {
        XrpcError::UpstreamUnavailable("private sync is behind on notices".to_owned())
    })?;
    Ok(Json(json!({})))
}
