use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD};
use bobbin_edge_index::ClaimIndex;
use bobbin_knot_proxy::{KnotHttpConfig, KnotProxy, KnotProxyConfig, MirrorProxy, Scheme};
use bobbin_resolver::HydrantClient;
use bobbin_runtime::{
    Clock, OsEntropy, ReqwestHttp, RuntimeHasher, SeededEntropy, SleepFuture, SystemClock,
    UnixMicros,
};
use bobbin_space_sync::{
    Admission, MirrorNotice, NotifyRegistration, PrivateHit, PrivateIndex, ServiceSigner,
    SpaceNotice, SyncWorker, track_served, track_updating,
};
use bobbin_testkit::car::{Blocks, Entry, Node, block, commit_car, snapshot_car};
use bobbin_testkit::{at, did, nsid, rkey};
use chrono::Utc;
use jacquard_common::types::tid::Tid;
use k256::ecdsa::SigningKey;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;
use url::Url;
use wiremock::matchers::{method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

const OWNER: &str = "did:plc:nel";
const PEER: &str = "did:plc:squid";
const REPO: &str = "did:plc:reef";
const KNOT_DID: &str = "did:plc:knot";
const MIRROR_DID: &str = "did:web:mirror";
const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";
const MANIFEST: &str = "org.tangled.repo.manifest";
const COLLABORATOR: &str = "org.tangled.graph.collaborator";
const TICKET: &str = "org.tangled.track.ticket";
const REV: &str = "3zzzzzzzzzzz2";
const LATE_RKEY: &str = "3yyyyyyyyyyy2";
const GONE_RKEY: &str = "3xxxxxxxxxxx2";
const LIST_SPACES: &str = "/xrpc/org.tangled.space.listSpaces";
const LIST_OPS: &str = "/xrpc/org.tangled.space.listRepoOps";
const DESCRIBE_REPO: &str = "/xrpc/com.atproto.repo.describeRepo";
const LIST_RECORDS: &str = "/xrpc/com.atproto.repo.listRecords";
const GET_RECORD: &str = "/xrpc/com.atproto.repo.getRecord";
const GET_REPO: &str = "/xrpc/com.atproto.sync.getRepo";
const LIST_HOSTS: &str = "/xrpc/com.atproto.sync.listHosts";
const LIST_PRIVATE: &str = "/xrpc/org.tangled.temp.repo.listPrivateRepos";
const NOTIFY_ENDPOINT: &str = "https://indexer.oyster.cafe/";
const REGISTER_NOTIFY: &str = "/xrpc/org.tangled.space.registerNotify";
const LATEST_COMMIT: &str = "/xrpc/com.atproto.sync.getLatestCommit";
const REPO_STATUS: &str = "/xrpc/com.atproto.sync.getRepoStatus";
const POCKET_GET_RECORD: &str = "/xrpc/com.bad-example.pocket.getRecord";
const DECLARATION: &str = "org.tangled.repo.declaration";
const APP_DID: &str = "did:web:tangled.org";
const TIP: &str = "3kzzzzzzzzzz2";

fn signer() -> ServiceSigner {
    let key = SigningKey::from_slice(&[9u8; 32]).unwrap();
    let mut bytes = vec![0x81, 0x26];
    bytes.extend_from_slice(&key.to_bytes());
    ServiceSigner::new(
        did("did:web:indexer"),
        &format!("z{}", bs58::encode(bytes).into_string()),
        Some(Url::parse(NOTIFY_ENDPOINT).unwrap()),
        &OsEntropy,
    )
    .unwrap()
}

struct Fixture {
    server: MockServer,
    plc: MockServer,
    pocket: MockServer,
    worker: SyncWorker,
    index: Arc<PrivateIndex>,
    claims: Arc<ClaimIndex>,
    clock: Arc<SettableClock>,
}

struct SettableClock {
    inner: SystemClock,
    wall_offset_micros: AtomicU64,
    instant_offset_micros: AtomicU64,
}

impl SettableClock {
    fn new() -> Self {
        Self {
            inner: SystemClock::new(),
            wall_offset_micros: AtomicU64::new(0),
            instant_offset_micros: AtomicU64::new(0),
        }
    }

    fn advance(&self, jump: Duration) {
        self.advance_wall(jump);
        self.advance_monotonic(jump);
    }

    fn advance_wall(&self, jump: Duration) {
        self.wall_offset_micros
            .fetch_add(jump.as_micros() as u64, Ordering::SeqCst);
    }

    fn advance_monotonic(&self, jump: Duration) {
        self.instant_offset_micros
            .fetch_add(jump.as_micros() as u64, Ordering::SeqCst);
    }
}

impl Clock for SettableClock {
    fn now_unix_micros(&self) -> bobbin_runtime::UnixMicros {
        bobbin_runtime::UnixMicros::new(
            self.inner.now_unix_micros().raw() + self.wall_offset_micros.load(Ordering::SeqCst),
        )
    }

    fn now_instant(&self) -> tokio::time::Instant {
        self.inner.now_instant()
            + Duration::from_micros(self.instant_offset_micros.load(Ordering::SeqCst))
    }

    fn sleep(&self, duration: Duration) -> SleepFuture {
        self.inner.sleep(duration)
    }

    fn sleep_until(&self, deadline: tokio::time::Instant) -> SleepFuture {
        self.sleep(deadline.saturating_duration_since(self.now_instant()))
    }
}

async fn fixture(spaces: Value, ops: Value) -> Fixture {
    fixture_with(spaces, ops, true).await
}

async fn fixture_with(spaces: Value, ops: Value, with_pocket: bool) -> Fixture {
    fixture_using_clock(spaces, ops, with_pocket, None).await
}

async fn fixture_using_clock(
    spaces: Value,
    ops: Value,
    with_pocket: bool,
    clock_override: Option<Arc<dyn Clock>>,
) -> Fixture {
    fixture_with_hydrant(spaces, ops, with_pocket, clock_override, None).await
}

async fn fixture_with_hydrant(
    spaces: Value,
    ops: Value,
    with_pocket: bool,
    clock_override: Option<Arc<dyn Clock>>,
    hydrant_origin: Option<&MockServer>,
) -> Fixture {
    let server = MockServer::start().await;
    let hostname = format!("127.0.0.1:{}", server.address().port());
    for (path, key, body) in [
        (LIST_HOSTS, None, json!({"hosts": [{"hostname": hostname}]})),
        (
            "/xrpc/org.tangled.knot.describeKnot",
            None,
            json!({"did": KNOT_DID}),
        ),
        (LIST_SPACES, None, spaces),
        (LIST_OPS, Some(("space", REPO)), ops),
    ] {
        mount(&server, path, key, body).await;
    }
    let plc = MockServer::start().await;
    for subject in [REPO, KNOT_DID] {
        mount_home(&plc, subject, &server.uri(), 10).await;
    }
    let clock = Arc::new(SettableClock::new());
    let worker_clock = clock_override.unwrap_or_else(|| Arc::clone(&clock) as Arc<dyn Clock>);
    let index = Arc::new(PrivateIndex::with_clock(Arc::clone(&worker_clock)));
    let claims = Arc::new(ClaimIndex::new());
    let hydrant = HydrantClient::new(
        Url::parse(&hydrant_origin.unwrap_or(&server).uri()).unwrap(),
        Arc::new(ReqwestHttp::new(reqwest::Client::new())),
    )
    .unwrap();
    let proxy = Arc::new(
        KnotProxy::new(
            KnotProxyConfig {
                allow_private_hosts: true,
                require_https: false,
                ..Default::default()
            },
            KnotHttpConfig::default(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
        )
        .unwrap(),
    );
    let pocket = MockServer::start().await;
    declare(&pocket, "shell-cove", REPO).await;
    let worker = SyncWorker::new(
        hydrant,
        &Url::parse(&plc.uri()).unwrap(),
        proxy,
        Arc::new(signer()),
        Arc::clone(&index),
        Arc::clone(&claims),
        worker_clock,
        Duration::from_secs(60),
        Scheme::Http,
    )
    .unwrap();
    let worker = match with_pocket {
        true => worker.with_pocket(
            Arc::new(ReqwestHttp::new(reqwest::Client::new())),
            Url::parse(&pocket.uri()).unwrap(),
            did(APP_DID),
        ),
        false => worker,
    };
    Fixture {
        server,
        plc,
        pocket,
        worker,
        index,
        claims,
        clock,
    }
}

async fn mount(server: &MockServer, endpoint: &str, key: Option<(&str, &str)>, body: Value) {
    over(server, endpoint, key, 200, body, 5).await;
}

async fn over(
    server: &MockServer,
    endpoint: &str,
    key: Option<(&str, &str)>,
    status: u16,
    body: Value,
    priority: u8,
) {
    let mut builder = Mock::given(method("GET")).and(path(endpoint));
    if let Some((key, value)) = key {
        builder = builder.and(query_param(key, value));
    }
    builder
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .with_priority(priority)
        .mount(server)
        .await;
}

async fn ops_page(server: &MockServer, ops: Value, priority: u8) {
    over(server, LIST_OPS, Some(("space", REPO)), 200, ops, priority).await;
}

async fn listing(server: &MockServer, collection: &str, body: Value, priority: u8) {
    over(
        server,
        LIST_RECORDS,
        Some(("collection", collection)),
        200,
        body,
        priority,
    )
    .await;
}

async fn seed(server: &MockServer) {
    mount(
        server,
        LATEST_COMMIT,
        Some(("did", REPO)),
        json!({"cid": CID, "rev": TIP}),
    )
    .await;
    mount(
        server,
        DESCRIBE_REPO,
        Some(("repo", REPO)),
        json!({"did": REPO, "collections": [MANIFEST, COLLABORATOR]}),
    )
    .await;
    for (collection, rkey, value) in roster() {
        mount(
            server,
            LIST_RECORDS,
            Some(("collection", collection)),
            json!({"records": [{
                "uri": format!("at://{REPO}/{collection}/{rkey}"),
                "cid": CID,
                "value": value,
            }]}),
        )
        .await;
    }
    mount_car(server, None, snapshot(roster(), TIP), 5).await;
}

fn roster() -> [(&'static str, &'static str, Value); 2] {
    [
        (
            MANIFEST,
            "self",
            json!({"$type": MANIFEST, "declaration": {"owner": OWNER, "name": "Shell-Cove"}}),
        ),
        (COLLABORATOR, PEER, json!({"$type": COLLABORATOR})),
    ]
}

fn snapshot<'a>(
    records: impl IntoIterator<Item = (&'a str, &'a str, Value)>,
    rev: &str,
) -> Vec<u8> {
    let mut blocks = Blocks::new();
    let leaves = records
        .into_iter()
        .map(|(collection, key, value)| (format!("{collection}/{key}"), block(&mut blocks, &value)))
        .collect();
    snapshot_car(blocks, REPO, rev, leaves)
}

async fn declare(pocket: &MockServer, slug: &str, repo: &str) {
    mount(
        pocket,
        POCKET_GET_RECORD,
        Some(("rkey", slug)),
        json!({
            "uri": format!("at://{OWNER}/{DECLARATION}/{slug}"),
            "value": {"$type": DECLARATION, "repo": repo, "createdAt": "2026-11-10T00:00:00Z"},
        }),
    )
    .await;
}

fn ticket_value() -> Value {
    json!({"$type": TICKET, "title": "shell fell off", "state": "open"})
}

fn ticket_diff(rev: &str) -> Vec<u8> {
    let mut blocks = Blocks::new();
    let data = block(&mut blocks, &ticket_value());
    commit_car(blocks, REPO, rev, data)
}

fn op(action: &str, collection: &str, rkey: &str) -> Value {
    let mut op = json!({"rev": REV, "action": action, "collection": collection, "rkey": rkey});
    if collection == TICKET && action != "delete" {
        let cid = block(&mut Blocks::new(), &ticket_value());
        op["cid"] = json!(cid.to_string());
    }
    op
}

#[tokio::test]
async fn contiguous_notice_applies_without_a_knot_read() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);
    let before = fixture.server.received_requests().await.unwrap().len();
    let mut blocks = Blocks::new();
    let cid = block(
        &mut blocks,
        &json!({"$type": TICKET, "title": "from the CAR"}),
    );
    let car = commit_car(blocks, REPO, REV, cid);
    let mut create = op("create", TICKET, REV);
    create["cid"] = json!(cid.to_string());
    create["value"] = json!({"$type": TICKET, "title": "not the record"});
    fixture.worker.handle(SpaceNotice::write(vec![repo.clone()], &json!({
        "space": REPO, "prevRev": TIP, "rev": REV, "blocks": {"$bytes": STANDARD_NO_PAD.encode(car)},
        "ops": [create]
    }), Some(&fixture.server.uri()))).await;
    assert_eq!(
        fixture.server.received_requests().await.unwrap().len(),
        before
    );
    assert_eq!(fixture.index.watermark(&repo), Some(Tid::new(REV).unwrap()));
    let Some(PrivateHit::Serve(record)) = viewed(|| {
        fixture
            .index
            .resolve(&repo, Some(&did(PEER)), &nsid(TICKET), &rkey(REV))
    })
    .await
    else {
        panic!("notice record missing")
    };
    assert_eq!(
        serde_json::from_slice::<Value>(&record.value).unwrap()["title"],
        "from the CAR"
    );
}

