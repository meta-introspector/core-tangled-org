use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{CoverageWatch, EdgeStore};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{OsEntropy, ReqwestHttp, RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_space_sync::ServiceSigner;
use bobbin_testkit::{did, nsid};
use bobbin_xrpc::{AppState, CodeSearch, router};
use http::{Request, StatusCode};
use jacquard_common::deps::fluent_uri::Uri;
use jacquard_identity::JacquardResolver;
use jacquard_identity::resolver::{DidStep, PlcSource, ResolverOptions};
use k256::ecdsa::SigningKey;
use tower::ServiceExt;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const BOBBIN: &str = "did:web:bobbin.test";
const CALLER: &str = "did:plc:abcdefghijklmnopqrstuvwx";
const REPO: &str = "did:plc:repoabcdefghijklmnopqrst";
const GET_REPO: &str = "org.tangled.repo.getRepoByRepoDid";
const SEARCH_CODE: &str = "org.tangled.temp.search.searchCode";

fn caller() -> ServiceSigner {
    signer_for(CALLER)
}

fn signer_for(issuer: &str) -> ServiceSigner {
    let key = SigningKey::from_slice(&[9u8; 32]).unwrap();
    let mut bytes = vec![0x81, 0x26];
    bytes.extend_from_slice(&key.to_bytes());
    ServiceSigner::new(
        did(issuer),
        &format!("z{}", bs58::encode(bytes).into_string()),
        None,
        &OsEntropy,
    )
    .unwrap()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// the caller's did doc is served by `plc`
async fn app(plc: &MockServer, signer: &ServiceSigner) -> axum::Router {
    Mock::given(method("GET"))
        .and(path(format!("/{CALLER}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(signer.did_document()))
        .mount(plc)
        .await;
    let directory = JacquardResolver::new(
        ReqwestHttp::new(reqwest::Client::new()),
        ResolverOptions {
            did_order: vec![DidStep::DidWebHttps, DidStep::PlcHttp],
            ..Default::default()
        },
    )
    .with_plc_source(PlcSource::PlcDirectory {
        base: Uri::parse(format!("{}/", plc.uri()).as_str())
            .unwrap()
            .to_owned(),
    });
    let base = Url::parse(&plc.uri()).unwrap();
    let state = AppState::new(
        Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
        SlingshotClient::with_default_http(base.clone()).unwrap(),
        Arc::new(EdgeStore::new(RuntimeHasher::default())),
        Arc::new(CoverageWatch::new()),
        Arc::new(SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap())
            as Arc<dyn SearchReader>,
        Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
        Arc::new(directory),
    )
    .with_codesearch(Some(Arc::new(CodeSearch::new(&base).unwrap())))
    .with_service_did(did(BOBBIN));
    router(state)
}

fn target(lxm: &str) -> String {
    match lxm {
        SEARCH_CODE => format!("/xrpc/{SEARCH_CODE}?q=fn+main"),
        _ => format!("/xrpc/{GET_REPO}?repoDid={REPO}"),
    }
}

async fn call(app: axum::Router, route: &str, token: &str) -> (StatusCode, String) {
    let response = app
        .oneshot(
            Request::get(target(route))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, String::from_utf8_lossy(&body).into_owned())
}

async fn resolutions(plc: &MockServer) -> usize {
    plc.received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == format!("/{CALLER}"))
        .count()
}

#[tokio::test]
async fn a_token_for_the_route_it_calls_is_accepted() {
    let plc = MockServer::start().await;
    let signer = caller();
    let token = signer.token(&did(BOBBIN), &nsid(GET_REPO), now());
    let (status, body) = call(app(&plc, &signer).await, GET_REPO, &token).await;
    assert_ne!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(resolutions(&plc).await, 1);
}

#[tokio::test]
async fn a_token_for_another_audience_never_resolves_its_issuer() {
    let plc = MockServer::start().await;
    let signer = caller();
    let token = signer.token(&did("did:web:other.test"), &nsid(GET_REPO), now());
    let (status, body) = call(app(&plc, &signer).await, GET_REPO, &token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(resolutions(&plc).await, 0, "{body}");
}

#[tokio::test]
async fn an_expired_token_never_resolves_its_issuer() {
    let plc = MockServer::start().await;
    let signer = caller();
    let token = signer.token(&did(BOBBIN), &nsid(GET_REPO), now() - 3600);
    let (status, body) = call(app(&plc, &signer).await, GET_REPO, &token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(resolutions(&plc).await, 0, "{body}");
}

#[tokio::test]
async fn a_token_minted_for_another_method_is_refused_on_every_route() {
    for (route, minted_for) in [(GET_REPO, SEARCH_CODE), (SEARCH_CODE, GET_REPO)] {
        let plc = MockServer::start().await;
        let signer = caller();
        let token = signer.token(&did(BOBBIN), &nsid(minted_for), now());
        let (status, body) = call(app(&plc, &signer).await, route, &token).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{route}: {body}");
        assert!(
            body.contains("method binding") && body.contains(route),
            "{route}: {body}"
        );
        assert_eq!(resolutions(&plc).await, 0, "{route}: {body}");
    }
}

// jacquard panics building a url for an encoded host
#[tokio::test]
async fn a_percent_encoded_did_web_issuer_is_refused() {
    let plc = MockServer::start().await;
    let signer = signer_for("did:web:127.0.0.1%3A6060");
    let token = signer.token(&did(BOBBIN), &nsid(GET_REPO), now());
    let (status, body) = call(app(&plc, &caller()).await, GET_REPO, &token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
}
