use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{CoverageWatch, EdgeStore, IssueStateKind, PullStatusKind, StateIndex};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_types::edges::Edge;
use bobbin_types::ids::SubjectRef;
use bobbin_xrpc::{AppState, router};
use http::{Request, StatusCode};
use jacquard_common::DefaultStr;
use jacquard_common::types::datetime::Datetime;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::AtUri;
use serde_json::{Value, json};
use tower::ServiceExt;
use url::Url;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";

fn at(value: &str) -> AtUri<DefaultStr> {
    AtUri::new_owned(value).unwrap()
}

fn did(value: &str) -> Did<DefaultStr> {
    Did::new_owned(value).unwrap()
}

fn nsid(value: &'static str) -> Nsid<DefaultStr> {
    Nsid::new_static(value).unwrap()
}

fn rkey(value: &str) -> Rkey<DefaultStr> {
    Rkey::new_owned(value).unwrap()
}

fn now_micros() -> u64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    elapsed
        .as_secs()
        .saturating_mul(1_000_000)
        .saturating_add(elapsed.subsec_micros().into())
}

struct Harness {
    server: MockServer,
    edges: Arc<EdgeStore>,
    resolver: Arc<RepoIdResolver>,
    state: AppState,
}

impl Harness {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let edges = Arc::new(EdgeStore::new(RuntimeHasher::default()));
        let resolver = Arc::new(RepoIdResolver::detached(RuntimeHasher::default()));
        let state = AppState::new(
            Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
            SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap(),
            edges.clone(),
            Arc::new(StateIndex::<IssueStateKind>::new(RuntimeHasher::default())),
            Arc::new(StateIndex::<PullStatusKind>::new(RuntimeHasher::default())),
            Arc::new(CoverageWatch::new()),
            Arc::new(
                SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap(),
            ) as Arc<dyn SearchReader>,
            resolver.clone(),
            Arc::new(bobbin_xrpc::default_directory()),
        );
        Self {
            server,
            edges,
            resolver,
            state,
        }
    }

    fn add_edge(&self, kind: &'static str, subject: Did<DefaultStr>, source: &str, micros: u64) {
        self.edges.add(Edge {
            kind: nsid(kind),
            subject: SubjectRef::Did(subject),
            source: at(source),
            sort_micros: micros,
        });
    }

    async fn mount_repo(
        &self,
        owner: Did<DefaultStr>,
        record_key: Rkey<DefaultStr>,
        repo_did: Did<DefaultStr>,
        name: &str,
    ) {
        self.resolver
            .observe(
                owner.clone(),
                record_key.clone(),
                Some(repo_did.clone()),
                Some(name.into()),
                &Datetime::raw_str("2026-05-01T00:00:00Z"),
            )
            .await;
        let uri = format!(
            "at://{}/sh.tangled.repo/{}",
            owner.as_ref(),
            record_key.as_ref()
        );
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.getRecord"))
            .and(query_param("repo", owner.as_ref()))
            .and(query_param("collection", "sh.tangled.repo"))
            .and(query_param("rkey", record_key.as_ref()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "uri": uri,
                "cid": CID,
                "value": {
                    "$type": "sh.tangled.repo",
                    "name": name,
                    "knot": "knot.example.com",
                    "repoDid": repo_did.as_ref(),
                    "createdAt": "2026-08-01T00:00:00Z"
                }
            })))
            .mount(&self.server)
            .await;
    }
}