#[tokio::test]
async fn a_notice_without_the_cached_origin_falls_back_to_the_gap_path() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);
    let mut blocks = Blocks::new();
    let cid = block(&mut blocks, &json!({"$type": TICKET}));
    let car = commit_car(blocks, REPO, REV, cid);
    let mut create = op("create", TICKET, REV);
    create["cid"] = json!(cid.to_string());
    let body = json!({
        "space": REPO, "prevRev": TIP, "rev": REV,
        "blocks": {"$bytes": STANDARD_NO_PAD.encode(car)}, "ops": [create],
    });
    for origin in [None, Some("not a URL"), Some("https://moved.example/")] {
        let before = hits(&fixture.server, LIST_OPS).await;
        let notice = SpaceNotice::write(vec![repo.clone()], &body, origin);
        fixture.worker.handle(notice).await;
        assert_eq!(hits(&fixture.server, LIST_OPS).await, before + 1);
        assert_eq!(fixture.index.watermark(&repo), Some(Tid::new(TIP).unwrap()));
    }
}

#[tokio::test]
async fn a_write_notice_without_blocks_is_pulled() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);
    let before = hits(&fixture.server, LIST_OPS).await;
    let body = json!({
        "space": REPO, "prevRev": TIP, "rev": REV, "ops": [op("create", TICKET, REV)],
    });
    let notice = SpaceNotice::write(vec![repo.clone()], &body, Some(&fixture.server.uri()));
    assert!(matches!(notice, SpaceNotice::Changed(_)));
    fixture.worker.handle(notice).await;
    assert_eq!(hits(&fixture.server, LIST_OPS).await, before + 1);
}

async fn mount_car(server: &MockServer, since: Option<&str>, car: Vec<u8>, priority: u8) {
    let mut mock = Mock::given(method("GET")).and(path(GET_REPO));
    mock = match since {
        Some(since) => mock.and(query_param("since", since)),
        None => mock.and(query_param_is_missing("since")),
    };
    mock.respond_with(ResponseTemplate::new(200).set_body_bytes(car))
        .with_priority(priority)
        .mount(server)
        .await;
}

#[tokio::test]
#[allow(clippy::print_stderr)]
async fn a_large_gap_uses_one_car_and_no_individual_record_reads() {
    const N: usize = 5000;
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let before = fixture.server.received_requests().await.unwrap().len();
    let mut blocks = Blocks::new();
    let mut ops = Vec::new();
    for n in 0..N {
        let rev = Tid::from_time(Tid::new(TIP).unwrap().timestamp() + 1 + n as u64, 0);
        let key = format!("ticket-{n:04}");
        let value = json!({"$type": TICKET, "title": format!("ticket {n}")});
        let cid = block(&mut blocks, &value);
        ops.push(json!({"rev": rev.as_ref(), "action": "create", "collection": TICKET, "rkey": key, "cid": cid.to_string()}));
    }
    for (n, page) in ops.chunks(1000).enumerate() {
        let mut body = json!({"ops": page});
        if n + 1 < N / 1000 {
            body["cursor"] = page.last().unwrap()["rev"].clone();
        }
        let key = if n == 0 {
            ("since", TIP)
        } else {
            ("cursor", ops[n * 1000 - 1]["rev"].as_str().unwrap())
        };
        over(
            &fixture.server,
            LIST_OPS,
            Some(key),
            200,
            body,
            if n == 0 { 2 } else { 1 },
        )
        .await;
    }
    let rev = ops.last().unwrap()["rev"].as_str().unwrap();
    let data = *blocks.first_key_value().unwrap().0;
    mount_car(
        &fixture.server,
        Some(TIP),
        commit_car(blocks, REPO, rev, data),
        1,
    )
    .await;
    Mock::given(method("GET"))
        .and(path(GET_RECORD))
        .respond_with(|request: &wiremock::Request| {
            let key = request
                .url
                .query_pairs()
                .find(|(field, _)| field == "rkey")
                .unwrap()
                .1;
            let n: usize = key.trim_start_matches("ticket-").parse().unwrap();
            ResponseTemplate::new(200).set_body_json(json!({
                "uri": format!("at://{REPO}/{TICKET}/{key}"), "cid": CID,
                "value": {"$type": TICKET, "title": format!("ticket {n}")},
            }))
        })
        .mount(&fixture.server)
        .await;
    let started = std::time::Instant::now();
    fixture.worker.round().await;
    let elapsed = started.elapsed();
    let requests = fixture.server.received_requests().await.unwrap();
    let count = |path| {
        requests[before..]
            .iter()
            .filter(|request| request.url.path() == path)
            .count()
    };
    eprintln!(
        "gap {N}: {:?}, {} listRepoOps, {} getRepo, {} getRecord",
        elapsed,
        count(LIST_OPS),
        count(GET_REPO),
        count(GET_RECORD)
    );
    let records = viewed(|| {
        fixture
            .index
            .records(&did(REPO), Some(&did(OWNER)), &nsid(TICKET))
    })
    .await
    .unwrap();
    assert_eq!(records.len(), N);
    assert_eq!(fixture.index.watermark(&did(REPO)).unwrap().as_ref(), rev);
    assert_eq!(
        (count(LIST_OPS), count(GET_REPO), count(GET_RECORD)),
        (5, 1, 0)
    );
}

#[tokio::test]
#[allow(clippy::print_stderr)]
async fn a_large_bootstrap_uses_only_the_space_listing_and_a_snapshot() {
    const N: usize = 5000;
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    let mut blocks = Blocks::new();
    let mut leaves = Vec::new();
    for (collection, rkey, value) in roster() {
        leaves.push((format!("{collection}/{rkey}"), block(&mut blocks, &value)));
    }
    for n in 0..N {
        let value = json!({"$type": TICKET, "title": format!("ticket {n}")});
        leaves.push((
            format!("{TICKET}/ticket-{n:04}"),
            block(&mut blocks, &value),
        ));
    }
    mount_car(
        &fixture.server,
        None,
        snapshot_car(blocks, REPO, TIP, leaves),
        1,
    )
    .await;
    over(
        &fixture.server,
        DESCRIBE_REPO,
        Some(("repo", REPO)),
        200,
        json!({"collections": [MANIFEST, COLLABORATOR, TICKET]}),
        1,
    )
    .await;
    Mock::given(method("GET"))
        .and(path(LIST_RECORDS))
        .and(query_param("collection", TICKET))
        .respond_with(|request: &wiremock::Request| {
            let start: usize = request
                .url
                .query_pairs()
                .find(|(field, _)| field == "cursor")
                .map(|(_, number)| number.parse().unwrap())
                .unwrap_or(0);
            let end = (start + 100).min(N);
            let entries: Vec<_> = (start..end)
                .map(|n| {
                    json!({
                        "uri": format!("at://{REPO}/{TICKET}/ticket-{n:04}"), "cid": CID,
                        "value": {"$type": TICKET, "title": format!("ticket {n}")},
                    })
                })
                .collect();
            let mut response = json!({"records": entries});
            if end < N {
                response["cursor"] = json!(end.to_string());
            }
            ResponseTemplate::new(200).set_body_json(response)
        })
        .mount(&fixture.server)
        .await;
    let started = std::time::Instant::now();
    fixture
        .worker
        .handle(SpaceNotice::Changed(vec![did(REPO)]))
        .await;
    let elapsed = started.elapsed();
    let (spaces, cars, listings, ops, tips) = (
        hits(&fixture.server, LIST_SPACES).await,
        hits(&fixture.server, GET_REPO).await,
        hits(&fixture.server, LIST_RECORDS).await,
        hits(&fixture.server, LIST_OPS).await,
        hits(&fixture.server, LATEST_COMMIT).await,
    );
    eprintln!(
        "bootstrap {N}: {elapsed:?}, {spaces} listSpaces, {cars} getRepo, {listings} listRecords, {ops} listRepoOps, {tips} getLatestCommit"
    );
    let records = viewed(|| {
        fixture
            .index
            .records(&did(REPO), Some(&did(PEER)), &nsid(TICKET))
    })
    .await
    .unwrap();
    assert_eq!(records.len(), N);
    assert_eq!((spaces, cars, listings, ops, tips), (1, 1, 0, 0, 0));
}

