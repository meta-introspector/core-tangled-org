use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, to_bytes};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bobbin_edge_index::{ClaimIndex, CoverageWatch, EdgeStore, upsert_record_indexes};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_space_sync::{Notices, NotifyRegistration, PrivateIndex, ServiceSigner};
use bobbin_types::edges::Record;
use bobbin_xrpc::{AppState, CodeSearch, Cors, Directory, ViewerOrigins, router};
use http::{Request, Response, StatusCode};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::string::AtUri;
use serde_json::{Value, json};
use tower::ServiceExt;
use url::Url;
use wiremock::matchers::method;
use wiremock::{Match, Mock, MockServer, ResponseTemplate};

mod common;
#[path = "private_mirror/leak.rs"]
mod leak;
#[path = "private_mirror/model.rs"]
mod model;
#[path = "private_mirror/sync_model.rs"]
mod sync_model;
use common::{
    TAGGED, now, plc_directory, private_index, put_private, seed_activity, seed_edge, signer,
};

const BOBBIN: &str = "did:web:bobbin.example";
const MIRROR: &str = "did:web:mirror.example";
const OWNER: &str = "did:plc:nel";
const STRANGER: &str = "did:plc:squid";
const PRIVATE: &str = "did:plc:reef";
const PUBLIC: &str = "did:plc:kelp";
const UNKNOWN: &str = "did:plc:nobody";
const HIDDEN: &str = "did:plc:cellar";
/// same byte length as `UNKNOWN` because `snapshot` compares content-length
const UNDECLARED: &str = "did:plc:unseen";
const HELPER: &str = "did:plc:helper";
const PUBLIC_TOO: &str = "did:plc:driftwood";
const PRIVATE_LANGUAGE: &str = "Reefscript";
const LIST_REPOS: &str = "org.tangled.repo.listRepos";
const COUNT_REPOS: &str = "org.tangled.repo.countRepos";
const LIST_COLLABORATORS_BY: &str = "org.tangled.repo.listCollaboratorsBy";
const BRANCHES: &str = "org.tangled.temp.git.listBranches";
const MERGE_BASE: &str = "org.tangled.temp.git.getMergeBase";
const TAGS: &str = "org.tangled.temp.git.listTags";
const SEARCH_CODE: &str = "org.tangled.temp.search.searchCode";
const ARCHIVE: &str = "org.tangled.temp.git.getArchive";
const PRIVATE_READS: &[(&str, &str)] = &[
    ("org.tangled.repo.countIssues", "subject={repo}"),
    ("org.tangled.repo.listIssues", "subject={repo}"),
    ("org.tangled.repo.countPulls", "subject={repo}"),
    ("org.tangled.repo.listPulls", "subject={repo}"),
    ("org.tangled.repo.listCollaborators", "subject={repo}"),
    ("org.tangled.repo.countCollaborators", "subject={repo}"),
    ("org.tangled.repo.countForks", "subject={repo}"),
    ("org.tangled.repo.listForks", "subject={repo}"),
    (
        "org.tangled.temp.notification.listRecipients",
        "subject={repo}",
    ),
    (
        "org.tangled.repo.getRepo",
        "repo=at://{repo}/org.tangled.repo.manifest/self",
    ),
    ("org.tangled.repo.getRepoByRepoDid", "repoDid={repo}"),
    (
        "org.tangled.repo.getRepoByName",
        "owner=did:plc:nel&name={name}",
    ),
    (
        "org.tangled.temp.repo.getRepoByName",
        "owner=did:plc:nel&name={name}",
    ),
    (
        "org.tangled.repo.getRepos",
        "repos=at://{repo}/org.tangled.repo.manifest/self",
    ),
    ("org.tangled.repo.getReposByRepoDids", "dids={repo}"),
    (
        "org.tangled.track.getTicket",
        "uri=at://{repo}/org.tangled.track.ticket/i1",
    ),
    (
        "org.tangled.track.getTicketView",
        "uri=at://{repo}/org.tangled.track.ticket/i1",
    ),
    (
        "org.tangled.track.getTickets",
        "uris=at://{repo}/org.tangled.track.ticket/i1",
    ),
];
const COMMIT: &str = "6f1d3a2b4c5d6e7f8091a2b3c4d5e6f708192a3b";
const MERGE: &str = "sh.tangled.git.mergeCommit";
const DELETE: &str = "org.tangled.temp.git.deleteBranch";
const PUSH: &str = "org.tangled.git.receivePack";
const KNOT: &str = "did:web:knot.oyster.cafe";
const CREATE_VIEWER_TOKEN: &str = "org.tangled.temp.viewer.createToken";
const WEEK: u64 = 7 * 24 * 60 * 60;
const VIEWER_HEADER: &str = "x-tangled-viewer";
const CREATE_SESSION: &str = "org.tangled.temp.viewer.createSession";
const DELETE_SESSION: &str = "org.tangled.temp.viewer.deleteSession";
const WEB: &str = "https://tangled.example";
const HOST_COOKIE: &str = "__Host-tangled.api.viewer";
const DEV: &str = "http://localhost:5173";
const ENRICH: &str = "org.tangled.query.enrichResponse";

/// every read of the private repo, the way its owner asks
fn owner_reads() -> Vec<(&'static str, String)> {
    PRIVATE_READS
        .iter()
        .map(|(route, template)| {
            let query = template.replace("{repo}", PRIVATE);
            (*route, query.replace("{name}", "Shell-Cove"))
        })
        .chain([BRANCHES, TAGS].map(|route| (route, format!("repo={PRIVATE}"))))
        .collect()
}

/// a read run through enrich, with the payloads that look at who the viewer is
fn enriched(route: &str, query: impl IntoIterator<Item = (String, String)>) -> Value {
    let mut params = serde_json::Map::new();
    for (name, value) in query {
        let values = params.entry(name).or_insert_with(|| json!([]));
        values.as_array_mut().unwrap().push(json!(value));
    }
    let (view, star, reaction) = (
        "org.tangled.repo.manifest:.",
        "org.tangled.feed.star:subject",
        "org.tangled.feed.reaction:subject",
    );
    json!({
        "xrpc": route,
        "params": params,
        "enrich": [
            { "source": view, "type": "org.tangled.repo.defs#repoViewBasic" },
            { "source": star, "type": "org.tangled.query.enrichResponse#count" },
            { "source": star, "type": "org.tangled.query.enrichResponse#viewer" },
            { "source": reaction, "type": "org.tangled.query.enrichResponse#count" },
            { "source": reaction, "type": "org.tangled.query.enrichResponse#reactions" },
        ],
        // a claim anyone can make, which lets nobody in
        "viewer": OWNER,
    })
}

fn claims(token: &str) -> Value {
    let payload = token.split('.').nth(1).expect("a jwt has a payload");
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap()
}

async fn public_record(slingshot: &MockServer, uri: &str, value: Value) {
    let parts: Vec<_> = uri.trim_start_matches("at://").split('/').collect();
    Mock::given(method("GET"))
        .and(wiremock::matchers::path("/xrpc/com.atproto.repo.getRecord"))
        .and(wiremock::matchers::query_param("repo", parts[0]))
        .and(wiremock::matchers::query_param("collection", parts[1]))
        .and(wiremock::matchers::query_param("rkey", parts[2]))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "uri": uri, "cid": common::CID, "value": value })),
        )
        .mount(slingshot)
        .await;
}

async fn public_edge(edges: &EdgeStore, slingshot: &MockServer, source: &str, value: Value) {
    let uri = AtUri::<DefaultStr>::new_owned(source).unwrap();
    let record = Record::from_json_value(&uri.collection().unwrap(), value.clone()).unwrap();
    let derived = record.extract_edges(&uri).unwrap();
    upsert_record_indexes(edges, &ClaimIndex::new(), &uri, derived, &record);
    public_record(slingshot, source, value).await;
}

struct Missing;

impl Match for Missing {
    fn matches(&self, request: &wiremock::Request) -> bool {
        request.headers.get("authorization").is_none()
            && request
                .url
                .query_pairs()
                .any(|(_, v)| v.starts_with("did:") && v != PUBLIC)
    }
}

struct World {
    app: axum::Router,
    edges: Arc<EdgeStore>,
    claims: Arc<ClaimIndex>,
    private: Arc<PrivateIndex>,
    km: MockServer,
    owner: ServiceSigner,
    helper: ServiceSigner,
    stranger: ServiceSigner,
    _plc: MockServer,
    slingshot: MockServer,
}

async fn world() -> World {
    world_with(std::convert::identity).await
}

async fn world_with(configure: impl FnOnce(AppState) -> AppState) -> World {
    let (owner, stranger) = (signer(OWNER, 3, None), signer(STRANGER, 4, None));
    let helper = signer(HELPER, 8, None);
    let (plc, directory) = plc_directory(&[&owner, &stranger, &helper]).await;
    let edges = Arc::new(EdgeStore::new(RuntimeHasher::default()));
    seed_edge(&edges, "sh.tangled.repo.source", PRIVATE, "did:plc:forker");
    seed_edge(
        &edges,
        "org.tangled.feed.subscription",
        PRIVATE,
        "did:plc:watcher",
    );
    let slingshot = MockServer::start().await;
    for (rkey, subject) in [
        (
            "3kprivate",
            format!("at://{PRIVATE}/org.tangled.track.ticket/i1"),
        ),
        (
            "3kpublic",
            format!("at://{STRANGER}/org.tangled.snippet.string/3kstr"),
        ),
    ] {
        let reaction = json!({
            "$type": "org.tangled.feed.reaction",
            "subject": { "uri": subject, "cid": common::CID },
            "reaction": "\u{1f440}",
            "createdAt": "2026-11-10T00:00:00Z",
        });
        let source = format!("at://{OWNER}/org.tangled.feed.reaction/{rkey}");
        public_edge(&edges, &slingshot, &source, reaction).await;
    }
    let km = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("cache-control", "public, max-age=31536000, immutable")
                .insert_header("etag", "\"abc\"")
                .set_body_raw(r#"{"tags":[]}"#, "application/json"),
        )
        .mount(&km)
        .await;
    Mock::given(method("POST"))
        .respond_with(|request: &wiremock::Request| {
            match request.url.query_pairs().any(|(k, _)| k == "token") {
                true => ResponseTemplate::new(200).set_body_raw("{}", "application/json"),
                false => ResponseTemplate::new(404).set_body_raw(
                    r#"{"error":"RepoNotFound","message":"repository not found"}"#,
                    "application/json",
                ),
            }
        })
        .mount(&km)
        .await;
    Mock::given(Missing)
        .respond_with(ResponseTemplate::new(404).set_body_raw(
            r#"{"error":"RepoNotFound","message":"repository not found"}"#,
            "application/json",
        ))
        .with_priority(1)
        .mount(&km)
        .await;
    let private = Arc::new(private_index(PRIVATE, OWNER, HELPER));
    seed_activity(&private, PRIVATE, OWNER);
    private.note_space(
        Url::parse("https://knot.oyster.cafe").unwrap(),
        &Did::new_owned(HIDDEN).unwrap(),
        None,
    );
    let claims = Arc::new(ClaimIndex::new());
    let state = state(&km, &slingshot, directory, edges.clone(), private.clone())
        .with_claims(claims.clone());
    World {
        app: router(configure(state)),
        edges,
        claims,
        private,
        km,
        owner,
        helper,
        stranger,
        _plc: plc,
        slingshot,
    }
}

fn state(
    km: &MockServer,
    slingshot: &MockServer,
    directory: Directory,
    edges: Arc<EdgeStore>,
    private: Arc<PrivateIndex>,
) -> AppState {
    let clock = Arc::new(SystemClock::new());
    let mirror = bobbin_knot_proxy::MirrorProxy::new(
        &Url::parse(&km.uri()).unwrap(),
        clock.clone(),
        RuntimeHasher::default(),
    )
    .unwrap();
    let mirror = Arc::new(mirror);
    let authors = bobbin_knot_proxy::TicketAuthors::new(
        Some(mirror.clone()),
        clock.clone(),
        RuntimeHasher::default(),
        bobbin_knot_proxy::FillConfig::default(),
    );
    let (notices, _inbox) = Notices::channel(1, Arc::clone(&private));
    let bobbin = Arc::new(signer(BOBBIN, 5, None));
    let registration =
        NotifyRegistration::new(Url::parse("https://bobbin.example").unwrap(), &bobbin);
    AppState::new(
        Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
        SlingshotClient::with_default_http(Url::parse(&slingshot.uri()).unwrap()).unwrap(),
        edges,
        Arc::new(CoverageWatch::new()),
        Arc::new(SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, clock).unwrap())
            as Arc<dyn SearchReader>,
        Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
        Arc::new(directory),
    )
    .with_service_did(Did::new_owned(BOBBIN).unwrap())
    .with_private(private.reader())
    .with_signer(Some(bobbin))
    .with_mirror(Some(mirror))
    .with_ticket_authors(authors)
    .with_mirror_notices(
        Did::new_owned(MIRROR).unwrap(),
        Arc::new(registration),
        notices,
    )
    .with_cors(Cors::Any)
    .with_viewer_origins(ViewerOrigins::parse_env(&format!("{WEB},{DEV}")).unwrap())
}

impl World {
    async fn get(
        &self,
        method: &str,
        query: &str,
        viewer: Option<&ServiceSigner>,
    ) -> Response<Body> {
        let token = viewer.map(|viewer| viewer_token(viewer, BOBBIN, method));
        self.bearing(method, query, token.as_deref()).await
    }

    async fn bearing(&self, method: &str, query: &str, token: Option<&str>) -> Response<Body> {
        let mut request = Request::get(format!("/xrpc/{method}?{query}"));
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        self.app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    async fn viewing(&self, method: &str, query: &str, headers: &[(&str, &str)]) -> Response<Body> {
        let mut request = Request::get(format!("/xrpc/{method}?{query}"));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::empty()).unwrap();
        self.app.clone().oneshot(request).await.unwrap()
    }

    async fn enriching(
        &self,
        route: &str,
        query: &str,
        headers: &[(&str, &str)],
    ) -> Response<Body> {
        let query = url::form_urlencoded::parse(query.as_bytes()).into_owned();
        self.enrich_request(enriched(route, query), headers).await
    }

