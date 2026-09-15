use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{
    Coverage, CoverageWatch, EdgeStore, HydrantCursor, InviteIndex, InviteScope, IssueStateKind,
    Offer, PageToken, PullStatusKind, StateIndex,
};
use bobbin_knot_proxy::{KnotHttpConfig, KnotProxy, KnotProxyConfig, MirrorProxy};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock, UnixMicros};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_types::edges::Edge;
use bobbin_types::ids::SubjectRef;
use bobbin_xrpc::{AppState, router};
use chrono::Utc;
use futures::stream::{self, StreamExt};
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
use url::form_urlencoded::byte_serialize;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";

fn at(s: &str) -> AtUri<DefaultStr> {
    AtUri::new_owned(s).unwrap()
}

fn did(s: &str) -> Did<DefaultStr> {
    Did::new_owned(s).unwrap()
}

fn rkey(s: &str) -> Rkey<DefaultStr> {
    Rkey::new_owned(s).unwrap()
}

fn nsid(s: &'static str) -> Nsid<DefaultStr> {
    Nsid::new_static(s).unwrap()
}

fn subj(s: &str) -> SubjectRef {
    Did::<DefaultStr>::new_owned(s)
        .map(SubjectRef::Did)
        .unwrap_or_else(|_| SubjectRef::Uri(AtUri::new_owned(s).unwrap()))
}

struct Harness {
    server: MockServer,
    edges: Arc<EdgeStore>,
    coverage: Arc<CoverageWatch>,
    invites: Arc<InviteIndex>,
    state: AppState,
}

static EDGE_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_sort_micros() -> u64 {
    EDGE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Harness {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let edges = Arc::new(EdgeStore::new(RuntimeHasher::default()));
        let issue_states = Arc::new(StateIndex::new(RuntimeHasher::default()));
        let pull_statuses = Arc::new(StateIndex::new(RuntimeHasher::default()));
        let coverage = Arc::new(CoverageWatch::new());
        let invites = Arc::new(InviteIndex::new());
        let state = AppState::new(
            Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
            SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap(),
            edges.clone(),
            issue_states.clone(),
            pull_statuses.clone(),
            coverage.clone(),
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
        .with_invites(invites.clone());
        Self {
            server,
            edges,
            coverage,
            invites,
            state,
        }
    }

    fn add_edge(
        &self,
        kind: &Nsid<DefaultStr>,
        subject: &AtUri<DefaultStr>,
        source: &AtUri<DefaultStr>,
    ) {
        self.edges.add(Edge {
            kind: kind.clone(),
            subject: subj(subject.as_ref()),
            source: source.clone(),
            sort_micros: next_sort_micros(),
        });
        match kind.as_ref() {
            "sh.tangled.repo.issue" => self
                .edges
                .refresh_issue_counts(&self.state.issue_states, source),
            "sh.tangled.repo.pull" => self
                .edges
                .refresh_pull_counts(&self.state.pull_statuses, source),
            _ => {}
        }
    }

    fn upsert_issue_state(
        &self,
        source: AtUri<DefaultStr>,
        issue: AtUri<DefaultStr>,
        sort_micros: u64,
        kind: IssueStateKind,
    ) {
        self.state
            .issue_states
            .upsert(source, issue.clone(), sort_micros, kind);
        self.edges
            .refresh_issue_counts(&self.state.issue_states, &issue);
    }

    fn upsert_pull_status(
        &self,
        source: AtUri<DefaultStr>,
        pull: AtUri<DefaultStr>,
        sort_micros: u64,
        kind: PullStatusKind,
    ) {
        self.state
            .pull_statuses
            .upsert(source, pull.clone(), sort_micros, kind);
        self.edges
            .refresh_pull_counts(&self.state.pull_statuses, &pull);
    }

    async fn mount(
        &self,
        did: &Did<DefaultStr>,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
        value: Value,
    ) {
        let uri = format!(
            "at://{}/{}/{}",
            did.as_ref(),
            collection.as_ref(),
            rkey.as_ref()
        );
        let body = json!({ "uri": uri, "cid": CID, "value": value });
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.getRecord"))
            .and(query_param("repo", did.as_ref()))
            .and(query_param("collection", collection.as_ref()))
            .and(query_param("rkey", rkey.as_ref()))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&self.server)
            .await;
    }

    fn promote_ready(&self, events: u64, cursor: u64) {
        self.coverage.update(|_| Coverage::Ready {
            events_processed: events,
            last_cursor: HydrantCursor::new(cursor),
        });
    }

    fn warming(&self, events: u64, cursor: u64) {
        self.coverage.update(|_| Coverage::Warming {
            events_processed: events,
            last_cursor: HydrantCursor::new(cursor),
        });
    }
}

fn list_request(endpoint: &str, subject: &str, extras: &[(&str, &str)]) -> Request<Body> {
    let mut qs = format!("subject={subject}");
    extras.iter().for_each(|(k, v)| {
        qs.push('&');
        qs.push_str(k);
        qs.push('=');
        qs.push_str(&encode(v));
    });
    Request::builder()
        .uri(format!("/xrpc/{endpoint}?{qs}"))
        .body(Body::empty())
        .unwrap()
}

fn encode(s: &str) -> String {
    byte_serialize(s.as_bytes()).collect()
}

async fn json_response(resp: axum::response::Response) -> (StatusCode, Value) {
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    let parsed: Value = serde_json::from_slice(&bytes).expect("JSON body");
    (status, parsed)
}

fn issue_body(repo_did: &Did<DefaultStr>, title: &str) -> Value {
    json!({
        "$type": "sh.tangled.repo.issue",
        "repo": repo_did.as_ref(),
        "title": title,
        "createdAt": "2026-05-01T00:00:00Z"
    })
}

fn pull_body(repo_did: &Did<DefaultStr>, title: &str) -> Value {
    json!({
        "$type": "sh.tangled.repo.pull",
        "title": title,
        "createdAt": "2026-05-01T00:00:00Z",
        "rounds": [],
        "target": {
            "repo": repo_did.as_ref(),
            "branch": "main"
        }
    })
}

fn star_body(subject_did: &Did<DefaultStr>) -> Value {
    json!({
        "$type": "sh.tangled.feed.star",
        "createdAt": "2026-05-01T00:00:00Z",
        "subject": {
            "$type": "sh.tangled.feed.star#repo",
            "did": subject_did.as_ref()
        }
    })
}

fn follow_body(subject_did: &Did<DefaultStr>) -> Value {
    json!({
        "$type": "sh.tangled.graph.follow",
        "createdAt": "2026-05-01T00:00:00Z",
        "subject": subject_did.as_ref()
    })
}

#[tokio::test]
async fn list_issues_with_no_edges_returns_empty_items() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.repo.listIssues",
            "at://did:plc:abalone",
            &[],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"], json!([]));
    assert!(body.get("cursor").is_none());
}

#[tokio::test]
async fn count_issues_with_no_edges_returns_zero() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.repo.countIssues",
            "at://did:plc:abalone",
            &[],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["count"], json!(0));
    assert_eq!(body["distinctAuthors"], json!(0));
}

#[tokio::test]
async fn list_issues_hydrates_via_slingshot_when_edges_present() {
    let h = Harness::new().await;
    let repo = did("did:plc:abalone");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let owners = [
        ("did:plc:nel", "i1", "first"),
        ("did:plc:olaren", "i2", "second"),
    ];
    stream::iter(owners)
        .for_each(|(d, r, title)| {
            let h = &h;
            let subject = subject.clone();
            let repo = repo.clone();
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                h.add_edge(
                    &nsid("sh.tangled.repo.issue"),
                    &subject,
                    &at(&format!(
                        "at://{}/sh.tangled.repo.issue/{}",
                        d_did.as_ref(),
                        rk.as_ref()
                    )),
                );
                h.mount(
                    &d_did,
                    &nsid("sh.tangled.repo.issue"),
                    &rk,
                    issue_body(&repo, title),
                )
                .await;
            }
        })
        .await;

    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(items.len(), 2);
    let titles: Vec<&str> = items
        .iter()
        .map(|v| v["value"]["title"].as_str().unwrap())
        .collect();
    assert!(titles.contains(&"first"));
    assert!(titles.contains(&"second"));
    assert_eq!(items[0]["cid"], CID);
    assert!(items[0]["uri"].as_str().unwrap().starts_with("at://"));
}

#[tokio::test]
async fn count_distinct_authors_dedupes_per_author() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    h.add_edge(
        &nsid("sh.tangled.feed.star"),
        &subject,
        &at("at://did:plc:nel/sh.tangled.feed.star/s1"),
    );
    h.add_edge(
        &nsid("sh.tangled.feed.star"),
        &subject,
        &at("at://did:plc:nel/sh.tangled.feed.star/s2"),
    );
    h.add_edge(
        &nsid("sh.tangled.feed.star"),
        &subject,
        &at("at://did:plc:olaren/sh.tangled.feed.star/s3"),
    );

    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.feed.countStars",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap();
    let (_, body) = json_response(resp).await;
    assert_eq!(body["count"], json!(3));
    assert_eq!(body["distinctAuthors"], json!(2));
}