#[tokio::test]
async fn a_malformed_snapshot_doesnt_advance_or_put_records_and_retries_its_roster() {
    for prefix in [2, 99] {
        let fixture = fixture(live_space(), json!({"ops": []})).await;
        seed(&fixture.server).await;
        let mut blocks = Blocks::new();
        let value = block(&mut blocks, &json!({"title": "not yet visible"}));
        let root = block(
            &mut blocks,
            &Node {
                l: None,
                e: vec![
                    Entry {
                        p: 0,
                        k: "xé".as_bytes(),
                        t: None,
                        v: value,
                    },
                    Entry {
                        p: prefix,
                        k: b"y",
                        t: None,
                        v: value,
                    },
                ],
            },
        );
        mount_car(
            &fixture.server,
            None,
            commit_car(blocks, REPO, TIP, root),
            2,
        )
        .await;
        fixture.worker.round().await;
        let repo = did(REPO);
        assert!(!viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await);
        assert!(fixture.index.watermark(&repo).is_none());
        assert!(
            viewed(|| fixture
                .index
                .records(&repo, Some(&did(PEER)), &nsid(TICKET)))
            .await
            .is_none()
        );

        // the listing still has the collaborator but the car leaves them out
        let rows = roster()
            .into_iter()
            .take(1)
            .chain([(TICKET, REV, ticket_value())]);
        mount_car(&fixture.server, None, snapshot(rows, TIP), 1).await;
        fixture.clock.advance(Duration::from_secs(2));
        fixture.worker.round().await;
        assert_eq!(fixture.index.watermark(&repo), Some(Tid::new(TIP).unwrap()));
        assert!(!viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await);
        assert_eq!(
            viewed(|| fixture
                .index
                .records(&repo, Some(&did(OWNER)), &nsid(TICKET)))
            .await
            .unwrap()
            .len(),
            1
        );
    }
}

#[tokio::test]
async fn a_size_refused_diff_falls_back_to_record_reads() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let ops = [op("create", TICKET, REV), op("create", TICKET, LATE_RKEY)];
    ops_page(&fixture.server, json!({"ops": ops}), 1).await;
    over(
        &fixture.server,
        GET_REPO,
        Some(("since", TIP)),
        413,
        json!({"error": "RequestTooLarge"}),
        1,
    )
    .await;
    for key in [REV, LATE_RKEY] {
        mount(
            &fixture.server,
            GET_RECORD,
            Some(("rkey", key)),
            json!({
                "uri": format!("at://{REPO}/{TICKET}/{key}"), "cid": CID, "value": ticket_value(),
            }),
        )
        .await;
    }
    fixture.worker.round().await;
    assert_eq!(hits(&fixture.server, GET_RECORD).await, 2);
    assert_eq!(
        fixture.index.watermark(&did(REPO)),
        Some(Tid::new(REV).unwrap())
    );
    assert_eq!(
        viewed(|| fixture
            .index
            .records(&did(REPO), Some(&did(PEER)), &nsid(TICKET)))
        .await
        .unwrap()
        .len(),
        2
    );
}

#[tokio::test]
async fn a_size_refused_snapshot_falls_back_to_paged_records() {
    let refusals = [
        ResponseTemplate::new(413).set_body_json(json!({"error": "RequestTooLarge"})),
        ResponseTemplate::new(200).set_body_bytes(vec![0u8; 10 * 1024 * 1024 + 1]),
    ];
    for refusal in refusals {
        let fixture = fixture(live_space(), json!({"ops": []})).await;
        seed(&fixture.server).await;
        Mock::given(method("GET"))
            .and(path(GET_REPO))
            .respond_with(refusal)
            .with_priority(1)
            .mount(&fixture.server)
            .await;
        let described = json!({
            "collections": [MANIFEST, COLLABORATOR, TICKET],
        });
        over(
            &fixture.server,
            DESCRIBE_REPO,
            Some(("repo", REPO)),
            200,
            described,
            1,
        )
        .await;
        let tickets = json!({"records": [{
            "uri": format!("at://{REPO}/{TICKET}/{REV}"), "cid": CID, "value": ticket_value(),
        }]});
        listing(&fixture.server, TICKET, tickets, 1).await;
        fixture.worker.round().await;
        assert_eq!(hits(&fixture.server, GET_REPO).await, 1);
        assert_eq!(hits(&fixture.server, LIST_RECORDS).await, 3);
        assert_eq!(hits(&fixture.server, LIST_OPS).await, 1);
        assert_eq!(
            fixture.index.watermark(&did(REPO)),
            Some(Tid::new(TIP).unwrap())
        );
        let tickets = viewed(|| {
            fixture
                .index
                .records(&did(REPO), Some(&did(PEER)), &nsid(TICKET))
        })
        .await
        .unwrap();
        assert_eq!(tickets.len(), 1);
    }
}

async fn mount_home(plc: &MockServer, did: &str, knot: &str, priority: u8) {
    over(
        plc,
        &format!("/{did}"),
        None,
        200,
        json!({"id": did, "service": [{"id": "#tangled_knot", "type": "TangledKnot", "serviceEndpoint": knot}]}),
        priority,
    )
    .await;
}

fn live_space() -> Value {
    json!({"spaces": [{"uri": REPO, "expiresAt": future(86_400)}]})
}

// the index only lets a viewer in inside a request's served scope
async fn viewed<R>(read: impl FnOnce() -> R) -> R {
    track_served(async { read() }).await.0
}

fn future(secs: u64) -> String {
    (Utc::now() + Duration::from_secs(secs)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

async fn slow_tickets(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path(GET_REPO))
        .and(query_param_is_missing("since"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(snapshot(roster(), TIP))
                .set_delay(Duration::from_millis(500)),
        )
        .with_priority(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_bootstrapping_space_has_no_member_information_before_the_car() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    slow_tickets(&fixture.server).await;
    let repo = did(REPO);
    let syncing = async {
        tokio::time::sleep(Duration::from_millis(250)).await;
        for viewer in [did(PEER), did("did:plc:stranger")] {
            let (permitted, updating) =
                track_updating(viewed(|| fixture.index.permits(&repo, Some(&viewer)))).await;
            assert!(!permitted);
            assert!(updating.is_empty());
        }
    };
    tokio::join!(fixture.worker.round(), syncing);
}

#[tokio::test]
async fn a_write_during_the_snapshot_catches_up_without_a_second_read() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    let mirror = mirror_holding_the_space().await;
    over(&mirror, LIST_PRIVATE, None, 200, json!({"spaces": []}), 1).await;
    let pulling = Arc::new(tokio::sync::Notify::new());
    let started = Arc::clone(&pulling);
    let car = snapshot(roster(), TIP);
    Mock::given(method("GET"))
        .and(path(GET_REPO))
        .and(query_param_is_missing("since"))
        .respond_with(move |_: &wiremock::Request| {
            started.notify_one();
            ResponseTemplate::new(200)
                .set_body_bytes(car.clone())
                .set_delay(Duration::from_millis(500))
        })
        .with_priority(1)
        .mount(&mirror)
        .await;
    let worker = through(&mirror, fixture.worker);
    let notices = worker.notices();
    let stop = CancellationToken::new();
    let _stop_on_panic = stop.clone().drop_guard();
    let task = worker.spawn(stop.clone());
    let repo = did(REPO);
    notices
        .send(SpaceNotice::Changed(vec![repo.clone()]))
        .unwrap();
    timeout(Duration::from_secs(5), pulling.notified())
        .await
        .unwrap();
    assert!(fixture.index.watermark(&repo).is_none());
    let notice = SpaceNotice::write(
        vec![repo.clone()],
        &json!({
            "space": REPO, "prevRev": TIP, "rev": REV,
            "blocks": {"$bytes": STANDARD_NO_PAD.encode(ticket_diff(REV))},
            "ops": [op("delete", COLLABORATOR, PEER), op("create", TICKET, REV)]
        }),
        Some(&fixture.server.uri()),
    );
    notices.send(notice).unwrap();
    let owner = did(OWNER);
    timeout(Duration::from_secs(5), async {
        while !fixture.index.reader().settles(&repo, Some(&owner)).await {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(fixture.index.watermark(&repo), Some(Tid::new(REV).unwrap()));
    assert!(!viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await);
    assert!(matches!(
        viewed(|| fixture
            .index
            .resolve(&repo, Some(&owner), &nsid(TICKET), &rkey(REV)))
        .await,
        Some(PrivateHit::Serve(_))
    ));
    assert_eq!(hits(&mirror, GET_REPO).await, 1);
    assert_eq!(hits(&mirror, LIST_OPS).await, 0);
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn a_removal_in_a_pull_lands_before_the_records_pulled_with_it() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);
    let ops = [
        op("create", TICKET, REV),
        op("create", TICKET, LATE_RKEY),
        op("delete", COLLABORATOR, PEER),
    ];
    ops_page(&fixture.server, json!({ "ops": ops }), 3).await;
    Mock::given(method("GET"))
        .and(path(GET_REPO))
        .and(query_param("since", TIP))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_bytes(ticket_diff(REV))
                .set_delay(Duration::from_millis(500)),
        )
        .mount(&fixture.server)
        .await;
    let mid_pull = async {
        tokio::time::sleep(Duration::from_millis(250)).await;
        viewed(|| {
            fixture
                .index
                .resolve(&repo, Some(&did(PEER)), &nsid(TICKET), &rkey(REV))
        })
        .await
    };
    let ((), read) = tokio::join!(fixture.worker.round(), mid_pull);
    assert!(matches!(read, Some(PrivateHit::Deny)));
}

#[tokio::test]
async fn an_op_with_an_unknown_action_doesnt_hold_up_the_rest_of_a_pull() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let mut odd = op("frobnicate", TICKET, LATE_RKEY);
    odd["rev"] = json!("3zzzzzzzzzzz3");
    ops_page(
        &fixture.server,
        json!({"ops": [op("create", TICKET, REV), odd]}),
        1,
    )
    .await;
    mount_car(&fixture.server, Some(TIP), ticket_diff("3zzzzzzzzzzz3"), 1).await;
    fixture.worker.round().await;
    let repo = did(REPO);
    assert_eq!(
        fixture.index.watermark(&repo).unwrap().as_ref(),
        "3zzzzzzzzzzz3"
    );
    let tickets = viewed(|| {
        fixture
            .index
            .records(&repo, Some(&did(OWNER)), &nsid(TICKET))
    })
    .await
    .unwrap();
    assert_eq!(tickets.len(), 1);
}

#[tokio::test]
async fn bootstrap_space_w_applied_ops() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    let repo = did(REPO);

    fixture.worker.round().await;
    assert!(fixture.index.contains(&repo));
    assert!(viewed(|| fixture.index.permits(&repo, Some(&did(OWNER)))).await);
    assert!(viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await);
    assert!(!viewed(|| fixture.index.permits(&repo, Some(&did("did:plc:crab")))).await);
    assert!(matches!(
        viewed(|| fixture
            .index
            .resolve(&repo, Some(&did(OWNER)), &nsid(MANIFEST), &rkey("self")))
        .await,
        Some(PrivateHit::Serve(_))
    ));
    assert!(matches!(
        viewed(|| fixture.index.resolve(
            &repo,
            Some(&did("did:plc:crab")),
            &nsid(MANIFEST),
            &rkey("self")
        ))
        .await,
        Some(PrivateHit::Deny)
    ));
    assert!(matches!(
        viewed(|| fixture
            .index
            .resolve(&repo, Some(&did(OWNER)), &nsid(MANIFEST), &rkey("other")))
        .await,
        Some(PrivateHit::Missing)
    ));
    assert_eq!(
        viewed(|| fixture
            .index
            .repo_by_name(&did(OWNER), "shell-cove", Some(&did(PEER))))
        .await,
        Some(repo.clone())
    );
    assert_eq!(
        viewed(|| fixture.index.repo_by_name(
            &did(OWNER),
            "shell-cove",
            Some(&did("did:plc:crab"))
        ))
        .await,
        None
    );

    ops_page(
        &fixture.server,
        json!({"ops": [op("create", TICKET, REV), op("create", TICKET, LATE_RKEY)]}),
        3,
    )
    .await;
    mount_car(&fixture.server, Some(TIP), ticket_diff(REV), 1).await;
    fixture.worker.round().await;
    let tickets = viewed(|| {
        fixture
            .index
            .records(&repo, Some(&did(OWNER)), &nsid(TICKET))
    })
    .await
    .unwrap();
    assert_eq!(tickets.len(), 2);
    assert_eq!(
        tickets[0].uri.rkey().map(|r| r.as_ref().to_owned()),
        Some(REV.into())
    );
    assert_eq!(fixture.index.watermark(&repo).unwrap().as_ref(), REV);

    let later = "3zzzzzzzzzzz3";
    let mut missing = op("create", TICKET, GONE_RKEY);
    missing["rev"] = json!(later);
    missing["cid"] = json!(block(&mut Blocks::new(), &json!({"title": "absent"})).to_string());
    ops_page(&fixture.server, json!({"ops": [missing]}), 2).await;
    mount_car(&fixture.server, Some(REV), ticket_diff(later), 1).await;
    fixture.worker.round().await;
    assert_eq!(
        viewed(|| fixture
            .index
            .records(&repo, Some(&did(OWNER)), &nsid(TICKET)))
        .await
        .unwrap()
        .len(),
        2
    );
    assert_eq!(fixture.index.watermark(&repo).unwrap().as_ref(), REV);

    let mut remove = op("delete", COLLABORATOR, PEER);
    remove["rev"] = json!(later);
    ops_page(&fixture.server, json!({"ops": [remove]}), 1).await;
    fixture.clock.advance(Duration::from_secs(2));
    fixture.worker.round().await;
    assert!(!viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await);
    assert!(viewed(|| fixture.index.permits(&repo, Some(&did(OWNER)))).await);

    over(
        &fixture.server,
        LIST_SPACES,
        None,
        200,
        json!({"spaces": []}),
        1,
    )
    .await;
    fixture.worker.round().await;
    assert!(!fixture.index.contains(&repo));
}

#[tokio::test]
async fn a_gap_starts_at_the_snapshot_commit() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    fixture
        .worker
        .handle(SpaceNotice::Changed(vec![did(REPO)]))
        .await;

    let sinces: Vec<String> = fixture
        .server
        .received_requests()
        .await
        .expect("wiremock records requests")
        .iter()
        .filter(|request| request.url.path() == LIST_OPS)
        .filter_map(|request| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == "since")
                .map(|(_, value)| value.to_string())
        })
        .collect();
    assert_eq!(sinces, [TIP]);
}