    async fn enrich_request(&self, input: Value, headers: &[(&str, &str)]) -> Response<Body> {
        let mut request =
            Request::post(format!("/xrpc/{ENRICH}")).header("content-type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let body = Body::from(input.to_string());
        self.app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn minted(&self, viewer: &ServiceSigner) -> String {
        let mint = viewer_token(viewer, BOBBIN, CREATE_VIEWER_TOKEN);
        let response = self.post(CREATE_VIEWER_TOKEN, "", "", Some(&mint)).await;
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        body["token"].as_str().unwrap().to_owned()
    }

    async fn session(
        &self,
        method: &str,
        origin: Option<&str>,
        push: Option<&str>,
    ) -> Response<Body> {
        let mut request = Request::post(format!("/xrpc/{method}"));
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        if let Some(push) = push {
            request = request.header("authorization", format!("Bearer {push}"));
        }
        let request = request.body(Body::empty()).unwrap();
        self.app.clone().oneshot(request).await.unwrap()
    }

    async fn post(
        &self,
        method: &str,
        query: &str,
        body: &str,
        push: Option<&str>,
    ) -> Response<Body> {
        let mut request = Request::post(format!("/xrpc/{method}?{query}"))
            .header("content-type", "application/json");
        if let Some(push) = push {
            request = request.header("authorization", format!("Bearer {push}"));
        }
        self.app
            .clone()
            .oneshot(request.body(Body::from(body.to_owned())).unwrap())
            .await
            .unwrap()
    }

    async fn asked(&self) -> Vec<wiremock::Request> {
        self.km.received_requests().await.unwrap()
    }
}

fn mirror_token(request: &wiremock::Request) -> Option<String> {
    request.headers.get("authorization").map(|value| {
        value
            .to_str()
            .unwrap()
            .strip_prefix("Bearer ")
            .unwrap()
            .to_owned()
    })
}

#[tokio::test]
async fn exported_request_logs_label_repo_visibility() {
    use opentelemetry::logs::AnyValue;
    use opentelemetry_appender_tracing::layer::{
        OpenTelemetryTracingBridge, TracingSpanAttributes,
    };
    use opentelemetry_sdk::logs::{InMemoryLogExporter, SdkLoggerProvider};
    use tracing_subscriber::filter::dynamic_filter_fn;
    use tracing_subscriber::prelude::*;

    let w = world().await;
    common::claim_in(&w.claims, PUBLIC, OWNER, "kelp");
    let exporter = InMemoryLogExporter::default();
    let provider = SdkLoggerProvider::builder()
        .with_log_processor(bobbin_runtime::visibility::UnknownLogVisibility)
        .with_simple_exporter(exporter.clone())
        .build();
    tokio::task_local! { static CAPTURE: (); }
    let layer = OpenTelemetryTracingBridge::builder(&provider)
        .with_tracing_span_attributes(TracingSpanAttributes::all())
        .build()
        .with_filter(dynamic_filter_fn(|_, _| CAPTURE.try_with(|_| ()).is_ok()));
    tracing::subscriber::set_global_default(tracing_subscriber::registry().with(layer)).unwrap();
    let mut seen = Vec::new();
    for (repo, expected, status) in [
        (PRIVATE, "private", StatusCode::OK),
        (PUBLIC, "public", StatusCode::OK),
        (UNKNOWN, "unknown", StatusCode::NOT_FOUND),
    ] {
        let response = CAPTURE
            .scope((), w.get(BRANCHES, &format!("repo={repo}"), Some(&w.owner)))
            .await;
        assert_eq!(response.status(), status);
        let logs = exporter.get_emitted_logs().unwrap();
        let completed = logs
            .iter()
            .find(|log| log.record.body() == Some(&AnyValue::from("request completed")))
            .expect("request completion exported");
        let tags: Vec<_> = completed
            .record
            .attributes_iter()
            .filter_map(|(key, value)| {
                (key.as_str() == "tangled.visibility").then_some(value.clone())
            })
            .collect();
        seen.push((repo, tags, [AnyValue::from(expected)]));
        exporter.reset();
    }
    assert!(
        seen.iter().all(|(_, got, expected)| got == expected),
        "{seen:?}"
    );
}

#[tokio::test]
async fn a_public_repo_is_forwarded_without_a_token_and_keeps_the_mirror_headers() {
    let w = world().await;
    let response = w
        .get(BRANCHES, &format!("repo={PUBLIC}"), Some(&w.owner))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["cache-control"],
        "public, max-age=31536000, immutable"
    );
    assert!(mirror_token(&w.asked().await[0]).is_none());
}

#[tokio::test]
async fn the_compare_routes_are_guarded_by_every_repo_they_name() {
    let w = world().await;
    let diff = "sh.tangled.git.temp2.getDiff";
    let merge_check = "sh.tangled.git.temp2.mergeCheck";
    let queries = [
        (
            MERGE_BASE,
            format!("repos={PRIVATE}&repos={PUBLIC}&base=a&head=b"),
            false,
        ),
        (
            MERGE_BASE,
            format!("repos={PUBLIC}&repos={PRIVATE}&base=a&head=b"),
            false,
        ),
        (
            diff,
            format!("baseRepo={PUBLIC}&baseCommit=a&headRepo={PRIVATE}&headCommit=b"),
            false,
        ),
        (
            merge_check,
            format!("targetRepo={PRIVATE}&targetCommit=a&sourceRepo={PUBLIC}&sourceCommit=b"),
            false,
        ),
        (
            MERGE_BASE,
            format!("repos={PRIVATE}&repos={PRIVATE}&base=a&head=b"),
            true,
        ),
        (
            diff,
            format!("baseRepo={PRIVATE}&baseCommit=a&headRepo={PRIVATE}&headCommit=b"),
            true,
        ),
    ];
    for (method, query, one_repo) in &queries {
        let response = w.get(method, query, Some(&w.owner)).await;
        let expected = if *one_repo {
            StatusCode::OK
        } else {
            StatusCode::NOT_FOUND
        };
        assert_eq!(response.status(), expected, "{query}");
        assert_eq!(response.headers()["cache-control"], "no-store", "{query}");
    }
    let asked = w.asked().await;
    assert_eq!(asked.len(), queries.len());
    for (request, (_, _, one_repo)) in asked.iter().zip(&queries) {
        let token = mirror_token(request);
        assert_eq!(token.is_some(), *one_repo, "{request:?}");
        if let Some(token) = token {
            assert_eq!(claims(&token)["repos"], serde_json::json!([PRIVATE]));
        }
    }
}

async fn snapshot(
    response: Response<Body>,
    repo: &str,
) -> (StatusCode, Vec<(String, String)>, String) {
    let mask = |text: &str| {
        text.replace(repo, "<repo>")
            .replace(&repo.replace(':', "%3A"), "<repo>")
    };
    let status = response.status();
    let mut headers: Vec<_> = response
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), mask(v.to_str().unwrap())))
        .collect();
    headers.sort();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, headers, mask(std::str::from_utf8(&body).unwrap()))
}

#[tokio::test]
async fn resolves_actors_without_revealing_hidden_repos() {
    use bobbin_resolver::{HydrantClient, IdentityResolver};
    use bobbin_runtime::ReqwestHttp;
    use wiremock::matchers::{path, query_param};

    const ROUTE: &str = "org.tangled.temp.identity.resolveActor";
    const WEB_REPO: &str = "did:web:unindexed-knot.example:repo";
    const HANDLELESS: &str = "did:plc:handleless";
    const UNCLASSIFIED: &str = "did:plc:unclassified";
    let hydrant = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .with_priority(100)
        .mount(&hydrant)
        .await;
    let hydrant_url = Url::parse(&hydrant.uri()).unwrap();
    let w = world_with(|state| {
        let hydrant =
            HydrantClient::new(hydrant_url, ReqwestHttp::shared(reqwest::Client::new())).unwrap();
        let identity = IdentityResolver::with_slingshot(
            state.slingshot.clone(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
        )
        .with_hydrant(hydrant);
        state.with_identity(Arc::new(identity))
    })
    .await;

    for (identifier, did, handle, pds, is_repo) in [
        ("nel.test", OWNER, "nel.test", "https://pds.example", false),
        (OWNER, OWNER, "nel.test", "https://pds.example", false),
        (
            HANDLELESS,
            HANDLELESS,
            "handle.invalid",
            "https://pds.example",
            false,
        ),
        (
            UNCLASSIFIED,
            UNCLASSIFIED,
            "handle.invalid",
            "https://pds.example",
            false,
        ),
        (
            PRIVATE,
            PRIVATE,
            "handle.invalid",
            "https://knot.example",
            true,
        ),
        (
            PUBLIC,
            PUBLIC,
            "handle.invalid",
            "https://knot.example",
            true,
        ),
        (
            WEB_REPO,
            WEB_REPO,
            "handle.invalid",
            "https://knot.example",
            true,
        ),
    ] {
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", identifier))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"did": did, "handle": handle, "pds": pds})),
            )
            .mount(&w.slingshot)
            .await;
        if identifier != did || matches!(did, OWNER | UNCLASSIFIED) {
            continue;
        }
        let mut services = vec![json!({"id": "#atproto_pds", "serviceEndpoint": pds})];
        if is_repo {
            services.push(json!({"id": format!("{did}#tangled_knot"), "serviceEndpoint": pds}));
        }
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.describeRepo"))
            .and(query_param("repo", did))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"didDoc": {"id": did, "service": services}})),
            )
            .mount(&hydrant)
            .await;
    }
    common::claim_in(&w.claims, PUBLIC, OWNER, "public-repo");
    let public_uri = format!("at://{PUBLIC}/org.tangled.repo.manifest/self");
    public_record(
        &w.slingshot,
        &public_uri,
        json!({
            "$type": "org.tangled.repo.manifest",
            "declaration": {"owner": OWNER, "name": "public-repo"},
            "createdAt": "2026-11-10T00:00:00Z"
        }),
    )
    .await;

    for (identifier, did) in [
        ("nel.test", OWNER),
        (OWNER, OWNER),
        (HANDLELESS, HANDLELESS),
    ] {
        let answer = snapshot(
            w.get(ROUTE, &format!("identifier={identifier}"), None)
                .await,
            UNKNOWN,
        )
        .await;
        assert_eq!(answer.0, StatusCode::OK, "{identifier}: {answer:?}");
        let body: Value = serde_json::from_str(&answer.2).unwrap();
        assert_eq!(body["actor"]["did"], did);
        assert!(body.get("repo").is_none());
        assert!(
            !answer
                .1
                .iter()
                .any(|(name, value)| name == "cache-control" && value.contains("no-store"))
        );
    }

    common::claim_in(&w.claims, PUBLIC_TOO, UNCLASSIFIED, "accessible");
    public_record(
        &w.slingshot,
        &format!("at://{PUBLIC_TOO}/org.tangled.repo.manifest/self"),
        json!({
            "$type": "org.tangled.repo.manifest",
            "declaration": {"owner": UNCLASSIFIED, "name": "accessible"},
            "createdAt": "2026-11-10T00:00:00Z"
        }),
    )
    .await;
    let named = w
        .get(
            ROUTE,
            &format!("identifier={UNCLASSIFIED}&name=accessible"),
            None,
        )
        .await;
    assert_eq!(
        named.status(),
        StatusCode::OK,
        "the name lookup does not need a raw did doc"
    );
    let named: Value =
        serde_json::from_slice(&to_bytes(named.into_body(), 1 << 20).await.unwrap()).unwrap();
    assert_eq!(named["actor"]["did"], UNCLASSIFIED);
    assert_eq!(named["repo"]["value"]["declaration"]["name"], "accessible");

    let member = w.minted(&w.helper).await;
    for (query, private) in [
        (format!("identifier={PUBLIC}"), false),
        (format!("identifier={OWNER}&name=public-repo"), false),
        ("identifier=nel.test&name=public-repo".to_owned(), false),
        (format!("identifier={PRIVATE}"), true),
        (format!("identifier={OWNER}&name=Shell-Cove"), true),
    ] {
        let headers = if private {
            vec![(VIEWER_HEADER, member.as_str())]
        } else {
            vec![]
        };
        let response = w.viewing(ROUTE, &query, &headers).await;
        assert_eq!(response.status(), StatusCode::OK, "{query}");
        if private {
            assert_eq!(response.headers()["cache-control"], "private, no-store");
        }
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1 << 20).await.unwrap())
                .unwrap();
        assert_eq!(body["actor"]["did"], OWNER);
        let repo = if private { PRIVATE } else { PUBLIC };
        assert_eq!(
            body["repo"]["uri"],
            format!("at://{repo}/org.tangled.repo.manifest/self")
        );
    }

    let stranger = w.minted(&w.stranger).await;
    for headers in [vec![], vec![(VIEWER_HEADER, stranger.as_str())]] {
        let missing = snapshot(
            w.viewing(ROUTE, &format!("identifier={UNKNOWN}"), &headers)
                .await,
            UNKNOWN,
        )
        .await;
        assert_eq!(missing.0, StatusCode::NOT_FOUND);
        assert_eq!(
            serde_json::from_str::<Value>(&missing.2).unwrap()["error"],
            "RecordNotFound"
        );
        for query in [
            "identifier=unknown.test".to_owned(),
            format!("identifier={PRIVATE}"),
            format!("identifier={WEB_REPO}"),
            format!("identifier={UNCLASSIFIED}"),
            format!("identifier={OWNER}&name=Shell-Cove"),
            format!("identifier={OWNER}&name=missing"),
            format!("identifier={PUBLIC}&name=public-repo"),
            format!("identifier={PRIVATE}&name=Shell-Cove"),
        ] {
            let answer = snapshot(w.viewing(ROUTE, &query, &headers).await, UNKNOWN).await;
            assert_eq!(answer, missing, "{query}");
        }
    }
}

