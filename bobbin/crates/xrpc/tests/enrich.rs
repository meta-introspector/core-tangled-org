use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{
    CoverageWatch, EdgeStore, IncomingLabel, LabelIndex, LabelTarget, TicketStateKind,
};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock, UnixMicros};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_types::edges::Edge;
use bobbin_types::ids::SubjectRef;
use bobbin_xrpc::{AppState, Moderation, router};
use http::{Request, StatusCode};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::AtUri;
use serde_json::{Value, json};
use tower::ServiceExt;
use url::Url;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};
mod common;

use bobbin_testkit::{at, did, handle, nsid};
use common::{CID, claim};

const COUNT: &str = "org.tangled.query.enrichResponse#count";
const DISTINCT_AUTHORS: &str = "org.tangled.query.enrichResponse#distinctAuthors";
const VIEWER: &str = "org.tangled.query.enrichResponse#viewer";
const MINIDOC: &str = "blue.microcosm.identity.resolveMiniDoc";
const REPO_VIEW: &str = "org.tangled.repo.defs#repoViewBasic";
const REPO_VIEW_LEGACY: &str = "sh.tangled.repo.defs#repoViewBasic";
const LABELS: &str = "org.tangled.query.enrichResponse#labels";
const REACTIONS: &str = "org.tangled.query.enrichResponse#reactions";

static EDGE_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_sort_micros() -> u64 {
    EDGE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

struct Harness {
    server: MockServer,
    edges: Arc<EdgeStore>,
    state: AppState,
}

impl Harness {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let edges = Arc::new(EdgeStore::new(RuntimeHasher::default()));
        let coverage = Arc::new(CoverageWatch::new());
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
        );
        Self {
            server,
            edges,
            state,
        }
    }

    fn add_edge(&self, kind: &'static str, subject: SubjectRef, source: &AtUri<DefaultStr>) {
        self.edges.add(Edge {
            kind: nsid(kind),
            subject,
            source: source.clone(),
            sort_micros: next_sort_micros(),
        });
    }

    async fn mount(&self, did: &Did<DefaultStr>, collection: &str, rkey: &str, value: Value) {
        let uri = format!("at://{}/{}/{}", did.as_ref(), collection, rkey);
        let body = json!({ "uri": uri, "cid": CID, "value": value });
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.getRecord"))
            .and(query_param("repo", did.as_ref()))
            .and(query_param("collection", collection))
            .and(query_param("rkey", rkey))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&self.server)
            .await;
        if matches!(
            collection,
            "org.tangled.repo.manifest" | "org.tangled.track.ticket"
        ) {
            claim(&self.state, did.as_ref(), "did:plc:fixture", did.as_ref());
        }
    }
}

fn enrich_request(body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/xrpc/org.tangled.query.enrichResponse")
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap()
}

async fn json_response(resp: axum::response::Response) -> (StatusCode, Value) {
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    let parsed: Value = serde_json::from_slice(&bytes).expect("JSON body");
    (status, parsed)
}

fn repo_body(slug: &str, owner: &Did<DefaultStr>) -> Value {
    json!({
        "$type": "org.tangled.repo.manifest",
        "declaration": { "owner": owner.as_ref(), "name": slug },
        "createdAt": "2026-05-01T00:00:00Z"
    })
}

fn follow_body() -> Value {
    json!({
        "$type": "org.tangled.graph.follow",
        "createdAt": "2026-05-01T00:00:00Z"
    })
}

/// one repo owned by `owner`, with `stars`/`issues` counts against its repo did
async fn repo_fixture(h: &Harness, owner: &Did<DefaultStr>, repo_did: &Did<DefaultStr>) {
    let repo_uri = at(&format!(
        "at://{}/org.tangled.repo.manifest/self",
        repo_did.as_ref()
    ));
    h.add_edge(
        "org.tangled.repo.manifest",
        SubjectRef::Did(owner.clone()),
        &repo_uri,
    );
    h.mount(
        repo_did,
        "org.tangled.repo.manifest",
        "self",
        repo_body("reef", owner),
    )
    .await;
    for (i, stargazer) in ["did:plc:a", "did:plc:b", "did:plc:a"].iter().enumerate() {
        h.add_edge(
            "org.tangled.feed.star",
            SubjectRef::Did(repo_did.clone()),
            &at(&format!("at://{stargazer}/org.tangled.feed.star/s{i}")),
        );
    }
    h.add_edge(
        "org.tangled.track.ticket.issue",
        SubjectRef::Did(repo_did.clone()),
        &ticket_uri(repo_did),
    );
}