#[tokio::test]
async fn published_space_retiring() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    assert!(fixture.index.contains(&did(REPO)));

    let declaration = at(&format!(
        "at://{OWNER}/org.tangled.repo.declaration/shell-cove"
    ));
    fixture.claims.upsert_declaration(&declaration, &did(REPO));
    for (source, still_private) in [(PEER, true), (REPO, false)] {
        fixture.claims.upsert_manifest(
            &at(&format!("at://{source}/{MANIFEST}/self")),
            &did(OWNER),
            "shell-cove",
            Vec::new(),
        );
        fixture.worker.round().await;
        assert_eq!(
            fixture.index.contains(&did(REPO)),
            still_private,
            "manifest from {source}"
        );
    }
}

#[tokio::test]
async fn expired_lease_is_nuked_when_our_clock_says_so() {
    let past = json!({"spaces": [{"uri": REPO, "expiresAt": future(0)}]});
    let fixture = fixture(past, json!({"ops": []})).await;
    fixture.worker.round().await;
    assert!(!fixture.index.contains(&did(REPO)));
}

#[tokio::test]
async fn expired_lease_drops_a_space_if_knot_inaccessible() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);
    assert!(fixture.index.contains(&repo));

    over(
        &fixture.server,
        LIST_SPACES,
        None,
        500,
        json!({"error": "indexer_refused"}),
        1,
    )
    .await;
    fixture.clock.advance(Duration::from_secs(2 * 86_400));
    fixture.worker.round().await;
    assert!(
        !fixture.index.contains(&repo),
        "gotta revoke a space even/especially when knot won't list spaces"
    );
}

#[tokio::test]
async fn since_being_too_old_should_not_rebuild_w_records_that_were_deleted_during_downtime() {
    for paged in [false, true] {
        let fixture = fixture(live_space(), json!({"ops": []})).await;
        seed(&fixture.server).await;
        fixture.worker.round().await;
        let repo = did(REPO);
        assert!(viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await);

        listing(&fixture.server, COLLABORATOR, json!({"records": []}), 2).await;
        if paged {
            over(
                &fixture.server,
                GET_REPO,
                None,
                413,
                json!({"error": "RequestTooLarge"}),
                1,
            )
            .await;
        } else {
            mount_car(
                &fixture.server,
                None,
                snapshot(roster().into_iter().take(1), TIP),
                1,
            )
            .await;
        }
        Mock::given(method("GET"))
            .and(path(LIST_OPS))
            .and(query_param("space", REPO))
            .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "SinceTooOld"})))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&fixture.server)
            .await;
        fixture.worker.round().await;

        assert_eq!(
            hits(&fixture.server, LIST_OPS).await,
            1 + usize::from(paged)
        );
        assert!(fixture.index.contains(&repo));
        assert!(
            !viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await,
            "this collaborator that was removed while we were behind is now gone after rebuild"
        );
        assert!(viewed(|| fixture.index.permits(&repo, Some(&did(OWNER)))).await);
        assert_eq!(fixture.index.watermark(&repo).unwrap().as_ref(), TIP);
    }
}

#[tokio::test]
async fn a_rebuild_that_failed_is_tried_again_instead_of_pulling_without_a_watermark() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);

    for (endpoint, status, error) in [
        (LIST_OPS, 400, "SinceTooOld"),
        (GET_REPO, 502, "UpstreamFailed"),
    ] {
        Mock::given(method("GET"))
            .and(path(endpoint))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({"error": error})))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&fixture.server)
            .await;
    }
    fixture
        .worker
        .handle(SpaceNotice::Changed(vec![repo.clone()]))
        .await;
    assert!(fixture.index.watermark(&repo).is_none());

    fixture.clock.advance(Duration::from_secs(2));
    fixture.worker.tick().await;
    assert!(fixture.index.watermark(&repo).is_some());
    assert!(viewed(|| fixture.index.permits(&repo, Some(&did(OWNER)))).await);
}

#[tokio::test]
async fn an_unreachable_knot_loses_its_spaces_at_their_lease_end() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);

    over(
        &fixture.server,
        LIST_SPACES,
        None,
        502,
        json!({"error": "UpstreamFailed"}),
        1,
    )
    .await;
    fixture.clock.advance(Duration::from_secs(86_400 - 60));
    fixture.worker.tick().await;
    assert!(
        viewed(|| fixture.index.permits(&repo, Some(&did(OWNER)))).await,
        "a knot blip before the lease ends doesn't drop the space"
    );

    fixture.clock.advance(Duration::from_secs(120));
    fixture.worker.tick().await;
    assert!(!fixture.index.contains(&repo));
}

async fn mount_paged_tarpit(server: &MockServer) {
    over(
        server,
        GET_REPO,
        None,
        413,
        json!({"error": "RequestTooLarge"}),
        1,
    )
    .await;
    listing(
        server,
        MANIFEST,
        json!({"records": [], "cursor": "always-more"}),
        2,
    )
    .await;
}

#[tokio::test]
async fn tarpit_listing_should_disconn_and_back_off() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    mount_paged_tarpit(&fixture.server).await;
    fixture.worker.round().await;
    assert!(!fixture.index.contains(&did(REPO)));

    listing(&fixture.server, MANIFEST, json!({"records": []}), 1).await;
    fixture.worker.round().await;
    assert!(
        !fixture.index.contains(&did(REPO)),
        "we should back off even if listing finishes, this thing is poison"
    );
}

#[tokio::test]
async fn an_overflowing_space_is_taken_again_once_its_backoff_ends() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    mount_paged_tarpit(&fixture.server).await;
    let repo = did(REPO);
    fixture
        .worker
        .handle(SpaceNotice::Changed(vec![repo.clone()]))
        .await;
    fixture.worker.tick().await;
    assert!(!fixture.index.contains(&repo));

    listing(&fixture.server, MANIFEST, json!({"records": []}), 1).await;
    let jump = Duration::from_secs(3_601);
    fixture.clock.advance_wall(jump);
    fixture.worker.tick().await;
    assert!(!fixture.index.contains(&repo));

    fixture.clock.advance_monotonic(jump);
    fixture.worker.tick().await;
    assert!(
        fixture.index.contains(&repo),
        "a space past its backoff is still owed a sync"
    );
}

#[tokio::test]
async fn an_oplog_longer_than_a_sync_is_pulled_on_from_where_it_stopped() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);

    let start = Tid::new(TIP).unwrap().timestamp();
    Mock::given(method("GET"))
        .and(path(LIST_OPS))
        .respond_with(move |request: &wiremock::Request| {
            let cursor = request
                .url
                .query_pairs()
                .find(|(key, _)| key == "cursor")
                .map(|(_, rev)| Tid::new(rev).unwrap().timestamp())
                .unwrap_or(start);
            let next = Tid::from_time(cursor + 1, 0);
            let mut put = op("create", TICKET, REV);
            put["rev"] = json!(next.as_ref());
            ResponseTemplate::new(200).set_body_json(json!({"ops": [put], "cursor": next.as_ref()}))
        })
        .with_priority(2)
        .mount(&fixture.server)
        .await;
    let last = Tid::from_time(start + 100, 0);
    mount_car(&fixture.server, Some(TIP), ticket_diff(last.as_ref()), 1).await;
    fixture
        .worker
        .handle(SpaceNotice::Changed(vec![repo.clone()]))
        .await;
    assert_eq!(fixture.index.watermark(&repo), Some(last));

    ops_page(&fixture.server, json!({"ops": []}), 1).await;
    let pulled = hits(&fixture.server, LIST_OPS).await;
    fixture.clock.advance(Duration::from_secs(2));
    fixture.worker.tick().await;
    assert_eq!(
        hits(&fixture.server, LIST_OPS).await,
        pulled + 1,
        "the rest of the oplog is still owed"
    );
}

fn claims(request: &wiremock::Request) -> Value {
    use base64::Engine as _;
    let token = request.headers["authorization"]
        .to_str()
        .unwrap()
        .strip_prefix("Bearer ")
        .unwrap();
    let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(token.split('.').nth(1).unwrap())
        .unwrap();
    serde_json::from_slice(&claims).unwrap()
}

