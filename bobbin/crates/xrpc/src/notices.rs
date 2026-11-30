use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::routing::post;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bobbin_runtime::visibility::Visibility;
use bobbin_space_sync::{Notices, NotifyRegistration, SpaceNotice};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{Auth, Verified};
use crate::{AppState, Routes, XrpcError};

type Kind = fn(Vec<Did<DefaultStr>>, &Value, Option<&str>) -> SpaceNotice;
const KNOT_ORIGIN_HEADER: &str = "x-tangled-knot-origin";

const NOTICES: &[(&str, Kind)] = &[
    ("org.tangled.space.notifyWrite", SpaceNotice::write),
    ("org.tangled.knot.notifyLeaseGranted", |spaces, _, _| {
        SpaceNotice::Changed(spaces)
    }),
    ("org.tangled.space.notifySpaceDeleted", |spaces, _, _| {
        SpaceNotice::Gone(spaces)
    }),
    ("org.tangled.knot.notifyLeaseLapsed", |spaces, _, _| {
        SpaceNotice::Gone(spaces)
    }),
];

#[derive(Clone)]
pub(crate) struct MirrorNotices {
    pub(crate) mirror: Did,
    pub(crate) registration: Arc<NotifyRegistration>,
    pub(crate) notices: Notices,
}

pub(crate) fn routes() -> Routes {
    let router = Routes::default().route("/xrpc/org.tangled.space.confirmNotify", post(confirm));
    NOTICES.iter().fold(router, |router, &(method, kind)| {
        router.route(
            &format!("/xrpc/{method}"),
            post(
                move |State(state): State<AppState>,
                      Auth(auth): Auth,
                      headers: axum::http::HeaderMap,
                      Json(body): Json<Value>| {
                    notice(state, kind, auth, headers, body)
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
    kind: Kind,
    auth: Verified,
    headers: axum::http::HeaderMap,
    body: Value,
) -> Result<Json<Value>, XrpcError> {
    let notices = from_mirror(&state, &auth)?;
    let spaces: Vec<_> = match (&body["space"], &body["spaces"]) {
        (space @ Value::String(_), _) => vec![space],
        (_, Value::Array(spaces)) => spaces.iter().collect(),
        _ => Vec::new(),
    }
    .into_iter()
    .filter_map(|space| Did::new_owned(space.as_str()?).ok())
    .collect();
    if !spaces.is_empty() {
        Visibility::Private.resolve();
    }
    // a 502 here fails the knot's call through the mirror, and the knot resends lease notices
    let origin = headers
        .get(KNOT_ORIGIN_HEADER)
        .and_then(|value| value.to_str().ok());
    notices
        .notices
        .send(kind(spaces, &body, origin))
        .map_err(|_| {
            XrpcError::UpstreamUnavailable("private sync is behind on notices".to_owned())
        })?;
    Ok(Json(json!({})))
}