fn ticket_uri(repo_did: &Did<DefaultStr>) -> AtUri<DefaultStr> {
    at(&format!(
        "at://{}/org.tangled.track.ticket/i0",
        repo_did.as_ref()
    ))
}

#[tokio::test]
async fn zero_config_counts_stars_and_issues_for_repo_did() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    let repo_did = did("did:plc:limpet");
    repo_fixture(&h, &owner, &repo_did).await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.repo.listRepos",
            "params": { "subject": owner.as_ref() },
            "enrich": [
              { "source": "org.tangled.feed.star:subject", "type": COUNT },
              { "source": "org.tangled.feed.star:subject", "type": DISTINCT_AUTHORS },
              { "source": "org.tangled.track.ticket.issue:subject", "type": COUNT }
            ]
        })))
        .await
        .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["output"]["items"].as_array().unwrap().len(), 1);
    let stats = &body["data"];
    assert_eq!(
        stats["did:plc:limpet"]["org.tangled.feed.star:subject"][COUNT],
        json!(3)
    );
    assert_eq!(
        stats["did:plc:limpet"]["org.tangled.feed.star:subject"][DISTINCT_AUTHORS],
        json!(2)
    );
    assert_eq!(
        stats["did:plc:limpet"]["org.tangled.track.ticket.issue:subject"][COUNT],
        json!(1)
    );
    assert!(stats["at://did:plc:limpet/org.tangled.repo.manifest/self"].is_null());
}

#[tokio::test]
async fn follow_counts_cover_both_directions() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    // followers, edges pointing at owner
    for fan in ["did:plc:a", "did:plc:b"] {
        h.add_edge(
            "org.tangled.graph.follow",
            SubjectRef::Did(owner.clone()),
            &at(&format!("at://{fan}/org.tangled.graph.follow/did:plc:nel")),
        );
    }
    // following, via the .by mirror edge since owner is the author here
    h.add_edge(
        "org.tangled.graph.follow.by",
        SubjectRef::Did(owner.clone()),
        &at("at://did:plc:nel/org.tangled.graph.follow/did:plc:a"),
    );
    // follow records carry no subject, so owner joins the ref set as the listed record's author
    h.mount(
        &owner,
        "org.tangled.graph.follow",
        "did:plc:a",
        follow_body(),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.graph.listFollowsBy",
            "params": { "subject": owner.as_ref() },
            "enrich": [{ "source": "org.tangled.graph.follow:subject", "type": COUNT }, { "source": "org.tangled.graph.follow:.repo", "type": COUNT }]
        })))
        .await
        .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let nel = &body["data"]["did:plc:nel"];
    assert_eq!(
        nel["org.tangled.graph.follow:subject"][COUNT],
        json!(2),
        "{body}"
    );
    assert_eq!(
        nel["org.tangled.graph.follow:.repo"][COUNT],
        json!(1),
        "{body}"
    );
}

#[tokio::test]
async fn followees_get_stats_through_subject_or_rkey_targets() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    let followee = did("did:plc:a");
    for fan in ["did:plc:nel", "did:plc:b"] {
        h.add_edge(
            "org.tangled.graph.follow",
            SubjectRef::Did(followee.clone()),
            &at(&format!("at://{fan}/org.tangled.graph.follow/did:plc:a")),
        );
    }
    h.add_edge(
        "org.tangled.graph.follow.by",
        SubjectRef::Did(owner.clone()),
        &at("at://did:plc:nel/org.tangled.graph.follow/did:plc:a"),
    );
    h.add_edge(
        "org.tangled.graph.follow.by",
        SubjectRef::Did(followee.clone()),
        &at("at://did:plc:a/org.tangled.graph.follow/did:plc:c"),
    );
    h.mount(
        &owner,
        "org.tangled.graph.follow",
        "did:plc:a",
        follow_body(),
    )
    .await;

    let app = router(h.state.clone());
    for target in ["items[].subject", "items[].uri:.rkey"] {
        let (status, body) = json_response(
            app.clone()
                .oneshot(enrich_request(json!({
                    "xrpc": "org.tangled.graph.listFollowsBy",
                    "params": { "subject": owner.as_ref() },
                    "enrich": [
                        { "source": "org.tangled.graph.follow:subject", "type": COUNT, "targets": [target] },
                        { "source": "org.tangled.graph.follow:.repo", "type": COUNT, "targets": [target] }
                    ]
                })))
                .await
                .unwrap(),
        )
        .await;

        assert_eq!(status, StatusCode::OK, "{target}: {body}");
        assert_eq!(body["output"]["items"][0]["subject"], "did:plc:a", "{body}");
        let a = &body["data"]["did:plc:a"];
        assert_eq!(
            a["org.tangled.graph.follow:subject"][COUNT],
            json!(2),
            "{target}: {body}"
        );
        assert_eq!(
            a["org.tangled.graph.follow:.repo"][COUNT],
            json!(1),
            "{target}: {body}"
        );
    }
}

