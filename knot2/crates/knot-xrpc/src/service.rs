use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use knot_capability::Capability;
use knot_runtime::{Clock, HttpTransport};
use knot_types::KnotId;

use crate::XrpcState;
use crate::error::XrpcError;
pub(crate) const VERSION_ROUTE: &str = "/xrpc/org.tangled.knot.describeKnot";
pub(crate) const RECEIVE_PACK_ROUTE: &str = "/xrpc/org.tangled.git.receivePack";
pub(crate) const UPLOAD_PACK_ROUTE: &str = "/xrpc/org.tangled.git.uploadPack";
pub(crate) const HEALTH_ROUTE: &str = "/xrpc/_health";

const WIRE_VERSION: &str = "v1.20.0";

#[derive(Serialize)]
struct VersionWire<'a> {
    did: KnotId,
    version: &'static str,
    capabilities: Vec<&'static str>,
    #[serde(flatten)]
    description: &'a KnotDescription,
}

/// The operator-supplied part of `org.tangled.knot.describeKnot`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct KnotDescription {
    pub links: Links,
    pub contact: Contact,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Links {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy_policy: Option<url::Url>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terms_of_service: Option<url::Url>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Contact {
    pub email: String,
}

#[derive(Serialize)]
struct HealthWire {
    version: String,
}

pub(crate) async fn health<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
) -> Response {
    if !state.lfs.ready().await {
        return (
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "lfs store is unreachable or not writable",
        )
            .into_response();
    }
    Json(HealthWire {
        version: format!("knot {}", env!("CARGO_PKG_VERSION")),
    })
    .into_response()
}

pub(crate) async fn version<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
) -> Response {
    Json(VersionWire {
        did: state.knot_did.clone(),
        version: WIRE_VERSION,
        capabilities: Capability::served(state.legacy_admin_secret.is_some())
            .into_iter()
            .map(|capability| capability.token())
            .collect(),
        description: &state.description,
    })
    .into_response()
}

pub(crate) async fn receive_pack<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: http::HeaderMap,
    method: crate::Method,
) -> Result<Response, XrpcError> {
    state.authenticate_write(&headers, &method).await?;
    Ok(axum::http::StatusCode::OK.into_response())
}

pub(crate) async fn upload_pack<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: http::HeaderMap,
    method: crate::Method,
) -> Result<Response, XrpcError> {
    state.authenticate(&headers, &method).await?;
    Ok(axum::http::StatusCode::OK.into_response())
}
