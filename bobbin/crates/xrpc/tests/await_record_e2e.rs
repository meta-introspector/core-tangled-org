//! a record arriving over the hydrant stream has to answer an awaitRecord call
//! through the same Settlements bobbin wires up in main

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{
    ClaimIndex, CoverageWatch, EdgeStore, HydrantCursor, ParsedCid, RecordOutcome, Settlement,
    Settlements, StreamHealth,
};
use bobbin_ingest::{IngestConfig, IngestRuntime, RepoIdResolver, run as run_ingest};
use bobbin_record_lru::{CacheCapacity, LruRecordStore, RecordStore};
use bobbin_resolver::IdentityResolver;
use bobbin_runtime::{
    MemWsResponder, MemWsServerFuture, MemWsTransport, OsEntropy, RuntimeHasher, SystemClock,
    WsMessage,
};
use bobbin_search::{
    CommittedFuture, DEFAULT_WRITER_HEAP_BYTES, LabelKeysFuture, SearchError, SearchIndex,
    SearchReadFuture, SearchReader, SearchRequest,
};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_types::search::NoopSearchSink;
use bobbin_xrpc::{AppState, router};
use http::{Request, StatusCode};
use jacquard_common::types::string::AtUri;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;
use url::Url;
use wiremock::MockServer;

const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";
const STAR: &str = "at://did:plc:woof/org.tangled.feed.star/abcabcabcabcz";

struct Hydrant {
    frames: Vec<String>,
}

impl MemWsResponder for Hydrant {
    fn spawn_server(
        &self,
        _url: Url,
        mut recv: mpsc::UnboundedReceiver<WsMessage>,
        send: mpsc::Sender<WsMessage>,
    ) -> MemWsServerFuture {
        let frames = self.frames.clone();
        Box::pin(async move {
            for frame in frames {
                let _ = send.send(WsMessage::Text(frame)).await;
            }
            while recv.recv().await.is_some() {}
        })
    }
}

fn star_frame() -> String {
    json!({
        "id": 1,
        "type": "record",
        "record": {
            "live": true,
            "did": "did:plc:woof",
            "rev": "3lzzzzzzzzz2a",
            "collection": "org.tangled.feed.star",
            "rkey": "abcabcabcabcz",
            "action": "create",
            "cid": CID,
            "record": {
                "$type": "org.tangled.feed.star",
                "createdAt": "2026-05-01T00:00:00Z",
                "subject": {
                    "$type": "org.tangled.feed.star#record",
                    "record": { "uri": "at://did:plc:meow/sh.tangled.repo/reporkeyabcde", "cid": CID },
                },
            }
        }
    })
    .to_string()
}

