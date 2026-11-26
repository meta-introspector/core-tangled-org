use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{
    Coverage, CoverageWatch, EdgeStore, HydrantCursor, InviteIndex, InviteScope, Offer, PageToken,
    TicketStateKind,
};
use bobbin_knot_proxy::{FillConfig, MirrorProxy, TicketAuthors};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock, UnixMicros};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_types::edges::{
    Edge, TICKET_ISSUE_BY_KIND, TICKET_ISSUE_KIND, TICKET_PULL_BY_KIND, TICKET_PULL_KIND,
};
use bobbin_types::ids::SubjectRef;
use bobbin_xrpc::{AppState, router};
use chrono::Utc;
use futures::stream::{self, StreamExt};
use http::{Request, StatusCode};
use jacquard_common::DefaultStr;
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
mod common;

use bobbin_testkit::{at, did, nsid, rkey};
use common::{CID, claim};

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
        let coverage = Arc::new(CoverageWatch::new());
        let invites = Arc::new(InviteIndex::new());
        let state = AppState::new(
            Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
            SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap(),
            edges.clone(),
            coverage.clone(),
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
        if [TICKET_ISSUE_KIND, TICKET_PULL_KIND].contains(&kind.as_ref()) {
            self.edges
                .refresh_ticket_counts(source, TicketStateKind::Open);
        }
    }

    // tickets carry their own state, this stands in for ingesting an edited one
    fn set_ticket_state(&self, ticket: &AtUri<DefaultStr>, kind: TicketStateKind) {
        self.edges.refresh_ticket_counts(ticket, kind);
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
        if matches!(
            collection.as_ref(),
            "org.tangled.repo.manifest" | "org.tangled.track.ticket"
        ) {
            claim(&self.state, did.as_ref(), "did:plc:fixture", did.as_ref());
        }
    }

    fn promote_ready(&self, events: u64, cursor: u64) {
        self.coverage
            .update(|_| Coverage::ready(events, HydrantCursor::new(cursor)));
    }

    fn warming(&self, events: u64, cursor: u64) {
        self.coverage
            .update(|_| Coverage::warming(events, HydrantCursor::new(cursor)));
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

fn ticket_body(title: &str, state: &str) -> Value {
    json!({
        "$type": "org.tangled.track.ticket",
        "title": { "$type": "org.tangled.markup.markdown#inline", "text": title },
        "state": state,
        "createdAt": "2026-05-01T00:00:00Z"
    })
}

fn pull_body(title: &str, state: &str) -> Value {
    let mut body = ticket_body(title, state);
    body["targetBranch"] = json!("main");
    body
}

fn star_body(subject_did: &Did<DefaultStr>) -> Value {
    json!({
        "$type": "org.tangled.feed.star",
        "createdAt": "2026-05-01T00:00:00Z",
        "subject": {
            "$type": "org.tangled.feed.star#repo",
            "identity": subject_did.as_ref()
        }
    })
}

fn follow_body() -> Value {
    json!({
        "$type": "org.tangled.graph.follow",
        "createdAt": "2026-05-01T00:00:00Z"
    })
}

#[tokio::test]
async fn list_issues_with_no_edges_returns_empty_items() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "org.tangled.repo.listIssues",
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
            "org.tangled.repo.countIssues",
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
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                h.add_edge(
                    &nsid(TICKET_ISSUE_KIND),
                    &subject,
                    &at(&format!(
                        "at://{}/org.tangled.track.ticket/{}",
                        d_did.as_ref(),
                        rk.as_ref()
                    )),
                );
                h.mount(
                    &d_did,
                    &nsid("org.tangled.track.ticket"),
                    &rk,
                    ticket_body(title, "open"),
                )
                .await;
            }
        })
        .await;

    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "org.tangled.repo.listIssues",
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
        .map(|v| v["value"]["title"]["text"].as_str().unwrap())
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
        &nsid("org.tangled.feed.star"),
        &subject,
        &at("at://did:plc:nel/org.tangled.feed.star/s1"),
    );
    h.add_edge(
        &nsid("org.tangled.feed.star"),
        &subject,
        &at("at://did:plc:nel/org.tangled.feed.star/s2"),
    );
    h.add_edge(
        &nsid("org.tangled.feed.star"),
        &subject,
        &at("at://did:plc:olaren/org.tangled.feed.star/s3"),
    );

    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "org.tangled.feed.countStars",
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
            &nsid("org.tangled.feed.star"),
            &subject,
            &at(&format!(
                "at://{}/org.tangled.feed.star/{}",
                author.as_ref(),
                record_key.as_ref(),
            )),
        );
        h.mount(
            &author,
            &nsid("org.tangled.feed.star"),
            &record_key,
            star_body(&subject_did),
        )
        .await;
    }

    let app = router(h.state.clone());
    let (_, first) = json_response(
        app.clone()
            .oneshot(list_request(
                "org.tangled.feed.listStars",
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
            "org.tangled.feed.listStars",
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
            &nsid("org.tangled.graph.follow"),
            &subject,
            &at(&format!(
                "at://{}/org.tangled.graph.follow/{}",
                author.as_ref(),
                record_key.as_ref(),
            )),
        );
        h.mount(
            &author,
            &nsid("org.tangled.graph.follow"),
            &record_key,
            follow_body(),
        )
        .await;
    }

    let (_, body) = json_response(
        router(h.state.clone())
            .oneshot(list_request(
                "org.tangled.graph.listFollows",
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
            "org.tangled.repo.countForks",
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
            "org.tangled.repo.countForks",
            "did:plc:abalone",
            &[],
        ))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["count"], json!(0));
}

const FORK_SOURCE: &str = "did:plc:abalone";

async fn mount_fork(h: &Harness, fork: &str, name: &str) {
    let fork_did = did(fork);
    let manifest = at(&format!("at://{fork}/org.tangled.repo.manifest/self"));
    h.add_edge(
        &nsid("sh.tangled.repo.source"),
        &at(&format!("at://{FORK_SOURCE}")),
        &manifest,
    );
    h.mount(
        &fork_did,
        &nsid("org.tangled.repo.manifest"),
        &rkey("self"),
        json!({
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": "did:plc:nel", "name": name },
            "source": {
                "$type": "org.tangled.repo.defs#sourceTangled",
                "did": FORK_SOURCE
            },
            "createdAt": "2026-05-01T00:00:00Z"
        }),
    )
    .await;
}

async fn forks_body(h: &Harness, endpoint: &str) -> (StatusCode, Value) {
    let resp = router(h.state.clone())
        .oneshot(list_request(endpoint, FORK_SOURCE, &[]))
        .await
        .unwrap();
    json_response(resp).await
}

#[tokio::test]
async fn list_forks_of_an_unforked_repo_is_empty() {
    let h = Harness::new().await;
    let (status, body) = forks_body(&h, "org.tangled.repo.listForks").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"], json!([]));
}