#[tokio::test]
async fn a_hidden_repo_resolves_like_a_repo_bobbin_cannot_place() {
    use wiremock::matchers::{path, query_param};

    const ROUTE: &str = "org.tangled.temp.identity.resolveActor";
    // a deleted repo's did still resolves in plc. same byte length as PRIVATE
    // because snapshot compares content-length
    const DELETED: &str = "did:plc:gone";
    for healthy in [true, false] {
        let w = world().await;
        for did in [PRIVATE, DELETED] {
            let doc =
                json!({"did": did, "handle": "handle.invalid", "pds": "https://knot.example"});
            let upstream = match healthy {
                true => ResponseTemplate::new(200).set_body_json(doc),
                false => ResponseTemplate::new(503),
            };
            Mock::given(method("GET"))
                .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
                .and(query_param("identifier", did))
                .respond_with(upstream)
                .mount(&w.slingshot)
                .await;
        }
        for name in ["", "&name=Shell-Cove"] {
            let query = |did: &str| format!("identifier={did}{name}");
            let hidden = snapshot(w.get(ROUTE, &query(PRIVATE), None).await, PRIVATE).await;
            let deleted = snapshot(w.get(ROUTE, &query(DELETED), None).await, DELETED).await;
            let status = match healthy {
                true => StatusCode::NOT_FOUND,
                false => StatusCode::BAD_GATEWAY,
            };
            assert_eq!(deleted.0, status, "healthy={healthy} {name}");
            assert_eq!(hidden, deleted, "healthy={healthy} {name}");
        }
    }
}

#[tokio::test]
async fn actor_resolution_preserves_upstream_errors() {
    use wiremock::matchers::{path, query_param};

    let w = world().await;
    for (identifier, fixture, error) in [
        (
            "unavailable.test",
            ResponseTemplate::new(503),
            "UpstreamFailed",
        ),
        (
            "invalid.test",
            ResponseTemplate::new(200).set_body_json(json!({})),
            "InvalidRecord",
        ),
    ] {
        Mock::given(method("GET"))
            .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", identifier))
            .respond_with(fixture)
            .mount(&w.slingshot)
            .await;
        let response = w
            .get(
                "org.tangled.temp.identity.resolveActor",
                &format!("identifier={identifier}"),
                None,
            )
            .await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY, "{identifier}");
        let payload: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1 << 20).await.unwrap())
                .unwrap();
        assert_eq!(payload["error"], error);
    }
}

#[tokio::test]
async fn a_private_archive_redirect_names_its_repo_and_ref_and_is_no_store() {
    let w = world().await;
    let member = w.minted(&w.helper).await;
    for rev in [COMMIT, "main"] {
        let query = format!("repo={PRIVATE}&ref={rev}&format=zip&prefix=src&token=forged");
        let response = w
            .viewing(ARCHIVE, &query, &[(VIEWER_HEADER, &member)])
            .await;
        assert_eq!(response.status(), StatusCode::FOUND, "{rev}");
        assert_eq!(response.headers()["cache-control"], "no-store", "{rev}");
        let location = Url::parse(response.headers()["location"].to_str().unwrap()).unwrap();
        let pairs: Vec<(String, String)> = location.query_pairs().into_owned().collect();
        let tokens: Vec<_> = pairs.iter().filter(|(k, _)| k == "token").collect();
        assert_eq!(tokens.len(), 1, "{pairs:?}");
        let token = &tokens[0].1;
        assert_ne!(token, "forged");
        let claims = claims(token);
        assert_eq!(claims["iss"], BOBBIN);
        assert_eq!(claims["aud"], MIRROR);
        assert_eq!(claims["lxm"], ARCHIVE);
        assert_eq!(claims["repos"], serde_json::json!([PRIVATE]));
        assert_eq!(claims["ref"], rev);
        assert_eq!(
            claims["exp"].as_u64().unwrap() - claims["iat"].as_u64().unwrap(),
            60
        );
        assert_eq!(pairs.len(), 5, "{pairs:?}");
    }
    assert!(w.asked().await.is_empty());
}

#[tokio::test]
async fn the_repo_view_of_a_private_repo_is_each_members_own() {
    use wiremock::matchers::{path, query_param};

    const REPO_VIEW: &str = "org.tangled.temp.repo.getRepoView";
    const FORK: &str = "did:plc:spray";
    let w = world().await;
    for (did, handle) in [(OWNER, "nel.test"), (STRANGER, "squid.test")] {
        Mock::given(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
            .and(query_param("identifier", did))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "did": did, "handle": handle })),
            )
            .mount(&w.slingshot)
            .await;
    }
    // the stranger's private fork of the private repo, shared with the private repo's owner
    w.private.note_space(
        Url::parse("https://knot.oyster.cafe").unwrap(),
        &Did::new_owned(FORK).unwrap(),
        None,
    );
    let manifest = "org.tangled.repo.manifest";
    let collaborator = "org.tangled.graph.collaborator";
    put_private(
        &w.private,
        FORK,
        manifest,
        "self",
        json!({
            "$type": manifest,
            "declaration": { "owner": STRANGER, "name": "Rock-Pool" },
            "source": { "$type": "org.tangled.repo.defs#sourceTangled", "did": PRIVATE },
            "createdAt": "2026-11-10T00:00:00Z",
        }),
    );
    put_private(
        &w.private,
        FORK,
        collaborator,
        OWNER,
        json!({ "$type": collaborator, "createdAt": "2026-11-10T00:00:00Z" }),
    );
    w.private.claim(
        &Did::new_owned(FORK).unwrap(),
        Did::new_owned(STRANGER).unwrap(),
        "rock-pool".into(),
    );
    common::finish_private_bootstrap(&w.private, FORK);
    async fn view(w: &World, viewer: &ServiceSigner) -> Value {
        let query = format!(
            "owner={STRANGER}&name=rock-pool&viewer={}",
            viewer.did().as_str()
        );
        let response = w.get(REPO_VIEW, &query, Some(viewer)).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    let member = view(&w, &w.owner).await;
    assert_eq!(member["public"], json!(false), "{member}");
    assert_eq!(member["complete"], json!(true), "{member}");
    assert_eq!(member["viewer"]["role"], json!("collaborator"), "{member}");
    assert_eq!(
        member["source"],
        json!({ "ownerHandle": "nel.test", "name": "Shell-Cove" })
    );

    let fork_owner = view(&w, &w.stranger).await;
    assert_eq!(fork_owner["viewer"]["role"], json!("owner"), "{fork_owner}");
    assert_eq!(fork_owner["complete"], json!(true), "{fork_owner}");
    assert!(fork_owner.get("source").is_none(), "{fork_owner}");

    let source = w
        .get(
            REPO_VIEW,
            &format!("owner={OWNER}&name=shell-cove&viewer={HELPER}"),
            Some(&w.owner),
        )
        .await;
    let body = to_bytes(source.into_body(), 1 << 20).await.unwrap();
    let source: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        source["counts"],
        json!({ "stars": 0, "issues": 1, "pulls": 1, "forks": 1 }),
        "{source}"
    );
    assert!(source.get("viewer").is_none(), "{source}");

    let unknown = w
        .get(REPO_VIEW, &format!("owner={STRANGER}&name=nope"), None)
        .await;
    let hidden = w
        .get(REPO_VIEW, &format!("owner={STRANGER}&name=rock-pool"), None)
        .await;
    assert_eq!(hidden.status(), StatusCode::NOT_FOUND);
    assert_eq!(snapshot(hidden, FORK).await, snapshot(unknown, FORK).await);
}

#[tokio::test]
async fn reading_a_private_repo_does_not_ask_public_identity_services() {
    use bobbin_resolver::{HydrantClient, IdentityResolver};
    use bobbin_runtime::ReqwestHttp;
    use wiremock::matchers::{path, query_param};

    const MINIDOC: &str = "blue.microcosm.identity.resolveMiniDoc";
    const PRIVATE_PDS: &str = "https://private-pds.example/";
    const PUBLIC_PDS: &str = "https://public-pds.example/";

    async fn asked_about(server: &MockServer, did: &str) -> Vec<String> {
        server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|request| {
                request
                    .url
                    .query_pairs()
                    .any(|(_, value)| value.contains(did))
            })
            .map(|request| {
                let mut normalized = request.url.clone();
                normalized.set_query(None);
                normalized.query_pairs_mut().extend_pairs(
                    request
                        .url
                        .query_pairs()
                        .map(|(key, value)| (key, value.replace(did, "{did}"))),
                );
                format!("{} {normalized}", request.method)
            })
            .collect()
    }

    let hydrant = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.describeRepo"))
        .and(query_param("repo", PUBLIC))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"didDoc": {
            "id": PUBLIC,
            "service": [{"id": "#tangled_knot", "serviceEndpoint": "https://knot.kelp.example"}],
        }})))
        .mount(&hydrant)
        .await;
    // hydrant only holds public repos
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(400)
                .set_body_json(json!({"error": "InvalidRequest", "message": "repo not found"})),
        )
        .with_priority(100)
        .mount(&hydrant)
        .await;
    let hydrant_url = Url::parse(&hydrant.uri()).unwrap();
    let w = world_with(|state| {
        let hydrant =
            HydrantClient::new(hydrant_url, ReqwestHttp::shared(reqwest::Client::new())).unwrap();
        let identity = IdentityResolver::with_slingshot(
            state.slingshot.clone(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
        )
        .with_hydrant(hydrant);
        state.with_identity(Arc::new(identity))
    })
    .await;
    w.private.note_verified_space(
        Url::parse("https://knot.oyster.cafe").unwrap(),
        serde_json::from_value(json!({
            "did": PRIVATE,
            "handle": "handle.invalid",
            "pds": PRIVATE_PDS,
        }))
        .unwrap(),
        None,
    );
    for (did, handle) in [(OWNER, "nel.test"), (PUBLIC, "handle.invalid")] {
        Mock::given(path(format!("/xrpc/{MINIDOC}")))
            .and(query_param("identifier", did))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "did": did, "handle": handle, "pds": PUBLIC_PDS })),
            )
            .mount(&w.slingshot)
            .await;
    }
    common::claim_in(&w.claims, PUBLIC, OWNER, "kelp");
    public_record(
        &w.slingshot,
        &format!("at://{PUBLIC}/org.tangled.repo.manifest/self"),
        json!({
            "$type": "org.tangled.repo.manifest",
            "declaration": {"owner": OWNER, "name": "kelp"},
            "createdAt": "2026-11-10T00:00:00Z"
        }),
    )
    .await;

    let reads = |repo: &str, name: &str| {
        [
            (
                "org.tangled.temp.repo.getRepoView",
                format!("owner={OWNER}&name={name}"),
                "/repo/knot",
            ),
            (
                "org.tangled.repo.getRepo",
                format!("repo=at://{repo}/org.tangled.repo.manifest/self"),
                "/knot",
            ),
            (
                "org.tangled.repo.getRepoByRepoDid",
                format!("repoDid={repo}"),
                "/knot",
            ),
            (
                "org.tangled.repo.getRepoByName",
                format!("owner={OWNER}&name={name}"),
                "/knot",
            ),
            (
                "org.tangled.temp.repo.getRepoByName",
                format!("owner={OWNER}&name={name}"),
                "/knot",
            ),
            (
                "org.tangled.temp.identity.resolveActor",
                format!("identifier={repo}"),
                "/repo/knot",
            ),
        ]
    };
    let owner = w.minted(&w.owner).await;
    for (repo, name, knot, pds) in [
        (PRIVATE, "Shell-Cove", "knot.oyster.cafe", PRIVATE_PDS),
        (PUBLIC, "kelp", "knot.kelp.example", PUBLIC_PDS),
    ] {
        for (route, query, pointer) in reads(repo, name) {
            let response = w.viewing(route, &query, &[(VIEWER_HEADER, &owner)]).await;
            assert_eq!(response.status(), StatusCode::OK, "{route} {repo}");
            let body: Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 1 << 20).await.unwrap())
                    .unwrap();
            assert_eq!(body.pointer(pointer), Some(&json!(knot)), "{route} {body}");
            if route.ends_with("getRepoView") {
                assert_eq!(body["complete"], json!(true), "{body}");
                assert_eq!(body["repoPds"], json!(pds), "{body}");
            }
        }
        let doc = w
            .viewing(
                MINIDOC,
                &format!("identifier={repo}"),
                &[(VIEWER_HEADER, &owner)],
            )
            .await;
        assert_eq!(doc.status(), StatusCode::OK);
        if repo == PRIVATE {
            assert_eq!(doc.headers()["cache-control"], "no-store");
        }
        let body: Value =
            serde_json::from_slice(&to_bytes(doc.into_body(), 1 << 20).await.unwrap()).unwrap();
        assert_eq!(body["did"], json!(repo));
        assert_eq!(body["pds"], json!(pds));
    }
    let qualified = w
        .viewing(
            "org.tangled.temp.identity.resolveActor",
            &format!("identifier={PRIVATE}&name=Shell-Cove"),
            &[(VIEWER_HEADER, &owner)],
        )
        .await;
    assert_eq!(qualified.status(), StatusCode::NOT_FOUND);
    for server in [&w.slingshot, &hydrant] {
        let asked = asked_about(server, PRIVATE).await;
        assert!(
            asked.is_empty(),
            "member's private repo was requested: {asked:?}"
        );
    }

    let stranger = w.minted(&w.stranger).await;
    for headers in [vec![], vec![(VIEWER_HEADER, stranger.as_str())]] {
        let hidden = w
            .viewing(MINIDOC, &format!("identifier={PRIVATE}"), &headers)
            .await;
        let missing = w
            .viewing(MINIDOC, &format!("identifier={UNKNOWN}"), &headers)
            .await;
        assert_eq!(hidden.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            snapshot(hidden, PRIVATE).await,
            snapshot(missing, UNKNOWN).await
        );
        for ((route, private, _), (_, unknown, _)) in reads(PRIVATE, "Shell-Cove")
            .into_iter()
            .zip(reads(UNKNOWN, "Nope-Nopes"))
        {
            let hidden = snapshot(w.viewing(route, &private, &headers).await, PRIVATE).await;
            let missing = snapshot(w.viewing(route, &unknown, &headers).await, UNKNOWN).await;
            assert_eq!(hidden.0, StatusCode::NOT_FOUND, "{route}");
            assert_eq!(hidden, missing, "{route}");
        }
    }

    for server in [&w.slingshot, &hydrant] {
        assert_eq!(
            asked_about(server, PRIVATE).await,
            asked_about(server, UNKNOWN).await
        );
    }
}

