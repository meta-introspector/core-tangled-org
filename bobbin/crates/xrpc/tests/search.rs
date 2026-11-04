use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{Coverage, CoverageWatch, EdgeStore, HydrantCursor};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock};
use bobbin_search::ActorIndex;
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_types::identity::IdentitySink;
use bobbin_types::search::{SearchDoc, SearchSink, TicketFacets, ticket_facet_kind};
use bobbin_xrpc::{AppState, router};
use http::{Request, StatusCode};
use jacquard_common::DefaultStr;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::{AtUri, Did, Handle};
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
fn handle(s: &str) -> Handle<DefaultStr> {
    Handle::new_owned(s).unwrap()
}

fn rkey(s: &str) -> Rkey<DefaultStr> {
    Rkey::new_owned(s).unwrap()
}

fn nsid(s: &'static str) -> Nsid<DefaultStr> {
    Nsid::new_static(s).unwrap()
}

fn enc(s: &str) -> String {
    byte_serialize(s.as_bytes()).collect()
}

struct Harness {
    server: MockServer,
    coverage: Arc<CoverageWatch>,
    search: Arc<SearchIndex>,
    actors: Arc<ActorIndex>,
    state: AppState,
}

impl Harness {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let coverage = Arc::new(CoverageWatch::new());
        let search = Arc::new(
            SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap(),
        );
        let state = AppState::new(
            Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
            SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap(),
            Arc::new(EdgeStore::new(RuntimeHasher::default())),
            coverage.clone(),
            search.clone() as Arc<dyn SearchReader>,
            Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
            Arc::new(bobbin_xrpc::default_directory()),
        );
        let actors = Arc::new(ActorIndex::new());
        let state = state.with_actors(actors.clone());
        Self {
            server,
            coverage,
            search,
            actors,
            state,
        }
    }

    async fn index_issue(
        &self,
        did: &Did<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
        title: &str,
        body: &str,
    ) {
        self.index_issue_at(did, rkey, title, body, None, None)
            .await;
    }

    async fn index_issue_at(
        &self,
        did: &Did<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
        title: &str,
        body: &str,
        created_at: Option<i64>,
        repo: Option<&Did<DefaultStr>>,
    ) {
        let uri = format!(
            "at://{}/org.tangled.track.ticket/{}",
            did.as_ref(),
            rkey.as_ref()
        );
        self.search
            .upsert(SearchDoc {
                uri: at(&uri),
                nsid: nsid("org.tangled.track.ticket"),
                title: title.to_owned(),
                body: body.to_owned(),
                author: Some(did.clone()),
                created_at,
                repo: repo.cloned(),
                ticket: None,
                repo_text: None,
            })
            .await;
        self.search.flush().await;
        self.mount_issue(did, rkey, title, body).await;
    }

    async fn index_string(
        &self,
        did: &Did<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
        name: &str,
        description: &str,
    ) {
        let uri = format!(
            "at://{}/org.tangled.snippet.string/{}",
            did.as_ref(),
            rkey.as_ref()
        );
        self.search
            .upsert(SearchDoc {
                uri: at(&uri),
                nsid: nsid("org.tangled.snippet.string"),
                title: name.to_owned(),
                body: description.to_owned(),
                author: None,
                created_at: None,
                repo: None,
                ticket: None,
                repo_text: None,
            })
            .await;
        self.search.flush().await;
        self.mount_string(did, rkey, name, description).await;
    }

    async fn mount_issue(
        &self,
        did: &Did<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
        title: &str,
        body: &str,
    ) {
        let uri = format!(
            "at://{}/org.tangled.track.ticket/{}",
            did.as_ref(),
            rkey.as_ref()
        );
        let value = json!({
            "$type": "org.tangled.track.ticket",
            "title": { "$type": "org.tangled.markup.markdown#inline", "text": title },
            "body": { "$type": "org.tangled.markup.markdown", "text": body },
            "state": "open",
            "createdAt": "2026-05-01T00:00:00Z"
        });
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.getRecord"))
            .and(query_param("repo", did.as_ref()))
            .and(query_param("collection", "org.tangled.track.ticket"))
            .and(query_param("rkey", rkey.as_ref()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "uri": uri,
                "cid": CID,
                "value": value,
            })))
            .mount(&self.server)
            .await;
    }

    async fn mount_issue_with_raw_value(
        &self,
        did: &Did<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
        raw_value: &str,
    ) {
        let uri = format!(
            "at://{}/org.tangled.track.ticket/{}",
            did.as_ref(),
            rkey.as_ref()
        );
        let body = format!(r#"{{"uri":"{uri}","cid":"{CID}","value":{raw_value}}}"#,);
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.getRecord"))
            .and(query_param("repo", did.as_ref()))
            .and(query_param("collection", "org.tangled.track.ticket"))
            .and(query_param("rkey", rkey.as_ref()))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "application/json")
                    .set_body_string(body),
            )
            .mount(&self.server)
            .await;
    }

    async fn mount_string(
        &self,
        did: &Did<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
        name: &str,
        description: &str,
    ) {
        let uri = format!(
            "at://{}/org.tangled.snippet.string/{}",
            did.as_ref(),
            rkey.as_ref()
        );
        let value = json!({
            "$type": "org.tangled.snippet.string",
            "snippet": {
                "$type": "org.tangled.snippet.string#textFile",
                "name": name,
                "content": {"$type": "blob", "ref": {"$link": "bafkreifqrrwn3ioqkrquhibb3csu6i3kogd76uk6ktptc7s5exim6rfu6u"}, "mimeType": "text/plain", "size": 12}
            },
            "description": description,
            "createdAt": "2026-05-01T00:00:00Z"
        });
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.getRecord"))
            .and(query_param("repo", did.as_ref()))
            .and(query_param("collection", "org.tangled.snippet.string"))
            .and(query_param("rkey", rkey.as_ref()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "uri": uri,
                "cid": CID,
                "value": value,
            })))
            .mount(&self.server)
            .await;
    }

    fn warming(&self, events: u64, cursor: u64) {
        self.coverage.update(|_| Coverage::Warming {
            events_processed: events,
            last_cursor: HydrantCursor::new(cursor),
        });
    }

    fn promote_ready(&self, events: u64, cursor: u64) {
        self.coverage.update(|_| Coverage::Ready {
            events_processed: events,
            last_cursor: HydrantCursor::new(cursor),
        });
    }
}

