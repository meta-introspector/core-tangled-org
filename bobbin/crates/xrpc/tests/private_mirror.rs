use std::sync::Arc;

use axum::body::{Body, to_bytes};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bobbin_edge_index::{CoverageWatch, EdgeStore};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{OsEntropy, ReqwestHttp, RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_space_sync::{PrivateIndex, ServiceSigner};
use bobbin_xrpc::{AppState, router};
use http::{Request, Response, StatusCode};
use jacquard_common::DefaultStr;
use jacquard_common::deps::fluent_uri::Uri;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_identity::JacquardResolver;
use jacquard_identity::resolver::PlcSource;
use k256::ecdsa::SigningKey;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tower::ServiceExt;
use url::Url;
use wiremock::matchers::method;
use wiremock::{Match, Mock, MockServer, ResponseTemplate};

mod common;
use common::{CID, seed_edge, ticket};

const BOBBIN: &str = "did:web:bobbin.example";
const MIRROR: &str = "did:web:mirror.example";
const OWNER: &str = "did:plc:nel";
const STRANGER: &str = "did:plc:squid";
const PRIVATE: &str = "did:plc:reef";
const PUBLIC: &str = "did:plc:kelp";
const UNKNOWN: &str = "did:plc:nobody";
const HELPER: &str = "did:plc:helper";
const MANIFEST: &str = "org.tangled.repo.manifest";
const COLLABORATOR: &str = "org.tangled.graph.collaborator";
const TICKET: &str = "org.tangled.track.ticket";
const BRANCHES: &str = "org.tangled.temp.git.listBranches";
const MERGE_BASE: &str = "org.tangled.temp.git.getMergeBase";
const TAGS: &str = "org.tangled.temp.git.listTags";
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
const READS: &[&str] = &[
    "org.tangled.temp.git.getTree",
    "org.tangled.temp.git.getBlob",
    "org.tangled.temp.git.listCommits",
];
const COMMIT: &str = "6f1d3a2b4c5d6e7f8091a2b3c4d5e6f708192a3b";

fn signer(did: &str, seed: u8) -> ServiceSigner {
    let key = SigningKey::from_slice(&[seed; 32]).unwrap();
    let mut bytes = vec![0x81, 0x26];
    bytes.extend_from_slice(&key.to_bytes());
    ServiceSigner::new(
        Did::new_owned(did).unwrap(),
        &format!("z{}", bs58::encode(bytes).into_string()),
        None,
        &OsEntropy,
    )
    .unwrap()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn claims(token: &str) -> Value {
    let payload = token.split('.').nth(1).expect("a jwt has a payload");
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap()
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
    km: MockServer,
    owner: ServiceSigner,
    stranger: ServiceSigner,
    _plc: MockServer,
    _slingshot: MockServer,
}

fn private_index() -> PrivateIndex {
    let index = PrivateIndex::new();
    let reef = Did::<DefaultStr>::new_owned(PRIVATE).unwrap();
    index.note_space(Url::parse("https://knot.oyster.cafe").unwrap(), &reef, None);
    for (collection, rkey, value) in [
        (
            MANIFEST,
            "self",
            json!({
                "$type": MANIFEST,
                "declaration": {"owner": OWNER, "name": "Shell-Cove"},
                "createdAt": "2026-11-10T00:00:00Z"
            }),
        ),
        (COLLABORATOR, HELPER, json!({"$type": COLLABORATOR})),
        (TICKET, "i1", ticket(false)),
        (TICKET, "p1", ticket(true)),
    ] {
        index.put_record(
            &reef,
            bobbin_types::record::RecordBody {
                uri: jacquard_common::types::string::AtUri::<DefaultStr>::from_parts_owned(
                    PRIVATE, collection, rkey,
                )
                .unwrap(),
                cid: jacquard_common::types::string::Cid::<DefaultStr>::new_owned(CID.as_bytes())
                    .unwrap(),
                value: bytes::Bytes::from(value.to_string()),
            },
        );
    }
    index
}

async fn world() -> World {
    let plc = MockServer::start().await;
    let (owner, stranger) = (signer(OWNER, 3), signer(STRANGER, 4));
    for (did, who) in [(OWNER, &owner), (STRANGER, &stranger)] {
        Mock::given(method("GET"))
            .and(wiremock::matchers::path(format!("/{did}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(who.did_document()))
            .mount(&plc)
            .await;
    }
    let directory =
        JacquardResolver::new(ReqwestHttp::new(reqwest::Client::new()), Default::default())
            .with_plc_source(PlcSource::PlcDirectory {
                base: Uri::parse(format!("{}/", plc.uri()).as_str())
                    .unwrap()
                    .to_owned(),
            });
    let edges = Arc::new(EdgeStore::new(RuntimeHasher::default()));
    seed_edge(&edges, "sh.tangled.repo.source", PRIVATE, "did:plc:forker");
    seed_edge(
        &edges,
        "org.tangled.feed.subscription",
        PRIVATE,
        "did:plc:watcher",
    );
    let slingshot = MockServer::start().await;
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
    Mock::given(Missing)
        .respond_with(ResponseTemplate::new(404).set_body_raw(
            r#"{"error":"RepoNotFound","message":"repository not found"}"#,
            "application/json",
        ))
        .with_priority(1)
        .mount(&km)
        .await;
    let clock = Arc::new(SystemClock::new());
    let mirror = bobbin_knot_proxy::MirrorProxy::new(
        &Url::parse(&km.uri()).unwrap(),
        clock.clone(),
        RuntimeHasher::default(),
    )
    .unwrap();
    let (notices, _inbox) = mpsc::channel(1);
    let state = AppState::new(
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
    .with_private(Arc::new(private_index()))
    .with_signer(Some(Arc::new(signer(BOBBIN, 5))))
    .with_mirror(Some(Arc::new(mirror)))
    .with_mirror_notices(Did::new_owned(MIRROR).unwrap(), notices);
    World {
        app: router(state),
        km,
        owner,
        stranger,
        _plc: plc,
        _slingshot: slingshot,
    }
}

impl World {
    async fn get(
        &self,
        method: &str,
        query: &str,
        viewer: Option<&ServiceSigner>,
    ) -> Response<Body> {
        let mut request = Request::get(format!("/xrpc/{method}?{query}"));
        if let Some(viewer) = viewer {
            let token = viewer.token(
                &Did::new_owned(BOBBIN).unwrap(),
                &Nsid::new_owned(method).unwrap(),
                now(),
            );
            request = request.header("authorization", format!("Bearer {token}"));
        }
        self.app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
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
async fn a_viewer_of_a_private_repo_is_forwarded_with_a_token_for_that_method() {
    let w = world().await;
    let response = w
        .get(BRANCHES, &format!("repo={PRIVATE}"), Some(&w.owner))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let asked = w.asked().await;
    let token = mirror_token(asked.last().expect("the mirror was asked")).expect("a token");
    let claims = claims(&token);
    assert_eq!(claims["iss"], BOBBIN);
    assert_eq!(claims["aud"], MIRROR);
    assert_eq!(claims["lxm"], BRANCHES);
    assert_eq!(claims["repo"], PRIVATE);
    assert!(claims["exp"].as_u64().unwrap() <= now() + 61);
}

#[tokio::test]
async fn a_request_naming_two_repos_is_forwarded_without_a_token() {
    let w = world().await;
    let queries = [
        (
            MERGE_BASE,
            format!("repos={PRIVATE}&repos={PUBLIC}&base=a&head=b"),
        ),
        (
            MERGE_BASE,
            format!("repos={PUBLIC}&repos={PRIVATE}&base=a&head=b"),
        ),
        (
            "sh.tangled.git.temp2.getDiff",
            format!("baseRepo={PUBLIC}&baseCommit=a&headRepo={PRIVATE}&headCommit=b"),
        ),
    ];
    for (method, query) in &queries {
        let response = w.get(method, query, Some(&w.owner)).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{query}");
    }
    let same = format!("repos={PRIVATE}&repos={PRIVATE}&base=a&head=b");
    w.get(MERGE_BASE, &same, Some(&w.owner)).await;
    let asked = w.asked().await;
    let (alone, pairs) = asked.split_last().unwrap();
    assert!(pairs.iter().all(|request| mirror_token(request).is_none()));
    let token = mirror_token(alone).expect("a repo twice is one repo");
    assert_eq!(claims(&token)["repo"], PRIVATE);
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
async fn a_private_answer_is_no_store_whatever_the_mirror_says() {
    let w = world().await;
    for (method, query) in [
        (BRANCHES, format!("repo={PRIVATE}")),
        (TAGS, format!("repo={PRIVATE}")),
        (
            MERGE_BASE,
            format!("repos={PRIVATE}&repos={PRIVATE}&base=a&head=b"),
        ),
    ] {
        let response = w.get(method, &query, Some(&w.owner)).await;
        assert_eq!(response.status(), StatusCode::OK, "{method}");
        assert_eq!(response.headers()["cache-control"], "no-store", "{method}");
    }
}

#[tokio::test]
async fn the_compare_routes_are_guarded_by_every_repo_they_name() {
    let w = world().await;
    let diff = "sh.tangled.git.temp2.getDiff";
    let merge_check = "sh.tangled.git.temp2.mergeCheck";
    let queries = [
        (
            diff,
            format!("baseRepo={PRIVATE}&baseCommit=a&headRepo={PRIVATE}&headCommit=b"),
            true,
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
    ];
    for (method, query, one_repo) in &queries {
        let response = w.get(method, query, Some(&w.stranger)).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{query}");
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
    assert_eq!(asked.len(), queries.len() * 2);
    for (i, request) in asked.iter().enumerate() {
        let (_, _, one_repo) = queries[i / 2];
        let viewer_gets_token = i % 2 == 1 && one_repo;
        assert_eq!(
            mirror_token(request).is_some(),
            viewer_gets_token,
            "{request:?}"
        );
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

fn asks(repo: &str) -> Vec<(&'static str, String)> {
    let mut asks: Vec<_> = [BRANCHES, TAGS]
        .into_iter()
        .chain(READS.iter().copied())
        .map(|method| (method, format!("repo={repo}&repos={repo}&ref=main&path=a")))
        .collect();
    asks.push((
        MERGE_BASE,
        format!("repos={PUBLIC}&repos={repo}&base=a&head=b"),
    ));
    asks.push((
        "sh.tangled.git.temp2.getDiff",
        format!("baseRepo={PUBLIC}&baseCommit=a&headRepo={repo}&headCommit=b"),
    ));
    asks.push((
        "sh.tangled.git.temp2.mergeCheck",
        format!("targetRepo={repo}&targetCommit=a&sourceRepo={PUBLIC}&sourceCommit=b"),
    ));
    for rev in [COMMIT, "main"] {
        asks.push((ARCHIVE, format!("repo={repo}&ref={rev}&prefix=x")));
    }
    asks
}

#[tokio::test]
async fn a_refused_private_repo_is_answered_as_a_missing_one() {
    let w = world().await;
    for viewer in [None, Some(&w.stranger)] {
        for ((method, private), (_, unknown)) in asks(PRIVATE).into_iter().zip(asks(UNKNOWN)) {
            let refused = snapshot(w.get(method, &private, viewer).await, PRIVATE).await;
            let missing = snapshot(w.get(method, &unknown, viewer).await, UNKNOWN).await;
            assert_eq!(refused, missing, "{method} {private}");
        }
    }
    let asked = w.asked().await;
    assert!(!asked.is_empty());
    assert!(asked.iter().all(|request| mirror_token(request).is_none()));
}

#[tokio::test]
async fn a_private_archive_redirect_names_its_repo_and_ref_and_is_no_store() {
    let w = world().await;
    for rev in [COMMIT, "main"] {
        let query = format!("repo={PRIVATE}&ref={rev}&format=zip&prefix=src");
        let response = w.get(ARCHIVE, &query, Some(&w.owner)).await;
        assert_eq!(response.status(), StatusCode::FOUND, "{rev}");
        assert_eq!(response.headers()["cache-control"], "no-store", "{rev}");
        let location = Url::parse(response.headers()["location"].to_str().unwrap()).unwrap();
        let pairs: Vec<(String, String)> = location.query_pairs().into_owned().collect();
        let token = &pairs.iter().find(|(k, _)| k == "token").expect("a token").1;
        let claims = claims(token);
        assert_eq!(claims["iss"], BOBBIN);
        assert_eq!(claims["aud"], MIRROR);
        assert_eq!(claims["lxm"], ARCHIVE);
        assert_eq!(claims["repo"], PRIVATE);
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
async fn a_client_supplied_token_param_never_rides_a_private_redirect() {
    let w = world().await;
    let query = format!("repo={PRIVATE}&ref=main&prefix=x&token=forged");
    let response = w.get(ARCHIVE, &query, Some(&w.owner)).await;
    let location = Url::parse(response.headers()["location"].to_str().unwrap()).unwrap();
    let tokens: Vec<_> = location
        .query_pairs()
        .filter(|(k, _)| k == "token")
        .collect();
    assert_eq!(tokens.len(), 1);
    assert_ne!(tokens[0].1, "forged");
}

#[tokio::test]
async fn a_public_archive_redirect_carries_no_token() {
    let w = world().await;
    let query = format!("repo={PUBLIC}&ref={COMMIT}&prefix=x");
    let response = w.get(ARCHIVE, &query, None).await;
    assert_eq!(response.status(), StatusCode::FOUND);
    assert_eq!(response.headers()["cache-control"], "public, max-age=86400");
    let location = Url::parse(response.headers()["location"].to_str().unwrap()).unwrap();
    assert!(location.query_pairs().all(|(k, _)| k != "token"));
    let _ = to_bytes(response.into_body(), 1024).await;
}

#[tokio::test]
async fn a_refused_viewer_reads_what_an_unknown_repo_has_and_the_owner_reads_it_uncached() {
    let w = world().await;
    for (route, template) in PRIVATE_READS {
        let query =
            |repo: &str, name: &str| template.replace("{repo}", repo).replace("{name}", name);
        let unknown = w
            .get(route, &query(UNKNOWN, "Nope"), Some(&w.stranger))
            .await;
        let unknown = snapshot(unknown, UNKNOWN).await;
        let refused = w
            .get(route, &query(PRIVATE, "Shell-Cove"), Some(&w.stranger))
            .await;
        assert_eq!(snapshot(refused, PRIVATE).await, unknown, "{route}");
        let admitted = w
            .get(route, &query(PRIVATE, "Shell-Cove"), Some(&w.owner))
            .await;
        let admitted = snapshot(admitted, PRIVATE).await;
        assert_ne!(admitted, unknown, "{route}");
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
