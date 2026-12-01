use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{CoverageWatch, EdgeStore};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_xrpc::{AppState, PocketProxy, router};
use http::{Request, StatusCode};
use serde_json::json;
use tower::ServiceExt;
use url::Url;
use wiremock::matchers::{body_json_string, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const GET_PREFERENCES: &str = "com.bad-example.pocket.getPreferences";
const PUT_PREFERENCES: &str = "com.bad-example.pocket.putPreferences";
const GET_RECORD: &str = "com.bad-example.pocket.getRecord";
const PUT_RECORD: &str = "com.bad-example.pocket.putRecord";
const DELETE_RECORD: &str = "com.bad-example.pocket.deleteRecord";
// the aud names the app, not bobbin: pocket keys what it stores by it
const TOKEN: &str = "Bearer minted-for-did:web:tangled.org";
const PREFS: &str =
    r#"{"preferences":[{"$type":"org.tangled.temp.actor.defs#savedKnotPref","items":[]}]}"#;

async fn app(pocket: Option<&MockServer>) -> axum::Router {
    let slingshot = MockServer::start().await;
    let clock = Arc::new(SystemClock::new());
    let state = AppState::new(
        Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
        SlingshotClient::with_default_http(Url::parse(&slingshot.uri()).unwrap()).unwrap(),
        Arc::new(EdgeStore::new(RuntimeHasher::default())),
        Arc::new(CoverageWatch::new()),
        Arc::new(SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, clock).unwrap())
            as Arc<dyn SearchReader>,
        Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
        Arc::new(bobbin_xrpc::default_directory()),
    )
    .with_pocket(
        pocket.map(|server| Arc::new(PocketProxy::new(&Url::parse(&server.uri()).unwrap()))),
    );
    router(state)
}

fn signed(nsid: &str, body: Option<&str>) -> Request<Body> {
    let builder = Request::builder()
        .uri(format!("/xrpc/{nsid}"))
        .header("authorization", TOKEN);
    match body {
        Some(json) => builder
            .method("POST")
            .header("content-type", "application/json")
            .body(Body::from(json.to_owned()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

async fn text(response: axum::response::Response) -> String {
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    String::from_utf8(body.to_vec()).unwrap()
}

#[tokio::test]
async fn get_carries_the_token_and_hands_back_what_pocket_said() {
    let pocket = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/xrpc/{GET_PREFERENCES}")))
        .and(header("authorization", TOKEN))
        .respond_with(ResponseTemplate::new(200).set_body_raw(PREFS, "application/json"))
        .mount(&pocket)
        .await;

    let response = app(Some(&pocket))
        .await
        .oneshot(signed(GET_PREFERENCES, None))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(text(response).await, PREFS);
}

#[tokio::test]
async fn put_carries_the_token_and_the_body() {
    let pocket = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("/xrpc/{PUT_PREFERENCES}")))
        .and(header("authorization", TOKEN))
        .and(body_json_string(PREFS))
        .respond_with(ResponseTemplate::new(200))
        .mount(&pocket)
        .await;

    let response = app(Some(&pocket))
        .await
        .oneshot(signed(PUT_PREFERENCES, Some(PREFS)))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
}

const DECLARATION: &str = r#"{"collection":"org.tangled.repo.declaration","rkey":"shell-cove","record":{"repo":"did:plc:reef"}}"#;

#[tokio::test]
async fn get_record_carries_its_query_and_the_token() {
    let pocket = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/xrpc/{GET_RECORD}")))
        .and(header("authorization", TOKEN))
        .and(query_param("collection", "org.tangled.repo.declaration"))
        .and(query_param("rkey", "shell-cove"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(PREFS, "application/json"))
        .mount(&pocket)
        .await;

    let nsid = format!("{GET_RECORD}?collection=org.tangled.repo.declaration&rkey=shell-cove");
    let response = app(Some(&pocket))
        .await
        .oneshot(signed(&nsid, None))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(text(response).await, PREFS);
}

#[tokio::test]
async fn record_writes_carry_the_token_and_the_body() {
    for nsid in [PUT_RECORD, DELETE_RECORD] {
        let pocket = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(format!("/xrpc/{nsid}")))
            .and(header("authorization", TOKEN))
            .and(body_json_string(DECLARATION))
            .respond_with(ResponseTemplate::new(200))
            .mount(&pocket)
            .await;

        let response = app(Some(&pocket))
            .await
            .oneshot(signed(nsid, Some(DECLARATION)))
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK, "{nsid}");
    }
}

#[tokio::test]
async fn pockets_own_refusal_reaches_the_caller_intact() {
    let pocket = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(400).set_body_json(
                json!({"error": "NotFound", "message": "could not find prefs for u"}),
            ),
        )
        .mount(&pocket)
        .await;

    let response = app(Some(&pocket))
        .await
        .oneshot(signed(GET_PREFERENCES, None))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(text(response).await.contains("could not find prefs for u"));
}

#[tokio::test]
async fn a_call_with_no_token_never_reaches_pocket() {
    let pocket = MockServer::start().await;

    let response = app(Some(&pocket))
        .await
        .oneshot(
            Request::builder()
                .uri(format!("/xrpc/{GET_PREFERENCES}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(pocket.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_unconfigured_pocket_answers_not_implemented() {
    let response = app(None)
        .await
        .oneshot(signed(GET_PREFERENCES, None))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
}