#[tokio::test]
async fn list_stars_pages_one_newest_record_per_author() {
    let h = Harness::new().await;
    let subject_did = did("did:plc:abalone");
    let subject = at(&format!("at://{}", subject_did.as_ref()));
    let stars = [
        ("did:plc:nel", "s1"),
        ("did:plc:olaren", "s2"),
        ("did:plc:nel", "s3"),
    ];
    for (author, record_key) in stars {
        let author = did(author);
        let record_key = rkey(record_key);
        h.add_edge(
            &nsid("sh.tangled.feed.star"),
            &subject,
            &at(&format!(
                "at://{}/sh.tangled.feed.star/{}",
                author.as_ref(),
                record_key.as_ref(),
            )),
        );
        h.mount(
            &author,
            &nsid("sh.tangled.feed.star"),
            &record_key,
            star_body(&subject_did),
        )
        .await;
    }

    let app = router(h.state.clone());
    let (_, first) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.feed.listStars",
                subject.as_ref(),
                &[("limit", "1")],
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(first["total"], json!(2));
    assert_eq!(first["items"].as_array().unwrap().len(), 1);
    assert!(first["items"][0]["uri"].as_str().unwrap().ends_with("/s3"));

    let cursor = first["cursor"]
        .as_str()
        .expect("one distinct author remains");
    let (_, second) = json_response(
        app.oneshot(list_request(
            "sh.tangled.feed.listStars",
            subject.as_ref(),
            &[("limit", "1"), ("cursor", cursor)],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(second["items"].as_array().unwrap().len(), 1);
    assert!(second["items"][0]["uri"].as_str().unwrap().ends_with("/s2"));
    assert!(second.get("cursor").is_none());
}

#[tokio::test]
async fn list_follows_returns_one_newest_record_per_follower() {
    let h = Harness::new().await;
    let subject_did = did("did:plc:abalone");
    let subject = at(&format!("at://{}", subject_did.as_ref()));
    let follows = [
        ("did:plc:nel", "f1"),
        ("did:plc:olaren", "f2"),
        ("did:plc:nel", "f3"),
    ];
    for (author, record_key) in follows {
        let author = did(author);
        let record_key = rkey(record_key);
        h.add_edge(
            &nsid("sh.tangled.graph.follow"),
            &subject,
            &at(&format!(
                "at://{}/sh.tangled.graph.follow/{}",
                author.as_ref(),
                record_key.as_ref(),
            )),
        );
        h.mount(
            &author,
            &nsid("sh.tangled.graph.follow"),
            &record_key,
            follow_body(&subject_did),
        )
        .await;
    }

    let (_, body) = json_response(
        router(h.state.clone())
            .oneshot(list_request(
                "sh.tangled.graph.listFollows",
                subject.as_ref(),
                &[],
            ))
            .await
            .unwrap(),
    )
    .await;
    let uris = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["uri"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(body["total"], json!(2));
    assert_eq!(uris.len(), 2);
    assert!(uris.iter().any(|uri| uri.ends_with("/f3")));
    assert!(!uris.iter().any(|uri| uri.ends_with("/f1")));
}

#[tokio::test]
async fn count_forks_counts_repos_pointing_at_the_source() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    h.add_edge(
        &nsid("sh.tangled.repo.source"),
        &subject,
        &at("at://did:plc:nel/sh.tangled.repo/f1"),
    );
    h.add_edge(
        &nsid("sh.tangled.repo.source"),
        &subject,
        &at("at://did:plc:olaren/sh.tangled.repo/f2"),
    );
    // the source owner's other repos are not forks of it
    h.add_edge(
        &nsid("sh.tangled.repo"),
        &subject,
        &at("at://did:plc:nel/sh.tangled.repo/r1"),
    );

    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.repo.countForks",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["count"], json!(2));
    assert_eq!(body["distinctAuthors"], json!(2));
}

#[tokio::test]
async fn count_forks_of_an_unforked_repo_is_zero() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.repo.countForks",
            "did:plc:abalone",
            &[],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["count"], json!(0));
}

#[tokio::test]
async fn count_forks_rejects_an_at_uri_subject() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.repo.countForks",
            "at://did:plc:nel/sh.tangled.repo/core",
            &[],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidRequest");
}

#[tokio::test]
async fn list_items_stable_across_coverage_promotion() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let nel = did("did:plc:nel");
    h.add_edge(
        &nsid("sh.tangled.feed.star"),
        &subject,
        &at(&format!("at://{}/sh.tangled.feed.star/s1", nel.as_ref())),
    );
    h.mount(
        &nel,
        &nsid("sh.tangled.feed.star"),
        &rkey("s1"),
        star_body(&did("did:plc:abalone")),
    )
    .await;

    let app = router(h.state.clone());
    h.warming(1, 5);
    let (_, before) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.feed.listStars",
                subject.as_ref(),
                &[],
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(before["items"].as_array().unwrap().len(), 1);

    h.promote_ready(2, 9);
    let (_, after) = json_response(
        app.oneshot(list_request(
            "sh.tangled.feed.listStars",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(
        after["items"].as_array().unwrap().len(),
        before["items"].as_array().unwrap().len(),
    );
    assert_eq!(after["items"], before["items"]);
}

#[tokio::test]
async fn list_paginates_via_cursor() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let repo = did("did:plc:abalone");
    let owners = [
        ("did:plc:nel", "i1"),
        ("did:plc:olaren", "i2"),
        ("did:plc:teq", "i3"),
        ("did:plc:lyna", "i4"),
        ("did:plc:bailey", "i5"),
    ];
    stream::iter(owners)
        .for_each(|(d, r)| {
            let h = &h;
            let subject = subject.clone();
            let repo = repo.clone();
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                h.add_edge(
                    &nsid("sh.tangled.repo.issue"),
                    &subject,
                    &at(&format!(
                        "at://{}/sh.tangled.repo.issue/{}",
                        d_did.as_ref(),
                        rk.as_ref()
                    )),
                );
                h.mount(
                    &d_did,
                    &nsid("sh.tangled.repo.issue"),
                    &rk,
                    issue_body(&repo, &format!("issue-{}", rk.as_ref())),
                )
                .await;
            }
        })
        .await;

    let app = router(h.state.clone());
    let (_, page1) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.repo.listIssues",
                subject.as_ref(),
                &[("limit", "2")],
            ))
            .await
            .unwrap(),
    )
    .await;
    let page1_items = page1["items"].as_array().unwrap().clone();
    assert_eq!(page1_items.len(), 2);
    let cursor = page1["cursor"]
        .as_str()
        .expect("first page must yield a cursor")
        .to_owned();
    assert!(
        PageToken::decode_token(&cursor).is_ok(),
        "cursor must be a TID-shaped token"
    );

    let (_, page2) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[("limit", "10"), ("cursor", &cursor)],
        ))
        .await
        .unwrap(),
    )
    .await;
    let page2_items = page2["items"].as_array().unwrap().clone();
    assert_eq!(page2_items.len(), 3);
    assert!(
        page2.get("cursor").is_none(),
        "tail page must not promise more"
    );

    let union: Vec<&str> = page1_items
        .iter()
        .chain(page2_items.iter())
        .map(|item| item["uri"].as_str().unwrap())
        .collect();
    assert_eq!(union.len(), owners.len(), "union covers every owner");
    let mut sorted = union.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), owners.len(), "no duplicates across pages");
}

#[tokio::test]
async fn list_paginates_via_offset() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let repo = did("did:plc:abalone");
    let owners = [
        ("did:plc:nel", "i1"),
        ("did:plc:olaren", "i2"),
        ("did:plc:teq", "i3"),
        ("did:plc:lyna", "i4"),
        ("did:plc:bailey", "i5"),
    ];
    stream::iter(owners)
        .for_each(|(d, r)| {
            let h = &h;
            let subject = subject.clone();
            let repo = repo.clone();
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                h.add_edge(
                    &nsid("sh.tangled.repo.issue"),
                    &subject,
                    &at(&format!(
                        "at://{}/sh.tangled.repo.issue/{}",
                        d_did.as_ref(),
                        rk.as_ref()
                    )),
                );
                h.mount(
                    &d_did,
                    &nsid("sh.tangled.repo.issue"),
                    &rk,
                    issue_body(&repo, &format!("issue-{}", rk.as_ref())),
                )
                .await;
            }
        })
        .await;

    let app = router(h.state.clone());

    // offset walk covers the same union as a cursor walk
    let mut offset_items: Vec<serde_json::Value> = Vec::new();
    for o in [0u64, 2, 4] {
        let (_, page) = json_response(
            app.clone()
                .oneshot(list_request(
                    "sh.tangled.repo.listIssues",
                    subject.as_ref(),
                    &[("limit", "2"), ("offset", &o.to_string())],
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(page["total"], json!(5), "total rides every offset page");
        offset_items.extend(page["items"].as_array().unwrap().clone());
    }
    let mut uris: Vec<&str> = offset_items
        .iter()
        .map(|item| item["uri"].as_str().unwrap())
        .collect();
    uris.sort();
    uris.dedup();
    assert_eq!(uris.len(), owners.len(), "offset walk covers every issue");

    // an offset page's cursor continues keyset-style from the same position
    let (_, page) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.repo.listIssues",
                subject.as_ref(),
                &[("limit", "2"), ("offset", "2")],
            ))
            .await
            .unwrap(),
    )
    .await;
    let cursor = page["cursor"]
        .as_str()
        .expect("offset page must yield a keyset cursor")
        .to_owned();
    let (_, tail) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.repo.listIssues",
                subject.as_ref(),
                &[("limit", "10"), ("cursor", &cursor)],
            ))
            .await
            .unwrap(),
    )
    .await;
    let tail_uris: Vec<&str> = tail["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["uri"].as_str().unwrap())
        .collect();
    let offset_uris: Vec<&str> = offset_items[4..]
        .iter()
        .map(|item| item["uri"].as_str().unwrap())
        .collect();
    assert_eq!(tail_uris, offset_uris, "cursor continues after offset page");

    // past-the-end offset is empty but keeps the total
    let (_, page) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[("offset", "5")],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(page["items"].as_array().unwrap().len(), 0);
    assert_eq!(page["total"], json!(5));
    assert!(page.get("cursor").is_none());
}