#[tokio::test]
async fn get_trending_returns_fixed_viewer_neutral_candidates() {
    let harness = Harness::new().await;
    let viewer = did("did:plc:viewer");
    let popular = did("did:plc:popular");
    let second = did("did:plc:second");
    let compiler = did("did:plc:compiler");
    let editor = did("did:plc:editor");
    let stale = did("did:plc:stale");
    let now = now_micros();

    [
        ("did:plc:a", "p1", popular.clone()),
        ("did:plc:b", "p2", popular.clone()),
        ("did:plc:viewer", "p3", popular.clone()),
        ("did:plc:c", "s1", second.clone()),
        ("did:plc:a", "v1", viewer.clone()),
        ("did:plc:b", "v2", viewer.clone()),
        ("did:plc:c", "v3", viewer.clone()),
        ("did:plc:d", "v4", viewer.clone()),
    ]
    .into_iter()
    .for_each(|(author, key, subject)| {
        harness.add_edge(
            "org.tangled.graph.follow",
            subject,
            &format!("at://{author}/org.tangled.graph.follow/{key}"),
            now,
        );
    });

    [
        ("did:plc:viewer", "c1", compiler.clone(), now),
        ("did:plc:a", "c2", compiler.clone(), now),
        ("did:plc:b", "c3", compiler.clone(), now),
        ("did:plc:c", "e1", editor.clone(), now),
        (
            "did:plc:a",
            "x1",
            stale.clone(),
            now - 8 * 24 * 60 * 60 * 1_000_000,
        ),
    ]
    .into_iter()
    .for_each(|(author, key, subject, micros)| {
        harness.add_edge(
            "org.tangled.feed.star",
            subject,
            &format!("at://{author}/org.tangled.feed.star/{key}"),
            micros,
        );
    });

    harness
        .mount_repo(
            did("did:plc:owner"),
            rkey("compiler"),
            compiler.clone(),
            "compiler",
        )
        .await;
    harness
        .mount_repo(
            did("did:plc:maker"),
            rkey("editor"),
            editor.clone(),
            "editor",
        )
        .await;

    let response = router(harness.state)
        .oneshot(
            Request::builder()
                .uri("/xrpc/sh.tangled.actor.getTrending")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1 << 20).await.unwrap()).unwrap();

    let people = body["people"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["did"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        people,
        vec![viewer.as_ref(), popular.as_ref(), second.as_ref()]
    );
    assert_eq!(body["people"][1]["followersCount"], 3);
    assert!(body["people"][0]["viewer"].is_null());
    let repos = body["repos"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["did"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(repos, vec![compiler.as_ref(), editor.as_ref()]);
    assert_eq!(body["repos"][0]["starCount"], 3);
    assert!(body["repos"][0]["viewer"].is_null());
}

#[tokio::test]
async fn trending_repos_count_open_issues_open_pulls_and_forks() {
    let harness = Harness::new().await;
    let reef = did("did:plc:reef");
    let now = now_micros();
    harness.add_edge(
        "org.tangled.feed.star",
        reef.clone(),
        "at://did:plc:a/org.tangled.feed.star/s1",
        now,
    );

    let open_issue = at("at://did:plc:a/sh.tangled.repo.issue/i1");
    let closed_issue = at("at://did:plc:b/sh.tangled.repo.issue/i2");
    for issue in [&open_issue, &closed_issue] {
        harness.add_edge("sh.tangled.repo.issue", reef.clone(), issue.as_ref(), now);
        harness
            .edges
            .refresh_issue_counts(&harness.state.issue_states, issue);
    }
    harness.state.issue_states.upsert(
        at("at://did:plc:b/sh.tangled.repo.issue.state/c1"),
        closed_issue.clone(),
        now,
        IssueStateKind::Closed,
    );
    harness
        .edges
        .refresh_issue_counts(&harness.state.issue_states, &closed_issue);

    let open_pull = at("at://did:plc:a/sh.tangled.repo.pull/p1");
    let merged_pull = at("at://did:plc:b/sh.tangled.repo.pull/p2");
    for pull in [&open_pull, &merged_pull] {
        harness.add_edge("sh.tangled.repo.pull", reef.clone(), pull.as_ref(), now);
        harness
            .edges
            .refresh_pull_counts(&harness.state.pull_statuses, pull);
    }
    harness.state.pull_statuses.upsert(
        at("at://did:plc:b/sh.tangled.repo.pull.status/m1"),
        merged_pull.clone(),
        now,
        PullStatusKind::Merged,
    );
    harness
        .edges
        .refresh_pull_counts(&harness.state.pull_statuses, &merged_pull);

    harness.add_edge(
        "sh.tangled.repo.source",
        reef.clone(),
        "at://did:plc:c/sh.tangled.repo/fork",
        now,
    );
    harness
        .mount_repo(did("did:plc:owner"), rkey("reef"), reef.clone(), "reef")
        .await;

    let response = router(harness.state.clone())
        .oneshot(
            Request::builder()
                .uri("/xrpc/sh.tangled.actor.getTrending")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1 << 20).await.unwrap()).unwrap();
    let repo = &body["repos"][0];
    assert_eq!(repo["did"], reef.as_ref());
    assert_eq!(repo["openIssueCount"], 1, "{repo}");
    assert_eq!(repo["openPullCount"], 1, "{repo}");
    assert_eq!(repo["forkCount"], 1, "{repo}");
}