// at-uri authorities join the ref set, so record authors get stats keyed by
// their bare did without appearing as a value anywhere in the response
#[tokio::test]
async fn authorities_of_record_uris_become_refs() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    for (i, fan) in ["did:plc:a", "did:plc:b"].iter().enumerate() {
        h.add_edge(
            "org.tangled.graph.follow",
            SubjectRef::Did(owner.clone()),
            &at(&format!("at://{fan}/org.tangled.graph.follow/f{i}")),
        );
        h.mount(
            &did(fan),
            "org.tangled.graph.follow",
            &format!("f{i}"),
            follow_body(),
        )
        .await;
    }
    // each fan also follows one other person
    for (i, fan) in ["did:plc:a", "did:plc:b"].iter().enumerate() {
        h.add_edge(
            "org.tangled.graph.follow.by",
            SubjectRef::Did(did(fan)),
            &at(&format!("at://{fan}/org.tangled.graph.follow/g{i}")),
        );
    }

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.graph.listFollows",
            "params": { "subject": owner.as_ref() },
            "enrich": [
                { "source": "org.tangled.graph.follow:subject", "type": COUNT },
                { "source": "org.tangled.graph.follow:.repo", "type": COUNT }
            ]
        })))
        .await
        .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    for fan in ["did:plc:a", "did:plc:b"] {
        let entry = &body["data"][fan];
        assert_eq!(
            entry["org.tangled.graph.follow:subject"][COUNT],
            json!(0),
            "{body}"
        );
        assert_eq!(
            entry["org.tangled.graph.follow:.repo"][COUNT],
            json!(1),
            "{body}"
        );
    }
}

#[tokio::test]
async fn targets_scope_each_payload_independently() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    let repo_did = did("did:plc:limpet");
    repo_fixture(&h, &owner, &repo_did).await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.repo.listRepos",
            "params": { "subject": owner.as_ref() },
            "enrich": [
                {
                    "source": "org.tangled.feed.star:subject",
                    "type": COUNT,
                    "targets": ["items[].uri"]
                },
                {
                    "source": "org.tangled.track.ticket.issue:subject",
                    "type": COUNT,
                    "targets": ["items[].value.declaration.owner"]
                }
            ]
        })))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let stats = &body["data"];
    assert_eq!(
        stats["did:plc:limpet"]["org.tangled.feed.star:subject"][COUNT],
        json!(3)
    );
    assert_eq!(stats.as_object().unwrap().len(), 2, "{body}");
    assert_eq!(
        stats[owner.as_str()]["org.tangled.track.ticket.issue:subject"][COUNT],
        json!(0)
    );
    assert!(
        stats[repo_did.as_str()]["org.tangled.track.ticket.issue:subject"].is_null(),
        "{body}"
    );
    assert!(
        stats[owner.as_str()]["org.tangled.feed.star:subject"].is_null(),
        "{body}"
    );

    // a path matching nothing is empty stats, not an error, since selection is vector-matched
    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.repo.listRepos",
            "params": { "subject": owner.as_ref() },
            "enrich": [{
                "source": "org.tangled.feed.star:subject",
                "type": COUNT,
                "targets": ["items[].value.nope"]
            }]
        })))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"], json!({}));
}

#[tokio::test]
async fn inner_record_miss_passes_through_as_404() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.repo.getRepo",
            "params": { "repo": "at://did:plc:absent/org.tangled.repo.manifest/self" },
            "enrich": [{ "source": "org.tangled.feed.star:subject", "type": COUNT }]
        })))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], json!("RecordNotFound"));
}

