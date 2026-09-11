use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{
    CoverageWatch, EdgeStore, RecordOutcome, Rejection, Settlement, Settlements, StateIndex,
};
use bobbin_knot_proxy::{KnotHttpConfig, KnotProxy, KnotProxyConfig};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_xrpc::{AppState, MaxAwaiting, router};
use http::{Request, StatusCode};
use jacquard_common::DefaultStr;
use jacquard_common::types::string::AtUri;
use serde_json::{Value, json};
use tower::ServiceExt;
use url::Url;
use wiremock::MockServer;

const STAR: &str = "at://did:plc:alice/sh.tangled.feed.star/3l";
const SUBSCRIPTION: &str = "at://did:plc:alice/org.tangled.feed.subscription/3l";

const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";
const CID2: &str = "bafkreigh2akiscaildc7gnvtklbsfhdgwz72eolmpckbqr5ej26byp3uli";

struct Harness {
    settlements: Arc<Settlements>,
    state: AppState,
}

impl Harness {
    async fn new() -> Self {
        Self::with_max_awaiting(MaxAwaiting::default()).await
    }

    async fn with_max_awaiting(max: MaxAwaiting) -> Self {
        let server = MockServer::start().await;
        let settlements = Arc::new(Settlements::new());
        let state = AppState::new(
            Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
            SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap(),
            Arc::new(EdgeStore::new(RuntimeHasher::default())),
            Arc::new(StateIndex::new(RuntimeHasher::default())),
            Arc::new(StateIndex::new(RuntimeHasher::default())),
            Arc::new(CoverageWatch::new()),
            Arc::new(
                KnotProxy::new(
                    KnotProxyConfig::default(),
                    KnotHttpConfig::default(),
                    Arc::new(SystemClock::new()),
                    RuntimeHasher::default(),
                )
                .unwrap(),
            ),
            Arc::new(
                SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap(),
            ) as Arc<dyn SearchReader>,
            Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
            Arc::new(bobbin_xrpc::default_directory()),
        )
        .with_settlements(settlements.clone())
        .with_max_awaiting(max);
        Self { settlements, state }
    }

    async fn ask(&self, uri: &str, cid: Option<&str>) -> (StatusCode, Value) {
        let resp = router(self.state.clone())
            .oneshot(request(uri, cid))
            .await
            .unwrap();
        json_response(resp).await
    }
}

fn request(uri: &str, cid: Option<&str>) -> Request<Body> {
    let query = match cid {
        Some(cid) => format!("uri={}&cid={cid}", urlencoding(uri)),
        None => format!("uri={}", urlencoding(uri)),
    };
    Request::builder()
        .uri(format!("/xrpc/sh.tangled.bobbin.awaitRecord?{query}"))
        .body(Body::empty())
        .unwrap()
}

fn urlencoding(raw: &str) -> String {
    raw.replace(':', "%3A").replace('/', "%2F")
}

async fn json_response(resp: axum::response::Response) -> (StatusCode, Value) {
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    let parsed: Value = serde_json::from_slice(&bytes).expect("JSON body");
    (status, parsed)
}

fn settlement(uri: &str, cid: Option<&str>, outcome: RecordOutcome) -> Settlement {
    Settlement {
        source: AtUri::<DefaultStr>::new_owned(uri).unwrap(),
        cid: cid.map(|c| c.parse().unwrap()),
        outcome,
    }
}

// the paused clock only moves when something parks, so a zero elapsed proves the
// recent cache answered without waiting at all
#[tokio::test(start_paused = true)]
async fn reports_a_record_that_already_landed() {
    let h = Harness::new().await;
    h.settlements
        .settle(settlement(STAR, Some(CID), RecordOutcome::Indexed));
    let start = tokio::time::Instant::now();
    let (status, body) = h.ask(STAR, Some(CID)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "status": "indexed", "cid": CID }));
    assert_eq!(start.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn reports_why_a_record_was_rejected() {
    let h = Harness::new().await;
    h.settlements.settle(settlement(
        STAR,
        Some(CID),
        RecordOutcome::rejected(Rejection::Undecodable, None),
    ));
    let (status, body) = h.ask(STAR, Some(CID)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({ "status": "rejected", "cid": CID, "reason": "undecodable" })
    );
}

#[tokio::test(start_paused = true)]
async fn a_rejection_carries_its_underlying_error() {
    let h = Harness::new().await;
    h.settlements.settle(settlement(
        STAR,
        Some(CID),
        RecordOutcome::rejected(Rejection::Undecodable, Some("invalid type: integer `17`")),
    ));
    let (_, body) = h.ask(STAR, Some(CID)).await;
    assert_eq!(
        body,
        json!({
            "status": "rejected",
            "cid": CID,
            "reason": "undecodable",
            "detail": "invalid type: integer `17`",
        })
    );
}

#[tokio::test(start_paused = true)]
async fn a_delete_reports_no_cid() {
    let h = Harness::new().await;
    h.settlements
        .settle(settlement(STAR, None, RecordOutcome::Deleted));
    let (status, body) = h.ask(STAR, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "status": "deleted" }));
}

