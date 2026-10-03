// the knot's own identity endpoints, as knot-server and knot-xrpc's service.rs serve them

use knot_capability::Capability;
use knot_runtime::Signer;
use knot_types::{KnotId, KnotServiceUrl};
use serde::Serialize;

use crate::error::KnotError;
use crate::knot::Knot;
use crate::respond::{Reply, json_reply, text_reply};

const WIRE_VERSION: &str = "v1.15.0";
const HOMEPAGE: &str = include_str!("../../crates/knot-server/src/homepage.html");

#[derive(Serialize)]
struct VersionWire {
    did: String,
    version: &'static str,
    capabilities: Vec<&'static str>,
}

#[derive(Serialize)]
struct HealthWire {
    version: String,
}

#[derive(Serialize)]
struct OwnerWire<'a> {
    owner: &'a str,
}

fn json<T: Serialize>(value: &T) -> Result<Reply, KnotError> {
    serde_json::to_vec(value)
        .map(json_reply)
        .map_err(|error| KnotError::internal(error.to_string()))
}

pub fn did_document(knot: &Knot) -> Result<Reply, KnotError> {
    let signer = crate::plc::signer(knot)?;
    let knot_did = KnotId::new(knot.config.knot_did()).map_err(|error| KnotError::internal(error.to_string()))?;
    let service = KnotServiceUrl::new(knot.config.service_url.clone())
        .map_err(|error| KnotError::internal(error.to_string()))?;
    json(&knot_atproto::knot_did_document(
        &knot_did,
        &signer.public_key(),
        &service,
    ))
}

pub fn describe_knot(knot: &Knot) -> Result<Reply, KnotError> {
    json(&VersionWire {
        did: knot.config.knot_did(),
        version: WIRE_VERSION,
        // ref updates go out on the legacy /events stream, not subscribeRepos
        capabilities: Capability::SERVED
            .iter()
            .filter(|capability| **capability != Capability::AtprotoFirehose)
            .map(|capability| capability.token())
            .collect(),
    })
}

pub fn owner(knot: &Knot) -> Result<Reply, KnotError> {
    json(&OwnerWire {
        owner: knot.config.admins.first().map(String::as_str).unwrap_or_default(),
    })
}

pub fn health() -> Result<Reply, KnotError> {
    // the native knot reports knot-xrpc's crate version here
    json(&HealthWire {
        version: "knot 2.0.0".to_string(),
    })
}

pub fn describe_server(knot: &Knot) -> Result<Reply, KnotError> {
    json(&serde_json::json!({
        "availableUserDomains": [],
        "did": knot.config.knot_did(),
    }))
}

pub fn homepage() -> Reply {
    text_reply(http::StatusCode::OK, "text/html; charset=utf-8", HOMEPAGE)
}