#[tokio::test]
async fn rejects_bad_requests() {
    let h = Harness::new().await;
    // semantic rejections: the descriptor parses, the handler refuses it
    let handler_cases = [
        json!({ "xrpc": "sh.tangled.nope.nope", "enrich": [] }),
        json!({
            "xrpc": "org.tangled.repo.countRepos",
            "params": { "subject": "did:plc:nel" },
            "enrich": [{ "source": "sh.tangled.nope:subject", "type": COUNT }]
        }),
        json!({
            "xrpc": "org.tangled.repo.countRepos",
            "params": { "subject": "did:plc:nel" },
            "enrich": [{ "source": "org.tangled.feed.star:subject", "type": "org.tangled.query.enrichResponse#bogus" }]
        }),
        json!({
            "xrpc": "org.tangled.repo.countRepos",
            "params": { "subject": "did:plc:nel" },
            "enrich": [{
                "source": "org.tangled.feed.star:subject",
                "type": COUNT,
                "targets": ["items["]
            }]
        }),
        // views only come from the record itself, and only the view its collection has
        json!({
            "xrpc": "org.tangled.repo.countRepos",
            "params": { "subject": "did:plc:nel" },
            "enrich": [{ "source": "org.tangled.feed.star:subject", "type": REPO_VIEW }]
        }),
        json!({
            "xrpc": "org.tangled.repo.countRepos",
            "params": { "subject": "did:plc:nel" },
            "enrich": [{ "source": "org.tangled.repo.manifest:.", "type": COUNT }]
        }),
        json!({
            "xrpc": "org.tangled.repo.countRepos",
            "params": { "subject": "did:plc:nel" },
            "enrich": [{ "source": "org.tangled.feed.star:.", "type": REPO_VIEW }]
        }),
    ];
    for case in handler_cases {
        let app = router(h.state.clone());
        let (status, body) = json_response(app.oneshot(enrich_request(case)).await.unwrap()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["error"], json!("InvalidRequest"), "{body}");
    }

    // structural rejections: serde refuses the descriptor before the handler
    // sees it, which is plain-text 422 rather than our 400 json body
    let serde_cases = [
        json!({
            "xrpc": "org.tangled.repo.countRepos",
            "params": { "subject": "did:plc:nel" },
            "enrich": [{ "source": "org.tangled.feed.star:subject" }]
        }),
        json!({
            "xrpc": "org.tangled.repo.countRepos",
            "params": { "subject": "did:plc:nel" },
            "enrich": [{ "source": "org.tangled.feed.star", "type": COUNT }]
        }),
        json!({
            "xrpc": "org.tangled.repo.countRepos",
            "params": { "subject": "did:plc:nel" },
            "enrich": [{ "source": "org.tangled.feed.star:.rkey", "type": COUNT }]
        }),
        json!({
            "xrpc": "org.tangled.repo.countRepos",
            "params": { "subject": "did:plc:nel" },
            "enrich": [{ "source": "org.tangled.feed.star:subject.uri", "type": COUNT }]
        }),
    ];
    for case in serde_cases {
        let app = router(h.state.clone());
        let response = app.oneshot(enrich_request(case)).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
}

#[tokio::test]
async fn viewer_aggregation_uses_explicit_viewer_param() {
    let h = Harness::new().await;
    let owner = did("did:plc:abc");
    let repo_did = did("did:plc:limpet");
    repo_fixture(&h, &owner, &repo_did).await;

    // the viewer already starred this repo, for the checks below
    let subject = SubjectRef::Did(repo_did.clone());
    h.state.edges.unchecked_for_seeding().add(Edge {
        kind: nsid("org.tangled.feed.star"),
        subject,
        source: at("at://did:plc:nel/org.tangled.feed.star/r99"),
        sort_micros: 99,
    });

    let app = router(h.state.clone());

    // missing viewer param is a 400, viewer descriptors require it
    let no_viewer = json!({
        "xrpc": "org.tangled.repo.listRepos",
        "params": { "subject": owner.as_ref() },
        "enrich": [{ "source": "org.tangled.feed.star:subject", "type": VIEWER }]
    });
    let (status, _) = json_response(
        app.clone()
            .oneshot(enrich_request(no_viewer))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // viewer who starred it gets their own star uri back
    let starred_viewer = json!({
        "xrpc": "org.tangled.repo.listRepos",
        "params": { "subject": owner.as_ref() },
        "enrich": [{ "source": "org.tangled.feed.star:subject", "type": VIEWER }],
        "viewer": "did:plc:nel"
    });
    let (status, resp) = json_response(
        app.clone()
            .oneshot(enrich_request(starred_viewer))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let stats = &resp["data"][repo_did.as_str()]["org.tangled.feed.star:subject"];
    assert_eq!(
        stats[VIEWER],
        json!("at://did:plc:nel/org.tangled.feed.star/r99")
    );

    // a viewer who never starred it gets an explicit null, not absent
    let other_viewer = json!({
        "xrpc": "org.tangled.repo.listRepos",
        "params": { "subject": owner.as_ref() },
        "enrich": [{ "source": "org.tangled.feed.star:subject", "type": VIEWER }],
        "viewer": "did:plc:someoneelse"
    });
    let (status, resp) =
        json_response(app.oneshot(enrich_request(other_viewer)).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    let stats = &resp["data"][repo_did.as_str()]["org.tangled.feed.star:subject"];
    assert_eq!(stats[VIEWER], Value::Null);
}

#[tokio::test]
async fn minidoc_payloads_use_observed_record_authors() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    for (i, fan) in ["did:plc:a", "did:plc:b"].iter().enumerate() {
        h.add_edge(
            "org.tangled.graph.follow",
            SubjectRef::Did(owner.clone()),
            &at(&format!("at://{fan}/org.tangled.graph.follow/f{i}")),
        );
        h.mount(
            &did(fan),
            "org.tangled.graph.follow",
            &format!("f{i}"),
            follow_body(),
        )
        .await;
    }
    h.state
        .identity
        .observe(did("did:plc:a"), handle("a.example.com"));

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.graph.listFollows",
            "params": { "subject": owner.as_ref() },
            "enrich": [
                { "source": "org.tangled.graph.follow:.repo", "type": MINIDOC },
                { "source": "org.tangled.graph.follow:.repo", "type": MINIDOC },
                { "source": "org.tangled.feed.star:.repo", "type": MINIDOC }
            ]
        })))
        .await
        .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["data"]["did:plc:a"]["org.tangled.graph.follow:.repo"][MINIDOC]["handle"],
        json!("a.example.com")
    );
    assert_eq!(
        body["data"]["did:plc:a"]["org.tangled.feed.star:.repo"][MINIDOC]["handle"],
        json!("a.example.com")
    );
    // missing observations are dropped without waiting on Slingshot
    assert!(body["data"]["did:plc:b"].is_null(), "{body}");
    // the profile owner authored nothing here, so it earns no minidoc
    assert!(body["data"]["did:plc:nel"].is_null(), "{body}");
    assert_eq!(h.state.identity.stats().upstream_requests, 0);
}