fn audience(request: &wiremock::Request) -> String {
    claims(request)["aud"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn private_reads_go_through_the_mirror_naming_the_knot() {
    let Fixture {
        server: knot,
        plc: _plc,
        worker,
        index,
        pocket: _pocket,
        ..
    } = fixture(json!({"spaces": []}), json!({"ops": []})).await;
    let mirror = mirror_holding_the_space().await;
    let worker = through(&mirror, worker);

    worker.round().await;
    assert!(index.contains(&did(REPO)));
    let authed_at_knot: Vec<String> = knot
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| request.headers.contains_key("authorization"))
        .map(|request| request.url.path().to_owned())
        .collect();
    assert!(
        authed_at_knot.is_empty(),
        "only the open reads go straight to the knot, got {authed_at_knot:?}"
    );
    let at_mirror = mirror.received_requests().await.unwrap();
    assert!(!at_mirror.is_empty());
    for request in &at_mirror {
        assert_eq!(
            request.headers["atproto-proxy"].to_str().unwrap(),
            format!("{KNOT_DID}#tangled_knot")
        );
        assert_eq!(audience(request), MIRROR_DID);
    }
}

async fn mirror_holding_the_space() -> MockServer {
    let mirror = MockServer::start().await;
    mount(&mirror, LIST_SPACES, None, live_space()).await;
    mount(&mirror, LIST_OPS, Some(("space", REPO)), json!({"ops": []})).await;
    mount(
        &mirror,
        LIST_PRIVATE,
        None,
        json!({"spaces": [{"uri": REPO}]}),
    )
    .await;
    seed(&mirror).await;
    mirror
}

fn through(mirror: &MockServer, worker: SyncWorker) -> SyncWorker {
    let proxy = MirrorProxy::new(
        &Url::parse(&mirror.uri()).unwrap(),
        Arc::new(SystemClock::new()),
        RuntimeHasher::default(),
    )
    .unwrap();
    let registration = Arc::new(NotifyRegistration::new(
        Url::parse(NOTIFY_ENDPOINT).unwrap(),
        &signer(),
    ));
    worker
        .with_mirror(Arc::new(proxy), did(MIRROR_DID), registration)
        .unwrap()
}

#[tokio::test]
async fn a_restart_takes_back_the_spaces_the_mirror_holds() {
    // keep knot and _pocket bound or wiremock's pool can hand one of them to mirror
    let Fixture {
        server: knot,
        plc: _plc,
        worker,
        index,
        pocket: _pocket,
        ..
    } = fixture(json!({"spaces": []}), json!({"ops": []})).await;
    let mirror = mirror_holding_the_space().await;
    Mock::given(method("GET"))
        .and(path(LIST_PRIVATE))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&mirror)
        .await;
    let worker = through(&mirror, worker);

    worker.recall().await;
    assert!(!index.contains(&did(REPO)));
    worker.tick().await;
    assert!(index.contains(&did(REPO)));
    assert_eq!(hits(&knot, LIST_HOSTS).await, 0, "no knot needs finding");
    worker.tick().await;
    let asked: Vec<_> = mirror
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.url.path() == LIST_PRIVATE)
        .collect();
    assert_eq!(
        asked.len(),
        2,
        "once the mirror answered it isn't asked again"
    );
    for request in &asked {
        assert_eq!(audience(request), MIRROR_DID);
        assert!(!request.headers.contains_key("atproto-proxy"));
    }
}

async fn hits(server: &MockServer, endpoint: &str) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| request.url.path() == endpoint)
        .count()
}

#[tokio::test]
async fn a_lease_granted_again_whose_notice_got_lost_is_taken_within_the_hour() {
    // a bare `_` would drop the knot or pocket server early, and wiremock's pool
    // can hand it to the mirror
    let Fixture {
        server: _knot,
        plc: _plc,
        worker,
        index,
        clock,
        pocket: _pocket,
        ..
    } = fixture(json!({"spaces": []}), json!({"ops": []})).await;
    let mirror = mirror_holding_the_space().await;
    let worker = through(&mirror, worker);
    worker.tick().await;
    assert!(index.contains(&did(REPO)));

    worker.handle(SpaceNotice::Gone(vec![did(REPO)])).await;
    assert!(!index.contains(&did(REPO)));
    clock.advance(Duration::from_secs(3_600));
    worker.tick().await;
    assert!(index.contains(&did(REPO)));
}

#[tokio::test]
async fn a_change_to_a_known_space_reads_only_that_space() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let (listings, ops) = (
        hits(&fixture.server, LIST_SPACES).await,
        hits(&fixture.server, LIST_OPS).await,
    );

    fixture
        .worker
        .handle(SpaceNotice::Changed(vec![did(REPO)]))
        .await;
    assert_eq!(hits(&fixture.server, LIST_SPACES).await, listings);
    assert!(hits(&fixture.server, LIST_OPS).await > ops);
}

#[tokio::test]
async fn a_known_change_denies_members_until_the_pull_succeeds() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);
    assert!(viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await);

    ops_page(
        &fixture.server,
        json!({"ops": [op("delete", COLLABORATOR, PEER)]}),
        2,
    )
    .await;
    Mock::given(method("GET"))
        .and(path(LIST_OPS))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&fixture.server)
        .await;
    let notice = SpaceNotice::Members(vec![repo.clone()], Some(Tid::new(REV).unwrap()));
    fixture.worker.notices().send(notice.clone()).unwrap();
    fixture.worker.handle(notice).await;
    for viewer in [PEER, OWNER] {
        assert!(!viewed(|| fixture.index.permits(&repo, Some(&did(viewer)))).await);
    }

    let pulls = hits(&fixture.server, LIST_OPS).await;
    fixture.worker.tick().await;
    assert_eq!(hits(&fixture.server, LIST_OPS).await, pulls);
    for viewer in [PEER, OWNER] {
        assert!(!viewed(|| fixture.index.permits(&repo, Some(&did(viewer)))).await);
    }

    fixture.clock.advance(Duration::from_secs(2));
    fixture.worker.tick().await;
    assert!(!viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await);
    assert!(viewed(|| fixture.index.permits(&repo, Some(&did(OWNER)))).await);
}

#[tokio::test]
async fn a_recall_after_a_registration_blip_leaves_members_reading() {
    // a bare `_` would drop the pocket server early, and wiremock's pool can hand it
    // to the mirror
    let Fixture {
        server: knot,
        plc: _plc,
        worker,
        index,
        pocket: _pocket,
        ..
    } = fixture(live_space(), json!({"ops": []})).await;
    seed(&knot).await;
    worker.round().await;
    let repo = did(REPO);
    let mirror = mirror_holding_the_space().await;
    Mock::given(method("GET"))
        .and(path(LIST_OPS))
        .respond_with(ResponseTemplate::new(503))
        .with_priority(1)
        .mount(&mirror)
        .await;
    let worker = through(&mirror, worker);

    worker.recall().await;
    for viewer in [PEER, OWNER] {
        assert!(viewed(|| index.permits(&repo, Some(&did(viewer)))).await);
    }
}

#[tokio::test]
async fn an_expired_lease_stops_serving_before_the_next_tick() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);
    assert!(viewed(|| fixture.index.permits(&repo, Some(&did(OWNER)))).await);

    fixture.clock.advance(Duration::from_secs(86_400 + 1));
    assert!(!viewed(|| fixture.index.permits(&repo, Some(&did(OWNER)))).await);
}

#[tokio::test]
async fn a_change_whose_notice_got_lost_is_pulled_within_the_hour() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);
    assert!(viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await);

    ops_page(
        &fixture.server,
        json!({"ops": [op("delete", COLLABORATOR, PEER)]}),
        2,
    )
    .await;
    fixture.clock.advance(Duration::from_secs(3_600));
    fixture.worker.tick().await;
    assert!(!viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await);
    assert!(viewed(|| fixture.index.permits(&repo, Some(&did(OWNER)))).await);
}

#[tokio::test]
async fn a_gone_space_is_dropped() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    fixture
        .worker
        .handle(SpaceNotice::Gone(vec![did(REPO)]))
        .await;
    assert!(!fixture.index.contains(&did(REPO)));
}

struct FrozenClock {
    start: Instant,
    unix: UnixMicros,
    now: watch::Sender<Instant>,
    armed: mpsc::UnboundedSender<Instant>,
}

fn frozen_clock() -> (Arc<FrozenClock>, mpsc::UnboundedReceiver<Instant>) {
    let (armed, sleeps) = mpsc::unbounded_channel();
    let boot = SystemClock::new();
    let start = boot.now_instant();
    let clock = Arc::new(FrozenClock {
        start,
        unix: boot.now_unix_micros(),
        now: watch::channel(start).0,
        armed,
    });
    (clock, sleeps)
}

async fn next_sleep(sleeps: &mut mpsc::UnboundedReceiver<Instant>) -> Instant {
    timeout(Duration::from_secs(15), sleeps.recv())
        .await
        .unwrap()
        .unwrap()
}

impl Clock for FrozenClock {
    fn now_unix_micros(&self) -> UnixMicros {
        let elapsed = self.now_instant() - self.start;
        UnixMicros::new(self.unix.raw() + elapsed.as_micros() as u64)
    }

    fn now_instant(&self) -> Instant {
        *self.now.borrow()
    }

    fn sleep(&self, duration: Duration) -> SleepFuture {
        self.sleep_until(self.now_instant() + duration)
    }

    fn sleep_until(&self, deadline: Instant) -> SleepFuture {
        self.armed.send(deadline).unwrap();
        let mut now = self.now.subscribe();
        Box::pin(async move {
            now.wait_for(|now| *now >= deadline).await.unwrap();
        })
    }
}

#[tokio::test]
async fn notify_registration_runs_at_startup_and_on_the_workers_tick() {
    use base64::Engine as _;

    let (clock, mut sleeps) = frozen_clock();
    let fixture = fixture_using_clock(
        json!({"spaces": []}),
        json!({"ops": []}),
        false,
        Some(clock.clone()),
    )
    .await;
    let mirror = MockServer::start().await;
    mount(&mirror, LIST_PRIVATE, None, json!({"spaces": []})).await;
    let registrations = AtomicU64::new(0);
    Mock::given(method("POST"))
        .and(path(REGISTER_NOTIFY))
        .respond_with(move |_: &wiremock::Request| {
            match registrations.fetch_add(1, Ordering::Relaxed) {
                1 | 2 => ResponseTemplate::new(503),
                n => {
                    ResponseTemplate::new(200).set_body_json(json!({"created": matches!(n, 0 | 5)}))
                }
            }
        })
        .mount(&mirror)
        .await;

    let worker = through(&mirror, fixture.worker);
    let stop = CancellationToken::new();
    let _stop_on_panic = stop.clone().drop_guard();
    let task = worker.spawn(stop.clone());
    let mut tick = next_sleep(&mut sleeps).await;
    let at_startup = hits(&mirror, REGISTER_NOTIFY).await;
    let mut recalls = vec![hits(&mirror, LIST_PRIVATE).await];
    for _ in 0..6 {
        clock.now.send_replace(tick);
        tick = next_sleep(&mut sleeps).await;
        recalls.push(hits(&mirror, LIST_PRIVATE).await);
    }
    stop.cancel();
    task.await.unwrap();

    let requests: Vec<_> = mirror
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.url.path() == REGISTER_NOTIFY)
        .collect();
    assert_eq!((at_startup, requests.len()), (1, 7));
    assert_eq!(recalls, [1, 1, 1, 2, 2, 3, 3]);
    let mut jtis = std::collections::HashSet::new();
    for request in &requests {
        assert_eq!(request.body, requests[0].body);
        assert_eq!(request.method, "POST");
        assert!(!request.headers.contains_key("atproto-proxy"));
        let token_claims = claims(request);
        assert_eq!(token_claims["iss"], "did:web:indexer");
        assert_eq!(token_claims["aud"], MIRROR_DID);
        assert_eq!(token_claims["lxm"], "org.tangled.space.registerNotify");
        assert!(jtis.insert(token_claims["jti"].as_str().unwrap().to_owned()));
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        assert_eq!(body["endpoint"], NOTIFY_ENDPOINT);
        let token = body["token"].as_str().unwrap();
        assert_eq!(
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(token)
                .unwrap()
                .len(),
            32
        );
    }
}