#[tokio::test]
async fn list_filtered_paginates_via_offset_with_total() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let repo = did("did:plc:abalone");
    let owners = [
        ("did:plc:nel", "i1", IssueStateKind::Open),
        ("did:plc:olaren", "i2", IssueStateKind::Closed),
        ("did:plc:teq", "i3", IssueStateKind::Open),
        ("did:plc:lyna", "i4", IssueStateKind::Closed),
        ("did:plc:bailey", "i5", IssueStateKind::Open),
    ];
    stream::iter(owners)
        .for_each(|(d, r, state)| {
            let h = &h;
            let subject = subject.clone();
            let repo = repo.clone();
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                let uri = at(&format!(
                    "at://{}/sh.tangled.repo.issue/{}",
                    d_did.as_ref(),
                    rk.as_ref()
                ));
                h.add_edge(&nsid("sh.tangled.repo.issue"), &subject, &uri);
                h.mount(
                    &d_did,
                    &nsid("sh.tangled.repo.issue"),
                    &rk,
                    issue_body(&repo, &format!("issue-{}", rk.as_ref())),
                )
                .await;
                if state == IssueStateKind::Closed {
                    h.upsert_issue_state(
                        at(&format!(
                            "at://{}/sh.tangled.repo.issue.state/s-{}",
                            repo.as_ref(),
                            rk.as_ref()
                        )),
                        uri,
                        next_sort_micros(),
                        IssueStateKind::Closed,
                    );
                }
            }
        })
        .await;

    let app = router(h.state.clone());

    // the default-open view pages by rank and knows its total
    let (_, page) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.repo.listIssues",
                subject.as_ref(),
                &[("state", "open"), ("limit", "2"), ("offset", "2")],
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        page["total"],
        json!(3),
        "open view counts state-less issues"
    );
    let open_uris: Vec<&str> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["uri"].as_str().unwrap())
        .collect();
    assert_eq!(open_uris.len(), 1, "third open issue is alone on its page");

    let mut closed_uris: Vec<String> = Vec::new();
    for o in [0u64, 1] {
        let (_, page) = json_response(
            app.clone()
                .oneshot(list_request(
                    "sh.tangled.repo.listIssues",
                    subject.as_ref(),
                    &[
                        ("state", "closed"),
                        ("limit", "1"),
                        ("offset", &o.to_string()),
                    ],
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(page["total"], json!(2),);
        closed_uris.extend(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["uri"].as_str().unwrap().to_owned()),
        );
    }
    assert_eq!(
        closed_uris,
        vec![
            "at://did:plc:lyna/sh.tangled.repo.issue/i4".to_owned(),
            "at://did:plc:olaren/sh.tangled.repo.issue/i2".to_owned(),
        ],
    );

    let (_, page) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[
                ("state", "open"),
                ("author", "did:plc:nel"),
                ("limit", "5"),
                ("offset", "0"),
            ],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(page["total"], json!(1));
    assert_eq!(
        page["items"][0]["uri"],
        json!("at://did:plc:nel/sh.tangled.repo.issue/i1"),
    );
}

#[tokio::test]
async fn list_author_only_paginates_via_any_kind_view() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let repo = did("did:plc:abalone");
    let specs = [
        ("did:plc:nel", "i1", IssueStateKind::Open),
        ("did:plc:nel", "i2", IssueStateKind::Closed),
        ("did:plc:wren", "i3", IssueStateKind::Open),
        ("did:plc:nel", "i4", IssueStateKind::Open),
    ];
    stream::iter(specs)
        .for_each(|(d, r, state)| {
            let h = &h;
            let subject = subject.clone();
            let repo = repo.clone();
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                let uri = at(&format!(
                    "at://{}/sh.tangled.repo.issue/{}",
                    d_did.as_ref(),
                    rk.as_ref()
                ));
                h.add_edge(&nsid("sh.tangled.repo.issue"), &subject, &uri);
                h.mount(
                    &d_did,
                    &nsid("sh.tangled.repo.issue"),
                    &rk,
                    issue_body(&repo, &format!("issue-{}", rk.as_ref())),
                )
                .await;
                if state == IssueStateKind::Closed {
                    h.upsert_issue_state(
                        at(&format!(
                            "at://{}/sh.tangled.repo.issue.state/s-{}",
                            repo.as_ref(),
                            rk.as_ref()
                        )),
                        uri,
                        next_sort_micros(),
                        IssueStateKind::Closed,
                    );
                }
            }
        })
        .await;

    let app = router(h.state.clone());

    // author-only: no state param, closed issue still shows, offset is exact
    let mut uris: Vec<String> = Vec::new();
    for o in [0u64, 2] {
        let (_, page) = json_response(
            app.clone()
                .oneshot(list_request(
                    "sh.tangled.repo.listIssues",
                    subject.as_ref(),
                    &[
                        ("author", "did:plc:nel"),
                        ("limit", "2"),
                        ("offset", &o.to_string()),
                    ],
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(page["total"], json!(3), "any-kind author view total");
        uris.extend(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["uri"].as_str().unwrap().to_owned()),
        );
    }
    assert_eq!(
        uris,
        vec![
            "at://did:plc:nel/sh.tangled.repo.issue/i4".to_owned(),
            "at://did:plc:nel/sh.tangled.repo.issue/i2".to_owned(),
            "at://did:plc:nel/sh.tangled.repo.issue/i1".to_owned(),
        ],
        "nel's issues page newest-first across states",
    );
}

#[tokio::test]
async fn list_rejects_cursor_and_offset_together() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[("cursor", "000000000000000000000000"), ("offset", "2")],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidRequest");
}

#[tokio::test]
async fn pagination_unaffected_by_coverage_promotion() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let repo = did("did:plc:abalone");
    let owners = [("did:plc:nel", "i1"), ("did:plc:olaren", "i2")];
    stream::iter(owners)
        .for_each(|(d, r)| {
            let h = &h;
            let subject = subject.clone();
            let repo = repo.clone();
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                h.add_edge(
                    &nsid("sh.tangled.repo.issue"),
                    &subject,
                    &at(&format!(
                        "at://{}/sh.tangled.repo.issue/{}",
                        d_did.as_ref(),
                        rk.as_ref()
                    )),
                );
                h.mount(
                    &d_did,
                    &nsid("sh.tangled.repo.issue"),
                    &rk,
                    issue_body(&repo, &format!("issue-{}", rk.as_ref())),
                )
                .await;
            }
        })
        .await;

    h.warming(1, 5);
    let app = router(h.state.clone());
    let (_, page1) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.repo.listIssues",
                subject.as_ref(),
                &[("limit", "1")],
            ))
            .await
            .unwrap(),
    )
    .await;
    let cursor = page1["cursor"].as_str().unwrap().to_owned();

    h.promote_ready(2, 9);
    let (_, page2) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[("limit", "10"), ("cursor", &cursor)],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(page2["items"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn invalid_cursor_returns_400() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.repo.listIssues",
            "at://did:plc:abalone",
            &[("cursor", "not-a-number")],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidRequest");
}

#[tokio::test]
async fn list_follows_subject_is_followee_did() {
    let h = Harness::new().await;
    let followee = did("did:plc:bailey");
    let subject = at(&format!("at://{}", followee.as_ref()));
    h.add_edge(
        &nsid("sh.tangled.graph.follow"),
        &subject,
        &at("at://did:plc:nel/sh.tangled.graph.follow/f1"),
    );
    h.mount(
        &did("did:plc:nel"),
        &nsid("sh.tangled.graph.follow"),
        &rkey("f1"),
        follow_body(&followee),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.graph.listFollows",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["value"]["subject"], followee.as_ref());
}

#[tokio::test]
async fn get_follow_returns_uri_when_present_and_404_otherwise() {
    let h = Harness::new().await;
    let followee = did("did:plc:bailey");
    let subject = at(&format!("at://{}", followee.as_ref()));
    h.add_edge(
        &nsid("sh.tangled.graph.follow"),
        &subject,
        &at("at://did:plc:nel/sh.tangled.graph.follow/f1"),
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.graph.getFollow",
                followee.as_ref(),
                &[("actor", "did:plc:nel")],
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["uri"], "at://did:plc:nel/sh.tangled.graph.follow/f1");

    // different actor never followed them, so this is 404 not a zero-ish success
    let (status, _) = json_response(
        app.oneshot(list_request(
            "sh.tangled.graph.getFollow",
            followee.as_ref(),
            &[("actor", "did:plc:someoneelse")],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn get_star_returns_uri_when_present_and_404_otherwise() {
    let h = Harness::new().await;
    let repo_did = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo_did.as_ref()));
    h.add_edge(
        &nsid("sh.tangled.feed.star"),
        &subject,
        &at("at://did:plc:nel/sh.tangled.feed.star/s1"),
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.feed.getStar",
                repo_did.as_ref(),
                &[("actor", "did:plc:nel")],
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["uri"], "at://did:plc:nel/sh.tangled.feed.star/s1");

    let (status, _) = json_response(
        app.oneshot(list_request(
            "sh.tangled.feed.getStar",
            repo_did.as_ref(),
            &[("actor", "did:plc:someoneelse")],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn upstream_failure_during_hydration_drops_only_that_item() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:squid");
    let kind = nsid("sh.tangled.repo.issue");
    let repo = did("did:plc:squid");
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:nel/sh.tangled.repo.issue/ok"),
    );
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:teq/sh.tangled.repo.issue/flaky"),
    );
    h.mount(
        &did("did:plc:nel"),
        &kind,
        &rkey("ok"),
        issue_body(&repo, "kelp survey"),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.getRecord"))
        .and(query_param("repo", "did:plc:teq"))
        .and(query_param("collection", "sh.tangled.repo.issue"))
        .and(query_param("rkey", "flaky"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&h.server)
        .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1, "flaky item dropped, healthy sibling kept");
    assert_eq!(
        items[0]["uri"].as_str().unwrap(),
        "at://did:plc:nel/sh.tangled.repo.issue/ok",
    );
}

#[tokio::test]
async fn transient_failure_keeps_edge_so_count_stays_whole() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:squid");
    let kind = nsid("sh.tangled.repo.issue");
    let repo = did("did:plc:squid");
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:nel/sh.tangled.repo.issue/ok"),
    );
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:teq/sh.tangled.repo.issue/flaky"),
    );
    h.mount(
        &did("did:plc:nel"),
        &kind,
        &rkey("ok"),
        issue_body(&repo, "kelp survey"),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.getRecord"))
        .and(query_param("repo", "did:plc:teq"))
        .and(query_param("collection", "sh.tangled.repo.issue"))
        .and(query_param("rkey", "flaky"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&h.server)
        .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.repo.listIssues",
                subject.as_ref(),
                &[],
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"].as_array().unwrap().len(), 1);

    let (cstatus, cbody) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.countIssues",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(cstatus, StatusCode::OK);
    assert_eq!(
        cbody["count"],
        json!(2),
        "a transient 503 must not evict the edge, count stays whole",
    );
}

#[tokio::test]
async fn gone_item_is_evicted_so_count_converges_to_list() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:squid");
    let kind = nsid("sh.tangled.repo.issue");
    let repo = did("did:plc:squid");
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:nel/sh.tangled.repo.issue/ok"),
    );
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:teq/sh.tangled.repo.issue/gone"),
    );
    h.mount(
        &did("did:plc:nel"),
        &kind,
        &rkey("ok"),
        issue_body(&repo, "kelp survey"),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.getRecord"))
        .and(query_param("repo", "did:plc:teq"))
        .and(query_param("collection", "sh.tangled.repo.issue"))
        .and(query_param("rkey", "gone"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&h.server)
        .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.repo.listIssues",
                subject.as_ref(),
                &[],
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["items"].as_array().unwrap().len(),
        1,
        "gone item dropped from the page"
    );

    let (cstatus, cbody) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.countIssues",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(cstatus, StatusCode::OK);
    assert_eq!(
        cbody["count"],
        json!(1),
        "a definitive 404 must evict the dead edge so count matches the list",
    );
}

#[tokio::test]
async fn handle_authority_subject_is_400() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let cases = [
        "sh.tangled.feed.listStars",
        "sh.tangled.feed.countStars",
        "sh.tangled.graph.listFollows",
        "sh.tangled.graph.countFollows",
        "sh.tangled.repo.listIssues",
        "sh.tangled.repo.countIssues",
        "sh.tangled.repo.listPulls",
        "sh.tangled.repo.countPulls",
        "sh.tangled.feed.listComments",
        "sh.tangled.feed.countComments",
    ];
    stream::iter(cases)
        .for_each(|endpoint| {
            let app = app.clone();
            async move {
                let resp = app
                    .oneshot(list_request(endpoint, "at://oyster.cafe", &[]))
                    .await
                    .unwrap();
                let (status, body) = json_response(resp).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "{endpoint}");
                assert_eq!(body["error"], "InvalidRequest", "{endpoint}");
                assert!(
                    body["message"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("did, not a handle"),
                    "{endpoint}: {}",
                    body["message"]
                );
            }
        })
        .await;
}

#[tokio::test]
async fn empty_subject_is_400() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request("sh.tangled.repo.listIssues", "", &[]))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidRequest");
}

