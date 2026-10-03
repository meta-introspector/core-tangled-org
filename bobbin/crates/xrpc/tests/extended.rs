use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{CoverageWatch, EdgeStore};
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
const TAG_BYTES: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAA=";
const ARTIFACT_LINK: &str = "bafkreigh2akiscaildc7gnvtklbsfhdgwz72eolmpckbqr5ej26byp3uli";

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
            coverage,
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

    fn add_edge(
        &self,
        kind: &Nsid<DefaultStr>,
        subject: &AtUri<DefaultStr>,
        source: &AtUri<DefaultStr>,
    ) {
        static EDGE_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.edges.add(Edge {
            kind: kind.clone(),
            subject: subj(subject.as_ref()),
            source: source.clone(),
            sort_micros: EDGE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        });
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
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.getRecord"))
            .and(query_param("repo", did.as_ref()))
            .and(query_param("collection", collection.as_ref()))
            .and(query_param("rkey", rkey.as_ref()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "uri": uri,
                "cid": CID,
                "value": value,
            })))
            .mount(&self.server)
            .await;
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

fn label_definition_body(name: &str) -> Value {
    json!({
        "$type": "sh.tangled.label.definition",
        "createdAt": "2026-05-01T00:00:00Z",
        "name": name,
        "scope": ["sh.tangled.repo.issue"],
        "valueType": {"type": "boolean", "format": "any"}
    })
}

fn artifact_body(repo_did: &Did<DefaultStr>, name: &str) -> Value {
    json!({
        "$type": "sh.tangled.repo.artifact",
        "createdAt": "2026-05-01T00:00:00Z",
        "name": name,
        "repoDid": repo_did.as_ref(),
        "tag": {"$bytes": TAG_BYTES},
        "artifact": {
            "$type": "blob",
            "ref": {"$link": ARTIFACT_LINK},
            "mimeType": "application/octet-stream",
            "size": 12
        }
    })
}

fn string_body(name: &str) -> Value {
    json!({
        "$type": "org.tangled.snippet.string",
        "createdAt": "2026-05-01T00:00:00Z",
        "snippet": {
            "$type": "org.tangled.snippet.string#textFile",
            "name": name,
            "content": {"$type": "blob", "ref": {"$link": "bafkreifqrrwn3ioqkrquhibb3csu6i3kogd76uk6ktptc7s5exim6rfu6u"}, "mimeType": "text/plain", "size": 12}
        },
        "description": "test fixture"
    })
}

#[tokio::test]
async fn list_label_definitions_keys_on_owner_did() {
    let h = Harness::new().await;
    let owner = did("did:plc:abalone");
    let rk = rkey("bug");
    let source = at(&format!(
        "at://{}/sh.tangled.label.definition/{}",
        owner.as_ref(),
        rk.as_ref()
    ));
    h.add_edge(
        &nsid("sh.tangled.label.definition"),
        &at(&format!("at://{}", owner.as_ref())),
        &source,
    );
    h.mount(
        &owner,
        &nsid("sh.tangled.label.definition"),
        &rk,
        label_definition_body("bug"),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.label.listDefinitions",
            &format!("at://{}", owner.as_ref()),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["value"]["name"], json!("bug"));
    assert_eq!(
        items[0]["value"]["scope"][0],
        json!("sh.tangled.repo.issue")
    );
}

#[tokio::test]
async fn count_label_definitions_dedupes_per_author() {
    let h = Harness::new().await;
    let owner = did("did:plc:abalone");
    let subject = at(&format!("at://{}", owner.as_ref()));
    h.add_edge(
        &nsid("sh.tangled.label.definition"),
        &subject,
        &at(&format!(
            "at://{}/sh.tangled.label.definition/bug",
            owner.as_ref()
        )),
    );
    h.add_edge(
        &nsid("sh.tangled.label.definition"),
        &subject,
        &at(&format!(
            "at://{}/sh.tangled.label.definition/wontfix",
            owner.as_ref()
        )),
    );

    let app = router(h.state.clone());
    let (_, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.label.countDefinitions",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(body["count"], json!(2));
    assert_eq!(body["distinctAuthors"], json!(1));
}

#[tokio::test]
async fn list_artifacts_keys_on_repo_did() {
    let h = Harness::new().await;
    let repo_did = did("did:plc:abalone");
    let subject = at(&format!("at://{}", repo_did.as_ref()));
    let owner = did("did:plc:nel");
    let rk = rkey("a1");
    h.add_edge(
        &nsid("sh.tangled.repo.artifact"),
        &subject,
        &at(&format!(
            "at://{}/sh.tangled.repo.artifact/{}",
            owner.as_ref(),
            rk.as_ref()
        )),
    );
    h.mount(
        &owner,
        &nsid("sh.tangled.repo.artifact"),
        &rk,
        artifact_body(&repo_did, "out.bin"),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.repo.listArtifacts",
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
    assert_eq!(items[0]["value"]["name"], json!("out.bin"));
    assert_eq!(items[0]["value"]["repoDid"], json!(repo_did.as_ref()));
}

#[tokio::test]
async fn list_strings_keys_on_owner_did() {
    let h = Harness::new().await;
    let owner = did("did:plc:abalone");
    let subject = at(&format!("at://{}", owner.as_ref()));
    let rk = rkey("k1");
    h.add_edge(
        &nsid("org.tangled.snippet.string"),
        &subject,
        &at(&format!(
            "at://{}/org.tangled.snippet.string/{}",
            owner.as_ref(),
            rk.as_ref()
        )),
    );
    h.mount(
        &owner,
        &nsid("org.tangled.snippet.string"),
        &rk,
        string_body("snippet.rs"),
    )
    .await;

    let app = router(h.state.clone());
    let (status, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.string.listStrings",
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
    assert_eq!(items[0]["value"]["snippet"]["name"], json!("snippet.rs"));
}

#[tokio::test]
async fn count_strings_dedupes_per_owner() {
    let h = Harness::new().await;
    let owner = did("did:plc:abalone");
    let subject = at(&format!("at://{}", owner.as_ref()));
    ["k1", "k2", "k3"].iter().for_each(|r| {
        h.add_edge(
            &nsid("org.tangled.snippet.string"),
            &subject,
            &at(&format!(
                "at://{}/org.tangled.snippet.string/{}",
                owner.as_ref(),
                r
            )),
        );
    });

    let app = router(h.state.clone());
    let (_, body) = json_response(
        app.oneshot(list_request(
            "sh.tangled.string.countStrings",
            subject.as_ref(),
            &[],
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(body["count"], json!(3));
    assert_eq!(body["distinctAuthors"], json!(1));
}