const REEF: &str = "did:plc:reef";

struct TicketFixture<'a> {
    rkey: &'a str,
    title: &'a str,
    state: &'a str,
    pull: bool,
    labels: &'a [&'a str],
    created_at: i64,
}

impl Default for TicketFixture<'_> {
    fn default() -> Self {
        Self {
            rkey: "t",
            title: "untitled",
            state: "open",
            pull: false,
            labels: &[],
            created_at: 1_767_225_600,
        }
    }
}

impl Harness {
    /// indexes a ticket and serves its record
    async fn index_ticket(&self, t: TicketFixture<'_>) {
        let repo = did(REEF);
        let uri = format!("at://{REEF}/org.tangled.track.ticket/{}", t.rkey);
        self.search
            .upsert(SearchDoc {
                uri: at(&uri),
                nsid: nsid("org.tangled.track.ticket"),
                title: t.title.to_owned(),
                body: String::new(),
                author: Some(repo.clone()),
                created_at: Some(t.created_at),
                repo: Some(repo),
                ticket: Some(TicketFacets {
                    kind: ticket_facet_kind(t.pull),
                    state: t.state.to_owned(),
                    labels: t.labels.iter().map(|l| (*l).to_owned()).collect(),
                    assignees: Vec::new(),
                }),
                repo_text: None,
            })
            .await;
        self.search.flush().await;
        let created = chrono::DateTime::from_timestamp(t.created_at, 0)
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let mut value = json!({
            "$type": "org.tangled.track.ticket",
            "title": { "$type": "org.tangled.markup.markdown#inline", "text": t.title },
            "state": t.state,
            "tangledLabels": t.labels.iter().map(|k| json!({
                "$type": "org.tangled.label.defs#labelToken", "key": k
            })).collect::<Vec<_>>(),
            "createdAt": created,
        });
        if t.pull {
            value["targetBranch"] = json!("main");
        }
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.getRecord"))
            .and(query_param("repo", REEF))
            .and(query_param("collection", "org.tangled.track.ticket"))
            .and(query_param("rkey", t.rkey))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "uri": uri,
                "cid": CID,
                "value": value,
            })))
            .mount(&self.server)
            .await;
    }

    async fn index_label(&self, rkey: &str, name: &str) {
        self.search
            .upsert(SearchDoc {
                uri: at(&format!("at://{REEF}/org.tangled.label.definition/{rkey}")),
                nsid: nsid("org.tangled.label.definition"),
                title: name.to_owned(),
                body: String::new(),
                author: Some(did(REEF)),
                created_at: Some(1_767_225_600),
                repo: Some(did(REEF)),
                ticket: None,
                repo_text: None,
            })
            .await;
        self.search.flush().await;
    }
}

fn hit_rkeys(page: &Value) -> Vec<String> {
    page["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            h["uri"]
                .as_str()
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap()
                .to_owned()
        })
        .collect()
}

fn search_request(extras: &[(&str, &str)]) -> Request<Body> {
    let qs = extras
        .iter()
        .map(|(k, v)| format!("{k}={}", enc(v)))
        .collect::<Vec<_>>()
        .join("&");
    Request::builder()
        .uri(format!("/xrpc/org.tangled.search.query?{qs}"))
        .body(Body::empty())
        .unwrap()
}