#[tokio::test]
async fn a_refused_archive_answers_exactly_like_a_missing_archive() {
    let w = world().await;
    common::claim_in(&w.claims, PRIVATE, OWNER, "formerly-public");
    let stranger = w.minted(&w.stranger).await;
    for headers in [&[][..], &[(VIEWER_HEADER, stranger.as_str())][..]] {
        for (hidden, rev) in [(PRIVATE, COMMIT), (PRIVATE, "main"), (HIDDEN, COMMIT)] {
            let query = |repo| format!("repo={repo}&ref={rev}&format=zip&prefix=src");
            let refused = w.viewing(ARCHIVE, &query(hidden), headers).await;
            let missing = w.viewing(ARCHIVE, &query(UNKNOWN), headers).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND);
            assert!(!refused.headers().contains_key("location"));
            assert_eq!(refused.status(), missing.status());
            assert_eq!(refused.headers(), missing.headers());
            assert_eq!(
                to_bytes(refused.into_body(), 1024).await.unwrap(),
                to_bytes(missing.into_body(), 1024).await.unwrap()
            );
        }
    }
    assert!(w.asked().await.is_empty());
}

#[tokio::test]
async fn a_public_archive_redirect_carries_no_token() {
    let w = world().await;
    const THIRD_PARTY: &str = "did:web:git.example:repo";
    common::claim_in(&w.claims, PUBLIC, OWNER, "public-repo");
    common::claim_in(&w.claims, THIRD_PARTY, OWNER, "old-name");
    common::claim_in(&w.claims, THIRD_PARTY, OWNER, "new-name");
    for repo in [PUBLIC, THIRD_PARTY] {
        for (rev, cache) in [(COMMIT, "public, max-age=86400"), ("main", "no-cache")] {
            let query = format!("repo={repo}&ref={rev}&prefix=x&token=not-from-bobbin");
            let response = w.get(ARCHIVE, &query, None).await;
            assert_eq!(response.status(), StatusCode::FOUND);
            assert_eq!(response.headers()["cache-control"], cache);
            let location = Url::parse(response.headers()["location"].to_str().unwrap()).unwrap();
            assert!(
                location
                    .query_pairs()
                    .any(|(k, v)| k == "repo" && v == repo)
            );
            assert!(location.query_pairs().all(|(k, _)| k != "token"));
        }
    }
}

#[tokio::test]
async fn the_owner_reads_their_private_repo_uncached() {
    let w = world().await;
    for (route, template) in PRIVATE_READS {
        let query =
            |repo: &str, name: &str| template.replace("{repo}", repo).replace("{name}", name);
        let unknown = w
            .get(route, &query(UNKNOWN, "Nope"), Some(&w.stranger))
            .await;
        let unknown = snapshot(unknown, UNKNOWN).await;
        let admitted = w
            .get(route, &query(PRIVATE, "Shell-Cove"), Some(&w.owner))
            .await;
        let admitted = snapshot(admitted, PRIVATE).await;
        assert!(
            admitted
                .1
                .contains(&("cache-control".into(), "no-store".into())),
            "{route} {admitted:?}"
        );
        assert!(
            !unknown.1.iter().any(|(k, _)| k == "cache-control"),
            "{route}"
        );
        if route.contains(".count") {
            assert_eq!(admitted.2, r#"{"count":1,"distinctAuthors":1}"#, "{route}");
        }
    }
}

fn listed_uris(body: &str) -> Vec<String> {
    let body: Value = serde_json::from_str(body).unwrap();
    let items = body["items"].as_array().unwrap();
    items
        .iter()
        .map(|item| item["uri"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_private_repo_is_listed_to_every_member_who_could_see_it_anyway() {
    let w = world().await;
    let manifest = format!("at://{PRIVATE}/org.tangled.repo.manifest/self");
    let collaborator = format!("at://{PRIVATE}/org.tangled.graph.collaborator/{HELPER}");
    for viewer in [&w.owner, &w.helper] {
        let repos = w
            .get(LIST_REPOS, &format!("subject={OWNER}"), Some(viewer))
            .await;
        let (status, headers, body) = snapshot(repos, UNKNOWN).await;
        assert_eq!(status, StatusCode::OK);
        assert!(headers.contains(&("cache-control".into(), "no-store".into())));
        assert_eq!(listed_uris(&body), [manifest.as_str()]);

        let by = w
            .get(
                LIST_COLLABORATORS_BY,
                &format!("subject={HELPER}"),
                Some(viewer),
            )
            .await;
        let (status, headers, body) = snapshot(by, UNKNOWN).await;
        assert_eq!(status, StatusCode::OK);
        assert!(headers.contains(&("cache-control".into(), "no-store".into())));
        assert_eq!(listed_uris(&body), [collaborator.as_str()]);
    }
    let later = w
        .get(
            LIST_REPOS,
            &format!("subject={OWNER}&offset=1"),
            Some(&w.owner),
        )
        .await;
    let (_, headers, body) = snapshot(later, UNKNOWN).await;
    assert!(listed_uris(&body).is_empty());
    assert!(!headers.iter().any(|(name, _)| name == "cache-control"));
}

#[tokio::test]
async fn a_stranger_is_answered_as_if_the_subject_had_no_private_repos() {
    let w = world().await;
    // a stranger who can read some other private repo
    let elsewhere = "did:plc:tidepool";
    w.private.note_space(
        Url::parse("https://knot.oyster.cafe").unwrap(),
        &Did::new_owned(elsewhere).unwrap(),
        None,
    );
    let manifest = json!({
        "$type": "org.tangled.repo.manifest",
        "declaration": { "owner": STRANGER, "name": "Tidepool" },
        "createdAt": "2026-11-10T00:00:00Z",
    });
    put_private(
        &w.private,
        elsewhere,
        "org.tangled.repo.manifest",
        "self",
        manifest,
    );
    w.private.claim(
        &Did::new_owned(elsewhere).unwrap(),
        Did::new_owned(STRANGER).unwrap(),
        "tidepool".into(),
    );
    common::finish_private_bootstrap(&w.private, elsewhere);

    let asks = [
        (LIST_REPOS, format!("subject={OWNER}")),
        (LIST_COLLABORATORS_BY, format!("subject={HELPER}")),
    ];
    let mut answers = Vec::new();
    for (route, query) in &asks {
        for viewer in [None, Some(&w.stranger)] {
            answers.push(snapshot(w.get(route, query, viewer).await, PRIVATE).await);
        }
    }
    w.private.drop_space(&Did::new_owned(PRIVATE).unwrap());
    for (route, query) in &asks {
        answers.push(snapshot(w.get(route, query, None).await, PRIVATE).await);
    }
    for answer in &answers {
        assert!(!answer.1.iter().any(|(name, _)| name == "cache-control"));
        assert!(listed_uris(&answer.2).is_empty(), "{answer:?}");
    }
    let (with, without) = answers.split_at(4);
    for (at, answer) in with.iter().enumerate() {
        assert_eq!(answer, &without[at / 2], "{at}");
    }
}

async fn publicly_kin(w: &World, repos: &[&str]) {
    for (at, repo) in repos.iter().enumerate() {
        let source = format!("at://{repo}/org.tangled.repo.manifest/self");
        let slug = format!("kelp-forest-{at}");
        let manifest = json!({
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": OWNER, "name": slug },
            "createdAt": "2026-11-10T00:00:00Z",
        });
        seed_edge(&w.edges, "org.tangled.repo.manifest", OWNER, repo);
        public_record(&w.slingshot, &source, manifest).await;
        common::claim_in(&w.claims, repo, OWNER, &slug);
    }
    let source = format!("at://{PUBLIC}/org.tangled.graph.collaborator/{HELPER}");
    let collaborator = json!({
        "$type": "org.tangled.graph.collaborator",
        "createdAt": "2026-11-10T00:00:00Z",
    });
    public_edge(&w.edges, &w.slingshot, &source, collaborator).await;
}

#[tokio::test]
async fn each_viewer_counts_only_the_repos_they_can_list() {
    let w = world().await;
    publicly_kin(&w, &[PUBLIC, PUBLIC_TOO]).await;
    seed_private_fork(&w, PRIVATE_FORK, OWNER, "private-fork", PUBLIC);
    let subject = format!("subject={OWNER}");
    let mut without_access = Vec::new();
    for (viewer, expected) in [
        (Some(&w.owner), 4),
        (Some(&w.helper), 3),
        (Some(&w.stranger), 2),
        (None, 2),
    ] {
        let first = w
            .get(LIST_REPOS, &format!("{subject}&limit=1"), viewer)
            .await;
        let (status, _, first) = snapshot(first, UNKNOWN).await;
        assert_eq!(status, StatusCode::OK);
        let cursor = serde_json::from_str::<Value>(&first).unwrap()["cursor"]
            .as_str()
            .unwrap()
            .to_owned();
        let next = w
            .get(
                LIST_REPOS,
                &format!("{subject}&limit=1&cursor={cursor}"),
                viewer,
            )
            .await;
        let (status, _, next) = snapshot(next, UNKNOWN).await;
        assert_eq!(status, StatusCode::OK);
        let listed = listed_uris(&first).len() + listed_uris(&next).len();
        assert_eq!(listed, expected);

        let count = snapshot(w.get(COUNT_REPOS, &subject, viewer).await, UNKNOWN).await;
        assert_eq!(count.0, StatusCode::OK);
        assert_eq!(
            serde_json::from_str::<Value>(&count.2).unwrap(),
            json!({"count": listed, "distinctAuthors": listed})
        );
        assert_eq!(
            count
                .1
                .iter()
                .any(|(k, v)| k == "cache-control" && v == "no-store"),
            expected > 2
        );
        if expected == 2 {
            without_access.push((viewer, count));
        }
    }
    for repo in [PRIVATE, PRIVATE_FORK] {
        w.private.drop_space(&Did::new_owned(repo).unwrap());
    }
    for (viewer, before) in without_access {
        assert_eq!(
            before,
            snapshot(w.get(COUNT_REPOS, &subject, viewer).await, UNKNOWN).await
        );
    }
}

#[tokio::test]
async fn profile_repo_totals_use_the_verified_viewer_without_affecting_other_counts() {
    use wiremock::matchers::{path, query_param};

    const REPOS: &str = "org.tangled.repo.manifest:subject";
    const STARRED: &str = "org.tangled.feed.star:.repo";
    const COUNT: &str = "org.tangled.query.enrichResponse#count";
    let w = world().await;
    publicly_kin(&w, &[PUBLIC]).await;
    seed_private_fork(&w, PRIVATE_FORK, OWNER, "private-fork", PUBLIC);
    Mock::given(method("GET"))
        .and(path("/xrpc/blue.microcosm.identity.resolveMiniDoc"))
        .and(query_param("identifier", OWNER))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "did": OWNER, "handle": "nel.test", "pds": "https://pds.example"
        })))
        .mount(&w.slingshot)
        .await;

    for (viewer, expected) in [
        (Some(&w.owner), 3),
        (Some(&w.helper), 2),
        (Some(&w.stranger), 1),
        (None, 1),
    ] {
        let cookie;
        let mut headers = vec![("origin", WEB)];
        if let Some(viewer) = viewer {
            cookie = format!("{HOST_COOKIE}={}", w.minted(viewer).await);
            headers.push(("cookie", &cookie));
        }
        let response = w
            .enrich_request(
                json!({
                    "xrpc": "org.tangled.temp.identity.resolveActor",
                    "params": { "identifier": OWNER },
                    "enrich": [
                        { "source": REPOS, "type": COUNT, "targets": ["actor.did"] },
                        { "source": STARRED, "type": COUNT, "targets": ["actor.did"] },
                    ],
                    "viewer": OWNER
                }),
                &headers,
            )
            .await;
        let (status, _, body) = snapshot(response, UNKNOWN).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let body = serde_json::from_str::<Value>(&body).unwrap();
        assert_eq!(body["data"][OWNER][STARRED][COUNT], 0);
        assert_eq!(body["data"][OWNER][REPOS][COUNT], expected);
    }
}

#[tokio::test]
async fn a_list_with_private_repos_merged_in_has_no_total() {
    let w = world().await;
    publicly_kin(&w, &[PUBLIC]).await;
    let private = [
        (
            LIST_REPOS,
            format!("subject={OWNER}"),
            format!("at://{PRIVATE}/org.tangled.repo.manifest/self"),
            format!("at://{PUBLIC}/org.tangled.repo.manifest/self"),
        ),
        (
            LIST_COLLABORATORS_BY,
            format!("subject={HELPER}"),
            format!("at://{PRIVATE}/org.tangled.graph.collaborator/{HELPER}"),
            format!("at://{PUBLIC}/org.tangled.graph.collaborator/{HELPER}"),
        ),
    ];
    for (route, query, hidden, shown) in private {
        let (_, _, body) = snapshot(w.get(route, &query, Some(&w.owner)).await, UNKNOWN).await;
        assert_eq!(
            listed_uris(&body),
            [hidden.as_str(), shown.as_str()],
            "{route}"
        );
        let body: Value = serde_json::from_str(&body).unwrap();
        assert!(body.get("total").is_none(), "{route} {body}");

        let anonymous = snapshot(w.get(route, &query, None).await, UNKNOWN).await;
        let stranger = snapshot(w.get(route, &query, Some(&w.stranger)).await, UNKNOWN).await;
        assert_eq!(anonymous, stranger, "{route}");
        assert_eq!(listed_uris(&anonymous.2), [shown.as_str()], "{route}");
        let body: Value = serde_json::from_str(&anonymous.2).unwrap();
        assert_eq!(body["total"], 1, "{route}");
    }
}