#[tokio::test]
async fn a_lease_grant_bootstraps_without_waiting_for_a_deadline() {
    let (clock, mut sleeps) = frozen_clock();
    let Fixture {
        server: knot,
        plc: _plc,
        worker,
        index,
        pocket: _pocket,
        ..
    } = fixture_using_clock(
        json!({"spaces": []}),
        json!({"ops": []}),
        true,
        Some(clock.clone()),
    )
    .await;
    let mirror = mirror_holding_the_space().await;
    over(&mirror, LIST_PRIVATE, None, 200, json!({"spaces": []}), 1).await;

    let worker = through(&mirror, worker);
    let notices = worker.notices();
    let stop = CancellationToken::new();
    let _stop_on_panic = stop.clone().drop_guard();
    let task = worker.spawn(stop.clone());
    let tick = next_sleep(&mut sleeps).await;
    notices
        .relay(MirrorNotice::new(
            "org.tangled.knot.notifyLeaseGranted",
            json!({"spaces": [REPO], "leases": [{"space": REPO, "expiresAt": future(3600)}]}),
            Some(&knot.uri()),
        ))
        .await
        .unwrap();
    assert_eq!(next_sleep(&mut sleeps).await, tick);
    assert_eq!(hits(&mirror, LIST_SPACES).await, 0);
    assert_eq!(hits(&mirror, GET_REPO).await, 1);
    let repo = did(REPO);
    assert!(viewed(|| index.permits(&repo, Some(&did(OWNER)))).await);
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn a_lease_grant_uses_the_knot_expiry_instead_of_listing_spaces() {
    for (hint, known_origin, listed, fetched) in [
        (future(3600), true, 0, 1),
        (future(3600), false, 1, 1),
        ("2000-01-01T00:00:00Z".to_owned(), true, 0, 0),
    ] {
        let (clock, mut sleeps) = frozen_clock();
        let Fixture {
            server: knot,
            plc: _plc,
            pocket: _pocket,
            worker,
            index,
            ..
        } = fixture_using_clock(
            json!({"spaces": []}),
            json!({"ops": []}),
            true,
            Some(clock.clone()),
        )
        .await;
        let mirror = mirror_holding_the_space().await;
        over(&mirror, LIST_PRIVATE, None, 200, json!({"spaces": []}), 1).await;
        let worker = through(&mirror, worker);
        let notices = worker.notices();
        let stop = CancellationToken::new();
        let _stop_on_panic = stop.clone().drop_guard();
        let task = worker.spawn(stop.clone());
        next_sleep(&mut sleeps).await;
        let body = json!({"spaces": [REPO], "leases": [{"space": REPO, "expiresAt": hint}]});
        let origin = if known_origin {
            knot.uri()
        } else {
            "http://wrong.example".to_owned()
        };
        notices
            .relay(MirrorNotice::new(
                "org.tangled.knot.notifyLeaseGranted",
                body,
                Some(&origin),
            ))
            .await
            .unwrap();
        next_sleep(&mut sleeps).await;
        assert_eq!(hits(&mirror, LIST_SPACES).await, listed);
        assert_eq!(hits(&mirror, GET_REPO).await, fetched);
        assert_eq!(
            viewed(|| index.permits(&did(REPO), Some(&did(OWNER)))).await,
            fetched != 0
        );
        stop.cancel();
        task.await.unwrap();
    }
}

#[tokio::test]
async fn an_expired_grant_cannot_publish_a_late_snapshot() {
    let (clock, mut sleeps) = frozen_clock();
    let Fixture {
        server: knot,
        plc: _plc,
        pocket: _pocket,
        worker,
        index,
        ..
    } = fixture_using_clock(
        json!({"spaces": []}),
        json!({"ops": []}),
        true,
        Some(clock.clone()),
    )
    .await;
    let mirror = mirror_holding_the_space().await;
    over(&mirror, LIST_PRIVATE, None, 200, json!({"spaces": []}), 1).await;
    let pulling = Arc::new(tokio::sync::Notify::new());
    let started = Arc::clone(&pulling);
    let car = snapshot(roster(), TIP);
    Mock::given(method("GET"))
        .and(path(GET_REPO))
        .respond_with(move |_: &wiremock::Request| {
            started.notify_one();
            ResponseTemplate::new(200)
                .set_body_bytes(car.clone())
                .set_delay(Duration::from_millis(500))
        })
        .with_priority(1)
        .mount(&mirror)
        .await;
    let worker = through(&mirror, worker);
    let notices = worker.notices();
    let stop = CancellationToken::new();
    let _stop_on_panic = stop.clone().drop_guard();
    let task = worker.spawn(stop.clone());
    next_sleep(&mut sleeps).await;
    let body = json!({"spaces": [REPO], "leases": [{"space": REPO, "expiresAt": future(5)}]});
    notices
        .relay(MirrorNotice::new(
            "org.tangled.knot.notifyLeaseGranted",
            body,
            Some(&knot.uri()),
        ))
        .await
        .unwrap();
    timeout(Duration::from_secs(5), pulling.notified())
        .await
        .unwrap();
    clock
        .now
        .send_replace(clock.now_instant() + Duration::from_secs(6));
    next_sleep(&mut sleeps).await;
    assert!(!index.contains(&did(REPO)));
    assert_eq!(hits(&mirror, LIST_SPACES).await, 0);
    assert_eq!(hits(&mirror, GET_REPO).await, 1);
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn a_lease_notice_recovers_from_a_home_miss_before_the_next_tick() {
    let (clock, mut sleeps) = frozen_clock();
    let Fixture {
        server: _knot,
        plc,
        worker,
        index,
        pocket: _pocket,
        ..
    } = fixture_using_clock(
        json!({"spaces": []}),
        json!({"ops": []}),
        true,
        Some(clock.clone()),
    )
    .await;
    let mirror = mirror_holding_the_space().await;
    over(&mirror, LIST_PRIVATE, None, 200, json!({"spaces": []}), 1).await;
    Mock::given(method("GET"))
        .and(path(format!("/{REPO}")))
        .respond_with(ResponseTemplate::new(404))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&plc)
        .await;

    let worker = through(
        &mirror,
        worker.with_entropy(Arc::new(SeededEntropy::new(1))),
    );
    let notices = worker.notices();
    let stop = CancellationToken::new();
    let _stop_on_panic = stop.clone().drop_guard();
    let task = worker.spawn(stop.clone());
    let tick = next_sleep(&mut sleeps).await;
    let repo = did(REPO);
    notices
        .send(SpaceNotice::Changed(vec![repo.clone()]))
        .unwrap();
    let after_miss = next_sleep(&mut sleeps).await;
    assert_eq!(hits(&plc, &format!("/{REPO}")).await, 1);
    assert!(after_miss > clock.now_instant() + Duration::from_secs(1));
    assert!(!index.contains(&repo), "the first home lookup missed");

    let within = clock.now_instant() + Duration::from_secs(3);
    assert!(within < tick);
    clock.now.send_replace(within);
    if after_miss <= within {
        next_sleep(&mut sleeps).await;
    }
    let readable = viewed(|| index.permits(&repo, Some(&did(OWNER)))).await;
    stop.cancel();
    task.await.unwrap();
    assert!(
        readable,
        "one lease notice should make the repo readable within three seconds after a home miss"
    );
}

#[tokio::test]
async fn a_public_claim_retires_a_space_on_notice_without_waiting_for_tick() {
    let (clock, mut sleeps) = frozen_clock();
    let Fixture {
        server: _knot,
        plc: _plc,
        worker,
        index,
        claims,
        pocket: _pocket,
        ..
    } = fixture_using_clock(
        json!({"spaces": []}),
        json!({"ops": []}),
        true,
        Some(clock.clone()),
    )
    .await;
    let mirror = mirror_holding_the_space().await;
    let worker = through(&mirror, worker);
    let notices = worker.notices();
    let stop = CancellationToken::new();
    let _stop_on_panic = stop.clone().drop_guard();
    let task = worker.spawn(stop.clone());
    let tick = next_sleep(&mut sleeps).await;
    let repo = did(REPO);
    assert!(index.contains(&repo));

    claims.upsert_declaration(
        &at(&format!(
            "at://{OWNER}/org.tangled.repo.declaration/shell-cove"
        )),
        &repo,
    );
    claims.upsert_manifest(
        &at(&format!("at://{REPO}/{MANIFEST}/self")),
        &did(OWNER),
        "shell-cove",
        Vec::new(),
    );
    notices.public_claimed(&repo);
    assert_eq!(next_sleep(&mut sleeps).await, tick);
    assert!(
        !index.contains(&repo),
        "the claim should retire the private copy"
    );

    notices
        .send(SpaceNotice::Changed(vec![repo.clone()]))
        .unwrap();
    assert_eq!(next_sleep(&mut sleeps).await, tick);
    assert!(
        !index.contains(&repo),
        "a late notice must not restore a public repo to the private index"
    );
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn a_private_space_missing_from_hydrant_is_synced_from_its_knot() {
    let hydrant = MockServer::start().await;
    over(
        &hydrant,
        DESCRIBE_REPO,
        Some(("repo", REPO)),
        400,
        json!({"error": "InvalidRequest", "message": "repo not found"}),
        1,
    )
    .await;
    let fixture =
        fixture_with_hydrant(live_space(), json!({"ops": []}), true, None, Some(&hydrant)).await;
    seed(&fixture.server).await;
    let pds = "https://space.example/";
    over(
        &fixture.plc,
        &format!("/{REPO}"),
        None,
        200,
        json!({"id": REPO, "service": [
            {"id": "#tangled_knot", "type": "TangledKnot", "serviceEndpoint": fixture.server.uri()},
            {"id": "#atproto_pds", "type": "AtprotoPersonalDataServer", "serviceEndpoint": pds},
        ]}),
        1,
    )
    .await;

    let repo = did(REPO);
    fixture
        .worker
        .handle(SpaceNotice::Changed(vec![repo.clone()]))
        .await;

    let manifest = viewed(|| {
        fixture
            .index
            .resolve(&repo, Some(&did(OWNER)), &nsid(MANIFEST), &rkey("self"))
    })
    .await;
    assert!(matches!(manifest, Some(PrivateHit::Serve(_))));
    let admission = viewed(|| fixture.index.reader().admission(&repo, Some(&did(OWNER)))).await;
    let Admission::Member { doc: Some(doc), .. } = admission else {
        panic!("member received no document: {admission:?}");
    };
    assert_eq!(doc.did, repo);
    assert_eq!(doc.pds.as_ref().map(Url::as_str), Some(pds));
    assert!(hits(&fixture.plc, &format!("/{REPO}")).await > 0);
    assert_eq!(hits(&hydrant, DESCRIBE_REPO).await, 0);
}

#[tokio::test]
async fn a_did_doc_for_a_different_repo_cannot_name_its_knot() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    over(
        &fixture.plc,
        &format!("/{REPO}"),
        None,
        200,
        json!({"id": "did:plc:other", "service": [{"id": "#tangled_knot", "type": "TangledKnot", "serviceEndpoint": fixture.server.uri()}]}),
        1,
    )
    .await;

    let repo = did(REPO);
    fixture
        .worker
        .handle(SpaceNotice::Changed(vec![repo.clone()]))
        .await;
    assert_eq!(hits(&fixture.plc, &format!("/{REPO}")).await, 1);
    assert!(!fixture.index.contains(&repo));
}

#[tokio::test]
async fn another_space_notice_retries_a_home_lookup_without_waiting_for_tick() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    Mock::given(method("GET"))
        .and(path(format!("/{REPO}")))
        .respond_with(ResponseTemplate::new(404))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&fixture.plc)
        .await;

    let repo = did(REPO);
    let changed = SpaceNotice::Changed(vec![repo.clone()]);
    fixture.worker.handle(changed.clone()).await;
    assert_eq!(hits(&fixture.plc, &format!("/{REPO}")).await, 1);
    assert!(
        !fixture.index.contains(&repo),
        "the repo has no visible home yet"
    );

    fixture.worker.handle(changed).await;
    assert!(
        fixture.index.contains(&repo),
        "the second notice takes the space before a tick"
    );
    members_get_in(&fixture).await;
}