#[tokio::test]
async fn minidocs_follow_the_author_field_of_ticket_items() {
    let h = Harness::new().await;
    let repo_did = did("did:plc:limpet");
    let opener = did("did:plc:opener");
    let ticket = ticket_uri(&repo_did);
    h.add_edge(
        "org.tangled.track.ticket.pull",
        SubjectRef::Did(repo_did.clone()),
        &ticket,
    );
    h.mount(
        &repo_did,
        "org.tangled.track.ticket",
        "i0",
        json!({
            "$type": "org.tangled.track.ticket",
            "title": { "$type": "org.tangled.markup.markdown#inline", "text": "ship" },
            "state": "completed",
            "targetBranch": "main",
            "createdAt": "2026-05-01T00:00:00Z",
            "x-tngl-editor": "did:plc:closer",
        }),
    )
    .await;
    h.state.ticket_authors.remember(&ticket, opener.clone());
    h.state
        .identity
        .observe(opener.clone(), handle("opener.example.com"));

    let (status, body) = json_response(
        router(h.state.clone())
            .oneshot(enrich_request(json!({
                "xrpc": "org.tangled.repo.listPulls",
                "params": { "subject": repo_did.as_ref() },
                "enrich": [{
                    "source": "org.tangled.graph.follow:.repo",
                    "type": MINIDOC,
                    "targets": ["items[].author"]
                }]
            })))
            .await
            .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["output"]["items"][0]["author"], json!(opener.as_ref()));
    assert_eq!(
        body["data"]["did:plc:opener"]["org.tangled.graph.follow:.repo"][MINIDOC]["handle"],
        json!("opener.example.com"),
        "{body}"
    );
}