#[tokio::test]
async fn limit_below_min_or_above_max_is_400() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let cases = [("0", "below"), ("1001", "above")];
    stream::iter(cases)
        .for_each(|(limit, label)| {
            let app = app.clone();
            async move {
                let resp = app
                    .oneshot(list_request(
                        "sh.tangled.repo.listIssues",
                        "at://did:plc:abalone",
                        &[("limit", limit)],
                    ))
                    .await
                    .unwrap();
                let (status, body) = json_response(resp).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "limit {label}");
                assert_eq!(body["error"], "InvalidRequest", "limit {label}");
            }
        })
        .await;
}

#[tokio::test]
async fn count_after_remove_source_returns_zero() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let source = at("at://did:plc:nel/sh.tangled.feed.star/s1");
    h.add_edge(&nsid("sh.tangled.feed.star"), &subject, &source);
    h.edges.remove_source(&source);

    let app = router(h.state.clone());
    let (_, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.feed.countStars",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(body["count"], json!(0));
    assert_eq!(body["distinctAuthors"], json!(0));
}

#[tokio::test]
async fn list_feed_comments_hydrates_end_to_end() {
    let h = Harness::new().await;
    let issue_uri = at("at://did:plc:abalone/sh.tangled.repo.issue/i1");
    let nel = did("did:plc:nel");
    let rk = rkey("c1");
    h.add_edge(
        &nsid("sh.tangled.feed.comment"),
        &issue_uri,
        &at(&format!(
            "at://{}/sh.tangled.feed.comment/{}",
            nel.as_ref(),
            rk.as_ref()
        )),
    );
    h.mount(
        &nel,
        &nsid("sh.tangled.feed.comment"),
        &rk,
        json!({
            "$type": "sh.tangled.feed.comment",
            "subject": { "uri": issue_uri.as_ref(), "cid": "bafkqaaa" },
            "body": { "$type": "sh.tangled.markup.markdown", "text": "thoughts" },
            "createdAt": "2026-05-01T00:00:00Z"
        }),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.feed.listComments",
            issue_uri.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["body"]["text"], json!("thoughts"));
    assert_eq!(items[0]["subject"]["uri"], json!(issue_uri.as_ref()));
    assert_eq!(items[0]["createdAt"], json!("2026-05-01T00:00:00Z"));
    assert!(items[0]["cid"].is_string());
}

#[tokio::test]
async fn list_item_cid_is_present() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let nel = did("did:plc:nel");
    h.add_edge(
        &nsid("sh.tangled.feed.star"),
        &subject,
        &at(&format!("at://{}/sh.tangled.feed.star/s1", nel.as_ref())),
    );
    h.mount(
        &nel,
        &nsid("sh.tangled.feed.star"),
        &rkey("s1"),
        star_body(&did("did:plc:abalone")),
    )
    .await;

    let app = router(h.state.clone());
    let (_, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.feed.listStars",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    let item = &body["items"][0];
    assert!(
        item.as_object().unwrap().contains_key("cid"),
        "list items must mirror getRecord output shape and include cid"
    );
    assert_eq!(item["cid"], json!(CID));
}

#[tokio::test]
async fn count_feed_comments_subjects_on_issue_uri() {
    let h = Harness::new().await;
    let issue_uri = at("at://did:plc:abalone/sh.tangled.repo.issue/i1");
    h.add_edge(
        &nsid("sh.tangled.feed.comment"),
        &issue_uri,
        &at("at://did:plc:nel/sh.tangled.feed.comment/c1"),
    );
    h.add_edge(
        &nsid("sh.tangled.feed.comment"),
        &issue_uri,
        &at("at://did:plc:olaren/sh.tangled.feed.comment/c2"),
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.feed.countComments",
            issue_uri.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["count"], json!(2));
    assert_eq!(body["distinctAuthors"], json!(2));
}

#[tokio::test]
async fn list_item_404_dropped_not_404_for_subject() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:squid");
    let kind = nsid("sh.tangled.repo.issue");
    let repo = did("did:plc:squid");
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:nel/sh.tangled.repo.issue/live"),
    );
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:teq/sh.tangled.repo.issue/missing"),
    );
    h.mount(
        &did("did:plc:nel"),
        &kind,
        &rkey("live"),
        issue_body(&repo, "kelp survives"),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.getRecord"))
        .and(query_param("repo", "did:plc:teq"))
        .and(query_param("collection", "sh.tangled.repo.issue"))
        .and(query_param("rkey", "missing"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "error": "RecordNotFound",
            "message": "could not find record"
        })))
        .mount(&h.server)
        .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a stale-index 404 drops that item, it must not 404 or 502 the subject's list",
    );
    let items = body["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1, "stale 404 item dropped, live sibling kept");
    assert_eq!(
        items[0]["uri"].as_str().unwrap(),
        "at://did:plc:nel/sh.tangled.repo.issue/live",
    );
}

#[tokio::test]
async fn list_item_with_wrong_type_tag_dropped() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:squid");
    let kind = nsid("sh.tangled.feed.star");
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:nel/sh.tangled.feed.star/good"),
    );
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:teq/sh.tangled.feed.star/wrong"),
    );
    h.mount(
        &did("did:plc:nel"),
        &kind,
        &rkey("good"),
        star_body(&did("did:plc:squid")),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.getRecord"))
        .and(query_param("repo", "did:plc:teq"))
        .and(query_param("collection", "sh.tangled.feed.star"))
        .and(query_param("rkey", "wrong"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "uri": "at://did:plc:teq/sh.tangled.feed.star/wrong",
            "cid": CID,
            "value": {
                "$type": "sh.tangled.feed.reaction",
                "createdAt": "2026-05-01T00:00:00Z",
                "subject": "at://did:plc:squid"
            }
        })))
        .mount(&h.server)
        .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.feed.listStars",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1, "wrong-type item dropped, valid star kept");
    assert_eq!(
        items[0]["uri"].as_str().unwrap(),
        "at://did:plc:nel/sh.tangled.feed.star/good",
    );
}

#[tokio::test]
async fn list_item_with_mismatched_collection_dropped() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:squid");
    let kind = nsid("sh.tangled.repo.issue");
    let repo = did("did:plc:squid");
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:nel/sh.tangled.repo.issue/live"),
    );
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:teq/sh.tangled.feed.star/whelk"),
    );
    h.mount(
        &did("did:plc:nel"),
        &kind,
        &rkey("live"),
        issue_body(&repo, "kelp survives"),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a mismatched-collection index edge must not 400 the subject's list",
    );
    let items = body["items"].as_array().expect("items array");
    assert_eq!(
        items.len(),
        1,
        "mismatched-collection edge dropped, live sibling kept"
    );
    assert_eq!(
        items[0]["uri"].as_str().unwrap(),
        "at://did:plc:nel/sh.tangled.repo.issue/live",
    );
}

#[tokio::test]
async fn bare_did_endpoints_reject_at_uri_subject() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let cases = [
        "sh.tangled.graph.listFollows",
        "sh.tangled.graph.countFollows",
    ];
    stream::iter(cases)
        .for_each(|endpoint| {
            let app = app.clone();
            async move {
                let resp = app
                    .oneshot(list_request(
                        endpoint,
                        "at://did:plc:abalone/sh.tangled.repo/r1",
                        &[],
                    ))
                    .await
                    .unwrap();
                let (status, body) = json_response(resp).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "{endpoint}");
                assert_eq!(body["error"], "InvalidRequest", "{endpoint}");
                assert!(
                    body["message"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("bare did"),
                    "{endpoint}: {}",
                    body["message"],
                );
            }
        })
        .await;
}

#[tokio::test]
async fn repo_pointing_endpoints_reject_at_uri_subject() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let cases = [
        "sh.tangled.repo.listIssues",
        "sh.tangled.repo.countIssues",
        "sh.tangled.repo.listPulls",
        "sh.tangled.repo.countPulls",
        "sh.tangled.repo.listArtifacts",
        "sh.tangled.repo.countArtifacts",
    ];
    stream::iter(cases)
        .for_each(|endpoint| {
            let app = app.clone();
            async move {
                let resp = app
                    .oneshot(list_request(
                        endpoint,
                        "at://did:plc:abalone/sh.tangled.repo/r1",
                        &[],
                    ))
                    .await
                    .unwrap();
                let (status, body) = json_response(resp).await;
                assert_eq!(
                    status,
                    StatusCode::BAD_REQUEST,
                    "{endpoint} must reject rkey-form subjects since rkeys are unstable; clients must send the repoDID",
                );
                assert!(
                    body["message"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("bare did"),
                    "{endpoint}: {}",
                    body["message"],
                );
            }
        })
        .await;
}

#[tokio::test]
async fn repo_pointing_endpoints_accept_bare_did() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let cases = [
        "sh.tangled.repo.listIssues",
        "sh.tangled.repo.countIssues",
        "sh.tangled.repo.listPulls",
        "sh.tangled.repo.countPulls",
        "sh.tangled.repo.listArtifacts",
        "sh.tangled.repo.countArtifacts",
    ];
    stream::iter(cases)
        .for_each(|endpoint| {
            let app = app.clone();
            async move {
                let resp = app
                    .oneshot(list_request(endpoint, "did:plc:abalone", &[]))
                    .await
                    .unwrap();
                let (status, _body) = json_response(resp).await;
                assert_eq!(status, StatusCode::OK, "{endpoint} must accept bare did");
            }
        })
        .await;
}