#[tokio::test]
async fn a_change_that_failed_is_tried_again_on_the_next_tick() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    Mock::given(method("GET"))
        .and(path(LIST_SPACES))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&fixture.server)
        .await;
    fixture
        .worker
        .handle(SpaceNotice::Changed(vec![did(REPO)]))
        .await;
    assert!(!fixture.index.contains(&did(REPO)));

    fixture.clock.advance(Duration::from_secs(60));
    fixture.worker.tick().await;
    assert!(fixture.index.contains(&did(REPO)));
}

#[tokio::test]
async fn a_lease_that_looks_run_out_stays_only_if_its_knot_renewed_it() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;

    let renewed = json!({"spaces": [{"uri": REPO, "expiresAt": future(4 * 86_400)}]});
    over(&fixture.server, LIST_SPACES, None, 200, renewed, 1).await;
    fixture.clock.advance(Duration::from_secs(2 * 86_400));
    fixture.worker.tick().await;
    assert!(fixture.index.contains(&did(REPO)));

    fixture.clock.advance(Duration::from_secs(3 * 86_400));
    fixture.worker.tick().await;
    assert!(!fixture.index.contains(&did(REPO)));
}

#[tokio::test]
async fn a_knot_the_did_doc_doesnt_name_cant_fill_a_space() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    mount_home(&fixture.plc, REPO, "https://knot.elsewhere.example", 1).await;
    fixture.worker.round().await;
    fixture.worker.round().await;
    assert!(!fixture.index.contains(&did(REPO)));
    let lookups = hits(&fixture.plc, &format!("/{REPO}")).await;
    assert_eq!(
        lookups, 1,
        "the second round remembers the knot isn't the repo's"
    );
}

#[tokio::test]
async fn a_knot_the_did_doc_doesnt_name_cant_drop_a_space() {
    let past = json!({"spaces": [{"uri": REPO, "expiresAt": future(0)}]});
    let fixture = fixture(past, json!({"ops": []})).await;
    let home = Url::parse("https://knot.elsewhere.example").unwrap();
    fixture.index.note_space(home.clone(), &did(REPO), None);
    mount_home(&fixture.plc, REPO, home.as_str(), 1).await;
    fixture.worker.round().await;
    assert!(fixture.index.contains(&did(REPO)));
}

async fn pocket_answers_once(pocket: &MockServer, status: u16, body: Value) {
    pocket_replies_once(pocket, ResponseTemplate::new(status).set_body_json(body)).await;
}

async fn pocket_replies_once(pocket: &MockServer, reply: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(POCKET_GET_RECORD))
        .respond_with(reply)
        .up_to_n_times(1)
        .with_priority(1)
        .mount(pocket)
        .await;
}

async fn nobody_gets_in(fixture: &Fixture) {
    let repo = did(REPO);
    for viewer in [OWNER, PEER, "did:plc:crab"] {
        assert!(
            !viewed(|| fixture.index.permits(&repo, Some(&did(viewer)))).await,
            "{viewer}"
        );
        let hit = viewed(|| {
            fixture
                .index
                .resolve(&repo, Some(&did(viewer)), &nsid(MANIFEST), &rkey("self"))
        })
        .await;
        assert!(matches!(hit, Some(PrivateHit::Deny)), "{viewer}");
    }
    let named = viewed(|| {
        fixture
            .index
            .repo_by_name(&did(OWNER), "shell-cove", Some(&did(OWNER)))
    })
    .await;
    assert_eq!(named, None);
}

async fn members_get_in(fixture: &Fixture) {
    let repo = did(REPO);
    assert!(viewed(|| fixture.index.permits(&repo, Some(&did(OWNER)))).await);
    assert!(viewed(|| fixture.index.permits(&repo, Some(&did(PEER)))).await);
    assert!(!viewed(|| fixture.index.permits(&repo, Some(&did("did:plc:crab")))).await);
}

#[tokio::test]
async fn bobbin_asks_the_owners_pocket_for_the_declaration_in_its_own_name() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;

    let asked = fixture.pocket.received_requests().await.unwrap();
    assert_eq!(asked.len(), 1);
    let query: HashMap<_, _> = asked[0].url.query_pairs().collect();
    assert_eq!(query["repo"], OWNER);
    assert_eq!(query["collection"], DECLARATION);
    assert_eq!(query["rkey"], "shell-cove");
    let token = claims(&asked[0]);
    assert_eq!(token["iss"], "did:web:indexer");
    assert_eq!(token["aud"], APP_DID);
    assert_eq!(token["lxm"], "com.bad-example.pocket.getRecord");
    members_get_in(&fixture).await;
}

#[tokio::test]
async fn a_space_with_no_declaration_lets_nobody_in_until_its_owner_writes_one() {
    for (status, body) in [
        (404, json!({})),
        (400, json!({"error": "NotFound"})),
        (400, json!({"error": "RecordNotFound"})),
        (400, json!({"error": "Forbidden"})),
    ] {
        let fixture = fixture(live_space(), json!({"ops": []})).await;
        seed(&fixture.server).await;
        pocket_answers_once(&fixture.pocket, status, body).await;

        fixture.worker.round().await;
        assert!(fixture.index.contains(&did(REPO)));
        nobody_gets_in(&fixture).await;

        fixture.worker.tick().await;
        let asks = hits(&fixture.pocket, POCKET_GET_RECORD).await;
        assert_eq!(asks, 1, "{status} backs off instead of asking every tick");
        nobody_gets_in(&fixture).await;

        fixture.clock.advance(Duration::from_secs(61));
        fixture.worker.tick().await;
        assert_eq!(hits(&fixture.pocket, POCKET_GET_RECORD).await, 2);
        members_get_in(&fixture).await;
    }
}

#[tokio::test]
async fn a_declaration_for_another_repo_claims_nothing() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    over(
        &fixture.pocket,
        POCKET_GET_RECORD,
        Some(("rkey", "shell-cove")),
        200,
        json!({"value": {"$type": DECLARATION, "repo": "did:plc:other"}}),
        1,
    )
    .await;

    fixture.worker.round().await;
    nobody_gets_in(&fixture).await;
}

#[tokio::test]
async fn a_rename_asks_pocket_about_the_new_name() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    members_get_in(&fixture).await;

    let mut blocks = Blocks::new();
    let cid = block(
        &mut blocks,
        &json!({"$type": MANIFEST, "declaration": {"owner": OWNER, "name": "Reef-Den"}}),
    );
    let mut update = op("update", MANIFEST, "self");
    update["cid"] = json!(cid.to_string());
    mount_car(
        &fixture.server,
        Some(TIP),
        commit_car(blocks, REPO, REV, cid),
        1,
    )
    .await;
    ops_page(&fixture.server, json!({"ops": [update]}), 3).await;
    fixture.worker.round().await;
    nobody_gets_in(&fixture).await;
    let asked = fixture.pocket.received_requests().await.unwrap();
    let last = asked.last().unwrap();
    assert_eq!(
        last.url.query_pairs().collect::<HashMap<_, _>>()["rkey"],
        "reef-den"
    );

    declare(&fixture.pocket, "reef-den", REPO).await;
    fixture.clock.advance(Duration::from_secs(61));
    fixture.worker.tick().await;
    members_get_in(&fixture).await;
    let named = viewed(|| {
        fixture
            .index
            .repo_by_name(&did(OWNER), "reef-den", Some(&did(OWNER)))
    })
    .await;
    assert_eq!(named, Some(did(REPO)));
}

#[tokio::test]
async fn without_a_pocket_no_space_is_readable() {
    let fixture = fixture_with(live_space(), json!({"ops": []}), false).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    fixture.worker.tick().await;

    assert!(fixture.index.contains(&did(REPO)));
    nobody_gets_in(&fixture).await;
    assert_eq!(hits(&fixture.pocket, POCKET_GET_RECORD).await, 0);
}

#[tokio::test]
async fn a_pocket_that_keeps_saying_no_is_asked_less_and_less() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    over(&fixture.pocket, POCKET_GET_RECORD, None, 404, json!({}), 1).await;
    fixture.worker.round().await;
    assert_eq!(hits(&fixture.pocket, POCKET_GET_RECORD).await, 1);

    fixture.clock.advance(Duration::from_secs(61));
    fixture.worker.tick().await;
    assert_eq!(hits(&fixture.pocket, POCKET_GET_RECORD).await, 2);

    fixture.clock.advance(Duration::from_secs(61));
    fixture.worker.tick().await;
    assert_eq!(
        hits(&fixture.pocket, POCKET_GET_RECORD).await,
        2,
        "the second miss waits twice as long"
    );

    fixture.clock.advance(Duration::from_secs(60));
    fixture.worker.tick().await;
    assert_eq!(hits(&fixture.pocket, POCKET_GET_RECORD).await, 3);
}