fn typeahead_request(extras: &[(&str, &str)]) -> Request<Body> {
    let qs = extras
        .iter()
        .map(|(k, v)| format!("{k}={}", enc(v)))
        .collect::<Vec<_>>()
        .join("&");
    Request::builder()
        .uri(format!(
            "/xrpc/org.tangled.actor.searchActorsTypeahead?{qs}",
        ))
        .body(Body::empty())
        .unwrap()
}

async fn json_response(resp: axum::response::Response) -> (StatusCode, Value) {
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    let parsed: Value = serde_json::from_slice(&bytes).expect("JSON body");
    (status, parsed)
}

#[tokio::test]
async fn empty_query_returns_no_hits() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(search_request(&[("q", "barnacle")]))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["hits"], json!([]));
    assert!(body.get("cursor").is_none());
}

#[tokio::test]
async fn indexed_issue_hydrates_typed_value() {
    let h = Harness::new().await;
    h.index_issue(
        &did("did:plc:nel"),
        &rkey("abcabcabcabcz"),
        "barnacle pagination overflow",
        "scrolling resets when the cursor wraps",
    )
    .await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(search_request(&[("q", "barnacle")]))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    let hits = body["hits"].as_array().expect("hits array");
    assert_eq!(hits.len(), 1);
    assert_eq!(
        hits[0]["uri"].as_str().unwrap(),
        "at://did:plc:nel/org.tangled.track.ticket/abcabcabcabcz",
    );
    assert_eq!(hits[0]["nsid"], json!("org.tangled.track.ticket"));
    assert_eq!(hits[0]["cid"], CID);
    assert_eq!(
        hits[0]["value"]["$type"],
        json!("org.tangled.track.ticket"),
        "hit value is typed via SearchableRecord serialization",
    );
    assert_eq!(
        hits[0]["value"]["title"]["text"],
        json!("barnacle pagination overflow"),
    );
    assert!(hits[0]["score"].as_f64().unwrap() > 0.0);
}