#[tokio::test]
async fn feed_comment_endpoints_reject_bare_did_or_wrong_collection() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let endpoints = [
        "sh.tangled.feed.listComments",
        "sh.tangled.feed.countComments",
    ];
    let inputs = [
        "at://did:plc:abalone",
        "at://did:plc:abalone/sh.tangled.repo/r1",
    ];
    let cases = endpoints
        .iter()
        .copied()
        .flat_map(|endpoint| inputs.iter().copied().map(move |input| (endpoint, input)));
    stream::iter(cases)
        .for_each(|(endpoint, input)| {
            let app = app.clone();
            async move {
                let resp = app
                    .oneshot(list_request(endpoint, input, &[]))
                    .await
                    .unwrap();
                let (status, body) = json_response(resp).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "{endpoint} input={input}");
                let msg = body["message"].as_str().unwrap_or_default();
                let names_collections = msg.contains("sh.tangled.repo.issue")
                    && msg.contains("sh.tangled.repo.pull")
                    && msg.contains("sh.tangled.string");
                assert!(
                    names_collections || msg.contains("at://<did>/<nsid>/<rkey>"),
                    "{endpoint} input={input}: {msg}",
                );
            }
        })
        .await;
}

#[tokio::test]
async fn star_endpoints_reject_unrelated_collection() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let endpoints = ["sh.tangled.feed.listStars", "sh.tangled.feed.countStars"];
    stream::iter(endpoints)
        .for_each(|endpoint| {
            let app = app.clone();
            async move {
                let resp = app
                    .oneshot(list_request(
                        endpoint,
                        "at://did:plc:abalone/sh.tangled.knot/k1",
                        &[],
                    ))
                    .await
                    .unwrap();
                let (status, body) = json_response(resp).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "{endpoint}");
                let msg = body["message"].as_str().unwrap_or_default();
                assert!(msg.contains("sh.tangled.string"), "{endpoint}: {msg}",);
            }
        })
        .await;
}

#[tokio::test]
async fn star_endpoints_reject_repo_uri_subject() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.feed.countStars",
            "at://did:plc:abalone/sh.tangled.repo/r1",
            &[],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "rkey-form repo URI must be rejected; clients must send the repoDID directly",
    );
    let msg = body["message"].as_str().unwrap_or_default();
    assert!(msg.contains("sh.tangled.string"), "{msg}");
}

#[tokio::test]
async fn star_endpoints_accept_string_subject_form() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.feed.countStars",
            "at://did:plc:abalone/sh.tangled.string/k1",
            &[],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["count"], json!(0));
}

#[tokio::test]
async fn list_after_remove_source_returns_empty_items() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let source = at("at://did:plc:nel/sh.tangled.feed.star/s1");
    h.add_edge(&nsid("sh.tangled.feed.star"), &subject, &source);
    h.edges.remove_source(&source);

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.feed.listStars",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"], json!([]));
    assert!(body.get("cursor").is_none());
}

#[tokio::test]
async fn list_pulls_hydrates_via_slingshot_when_edges_present() {
    let h = Harness::new().await;
    let target_did = did("did:plc:abalone");
    let subject = at(&format!("at://{}", target_did.as_ref()));
    let source_did = did("did:plc:nel");
    let rk = rkey("p1");
    h.add_edge(
        &nsid("sh.tangled.repo.pull"),
        &subject,
        &at(&format!(
            "at://{}/sh.tangled.repo.pull/{}",
            source_did.as_ref(),
            rk.as_ref()
        )),
    );
    h.mount(
        &source_did,
        &nsid("sh.tangled.repo.pull"),
        &rk,
        json!({
            "$type": "sh.tangled.repo.pull",
            "title": "ship it",
            "createdAt": "2026-05-01T00:00:00Z",
            "rounds": [],
            "target": {"repo": target_did.as_ref(), "branch": "main"},
        }),
    )
    .await;
    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listPulls",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["value"]["title"], json!("ship it"));
    assert_eq!(
        items[0]["value"]["target"]["repo"],
        json!(target_did.as_ref())
    );
}

#[tokio::test]
async fn count_pulls_returns_distinct_authors() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    h.add_edge(
        &nsid("sh.tangled.repo.pull"),
        &subject,
        &at("at://did:plc:nel/sh.tangled.repo.pull/p1"),
    );
    h.add_edge(
        &nsid("sh.tangled.repo.pull"),
        &subject,
        &at("at://did:plc:olaren/sh.tangled.repo.pull/p2"),
    );
    h.add_edge(
        &nsid("sh.tangled.repo.pull"),
        &subject,
        &at("at://did:plc:nel/sh.tangled.repo.pull/p3"),
    );
    let app = router(h.state.clone());
    let (_, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.countPulls",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(body["count"], json!(3));
    assert_eq!(body["distinctAuthors"], json!(2));
}

#[tokio::test]
async fn extractor_to_xrpc_round_trip_for_star() {
    let h = Harness::new().await;
    let subject_did = did("did:plc:abalone");
    let source_did = did("did:plc:nel");
    let rk = rkey("s1");
    let source = at(&format!(
        "at://{}/sh.tangled.feed.star/{}",
        source_did.as_ref(),
        rk.as_ref()
    ));
    let body = star_body(&subject_did);
    let parsed =
        bobbin_types::edges::Record::from_json_value(&nsid("sh.tangled.feed.star"), body.clone())
            .expect("parse star record");
    parsed
        .extract_edges(&source)
        .expect("extract")
        .into_iter()
        .for_each(|e| h.edges.add(e));
    h.mount(&source_did, &nsid("sh.tangled.feed.star"), &rk, body)
        .await;

    let app = router(h.state.clone());
    let (status, json) = json_response(
        app.oneshot(list_request(
            "sh.tangled.feed.listStars",
            &format!("at://{}", subject_did.as_ref()),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "extractor key must match handler subject, body was {json}",
    );
    let items = json["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "expected exactly one star edge");
    assert_eq!(
        items[0]["value"]["subject"]["did"],
        json!(subject_did.as_ref())
    );
}

#[tokio::test]
async fn profile_activity_returns_one_hydrated_aggregate() {
    let mut h = Harness::new().await;
    let actor = did("did:plc:lyna");
    let created_repo_did = did("did:plc:freshrepo");
    let target_repo_did = did("did:plc:limpet");
    let target_rkey = rkey("target");
    let created_repo_uri = at(&format!("at://{}/sh.tangled.repo/fresh", actor.as_ref(),));
    let issue_uri = at(&format!("at://{}/sh.tangled.repo.issue/i1", actor.as_ref(),));
    let pull_uri = at(&format!("at://{}/sh.tangled.repo.pull/p1", actor.as_ref(),));
    let event_micros = Utc::now().timestamp_micros() as u64;
    Mock::given(method("GET"))
        .and(path("/xrpc/sh.tangled.git.temp2.getCommitStats"))
        .and(query_param("actor", actor.as_ref()))
        .and(query_param("months", "24"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "months": [{
                "start": Utc::now().format("%Y-%m-01T00:00:00Z").to_string(),
                "commits": 3,
            }]
        })))
        .expect(1)
        .mount(&h.server)
        .await;
    h.state = h.state.clone().with_mirror_v2(Some(Arc::new(
        MirrorProxy::new(
            &Url::parse(&h.server.uri()).unwrap(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
        )
        .unwrap(),
    )));

    for (kind, source) in [
        ("sh.tangled.repo", &created_repo_uri),
        ("sh.tangled.repo.issue.by", &issue_uri),
        ("sh.tangled.repo.pull.by", &pull_uri),
    ] {
        h.edges.add(Edge {
            kind: nsid(kind),
            subject: SubjectRef::Did(actor.clone()),
            source: source.clone(),
            sort_micros: event_micros,
        });
    }

    h.mount(
        &actor,
        &nsid("sh.tangled.repo"),
        &rkey("fresh"),
        json!({
            "$type": "sh.tangled.repo",
            "name": "fresh",
            "knot": "oyster.cafe",
            "repoDid": created_repo_did.as_ref(),
            "createdAt": Utc::now().to_rfc3339(),
        }),
    )
    .await;
    h.mount(
        &actor,
        &nsid("sh.tangled.repo"),
        &target_rkey,
        json!({
            "$type": "sh.tangled.repo",
            "name": "core",
            "knot": "oyster.cafe",
            "repoDid": target_repo_did.as_ref(),
            "createdAt": "2025-01-01T00:00:00Z",
        }),
    )
    .await;
    h.state
        .resolver
        .observe(
            actor.clone(),
            target_rkey,
            Some(target_repo_did.clone()),
            Some(DefaultStr::from("core")),
            &Datetime::raw_str("2026-05-01T00:00:00Z"),
        )
        .await;
    h.mount(
        &actor,
        &nsid("sh.tangled.repo.issue"),
        &rkey("i1"),
        issue_body(&target_repo_did, "fix the thing"),
    )
    .await;
    h.mount(
        &actor,
        &nsid("sh.tangled.repo.pull"),
        &rkey("p1"),
        pull_body(&target_repo_did, "ship the thing"),
    )
    .await;
    h.upsert_issue_state(
        at(&format!(
            "at://{}/sh.tangled.repo.issue.state/s1",
            actor.as_ref(),
        )),
        issue_uri,
        event_micros + 1,
        IssueStateKind::Closed,
    );
    h.upsert_pull_status(
        at(&format!(
            "at://{}/sh.tangled.repo.pull.status/s1",
            actor.as_ref(),
        )),
        pull_uri,
        event_micros + 1,
        PullStatusKind::Merged,
    );

    let (status, body) = json_response(
        router(h.state.clone())
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/xrpc/sh.tangled.actor.getProfileActivity?actor={}",
                        actor.as_ref(),
                    ))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "body was {body}");
    assert_eq!(body["truncated"], false);
    let months = body["months"].as_array().expect("months array");
    assert_eq!(months.len(), 1);
    assert_eq!(months[0]["commits"], 3);
    assert_eq!(months[0]["repos"][0]["kind"], "created");
    assert_eq!(months[0]["repos"][0]["repo"]["name"], "fresh");
    assert_eq!(months[0]["issues"][0]["state"], "closed");
    assert_eq!(months[0]["issues"][0]["repo"]["name"], "core");
    assert_eq!(months[0]["pulls"][0]["state"], "merged");
    assert_eq!(months[0]["pulls"][0]["repo"]["name"], "core");
}