#[tokio::test]
async fn a_name_that_cant_be_a_record_key_never_reaches_pocket() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    let manifest =
        json!({"$type": MANIFEST, "declaration": {"owner": OWNER, "name": "Shell/Cove"}});
    let mut rows = roster();
    rows[0].2 = manifest.clone();
    mount_car(&fixture.server, None, snapshot(rows, TIP), 1).await;
    listing(
        &fixture.server,
        MANIFEST,
        json!({"records": [{
            "uri": format!("at://{REPO}/{MANIFEST}/self"),
            "cid": CID,
            "value": manifest,
        }]}),
        1,
    )
    .await;
    fixture.worker.round().await;

    assert!(fixture.index.contains(&did(REPO)));
    nobody_gets_in(&fixture).await;
    assert_eq!(hits(&fixture.pocket, POCKET_GET_RECORD).await, 0);
}

#[tokio::test]
async fn a_pocket_error_or_bad_reply_is_asked_again_on_the_next_tick() {
    let oversize = json!({"value": {"repo": REPO}, "padding": "x".repeat(70 * 1024)});
    let replies = [
        ResponseTemplate::new(500).set_body_json(json!({"error": "boooo"})),
        ResponseTemplate::new(200).set_body_raw("<html>oops</html>", "text/html"),
        ResponseTemplate::new(200).set_body_json(oversize),
    ];
    for reply in replies {
        let fixture = fixture(live_space(), json!({"ops": []})).await;
        seed(&fixture.server).await;
        pocket_replies_once(&fixture.pocket, reply).await;

        fixture.worker.round().await;
        nobody_gets_in(&fixture).await;

        fixture.worker.tick().await;
        members_get_in(&fixture).await;
        assert_eq!(hits(&fixture.pocket, POCKET_GET_RECORD).await, 2);
    }
}

#[tokio::test]
async fn a_declaration_that_went_away_takes_the_claim_with_it() {
    let elsewhere = json!({"value": {"$type": DECLARATION, "repo": "did:plc:other"}});
    for (status, body) in [(404, json!({"error": "RecordNotFound"})), (200, elsewhere)] {
        let fixture = fixture(live_space(), json!({"ops": []})).await;
        seed(&fixture.server).await;
        fixture.worker.round().await;
        members_get_in(&fixture).await;

        over(&fixture.pocket, POCKET_GET_RECORD, None, status, body, 1).await;
        fixture.worker.tick().await;
        members_get_in(&fixture).await;

        fixture.clock.advance(Duration::from_secs(3_601));
        fixture.worker.tick().await;
        nobody_gets_in(&fixture).await;
    }
}

async fn crewed(server: &MockServer) {
    let crew = [PEER, "did:plc:kelp"].map(|member| {
        json!({"uri": format!("at://{REPO}/{COLLABORATOR}/{member}"), "cid": CID, "value": {"$type": COLLABORATOR}})
    });
    listing(server, COLLABORATOR, json!({"records": crew}), 1).await;
    let mut rows = roster().to_vec();
    rows.push((COLLABORATOR, "did:plc:kelp", json!({"$type": COLLABORATOR})));
    mount_car(server, None, snapshot(rows, TIP), 1).await;
}

#[tokio::test]
async fn a_rebuilt_roster_leaves_out_a_deleted_collaborator() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    crewed(&fixture.server).await;
    let account = json!({"did": PEER, "active": false, "status": "deleted"});
    mount(&fixture.server, REPO_STATUS, Some(("did", PEER)), account).await;

    fixture.worker.round().await;
    let repo = did(REPO);
    for (viewer, readable) in [(OWNER, true), ("did:plc:kelp", true), (PEER, false)] {
        let permitted = viewed(|| fixture.index.permits(&repo, Some(&did(viewer)))).await;
        assert_eq!(permitted, readable, "{viewer}");
    }
}

#[tokio::test]
async fn a_deleted_collaborator_only_in_the_snapshot_cannot_read_it() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    let deleted = "did:plc:kelp";
    let rows =
        roster()
            .into_iter()
            .chain([(COLLABORATOR, deleted, json!({"$type": COLLABORATOR}))]);
    mount_car(&fixture.server, None, snapshot(rows, TIP), 1).await;
    let account = json!({"did": deleted, "active": false, "status": "deleted"});
    mount(
        &fixture.server,
        REPO_STATUS,
        Some(("did", deleted)),
        account,
    )
    .await;

    fixture.worker.round().await;
    members_get_in(&fixture).await;
    assert!(!viewed(|| fixture.index.permits(&did(REPO), Some(&did(deleted)))).await);
}

#[tokio::test]
async fn a_roster_hydrant_cant_vouch_for_is_read_again_on_the_next_tick() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    crewed(&fixture.server).await;
    Mock::given(method("GET"))
        .and(path(REPO_STATUS))
        .and(query_param("did", "did:plc:kelp"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"error": "boooo"})))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&fixture.server)
        .await;

    fixture.worker.round().await;
    nobody_gets_in(&fixture).await;
    fixture.clock.advance(Duration::from_secs(2));
    fixture.worker.tick().await;
    members_get_in(&fixture).await;
}

#[tokio::test]
async fn a_deleted_owner_cant_claim_a_space_their_pocket_still_declares() {
    for (status, readable) in [("deleted", false), ("deactivated", true)] {
        let fixture = fixture(live_space(), json!({"ops": []})).await;
        seed(&fixture.server).await;
        let account = json!({"did": OWNER, "active": false, "status": status});
        mount(&fixture.server, REPO_STATUS, Some(("did", OWNER)), account).await;

        fixture.worker.round().await;
        fixture.clock.advance(Duration::from_secs(3_601));
        fixture.worker.tick().await;
        match readable {
            true => members_get_in(&fixture).await,
            false => nobody_gets_in(&fixture).await,
        }
    }
}

#[tokio::test]
async fn an_owner_hydrant_cant_answer_for_is_asked_about_again_on_the_next_tick() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    Mock::given(method("GET"))
        .and(path(REPO_STATUS))
        .and(query_param("did", OWNER))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"error": "boooo"})))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&fixture.server)
        .await;

    fixture.worker.round().await;
    nobody_gets_in(&fixture).await;
    fixture.worker.tick().await;
    members_get_in(&fixture).await;
}

#[tokio::test]
async fn a_claim_outlasts_a_pocket_that_doesnt_answer() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;

    over(
        &fixture.pocket,
        POCKET_GET_RECORD,
        None,
        500,
        json!({"error": "boooo"}),
        1,
    )
    .await;
    fixture.clock.advance(Duration::from_secs(3_601));
    fixture.worker.tick().await;
    members_get_in(&fixture).await;
}

#[tokio::test]
async fn a_space_that_moved_is_taken_from_its_new_knot_while_the_old_one_still_lists_it() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);

    let moved = MockServer::start().await;
    mount(
        &moved,
        "/xrpc/org.tangled.knot.describeKnot",
        None,
        json!({"did": "did:plc:moved"}),
    )
    .await;
    mount(&moved, LIST_SPACES, None, live_space()).await;
    mount(&moved, LIST_OPS, Some(("space", REPO)), json!({"ops": []})).await;
    seed(&moved).await;
    for subject in [REPO, "did:plc:moved"] {
        mount_home(&fixture.plc, subject, &moved.uri(), 1).await;
    }
    fixture
        .worker
        .handle(SpaceNotice::Changed(vec![repo.clone()]))
        .await;
    assert_eq!(
        fixture.index.origin(&repo),
        Some(Url::parse(&moved.uri()).unwrap())
    );
}

#[tokio::test]
async fn a_space_handed_back_to_its_old_knot_isnt_taken_again_on_every_change() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);

    let foster = MockServer::start().await;
    mount(
        &foster,
        "/xrpc/org.tangled.knot.describeKnot",
        None,
        json!({"did": "did:plc:foster"}),
    )
    .await;
    mount(&foster, LIST_SPACES, None, live_space()).await;
    mount(&foster, LIST_OPS, Some(("space", REPO)), json!({"ops": []})).await;
    seed(&foster).await;
    for subject in [REPO, "did:plc:foster"] {
        mount_home(&fixture.plc, subject, &foster.uri(), 2).await;
    }
    let changed = || {
        fixture
            .worker
            .handle(SpaceNotice::Changed(vec![repo.clone()]))
    };
    changed().await;
    assert_eq!(
        fixture.index.origin(&repo),
        Some(Url::parse(&foster.uri()).unwrap())
    );

    mount_home(&fixture.plc, REPO, &fixture.server.uri(), 1).await;
    changed().await;
    assert_eq!(
        fixture.index.origin(&repo),
        Some(Url::parse(&fixture.server.uri()).unwrap())
    );
    let listings = hits(&fixture.server, LIST_SPACES).await;
    changed().await;
    assert_eq!(hits(&fixture.server, LIST_SPACES).await, listings);
}

#[tokio::test]
async fn a_knot_the_did_doc_stopped_naming_cant_keep_filling_a_space() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    assert!(fixture.index.contains(&did(REPO)));

    mount_home(&fixture.plc, REPO, "https://knot.elsewhere.example", 1).await;
    fixture.worker.round().await;
    assert!(!fixture.index.contains(&did(REPO)));
}

#[tokio::test]
async fn a_space_dropped_while_its_knot_was_unreachable_is_taken_back_once_it_answers() {
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    fixture.worker.round().await;
    let repo = did(REPO);

    let renewed = json!({"spaces": [{"uri": REPO, "expiresAt": future(4 * 86_400)}]});
    over(&fixture.server, LIST_SPACES, None, 200, renewed, 2).await;
    Mock::given(method("GET"))
        .and(path(LIST_SPACES))
        .respond_with(ResponseTemplate::new(502).set_body_json(json!({"error": "UpstreamFailed"})))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&fixture.server)
        .await;
    fixture.clock.advance(Duration::from_secs(86_400 + 3_660));
    fixture.worker.tick().await;
    assert!(!fixture.index.contains(&repo));

    fixture.clock.advance(Duration::from_secs(60));
    fixture.worker.tick().await;
    assert!(
        fixture.index.contains(&repo),
        "the knot still leases the space, so it's taken back"
    );
}

#[tokio::test]
async fn polling_never_hands_a_host_a_token_for_a_knot_its_did_doc_doesnt_name() {
    const VICTIM_KNOT: &str = "did:plc:victimknot";
    let fixture = fixture(live_space(), json!({"ops": []})).await;
    seed(&fixture.server).await;
    over(
        &fixture.server,
        "/xrpc/org.tangled.knot.describeKnot",
        None,
        200,
        json!({"did": VICTIM_KNOT}),
        1,
    )
    .await;
    mount_home(&fixture.plc, VICTIM_KNOT, "https://knot.victim.example", 1).await;

    fixture.worker.round().await;

    let leaked: Vec<String> = fixture
        .server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| request.headers.contains_key("authorization"))
        .filter(|request| audience(request) == VICTIM_KNOT)
        .map(|request| request.url.path().to_owned())
        .collect();
    assert!(
        leaked.is_empty(),
        "bobbin sent {} tokens with aud {VICTIM_KNOT}, whose did doc names another host: {leaked:?}",
        fixture.server.uri(),
    );
}
