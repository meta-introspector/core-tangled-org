use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::extract::ConnectInfo;
use bobbin_edge_index::{CoverageWatch, EdgeStore};
use bobbin_knot_proxy::MirrorProxy;
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_xrpc::{AppState, Cors, router};
use http::{Request, StatusCode};
use serde_json::json;
use tower::ServiceExt;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SOCKET: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4321);
const REPO_DID: &str = "did:plc:periwinkle";
const DELETE_BRANCH: &str = "org.tangled.temp.git.deleteBranch";
const FROM_MIRROR: &str = r#"{"served_by":"mirror"}"#;

fn ok_from_mirror() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(FROM_MIRROR, "application/json")
}

async fn paths(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.path().to_owned())
        .collect()
}

struct Harness {
    mirror: MockServer,
    state: AppState,
}

impl Harness {
    async fn new() -> Self {
        Self::with_public_url(None).await
    }

    async fn with_public_url(public: Option<&str>) -> Self {
        let mirror = MockServer::start().await;
        let clock = Arc::new(SystemClock::new());
        let proxy = MirrorProxy::new(
            &Url::parse(&mirror.uri()).unwrap(),
            clock.clone(),
            RuntimeHasher::default(),
        )
        .unwrap();
        let proxy = match public {
            Some(url) => proxy.with_public_hsot_url(&Url::parse(url).unwrap()).unwrap(),
            None => proxy,
        };
        let mirror_proxy = Arc::new(proxy);
        let state = AppState::new(
            Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
            SlingshotClient::with_default_http(Url::parse("http://127.0.0.1:9/").unwrap()).unwrap(),
            Arc::new(EdgeStore::new(RuntimeHasher::default())),
            Arc::new(CoverageWatch::new()),
            Arc::new(SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, clock).unwrap())
                as Arc<dyn SearchReader>,
            Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
            Arc::new(bobbin_xrpc::default_directory()),
        )
        .with_mirror(Some(mirror_proxy));

        Self { mirror, state }
    }
}

async fn post_delete_branch(h: &Harness, token: Option<&str>) -> (StatusCode, String) {
    let builder = Request::builder()
        .method("POST")
        .uri(format!("/xrpc/{DELETE_BRANCH}"))
        .header("content-type", "application/json")
        .extension(ConnectInfo(SOCKET));
    let builder = match token {
        Some(value) => builder.header("authorization", value),
        None => builder,
    };
    let body = json!({ "repo": REPO_DID, "branch": "scratch" }).to_string();
    let resp = router(h.state.clone())
        .oneshot(builder.body(Body::from(body)).unwrap())
        .await
        .expect("router infallible");
    let status = resp.status();
    let body = to_bytes(resp.into_body(), 64 * 1024).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn a_mirror_procedure_forwards_the_body_and_the_bearer() {
    let h = Harness::new().await;
    Mock::given(method("POST"))
        .and(path(format!("/xrpc/{DELETE_BRANCH}")))
        .respond_with(ok_from_mirror())
        .mount(&h.mirror)
        .await;

    let (status, body) = post_delete_branch(&h, Some("Bearer push-token")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, FROM_MIRROR);

    let sent = h.mirror.received_requests().await.unwrap();
    let sent = sent.last().expect("the mirror was asked");
    assert_eq!(sent.method, wiremock::http::Method::POST);
    assert_eq!(
        sent.headers.get("authorization").unwrap(),
        "Bearer push-token"
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&sent.body).unwrap(),
        json!({ "repo": REPO_DID, "branch": "scratch" })
    );
}