#[tokio::test]
async fn minidoc_repo_sources_skip_the_author_index() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    let repo_did = did("did:plc:limpet");
    repo_fixture(&h, &owner, &repo_did).await;
    h.state
        .identity
        .observe(owner.clone(), handle("nel.example.com"));

    let app = router(h.state.clone());
    // manifests have no author mirror; stats would 400, minidocs must not
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.repo.listRepos",
            "params": { "subject": owner.as_ref() },
            "enrich": [{ "source": "org.tangled.repo.manifest:.repo", "type": MINIDOC }]
        })))
        .await
        .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["data"]["did:plc:nel"]["org.tangled.repo.manifest:.repo"][MINIDOC]["handle"],
        json!("nel.example.com")
    );

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.repo.listRepos",
            "params": { "subject": owner.as_ref() },
            "enrich": [{ "source": "org.tangled.repo.manifest:.repo", "type": COUNT }]
        })))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn repo_minidocs_follow_space_membership() {
    let mut h = Harness::new().await;
    let owner = did("did:plc:nel");
    let private = did("did:plc:reef");
    let public = did("did:plc:shore");
    let index = Arc::new(common::private_index(
        private.as_str(),
        owner.as_str(),
        "did:plc:peer",
    ));
    index.note_verified_space(
        Url::parse("https://knot.oyster.cafe").unwrap(),
        bobbin_resolver::MiniDoc {
            did: private.clone(),
            handle: handle("handle.invalid"),
            pds: Some(Url::parse("https://knot.oyster.cafe").unwrap()),
            signing_key: None,
        },
        None,
    );
    let signer = Arc::new(common::signer("did:web:bobbin.example", 5, None));
    let token = signer.viewer_token(&owner, common::now(), 60);
    h.state = h
        .state
        .with_private(index.reader())
        .with_signer(Some(signer));
    for (rkey, repo) in [("3maaaaaaaab22", &private), ("3mccccccccd22", &public)] {
        h.state
            .identity
            .observe(repo.clone(), handle("handle.invalid"));
        h.add_edge(
            "org.tangled.feed.star.by",
            SubjectRef::Did(owner.clone()),
            &at(&format!("at://{owner}/org.tangled.feed.star/{rkey}")),
        );
        h.mount(
            &owner,
            "org.tangled.feed.star",
            rkey,
            json!({
                "$type": "org.tangled.feed.star",
                "subject": { "$type": "org.tangled.feed.star#repo", "identity": repo.as_str() },
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        )
        .await;
    }

    let source = "org.tangled.feed.star:.repo";
    for token in [None, Some(&token)] {
        let mut request = enrich_request(json!({
            "xrpc": "org.tangled.feed.listStarsBy",
            "params": { "subject": [owner.as_str()] },
            "enrich": [{ "source": source, "type": MINIDOC }]
        }));
        if let Some(token) = token {
            request
                .headers_mut()
                .insert("x-tangled-viewer", token.parse().unwrap());
        }
        let response = router(h.state.clone()).oneshot(request).await.unwrap();
        if token.is_some() {
            assert!(
                response.headers()[http::header::CACHE_CONTROL]
                    .to_str()
                    .unwrap()
                    .contains("no-store")
            );
        }
        let (status, body) = json_response(response).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["data"][public.as_str()][source][MINIDOC]["did"],
            json!(public)
        );
        let doc = &body["data"][private.as_str()][source][MINIDOC];
        if token.is_some() {
            assert_eq!(doc["pds"], json!("https://knot.oyster.cafe/"));
        } else {
            assert!(doc.is_null(), "{doc}");
        }
    }
}

/// repo_fixture plus the issue counted as open, which views also need
async fn viewable_repo_fixture(h: &Harness, owner: &Did<DefaultStr>, repo_did: &Did<DefaultStr>) {
    repo_fixture(h, owner, repo_did).await;
    h.edges
        .refresh_ticket_counts(&ticket_uri(repo_did), TicketStateKind::Open);
}

#[tokio::test]
async fn hydrates_repo_views_by_repo_did() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    let repo_did = did("did:plc:limpet");
    viewable_repo_fixture(&h, &owner, &repo_did).await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.repo.listRepos",
            "params": { "subject": owner.as_ref() },
            "enrich": [{
                "source": "org.tangled.repo.manifest:.",
                "type": REPO_VIEW,
                // the manifest uri's authority is the repo did
                "targets": ["items[].uri"]
            }],
            "viewer": "did:plc:b"
        })))
        .await
        .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let view = &body["data"][repo_did.as_str()]["org.tangled.repo.manifest:."][REPO_VIEW];
    assert_eq!(view["did"], json!(repo_did.as_str()), "{body}");
    assert_eq!(view["slug"], json!("reef"));
    assert_eq!(view["owner"]["did"], json!(owner.as_str()));
    assert_eq!(view["starCount"], json!(3));
    assert_eq!(view["openIssueCount"], json!(1));
    assert_eq!(view["openPullCount"], json!(0));
    assert_eq!(
        view["viewer"]["star"],
        json!("at://did:plc:b/org.tangled.feed.star/s1")
    );
    assert!(view.get("private").is_none(), "{view}");
}