#[tokio::test]
async fn nsid_filter_narrows_to_single_collection() {
    let h = Harness::new().await;
    h.index_issue(
        &did("did:plc:nel"),
        &rkey("i1"),
        "anemone tide",
        "high water",
    )
    .await;
    h.index_string(
        &did("did:plc:teq"),
        &rkey("k1"),
        "anemone.md",
        "anemone notes",
    )
    .await;
    let app = router(h.state.clone());
    let resp = app
        .clone()
        .oneshot(search_request(&[
            ("q", "anemone"),
            ("nsid", "org.tangled.snippet.string"),
        ]))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    let hits = body["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["nsid"], json!("org.tangled.snippet.string"));
    assert_eq!(
        hits[0]["value"]["$type"],
        json!("org.tangled.snippet.string")
    );
    assert_eq!(hits[0]["value"]["snippet"]["name"], json!("anemone.md"));
}

#[tokio::test]
async fn hit_set_stable_across_coverage_promotion() {
    let h = Harness::new().await;
    h.index_issue(
        &did("did:plc:nel"),
        &rkey("i1"),
        "limpet survey",
        "tidal pools",
    )
    .await;
    let app = router(h.state.clone());
    h.warming(3, 5);
    let (_, before) = json_response(
        app.clone()
            .oneshot(search_request(&[("q", "limpet")]))
            .await
            .unwrap(),
    )
    .await;
    let before_hits = before["hits"].as_array().unwrap().clone();
    assert_eq!(before_hits.len(), 1);

    h.promote_ready(9, 11);
    let (_, after) = json_response(
        app.oneshot(search_request(&[("q", "limpet")]))
            .await
            .unwrap(),
    )
    .await;
    let after_hits = after["hits"].as_array().unwrap();
    assert_eq!(after_hits.len(), before_hits.len());
    assert_eq!(after_hits[0]["uri"], before_hits[0]["uri"]);
}

#[tokio::test]
async fn pagination_offset_matches_cursor_walk() {
    let h = Harness::new().await;
    let names = ["nel", "olaren", "teq", "lyna", "bailey"];
    for (i, owner) in names.iter().enumerate() {
        h.index_issue(
            &did(&format!("did:plc:{owner}")),
            &rkey(&format!("r{i}")),
            "anemone tides",
            "shell",
        )
        .await;
    }
    let app = router(h.state.clone());

    let mut walked: Vec<String> = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut params = vec![("q", "anemone"), ("limit", "2")];
        if let Some(c) = &cursor {
            params.push(("cursor", c));
        }
        let (_, page) =
            json_response(app.clone().oneshot(search_request(&params)).await.unwrap()).await;
        walked.extend(
            page["hits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|hit| hit["uri"].as_str().unwrap().to_owned()),
        );
        cursor = page["cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(walked.len(), names.len());

    let (_, page) = json_response(
        app.clone()
            .oneshot(search_request(&[
                ("q", "anemone"),
                ("limit", "2"),
                ("offset", "2"),
            ]))
            .await
            .unwrap(),
    )
    .await;
    let slice: Vec<&str> = page["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["uri"].as_str().unwrap())
        .collect();
    assert_eq!(slice, walked[2..4].to_vec(), "offset page matches walk");

    let resp = app
        .oneshot(search_request(&[
            ("q", "anemone"),
            ("cursor", "deadbeef0"),
            ("offset", "1"),
        ]))
        .await
        .unwrap();
    let (status, _) = json_response(resp).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn pagination_round_trips_via_cursor() {
    let h = Harness::new().await;
    let names = ["nel", "olaren", "teq", "lyna", "bailey"];
    for (i, owner) in names.iter().enumerate() {
        h.index_issue(
            &did(&format!("did:plc:{owner}")),
            &rkey(&format!("r{i}")),
            "anemone tides",
            "shell",
        )
        .await;
    }
    let app = router(h.state.clone());
    let (_, page1) = json_response(
        app.clone()
            .oneshot(search_request(&[("q", "anemone"), ("limit", "2")]))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(page1["hits"].as_array().unwrap().len(), 2);
    let cursor = page1["cursor"].as_str().expect("more pages").to_owned();

    let (_, page2) = json_response(
        app.clone()
            .oneshot(search_request(&[
                ("q", "anemone"),
                ("limit", "2"),
                ("cursor", &cursor),
            ]))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(page2["hits"].as_array().unwrap().len(), 2);
    let cursor2 = page2["cursor"].as_str().expect("more pages").to_owned();

    let (_, page3) = json_response(
        app.oneshot(search_request(&[
            ("q", "anemone"),
            ("limit", "2"),
            ("cursor", &cursor2),
        ]))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(page3["hits"].as_array().unwrap().len(), 1);
    assert!(page3.get("cursor").is_none());
}

#[tokio::test]
async fn empty_q_returns_400() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app.oneshot(search_request(&[("q", "   ")])).await.unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("InvalidRequest"));
}

#[tokio::test]
async fn invalid_cursor_returns_400() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(search_request(&[("q", "anything"), ("cursor", "not-hex")]))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("InvalidRequest"));
}

#[tokio::test]
async fn invalid_nsid_returns_400() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(search_request(&[
            ("q", "anything"),
            ("nsid", "not a real nsid"),
        ]))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("InvalidRequest"));
}

#[tokio::test]
async fn tombstoned_hit_silently_dropped_from_results() {
    let h = Harness::new().await;
    h.search
        .upsert(SearchDoc {
            uri: at("at://did:plc:nel/org.tangled.track.ticket/i1"),
            nsid: nsid("org.tangled.track.ticket"),
            title: "kelp".to_owned(),
            body: "ocean".to_owned(),
            author: None,
            created_at: None,
            repo: None,
            ticket: None,
            repo_text: None,
        })
        .await;
    h.search.flush().await;
    h.index_issue(
        &did("did:plc:teq"),
        &rkey("i2"),
        "kelp survives",
        "still here",
    )
    .await;
    let app = router(h.state.clone());
    let resp = app.oneshot(search_request(&[("q", "kelp")])).await.unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    let hits = body["hits"].as_array().expect("hits array");
    assert_eq!(hits.len(), 1, "tombstoned hit dropped, sibling kept");
    assert_eq!(
        hits[0]["uri"].as_str().unwrap(),
        "at://did:plc:teq/org.tangled.track.ticket/i2",
    );
}

#[tokio::test]
async fn upstream_5xx_during_hydration_drops_only_that_hit() {
    let h = Harness::new().await;
    h.index_issue(
        &did("did:plc:nel"),
        &rkey("i1"),
        "kelp survey",
        "still here",
    )
    .await;
    h.search
        .upsert(SearchDoc {
            uri: at("at://did:plc:teq/org.tangled.track.ticket/i2"),
            nsid: nsid("org.tangled.track.ticket"),
            title: "kelp drift".to_owned(),
            body: "upstream is flaky".to_owned(),
            author: Some(did("did:plc:teq")),
            created_at: None,
            repo: None,
            ticket: None,
            repo_text: None,
        })
        .await;
    h.search.flush().await;
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.getRecord"))
        .and(query_param("repo", "did:plc:teq"))
        .and(query_param("collection", "org.tangled.track.ticket"))
        .and(query_param("rkey", "i2"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&h.server)
        .await;
    let app = router(h.state.clone());
    let resp = app.oneshot(search_request(&[("q", "kelp")])).await.unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    let hits = body["hits"].as_array().expect("hits array");
    assert_eq!(hits.len(), 1, "flaky hit dropped, healthy sibling kept");
    assert_eq!(
        hits[0]["uri"].as_str().unwrap(),
        "at://did:plc:nel/org.tangled.track.ticket/i1",
    );
}

#[tokio::test]
async fn second_query_short_circuits_via_lru_without_re_querying_slingshot() {
    let h = Harness::new().await;
    h.search
        .upsert(SearchDoc {
            uri: at("at://did:plc:nel/org.tangled.track.ticket/i1"),
            nsid: nsid("org.tangled.track.ticket"),
            title: "kelp".to_owned(),
            body: "ocean".to_owned(),
            author: None,
            created_at: None,
            repo: None,
            ticket: None,
            repo_text: None,
        })
        .await;
    h.search.flush().await;
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.getRecord"))
        .and(query_param("repo", "did:plc:nel"))
        .and(query_param("collection", "org.tangled.track.ticket"))
        .and(query_param("rkey", "i1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "uri": "at://did:plc:nel/org.tangled.track.ticket/i1",
            "cid": CID,
            "value": {
                "$type": "org.tangled.track.ticket",
                "title": { "$type": "org.tangled.markup.markdown#inline", "text": "kelp" },
                "body": { "$type": "org.tangled.markup.markdown", "text": "ocean" },
                "state": "open",
                "createdAt": "2026-05-01T00:00:00Z"
            }
        })))
        .expect(1)
        .mount(&h.server)
        .await;
    let app = router(h.state.clone());
    let first = app
        .clone()
        .oneshot(search_request(&[("q", "kelp")]))
        .await
        .unwrap();
    let _ = json_response(first).await;
    let second = app.oneshot(search_request(&[("q", "kelp")])).await.unwrap();
    let _ = json_response(second).await;
}

#[tokio::test]
async fn author_filter_narrows_to_matching_did() {
    let h = Harness::new().await;
    h.index_issue(&did("did:plc:nel"), &rkey("i1"), "kelp tide", "")
        .await;
    h.index_issue(&did("did:plc:teq"), &rkey("i2"), "kelp wave", "")
        .await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(search_request(&[("q", "kelp"), ("author", "did:plc:nel")]))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    let hits = body["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert!(
        hits[0]["uri"]
            .as_str()
            .unwrap()
            .starts_with("at://did:plc:nel/")
    );
}

#[tokio::test]
async fn since_until_window_filters_by_created_at() {
    let h = Harness::new().await;
    let early = 1_700_000_000;
    let mid = 1_750_000_000;
    let late = 1_800_000_000;
    h.index_issue_at(
        &did("did:plc:nel"),
        &rkey("i1"),
        "kelp early",
        "",
        Some(early),
        None,
    )
    .await;
    h.index_issue_at(
        &did("did:plc:nel"),
        &rkey("i2"),
        "kelp mid",
        "",
        Some(mid),
        None,
    )
    .await;
    h.index_issue_at(
        &did("did:plc:nel"),
        &rkey("i3"),
        "kelp late",
        "",
        Some(late),
        None,
    )
    .await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(search_request(&[
            ("q", "kelp"),
            ("since", "2025-01-01T00:00:00Z"),
            ("until", "2027-01-01T00:00:00Z"),
        ]))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    let hits = body["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1, "only the mid record falls in [2025, 2027)");
    assert_eq!(
        hits[0]["uri"].as_str().unwrap(),
        "at://did:plc:nel/org.tangled.track.ticket/i2"
    );
}

#[tokio::test]
async fn repo_filter_scopes_to_owning_repo() {
    let h = Harness::new().await;
    let abalone = did("did:plc:abalone");
    let limpet = did("did:plc:limpet");
    h.index_issue_at(
        &did("did:plc:nel"),
        &rkey("i1"),
        "kelp one",
        "",
        None,
        Some(&abalone),
    )
    .await;
    h.index_issue_at(
        &did("did:plc:teq"),
        &rkey("i2"),
        "kelp two",
        "",
        None,
        Some(&limpet),
    )
    .await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(search_request(&[("q", "kelp"), ("repo", abalone.as_ref())]))
        .await
        .unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    let hits = body["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(
        hits[0]["uri"].as_str().unwrap(),
        "at://did:plc:nel/org.tangled.track.ticket/i1"
    );
}

#[tokio::test]
async fn invalid_author_did_returns_400() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(search_request(&[("q", "kelp"), ("author", "not-a-did")]))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn invalid_since_returns_400() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(search_request(&[("q", "kelp"), ("since", "yesterday")]))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn since_after_until_returns_400() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let resp = app
        .oneshot(search_request(&[
            ("q", "kelp"),
            ("since", "2027-01-01T00:00:00Z"),
            ("until", "2025-01-01T00:00:00Z"),
        ]))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn search_recovers_hit_with_duplicate_dollar_type() {
    let h = Harness::new().await;
    let owner = did("did:plc:nel");
    let key = rkey("dupezzzzzzzzz");
    h.search
        .upsert(SearchDoc {
            uri: at(&format!(
                "at://{}/org.tangled.track.ticket/{}",
                owner.as_ref(),
                key.as_ref()
            )),
            nsid: nsid("org.tangled.track.ticket"),
            title: "meow regression".to_owned(),
            body: "dup type field at end of object".to_owned(),
            author: Some(owner.clone()),
            created_at: None,
            repo: None,
            ticket: None,
            repo_text: None,
        })
        .await;
    h.search.flush().await;
    let raw = r#"{"$type":"org.tangled.track.ticket","title":{"text":"meow regression"},"state":"open","createdAt":"2026-05-01T00:00:00Z","$type":"org.tangled.track.ticket"}"#;
    h.mount_issue_with_raw_value(&owner, &key, raw).await;
    let app = router(h.state.clone());
    let resp = app.oneshot(search_request(&[("q", "meow")])).await.unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    let hits = body["hits"].as_array().expect("hits array");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["value"]["title"]["text"], json!("meow regression"));
}

#[tokio::test]
async fn search_drops_undecodable_hit_and_returns_others() {
    let h = Harness::new().await;
    let good_owner = did("did:plc:nel");
    let good_key = rkey("goodzzzzzzzzz");
    let bad_owner = did("did:plc:teq");
    let bad_key = rkey("badzzzzzzzzzz");
    h.index_issue(&good_owner, &good_key, "kelp survey", "good body")
        .await;
    h.search
        .upsert(SearchDoc {
            uri: at(&format!(
                "at://{}/org.tangled.track.ticket/{}",
                bad_owner.as_ref(),
                bad_key.as_ref()
            )),
            nsid: nsid("org.tangled.track.ticket"),
            title: "kelp drift".to_owned(),
            body: "missing required fields".to_owned(),
            author: Some(bad_owner.clone()),
            created_at: None,
            repo: None,
            ticket: None,
            repo_text: None,
        })
        .await;
    h.search.flush().await;
    let unrecoverable = r#"{"$type":"org.tangled.track.ticket"}"#;
    h.mount_issue_with_raw_value(&bad_owner, &bad_key, unrecoverable)
        .await;
    let app = router(h.state.clone());
    let resp = app.oneshot(search_request(&[("q", "kelp")])).await.unwrap();
    let (status, body) = json_response(resp).await;
    assert_eq!(status, StatusCode::OK);
    let hits = body["hits"].as_array().expect("hits array");
    assert_eq!(hits.len(), 1);
    assert_eq!(
        hits[0]["uri"].as_str().unwrap(),
        format!(
            "at://{}/org.tangled.track.ticket/{}",
            good_owner.as_ref(),
            good_key.as_ref()
        ),
    );
}

#[tokio::test]
async fn actor_typeahead_matches_handles_without_hydration() {
    let h = Harness::new().await;
    for (owner, hdl) in [
        ("did:plc:dawn", "dawn.example.com"),
        ("did:plc:fawn", "fawn.example.com"),
    ] {
        h.actors.identity_changed(&did(owner), None, &handle(hdl));
    }
    h.search
        .upsert(SearchDoc {
            uri: at("at://did:plc:issue/org.tangled.track.ticket/i1"),
            nsid: nsid("org.tangled.track.ticket"),
            title: "dawn breaks search".to_owned(),
            body: String::new(),
            author: Some(did("did:plc:issue")),
            created_at: None,
            repo: None,
            ticket: None,
            repo_text: None,
        })
        .await;
    h.search.flush().await;

    let app = router(h.state.clone());
    let response = app
        .oneshot(typeahead_request(&[("q", "@DAWN")]))
        .await
        .unwrap();
    let (status, body) = json_response(response).await;
    assert_eq!(status, StatusCode::OK);
    let actors = body["actors"].as_array().expect("actors array");
    assert_eq!(actors.len(), 2, "profile nsid filter excludes issue");
    assert_eq!(
        actors[0],
        json!({
            "uri": "at://did:plc:dawn/org.tangled.actor.profile/self",
            "did": "did:plc:dawn",
            "handle": "dawn.example.com",
        }),
        "exact prefix ranks before typo match",
    );
    assert_eq!(actors[1]["did"], json!("did:plc:fawn"));
    assert_eq!(
        actors[1]["uri"],
        json!("at://did:plc:fawn/org.tangled.actor.profile/self")
    );
    assert_eq!(actors[1]["handle"], json!("fawn.example.com"));
}

#[tokio::test]
async fn actor_typeahead_handles_typos_and_rejects_invalid_bounds() {
    let h = Harness::new().await;
    h.actors
        .identity_changed(&did("did:plc:dawn"), None, &handle("dawn.example.com"));
    let app = router(h.state.clone());

    let response = app
        .clone()
        .oneshot(typeahead_request(&[("q", "dwn")]))
        .await
        .unwrap();
    let (status, body) = json_response(response).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["actors"].as_array().unwrap().len(), 1);
    assert_eq!(body["actors"][0]["handle"], json!("dawn.example.com"));

    for params in [
        [("q", "   "), ("limit", "10")],
        [("q", "dawn"), ("limit", "0")],
        [("q", "dawn"), ("limit", "101")],
    ] {
        let response = app
            .clone()
            .oneshot(typeahead_request(&params))
            .await
            .unwrap();
        let (status, body) = json_response(response).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"], json!("InvalidRequest"));
    }
}