#[tokio::test]
async fn the_private_repos_lead_the_first_page_and_later_pages_are_public() {
    let w = world().await;
    publicly_kin(&w, &[PUBLIC, PUBLIC_TOO]).await;
    let first = w
        .get(
            LIST_REPOS,
            &format!("subject={OWNER}&limit=1"),
            Some(&w.owner),
        )
        .await;
    let (_, headers, body) = snapshot(first, UNKNOWN).await;
    assert!(headers.contains(&("cache-control".into(), "no-store".into())));
    let listed = listed_uris(&body);
    assert_eq!(listed.len(), 2, "{body}");
    assert!(listed[0].starts_with(&format!("at://{PRIVATE}/")));
    let cursor = serde_json::from_str::<Value>(&body).unwrap()["cursor"]
        .as_str()
        .expect("a second public repo is left")
        .to_owned();

    let query = format!("subject={OWNER}&limit=1&cursor={cursor}");
    let second = w.get(LIST_REPOS, &query, Some(&w.owner)).await;
    let (_, headers, body) = snapshot(second, UNKNOWN).await;
    assert!(!headers.iter().any(|(name, _)| name == "cache-control"));
    let rest = listed_uris(&body);
    assert_eq!(rest.len(), 1, "{body}");
    assert_ne!(rest[0], listed[1]);
    assert!(
        rest[0].starts_with("at://did:plc:kelp") || rest[0].starts_with("at://did:plc:driftwood")
    );
}

#[tokio::test]
async fn a_collaborator_who_is_removed_stops_seeing_the_repo_listed() {
    let w = world().await;
    let asks = [
        (LIST_REPOS, format!("subject={OWNER}")),
        (LIST_COLLABORATORS_BY, format!("subject={HELPER}")),
    ];
    for (route, query) in &asks {
        let answer = w.get(route, query, Some(&w.helper)).await;
        let (_, _, body) = snapshot(answer, UNKNOWN).await;
        assert_eq!(listed_uris(&body).len(), 1, "{route}");
    }
    w.private.delete_record(
        &Did::new_owned(PRIVATE).unwrap(),
        &Nsid::new_owned("org.tangled.graph.collaborator").unwrap(),
        &jacquard_common::types::recordkey::Rkey::new_owned(HELPER).unwrap(),
    );
    for (route, query) in &asks {
        let answer = w.get(route, query, Some(&w.helper)).await;
        let (_, headers, body) = snapshot(answer, UNKNOWN).await;
        assert!(listed_uris(&body).is_empty(), "{route} {body}");
        assert!(!headers.iter().any(|(name, _)| name == "cache-control"));
    }
}

#[tokio::test]
async fn a_repo_whose_owner_never_declared_it_reads_as_a_missing_one_even_to_them() {
    let w = world().await;
    w.private.note_space(
        Url::parse("https://knot.oyster.cafe").unwrap(),
        &Did::new_owned(UNDECLARED).unwrap(),
        None,
    );
    let manifest = "org.tangled.repo.manifest";
    for (collection, rkey, value) in [
        (
            manifest,
            "self",
            json!({
                "$type": manifest,
                "declaration": { "owner": OWNER, "name": "Moss-Pit" },
                "createdAt": "2026-11-10T00:00:00Z",
            }),
        ),
        (
            "org.tangled.graph.collaborator",
            HELPER,
            json!({ "$type": "org.tangled.graph.collaborator", "createdAt": "2026-11-10T00:00:00Z" }),
        ),
        ("org.tangled.track.ticket", "i1", common::ticket(false)),
    ] {
        put_private(&w.private, UNDECLARED, collection, rkey, value);
    }
    for (route, template) in PRIVATE_READS {
        let query = |repo: &str| {
            template
                .replace("{repo}", repo)
                .replace("{name}", "Moss-Pit")
        };
        let unknown = w.get(route, &query(UNKNOWN), Some(&w.owner)).await;
        let unknown = snapshot(unknown, UNKNOWN).await;
        let undeclared = w.get(route, &query(UNDECLARED), Some(&w.owner)).await;
        let undeclared = snapshot(undeclared, UNDECLARED).await;
        assert_eq!(undeclared, unknown, "{route}");
    }
    let manifest = format!("at://{PRIVATE}/org.tangled.repo.manifest/self");
    let collaborator = format!("at://{PRIVATE}/org.tangled.graph.collaborator/{HELPER}");
    for (route, query, listed) in [
        (LIST_REPOS, format!("subject={OWNER}"), manifest),
        (
            LIST_COLLABORATORS_BY,
            format!("subject={HELPER}"),
            collaborator,
        ),
    ] {
        let answer = w.get(route, &query, Some(&w.owner)).await;
        let (_, _, body) = snapshot(answer, UNKNOWN).await;
        assert_eq!(listed_uris(&body), [listed], "{route}");
    }
}

#[tokio::test]
async fn a_private_repo_named_next_to_the_viewers_own_reads_as_a_missing_one() {
    let w = world().await;
    let diff = "sh.tangled.git.temp2.getDiff";
    let merge_check = "sh.tangled.git.temp2.mergeCheck";
    let asks = |other: &str| {
        [
            (
                diff,
                format!("baseRepo={other}&baseCommit=a&headRepo={PRIVATE}&headCommit=b"),
            ),
            (
                diff,
                format!("baseRepo={PRIVATE}&baseCommit=a&headRepo={other}&headCommit=b"),
            ),
            (
                merge_check,
                format!("targetRepo={other}&targetCommit=a&sourceRepo={PRIVATE}&sourceCommit=b"),
            ),
            (
                merge_check,
                format!("targetRepo={PRIVATE}&targetCommit=a&sourceRepo={other}&sourceCommit=b"),
            ),
            (
                MERGE_BASE,
                format!("repos={other}&repos={PRIVATE}&base=a&head=b"),
            ),
            (
                MERGE_BASE,
                format!("repos={PRIVATE}&repos={other}&base=a&head=b"),
            ),
        ]
    };
    for ((method, hidden), (_, unknown)) in asks(HIDDEN).into_iter().zip(asks(UNKNOWN)) {
        let refused = snapshot(w.get(method, &hidden, Some(&w.owner)).await, HIDDEN).await;
        let missing = snapshot(w.get(method, &unknown, Some(&w.owner)).await, UNKNOWN).await;
        assert_eq!(refused, missing, "{method} {hidden}");
    }
}

