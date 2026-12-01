use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{Coverage, CoverageWatch, EdgeStore, HydrantCursor, StreamHealth};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock, UnixMicros};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_xrpc::{AppState, Cors, ViewerOrigins, router};
use http::{Request, StatusCode};
use jacquard_common::types::did::Did;
use serde_json::{Value, json};
use tower::ServiceExt;
use url::Url;
use wiremock::MockServer;

mod common;

struct Harness {
    coverage: Arc<CoverageWatch>,
    state: AppState,
}

impl Harness {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let coverage = Arc::new(CoverageWatch::new());
        let state = AppState::new(
            Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
            SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap(),
            Arc::new(EdgeStore::new(RuntimeHasher::default())),
            coverage.clone(),
            Arc::new(
                SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap(),
            ) as Arc<dyn SearchReader>,
            Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
            Arc::new(bobbin_xrpc::default_directory()),
        );
        Self { coverage, state }
    }
}

fn coverage_request() -> Request<Body> {
    Request::builder()
        .uri("/xrpc/org.tangled.bobbin.getCoverage")
        .body(Body::empty())
        .unwrap()
}

async fn json_response(resp: axum::response::Response) -> (StatusCode, Value) {
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    let parsed: Value = serde_json::from_slice(&bytes).expect("JSON body");
    (status, parsed)
}

#[tokio::test]
async fn defaults_to_warming_at_zero() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let (status, body) = json_response(app.oneshot(coverage_request()).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ready"], json!(false));
    assert_eq!(body["eventsProcessed"], json!(0));
    assert_eq!(body["lastCursor"], json!(0));
}