#[tokio::test]
async fn actor_typeahead_handles_rename_and_removal() {
    let h = Harness::new().await;
    let dawn = did("did:plc:dawn");
    let old_hdl = handle("dawn.example.com");
    let new_hdl = handle("dawn-renamed.example.com");
    let fawn = did("did:plc:fawn");
    let fawn_hdl = handle("fawn.example.com");

    h.actors.identity_changed(&dawn, None, &old_hdl);
    h.actors.identity_changed(&fawn, None, &fawn_hdl);

    h.actors.identity_changed(&dawn, Some(&old_hdl), &new_hdl);
    h.actors.identity_removed(&fawn, Some(&fawn_hdl));

    let app = router(h.state.clone());

    let response = app
        .clone()
        .oneshot(typeahead_request(&[("q", "dawn-renamed")]))
        .await
        .unwrap();
    let (status, body) = json_response(response).await;
    assert_eq!(status, StatusCode::OK);
    let actors = body["actors"].as_array().unwrap();
    assert_eq!(actors.len(), 1);
    assert_eq!(actors[0]["handle"], json!("dawn-renamed.example.com"));
    assert_eq!(actors[0]["did"], json!("did:plc:dawn"));
    assert_eq!(
        actors[0]["uri"],
        json!("at://did:plc:dawn/org.tangled.actor.profile/self")
    );

    let response = app
        .oneshot(typeahead_request(&[("q", "fawn")]))
        .await
        .unwrap();
    let (status, body) = json_response(response).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body["actors"]
            .as_array()
            .unwrap()
            .iter()
            .all(|actor| actor["did"] != json!("did:plc:fawn")),
    );
}

