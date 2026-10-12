use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use jacquard_axum::service_auth::ServiceAuth;
use serde_json::{Value, json};

use crate::AppState;

const INDEX: &str = "This is bobbin, Tangled's stateless XRPC API service: https://tangled.org/tangled.org/core/tree/master/bobbin\n";

pub(crate) async fn get_index() -> &'static str {
    INDEX
}

pub(crate) async fn get_did_doc(State(state): State<AppState>) -> Response {
    match did_doc(state.service_did().as_str()) {
        Some(doc) => Json(doc).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn did_doc(did: &str) -> Option<Value> {
    let host = did.strip_prefix("did:web:")?;
    // a did:web with a path resolves to `/<path>/did.json`, not here
    if host.contains(':') {
        return None;
    }
    let host = host.replace("%3A", ":").replace("%3a", ":");
    // atproto only allows a localhost did:web in dev, where bobbin serves plain http
    let scheme = match host.split(':').next() {
        Some("localhost") => "http",
        _ => "https",
    };
    Some(json!({
        "@context": ["https://www.w3.org/ns/did/v1"],
        "id": did,
        "service": [{
            // the did:web spec wants absolute ids, atproto reads either
            "id": format!("{did}#tangled_bobbin"),
            "type": "TangledBobbin",
            "serviceEndpoint": format!("{scheme}://{host}"),
        }],
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_at_the_host() {
        let doc = did_doc("did:web:api.tangled.org").unwrap();
        assert_eq!(doc["id"], "did:web:api.tangled.org");
        assert_eq!(
            doc["service"][0]["id"],
            "did:web:api.tangled.org#tangled_bobbin"
        );
        assert_eq!(
            doc["service"][0]["serviceEndpoint"],
            "https://api.tangled.org"
        );
    }

    #[test]
    fn localhost_keeps_its_port_over_http() {
        let doc = did_doc("did:web:localhost%3A8090").unwrap();
        assert_eq!(
            doc["service"][0]["serviceEndpoint"],
            "http://localhost:8090"
        );
    }

    #[test]
    fn skips_other_dids() {
        assert!(did_doc("did:plc:wshs7t2adsemcrrd4snkeqli").is_none());
        assert!(did_doc("did:web:example.com:user").is_none());
    }
}