#[tokio::test]
async fn profile_activity_validates_the_month_window() {
    let h = Harness::new().await;
    let (status, body) = json_response(
        router(h.state.clone())
            .oneshot(
                Request::builder()
                    .uri("/xrpc/sh.tangled.actor.getProfileActivity?actor=did:plc:lyna&months=13")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidRequest");
}

#[tokio::test]
async fn list_issues_includes_state_comment_count_and_state_updated_at() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let issue_uri = at("at://did:plc:nel/sh.tangled.repo.issue/i1");
    h.add_edge(&nsid("sh.tangled.repo.issue"), &subject, &issue_uri);
    h.mount(
        &did("did:plc:nel"),
        &nsid("sh.tangled.repo.issue"),
        &rkey("i1"),
        issue_body(&repo, "hi"),
    )
    .await;
    h.add_edge(
        &nsid("sh.tangled.feed.comment"),
        &issue_uri,
        &at("at://did:plc:olaren/sh.tangled.feed.comment/c1"),
    );
    h.add_edge(
        &nsid("sh.tangled.feed.comment"),
        &issue_uri,
        &at("at://did:plc:teq/sh.tangled.feed.comment/c2"),
    );

    h.upsert_issue_state(
        at("at://did:plc:nel/sh.tangled.repo.issue.state/s1"),
        issue_uri.clone(),
        1_777_593_600_000_000,
        IssueStateKind::Open,
    );
    h.upsert_issue_state(
        at("at://did:plc:nel/sh.tangled.repo.issue.state/s2"),
        issue_uri.clone(),
        1_777_593_700_000_000,
        IssueStateKind::Closed,
    );

    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    let item = &body["items"][0];
    assert_eq!(item["state"], json!("closed"));
    assert_eq!(item["commentCount"], json!(2));
    let updated = item["stateUpdatedAt"]
        .as_str()
        .expect("stateUpdatedAt must serialize as RFC3339 string");
    assert!(
        updated.starts_with("2026-"),
        "expected 2026 timestamp, got {updated}"
    );
}

#[tokio::test]
async fn list_issues_defaults_to_open_when_no_state_record() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let issue_uri = at("at://did:plc:nel/sh.tangled.repo.issue/i1");
    h.add_edge(&nsid("sh.tangled.repo.issue"), &subject, &issue_uri);
    h.mount(
        &did("did:plc:nel"),
        &nsid("sh.tangled.repo.issue"),
        &rkey("i1"),
        issue_body(&repo, "no state yet"),
    )
    .await;

    let app = router(h.state.clone());
    let (_status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    let item = &body["items"][0];
    assert_eq!(
        item["state"],
        json!("open"),
        "absent state record defaults to open"
    );
    assert!(
        item.get("stateUpdatedAt").is_none(),
        "stateUpdatedAt must be absent without a state record",
    );
    assert_eq!(item["commentCount"], json!(0));
}

#[tokio::test]
async fn list_issues_author_filter_restricts_to_matching_did() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let owners = [
        ("did:plc:nel", "n1"),
        ("did:plc:nel", "n2"),
        ("did:plc:olaren", "o1"),
        ("did:plc:olaren", "o2"),
    ];
    stream::iter(owners)
        .for_each(|(d, r)| {
            let h = &h;
            let subject = subject.clone();
            let repo = repo.clone();
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                h.add_edge(
                    &nsid("sh.tangled.repo.issue"),
                    &subject,
                    &at(&format!(
                        "at://{}/sh.tangled.repo.issue/{}",
                        d_did.as_ref(),
                        rk.as_ref()
                    )),
                );
                h.mount(
                    &d_did,
                    &nsid("sh.tangled.repo.issue"),
                    &rk,
                    issue_body(&repo, &format!("issue-{}", rk.as_ref())),
                )
                .await;
            }
        })
        .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[("author", "did:plc:nel")],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(items.len(), 2, "two issues authored by nel");
    let all_nel = items
        .iter()
        .all(|i| i["uri"].as_str().unwrap().starts_with("at://did:plc:nel/"));
    assert!(all_nel, "every returned uri must be authored by nel");
}

#[tokio::test]
async fn list_issues_invalid_author_returns_400() {
    let h = Harness::new().await;
    let subject = "at://did:plc:limpet".to_owned();
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "sh.tangled.repo.listIssues",
            &subject,
            &[("author", "not-a-did")],
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn list_pulls_includes_merged_state_and_comment_count() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let pull_uri = at("at://did:plc:nel/sh.tangled.repo.pull/p1");
    h.add_edge(&nsid("sh.tangled.repo.pull"), &subject, &pull_uri);
    h.mount(
        &did("did:plc:nel"),
        &nsid("sh.tangled.repo.pull"),
        &rkey("p1"),
        pull_body(&repo, "fix bug"),
    )
    .await;
    h.add_edge(
        &nsid("sh.tangled.feed.comment"),
        &pull_uri,
        &at("at://did:plc:teq/sh.tangled.feed.comment/c1"),
    );
    h.upsert_pull_status(
        at("at://did:plc:nel/sh.tangled.repo.pull.status/s1"),
        pull_uri.clone(),
        1_777_593_600_000_000,
        PullStatusKind::Open,
    );
    h.upsert_pull_status(
        at("at://did:plc:nel/sh.tangled.repo.pull.status/s2"),
        pull_uri.clone(),
        1_777_593_800_000_000,
        PullStatusKind::Merged,
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listPulls",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let item = &body["items"][0];
    assert_eq!(item["state"], json!("merged"));
    assert_eq!(item["commentCount"], json!(1));
}

#[tokio::test]
async fn list_issues_state_filter_open_includes_records_without_state() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let issue_uri = at("at://did:plc:nel/sh.tangled.repo.issue/i1");
    h.add_edge(&nsid("sh.tangled.repo.issue"), &subject, &issue_uri);
    h.mount(
        &did("did:plc:nel"),
        &nsid("sh.tangled.repo.issue"),
        &rkey("i1"),
        issue_body(&repo, "fresh"),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[("state", "open")],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(
        items.len(),
        1,
        "absent state record still matches state=open"
    );
}

#[tokio::test]
async fn count_issues_splits_open_from_total() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    for rk in ["i1", "i2", "i3"] {
        h.add_edge(
            &nsid("sh.tangled.repo.issue"),
            &subject,
            &at(&format!("at://did:plc:nel/sh.tangled.repo.issue/{rk}")),
        );
    }
    // the repo owner closing it counts. with no record at all it is open
    h.upsert_issue_state(
        at("at://did:plc:limpet/sh.tangled.repo.issue.state/s1"),
        at("at://did:plc:nel/sh.tangled.repo.issue/i1"),
        1_777_593_600_000_000,
        IssueStateKind::Closed,
    );

    let app = router(h.state.clone());
    let counts = |args: &'static [(&'static str, &'static str)]| {
        let app = app.clone();
        let subject = subject.clone();
        async move {
            let (status, body) = json_response(
                app.oneshot(list_request(
                    "sh.tangled.repo.countIssues",
                    subject.as_ref(),
                    args,
                ))
                .await
                .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            body["count"].as_u64().expect("count")
        }
    };

    assert_eq!(counts(&[]).await, 3, "no filter is every issue");
    assert_eq!(counts(&[("state", "open")]).await, 2);
    assert_eq!(counts(&[("state", "closed")]).await, 1);
}

#[tokio::test]
async fn count_issues_open_ignores_third_party_state_source() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let issue_uri = at("at://did:plc:nel/sh.tangled.repo.issue/i1");
    h.add_edge(&nsid("sh.tangled.repo.issue"), &subject, &issue_uri);
    h.upsert_issue_state(
        at("at://did:plc:nautilus/sh.tangled.repo.issue.state/spoof"),
        issue_uri,
        1_777_593_800_000_000,
        IssueStateKind::Closed,
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.countIssues",
            subject.as_ref(),
            &[("state", "open")],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["count"],
        json!(1),
        "a stranger closing an issue must not take it out of the open count",
    );
}

#[tokio::test]
async fn filtered_count_follows_state_changes_and_repo_rekeying() {
    let h = Harness::new().await;
    let old_repo = did("did:plc:limpet");
    let new_repo = did("did:plc:scallop");
    let old_subject = at(&format!("at://{}", old_repo.as_ref()));
    let new_subject = at(&format!("at://{}", new_repo.as_ref()));
    let issue = at("at://did:plc:nel/sh.tangled.repo.issue/i1");
    let kind = nsid("sh.tangled.repo.issue");
    h.edges.upsert_source(
        &issue,
        vec![Edge {
            kind: kind.clone(),
            subject: SubjectRef::Did(old_repo),
            source: issue.clone(),
            sort_micros: next_sort_micros(),
        }],
    );
    h.edges.refresh_issue_counts(&h.state.issue_states, &issue);

    let app = router(h.state.clone());
    let count_open = |subject: AtUri<DefaultStr>| {
        let app = app.clone();
        async move {
            let (status, body) = json_response(
                app.oneshot(list_request(
                    "sh.tangled.repo.countIssues",
                    subject.as_ref(),
                    &[("state", "open")],
                ))
                .await
                .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            body["count"].as_u64().expect("count")
        }
    };

    assert_eq!(count_open(old_subject.clone()).await, 1);
    assert_eq!(count_open(old_subject.clone()).await, 1, "repeated read");
    assert_eq!(
        count_open(new_subject.clone()).await,
        0,
        "the issue does not belong to the destination yet",
    );

    h.upsert_issue_state(
        at("at://did:plc:limpet/sh.tangled.repo.issue.state/s1"),
        issue.clone(),
        1_777_593_600_000_000,
        IssueStateKind::Closed,
    );
    assert_eq!(
        count_open(old_subject.clone()).await,
        0,
        "state changes are visible without cached classification",
    );

    h.edges.upsert_source(
        &issue,
        vec![Edge {
            kind,
            subject: SubjectRef::Did(new_repo),
            source: issue.clone(),
            sort_micros: next_sort_micros(),
        }],
    );
    h.edges.refresh_issue_counts(&h.state.issue_states, &issue);
    assert_eq!(count_open(old_subject).await, 0);
    assert_eq!(
        count_open(new_subject).await,
        1,
        "re-keying reprojects acceptance against the new repo owner",
    );
}

#[tokio::test]
async fn count_pulls_splits_by_status() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    for rk in ["p1", "p2", "p3"] {
        h.add_edge(
            &nsid("sh.tangled.repo.pull"),
            &subject,
            &at(&format!("at://did:plc:nel/sh.tangled.repo.pull/{rk}")),
        );
    }
    h.upsert_pull_status(
        at("at://did:plc:limpet/sh.tangled.repo.pull.status/s1"),
        at("at://did:plc:nel/sh.tangled.repo.pull/p1"),
        1_777_593_600_000_000,
        PullStatusKind::Merged,
    );
    h.upsert_pull_status(
        at("at://did:plc:limpet/sh.tangled.repo.pull.status/s2"),
        at("at://did:plc:nel/sh.tangled.repo.pull/p2"),
        1_777_593_600_000_000,
        PullStatusKind::Closed,
    );

    let app = router(h.state.clone());
    let counts = |args: &'static [(&'static str, &'static str)]| {
        let app = app.clone();
        let subject = subject.clone();
        async move {
            let (_, body) = json_response(
                app.oneshot(list_request(
                    "sh.tangled.repo.countPulls",
                    subject.as_ref(),
                    args,
                ))
                .await
                .unwrap(),
            )
            .await;
            body["count"].as_u64().expect("count")
        }
    };

    assert_eq!(counts(&[]).await, 3);
    assert_eq!(counts(&[("status", "open")]).await, 1);
    assert_eq!(counts(&[("status", "closed")]).await, 1);
    assert_eq!(counts(&[("status", "merged")]).await, 1);
}