async fn seed_reef(h: &Harness) {
    h.index_label("3lbug", "bug").await;
    h.index_label("3ldocs", "good first issue").await;
    for t in [
        TicketFixture {
            rkey: "open-bug",
            title: "kelp crash on save",
            labels: &["3lbug"],
            created_at: 1_767_225_600 + 5,
            ..TicketFixture::default()
        },
        TicketFixture {
            rkey: "closed-bug",
            title: "kelp crash on load",
            state: "closed",
            labels: &["3lbug", "3ldocs"],
            created_at: 1_767_225_600 + 4,
            ..TicketFixture::default()
        },
        TicketFixture {
            rkey: "merged-pull",
            title: "fix kelp crash",
            state: "completed",
            pull: true,
            labels: &["3ldocs"],
            created_at: 1_767_225_600 + 3,
        },
        TicketFixture {
            rkey: "open-plain",
            title: "squid docs",
            created_at: 1_767_225_600 + 2,
            ..TicketFixture::default()
        },
    ] {
        h.index_ticket(t).await;
    }
}

#[tokio::test]
async fn qualifiers_filter_tickets_and_hits_carry_state() {
    let h = Harness::new().await;
    seed_reef(&h).await;
    let app = router(h.state.clone());
    let (status, page) = json_response(
        app.oneshot(search_request(&[
            ("q", "kelp type:issue is:open,closed label:bug"),
            ("repo", REEF),
        ]))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let mut got = hit_rkeys(&page);
    got.sort();
    assert_eq!(got, vec!["closed-bug", "open-bug"]);
    assert_eq!(page["total"], json!(2));
    for hit in page["hits"].as_array().unwrap() {
        let open = hit["uri"].as_str().unwrap().ends_with("/open-bug");
        assert_eq!(hit["state"], json!(if open { "open" } else { "closed" }));
        assert_eq!(hit["commentCount"], json!(0));
        assert!(
            hit["score"].as_f64().unwrap() > 0.0,
            "free text ranks by relevance"
        );
    }
}

#[tokio::test]
async fn ticket_hits_name_the_original_author() {
    let h = Harness::new().await;
    seed_reef(&h).await;
    h.state.ticket_authors.remember(
        &format!("at://{REEF}/org.tangled.track.ticket/open-bug"),
        did("did:plc:opener"),
    );
    let (status, page) = json_response(
        router(h.state.clone())
            .oneshot(search_request(&[("q", "kelp type:issue"), ("repo", REEF)]))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    for hit in page["hits"].as_array().unwrap() {
        let remembered = hit["uri"].as_str().unwrap().ends_with("/open-bug");
        let want = if remembered { "did:plc:opener" } else { REEF };
        assert_eq!(hit["author"], json!(want), "{hit}");
    }
}

#[tokio::test]
async fn state_qualifier_and_counts_drive_tabs() {
    let h = Harness::new().await;
    seed_reef(&h).await;
    let app = router(h.state.clone());
    let (status, page) = json_response(
        app.oneshot(search_request(&[
            ("q", "kelp is:closed,merged"),
            ("repo", REEF),
        ]))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let mut got = hit_rkeys(&page);
    got.sort();
    assert_eq!(got, vec!["closed-bug", "merged-pull"]);
    assert_eq!(
        page["stateCounts"],
        json!({ "open": 1, "closed": 1, "completed": 1 })
    );
}

#[tokio::test]
async fn kind_param_and_label_negation() {
    let h = Harness::new().await;
    seed_reef(&h).await;
    let app = router(h.state.clone());
    let run = |params: Vec<(&'static str, &'static str)>| {
        let app = app.clone();
        async move {
            let (status, page) =
                json_response(app.oneshot(search_request(&params)).await.unwrap()).await;
            assert_eq!(status, StatusCode::OK, "{page}");
            hit_rkeys(&page)
        }
    };
    assert_eq!(
        run(vec![("repo", REEF), ("kind", "pull")]).await,
        vec!["merged-pull"]
    );
    assert_eq!(
        run(vec![
            ("repo", REEF),
            ("q", "-label:\"good first issue\" type:issue")
        ])
        .await,
        vec!["open-bug", "open-plain"]
    );
    assert_eq!(
        run(vec![
            ("repo", REEF),
            ("label", "bug"),
            ("label", "good first issue")
        ])
        .await,
        vec!["closed-bug"]
    );
    assert_eq!(
        run(vec![("repo", REEF), ("q", "label:nonexistent")]).await,
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn filter_only_listing_walks_keyset_cursor_newest_first() {
    let h = Harness::new().await;
    seed_reef(&h).await;
    let app = router(h.state.clone());
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut params = vec![
            ("repo", REEF),
            ("nsid", "org.tangled.track.ticket"),
            ("limit", "3"),
        ];
        if let Some(c) = &cursor {
            params.push(("cursor", c));
        }
        let (status, page) =
            json_response(app.clone().oneshot(search_request(&params)).await.unwrap()).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["total"], json!(4));
        seen.extend(hit_rkeys(&page));
        cursor = page["cursor"].as_str().map(str::to_owned);
        if let Some(c) = &cursor {
            assert!(c.starts_with('k'), "created sort hands out keyset cursors");
        } else {
            break;
        }
    }
    assert_eq!(
        seen,
        vec!["open-bug", "closed-bug", "merged-pull", "open-plain"]
    );
}

#[tokio::test]
async fn sort_qualifier_overrides_relevance() {
    let h = Harness::new().await;
    seed_reef(&h).await;
    let app = router(h.state.clone());
    let (_, page) = json_response(
        app.oneshot(search_request(&[("q", "kelp sort:oldest"), ("repo", REEF)]))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        hit_rkeys(&page),
        vec!["merged-pull", "closed-bug", "open-bug"]
    );
}

#[tokio::test]
async fn bad_queries_return_invalid_query_with_every_problem() {
    let h = Harness::new().await;
    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.clone()
            .oneshot(search_request(&[
                ("q", "is:nope sort:sideways"),
                ("repo", REEF),
            ]))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("InvalidQuery"));
    let message = body["message"].as_str().unwrap();
    assert!(message.contains("is:nope"), "{message}");
    assert!(message.contains("sort:sideways"), "{message}");

    let (status, body) = json_response(
        app.clone()
            .oneshot(search_request(&[("q", "label:bug")]))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("InvalidQuery"));

    let (status, body) = json_response(
        app.oneshot(search_request(&[("repo", REEF), ("kind", "sideways")]))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("InvalidRequest"));
}

#[tokio::test]
async fn keyset_cursor_with_relevance_sort_is_rejected() {
    let h = Harness::new().await;
    seed_reef(&h).await;
    let app = router(h.state.clone());
    let (_, page) = json_response(
        app.clone()
            .oneshot(search_request(&[("repo", REEF), ("limit", "1")]))
            .await
            .unwrap(),
    )
    .await;
    let cursor = page["cursor"].as_str().unwrap().to_owned();
    let (status, _) = json_response(
        app.oneshot(search_request(&[
            ("q", "kelp"),
            ("repo", REEF),
            ("cursor", &cursor),
        ]))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn author_qualifier_takes_dids_only() {
    let h = Harness::new().await;
    seed_reef(&h).await;
    let app = router(h.state.clone());
    let (status, page) = json_response(
        app.clone()
            .oneshot(search_request(&[
                ("q", "kelp author:did:plc:reef"),
                ("repo", REEF),
            ]))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["total"], json!(3));

    let (status, body) = json_response(
        app.oneshot(search_request(&[
            ("q", "author:reef.tngl.sh"),
            ("repo", REEF),
        ]))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("InvalidQuery"));
}