#[tokio::test]
async fn a_mirror_procedure_without_a_bearer_never_reaches_the_mirror() {
    let h = Harness::new().await;
    let (status, _) = post_delete_branch(&h, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(paths(&h.mirror).await.is_empty());
}

async fn get_archive(h: &Harness, rev: &str) -> http::Response<Body> {
    let uri = format!(
        "/xrpc/org.tangled.temp.git.getArchive?repo={REPO_DID}&ref={rev}&format=zip&prefix=src%2Fkelp"
    );
    router(h.state.clone())
        .oneshot(
            Request::builder()
                .uri(uri)
                .extension(ConnectInfo(SOCKET))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router infallible")
}

#[tokio::test]
async fn an_archive_redirects_to_the_mirror_without_passing_through() {
    let h = Harness::new().await;
    let commit = "6f1d3a2b4c5d6e7f8091a2b3c4d5e6f708192a3b";
    for (rev, cache) in [(commit, "public, max-age=86400"), ("main", "no-cache")] {
        let resp = get_archive(&h, rev).await;
        assert_eq!(resp.status(), StatusCode::FOUND, "{rev}");
        let location = Url::parse(resp.headers()["location"].to_str().unwrap()).unwrap();
        assert_eq!(
            location.as_str().split('?').next().unwrap(),
            format!("{}/xrpc/org.tangled.temp.git.getArchive", h.mirror.uri()),
        );
        let query: Vec<(String, String)> = location.query_pairs().into_owned().collect();
        let want = [
            ("repo", REPO_DID),
            ("ref", rev),
            ("format", "zip"),
            ("prefix", "src/kelp"),
        ];
        assert_eq!(query, want.map(|(k, v)| (k.to_owned(), v.to_owned())));
        assert_eq!(resp.headers()["cache-control"], cache, "{rev}");
    }
    assert!(paths(&h.mirror).await.is_empty());
}

#[tokio::test]
async fn an_archive_redirects_to_the_public_mirror_while_reads_use_the_internal_one() {
    let h = Harness::with_public_url(Some("https://mirror.tangled.network")).await;
    let resp = get_archive(&h, "main").await;
    assert_eq!(resp.status(), StatusCode::FOUND);
    let location = resp.headers()["location"].to_str().unwrap();
    assert!(
        location.starts_with("https://mirror.tangled.network/xrpc/org.tangled.temp.git.getArchive?"),
        "{location}"
    );
    assert_eq!(
        h.state.mirror.as_ref().unwrap().host().url().as_str(),
        Url::parse(&h.mirror.uri()).unwrap().as_str(),
    );
}

#[tokio::test]
async fn a_cross_repo_mirror_query_forwards_every_repo() {
    let h = Harness::new().await;
    Mock::given(method("GET"))
        .and(path("/xrpc/org.tangled.temp.git.listCommits"))
        .respond_with(ok_from_mirror())
        .mount(&h.mirror)
        .await;

    let resp = router(h.state.clone())
        .oneshot(
            Request::builder()
                .uri("/xrpc/org.tangled.temp.git.listCommits?repos=did:plc:fork&repos=did:plc:upstream&ranges=a..b")
                .extension(ConnectInfo(SOCKET))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router infallible");
    assert_eq!(resp.status(), StatusCode::OK);

    let sent = h.mirror.received_requests().await.unwrap();
    let repos: Vec<String> = sent
        .last()
        .expect("the mirror was asked")
        .url
        .query_pairs()
        .filter(|(key, _)| key == "repos")
        .map(|(_, value)| value.into_owned())
        .collect();
    assert_eq!(repos, ["did:plc:fork", "did:plc:upstream"]);
}

#[tokio::test]
async fn a_busy_mirror_forwards_its_retry_delay() {
    let h = Harness::new().await;
    Mock::given(method("GET"))
        .and(path("/xrpc/org.tangled.temp.git.getTree"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "3"))
        .mount(&h.mirror)
        .await;

    let resp = router(h.state.with_cors(Cors::Any))
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/xrpc/org.tangled.temp.git.getTree?repo={REPO_DID}"
                ))
                .extension(ConnectInfo(SOCKET))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router infallible");
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(resp.headers()["retry-after"], "3");
    assert!(
        resp.headers()["access-control-expose-headers"]
            .to_str()
            .unwrap()
            .split(',')
            .any(|header| header.trim() == "retry-after")
    );
}

#[tokio::test]
async fn a_ref_log_forwards_the_path_it_is_filtered_by() {
    let h = Harness::new().await;
    Mock::given(method("GET"))
        .and(path("/xrpc/org.tangled.temp.git.listCommitsByRef"))
        .respond_with(ok_from_mirror())
        .mount(&h.mirror)
        .await;

    let resp = router(h.state.clone())
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/xrpc/org.tangled.temp.git.listCommitsByRef?repo={REPO_DID}&ranges=main&path=src%2Fa%20b.rs"
                ))
                .extension(ConnectInfo(SOCKET))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router infallible");
    assert_eq!(resp.status(), StatusCode::OK);

    let sent = h.mirror.received_requests().await.unwrap();
    let query: Vec<(String, String)> = sent
        .last()
        .expect("the mirror was asked")
        .url
        .query_pairs()
        .into_owned()
        .collect();
    assert!(query.contains(&("path".to_owned(), "src/a b.rs".to_owned())));
}

#[tokio::test]
async fn ticket_events_forward_to_the_mirror() {
    let h = Harness::new().await;
    Mock::given(method("GET"))
        .and(path("/xrpc/org.tangled.temp.track.listTicketEvents"))
        .respond_with(ok_from_mirror())
        .expect(1)
        .mount(&h.mirror)
        .await;

    let resp = router(h.state.clone())
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/xrpc/org.tangled.temp.track.listTicketEvents?ticket=at://{REPO_DID}/org.tangled.track.ticket/3abc"
                ))
                .extension(ConnectInfo(SOCKET))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router infallible");
    assert_eq!(resp.status(), StatusCode::OK);
}
