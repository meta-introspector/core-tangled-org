use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{CoverageWatch, EdgeStore};
use bobbin_knot_proxy::MirrorProxy;
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_xrpc::{AppState, router};
use bytes::Bytes;
use http::{Request, StatusCode};
use serde_json::json;
use tower::ServiceExt;
use url::Url;
use wiremock::MockServer;
mod common;

use common::{private_index, seed_edge, signer};

const OWNER: &str = "did:plc:nel";
const PEER: &str = "did:plc:squid";
const REPO: &str = "did:plc:reef";
const MADE_UP: &str = "did:plc:sand";

async fn seeded_app() -> (AppState, MockServer) {
    let server = MockServer::start().await;
    let state = AppState::new(
        Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
        SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap(),
        Arc::new(EdgeStore::new(RuntimeHasher::default())),
        Arc::new(CoverageWatch::new()),
        Arc::new(SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap())
            as Arc<dyn SearchReader>,
        Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
        Arc::new(bobbin_xrpc::default_directory()),
    );
    let state = state
        .with_private(Arc::new(private_index(REPO, OWNER, PEER)).reader())
        .with_mirror(Some(Arc::new(
            MirrorProxy::new(
                &Url::parse(&server.uri()).unwrap(),
                Arc::new(SystemClock::new()),
                RuntimeHasher::default(),
            )
            .unwrap(),
        )));
    (state, server)
}

async fn get(state: &AppState, target: &str) -> (StatusCode, Bytes) {
    let response = router(state.clone())
        .oneshot(Request::get(target).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, body)
}

#[tokio::test]
async fn a_private_repo_answers_a_stranger_like_a_made_up_one() {
    let (state, server) = seeded_app().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .respond_with(wiremock::ResponseTemplate::new(404))
        .mount(&server)
        .await;
    for target in [
        "/xrpc/org.tangled.repo.getRepoByRepoDid?repoDid={repo}",
        "/xrpc/org.tangled.repo.getRepoByName?owner={owner}&name={name}",
        "/xrpc/org.tangled.track.getTicket?uri=at://{repo}/org.tangled.track.ticket/i1",
    ] {
        let mut answers = Vec::new();
        for (repo, name) in [(REPO, "Shell-Cove"), (MADE_UP, "Shell-Dune")] {
            let target = target
                .replace("{repo}", repo)
                .replace("{owner}", OWNER)
                .replace("{name}", name);
            let before = server.received_requests().await.unwrap().len();
            let (status, body) = get(&state, &target).await;
            let asked = server.received_requests().await.unwrap().len() - before;
            let body = String::from_utf8_lossy(&body).replace(repo, "{repo}");
            answers.push((status, body.replace(name, "{name}"), asked));
        }
        assert_eq!(answers[0], answers[1], "{target}");
        assert_eq!(answers[0].0, StatusCode::NOT_FOUND, "{target}");
    }
}

#[tokio::test]
async fn did_doc_advertises_xrpc_with_or_without_a_signer() {
    let (state, _server) = seeded_app().await;
    let signer = signer("did:web:indexer", 5, Some("https://indexer.oyster.cafe"));
    let state = state.with_service_did(signer.did().clone());
    let expected = json!({
        "id": "#tangled_bobbin",
        "type": "TangledBobbin",
        "serviceEndpoint": "https://indexer",
    });
    let (status, body) = get(&state, "/.well-known/did.json").await;
    assert_eq!(status, StatusCode::OK);
    let doc: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(doc["id"], signer.did().as_str());
    assert_eq!(doc["service"], json!([expected]));
    assert!(doc.get("verificationMethod").is_none());

    let original = signer.did_document();
    let state = state.with_signer(Some(Arc::new(signer)));
    let (status, body) = get(&state, "/.well-known/did.json").await;
    assert_eq!(status, StatusCode::OK);
    let doc: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(doc["id"], original["id"]);
    assert_eq!(doc["service"], json!([original["service"][0], expected]));
    let key = doc["verificationMethod"][0]["publicKeyMultibase"]
        .as_str()
        .unwrap();
    assert_eq!(
        &bs58::decode(&key[1..]).into_vec().unwrap()[..2],
        &[0xe7, 0x01]
    );
}

#[tokio::test]
async fn public_stuff_is_being_served_normally_regardless() {
    let (state, _server) = seeded_app().await;
    seed_edge(
        state.edges.unchecked_for_seeding(),
        "sh.tangled.repo.source",
        "did:plc:shore",
        "did:plc:forker",
    );
    seed_edge(
        state.edges.unchecked_for_seeding(),
        "org.tangled.feed.subscription",
        "did:plc:shore",
        "did:plc:subscriber",
    );
    let (_, forks) = get(
        &state,
        "/xrpc/org.tangled.repo.countForks?subject=did:plc:shore",
    )
    .await;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&forks).unwrap()["count"],
        json!(1)
    );
    let (_, recipients) = get(
        &state,
        "/xrpc/org.tangled.temp.notification.listRecipients?subject=did:plc:shore",
    )
    .await;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&recipients).unwrap()["dids"],
        json!(["did:plc:subscriber"])
    );
    let (_, private) = get(
        &state,
        &format!("/xrpc/org.tangled.repo.getRepoByRepoDid?repoDid={REPO}"),
    )
    .await;
    let (_, unknown) = get(
        &state,
        "/xrpc/org.tangled.repo.getRepoByRepoDid?repoDid=did:plc:unheardof",
    )
    .await;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&unknown).unwrap(),
        serde_json::from_slice::<serde_json::Value>(&private).unwrap()
    );
}