#[tokio::test]
async fn a_private_archive_link_is_only_made_for_one_repo() {
    let w = world().await;
    let query = format!("repo={PUBLIC}&repo={PRIVATE}&ref=main&prefix=src");
    let response = w.get(ARCHIVE, &query, Some(&w.owner)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(response.headers().get("location").is_none());
}

#[tokio::test]
async fn the_owner_reads_their_private_records_through_the_streamed_routes() {
    let w = world().await;
    for (route, query) in [
        (
            "org.tangled.repo.getRepos",
            format!("repos=at://{PRIVATE}/org.tangled.repo.manifest/self"),
        ),
        (
            "org.tangled.repo.getReposByRepoDids",
            format!("dids={PRIVATE}"),
        ),
        (
            "org.tangled.track.getTickets",
            format!("uris=at://{PRIVATE}/org.tangled.track.ticket/i1"),
        ),
    ] {
        let response = w.get(route, &query, Some(&w.owner)).await;
        assert_eq!(response.headers()["cache-control"], "no-store", "{route}");
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        let items = body.as_object().unwrap().values().find_map(Value::as_array);
        assert_eq!(items.map(Vec::len), Some(1), "{route} {body}");
    }
}

#[tokio::test]
async fn a_token_for_another_method_is_refused_like_one_for_another_audience() {
    let w = world().await;
    let route = "org.tangled.repo.countIssues";
    let query = format!("subject={PRIVATE}");
    let answer = async |token: String| {
        let response = w.bearing(route, &query, Some(&token)).await;
        let status = response.status();
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        (status, body["error"].clone())
    };
    let elsewhere = answer(viewer_token(&w.owner, MIRROR, route)).await;
    assert_eq!(elsewhere.0, StatusCode::UNAUTHORIZED);
    let other_method = viewer_token(&w.owner, BOBBIN, "org.tangled.repo.getRepo");
    assert_eq!(answer(other_method).await, elsewhere);
    let this_method = answer(viewer_token(&w.owner, BOBBIN, route)).await;
    assert_eq!(this_method.0, StatusCode::OK);
}

#[tokio::test]
async fn the_owner_mints_a_viewer_token_with_a_token_for_that_method() {
    let w = world().await;
    let mint = viewer_token(&w.owner, BOBBIN, CREATE_VIEWER_TOKEN);
    let response = w.post(CREATE_VIEWER_TOKEN, "", "", Some(&mint)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    let claims = claims(body["token"].as_str().unwrap());
    assert_eq!(claims["iss"], BOBBIN);
    assert_eq!(claims["aud"], BOBBIN);
    assert_eq!(claims["sub"], OWNER);
    assert_eq!(claims["scope"], "org.tangled.viewer");
    assert!(claims.get("lxm").is_none());
    let exp = claims["exp"].as_i64().unwrap();
    assert_eq!(exp - claims["iat"].as_i64().unwrap(), WEEK as i64);
    let expires_at = chrono::DateTime::parse_from_rfc3339(body["expiresAt"].as_str().unwrap());
    assert_eq!(expires_at.unwrap().timestamp(), exp);
}

#[tokio::test]
async fn a_viewer_token_is_only_minted_for_this_method_and_audience() {
    let w = world().await;
    for token in [
        Some(viewer_token(&w.owner, BOBBIN, "org.tangled.repo.getRepo")),
        Some(viewer_token(&w.owner, MIRROR, CREATE_VIEWER_TOKEN)),
        None,
    ] {
        let response = w.post(CREATE_VIEWER_TOKEN, "", "", token.as_deref()).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{token:?}");
    }
}

#[tokio::test]
async fn the_owner_reads_their_private_repo_with_a_viewer_token_like_with_a_pds_token() {
    let reads = owner_reads();
    for by_cookie in [false, true] {
        // twin worlds because a read drops an edge whose record it can't fetch
        let (w, twin) = (world().await, world().await);
        let token = twin.minted(&twin.owner).await;
        let cookie = format!("{HOST_COOKIE}={token}");
        let (viewer, origin) = match by_cookie {
            false => ((VIEWER_HEADER, token.as_str()), None),
            true => (("cookie", cookie.as_str()), Some(("origin", WEB))),
        };
        for (route, query) in &reads {
            let bearer = format!("Bearer {}", viewer_token(&w.owner, BOBBIN, route));
            let mut asked = vec![("authorization", bearer.as_str())];
            let mut viewed = vec![viewer];
            asked.extend(origin);
            viewed.extend(origin);
            let asked = snapshot(w.viewing(route, query, &asked).await, PRIVATE).await;
            let viewed = snapshot(twin.viewing(route, query, &viewed).await, PRIVATE).await;
            assert_eq!(viewed, asked, "{route} {viewer:?}");
            assert!(
                viewed
                    .1
                    .contains(&("cache-control".into(), "no-store".into())),
                "{route} {viewed:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_member_sees_the_private_repo_flag_in_a_ticket_view() {
    let w = world().await;
    let route = "org.tangled.track.getTicketView";
    let query = format!("uri=at://{PRIVATE}/org.tangled.track.ticket/i1");
    let response = w.get(route, &query, Some(&w.owner)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["repo"]["private"], json!(true), "{body}");
}

#[tokio::test]
async fn the_owner_reads_their_private_repo_through_enrich_like_directly() {
    for by_cookie in [false, true] {
        // twin worlds because a read drops an edge whose record it can't fetch
        let (w, twin) = (world().await, world().await);
        let token = twin.minted(&twin.owner).await;
        let cookie = format!("{HOST_COOKIE}={token}");
        let viewer = match by_cookie {
            false => vec![(VIEWER_HEADER, token.as_str())],
            true => vec![("cookie", cookie.as_str()), ("origin", WEB)],
        };
        for (route, query) in owner_reads() {
            let bearer = format!("Bearer {}", viewer_token(&w.owner, BOBBIN, route));
            let direct = w
                .viewing(route, &query, &[("authorization", bearer.as_str())])
                .await;
            let direct = to_bytes(direct.into_body(), 1 << 20).await.unwrap();
            let direct: Value = serde_json::from_slice(&direct).unwrap();
            let response = twin.enriching(route, &query, &viewer).await;
            assert_eq!(response.status(), StatusCode::OK, "{route} {viewer:?}");
            let caching = response
                .headers()
                .get("cache-control")
                .map(|value| value.to_str().unwrap().to_owned());
            let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["output"], direct, "{route} {viewer:?}");
            assert_eq!(caching.as_deref(), Some("no-store"), "{route} {viewer:?}");
        }
    }
}

const PRIVATE_FORK: &str = "did:plc:privatefork";
const LIST_FORKS: &str = "org.tangled.repo.listForks";
const COUNT_FORKS: &str = "org.tangled.repo.countForks";

fn fork_manifest(owner: &str, name: &str, upstream: &str) -> Value {
    json!({
        "$type": "org.tangled.repo.manifest",
        "declaration": {"owner": owner, "name": name},
        "source": {"$type": "org.tangled.repo.defs#sourceTangled", "did": upstream},
        "createdAt": "2026-11-11T00:00:00Z",
    })
}

fn seed_private_fork(w: &World, repo: &str, owner: &str, name: &str, upstream: &str) {
    let did = Did::new_owned(repo).unwrap();
    w.private
        .note_space(Url::parse("https://knot.oyster.cafe").unwrap(), &did, None);
    let mut manifest = fork_manifest(owner, name, upstream);
    manifest["visibility"] = json!("private");
    put_private(
        &w.private,
        repo,
        "org.tangled.repo.manifest",
        "self",
        manifest,
    );
    w.private
        .claim(&did, Did::new_owned(owner).unwrap(), name.to_owned());
    common::finish_private_bootstrap(&w.private, repo);
}

async fn seed_public_fork(w: &World, repo: &str, owner: &str, name: &str) {
    common::claim_in(&w.claims, repo, owner, name);
    seed_edge(&w.edges, "sh.tangled.repo.source", PUBLIC, repo);
    let uri = format!("at://{repo}/org.tangled.repo.manifest/self");
    public_record(&w.slingshot, &uri, fork_manifest(owner, name, PUBLIC)).await;
}

async fn forks(w: &World, route: &str, query: &str, viewer: Option<&ServiceSigner>) -> Value {
    let response = w.get(route, query, viewer).await;
    assert_eq!(response.status(), StatusCode::OK, "{route}?{query}");
    serde_json::from_slice(&to_bytes(response.into_body(), 1 << 20).await.unwrap()).unwrap()
}

#[tokio::test]
async fn count_forks_counts_each_visible_owner_only_once() {
    let w = world().await;
    common::claim_in(&w.claims, PUBLIC, OWNER, "kelp");
    seed_private_fork(&w, PRIVATE_FORK, HELPER, "forked-cove", PUBLIC);
    seed_private_fork(&w, "did:plc:privatefork2", HELPER, "other-cove", PUBLIC);
    seed_private_fork(&w, "did:plc:sharedfork", STRANGER, "shared-cove", PUBLIC);
    put_private(
        &w.private,
        "did:plc:sharedfork",
        "org.tangled.graph.collaborator",
        HELPER,
        json!({
            "$type": "org.tangled.graph.collaborator",
            "createdAt": "2026-11-11T00:00:00Z",
        }),
    );
    seed_public_fork(&w, "did:plc:forker", HELPER, "public-cove").await;
    seed_public_fork(&w, "did:plc:forker2", HELPER, "public-shore").await;
    seed_public_fork(&w, "did:plc:forker3", OWNER, "public-tide").await;

    let query = format!("subject={PUBLIC}");
    for (viewer, count, authors) in [
        (Some(&w.helper), 6, 3),
        (Some(&w.owner), 3, 2),
        (None, 3, 2),
    ] {
        let body = forks(&w, COUNT_FORKS, &query, viewer).await;
        assert_eq!(body, json!({ "count": count, "distinctAuthors": authors }));
    }
}

#[tokio::test]
async fn fork_pages_walk_the_visible_private_prefix_and_public_forks() {
    let w = world().await;
    let private = [PRIVATE_FORK, "did:plc:privatefork2", "did:plc:privatefork3"];
    let public = ["did:plc:forker", "did:plc:forker2"];
    common::claim_in(&w.claims, PUBLIC, OWNER, "kelp");
    for (i, repo) in private.into_iter().enumerate() {
        seed_private_fork(&w, repo, HELPER, &format!("private{i}"), PUBLIC);
    }
    for (i, repo) in public.into_iter().enumerate() {
        seed_public_fork(&w, repo, OWNER, &format!("public{i}")).await;
    }
    seed_private_fork(&w, "did:plc:hiddenfork", STRANGER, "hidden-fork", PUBLIC);

    let mut member_cursor = None;
    for (viewer, prefix) in [(Some(&w.helper), private.as_slice()), (None, &[][..])] {
        for order in ["asc", "desc"] {
            let mut expected = prefix.to_vec();
            if order == "asc" {
                expected.extend(public);
            } else {
                expected.extend(public.into_iter().rev());
            }
            let query = format!("subject={PUBLIC}&order={order}&limit=2");
            let mut cursor = None;
            for (i, chunk) in expected.chunks(2).enumerate() {
                let offset =
                    forks(&w, LIST_FORKS, &format!("{query}&offset={}", i * 2), viewer).await;
                let page = match cursor {
                    None => forks(&w, LIST_FORKS, &query, viewer).await,
                    Some(cursor) => {
                        forks(&w, LIST_FORKS, &format!("{query}&cursor={cursor}"), viewer).await
                    }
                };
                let uris = chunk
                    .iter()
                    .map(|did| format!("at://{did}/org.tangled.repo.manifest/self"))
                    .collect::<Vec<_>>();
                assert_eq!(page["total"], expected.len(), "{page}");
                assert_eq!(page, offset);
                assert_eq!(listed_uris(&page.to_string()), uris);
                cursor = page["cursor"].as_str().map(str::to_owned);
                if !prefix.is_empty() && i == 0 {
                    member_cursor = cursor.clone();
                }
            }
            assert!(cursor.is_none());
            let beyond = forks(&w, LIST_FORKS, &format!("{query}&offset=10"), viewer).await;
            assert_eq!(beyond, json!({ "items": [], "total": expected.len() }));
        }
    }

    let last = w
        .get(
            LIST_FORKS,
            &format!("subject={PUBLIC}&offset=4"),
            Some(&w.helper),
        )
        .await;
    assert_eq!(last.headers()["cache-control"], "no-store");

    let cursor = member_cursor.unwrap();
    let page = forks(
        &w,
        LIST_FORKS,
        &format!("subject={PUBLIC}&limit=1&cursor={cursor}"),
        None,
    )
    .await;
    let public_page = forks(&w, LIST_FORKS, &format!("subject={PUBLIC}&limit=1"), None).await;
    assert_eq!(page, public_page);

    w.private.drop_space(&Did::new_owned(private[0]).unwrap());
    let page = forks(
        &w,
        LIST_FORKS,
        &format!("subject={PUBLIC}&limit=1&cursor={cursor}"),
        Some(&w.helper),
    )
    .await;
    assert_eq!(page["total"], 4);
    assert_eq!(
        page["items"][0]["uri"],
        format!("at://{}/org.tangled.repo.manifest/self", private[2])
    );
}

#[tokio::test]
async fn a_private_repo_has_no_discoverable_fork_lineage() {
    let w = world().await;
    seed_private_fork(&w, HIDDEN, OWNER, "hidden-source", PUBLIC);
    seed_private_fork(&w, PRIVATE_FORK, OWNER, "forked-cove", HIDDEN);
    common::claim_in(&w.claims, HIDDEN, OWNER, "hidden-source");
    let query = format!("subject={HIDDEN}");
    for viewer in [Some(&w.owner), Some(&w.stranger), None] {
        let list = forks(&w, LIST_FORKS, &query, viewer).await;
        assert_eq!(list, json!({ "items": [], "total": 0 }));
        let count = forks(&w, COUNT_FORKS, &query, viewer).await;
        assert_eq!(count, json!({ "count": 0, "distinctAuthors": 0 }));
    }
}

#[tokio::test]
async fn a_source_inside_a_private_repo_shows_only_to_its_members() {
    let w = world().await;
    seed_edge(&w.edges, "org.tangled.feed.subscription", PUBLIC, PRIVATE);
    let route = "org.tangled.temp.notification.listRecipients";
    for (viewer, member) in [
        (Some(&w.owner), true),
        (Some(&w.stranger), false),
        (None, false),
    ] {
        let response = w.get(route, &format!("subject={PUBLIC}"), viewer).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        let shown = member.then_some(PRIVATE).into_iter().collect::<Vec<_>>();
        assert_eq!(body["dids"], json!(shown), "{member}");
    }
}

#[tokio::test]
async fn a_member_hears_a_private_record_land_and_anyone_else_waits_like_for_a_missing_one() {
    let w = world().await;
    let started = Instant::now();
    let (answer, ()) = tokio::join!(awaited(&w, PRIVATE, Some(&w.owner)), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let ticket = common::ticket(false);
        put_private(
            &w.private,
            PRIVATE,
            "org.tangled.track.ticket",
            "3knew",
            ticket,
        );
    });
    assert_eq!(answer.status(), StatusCode::OK);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(answer.headers()["cache-control"], "no-store");
    let body = to_bytes(answer.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body, json!({ "status": "indexed", "cid": common::CID }));

    let ([stranger, missing], [nobody, unknown]) = tokio::join!(
        async {
            let (private, missing) = tokio::join!(
                awaited(&w, PRIVATE, Some(&w.stranger)),
                awaited(&w, UNKNOWN, Some(&w.stranger)),
            );
            [
                snapshot(private, PRIVATE).await,
                snapshot(missing, UNKNOWN).await,
            ]
        },
        async {
            let (private, missing) =
                tokio::join!(awaited(&w, PRIVATE, None), awaited(&w, UNKNOWN, None));
            [
                snapshot(private, PRIVATE).await,
                snapshot(missing, UNKNOWN).await,
            ]
        },
    );
    assert_eq!(stranger.0, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(stranger, missing);
    assert_eq!(nobody, unknown);
}

#[tokio::test]
async fn a_collaborator_removed_while_waiting_hears_nothing_like_for_a_missing_record() {
    use bobbin_testkit::{did, nsid, rkey};

    const ROUTE: &str = "org.tangled.bobbin.awaitRecord";
    let w = world_with(|state| state.with_await_timeout(Duration::from_secs(1))).await;
    let token = w.minted(&w.helper).await;
    let headers = [(VIEWER_HEADER, token.as_str())];
    let ask = |repo: &str| format!("uri=at://{repo}/org.tangled.track.ticket/3knew");
    let (private, unknown) = (ask(PRIVATE), ask(UNKNOWN));
    let (removed, missing, ()) = tokio::join!(
        w.viewing(ROUTE, &private, &headers),
        w.viewing(ROUTE, &unknown, &headers),
        async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            w.private.delete_record(
                &did(PRIVATE),
                &nsid("org.tangled.graph.collaborator"),
                &rkey(HELPER),
            );
            let ticket = common::ticket(false);
            put_private(
                &w.private,
                PRIVATE,
                "org.tangled.track.ticket",
                "3knew",
                ticket,
            );
        },
    );
    let missing = snapshot(missing, UNKNOWN).await;
    assert_eq!(missing.0, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(snapshot(removed, PRIVATE).await, missing);
}

#[tokio::test]
async fn a_member_waiting_while_a_change_is_pulled_hears_the_record() {
    let w = world_with(|state| state.with_await_timeout(Duration::from_secs(5))).await;
    let repo = Did::new_owned(PRIVATE).unwrap();
    let rev = |rev: &str| jacquard_common::types::tid::Tid::new(rev).unwrap();
    w.private.set_watermark(&repo, rev("3kzzzzzzzzzz2"));
    // each change makes the waiter wait again, even after an earlier one was pulled past
    for (rkey, changed) in [("3knew", "3lzzzzzzzzzz2"), ("i1", "3mzzzzzzzzzz2")] {
        w.private
            .notice(std::slice::from_ref(&repo), Some(&rev(changed)));
        let query = format!("uri=at://{PRIVATE}/org.tangled.track.ticket/{rkey}");
        let started = Instant::now();
        let (answer, ()) = tokio::join!(
            w.get("org.tangled.bobbin.awaitRecord", &query, Some(&w.owner)),
            async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let ticket = common::ticket(false);
                put_private(
                    &w.private,
                    PRIVATE,
                    "org.tangled.track.ticket",
                    rkey,
                    ticket,
                );
                w.private.set_watermark(&repo, rev(changed));
            },
        );
        assert_eq!(answer.status(), StatusCode::OK, "{rkey}");
        assert!(started.elapsed() < Duration::from_secs(5), "{rkey}");
        let body = to_bytes(answer.into_body(), 1 << 20).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["status"], "indexed", "{rkey}");
    }
}

async fn reads_by(
    w: &World,
    viewer: &ServiceSigner,
) -> Vec<(StatusCode, Vec<(String, String)>, String)> {
    let reads = owner_reads();
    let asks = reads.iter().map(|(route, query)| async move {
        snapshot(w.get(route, query, Some(viewer)).await, PRIVATE).await
    });
    futures::future::join_all(asks).await
}

fn changing_roster(w: &World) -> Did<DefaultStr> {
    let repo = Did::new_owned(PRIVATE).unwrap();
    let rev = |rev: &str| jacquard_common::types::tid::Tid::new(rev).unwrap();
    w.private.set_watermark(&repo, rev("3kzzzzzzzzzz2"));
    w.private
        .notice(std::slice::from_ref(&repo), Some(&rev("3lzzzzzzzzzz2")));
    repo
}

fn pulled_past_the_change(w: &World, repo: &Did<DefaultStr>) {
    let rev = jacquard_common::types::tid::Tid::new("3lzzzzzzzzzz2").unwrap();
    w.private.set_watermark(repo, rev);
}

#[tokio::test]
async fn a_member_asking_while_the_roster_changes_is_answered_once_the_pull_lands() {
    let w = world().await;
    let settled = reads_by(&w, &w.owner).await;
    let repo = changing_roster(&w);
    let (answers, ()) = tokio::join!(reads_by(&w, &w.owner), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        pulled_past_the_change(&w, &repo);
    });
    for (((route, _), settled), answer) in owner_reads().iter().zip(&settled).zip(&answers) {
        assert_ne!(answer.0, StatusCode::NOT_FOUND, "{route}");
        assert_eq!(answer.0, settled.0, "{route}");
    }
}

#[tokio::test]
async fn a_member_removed_while_waiting_is_answered_like_a_stranger() {
    let w = world().await;
    let stranger = reads_by(&w, &w.stranger).await;
    let repo = changing_roster(&w);
    let (answers, ()) = tokio::join!(reads_by(&w, &w.helper), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        w.private.delete_record(
            &repo,
            &bobbin_testkit::nsid("org.tangled.graph.collaborator"),
            &bobbin_testkit::rkey(HELPER),
        );
        pulled_past_the_change(&w, &repo);
    });
    for (((route, _), stranger), answer) in owner_reads().iter().zip(&stranger).zip(&answers) {
        assert_eq!(answer, stranger, "{route}");
    }
}

#[tokio::test]
async fn a_member_whose_pull_never_lands_hears_the_repo_is_updating() {
    let w = world().await;
    changing_roster(&w);
    for (route, answer) in owner_reads().iter().zip(reads_by(&w, &w.owner).await) {
        let body: Value = serde_json::from_str(&answer.2).unwrap();
        assert_eq!(answer.0, StatusCode::SERVICE_UNAVAILABLE, "{route:?}");
        assert_eq!(body["error"], "SpaceUpdating", "{route:?}");
    }
}

#[tokio::test]
async fn a_stranger_hears_nothing_while_the_roster_changes() {
    let w = world().await;
    let settled = reads_by(&w, &w.stranger).await;
    changing_roster(&w);
    let started = Instant::now();
    let answers = reads_by(&w, &w.stranger).await;
    assert!(started.elapsed() < Duration::from_secs(1));
    for (((route, _), settled), answer) in owner_reads().iter().zip(&settled).zip(&answers) {
        assert_eq!(answer, settled, "{route}");
    }
}