#[tokio::test]
async fn count_issues_distinct_authors_follows_the_filter() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    h.add_edge(
        &nsid("sh.tangled.repo.issue"),
        &subject,
        &at("at://did:plc:nel/sh.tangled.repo.issue/i1"),
    );
    h.add_edge(
        &nsid("sh.tangled.repo.issue"),
        &subject,
        &at("at://did:plc:olaren/sh.tangled.repo.issue/i2"),
    );
    h.upsert_issue_state(
        at("at://did:plc:limpet/sh.tangled.repo.issue.state/s1"),
        at("at://did:plc:olaren/sh.tangled.repo.issue/i2"),
        1_777_593_600_000_000,
        IssueStateKind::Closed,
    );

    let app = router(h.state.clone());
    let (_, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.countIssues",
            subject.as_ref(),
            &[("state", "open")],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(body["count"], json!(1));
    assert_eq!(
        body["distinctAuthors"],
        json!(1),
        "authors of filtered-out issues must not be counted",
    );

    for (args, count, distinct) in [
        (&[("author", "did:plc:nel")][..], 1, 1),
        (&[("author", "did:plc:nel"), ("state", "open")][..], 1, 1),
        (&[("author", "did:plc:olaren"), ("state", "open")][..], 0, 0),
    ] {
        let (_, body) = json_response(
            router(h.state.clone())
                .oneshot(list_request(
                    "sh.tangled.repo.countIssues",
                    subject.as_ref(),
                    args,
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(body["count"], json!(count));
        assert_eq!(body["distinctAuthors"], json!(distinct));
    }
}

#[tokio::test]
async fn list_issues_state_filter_ignores_third_party_state_source() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let issue_uri = at("at://did:plc:nel/sh.tangled.repo.issue/i1");
    h.add_edge(&nsid("sh.tangled.repo.issue"), &subject, &issue_uri);
    h.mount(
        &did("did:plc:nel"),
        &nsid("sh.tangled.repo.issue"),
        &rkey("i1"),
        issue_body(&repo, "open issue"),
    )
    .await;
    h.upsert_issue_state(
        at("at://did:plc:nautilus/sh.tangled.repo.issue.state/spoof"),
        issue_uri.clone(),
        1_777_593_800_000_000,
        IssueStateKind::Closed,
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[("state", "open")],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(
        items.len(),
        1,
        "third-party Closed record must not flip filter result for state=open",
    );
    assert_eq!(items[0]["state"], json!("open"));
    assert!(
        items[0].get("stateUpdatedAt").is_none(),
        "third-party state source must not surface stateUpdatedAt",
    );
}

#[tokio::test]
async fn list_pulls_status_filter_ignores_third_party_status_source() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let pull_uri = at("at://did:plc:nel/sh.tangled.repo.pull/p1");
    h.add_edge(&nsid("sh.tangled.repo.pull"), &subject, &pull_uri);
    h.mount(
        &did("did:plc:nel"),
        &nsid("sh.tangled.repo.pull"),
        &rkey("p1"),
        pull_body(&repo, "wip"),
    )
    .await;
    h.upsert_pull_status(
        at("at://did:plc:nautilus/sh.tangled.repo.pull.status/spoof"),
        pull_uri.clone(),
        1_777_593_800_000_000,
        PullStatusKind::Merged,
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listPulls",
            subject.as_ref(),
            &[("status", "merged")],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(
        items.len(),
        0,
        "third-party Merged record must not satisfy status=merged"
    );
}

#[tokio::test]
async fn list_issues_state_filter_accepts_repo_owner_state_source() {
    let h = Harness::new().await;
    let repo_owner = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo_owner.as_ref()));
    let issue_uri = at("at://did:plc:nel/sh.tangled.repo.issue/i1");
    h.add_edge(&nsid("sh.tangled.repo.issue"), &subject, &issue_uri);
    h.mount(
        &did("did:plc:nel"),
        &nsid("sh.tangled.repo.issue"),
        &rkey("i1"),
        issue_body(&repo_owner, "owner closed"),
    )
    .await;
    h.upsert_issue_state(
        at("at://did:plc:limpet/sh.tangled.repo.issue.state/legit"),
        issue_uri.clone(),
        1_777_593_800_000_000,
        IssueStateKind::Closed,
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[("state", "closed")],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(
        items.len(),
        1,
        "repo-owner state record must satisfy state=closed"
    );
    assert_eq!(items[0]["state"], json!("closed"));
}

#[tokio::test]
async fn list_issues_order_asc_returns_oldest_first() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let rkeys = ["a", "b", "c"];
    stream::iter(rkeys)
        .for_each(|r| {
            let h = &h;
            let subject = subject.clone();
            let repo = repo.clone();
            async move {
                let rk = rkey(r);
                let issue_uri = at(&format!(
                    "at://did:plc:nel/sh.tangled.repo.issue/{}",
                    rk.as_ref()
                ));
                h.add_edge(&nsid("sh.tangled.repo.issue"), &subject, &issue_uri);
                h.mount(
                    &did("did:plc:nel"),
                    &nsid("sh.tangled.repo.issue"),
                    &rk,
                    issue_body(&repo, &format!("issue-{}", rk.as_ref())),
                )
                .await;
            }
        })
        .await;

    let app = router(h.state.clone());
    let (_, asc) = json_response(
        app.clone()
            .oneshot(list_request(
                "sh.tangled.repo.listIssues",
                subject.as_ref(),
                &[("order", "asc")],
            ))
            .await
            .unwrap(),
    )
    .await;
    let (_, desc) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssues",
            subject.as_ref(),
            &[("order", "desc")],
        ))
        .await
        .unwrap(),
    )
    .await;
    let asc_uris: Vec<_> = asc["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["uri"].as_str().unwrap().to_owned())
        .collect();
    let desc_uris: Vec<_> = desc["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["uri"].as_str().unwrap().to_owned())
        .collect();
    let mut reversed = asc_uris.clone();
    reversed.reverse();
    assert_eq!(asc_uris.len(), 3);
    assert_eq!(desc_uris, reversed, "desc must be exact reverse of asc");
}

#[tokio::test]
async fn list_issues_by_state_filter_narrows_results() {
    let h = Harness::new().await;
    let author = did("did:plc:nel");
    let repo = did("did:plc:limpet");
    let open_uri = at("at://did:plc:nel/sh.tangled.repo.issue/open1");
    let closed_uri = at("at://did:plc:nel/sh.tangled.repo.issue/closed1");
    let author_subject = at(&format!("at://{}", author.as_ref()));
    h.edges.add(Edge {
        kind: nsid("sh.tangled.repo.issue.by"),
        subject: SubjectRef::Did(author.clone()),
        source: open_uri.clone(),
        sort_micros: next_sort_micros(),
    });
    h.edges.add(Edge {
        kind: nsid("sh.tangled.repo.issue.by"),
        subject: SubjectRef::Did(author.clone()),
        source: closed_uri.clone(),
        sort_micros: next_sort_micros(),
    });
    h.mount(
        &author,
        &nsid("sh.tangled.repo.issue"),
        &rkey("open1"),
        issue_body(&repo, "still open"),
    )
    .await;
    h.mount(
        &author,
        &nsid("sh.tangled.repo.issue"),
        &rkey("closed1"),
        issue_body(&repo, "shut"),
    )
    .await;
    h.upsert_issue_state(
        at("at://did:plc:nel/sh.tangled.repo.issue.state/s1"),
        closed_uri.clone(),
        1_777_593_800_000_000,
        IssueStateKind::Closed,
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listIssuesBy",
            author_subject.as_ref(),
            &[("state", "closed")],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(
        items.len(),
        1,
        "only the closed issue survives state=closed"
    );
    assert_eq!(items[0]["uri"], json!(closed_uri.as_ref()));
}

#[tokio::test]
async fn knot_owned_member_is_synthesized_without_slingshot() {
    let harness = Harness::new().await;
    let knot = bobbin_types::knot_acl::host_to_knot_did("kt.oyster.cafe").unwrap();
    let subject = did("did:plc:boltless");
    let created = chrono::DateTime::parse_from_rfc3339("2026-06-01T00:00:00Z").unwrap();
    let micros = created.timestamp_micros() as u64;
    let (source, edges) = bobbin_types::knot_acl::member_upsert(&knot, &subject, micros).unwrap();
    harness.edges.upsert_source(&source, edges);
    harness.promote_ready(1, 1);

    let (status, body) = json_response(
        router(harness.state.clone())
            .oneshot(list_request(
                "sh.tangled.knot.listMembers",
                subject.as_ref(),
                &[],
            ))
            .await
            .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(
        items.len(),
        1,
        "synthesized member must hydrate with no slingshot mock mounted"
    );
    assert_eq!(items[0]["uri"], json!(source.as_ref()));
    assert!(items[0].get("cid").is_none());
    assert_eq!(items[0]["value"]["domain"], json!("kt.oyster.cafe"));
    assert_eq!(items[0]["value"]["subject"], json!("did:plc:boltless"));
    let got = chrono::DateTime::parse_from_rfc3339(
        items[0]["value"]["createdAt"]
            .as_str()
            .expect("createdAt string"),
    )
    .unwrap();
    assert_eq!(got.timestamp_micros(), micros as i64);
}

#[tokio::test]
async fn knot_owned_member_lists_by_knot_did() {
    let harness = Harness::new().await;
    let knot = bobbin_types::knot_acl::host_to_knot_did("kt.oyster.cafe").unwrap();
    let subject = did("did:plc:boltless");
    let created = chrono::DateTime::parse_from_rfc3339("2026-06-01T00:00:00Z").unwrap();
    let micros = created.timestamp_micros() as u64;
    let (source, edges) = bobbin_types::knot_acl::member_upsert(&knot, &subject, micros).unwrap();
    harness.edges.upsert_source(&source, edges);
    harness.promote_ready(1, 1);

    let (status, body) = json_response(
        router(harness.state.clone())
            .oneshot(list_request(
                "sh.tangled.knot.listMembersBy",
                knot.as_ref(),
                &[],
            ))
            .await
            .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["uri"], json!(source.as_ref()));
    assert!(items[0].get("cid").is_none());
    assert_eq!(items[0]["value"]["domain"], json!("kt.oyster.cafe"));
    assert_eq!(items[0]["value"]["subject"], json!("did:plc:boltless"));
}

#[tokio::test]
async fn knot_owned_collaborator_is_synthesized_without_slingshot() {
    let harness = Harness::new().await;
    let repo = did("did:plc:scallop");
    let subject = did("did:plc:olaren");
    let created = chrono::DateTime::parse_from_rfc3339("2026-06-03T12:00:00Z").unwrap();
    let micros = created.timestamp_micros() as u64;
    let (source, edges) =
        bobbin_types::knot_acl::collaborator_upsert(&repo, &subject, micros).unwrap();
    harness.edges.upsert_source(&source, edges);
    harness.promote_ready(1, 1);

    let (status, body) = json_response(
        router(harness.state.clone())
            .oneshot(list_request(
                "sh.tangled.repo.listCollaborators",
                repo.as_ref(),
                &[],
            ))
            .await
            .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["uri"], json!(source.as_ref()));
    assert!(items[0].get("cid").is_none());
    assert_eq!(items[0]["subject"], json!("did:plc:olaren"));
    assert_eq!(items[0]["addedBy"], json!("did:plc:scallop"));
    assert_eq!(items[0]["createdAt"], items[0]["effectiveSince"]);
    assert!(
        items[0]["effectiveSince"]
            .as_str()
            .is_some_and(|at| at.starts_with("2026-06-03T12:00"))
    );
}

#[tokio::test]
async fn knot_owned_collaborator_lists_by_subject_did() {
    let harness = Harness::new().await;
    let repo = did("did:plc:scallop");
    let subject = did("did:plc:olaren");
    let created = chrono::DateTime::parse_from_rfc3339("2026-06-03T12:00:00Z").unwrap();
    let micros = created.timestamp_micros() as u64;
    let (source, edges) =
        bobbin_types::knot_acl::collaborator_upsert(&repo, &subject, micros).unwrap();
    harness.edges.upsert_source(&source, edges);
    harness.promote_ready(1, 1);

    let (status, body) = json_response(
        router(harness.state.clone())
            .oneshot(list_request(
                "sh.tangled.repo.listCollaboratorsBy",
                subject.as_ref(),
                &[],
            ))
            .await
            .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["uri"], json!(source.as_ref()));
    assert!(items[0].get("cid").is_none());
    assert_eq!(items[0]["subject"], json!("did:plc:olaren"));
    assert_eq!(items[0]["addedBy"], json!("did:plc:scallop"));
    assert_eq!(items[0]["createdAt"], items[0]["effectiveSince"]);
    assert!(
        items[0]["effectiveSince"]
            .as_str()
            .is_some_and(|at| at.starts_with("2026-06-03T12:00"))
    );
}

#[tokio::test]
async fn list_recipients_entity_subject_returns_subscriber_dids() {
    let h = Harness::new().await;
    let entity = at("at://did:plc:repo/sh.tangled.repo.issue/abc");
    let sub = at("at://did:plc:bob/org.tangled.feed.subscription/rkey1");
    h.edges.add(Edge {
        kind: nsid("org.tangled.feed.subscription"),
        subject: SubjectRef::Uri(entity.clone()),
        source: sub.clone(),
        sort_micros: 1,
    });
    let resp = router(h.state.clone())
        .oneshot(
            Request::builder()
                .uri("/xrpc/org.tangled.temp.notification.listRecipients?subject=at://did:plc:repo/sh.tangled.repo.issue/abc")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), 1 << 20).await.unwrap()).unwrap();
    assert_eq!(body["dids"], json!(["did:plc:bob"]));
}

#[tokio::test]
async fn list_recipients_repo_subject_returns_repo_subscribers() {
    let h = Harness::new().await;
    let repo_did_sub = at("at://did:plc:watcher/org.tangled.feed.subscription/rkey1");
    h.edges.add(Edge {
        kind: nsid("org.tangled.feed.subscription"),
        subject: SubjectRef::Did(did("did:plc:targetrepo")),
        source: repo_did_sub.clone(),
        sort_micros: 1,
    });
    let resp = router(h.state.clone())
        .oneshot(
            Request::builder()
                .uri(
                    "/xrpc/org.tangled.temp.notification.listRecipients?subject=did:plc:targetrepo",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), 1 << 20).await.unwrap()).unwrap();
    assert_eq!(body["dids"], json!(["did:plc:watcher"]));
}