// a delete has no cid anywhere in the protocol, so asking for one cannot be answered
#[tokio::test(start_paused = true)]
async fn a_cid_never_matches_a_delete() {
    let h = Harness::new().await;
    h.settlements
        .settle(settlement(STAR, None, RecordOutcome::Deleted));
    let (status, _) = h.ask(STAR, Some(CID)).await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
}

// join! polls the request first, so it is parked on the waiter by the time the
// settlement lands
#[tokio::test(start_paused = true)]
async fn answers_a_record_that_lands_mid_request() {
    let h = Harness::new().await;
    let settlements = h.settlements.clone();
    let (answer, ()) = tokio::join!(h.ask(STAR, Some(CID)), async {
        settlements.settle(settlement(STAR, Some(CID), RecordOutcome::Indexed));
    });
    let (status, body) = answer;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "status": "indexed", "cid": CID }));
}

#[tokio::test(start_paused = true)]
async fn a_record_that_never_lands_runs_out() {
    let h = Harness::new().await;
    let start = tokio::time::Instant::now();
    let (status, body) = h.ask(STAR, Some(CID)).await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(body["error"], "NotSettled");
    // the record never settles, so the wait lasts the whole timeout
    assert_eq!(start.elapsed(), Duration::from_secs(5));
}

// a different revision of the same record is not an answer
#[tokio::test(start_paused = true)]
async fn another_revision_does_not_answer() {
    let h = Harness::new().await;
    h.settlements
        .settle(settlement(STAR, Some(CID), RecordOutcome::Indexed));
    let (status, _) = h.ask(STAR, Some(CID2)).await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
}

#[tokio::test(start_paused = true)]
async fn reports_a_record_outside_the_sh_namespace() {
    let h = Harness::new().await;
    h.settlements
        .settle(settlement(SUBSCRIPTION, Some(CID), RecordOutcome::Indexed));
    let (status, body) = h.ask(SUBSCRIPTION, Some(CID)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "status": "indexed", "cid": CID }));
}

#[tokio::test(start_paused = true)]
async fn a_collection_bobbin_never_sees_fails_fast() {
    let h = Harness::new().await;
    let (status, body) = h
        .ask("at://did:plc:alice/app.bsky.feed.post/3l", None)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidRequest");
}

#[tokio::test(start_paused = true)]
async fn a_uri_without_a_collection_fails_fast() {
    let h = Harness::new().await;
    let (status, body) = h.ask("at://did:plc:alice", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidRequest");
}

#[tokio::test(start_paused = true)]
async fn a_uri_without_an_rkey_fails_fast() {
    let h = Harness::new().await;
    let (status, body) = h.ask("at://did:plc:alice/sh.tangled.feed.star", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidRequest");
}

// the indexed uri is always did-based, so a handle would never match
#[tokio::test(start_paused = true)]
async fn a_handle_authority_fails_fast() {
    let h = Harness::new().await;
    let (status, body) = h
        .ask("at://alice.example/sh.tangled.feed.star/3l", None)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidRequest");
}

// paused time turns a slow-path wait into a 504, so the 400 proves this never parked
#[tokio::test(start_paused = true)]
async fn a_bad_cid_does_not_burn_the_wait() {
    let h = Harness::new().await;
    let (status, body) = h.ask(STAR, Some("notacid")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidRequest");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("cid:"),
        "message should name the bad field, got {body}"
    );
}

// join! polls the first ask onto the permit before the second one runs, so the
// overload lands without waiting on a clock
#[tokio::test(start_paused = true)]
async fn respects_concurrency_limit() {
    let h = Harness::with_max_awaiting(MaxAwaiting::new(1)).await;

    let ((status1, body1), (status2, body2)) = tokio::join!(h.ask(STAR, Some(CID)), async {
        let overloaded = h.ask(STAR, Some(CID2)).await;
        h.settlements
            .settle(settlement(STAR, Some(CID), RecordOutcome::Indexed));
        overloaded
    });
    assert_eq!(status2, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body2["error"], "Overloaded");
    assert_eq!(status1, StatusCode::OK);
    assert_eq!(body1, json!({ "status": "indexed", "cid": CID }));

    // the first ask handed its permit back on the way out
    let (status3, body3) = h.ask(STAR, Some(CID2)).await;
    assert_eq!(status3, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(body3["error"], "NotSettled");
}