#[tokio::test]
async fn reflects_warming_state() {
    let h = Harness::new().await;
    h.coverage.update(|_| Coverage::Warming {
        events_processed: 7,
        last_cursor: HydrantCursor::new(21),
    });
    let app = router(h.state.clone());
    let (status, body) = json_response(app.oneshot(coverage_request()).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ready"], json!(false));
    assert_eq!(body["eventsProcessed"], json!(7));
    assert_eq!(body["lastCursor"], json!(21));
}

#[tokio::test]
async fn reflects_ready_state() {
    let h = Harness::new().await;
    h.coverage.update(|_| Coverage::Ready {
        events_processed: 99,
        last_cursor: HydrantCursor::new(5000),
    });
    let app = router(h.state.clone());
    let (status, body) = json_response(app.oneshot(coverage_request()).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ready"], json!(true));
    assert_eq!(body["eventsProcessed"], json!(99));
    assert_eq!(body["lastCursor"], json!(5000));
}

#[tokio::test]
async fn stream_health_rides_alongside_coverage() {
    let h = Harness::new().await;
    let health = Arc::new(StreamHealth::new());
    health.disconnected(
        UnixMicros::new(1_700_000_000_000_000),
        Some("hydrant did not finish the websocket handshake within 15s"),
    );
    let app = router(h.state.clone().with_stream_health(health));
    let (status, body) = json_response(app.oneshot(coverage_request()).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["stream"]["state"], json!("backoff"));
    assert_eq!(
        body["stream"]["stateSince"],
        json!("2023-11-14T22:13:20.000Z")
    );
    assert_eq!(
        body["stream"]["lastError"],
        json!("hydrant did not finish the websocket handshake within 15s"),
    );
}

#[tokio::test]
async fn coverage_without_a_stream_health_leaves_the_field_out() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let (status, body) = json_response(app.oneshot(coverage_request()).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.get("stream").is_none(), "got {body}");
}

#[tokio::test]
async fn promotion_flips_ready_field() {
    let h = Harness::new().await;
    let app = router(h.state.clone());

    h.coverage.update(|_| Coverage::Warming {
        events_processed: 1,
        last_cursor: HydrantCursor::new(5),
    });
    let (_, before) = json_response(app.clone().oneshot(coverage_request()).await.unwrap()).await;
    assert_eq!(before["ready"], json!(false));

    h.coverage.update(|_| Coverage::Ready {
        events_processed: 2,
        last_cursor: HydrantCursor::new(9),
    });
    let (_, after) = json_response(app.oneshot(coverage_request()).await.unwrap()).await;
    assert_eq!(after["ready"], json!(true));
    assert_eq!(after["lastCursor"], json!(9));
}

const WEB_ORIGIN: &str = "https://next.tangled.org";
const COVERAGE_PATH: &str = "/xrpc/org.tangled.bobbin.getCoverage";

fn cors_state(state: AppState) -> AppState {
    state.with_cors(Cors::Origins(vec![WEB_ORIGIN.parse().unwrap()]))
}

fn preflight(origin: &str) -> Request<Body> {
    Request::builder()
        .method("OPTIONS")
        .uri(COVERAGE_PATH)
        .header("origin", origin)
        .header("access-control-request-method", "POST")
        .header(
            "access-control-request-headers",
            "authorization,content-type,atproto-proxy,atproto-accept-labelers",
        )
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn allowed_origin_preflight_lists_methods_and_headers() {
    let h = Harness::new().await;
    let response = router(cors_state(h.state))
        .oneshot(preflight(WEB_ORIGIN))
        .await
        .unwrap();
    let headers = response.headers();
    assert_eq!(
        headers.get("access-control-allow-origin").unwrap(),
        WEB_ORIGIN
    );
    assert_eq!(response.status(), StatusCode::OK);
    let methods = headers
        .get("access-control-allow-methods")
        .unwrap()
        .to_str()
        .unwrap();
    for method in ["GET", "POST", "OPTIONS"] {
        assert!(
            methods.split(',').any(|entry| entry.trim() == method),
            "{methods}"
        );
    }
    let allowed = headers
        .get("access-control-allow-headers")
        .unwrap()
        .to_str()
        .unwrap();
    for header in [
        "authorization",
        "content-type",
        "atproto-proxy",
        "atproto-accept-labelers",
    ] {
        assert!(
            allowed.split(',').any(|entry| entry.trim() == header),
            "{allowed}"
        );
    }
    assert!(
        !allowed
            .split(',')
            .any(|entry| entry.trim() == "x-tangled-viewer"),
        "{allowed}"
    );
    assert_eq!(headers.get("access-control-max-age").unwrap(), "86400");
}

const VIEWER_ORIGIN: &str = "https://tangled.org";

fn get_from(origin: &str) -> Request<Body> {
    Request::builder()
        .uri(COVERAGE_PATH)
        .header("origin", origin)
        .body(Body::empty())
        .unwrap()
}

async fn cors_headers(state: AppState, request: Request<Body>) -> http::HeaderMap {
    router(state)
        .oneshot(request)
        .await
        .unwrap()
        .headers()
        .clone()
}

fn with_viewers(state: AppState) -> AppState {
    state
        .with_cors(Cors::Any)
        .with_viewer_origins(ViewerOrigins::parse_env(VIEWER_ORIGIN).unwrap())
}

#[tokio::test]
async fn viewer_origins_leave_every_other_origin_as_it_was() {
    for request in [preflight, get_from] {
        let h = Harness::new().await;
        let before = cors_headers(h.state.clone().with_cors(Cors::Any), request(WEB_ORIGIN)).await;
        let after = cors_headers(with_viewers(h.state), request(WEB_ORIGIN)).await;
        assert_eq!(after, before);
        assert_eq!(after["access-control-allow-origin"], "*");
        assert!(after.get("access-control-allow-credentials").is_none());
    }
}

#[tokio::test]
async fn a_viewer_origin_is_answered_with_itself_and_credentials() {
    for request in [preflight, get_from] {
        let h = Harness::new().await;
        let headers = cors_headers(with_viewers(h.state), request(VIEWER_ORIGIN)).await;
        assert_eq!(headers["access-control-allow-origin"], VIEWER_ORIGIN);
        assert_eq!(headers["access-control-allow-credentials"], "true");
        let vary: Vec<_> = headers.get_all("vary").iter().collect();
        assert!(
            vary.iter()
                .any(|vary| vary.to_str().unwrap().contains("origin")),
            "{vary:?}"
        );
    }
    let h = Harness::new().await;
    let headers = cors_headers(with_viewers(h.state), preflight(VIEWER_ORIGIN)).await;
    let allowed = headers["access-control-allow-headers"].to_str().unwrap();
    assert!(
        allowed.contains("authorization") && allowed.contains("content-type"),
        "{allowed}"
    );
    let methods = headers["access-control-allow-methods"].to_str().unwrap();
    assert!(methods.contains("POST"), "{methods}");
}

#[tokio::test]
async fn without_viewer_origins_a_typed_in_url_names_no_viewer() {
    let signer = Arc::new(common::signer("did:web:bobbin.example", 5, None));
    let viewer = Did::new_static("did:plc:nel").unwrap();
    let cookie = signer.viewer_token(&viewer, common::now(), 60);
    let typed = || {
        Request::builder()
            .uri(COVERAGE_PATH)
            .header("cookie", format!("__Host-tangled.api.viewer={cookie}"))
            .header("sec-fetch-site", "none")
            .body(Body::empty())
            .unwrap()
    };
    let state = Harness::new().await.state.with_signer(Some(signer));
    let named = cors_headers(with_viewers(state.clone()), typed()).await;
    assert_eq!(named["cache-control"], "private");
    let unnamed = cors_headers(state.with_cors(Cors::Any), typed()).await;
    assert!(unnamed.get("cache-control").is_none());
}

#[tokio::test]
async fn a_browser_page_gets_no_cors_answer_for_a_viewer_token() {
    let path = "/xrpc/org.tangled.temp.viewer.createToken";
    type Setup = fn(AppState) -> AppState;
    let setups: [(Setup, &str); 2] = [(cors_state, WEB_ORIGIN), (with_viewers, VIEWER_ORIGIN)];
    for (setup, origin) in setups {
        let mut preflight = preflight(origin);
        *preflight.uri_mut() = path.parse().unwrap();
        let post = Request::post(path)
            .header("origin", origin)
            .body(Body::empty())
            .unwrap();
        for request in [preflight, post] {
            let h = Harness::new().await;
            let response = router(setup(h.state)).oneshot(request).await.unwrap();
            assert!(
                !response
                    .headers()
                    .keys()
                    .any(|name| name.as_str().starts_with("access-control-")),
                "{:?}",
                response.headers()
            );
        }
    }
}

#[tokio::test]
async fn disallowed_origin_has_no_acao() {
    let h = Harness::new().await;
    let response = router(cors_state(h.state))
        .oneshot(preflight("https://other.tangled.org"))
        .await
        .unwrap();
    assert!(
        response
            .headers()
            .get("access-control-allow-origin")
            .is_none()
    );
}

#[tokio::test]
async fn unset_origins_keep_responses_without_cors_headers() {
    let h = Harness::new().await;
    let app = router(h.state);
    let preflight = app.clone().oneshot(preflight(WEB_ORIGIN)).await.unwrap();
    let get = app
        .oneshot(
            Request::builder()
                .uri(COVERAGE_PATH)
                .header("origin", WEB_ORIGIN)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    for response in [preflight, get] {
        assert!(
            !response
                .headers()
                .keys()
                .any(|name| name.as_str().starts_with("access-control-"))
        );
    }
}

#[tokio::test]
async fn allowed_origin_get_has_acao() {
    let h = Harness::new().await;
    let response = router(cors_state(h.state))
        .oneshot(
            Request::builder()
                .uri(COVERAGE_PATH)
                .header("origin", WEB_ORIGIN)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-origin")
            .unwrap(),
        WEB_ORIGIN
    );
}

#[tokio::test]
async fn any_origin_allows_preflight_and_get() {
    let h = Harness::new().await;
    let app = router(h.state.with_cors(Cors::Any));
    let preflight = app
        .clone()
        .oneshot(preflight("https://elsewhere.example"))
        .await
        .unwrap();
    assert_eq!(preflight.status(), StatusCode::OK);
    assert_eq!(
        preflight
            .headers()
            .get("access-control-allow-origin")
            .unwrap(),
        "*"
    );
    assert!(
        preflight
            .headers()
            .get("access-control-allow-methods")
            .is_some()
    );
    assert!(
        preflight
            .headers()
            .get("access-control-allow-headers")
            .is_some()
    );
    let get = app
        .oneshot(
            Request::builder()
                .uri(COVERAGE_PATH)
                .header("origin", "https://another.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get.status(), StatusCode::OK);
    assert_eq!(
        get.headers().get("access-control-allow-origin").unwrap(),
        "*"
    );
}

fn ready_request() -> Request<Body> {
    Request::builder()
        .uri("/_ready")
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn ready_returns_503_when_warming() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let (status, body) = json_response(app.oneshot(ready_request()).await.unwrap()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["ready"], json!(false));
    assert_eq!(body["eventsProcessed"], json!(0));
}

#[tokio::test]
async fn ready_returns_200_when_promoted() {
    let h = Harness::new().await;
    h.coverage.update(|_| Coverage::Ready {
        events_processed: 42,
        last_cursor: HydrantCursor::new(100),
    });
    let app = router(h.state.clone());
    let (status, body) = json_response(app.oneshot(ready_request()).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ready"], json!(true));
    assert_eq!(body["eventsProcessed"], json!(42));
    assert_eq!(body["lastCursor"], json!(100));
}
