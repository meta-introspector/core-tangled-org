//! a record arriving over the hydrant stream has to answer an awaitRecord call
//! through the same Settlements bobbin wires up in main

use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{
    CoverageWatch, EdgeStore, HydrantCursor, Settlements, StateIndex, StreamHealth,
};
use bobbin_ingest::{IngestConfig, IngestRuntime, RepoIdResolver, run as run_ingest};
use bobbin_knot_proxy::{KnotHttpConfig, KnotProxy, KnotProxyConfig};
use bobbin_record_lru::{CacheCapacity, LruRecordStore, RecordStore};
use bobbin_resolver::IdentityResolver;
use bobbin_runtime::{
    MemWsResponder, MemWsServerFuture, MemWsTransport, OsEntropy, RuntimeHasher, SystemClock,
    WsMessage,
};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_types::search::NoopSearchSink;
use bobbin_xrpc::{AppState, router};
use http::{Request, StatusCode};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;
use url::Url;
use wiremock::MockServer;

const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";
const STAR: &str = "at://did:plc:woof/sh.tangled.feed.star/abcabcabcabcz";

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
            "collection": "sh.tangled.feed.star",
            "rkey": "abcabcabcabcz",
            "action": "create",
            "cid": CID,
            "record": {
                "$type": "sh.tangled.feed.star",
                "createdAt": "2026-05-01T00:00:00Z",
                "subject": "at://did:plc:meow/sh.tangled.repo/reporkeyabcde",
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
    let issue_states = Arc::new(StateIndex::new(RuntimeHasher::default()));
    let pull_statuses = Arc::new(StateIndex::new(RuntimeHasher::default()));
    let coverage = Arc::new(CoverageWatch::new());
    let resolver = Arc::new(RepoIdResolver::detached(RuntimeHasher::default()));
    let cancel = CancellationToken::new();

    let ingest: IngestRuntime<NoopSearchSink> = IngestRuntime {
        store: edges.clone(),
        issue_states: issue_states.clone(),
        pull_statuses: pull_statuses.clone(),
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
        knot_registry: None,
        knot_gate: None,
        settlements: Some(settlements.clone()),
        analytics: None,
    };

    let state = AppState::new(
        records as Arc<dyn RecordStore>,
        slingshot,
        edges,
        issue_states,
        pull_statuses,
        coverage,
        Arc::new(
            KnotProxy::new(
                KnotProxyConfig::default(),
                KnotHttpConfig::default(),
                Arc::new(SystemClock::new()),
                RuntimeHasher::default(),
            )
            .unwrap(),
        ),
        Arc::new(SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap())
            as Arc<dyn SearchReader>,
        resolver,
        Arc::new(bobbin_xrpc::default_directory()),
    )
    .with_settlements(settlements);

    let request = Request::builder()
        .uri(format!(
            "/xrpc/sh.tangled.bobbin.awaitRecord?uri={}&cid={CID}",
            STAR.replace(':', "%3A").replace('/', "%2F"),
        ))
        .body(Body::empty())
        .unwrap();

    let config = IngestConfig {
        hydrant_base: Url::parse("ws://hydrant.invalid").unwrap(),
        start_cursor: HydrantCursor::new(0),
        parallelism: bobbin_ingest::DEFAULT_INGEST_PARALLELISM,
        idle_promote_min_events: bobbin_ingest::DEFAULT_IDLE_PROMOTE_MIN_EVENTS,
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