#[tokio::test]
async fn list_forks_returns_manifests_and_agrees_with_count_forks() {
    let h = Harness::new().await;
    for (fork, name) in [
        ("did:plc:fork1", "one"),
        ("did:plc:fork2", "two"),
        ("did:plc:fork3", "three"),
    ] {
        mount_fork(&h, fork, name).await;
    }
    // a repo the source owner merely owns is not a fork of it
    h.add_edge(
        &nsid("org.tangled.repo.manifest"),
        &at(&format!("at://{FORK_SOURCE}")),
        &at("at://did:plc:other/org.tangled.repo.manifest/self"),
    );

    let (status, list) = forks_body(&h, "org.tangled.repo.listForks").await;
    let (_, count) = forks_body(&h, "org.tangled.repo.countForks").await;

    assert_eq!(status, StatusCode::OK, "body was {list}");
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(count["count"], json!(items.len()));
    assert_eq!(list["total"], count["count"]);
    let mut names: Vec<&str> = items
        .iter()
        .map(|item| item["value"]["declaration"]["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["one", "three", "two"]);
    assert!(items.iter().all(|item| {
        item["uri"]
            .as_str()
            .unwrap()
            .ends_with("/org.tangled.repo.manifest/self")
    }));
}

#[tokio::test]
async fn count_forks_rejects_an_at_uri_subject() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "org.tangled.repo.countForks",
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
        &nsid("org.tangled.feed.star"),
        &subject,
        &at(&format!("at://{}/org.tangled.feed.star/s1", nel.as_ref())),
    );
    h.mount(
        &nel,
        &nsid("org.tangled.feed.star"),
        &rkey("s1"),
        star_body(&did("did:plc:abalone")),
    )
    .await;

    let app = router(h.state.clone());
    h.warming(1, 5);
    let (_, before) = json_response(
        app.clone()
            .oneshot(list_request(
                "org.tangled.feed.listStars",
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
            "org.tangled.feed.listStars",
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
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                h.add_edge(
                    &nsid(TICKET_ISSUE_KIND),
                    &subject,
                    &at(&format!(
                        "at://{}/org.tangled.track.ticket/{}",
                        d_did.as_ref(),
                        rk.as_ref()
                    )),
                );
                h.mount(
                    &d_did,
                    &nsid("org.tangled.track.ticket"),
                    &rk,
                    ticket_body(&format!("issue-{}", rk.as_ref()), "open"),
                )
                .await;
            }
        })
        .await;

    let app = router(h.state.clone());
    let (_, page1) = json_response(
        app.clone()
            .oneshot(list_request(
                "org.tangled.repo.listIssues",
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
            "org.tangled.repo.listIssues",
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
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                h.add_edge(
                    &nsid(TICKET_ISSUE_KIND),
                    &subject,
                    &at(&format!(
                        "at://{}/org.tangled.track.ticket/{}",
                        d_did.as_ref(),
                        rk.as_ref()
                    )),
                );
                h.mount(
                    &d_did,
                    &nsid("org.tangled.track.ticket"),
                    &rk,
                    ticket_body(&format!("issue-{}", rk.as_ref()), "open"),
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
                    "org.tangled.repo.listIssues",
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
                "org.tangled.repo.listIssues",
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
                "org.tangled.repo.listIssues",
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
            "org.tangled.repo.listIssues",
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
    let owners = [
        ("did:plc:nel", "i1", TicketStateKind::Open),
        ("did:plc:olaren", "i2", TicketStateKind::Closed),
        ("did:plc:teq", "i3", TicketStateKind::Open),
        ("did:plc:lyna", "i4", TicketStateKind::Closed),
        ("did:plc:bailey", "i5", TicketStateKind::Open),
    ];
    stream::iter(owners)
        .for_each(|(d, r, state)| {
            let h = &h;
            let subject = subject.clone();
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                let uri = at(&format!(
                    "at://{}/org.tangled.track.ticket/{}",
                    d_did.as_ref(),
                    rk.as_ref()
                ));
                h.add_edge(&nsid(TICKET_ISSUE_KIND), &subject, &uri);
                h.mount(
                    &d_did,
                    &nsid("org.tangled.track.ticket"),
                    &rk,
                    ticket_body(&format!("issue-{}", rk.as_ref()), "open"),
                )
                .await;
                if state == TicketStateKind::Closed {
                    h.set_ticket_state(&uri, TicketStateKind::Closed);
                }
            }
        })
        .await;

    let app = router(h.state.clone());

    // the default-open view pages by rank and knows its total
    let (_, page) = json_response(
        app.clone()
            .oneshot(list_request(
                "org.tangled.repo.listIssues",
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
                    "org.tangled.repo.listIssues",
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
            "at://did:plc:lyna/org.tangled.track.ticket/i4".to_owned(),
            "at://did:plc:olaren/org.tangled.track.ticket/i2".to_owned(),
        ],
    );
}

#[tokio::test]
async fn list_rejects_cursor_and_offset_together() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "org.tangled.repo.listIssues",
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
    let owners = [("did:plc:nel", "i1"), ("did:plc:olaren", "i2")];
    stream::iter(owners)
        .for_each(|(d, r)| {
            let h = &h;
            let subject = subject.clone();
            async move {
                let d_did = did(d);
                let rk = rkey(r);
                h.add_edge(
                    &nsid(TICKET_ISSUE_KIND),
                    &subject,
                    &at(&format!(
                        "at://{}/org.tangled.track.ticket/{}",
                        d_did.as_ref(),
                        rk.as_ref()
                    )),
                );
                h.mount(
                    &d_did,
                    &nsid("org.tangled.track.ticket"),
                    &rk,
                    ticket_body(&format!("issue-{}", rk.as_ref()), "open"),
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
                "org.tangled.repo.listIssues",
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
            "org.tangled.repo.listIssues",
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
            "org.tangled.repo.listIssues",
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
        &nsid("org.tangled.graph.follow"),
        &subject,
        &at("at://did:plc:nel/org.tangled.graph.follow/did:plc:bailey"),
    );
    h.mount(
        &did("did:plc:nel"),
        &nsid("org.tangled.graph.follow"),
        &rkey(followee.as_ref()),
        follow_body(),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.graph.listFollows",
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
    assert_eq!(
        items[0]["uri"],
        "at://did:plc:nel/org.tangled.graph.follow/did:plc:bailey"
    );
    assert_eq!(items[0]["subject"], "did:plc:bailey");
    assert_eq!(items[0]["value"]["$type"], "org.tangled.graph.follow");
}

#[tokio::test]
async fn get_follow_returns_uri_when_present_and_404_otherwise() {
    let h = Harness::new().await;
    let followee = did("did:plc:bailey");
    let subject = at(&format!("at://{}", followee.as_ref()));
    h.add_edge(
        &nsid("org.tangled.graph.follow"),
        &subject,
        &at("at://did:plc:nel/org.tangled.graph.follow/did:plc:bailey"),
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.clone()
            .oneshot(list_request(
                "org.tangled.graph.getFollow",
                followee.as_ref(),
                &[("actor", "did:plc:nel")],
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["uri"],
        "at://did:plc:nel/org.tangled.graph.follow/did:plc:bailey"
    );

    // different actor never followed them, so this is 404 not a zero-ish success
    let (status, _) = json_response(
        app.oneshot(list_request(
            "org.tangled.graph.getFollow",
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
        &nsid("org.tangled.feed.star"),
        &subject,
        &at("at://did:plc:nel/org.tangled.feed.star/s1"),
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.clone()
            .oneshot(list_request(
                "org.tangled.feed.getStar",
                repo_did.as_ref(),
                &[("actor", "did:plc:nel")],
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["uri"], "at://did:plc:nel/org.tangled.feed.star/s1");

    let (status, _) = json_response(
        app.oneshot(list_request(
            "org.tangled.feed.getStar",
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
    let kind = nsid("org.tangled.track.ticket");
    let edge_kind = nsid(TICKET_ISSUE_KIND);
    h.add_edge(
        &edge_kind,
        &subject,
        &at("at://did:plc:nel/org.tangled.track.ticket/ok"),
    );
    h.add_edge(
        &edge_kind,
        &subject,
        &at("at://did:plc:teq/org.tangled.track.ticket/flaky"),
    );
    h.mount(
        &did("did:plc:nel"),
        &kind,
        &rkey("ok"),
        ticket_body("kelp survey", "open"),
    )
    .await;
    claim(&h.state, "did:plc:teq", "did:plc:fixture", "did:plc:teq");
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.getRecord"))
        .and(query_param("repo", "did:plc:teq"))
        .and(query_param("collection", "org.tangled.track.ticket"))
        .and(query_param("rkey", "flaky"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&h.server)
        .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.repo.listIssues",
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
        "at://did:plc:nel/org.tangled.track.ticket/ok",
    );
}

#[tokio::test]
async fn transient_failure_keeps_edge_so_count_stays_whole() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:squid");
    let kind = nsid("org.tangled.track.ticket");
    let edge_kind = nsid(TICKET_ISSUE_KIND);
    h.add_edge(
        &edge_kind,
        &subject,
        &at("at://did:plc:nel/org.tangled.track.ticket/ok"),
    );
    h.add_edge(
        &edge_kind,
        &subject,
        &at("at://did:plc:teq/org.tangled.track.ticket/flaky"),
    );
    h.mount(
        &did("did:plc:nel"),
        &kind,
        &rkey("ok"),
        ticket_body("kelp survey", "open"),
    )
    .await;
    claim(&h.state, "did:plc:teq", "did:plc:fixture", "did:plc:teq");
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.getRecord"))
        .and(query_param("repo", "did:plc:teq"))
        .and(query_param("collection", "org.tangled.track.ticket"))
        .and(query_param("rkey", "flaky"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&h.server)
        .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.clone()
            .oneshot(list_request(
                "org.tangled.repo.listIssues",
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
            "org.tangled.repo.countIssues",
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
    let kind = nsid("org.tangled.track.ticket");
    let edge_kind = nsid(TICKET_ISSUE_KIND);
    h.add_edge(
        &edge_kind,
        &subject,
        &at("at://did:plc:nel/org.tangled.track.ticket/ok"),
    );
    h.add_edge(
        &edge_kind,
        &subject,
        &at("at://did:plc:teq/org.tangled.track.ticket/gone"),
    );
    h.mount(
        &did("did:plc:nel"),
        &kind,
        &rkey("ok"),
        ticket_body("kelp survey", "open"),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.getRecord"))
        .and(query_param("repo", "did:plc:teq"))
        .and(query_param("collection", "org.tangled.track.ticket"))
        .and(query_param("rkey", "gone"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&h.server)
        .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.clone()
            .oneshot(list_request(
                "org.tangled.repo.listIssues",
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
            "org.tangled.repo.countIssues",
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
        "org.tangled.feed.listStars",
        "org.tangled.feed.countStars",
        "org.tangled.graph.listFollows",
        "org.tangled.graph.countFollows",
        "org.tangled.repo.listIssues",
        "org.tangled.repo.countIssues",
        "org.tangled.repo.listPulls",
        "org.tangled.repo.countPulls",
        "org.tangled.feed.listComments",
        "org.tangled.feed.countComments",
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
        .oneshot(list_request("org.tangled.repo.listIssues", "", &[]))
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
                        "org.tangled.repo.listIssues",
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
    let source = at("at://did:plc:nel/org.tangled.feed.star/s1");
    h.add_edge(&nsid("org.tangled.feed.star"), &subject, &source);
    h.edges.remove_source(&source);

    let app = router(h.state.clone());
    let (_, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.feed.countStars",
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
    let repo = did("did:plc:abalone");
    let ticket_uri = at("at://did:plc:abalone/org.tangled.track.ticket/i1");
    let rk = rkey("c1");
    h.add_edge(
        &nsid("org.tangled.feed.comment"),
        &ticket_uri,
        &at(&format!(
            "at://{}/org.tangled.feed.comment/{}",
            repo.as_ref(),
            rk.as_ref()
        )),
    );
    h.mount(
        &repo,
        &nsid("org.tangled.feed.comment"),
        &rk,
        json!({
            "$type": "org.tangled.feed.comment",
            "subject": { "uri": ticket_uri.as_ref(), "cid": "bafkqaaa" },
            "body": { "$type": "org.tangled.markup.markdown", "text": "thoughts" },
            "createdAt": "2026-05-01T00:00:00Z",
            "x-tngl-editor": "did:plc:nel"
        }),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.feed.listComments",
            ticket_uri.as_ref(),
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
    assert_eq!(items[0]["subject"]["uri"], json!(ticket_uri.as_ref()));
    assert_eq!(items[0]["createdAt"], json!("2026-05-01T00:00:00Z"));
    assert_eq!(items[0]["editor"], json!("did:plc:nel"));
    assert!(items[0]["cid"].is_string());
}

#[tokio::test]
async fn list_item_cid_is_present() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    let nel = did("did:plc:nel");
    h.add_edge(
        &nsid("org.tangled.feed.star"),
        &subject,
        &at(&format!("at://{}/org.tangled.feed.star/s1", nel.as_ref())),
    );
    h.mount(
        &nel,
        &nsid("org.tangled.feed.star"),
        &rkey("s1"),
        star_body(&did("did:plc:abalone")),
    )
    .await;

    let app = router(h.state.clone());
    let (_, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.feed.listStars",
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
async fn count_feed_comments_subjects_on_ticket_uri() {
    let h = Harness::new().await;
    let issue_uri = at("at://did:plc:abalone/org.tangled.track.ticket/i1");
    h.add_edge(
        &nsid("org.tangled.feed.comment"),
        &issue_uri,
        &at("at://did:plc:nel/org.tangled.feed.comment/c1"),
    );
    h.add_edge(
        &nsid("org.tangled.feed.comment"),
        &issue_uri,
        &at("at://did:plc:olaren/org.tangled.feed.comment/c2"),
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.feed.countComments",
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
    let kind = nsid("org.tangled.track.ticket");
    let edge_kind = nsid(TICKET_ISSUE_KIND);
    h.add_edge(
        &edge_kind,
        &subject,
        &at("at://did:plc:nel/org.tangled.track.ticket/live"),
    );
    h.add_edge(
        &edge_kind,
        &subject,
        &at("at://did:plc:teq/org.tangled.track.ticket/missing"),
    );
    h.mount(
        &did("did:plc:nel"),
        &kind,
        &rkey("live"),
        ticket_body("kelp survives", "open"),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.getRecord"))
        .and(query_param("repo", "did:plc:teq"))
        .and(query_param("collection", "org.tangled.track.ticket"))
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
            "org.tangled.repo.listIssues",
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
        "at://did:plc:nel/org.tangled.track.ticket/live",
    );
}

#[tokio::test]
async fn list_item_with_wrong_type_tag_dropped() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:squid");
    let kind = nsid("org.tangled.feed.star");
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:nel/org.tangled.feed.star/good"),
    );
    h.add_edge(
        &kind,
        &subject,
        &at("at://did:plc:teq/org.tangled.feed.star/wrong"),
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
        .and(query_param("collection", "org.tangled.feed.star"))
        .and(query_param("rkey", "wrong"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "uri": "at://did:plc:teq/org.tangled.feed.star/wrong",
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
            "org.tangled.feed.listStars",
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
        "at://did:plc:nel/org.tangled.feed.star/good",
    );
}

#[tokio::test]
async fn list_item_with_mismatched_collection_dropped() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:squid");
    let kind = nsid("org.tangled.track.ticket");
    let edge_kind = nsid(TICKET_ISSUE_KIND);
    h.add_edge(
        &edge_kind,
        &subject,
        &at("at://did:plc:nel/org.tangled.track.ticket/live"),
    );
    h.add_edge(
        &edge_kind,
        &subject,
        &at("at://did:plc:teq/org.tangled.feed.star/whelk"),
    );
    h.mount(
        &did("did:plc:nel"),
        &kind,
        &rkey("live"),
        ticket_body("kelp survives", "open"),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.repo.listIssues",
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
        "at://did:plc:nel/org.tangled.track.ticket/live",
    );
}

#[tokio::test]
async fn bare_did_endpoints_reject_at_uri_subject() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let cases = [
        "org.tangled.graph.listFollows",
        "org.tangled.graph.countFollows",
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
        "org.tangled.repo.listIssues",
        "org.tangled.repo.countIssues",
        "org.tangled.repo.listPulls",
        "org.tangled.repo.countPulls",
        "org.tangled.repo.listArtifacts",
        "org.tangled.repo.countArtifacts",
        "org.tangled.repo.listForks",
        "org.tangled.repo.countForks",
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
        "org.tangled.repo.listIssues",
        "org.tangled.repo.countIssues",
        "org.tangled.repo.listPulls",
        "org.tangled.repo.countPulls",
        "org.tangled.repo.listArtifacts",
        "org.tangled.repo.countArtifacts",
        "org.tangled.repo.listForks",
        "org.tangled.repo.countForks",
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
        "org.tangled.feed.listComments",
        "org.tangled.feed.countComments",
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
                let names_collections = msg.contains("org.tangled.track.ticket")
                    && msg.contains("org.tangled.review.patch")
                    && msg.contains("org.tangled.snippet.string");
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
    let endpoints = ["org.tangled.feed.listStars", "org.tangled.feed.countStars"];
    stream::iter(endpoints)
        .for_each(|endpoint| {
            let app = app.clone();
            async move {
                let resp = app
                    .oneshot(list_request(
                        endpoint,
                        "at://did:plc:abalone/org.tangled.graph.follow/did:plc:limpet",
                        &[],
                    ))
                    .await
                    .unwrap();
                let (status, body) = json_response(resp).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "{endpoint}");
                let msg = body["message"].as_str().unwrap_or_default();
                assert!(
                    msg.contains("org.tangled.snippet.string"),
                    "{endpoint}: {msg}",
                );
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
            "org.tangled.feed.countStars",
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
    assert!(msg.contains("org.tangled.snippet.string"), "{msg}");
}

#[tokio::test]
async fn star_endpoints_accept_string_subject_form() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "org.tangled.feed.countStars",
            "at://did:plc:abalone/org.tangled.snippet.string/k1",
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
    let source = at("at://did:plc:nel/org.tangled.feed.star/s1");
    h.add_edge(&nsid("org.tangled.feed.star"), &subject, &source);
    h.edges.remove_source(&source);

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.feed.listStars",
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
        &nsid(TICKET_PULL_KIND),
        &subject,
        &at(&format!(
            "at://{}/org.tangled.track.ticket/{}",
            source_did.as_ref(),
            rk.as_ref()
        )),
    );
    h.mount(
        &source_did,
        &nsid("org.tangled.track.ticket"),
        &rk,
        pull_body("ship it", "open"),
    )
    .await;
    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.repo.listPulls",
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
    assert_eq!(items[0]["value"]["title"]["text"], json!("ship it"));
    assert_eq!(items[0]["value"]["targetBranch"], json!("main"));
}

#[tokio::test]
async fn count_pulls_returns_distinct_authors() {
    let h = Harness::new().await;
    let subject = at("at://did:plc:abalone");
    h.add_edge(
        &nsid(TICKET_PULL_KIND),
        &subject,
        &at("at://did:plc:nel/org.tangled.track.ticket/p1"),
    );
    h.add_edge(
        &nsid(TICKET_PULL_KIND),
        &subject,
        &at("at://did:plc:olaren/org.tangled.track.ticket/p2"),
    );
    h.add_edge(
        &nsid(TICKET_PULL_KIND),
        &subject,
        &at("at://did:plc:nel/org.tangled.track.ticket/p3"),
    );
    let app = router(h.state.clone());
    let (_, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.repo.countPulls",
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
        "at://{}/org.tangled.feed.star/{}",
        source_did.as_ref(),
        rk.as_ref()
    ));
    let body = star_body(&subject_did);
    let parsed =
        bobbin_types::edges::Record::from_json_value(&nsid("org.tangled.feed.star"), body.clone())
            .expect("parse star record");
    parsed
        .extract_edges(&source)
        .expect("extract")
        .into_iter()
        .for_each(|e| h.edges.add(e));
    h.mount(&source_did, &nsid("org.tangled.feed.star"), &rk, body)
        .await;

    let app = router(h.state.clone());
    let (status, json) = json_response(
        app.oneshot(list_request(
            "org.tangled.feed.listStars",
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
        items[0]["value"]["subject"]["identity"],
        json!(subject_did.as_ref())
    );
}

#[tokio::test]
async fn profile_activity_returns_one_hydrated_aggregate() {
    let mut h = Harness::new().await;
    let actor = did("did:plc:lyna");
    let created_repo_did = did("did:plc:freshrepo");
    let fork_repo_did = did("did:plc:freshfork");
    let created_repo_uri = at(&format!(
        "at://{}/org.tangled.repo.manifest/self",
        created_repo_did.as_ref(),
    ));
    let event_micros = Utc::now().timestamp_micros() as u64;
    Mock::given(method("GET"))
        .and(path("/xrpc/sh.tangled.git.temp2.getCommitStats"))
        .and(query_param("actor", actor.as_ref()))
        .and(query_param("months", "12"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "months": [{
                "start": Utc::now().format("%Y-%m-01T00:00:00Z").to_string(),
                "commits": 4,
                "groups": [
                    {
                        "repos": [created_repo_did.as_ref()],
                        "commits": 2,
                        "recent": [{
                            "sha": "a".repeat(40),
                            "subject": "Add the activity panel",
                            "authoredAt": "2026-05-02T00:00:00Z",
                        }],
                    },
                    {
                        "repos": [fork_repo_did.as_ref(), created_repo_did.as_ref()],
                        "commits": 1,
                        "recent": [{
                            "sha": "b".repeat(40),
                            "subject": "Sketch the activity panel",
                            "authoredAt": "2026-05-01T00:00:00Z",
                        }],
                    },
                    { "repos": ["did:plc:unresolvable"], "commits": 1, "recent": [] },
                ],
            }]
        })))
        .expect(1)
        .mount(&h.server)
        .await;
    h.state = h.state.clone().with_mirror(Some(Arc::new(
        MirrorProxy::new(
            &Url::parse(&h.server.uri()).unwrap(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
        )
        .unwrap(),
    )));

    h.edges.add(Edge {
        kind: nsid("org.tangled.repo.manifest"),
        subject: SubjectRef::Did(actor.clone()),
        source: created_repo_uri.clone(),
        sort_micros: event_micros,
    });
    h.mount(
        &created_repo_did,
        &nsid("org.tangled.repo.manifest"),
        &rkey("self"),
        json!({
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": actor.as_ref(), "name": "fresh" },
            "description": "A fresh repository",
            "createdAt": Utc::now().to_rfc3339(),
        }),
    )
    .await;
    h.mount(
        &fork_repo_did,
        &nsid("org.tangled.repo.manifest"),
        &rkey("self"),
        json!({
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": actor.as_ref(), "name": "fresh-fork" },
            "source": {
                "$type": "org.tangled.repo.defs#sourceTangled",
                "did": created_repo_did.as_ref(),
            },
            "createdAt": Utc::now().to_rfc3339(),
        }),
    )
    .await;
    for (by_kind, rk, body, comments) in [
        (
            TICKET_ISSUE_BY_KIND,
            "issue1",
            ticket_body("Activity panel overflows", "open"),
            2,
        ),
        (
            TICKET_PULL_BY_KIND,
            "pull1",
            pull_body("Add the activity panel", "completed"),
            1,
        ),
    ] {
        let ticket_uri = at(&format!(
            "at://{}/org.tangled.track.ticket/{rk}",
            created_repo_did.as_ref(),
        ));
        h.edges.add(Edge {
            kind: nsid(by_kind),
            subject: SubjectRef::Did(actor.clone()),
            source: ticket_uri.clone(),
            sort_micros: event_micros,
        });
        h.mount(
            &created_repo_did,
            &nsid("org.tangled.track.ticket"),
            &rkey(rk),
            body,
        )
        .await;
        for index in 0..comments {
            h.add_edge(
                &nsid("org.tangled.feed.comment"),
                &ticket_uri,
                &at(&format!(
                    "at://did:plc:olaren/org.tangled.feed.comment/{rk}c{index}"
                )),
            );
        }
    }
    let (status, body) = json_response(
        router(h.state.clone())
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/xrpc/org.tangled.actor.getProfileActivity?actor={}",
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
    assert_eq!(months[0]["commits"], 4);
    assert_eq!(months[0]["repos"][0]["kind"], "created");
    assert_eq!(months[0]["repos"][0]["repo"]["name"], "fresh");
    assert_eq!(months[0]["repos"][0]["description"], "A fresh repository");
    let commit_repos = months[0]["commitRepos"].as_array().expect("commit repos");
    assert_eq!(commit_repos.len(), 1, "unresolved repos are skipped");
    assert_eq!(months[0]["commitRepoCount"], 2);
    assert_eq!(commit_repos[0]["repo"]["name"], "fresh");
    assert_eq!(
        commit_repos[0]["commits"], 3,
        "commits shared with a fork go to its source"
    );
    assert_eq!(
        commit_repos[0]["recent"][0]["subject"],
        "Add the activity panel"
    );
    assert_eq!(
        commit_repos[0]["recent"][1]["subject"],
        "Sketch the activity panel"
    );
    let issue = &months[0]["issues"][0];
    assert_eq!(issue["title"], "Activity panel overflows");
    assert_eq!(issue["repo"]["name"], "fresh");
    assert_eq!(issue["commentCount"], 2);
    assert_eq!(issue["createdAt"], "2026-05-01T00:00:00Z");
    let pull = &months[0]["pulls"][0];
    assert_eq!(pull["title"], "Add the activity panel");
    assert_eq!(pull["state"], "completed");
    assert_eq!(pull["commentCount"], 1);
    assert_eq!(pull["createdAt"], "2026-05-01T00:00:00Z");
}

#[tokio::test]
async fn profile_activity_validates_the_month_window() {
    let h = Harness::new().await;
    let (status, body) = json_response(
        router(h.state.clone())
            .oneshot(
                Request::builder()
                    .uri("/xrpc/org.tangled.actor.getProfileActivity?actor=did:plc:lyna&months=13")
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
async fn list_issues_reads_state_from_the_ticket_and_counts_comments() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let issue_uri = at("at://did:plc:nel/org.tangled.track.ticket/i1");
    h.add_edge(&nsid(TICKET_ISSUE_KIND), &subject, &issue_uri);
    h.mount(
        &did("did:plc:nel"),
        &nsid("org.tangled.track.ticket"),
        &rkey("i1"),
        ticket_body("hi", "closed"),
    )
    .await;
    h.add_edge(
        &nsid("org.tangled.feed.comment"),
        &issue_uri,
        &at("at://did:plc:olaren/org.tangled.feed.comment/c1"),
    );
    h.add_edge(
        &nsid("org.tangled.feed.comment"),
        &issue_uri,
        &at("at://did:plc:teq/org.tangled.feed.comment/c2"),
    );

    h.set_ticket_state(&issue_uri, TicketStateKind::Closed);

    let app = router(h.state.clone());
    let resp = app
        .oneshot(list_request(
            "org.tangled.repo.listIssues",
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
    assert!(
        item.get("stateUpdatedAt").is_none(),
        "tickets carry no state timestamp"
    );
}

#[tokio::test]
async fn list_pulls_includes_merged_state_and_comment_count() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let pull_uri = at("at://did:plc:nel/org.tangled.track.ticket/p1");
    h.add_edge(&nsid(TICKET_PULL_KIND), &subject, &pull_uri);
    h.mount(
        &did("did:plc:nel"),
        &nsid("org.tangled.track.ticket"),
        &rkey("p1"),
        pull_body("fix bug", "completed"),
    )
    .await;
    h.add_edge(
        &nsid("org.tangled.feed.comment"),
        &pull_uri,
        &at("at://did:plc:teq/org.tangled.feed.comment/c1"),
    );
    h.set_ticket_state(&pull_uri, TicketStateKind::Completed);

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.repo.listPulls",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let item = &body["items"][0];
    assert_eq!(item["state"], json!("completed"));
    assert_eq!(item["commentCount"], json!(1));
}

#[tokio::test]
async fn list_issues_state_filter_open_includes_records_without_state() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    let issue_uri = at("at://did:plc:nel/org.tangled.track.ticket/i1");
    h.add_edge(&nsid(TICKET_ISSUE_KIND), &subject, &issue_uri);
    h.mount(
        &did("did:plc:nel"),
        &nsid("org.tangled.track.ticket"),
        &rkey("i1"),
        ticket_body("fresh", "open"),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "org.tangled.repo.listIssues",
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
            &nsid(TICKET_ISSUE_KIND),
            &subject,
            &at(&format!("at://did:plc:nel/org.tangled.track.ticket/{rk}")),
        );
    }
    h.set_ticket_state(
        &at("at://did:plc:nel/org.tangled.track.ticket/i1"),
        TicketStateKind::Closed,
    );
    h.set_ticket_state(
        &at("at://did:plc:nel/org.tangled.track.ticket/i2"),
        TicketStateKind::Completed,
    );

    let app = router(h.state.clone());
    let counts = |args: &'static [(&'static str, &'static str)]| {
        let app = app.clone();
        let subject = subject.clone();
        async move {
            let (status, body) = json_response(
                app.oneshot(list_request(
                    "org.tangled.repo.countIssues",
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
    assert_eq!(counts(&[("state", "open")]).await, 1);
    assert_eq!(counts(&[("state", "closed")]).await, 1);
    assert_eq!(counts(&[("state", "completed")]).await, 1);
}

#[tokio::test]
async fn count_pulls_splits_by_status() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let subject = at(&format!("at://{}", repo.as_ref()));
    for rk in ["p1", "p2", "p3"] {
        h.add_edge(
            &nsid(TICKET_PULL_KIND),
            &subject,
            &at(&format!("at://did:plc:nel/org.tangled.track.ticket/{rk}")),
        );
    }
    h.set_ticket_state(
        &at("at://did:plc:nel/org.tangled.track.ticket/p1"),
        TicketStateKind::Completed,
    );
    h.set_ticket_state(
        &at("at://did:plc:nel/org.tangled.track.ticket/p2"),
        TicketStateKind::Closed,
    );

    let app = router(h.state.clone());
    let counts = |args: &'static [(&'static str, &'static str)]| {
        let app = app.clone();
        let subject = subject.clone();
        async move {
            let (_, body) = json_response(
                app.oneshot(list_request(
                    "org.tangled.repo.countPulls",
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
    assert_eq!(counts(&[("status", "completed")]).await, 1);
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
            async move {
                let rk = rkey(r);
                let issue_uri = at(&format!(
                    "at://did:plc:nel/org.tangled.track.ticket/{}",
                    rk.as_ref()
                ));
                h.add_edge(&nsid(TICKET_ISSUE_KIND), &subject, &issue_uri);
                h.mount(
                    &did("did:plc:nel"),
                    &nsid("org.tangled.track.ticket"),
                    &rk,
                    ticket_body(&format!("issue-{}", rk.as_ref()), "open"),
                )
                .await;
            }
        })
        .await;

    let app = router(h.state.clone());
    let (_, asc) = json_response(
        app.clone()
            .oneshot(list_request(
                "org.tangled.repo.listIssues",
                subject.as_ref(),
                &[("order", "asc")],
            ))
            .await
            .unwrap(),
    )
    .await;
    let (_, desc) = json_response(
        app.oneshot(list_request(
            "org.tangled.repo.listIssues",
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
async fn collaborator_lists_by_repo_and_by_subject() {
    let h = Harness::new().await;
    let repo = did("did:plc:scallop");
    let subject = did("did:plc:olaren");
    let collection = nsid("org.tangled.graph.collaborator");
    let source = at("at://did:plc:scallop/org.tangled.graph.collaborator/did:plc:olaren");
    let value = json!({
        "$type": "org.tangled.graph.collaborator",
        "createdAt": "2026-06-03T12:00:00Z"
    });
    let edges = bobbin_types::edges::Record::from_json_value(&collection, value.clone())
        .unwrap()
        .extract_edges(&source)
        .unwrap();
    h.edges.upsert_source(&source, edges);
    h.mount(&repo, &collection, &rkey(subject.as_ref()), value)
        .await;
    h.promote_ready(1, 1);

    for (endpoint, key) in [
        ("org.tangled.repo.listCollaborators", &repo),
        ("org.tangled.repo.listCollaboratorsBy", &subject),
    ] {
        let (status, body) = json_response(
            router(h.state.clone())
                .oneshot(list_request(endpoint, key.as_ref(), &[]))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{endpoint}");
        let items = body["items"].as_array().expect("items array");
        assert_eq!(items.len(), 1, "{endpoint}");
        assert_eq!(items[0]["uri"], json!(source.as_ref()));
        assert_eq!(items[0]["cid"], CID);
        assert_eq!(items[0]["subject"], json!("did:plc:olaren"));
        assert_eq!(items[0]["addedBy"], json!("did:plc:scallop"));
        assert_eq!(items[0]["createdAt"], json!("2026-06-03T12:00:00Z"));
    }
}

fn index_record(h: &Harness, repo: &str, collection: &str, key: &str, value: Value) {
    let col = nsid(collection);
    let source = at(&format!("at://{repo}/{collection}/{key}"));
    let edges = bobbin_types::edges::Record::from_json_value(&col, value)
        .unwrap()
        .extract_edges(&source)
        .unwrap();
    h.edges.upsert_source(&source, edges);
}

#[tokio::test]
async fn list_members_lists_only_accepted_members() {
    let h = Harness::new().await;
    let org = did("did:plc:abalone");
    let member = did("did:plc:nel");
    let stranger = did("did:plc:squid");
    let other_org = did("did:plc:urchin");

    let member_collection = nsid("org.tangled.org.member");
    let member_value = json!({
        "$type": "org.tangled.org.member",
        "createdAt": "2026-06-03T12:00:00Z",
        "role": ["member"]
    });
    for (o, m) in [(&org, &member), (&org, &stranger), (&other_org, &member)] {
        index_record(
            &h,
            o.as_ref(),
            "org.tangled.org.member",
            m.as_ref(),
            member_value.clone(),
        );
        h.mount(
            o,
            &member_collection,
            &rkey(m.as_ref()),
            member_value.clone(),
        )
        .await;
    }
    index_record(
        &h,
        member.as_ref(),
        "org.tangled.org.memberAcceptance",
        org.as_ref(),
        json!({
            "$type": "org.tangled.org.memberAcceptance",
            "createdAt": "2026-06-03T12:05:00Z"
        }),
    );
    h.promote_ready(1, 1);

    let (status, body) = json_response(
        router(h.state.clone())
            .oneshot(list_request(
                "org.tangled.org.listMembers",
                org.as_ref(),
                &[],
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["items"],
        json!([{
            "subject": member.as_ref(),
            "role": ["member"],
            "createdAt": "2026-06-03T12:00:00Z",
            "uri": format!("at://{}/org.tangled.org.member/{}", org.as_ref(), member.as_ref()),
            "cid": CID,
        }])
    );

    let (_, body) = json_response(
        router(h.state.clone())
            .oneshot(list_request(
                "org.tangled.org.listMembers",
                other_org.as_ref(),
                &[],
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["items"], json!([]));
}

#[tokio::test]
async fn list_recipients_entity_subject_returns_subscriber_dids() {
    let h = Harness::new().await;
    let entity = at("at://did:plc:repo/org.tangled.track.ticket/abc");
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
                .uri("/xrpc/org.tangled.temp.notification.listRecipients?subject=at://did:plc:repo/org.tangled.track.ticket/abc")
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

fn subscription_body(ignore: Option<bool>) -> Value {
    let mut body = json!({
        "$type": "org.tangled.feed.subscription",
        "subject": {
            "$type": "org.tangled.feed.subscription#record",
            "uri": "at://did:plc:repo/org.tangled.track.ticket/abc"
        },
        "createdAt": "2026-06-03T12:00:00Z"
    });
    if let Some(ignore) = ignore {
        body["ignore"] = json!(ignore);
    }
    body
}

fn index_subscription(h: &Harness, source: &AtUri<DefaultStr>, ignore: Option<bool>) {
    let edges = bobbin_types::edges::Record::from_json_value(
        &nsid("org.tangled.feed.subscription"),
        subscription_body(ignore),
    )
    .unwrap()
    .extract_edges(source)
    .unwrap();
    h.edges.upsert_source(source, edges);
}

async fn recipients_and_viewer_subscription(h: &Harness) -> (Value, StatusCode, Value) {
    let app = router(h.state.clone());
    let (_, recipients) = json_response(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/xrpc/org.tangled.temp.notification.listRecipients?subject=at://did:plc:repo/org.tangled.track.ticket/abc")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    let (status, viewer) = json_response(
        app.oneshot(list_request(
            "org.tangled.feed.subscription.getForActor",
            "at://did:plc:repo/org.tangled.track.ticket/abc",
            &[("actor", "did:plc:bob")],
        ))
        .await
        .unwrap(),
    )
    .await;
    (recipients["dids"].clone(), status, viewer)
}

#[tokio::test]
async fn muted_subscription_is_no_recipient_but_found_for_actor() {
    let h = Harness::new().await;
    let source = at("at://did:plc:bob/org.tangled.feed.subscription/rkey1");

    index_subscription(&h, &source, Some(true));
    let (dids, status, viewer) = recipients_and_viewer_subscription(&h).await;
    assert_eq!(dids, json!([]));
    assert_eq!(status, StatusCode::OK);
    assert_eq!(viewer, json!({ "uri": source.as_ref(), "ignore": true }));
}

#[tokio::test]
async fn flipping_ignore_moves_subscription_between_recipients_and_mutes() {
    let h = Harness::new().await;
    let source = at("at://did:plc:bob/org.tangled.feed.subscription/rkey1");

    for (ignore, recipient) in [
        (None, true),
        (Some(true), false),
        (Some(false), true),
        (Some(true), false),
    ] {
        index_subscription(&h, &source, ignore);
        let (dids, status, viewer) = recipients_and_viewer_subscription(&h).await;
        assert_eq!(
            dids,
            if recipient {
                json!(["did:plc:bob"])
            } else {
                json!([])
            }
        );
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            viewer,
            json!({ "uri": source.as_ref(), "ignore": !recipient }),
            "ignore {ignore:?}"
        );
    }

    h.edges.remove_source(&source);
    let (dids, status, _) = recipients_and_viewer_subscription(&h).await;
    assert_eq!(dids, json!([]));
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_newer_of_a_subscription_and_a_mute_wins() {
    let h = Harness::new().await;
    let older = at("at://did:plc:bob/org.tangled.feed.subscription/3kaaaaaaaaaa2");
    let newer = at("at://did:plc:bob/org.tangled.feed.subscription/3kaaaaaaaaab2");

    index_subscription(&h, &older, None);
    index_subscription(&h, &newer, Some(true));
    let (_, _, viewer) = recipients_and_viewer_subscription(&h).await;
    assert_eq!(viewer, json!({ "uri": newer.as_ref(), "ignore": true }));

    index_subscription(&h, &older, Some(true));
    index_subscription(&h, &newer, None);
    let (_, _, viewer) = recipients_and_viewer_subscription(&h).await;
    assert_eq!(viewer, json!({ "uri": newer.as_ref(), "ignore": false }));
}

#[tokio::test]
async fn list_recipients_empty_for_unknown_subject() {
    let h = Harness::new().await;
    let resp = router(h.state.clone())
        .oneshot(
            Request::builder()
                .uri("/xrpc/org.tangled.temp.notification.listRecipients?subject=at://did:plc:repo/org.tangled.track.ticket/nonexistent")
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
const COLLABORATOR_INVITES_BY: &str = "org.tangled.repo.listCollaboratorInvitesBy";
const JUNE_FIRST: u64 = 1_780_272_000_000_000;
const JUNE_FOURTH: u64 = 1_780_531_200_000_000;

fn offer(h: &Harness, repo: &str, invitee: &str, added_by: &str, micros: u64) {
    h.invites.offer(
        did(invitee),
        InviteScope {
            knot: did(KNOT),
            repo: did(repo),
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
#[ignore = "listCollaboratorInvitesBy is unrouted until the invite index has a feeder"]
async fn the_listing_serves_an_invitee_their_standing_offers() {
    let h = Harness::new().await;
    h.invites.all_knots_discovered();
    offer(
        &h,
        "did:plc:scallop",
        "did:plc:limpet",
        "did:plc:boltless",
        JUNE_FOURTH,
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
#[ignore = "listCollaboratorInvitesBy is unrouted until the invite index has a feeder"]
async fn index_still_finding_its_knots_answers_warming() {
    let h = Harness::new().await;

    let (status, body) = invites_body(&h, COLLABORATOR_INVITES_BY, "did:plc:limpet").await;

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body["error"], "Warming",
        "before replay finishes bobbin can't even list which knots it is missing, so partial answers would be guesses"
    );
}

#[tokio::test]
#[ignore = "listCollaboratorInvitesBy is unrouted until the invite index has a feeder"]
async fn unread_knot_goes_into_pending_and_answer_still_serves() {
    let h = Harness::new().await;
    h.invites.all_knots_discovered();
    h.invites.awaiting(did(KNOT));
    offer(
        &h,
        "did:plc:scallop",
        "did:plc:limpet",
        "did:plc:akshay",
        JUNE_FIRST,
    );

    let (status, body) = invites_body(&h, COLLABORATOR_INVITES_BY, "did:plc:limpet").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["pending"],
        json!([KNOT]),
        "one knot mid-backfill skips withdrawal check for its own offers only"
    );
    assert_eq!(body["items"].as_array().unwrap().len(), 1);

    h.invites.backfilled(&did(KNOT));
    let (_, body) = invites_body(&h, COLLABORATOR_INVITES_BY, "did:plc:limpet").await;
    assert_eq!(body["pending"], json!([]));
}

#[tokio::test]
#[ignore = "listCollaboratorInvitesBy is unrouted until the invite index has a feeder"]
async fn flood_of_offers_is_limited_and_says_so() {
    let h = Harness::new().await;
    h.invites.all_knots_discovered();
    (0..200u64).for_each(|n| {
        offer(
            &h,
            &format!("did:plc:repo{n:0>3}"),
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

const CLOSER: &str = "did:plc:teq";
const OPENER: &str = "did:plc:opener";

/// the record only names the closer, the opener comes from the mirror
async fn mount_closed_ticket(h: &Harness) -> AtUri<DefaultStr> {
    let repo = did("did:plc:limpet");
    h.mount(
        &repo,
        &nsid("org.tangled.repo.manifest"),
        &rkey("self"),
        json!({
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": "did:plc:nel", "name": "core" },
            "createdAt": "2026-05-01T00:00:00Z",
        }),
    )
    .await;
    let mut ticket = pull_body("ship", "completed");
    ticket["x-tngl-editor"] = json!(CLOSER);
    h.mount(
        &repo,
        &nsid("org.tangled.track.ticket"),
        &rkey("t1"),
        ticket,
    )
    .await;
    at("at://did:plc:limpet/org.tangled.track.ticket/t1")
}

async fn with_mirror_naming_the_opener(h: &Harness) -> (AppState, MockServer) {
    let mirror = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/xrpc/org.tangled.temp.repo.listRecordOrigins"))
        .and(query_param("repo", "did:plc:limpet"))
        .and(query_param("collection", "org.tangled.track.ticket"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "repo": "did:plc:limpet",
            "collection": "org.tangled.track.ticket",
            "origins": [{
                "rkey": "t1",
                "author": OPENER,
                "changeId": "abc",
                "createdAt": "2026-05-01T00:00:00Z",
            }],
        })))
        .mount(&mirror)
        .await;
    let clock = Arc::new(SystemClock::new());
    let proxy = MirrorProxy::new(
        &Url::parse(&mirror.uri()).unwrap(),
        clock.clone(),
        RuntimeHasher::default(),
    )
    .unwrap();
    let authors = TicketAuthors::new(
        Some(Arc::new(proxy)),
        clock,
        RuntimeHasher::default(),
        FillConfig::default(),
    );
    (h.state.clone().with_ticket_authors(authors), mirror)
}

async fn ticket_view(state: AppState, uri: &AtUri<DefaultStr>) -> (StatusCode, Value) {
    json_response(
        router(state)
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/xrpc/org.tangled.track.getTicketView?uri={}",
                        uri.as_ref()
                    ))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await
}

#[tokio::test]
async fn ticket_view_names_the_original_author_not_the_closer() {
    let h = Harness::new().await;
    let uri = mount_closed_ticket(&h).await;
    let (state, mirror) = with_mirror_naming_the_opener(&h).await;

    let (status, body) = ticket_view(state.clone(), &uri).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["author"]["did"], OPENER);
    assert_eq!(body["repo"]["did"], "did:plc:limpet");
    assert_eq!(body["state"], "completed");
    assert_eq!(body["targetBranch"], "main");
    ticket_view(state, &uri).await;
    assert_eq!(
        mirror.received_requests().await.unwrap().len(),
        1,
        "the second view reads the memo"
    );
}

#[tokio::test]
async fn ticket_view_falls_back_to_the_last_editor_when_the_mirror_cannot_say() {
    let h = Harness::new().await;
    let uri = mount_closed_ticket(&h).await;

    let (status, body) = ticket_view(h.state.clone(), &uri).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["author"]["did"], CLOSER);
}

#[tokio::test]
async fn list_pulls_names_the_original_author_on_each_item() {
    let h = Harness::new().await;
    let uri = mount_closed_ticket(&h).await;
    let repo = at("at://did:plc:limpet");
    h.add_edge(&nsid(TICKET_PULL_KIND), &repo, &uri);
    let (state, _mirror) = with_mirror_naming_the_opener(&h).await;

    let (status, body) = json_response(
        router(state)
            .oneshot(list_request(
                "org.tangled.repo.listPulls",
                repo.as_ref(),
                &[],
            ))
            .await
            .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"][0]["author"], OPENER);
    assert_eq!(
        body["items"][0]["value"]["x-tngl-editor"], CLOSER,
        "the record itself still carries its latest editor"
    );
}

#[tokio::test]
async fn list_patches_pages_by_ticket_uri() {
    let h = Harness::new().await;
    let ticket = "at://did:plc:abalone/org.tangled.track.ticket/t1";
    let kind = nsid("org.tangled.review.patch");
    h.add_edge(
        &kind,
        &at(ticket),
        &at("at://did:plc:abalone/org.tangled.review.patch/p1"),
    );
    let oid = json!({"oid": "0123456789abcdef0123456789abcdef01234567"});
    h.mount(
        &did("did:plc:abalone"),
        &kind,
        &rkey("p1"),
        json!({
            "$type": "org.tangled.review.patch",
            "ticket": "t1",
            "base": oid,
            "head": oid,
            "createdAt": "2026-05-01T00:00:00Z"
        }),
    )
    .await;

    let app = router(h.state.clone());
    let req = Request::builder()
        .uri(format!(
            "/xrpc/org.tangled.temp.review.listPatches?ticket={}",
            encode(ticket)
        ))
        .body(Body::empty())
        .unwrap();
    let (status, body) = json_response(app.oneshot(req).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let items = body["items"].as_array().expect("items array");
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0]["uri"],
        "at://did:plc:abalone/org.tangled.review.patch/p1"
    );
    assert_eq!(items[0]["value"]["ticket"], "t1");
}