#[tokio::test]
async fn repo_views_answer_under_the_name_asked() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    let repo_did = did("did:plc:limpet");
    viewable_repo_fixture(&h, &owner, &repo_did).await;

    let cases: [&[&str]; 3] = [
        &[REPO_VIEW],
        &[REPO_VIEW_LEGACY],
        &[REPO_VIEW, REPO_VIEW_LEGACY],
    ];
    for asked in cases {
        let enrich: Vec<_> = asked
            .iter()
            .map(|ty| json!({ "source": "org.tangled.repo.manifest:.", "type": ty, "targets": ["items[].uri"] }))
            .collect();
        let (status, body) = json_response(
            router(h.state.clone())
                .oneshot(enrich_request(json!({
                    "xrpc": "org.tangled.repo.listRepos",
                    "params": { "subject": owner.as_ref() },
                    "enrich": enrich
                })))
                .await
                .unwrap(),
        )
        .await;

        assert_eq!(status, StatusCode::OK, "{body}");
        let uri = "at://did:plc:limpet/org.tangled.repo.manifest/self";
        let per_source = &body["data"][uri]["org.tangled.repo.manifest:."];
        for ty in [REPO_VIEW, REPO_VIEW_LEGACY] {
            if asked.contains(&ty) {
                assert_eq!(per_source[ty]["did"], json!(repo_did.as_str()), "{body}");
            } else {
                assert!(per_source[ty].is_null(), "{body}");
            }
        }
    }
}

#[tokio::test]
async fn hydrates_repo_views_by_record_uri() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    let repo_did = did("did:plc:limpet");
    viewable_repo_fixture(&h, &owner, &repo_did).await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.repo.listRepos",
            "params": { "subject": owner.as_ref() },
            "enrich": [{
                "source": "org.tangled.repo.manifest:.",
                "type": REPO_VIEW,
                "targets": ["items[].uri"]
            }]
        })))
        .await
        .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let uri = "at://did:plc:limpet/org.tangled.repo.manifest/self";
    assert_eq!(
        body["data"][uri]["org.tangled.repo.manifest:."][REPO_VIEW]["did"],
        json!(repo_did.as_str()),
        "{body}"
    );
    // the owner did is not targeted, so it gets no view
    assert!(body["data"][owner.as_str()].is_null(), "{body}");
}

#[tokio::test]
async fn labels_mark_records_and_their_authors() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    for (i, fan) in ["did:plc:a", "did:plc:b"].iter().enumerate() {
        h.add_edge(
            "org.tangled.graph.follow",
            SubjectRef::Did(owner.clone()),
            &at(&format!("at://{fan}/org.tangled.graph.follow/f{i}")),
        );
        h.mount(
            &did(fan),
            "org.tangled.graph.follow",
            &format!("f{i}"),
            follow_body(),
        )
        .await;
    }
    let labels = Arc::new(LabelIndex::new(h.edges.clone(), RuntimeHasher::default()));
    let followed = at("at://did:plc:b/org.tangled.graph.follow/f1");
    for (seq, (target, val)) in [
        (LabelTarget::Account(&did("did:plc:a")), "!hide"),
        (LabelTarget::Record(&followed), "!warn"),
        (LabelTarget::Account(&did("did:plc:b")), "!takedown"),
    ]
    .into_iter()
    .enumerate()
    {
        labels.apply(IncomingLabel {
            target,
            cid: None,
            val,
            neg: false,
            cts: UnixMicros::new(1),
            exp: None,
            seq: seq as u64,
        });
    }
    let labeler = did("did:plc:labeler");
    let state = h.state.clone().with_moderation(Some(Moderation::new(
        labels,
        labeler.clone(),
        Arc::new(SystemClock::new()),
    )));

    let app = router(state);
    let (status, body) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.graph.listFollows",
            "params": { "subject": owner.as_ref() },
            "enrich": [
                { "source": "org.tangled.graph.follow:.", "type": LABELS },
                { "source": "org.tangled.graph.follow:.repo", "type": LABELS }
            ]
        })))
        .await
        .unwrap(),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let data = &body["data"];
    let hidden = &data["did:plc:a"]["org.tangled.graph.follow:.repo"][LABELS]["labels"];
    assert_eq!(hidden[0]["val"], json!("!hide"), "{body}");
    assert_eq!(hidden[0]["src"], json!(labeler.as_ref()), "{body}");
    assert_eq!(hidden[0]["uri"], json!("did:plc:a"), "{body}");
    let warned = &data[followed.as_str()]["org.tangled.graph.follow:."][LABELS]["labels"];
    assert_eq!(warned[0]["val"], json!("!warn"), "{body}");
    assert!(
        data["did:plc:b"]["org.tangled.graph.follow:.repo"]
            .get(LABELS)
            .is_none(),
        "{body}"
    );
    assert!(
        data["at://did:plc:a/org.tangled.graph.follow/f0"]["org.tangled.graph.follow:."]
            .get(LABELS)
            .is_none(),
        "{body}"
    );
}