#[tokio::test]
async fn a_member_writing_while_the_roster_changes_hears_the_repo_is_updating() {
    let w = world().await;
    changing_roster(&w);
    let owner = push(&w.owner, PUSH, now());
    let stranger = push(&w.stranger, PUSH, now());
    let writes = [
        (
            MERGE,
            merge_of(PRIVATE, PRIVATE),
            merge_of(UNKNOWN, UNKNOWN),
        ),
        (DELETE, delete_of(PRIVATE), delete_of(UNKNOWN)),
    ];
    for (method, private, unknown) in &writes {
        let asked = w.asked().await.len();
        let started = Instant::now();
        let answer = snapshot(w.post(method, "", private, Some(&owner)).await, PRIVATE).await;
        assert!(started.elapsed() < Duration::from_secs(1), "{method}");
        assert_eq!(answer.0, StatusCode::SERVICE_UNAVAILABLE, "{method}");
        assert!(answer.2.contains("\"SpaceUpdating\""), "{method}");
        assert_eq!(w.asked().await.len(), asked, "{method} reached the mirror");
        let refused = w.post(method, "", private, Some(&stranger)).await;
        let missing = w.post(method, "", unknown, Some(&stranger)).await;
        assert_eq!(
            snapshot(refused, PRIVATE).await,
            snapshot(missing, UNKNOWN).await,
            "{method}"
        );
    }
}

#[tokio::test]
async fn a_member_enriching_while_the_roster_changes_hears_the_repo_is_updating() {
    let w = world_with(|state| state.with_update_wait(Duration::ZERO)).await;
    changing_roster(&w);
    let token = w.minted(&w.owner).await;
    for (route, query) in owner_reads() {
        let answer = w
            .enriching(route, &query, &[(VIEWER_HEADER, token.as_str())])
            .await;
        let answer = snapshot(answer, PRIVATE).await;
        assert_eq!(answer.0, StatusCode::SERVICE_UNAVAILABLE, "{route}");
        assert!(answer.2.contains("\"SpaceUpdating\""), "{route}");
    }
}

async fn awaited(w: &World, repo: &str, viewer: Option<&ServiceSigner>) -> Response<Body> {
    let query = format!("uri=at://{repo}/org.tangled.track.ticket/3knew");
    w.get("org.tangled.bobbin.awaitRecord", &query, viewer)
        .await
}

