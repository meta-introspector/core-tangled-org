mod common;

use http::StatusCode;
use knot_record::ticket::MAX_BODY_GRAPHEMES;
use knot_types::{MAX_RECORD_BYTES, ServiceDid, Visibility};

use common::{World, bearer_headers_at, enable_chain, nsid, owner, post_raw, ticket_collection};

async fn write_ticket(text: String) -> (StatusCode, String) {
    let world = World::new();
    let did = world.fixture_repo("hidden", Visibility::Private);
    enable_chain(&world, &did);
    world.list_default_indexers(&did);
    let collection = ticket_collection();
    let method = nsid("com.atproto.repo.createRecord");
    let headers = bearer_headers_at(
        &method,
        &owner(),
        &ServiceDid::new(did.as_str()).unwrap(),
        world.state.now(),
    );
    let (status, body) = post_raw(
        &world,
        &format!("/xrpc/{method}"),
        headers,
        serde_json::json!({
            "repo": did,
            "collection": &collection,
            "record": {
                "$type": &collection,
                "repo": did,
                "title": "a long one",
                "body": { "$type": "org.tangled.markup.markdown", "text": text },
                "state": "open",
                "createdAt": "2026-09-30T00:00:00Z",
            },
        }),
    )
    .await;
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ticket_body_at_the_grapheme_limit_fits_the_default_request_limit() {
    let (status, body) = write_ticket("a".repeat(MAX_BODY_GRAPHEMES)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_multibyte_ticket_body_within_the_grapheme_limit_fits_the_request_limit() {
    let (status, body) = write_ticket("\u{1f980}".repeat(MAX_BODY_GRAPHEMES)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ticket_body_with_json_escapes_fits_the_request_limit() {
    let (status, body) = write_ticket("\u{0000}".repeat(MAX_BODY_GRAPHEMES)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_oversized_ticket_request_gets_an_xrpc_error() {
    let (status, body) = write_ticket("a".repeat(MAX_RECORD_BYTES * 2)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    let error: serde_json::Value = serde_json::from_str(&body).expect(&body);
    assert_eq!(error["error"], "RequestTooLarge");
}