#[tokio::test]
async fn reactions_count_per_emoji_with_reactors_and_the_viewers_own() {
    let h = Harness::new().await;
    let repo = did("did:plc:limpet");
    let ticket = ticket_uri(&repo);
    let comment = at("at://did:plc:limpet/org.tangled.feed.comment/c1");
    h.add_edge(
        "org.tangled.feed.comment",
        SubjectRef::Uri(ticket.clone()),
        &comment,
    );
    h.mount(
        &repo,
        "org.tangled.feed.comment",
        "c1",
        json!({
            "$type": "org.tangled.feed.comment",
            "subject": { "uri": ticket.as_ref(), "cid": "bafkqaaa" },
            "body": { "$type": "org.tangled.markup.markdown", "text": "thoughts" },
            "createdAt": "2026-05-01T00:00:00Z",
            "x-tngl-editor": "did:plc:teq"
        }),
    )
    .await;
    // knot reaction uris name the repo. the writer is only in x-tngl-editor
    let reaction = |emoji: &str, editor: &str, second: u32| {
        json!({
            "$type": "org.tangled.feed.reaction",
            "subject": { "uri": comment.as_ref(), "cid": "bafkqaaa" },
            "reaction": emoji,
            "createdAt": format!("2026-05-01T00:00:{second:02}Z"),
            "x-tngl-editor": editor
        })
    };
    let reaction_nsid = nsid("org.tangled.feed.reaction");
    for (rkey, emoji, editor, second) in [
        ("r1", "👍", "did:plc:nel", 1),
        ("r2", "👍", "did:plc:olaren", 2),
        ("r3", "🎉", "did:plc:nel", 3),
    ] {
        let uri = at(&format!(
            "at://did:plc:limpet/org.tangled.feed.reaction/{rkey}"
        ));
        let body = reaction(emoji, editor, second);
        let record = bobbin_types::edges::Record::from_json_bytes(
            &reaction_nsid,
            &serde_json::to_vec(&body).unwrap(),
        )
        .unwrap();
        let edges = record.extract_edges(&uri).unwrap();
        bobbin_edge_index::upsert_record_indexes(&h.edges, &h.state.claims, &uri, edges, &record);
        // a cid needs a fetchable record and only r1 is mounted
        if rkey == "r1" {
            h.mount(&repo, "org.tangled.feed.reaction", rkey, body)
                .await;
        }
    }
    h.state
        .identity
        .observe(did("did:plc:nel"), handle("nel.example.com"));

    let source = "org.tangled.feed.reaction:subject";
    let request = |viewer: Option<&str>| {
        let mut body = json!({
            "xrpc": "org.tangled.feed.listComments",
            "params": { "subject": ticket.as_ref() },
            "enrich": [{ "source": source, "type": REACTIONS, "targets": ["items[].uri"] }]
        });
        if let Some(viewer) = viewer {
            body["viewer"] = json!(viewer);
        }
        enrich_request(body)
    };
    let app = router(h.state.clone());

    let (status, body) = json_response(
        app.clone()
            .oneshot(request(Some("did:plc:nel")))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["data"][comment.as_str()][source][REACTIONS],
        json!({ "reactions": [
            {
                "reaction": "👍",
                "count": 2,
                "reactors": ["did:plc:olaren", "did:plc:nel"],
                "viewer": { "uri": "at://did:plc:limpet/org.tangled.feed.reaction/r1", "cid": CID }
            },
            {
                "reaction": "🎉",
                "count": 1,
                "reactors": ["did:plc:nel"],
                "viewer": { "uri": "at://did:plc:limpet/org.tangled.feed.reaction/r3" }
            }
        ] })
    );
    assert_eq!(
        body["data"]["did:plc:nel"][source][MINIDOC]["handle"],
        json!("nel.example.com"),
        "reactor handles land beside the payload"
    );

    let (_, body) = json_response(app.clone().oneshot(request(None)).await.unwrap()).await;
    let reactions = &body["data"][comment.as_str()][source][REACTIONS]["reactions"];
    assert!(reactions[0].get("viewer").is_none(), "{body}");
    assert!(body["data"][ticket.as_str()].is_null(), "{body}");

    let (status, _) = json_response(
        app.oneshot(enrich_request(json!({
            "xrpc": "org.tangled.feed.listComments",
            "params": { "subject": ticket.as_ref() },
            "enrich": [{ "source": "org.tangled.feed.star:subject", "type": REACTIONS }]
        })))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