#[tokio::test]
async fn a_record_off_the_stream_answers_an_await() {
    let slingshot_server = MockServer::start().await;
    let slingshot =
        SlingshotClient::with_default_http(Url::parse(&slingshot_server.uri()).unwrap()).unwrap();
    let settlements = Arc::new(Settlements::new());
    let records = Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024)));
    let edges = Arc::new(EdgeStore::new(RuntimeHasher::default()));
    let coverage = Arc::new(CoverageWatch::new());
    let resolver = Arc::new(RepoIdResolver::detached(RuntimeHasher::default()));
    let cancel = CancellationToken::new();

    let ingest: IngestRuntime<NoopSearchSink> = IngestRuntime {
        store: edges.clone(),
        claims: Arc::new(ClaimIndex::new()),
        coverage: coverage.clone(),
        search: Arc::new(NoopSearchSink),
        records: records.clone() as Arc<dyn RecordStore>,
        resolver: resolver.clone(),
        identity: Arc::new(IdentityResolver::detached(RuntimeHasher::default())),
        clock: Arc::new(SystemClock::new()),
        entropy: Arc::new(OsEntropy),
        stream_health: Arc::new(StreamHealth::new()),
        ws: MemWsTransport::shared(Arc::new(Hydrant {
            frames: vec![star_frame()],
        })),
        hydrant: None,
        cancel: cancel.clone(),
        disconnects: None,
        warming_shadow: None,
        warming_buffer: None,
        settlements: Some(settlements.clone()),
        on_repo_claimed: None,
        on_account_deleted: None,
        analytics: None,
        ticket_authorship: None,
        identity_wait: None,
        heads: None,
        avatars: None,
        validation: Default::default(),
    };

    let state = AppState::new(
        records as Arc<dyn RecordStore>,
        slingshot,
        edges,
        coverage,
        Arc::new(SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap())
            as Arc<dyn SearchReader>,
        resolver,
        Arc::new(bobbin_xrpc::default_directory()),
    )
    .with_settlements(settlements);

    let request = Request::builder()
        .uri(format!(
            "/xrpc/org.tangled.bobbin.awaitRecord?uri={}&cid={CID}",
            STAR.replace(':', "%3A").replace('/', "%2F"),
        ))
        .body(Body::empty())
        .unwrap();

    let config = IngestConfig {
        hydrant_base: Url::parse("ws://hydrant.invalid").unwrap(),
        start_cursor: HydrantCursor::new(0),
        parallelism: bobbin_ingest::DEFAULT_INGEST_PARALLELISM,
        idle_promote_min_events: bobbin_ingest::DEFAULT_IDLE_PROMOTE_MIN_EVENTS,
        chunks: false,
    };
    let ingesting = tokio::spawn(run_ingest(config, ingest));
    let answer = tokio::time::timeout(Duration::from_secs(10), router(state).oneshot(request))
        .await
        .expect("the endpoint must answer well inside its own wait");

    cancel.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(5), ingesting).await;

    let resp = answer.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(status, StatusCode::OK, "body was {body}");
    assert_eq!(body, json!({ "status": "indexed", "cid": CID }));
}

struct SlowCommit {
    committed: Arc<AtomicBool>,
}

impl SearchReader for SlowCommit {
    fn search<'a>(&'a self, _request: SearchRequest) -> SearchReadFuture<'a> {
        Box::pin(async { Err(SearchError::Cancelled("unused".into())) })
    }

    fn label_keys<'a>(
        &'a self,
        _repo: jacquard_common::types::did::Did<jacquard_common::DefaultStr>,
        _names: Vec<String>,
    ) -> LabelKeysFuture<'a> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn committed<'a>(&'a self) -> CommittedFuture<'a> {
        let committed = self.committed.clone();
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            committed.store(true, Ordering::SeqCst);
        })
    }
}

#[tokio::test]
async fn an_indexed_answer_waits_for_the_search_batch_to_commit() {
    let slingshot_server = MockServer::start().await;
    let slingshot =
        SlingshotClient::with_default_http(Url::parse(&slingshot_server.uri()).unwrap()).unwrap();
    let settlements = Arc::new(Settlements::new());
    settlements.settle(Settlement {
        source: AtUri::new_owned(STAR).unwrap(),
        cid: Some(CID.parse::<ParsedCid>().unwrap()),
        outcome: RecordOutcome::Indexed,
    });
    let committed = Arc::new(AtomicBool::new(false));

    let state = AppState::new(
        Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))) as Arc<dyn RecordStore>,
        slingshot,
        Arc::new(EdgeStore::new(RuntimeHasher::default())),
        Arc::new(CoverageWatch::new()),
        Arc::new(SlowCommit {
            committed: committed.clone(),
        }) as Arc<dyn SearchReader>,
        Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
        Arc::new(bobbin_xrpc::default_directory()),
    )
    .with_settlements(settlements);

    let request = Request::builder()
        .uri(format!(
            "/xrpc/org.tangled.bobbin.awaitRecord?uri={}&cid={CID}",
            STAR.replace(':', "%3A").replace('/', "%2F"),
        ))
        .body(Body::empty())
        .unwrap();
    let resp = router(state).oneshot(request).await.unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        committed.load(Ordering::SeqCst),
        "the answer came before the search batch committed"
    );
}