#[tokio::test]
async fn a_member_sees_the_artifacts_on_a_private_repos_tags() {
    let w = world().await;
    let tags = json!({ "tags": [{ "name": "v1", "oid": TAGGED }] });
    Mock::given(method("GET"))
        .and(wiremock::matchers::path(format!("/xrpc/{TAGS}")))
        .and(wiremock::matchers::header_exists("authorization"))
        .respond_with(ResponseTemplate::new(200).set_body_json(tags))
        .with_priority(1)
        .mount(&w.km)
        .await;
    let response = w
        .get(TAGS, &format!("repo={PRIVATE}"), Some(&w.owner))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    let artifacts: Vec<_> = body["tags"][0]["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|artifact| artifact["uri"].as_str().unwrap())
        .collect();
    assert_eq!(
        artifacts,
        [format!(
            "at://{PRIVATE}/org.tangled.repo.artifact/3kartifact"
        )]
    );
}

#[tokio::test]
async fn a_member_lists_a_private_repos_tickets_without_asking_the_mirror() {
    let w = world().await;
    let route = "org.tangled.repo.listIssues";
    let mut edited = common::ticket(false);
    edited["x-tngl-editor"] = json!(OWNER);
    put_private(
        &w.private,
        PRIVATE,
        "org.tangled.track.ticket",
        "i2",
        edited,
    );
    let response = w
        .get(route, &format!("subject={PRIVATE}"), Some(&w.owner))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    let items = body["items"].as_array().unwrap();
    let i1 = format!("at://{PRIVATE}/org.tangled.track.ticket/i1");
    let i2 = format!("at://{PRIVATE}/org.tangled.track.ticket/i2");
    let first = items.iter().find(|item| item["uri"] == json!(i1)).unwrap();
    assert_eq!(first["commentCount"], json!(1), "{body}");
    let second = items.iter().find(|item| item["uri"] == json!(i2)).unwrap();
    assert_eq!(second["author"], json!(OWNER), "{body}");
    let asked = w.km.received_requests().await.unwrap();
    let origins: Vec<_> = asked
        .iter()
        .filter(|request| request.url.path().ends_with("listRecordOrigins"))
        .map(|request| request.url.to_string())
        .collect();
    assert_eq!(origins, Vec::<String>::new());
    let response = w
        .get(
            route,
            &format!("subject={PRIVATE}&cursor=!"),
            Some(&w.owner),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_member_lists_a_private_repos_collaborators_like_a_public_ones() {
    let w = world().await;
    let route = "org.tangled.repo.listCollaborators";
    let response = w
        .get(route, &format!("subject={PRIVATE}"), Some(&w.owner))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    let subjects: Vec<_> = body["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| item["subject"].as_str().unwrap())
        .collect();
    assert_eq!(subjects, [HELPER], "{body}");
    let response = w
        .get(
            route,
            &format!("subject={PRIVATE}&cursor=!"),
            Some(&w.owner),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_refused_private_record_is_not_sent_to_slingshot() {
    let w = world().await;
    let query = |repo| format!("uri=at://{repo}/org.tangled.track.ticket/i1");
    let route = "org.tangled.track.getTicket";
    let refused = w.get(route, &query(PRIVATE), Some(&w.stranger)).await;
    let missing = w.get(route, &query(UNKNOWN), Some(&w.stranger)).await;
    let requests = w.slingshot.received_requests().await.unwrap();
    let sent: Vec<_> = requests
        .iter()
        .flat_map(|request| request.url.query_pairs())
        .filter_map(|(key, value)| (key == "repo").then_some(value))
        .collect();
    assert_eq!(sent, [UNKNOWN], "Slingshot received {:?}", requests);
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        snapshot(refused, PRIVATE).await,
        snapshot(missing, UNKNOWN).await
    );
}

#[tokio::test]
async fn a_repo_nobody_may_see_answers_without_leaving_bobbin() {
    let w = world().await;
    let route = "org.tangled.repo.getRepoByRepoDid";
    for (repo, viewer) in [
        (UNKNOWN, None),
        (PRIVATE, None),
        (PRIVATE, Some(&w.stranger)),
    ] {
        let response = w.get(route, &format!("repoDid={repo}"), viewer).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{repo}");
    }
    let asked = w.slingshot.received_requests().await.unwrap();
    let asked: Vec<_> = asked
        .iter()
        .map(|request| request.url.to_string())
        .collect();
    assert_eq!(asked, Vec::<String>::new());
}

#[tokio::test]
async fn a_member_searches_a_private_repo_and_anyone_else_finds_nothing() {
    let w = world().await;
    let search = |repo: &str| {
        format!("repo={repo}&nsid=org.tangled.track.ticket&kind=issue&q=tide%20is%3Aopen")
    };
    let route = "org.tangled.search.query";
    let response = w.get(route, &search(PRIVATE), Some(&w.owner)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    let found: Vec<_> = body["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["uri"].as_str().unwrap())
        .collect();
    assert_eq!(
        found,
        [format!("at://{PRIVATE}/org.tangled.track.ticket/i1")]
    );
    assert_eq!(body["hits"][0]["commentCount"], json!(1));
    assert_eq!(
        body["stateCounts"],
        json!({ "open": 1, "closed": 0, "completed": 0 })
    );
    for viewer in [Some(&w.stranger), None] {
        let refused = snapshot(w.get(route, &search(PRIVATE), viewer).await, PRIVATE).await;
        let missing = snapshot(w.get(route, &search(UNKNOWN), viewer).await, UNKNOWN).await;
        assert_eq!(refused, missing);
    }
}

#[tokio::test]
async fn a_member_reads_the_conversation_inside_a_private_repo() {
    let w = world().await;
    let (ticket, pull) = (
        format!("at://{PRIVATE}/org.tangled.track.ticket/i1"),
        format!("at://{PRIVATE}/org.tangled.track.ticket/p1"),
    );
    let reads = [
        (
            "org.tangled.feed.listComments",
            format!("subject={ticket}"),
            "org.tangled.feed.comment/3kcomment",
        ),
        (
            "org.tangled.feed.listReactions",
            format!("subject={ticket}"),
            "org.tangled.feed.reaction/3kknot",
        ),
        (
            "org.tangled.temp.review.listPatches",
            format!("ticket={pull}"),
            "org.tangled.review.patch/3kpatch",
        ),
        (
            "org.tangled.label.listDefinitions",
            format!("subject={PRIVATE}"),
            "org.tangled.label.definition/bug",
        ),
    ];
    let counts = [
        (
            "org.tangled.feed.countComments",
            format!("subject={ticket}"),
        ),
        (
            "org.tangled.feed.countReactions",
            format!("subject={ticket}"),
        ),
        (
            "org.tangled.label.countDefinitions",
            format!("subject={PRIVATE}"),
        ),
    ];
    for (viewer, member) in [
        (Some(&w.owner), true),
        (Some(&w.stranger), false),
        (None, false),
    ] {
        for (route, query, record) in &reads {
            let response = w.get(route, query, viewer).await;
            assert_eq!(response.status(), StatusCode::OK, "{route}");
            let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            let listed: Vec<_> = body["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item["uri"].as_str().unwrap().to_owned())
                .collect();
            let shown: Vec<_> = member
                .then(|| format!("at://{PRIVATE}/{record}"))
                .into_iter()
                .collect();
            assert_eq!(listed, shown, "{route} {member}");
        }
        for (route, query) in &counts {
            let response = w.get(route, query, viewer).await;
            let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["count"], json!(u64::from(member)), "{route} {member}");
        }
    }
}

#[tokio::test]
async fn a_reaction_inside_a_private_repo_shows_only_to_its_members() {
    let w = world().await;
    let (owner, stranger) = (w.minted(&w.owner).await, w.minted(&w.stranger).await);
    let ticket = format!("at://{PRIVATE}/org.tangled.track.ticket/i1");
    let string = format!("at://{STRANGER}/org.tangled.snippet.string/3kstr");
    let mine = |rkey: &str| format!("at://{OWNER}/org.tangled.feed.reaction/{rkey}");
    let (source, count, reactions) = (
        "org.tangled.feed.reaction:subject",
        "org.tangled.query.enrichResponse#count",
        "org.tangled.query.enrichResponse#reactions",
    );
    for (viewer, member) in [
        (Some(&owner), true),
        (Some(&stranger), false),
        (None, false),
    ] {
        let headers: Vec<_> = viewer
            .map(|token| (VIEWER_HEADER, token.as_str()))
            .into_iter()
            .collect();
        let response = w
            .enriching(
                "org.tangled.feed.listReactionsBy",
                &format!("subject={OWNER}"),
                &headers,
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        let payloads = |subject: &str| {
            let payloads = &body["data"][subject][source];
            let own = &payloads[reactions]["reactions"][0]["viewer"];
            let text = |field: &str| own[field].as_str().map(str::to_owned);
            (payloads[count].as_u64(), text("uri"), text("cid"))
        };
        let knot = format!("at://{PRIVATE}/org.tangled.feed.reaction/3kknot");
        assert_eq!(
            payloads(&ticket),
            (
                Some(u64::from(member)),
                member.then_some(knot),
                member.then(|| common::CID.to_owned())
            ),
            "{viewer:?}"
        );
        assert_eq!(
            payloads(&string),
            (
                Some(1),
                Some(mine("3kpublic")),
                Some(common::CID.to_owned())
            ),
            "{viewer:?}"
        );
    }
}

#[tokio::test]
async fn enrich_reads_as_nobody_for_a_pds_token() {
    let w = world().await;
    let (route, query) = (
        "org.tangled.repo.getRepoByRepoDid",
        format!("repoDid={PRIVATE}"),
    );
    let anonymous = snapshot(w.enriching(route, &query, &[]).await, PRIVATE).await;
    let bearer = format!("Bearer {}", viewer_token(&w.owner, BOBBIN, ENRICH));
    let token = w.minted(&w.owner).await;
    for headers in [
        vec![("authorization", bearer.as_str())],
        vec![
            ("authorization", bearer.as_str()),
            (VIEWER_HEADER, token.as_str()),
        ],
    ] {
        let asked = snapshot(w.enriching(route, &query, &headers).await, PRIVATE).await;
        assert_eq!(asked, anonymous, "{headers:?}");
    }
}

#[tokio::test]
async fn a_link_counts_the_cookie_only_from_a_viewer_page_or_the_address_bar() {
    let w = world().await;
    let cookie = format!("{HOST_COOKIE}={}", w.minted(&w.owner).await);
    let page = format!("{WEB}/nel/shell-cove");
    let page = ("referer", page.as_str());
    let cases: [(&[(&str, &str)], bool); 3] = [
        (&[("sec-fetch-site", "none")], true),
        (&[("sec-fetch-site", "same-site"), page], true),
        (&[], false),
    ];
    let query = format!("repoDid={PRIVATE}");
    for (sent, admitted) in cases {
        let mut headers = vec![("cookie", cookie.as_str())];
        headers.extend_from_slice(sent);
        let response = w
            .viewing("org.tangled.repo.getRepoByRepoDid", &query, &headers)
            .await;
        let read = response.status() == StatusCode::OK;
        let no_store = response
            .headers()
            .get("cache-control")
            .map(|v| v == "no-store");
        assert_eq!(
            (read, no_store),
            (admitted, admitted.then_some(true)),
            "{sent:?}"
        );
    }
}

#[tokio::test]
async fn the_cookie_that_counts_follows_the_scheme_of_the_page() {
    let w = world().await;
    let (owner, stranger) = (w.minted(&w.owner).await, w.minted(&w.stranger).await);
    let planted = format!("tangled.api.viewer={stranger}; {HOST_COOKIE}={owner}");
    let plain = format!("tangled.api.viewer={owner}");
    let host = format!("{HOST_COOKIE}={owner}");
    let query = format!("repoDid={PRIVATE}");
    for (origin, cookie, admitted) in [
        (WEB, &planted, true),
        (DEV, &plain, true),
        (DEV, &host, false),
    ] {
        let headers = [("cookie", cookie.as_str()), ("origin", origin)];
        let response = w
            .viewing("org.tangled.repo.getRepoByRepoDid", &query, &headers)
            .await;
        let read = response.status() == StatusCode::OK;
        assert_eq!(read, admitted, "{origin} {cookie}");
    }
}

#[tokio::test]
async fn a_personal_answer_to_a_token_viewer_is_private() {
    let w = world().await;
    let token = w.minted(&w.owner).await;
    let cookie = format!("{HOST_COOKIE}={token}");
    for (route, query) in [
        (
            "org.tangled.feed.getTimeline",
            "followingOnly=true".to_owned(),
        ),
        (
            "org.tangled.graph.listNetworkVouches",
            format!("actors={STRANGER}"),
        ),
    ] {
        let anonymous = w.viewing(route, &query, &[]).await;
        assert!(
            anonymous.headers().get("cache-control").is_none(),
            "{route}"
        );
        for headers in [
            vec![(VIEWER_HEADER, token.as_str())],
            vec![("cookie", cookie.as_str()), ("origin", WEB)],
        ] {
            let response = w.viewing(route, &query, &headers).await;
            assert_eq!(response.status(), StatusCode::OK, "{route}");
            assert_eq!(response.headers()["cache-control"], "private", "{route}");
        }
    }
}

fn set_cookie(response: &Response<Body>) -> Option<String> {
    let cookie = response.headers().get("set-cookie")?;
    Some(cookie.to_str().unwrap().to_owned())
}

#[tokio::test]
async fn the_owner_starts_a_viewer_session_from_a_listed_origin() {
    let w = world().await;
    let mint = viewer_token(&w.owner, BOBBIN, CREATE_SESSION);
    let response = w.session(CREATE_SESSION, Some(WEB), Some(&mint)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers();
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(headers["access-control-allow-origin"], WEB);
    assert_eq!(headers["access-control-allow-credentials"], "true");
    let cookie = set_cookie(&response).unwrap();
    let (token, attributes) = cookie
        .strip_prefix("__Host-tangled.api.viewer=")
        .and_then(|cookie| cookie.split_once("; "))
        .unwrap();
    assert_eq!(
        attributes,
        format!("HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age={WEEK}")
    );
    assert_eq!(claims(token)["sub"], OWNER);
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body.as_object().unwrap().len(), 1, "{body}");
    let expires_at = chrono::DateTime::parse_from_rfc3339(body["expiresAt"].as_str().unwrap());
    assert_eq!(
        expires_at.unwrap().timestamp(),
        claims(token)["exp"].as_i64().unwrap()
    );
}

#[tokio::test]
async fn ending_a_viewer_session_clears_the_cookie_it_set() {
    let w = world().await;
    for (origin, cleared_as) in [
        (
            WEB,
            "__Host-tangled.api.viewer=; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=0",
        ),
        (
            DEV,
            "tangled.api.viewer=; HttpOnly; SameSite=Lax; Path=/xrpc; Max-Age=0",
        ),
    ] {
        let mint = viewer_token(&w.owner, BOBBIN, CREATE_SESSION);
        let set = set_cookie(&w.session(CREATE_SESSION, Some(origin), Some(&mint)).await).unwrap();
        let response = w.session(DELETE_SESSION, Some(origin), None).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let cleared = set_cookie(&response).unwrap();
        assert_eq!(cleared, cleared_as);
        let (pair, set) = set.split_once("; ").unwrap();
        let (_, attributes) = cleared_as.split_once("; ").unwrap();
        assert_eq!(pair.split('=').next(), cleared_as.split('=').next());
        assert_eq!(
            set.replace(&format!("Max-Age={WEEK}"), "Max-Age=0"),
            attributes
        );
    }
}

#[tokio::test]
async fn code_search_is_public_only() {
    let (owner, stranger) = (signer(OWNER, 3, None), signer(STRANGER, 4, None));
    let (_plc, directory) = plc_directory(&[&owner, &stranger]).await;
    let (km, slingshot, zoekt) = (
        MockServer::start().await,
        MockServer::start().await,
        MockServer::start().await,
    );
    let template = format!("https://tangled.org/{PRIVATE}/blob/{{{{.Version}}}}/{{{{.Path}}}}");
    let reply = json!({ "Result": {
        "Files": [{ "FileName": "README.md", "Repository": "reef", "ChunkMatches": [] }],
        "RepoURLs": { "reef": template },
    } });
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(reply))
        .mount(&zoekt)
        .await;
    let edges = Arc::new(EdgeStore::new(RuntimeHasher::default()));
    let private = Arc::new(private_index(PRIVATE, OWNER, HELPER));
    let search = CodeSearch::new(&Url::parse(&zoekt.uri()).unwrap()).unwrap();
    let state =
        state(&km, &slingshot, directory, edges, private).with_codesearch(Some(Arc::new(search)));
    let app = router(state);
    let get = |who, query: &str| {
        let token = viewer_token(who, BOBBIN, SEARCH_CODE);
        let request = Request::get(format!("/xrpc/{SEARCH_CODE}?{query}"))
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        app.clone().oneshot(request)
    };
    let mut statuses = Vec::new();
    for viewer in [&owner, &stranger] {
        for repo in [PRIVATE, UNKNOWN] {
            let response = get(viewer, &format!("q=privateQuery&repo={repo}"))
                .await
                .unwrap();
            statuses.push(response.status());
        }
    }
    let requests = zoekt.received_requests().await.unwrap();
    let bodies: Vec<_> = requests
        .iter()
        .map(|r| String::from_utf8_lossy(&r.body))
        .collect();
    assert!(bodies.is_empty(), "zoekt received {bodies:?}");
    assert_eq!(statuses, [StatusCode::NOT_FOUND; 4]);

    for viewer in [&owner, &stranger] {
        let response = get(viewer, "q=tide").await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert!(body["results"].as_array().unwrap().is_empty(), "{body}");
    }
}

#[tokio::test]
async fn no_viewer_token_is_minted_without_a_service_key() {
    let owner = signer(OWNER, 3, None);
    let (_plc, directory) = plc_directory(&[&owner]).await;
    let (km, slingshot) = (MockServer::start().await, MockServer::start().await);
    let edges = Arc::new(EdgeStore::new(RuntimeHasher::default()));
    let private = Arc::new(PrivateIndex::new());
    let state = state(&km, &slingshot, directory, edges, private).with_signer(None);
    let mint = viewer_token(&owner, BOBBIN, CREATE_VIEWER_TOKEN);
    let request = Request::post(format!("/xrpc/{CREATE_VIEWER_TOKEN}"))
        .header("authorization", format!("Bearer {mint}"))
        .body(Body::empty())
        .unwrap();
    let response = router(state).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
}

fn viewer_token(viewer: &ServiceSigner, audience: &str, lxm: &str) -> String {
    viewer.token(
        &Did::new_owned(audience).unwrap(),
        &Nsid::new_owned(lxm).unwrap(),
        now(),
    )
}

fn dated(who: &ServiceSigner, audience: &str, lxm: &str, iat: u64, exp: u64) -> String {
    let claims = json!({
        "iss": who.did().as_str(),
        "aud": audience,
        "lxm": lxm,
        "iat": iat,
        "exp": exp,
        "jti": format!("{iat}-{exp}"),
    });
    service_jwt::sign(who, "JWT", &claims)
}

fn push(who: &ServiceSigner, lxm: &str, at: u64) -> String {
    who.token(
        &Did::new_owned(KNOT).unwrap(),
        &Nsid::new_owned(lxm).unwrap(),
        at,
    )
}

fn aimed(who: &ServiceSigner, audience: &str) -> String {
    who.token(
        &Did::new_owned(audience).unwrap(),
        &Nsid::new_owned(PUSH).unwrap(),
        now(),
    )
}

fn merge_of(target: &str, source: &str) -> String {
    serde_json::json!({
        "target": {"repo": target, "branch": "main", "commit": "a"},
        "source": {"repo": source, "commit": "b"},
        "style": "merge"
    })
    .to_string()
}

fn delete_of(repo: &str) -> String {
    serde_json::json!({"repo": repo, "branch": "tide"}).to_string()
}

fn vouched(request: &wiremock::Request) -> Vec<String> {
    request
        .url
        .query_pairs()
        .filter(|(k, _)| k == "token")
        .map(|(_, v)| v.into_owned())
        .collect()
}

#[tokio::test]
async fn the_owners_private_write_reaches_the_mirror_with_a_token_for_that_repo_and_method() {
    let w = world().await;
    let owner = push(&w.owner, PUSH, now());
    for (method, body) in [
        (MERGE, merge_of(PRIVATE, PRIVATE)),
        (DELETE, delete_of(PRIVATE)),
    ] {
        let response = w.post(method, "", &body, Some(&owner)).await;
        assert_eq!(response.status(), StatusCode::OK, "{method}");
        assert_eq!(response.headers()["cache-control"], "no-store", "{method}");
        let asked = w.asked().await;
        let request = asked.last().unwrap();
        assert_eq!(request.url.path(), format!("/xrpc/{method}"));
        assert_eq!(request.headers["authorization"], format!("Bearer {owner}"));
        assert_eq!(request.body, body.as_bytes());
        let tokens = vouched(request);
        assert_eq!(tokens.len(), 1, "{method}");
        let claims = claims(&tokens[0]);
        assert_eq!(claims["iss"], BOBBIN);
        assert_eq!(claims["aud"], MIRROR);
        assert_eq!(claims["lxm"], method);
        assert_eq!(claims["repos"], serde_json::json!([PRIVATE]));
        assert!(claims["exp"].as_u64().unwrap() <= now() + 61);
    }
}

#[tokio::test]
async fn a_refused_private_write_is_answered_as_one_to_an_unknown_repo() {
    let w = world().await;
    let owner = push(&w.owner, PUSH, now());
    let stranger = push(&w.stranger, PUSH, now());
    let mut forged: Vec<&str> = owner.splitn(3, '.').take(2).collect();
    forged.push(stranger.rsplit('.').next().unwrap());
    let forged = forged.join(".");
    let pushes = [
        Some(stranger.clone()),
        Some(forged),
        Some(push(&w.owner, PUSH, now() - 3600)),
        Some(dated(&w.owner, KNOT, PUSH, now() + 3600, now() + 3660)),
        Some(dated(&w.owner, KNOT, PUSH, now(), now() + 301)),
        Some(push(&w.owner, "org.tangled.git.uploadPack", now())),
        Some(aimed(&w.owner, "did:web:knot.example")),
        Some("not a jwt".to_owned()),
        None,
    ];
    let writes = [
        (
            MERGE,
            merge_of(PRIVATE, PRIVATE),
            merge_of(UNKNOWN, UNKNOWN),
        ),
        (DELETE, delete_of(PRIVATE), delete_of(UNKNOWN)),
    ];
    for push in &pushes {
        for (method, private, unknown) in &writes {
            let private = w.post(method, "", private, push.as_deref()).await;
            let unknown = w.post(method, "", unknown, push.as_deref()).await;
            assert_eq!(
                snapshot(private, PRIVATE).await,
                snapshot(unknown, UNKNOWN).await,
                "{method} {push:?}"
            );
        }
    }
    let asked = w.asked().await;
    assert!(!asked.is_empty());
    assert!(asked.iter().all(|request| vouched(request).is_empty()));
}

#[tokio::test]
async fn a_push_aimed_at_the_repo_itself_is_vouched_for_like_one_at_its_knot() {
    let w = world().await;
    for audience in [KNOT, "did:web:KNOT.oyster.cafe", PRIVATE] {
        let token = aimed(&w.owner, audience);
        w.post(DELETE, "", &delete_of(PRIVATE), Some(&token)).await;
        let asked = w.asked().await;
        assert_eq!(vouched(asked.last().unwrap()).len(), 1, "{audience}");
    }
}

#[tokio::test]
async fn a_push_token_is_read_whatever_the_case_of_its_scheme() {
    let w = world().await;
    let owner = push(&w.owner, PUSH, now());
    let request = Request::post(format!("/xrpc/{DELETE}"))
        .header("content-type", "application/json")
        .header("authorization", format!("bearer {owner}"))
        .body(Body::from(delete_of(PRIVATE)))
        .unwrap();
    w.app.clone().oneshot(request).await.unwrap();
    let asked = w.asked().await;
    assert_eq!(vouched(asked.last().unwrap()).len(), 1);
}

#[tokio::test]
async fn a_token_that_expired_inside_the_clock_skew_still_reads_once() {
    let w = world().await;
    let token = dated(&w.owner, BOBBIN, BRANCHES, now() - 90, now() - 30);
    let query = format!("repo={PRIVATE}");
    let first = w.bearing(BRANCHES, &query, Some(&token)).await;
    assert_eq!(first.status(), StatusCode::OK);
    let again = w.bearing(BRANCHES, &query, Some(&token)).await;
    assert_eq!(again.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_client_sent_token_never_rides_a_write() {
    let w = world().await;
    let body = delete_of(PRIVATE);
    w.post(
        DELETE,
        "token=forged",
        &body,
        Some(&push(&w.owner, PUSH, now())),
    )
    .await;
    w.post(
        DELETE,
        "token=forged",
        &body,
        Some(&push(&w.stranger, PUSH, now())),
    )
    .await;
    let asked = w.asked().await;
    let tokens: Vec<_> = asked.iter().map(vouched).collect();
    assert_eq!(tokens[0].len(), 1);
    assert_ne!(tokens[0][0], "forged");
    assert!(tokens[1].is_empty());
}

#[tokio::test]
async fn a_write_that_isnt_within_one_private_repo_carries_no_token() {
    let w = world().await;
    let owner = push(&w.owner, PUSH, now());
    for (method, body) in [
        (MERGE, merge_of(PRIVATE, PUBLIC)),
        (MERGE, merge_of(PUBLIC, PRIVATE)),
        ("org.tangled.temp.git.syncFork", delete_of(PRIVATE)),
    ] {
        w.post(method, "", &body, Some(&owner)).await;
    }
    assert!(
        w.asked()
            .await
            .iter()
            .all(|request| vouched(request).is_empty())
    );
}

#[tokio::test]
async fn a_public_write_is_forwarded_as_it_came() {
    let w = world().await;
    let owner = push(&w.owner, PUSH, now());
    let body = merge_of(PUBLIC, PUBLIC);
    let response = w.post(MERGE, "", &body, Some(&owner)).await;
    assert!(response.headers().get("cache-control").is_none());
    let asked = w.asked().await;
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].url.query(), None);
    assert_eq!(asked[0].headers["authorization"], format!("Bearer {owner}"));
    assert_eq!(asked[0].body, body.as_bytes());
}