#[tokio::test]
async fn list_recipients_empty_for_unknown_subject() {
    let h = Harness::new().await;
    let resp = router(h.state.clone())
        .oneshot(
            Request::builder()
                .uri("/xrpc/org.tangled.temp.notification.listRecipients?subject=at://did:plc:repo/sh.tangled.repo.issue/nonexistent")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), 1 << 20).await.unwrap()).unwrap();
    assert_eq!(body["dids"], json!([]));
}

const KNOT: &str = "did:web:knot.oyster.cafe";
const MEMBER_INVITES_BY: &str = "sh.tangled.knot.listMemberInvitesBy";
const COLLABORATOR_INVITES_BY: &str = "sh.tangled.repo.listCollaboratorInvitesBy";
const JUNE_FIRST: u64 = 1_780_272_000_000_000;
const JUNE_FOURTH: u64 = 1_780_531_200_000_000;

fn offer(h: &Harness, repo: Option<&str>, invitee: &str, added_by: &str, micros: u64) {
    h.invites.offer(
        did(invitee),
        match repo {
            None => InviteScope::Knot(did(KNOT)),
            Some(repo) => InviteScope::Repo {
                knot: did(KNOT),
                repo: did(repo),
            },
        },
        Offer {
            invited_by: did(added_by),
            offered_at: UnixMicros::new(micros),
        },
    );
}

async fn invites_body(h: &Harness, endpoint: &str, subject: &str) -> (StatusCode, Value) {
    let resp = router(h.state.clone())
        .oneshot(
            Request::builder()
                .uri(format!("/xrpc/{endpoint}?subject={subject}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), 1 << 20).await.unwrap()).unwrap();
    (status, body)
}

#[tokio::test]
async fn each_listing_serves_invitee_one_facet_of_their_offers() {
    let h = Harness::new().await;
    h.invites.all_knots_discovered();
    offer(&h, None, "did:plc:limpet", "did:plc:akshay", JUNE_FIRST);
    offer(
        &h,
        Some("did:plc:scallop"),
        "did:plc:limpet",
        "did:plc:boltless",
        JUNE_FOURTH,
    );

    let (status, body) = invites_body(&h, MEMBER_INVITES_BY, "did:plc:limpet").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "items": [{
                "uri": "at://did:web:knot.oyster.cafe/sh.tangled.knot.memberInvite/did:plc:limpet",
                "knot": KNOT,
                "addedBy": "did:plc:akshay",
                "createdAt": "2026-06-01T00:00:00.000000Z",
            }],
            "pending": [],
            "truncated": false,
        })
    );

    let (status, body) = invites_body(&h, COLLABORATOR_INVITES_BY, "did:plc:limpet").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["items"],
        json!([{
            "uri": "at://did:plc:scallop/sh.tangled.repo.collaboratorInvite/did:plc:limpet",
            "knot": KNOT,
            "repo": "did:plc:scallop",
            "addedBy": "did:plc:boltless",
            "createdAt": "2026-06-04T00:00:00.000000Z",
        }]),
        "deliberi reads knot to tell withdrawal from unread knot, and repo to title row"
    );
}

#[tokio::test]
async fn index_still_finding_its_knots_answers_warming() {
    let h = Harness::new().await;

    let (status, body) = invites_body(&h, MEMBER_INVITES_BY, "did:plc:limpet").await;

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body["error"], "Warming",
        "before replay finishes bobbin can't even list which knots it is missing, so partial answers would be guesses"
    );
}

#[tokio::test]
async fn unread_knot_goes_into_pending_and_answer_still_serves() {
    let h = Harness::new().await;
    h.invites.all_knots_discovered();
    h.invites.awaiting(did(KNOT));
    offer(&h, None, "did:plc:limpet", "did:plc:akshay", JUNE_FIRST);

    let (status, body) = invites_body(&h, MEMBER_INVITES_BY, "did:plc:limpet").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["pending"],
        json!([KNOT]),
        "one knot mid-backfill skips withdrawal check for its own offers only"
    );
    assert_eq!(body["items"].as_array().unwrap().len(), 1);

    h.invites.backfilled(&did(KNOT));
    let (_, body) = invites_body(&h, MEMBER_INVITES_BY, "did:plc:limpet").await;
    assert_eq!(body["pending"], json!([]));
}

#[tokio::test]
async fn flood_of_offers_is_limited_and_says_so() {
    let h = Harness::new().await;
    h.invites.all_knots_discovered();
    (0..200u64).for_each(|n| {
        offer(
            &h,
            Some(&format!("did:plc:repo{n:0>3}")),
            "did:plc:limpet",
            "did:plc:boltless",
            JUNE_FOURTH + n,
        )
    });

    let (status, body) = invites_body(&h, COLLABORATOR_INVITES_BY, "did:plc:limpet").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["items"].as_array().unwrap().len(),
        128,
        "repositories are free to create, so one operator could otherwise mint one row per repo in strangers' inboxes"
    );
    assert_eq!(body["truncated"], json!(true));
    assert_eq!(
        body["items"][0]["createdAt"], "2026-06-04T00:00:00.000199Z",
        "newest offers are kept, since those are the ones somebody might still answer"
    );
}
