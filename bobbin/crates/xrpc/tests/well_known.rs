use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{CoverageWatch, EdgeStore, StateIndex};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_xrpc::{AppState, router};
use http::{Request, StatusCode};
use jacquard_common::types::did::Did;
use serde_json::Value;
use tower::ServiceExt;
use url::Url;

fn state(service_did: &str) -> AppState {
    AppState::new(
        Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
        SlingshotClient::with_default_http(Url::parse("http://127.0.0.1:9").unwrap()).unwrap(),
        Arc::new(EdgeStore::new(RuntimeHasher::default())),
        Arc::new(StateIndex::new(RuntimeHasher::default())),
        Arc::new(StateIndex::new(RuntimeHasher::default())),
        Arc::new(CoverageWatch::new()),
        Arc::new(SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap())
            as Arc<dyn SearchReader>,
        Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
        Arc::new(bobbin_xrpc::default_directory()),
    )
    .with_service_did(Did::new_owned(service_did).unwrap())
}

async fn get(state: AppState, uri: &str) -> (StatusCode, Vec<u8>) {
    let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let resp = router(state).oneshot(req).await.unwrap();
    let status = resp.status();
    (
        status,
        to_bytes(resp.into_body(), 1 << 20).await.unwrap().to_vec(),
    )
}

#[tokio::test]
async fn did_doc_points_at_the_service_host() {
    let (status, body) = get(state("did:web:api.tangled.org"), "/.well-known/did.json").await;
    assert_eq!(status, StatusCode::OK);
    let doc: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(doc["id"], "did:web:api.tangled.org");
    assert_eq!(
        doc["service"][0]["serviceEndpoint"],
        "https://api.tangled.org"
    );
}

#[tokio::test]
async fn no_did_doc_for_a_plc_service_did() {
    let (status, _) = get(
        state("did:plc:wshs7t2adsemcrrd4snkeqli"),
        "/.well-known/did.json",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
