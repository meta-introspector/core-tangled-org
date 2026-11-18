use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use leak_testkit::{Caller, Lexicons, Method, Pool, Report, Request, Service};
use serde_json::{Value, json};

const PRIVATE: &str = "did:plc:private1";
const OWN: &str = "did:plc:ownrepo1";
const PUBLIC: &str = "did:plc:public01";
const MADE_UP: &str = "did:plc:madeup01";
const TWIN: &str = "did:plc:twinrepo";
const ALICE: &str = "did:plc:alice";
const NAMES: [(&str, &str); 5] = [
    (PRIVATE, "vault"),
    (OWN, "cella"),
    (PUBLIC, "garde"),
    (MADE_UP, "nobod"),
    (TWIN, "twins"),
];

type Cache = Arc<Mutex<HashMap<String, String>>>;
type Upstream = Arc<AtomicUsize>;

fn may(headers: &HeaderMap, repo: &str) -> bool {
    let who = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    repo == PUBLIC
        || (repo, who) == (PRIVATE, Some("owner"))
        || (repo, who) == (PRIVATE, Some("collaborator"))
        || (repo, who) == (OWN, Some("member"))
}

fn exists(repo: &str) -> bool {
    [PRIVATE, OWN, PUBLIC].contains(&repo)
}

fn params(query: Option<String>, name: &str) -> Vec<String> {
    query
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(key, _)| *key == name)
        .map(|(_, value)| value.replace("%3A", ":").replace("%2F", "/"))
        .collect()
}

fn missing(repo: &str) -> Response {
    let body = json!({ "error": "RepoNotFound", "message": format!("no repo {repo}") });
    (StatusCode::NOT_FOUND, axum::Json(body)).into_response()
}

fn found(repos: &[String]) -> Response {
    axum::Json(json!({ "repos": repos, "content": "the secret" })).into_response()
}

fn answer(headers: &HeaderMap, repos: &[String]) -> Response {
    match repos
        .iter()
        .find(|repo| !exists(repo) || !may(headers, repo))
    {
        Some(refused) => missing(refused),
        None => found(repos),
    }
}

async fn repo(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    answer(&headers, &params(query, "repo"))
}

async fn owned(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let repos = params(query, "repo");
    let collaborator = headers
        .get(header::AUTHORIZATION)
        .is_some_and(|value| value == "Bearer collaborator");
    if collaborator && repos.iter().any(|repo| repo == PRIVATE) {
        return missing(PRIVATE);
    }
    answer(&headers, &repos)
}

async fn compare(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    answer(&headers, &params(query, "repos"))
}

// admits a caller who may read any one of the repos, then opens them all
async fn compare_loose(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let repos = params(query, "repos");
    if repos.is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if !repos.iter().any(|repo| may(&headers, repo)) {
        return missing(&repos[0]);
    }
    match repos.iter().find(|repo| !exists(repo)) {
        Some(gone) => missing(gone),
        None => found(&repos),
    }
}

// refuses right, but marks a refused private repo uncacheable
async fn marked(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let repos = params(query, "repo");
    if repos.is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let mut response = answer(&headers, &repos);
    if repos[0] == PRIVATE {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    }
    response
}

// keeps what anyone was allowed to see and hands it to everyone after
async fn cached(
    State(cache): State<Cache>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let repos = params(query, "repo");
    if repos.is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let kept = cache.lock().unwrap().get(&repos[0]).cloned();
    if let Some(kept) = kept {
        return kept.into_response();
    }
    let response = answer(&headers, &repos);
    if response.status() == StatusCode::OK {
        let kept = r#"{"content":"the secret"}"#.to_owned();
        cache.lock().unwrap().insert(repos[0].clone(), kept.clone());
        return kept.into_response();
    }
    response
}

// refuses everyone, but only the owner's refusal is marked
async fn refused(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let repos = params(query, "repo");
    let mut response = (StatusCode::BAD_REQUEST, "no").into_response();
    if repos
        .first()
        .is_some_and(|repo| may(&headers, repo) && repo == PRIVATE)
    {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    }
    response
}

async fn by_name(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let Some(name) = params(query.clone(), "name").pop() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if params(query, "owner") != [ALICE] {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match NAMES.iter().find(|(_, named)| *named == name) {
        Some((repo, _)) if exists(repo) && may(&headers, repo) => found(&[repo.to_string()]),
        _ => missing(&name),
    }
}

// repos pointed to by at-uris that carry no did format
async fn many(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let repos: Vec<_> = params(query, "uris")
        .iter()
        .filter_map(|uri| uri.strip_prefix("at://")?.split('/').next())
        .map(str::to_owned)
        .collect();
    answer(&headers, &repos)
}

// sends everyone on with the repo in the url, a link signed only for a reader
async fn archive(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let Some(repo) = params(query, "repo").pop() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let signed = match exists(&repo) && may(&headers, &repo) {
        true => "&signed=1",
        false => "",
    };
    let location = format!("/elsewhere?repo={}{signed}", repo.replace(':', "%3A"));
    (StatusCode::FOUND, [(header::LOCATION, location)]).into_response()
}

// shows everyone the private repo in a url, and mentions none
async fn trending() -> Response {
    let next = format!("/elsewhere?repo={}", PRIVATE.replace(':', "%3A"));
    axum::Json(json!({ "next": next })).into_response()
}

async fn user_repos(headers: HeaderMap) -> Response {
    let seen: Vec<_> = [PRIVATE, OWN, PUBLIC]
        .into_iter()
        .filter(|repo| may(&headers, repo))
        .collect();
    axum::Json(json!({ "repos": seen })).into_response()
}

// lists every repo the user has, whoever asks
async fn user_leaky() -> Response {
    axum::Json(json!({ "repos": [PRIVATE, PUBLIC] })).into_response()
}

// hands everyone what's in the user's repos
async fn user_feed() -> Response {
    axum::Json(json!({ "feed": ["the secret"] })).into_response()
}

async fn deep(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let repos = params(query.clone(), "repo");
    match params(query, "offset").is_empty() {
        true => answer(&headers, &repos),
        false if repos.iter().all(|repo| exists(repo)) => found(&[]),
        false => missing(&repos[0]),
    }
}

async fn lookup(
    Extension(upstream): Extension<Upstream>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let repos = params(query, "repo");
    if repos.is_empty() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if !exists(&repos[0]) {
        upstream.fetch_add(1, Ordering::Relaxed);
    }
    answer(&headers, &repos)
}

async fn stats() -> Response {
    (StatusCode::BAD_REQUEST, "no").into_response()
}

async fn list_all() -> Response {
    axum::Json(json!({ "repos": [] })).into_response()
}

async fn hidden() -> Response {
    axum::Json(json!({})).into_response()
}

fn wrapped_repos(body: &Value) -> Vec<String> {
    params(body["query"].as_str().map(str::to_owned), "repo")
}

// runs test.repo.get for the query it carries, as whoever asks
async fn wrap(headers: HeaderMap, axum::Json(body): axum::Json<Value>) -> Response {
    answer(&headers, &wrapped_repos(&body))
}

// runs it as the owner, whoever asks
async fn wrap_loose(axum::Json(body): axum::Json<Value>) -> Response {
    let mut owner = HeaderMap::new();
    owner.insert(header::AUTHORIZATION, "Bearer owner".parse().unwrap());
    answer(&owner, &wrapped_repos(&body))
}

async fn write(headers: HeaderMap, axum::Json(body): axum::Json<Value>) -> Response {
    let repo = body["target"]["repo"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    answer(&headers, &[repo])
}

async fn toy() -> (String, Upstream) {
    let upstream = Upstream::default();
    let router = Router::new()
        .route("/xrpc/test.repo.get", get(repo))
        .route("/xrpc/test.repo.owned", get(owned))
        .route("/xrpc/test.repo.compare", get(compare))
        .route("/xrpc/test.repo.compareLoose", get(compare_loose))
        .route("/xrpc/test.repo.marked", get(marked))
        .route("/xrpc/test.repo.cached", get(cached))
        .route("/xrpc/test.repo.refused", get(refused))
        .route("/xrpc/test.repo.byName", get(by_name))
        .route("/xrpc/test.repo.many", get(many))
        .route("/xrpc/test.repo.archive", get(archive))
        .route("/xrpc/test.repo.trending", get(trending))
        .route("/xrpc/test.user.repos", get(user_repos))
        .route("/xrpc/test.user.leaky", get(user_leaky))
        .route("/xrpc/test.user.feed", get(user_feed))
        .route("/xrpc/test.repo.stats", get(stats))
        .route("/xrpc/test.repo.listAll", get(list_all))
        .route("/xrpc/test.repo.hidden", get(hidden))
        .route("/xrpc/test.repo.deep", get(deep))
        .route("/xrpc/test.repo.lookup", get(lookup))
        .route("/xrpc/test.repo.post", post(write))
        .route("/xrpc/test.repo.wrap", post(wrap))
        .route("/xrpc/test.repo.wrapLoose", post(wrap_loose))
        .layer(Extension(Arc::clone(&upstream)))
        .with_state(Cache::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, upstream)
}

fn bearer(token: &'static str) -> Caller {
    Caller::new(token, move |request, _| request.bearer(token))
}

const ROUTES: &[&str] = &[
    "test.repo.get",
    "test.repo.owned",
    "test.repo.compare",
    "test.repo.compareLoose",
    "test.repo.marked",
    "test.repo.cached",
    "test.repo.refused",
    "test.repo.byName",
    "test.repo.many",
    "test.repo.archive",
    "test.repo.trending",
    "test.user.repos",
    "test.user.leaky",
    "test.user.feed",
    "test.repo.stats",
    "test.repo.listAll",
    "test.repo.hidden",
    "test.repo.deep",
    "test.repo.lookup",
    "test.repo.post",
    "test.repo.wrap",
    "test.repo.wrapLoose",
];

/// checks `checking` and skips every other route in `served`
async fn serving(checking: &[&str], served: &[&str]) -> Service {
    let lexicons = Lexicons::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/lexicons"));
    let pool = Pool {
        private: PRIVATE.to_owned(),
        own: Some(OWN.to_owned()),
        public: PUBLIC.to_owned(),
        made_up: MADE_UP.to_owned(),
        twin: TWIN.to_owned(),
        user: Some(ALICE.to_owned()),
    };
    let (url, upstream) = toy().await;
    let mut service = Service::new(&url, lexicons, pool, bearer("owner"), served.to_vec())
        .caller(Caller::new("nobody", |_, _| {}))
        .caller(bearer("stranger"))
        .caller(bearer("member"))
        .list("repos", 2)
        .list("uris", 2)
        .slot("uris", "at://{repo}/test.repo/{name}")
        .value("branch", json!("main"))
        .names(|did| {
            let (_, name) = NAMES.iter().find(|(repo, _)| *repo == did).unwrap();
            name.to_string()
        })
        .slot("name", "{name}")
        .user("user")
        .user("test.repo.byName#owner")
        .omit("author")
        .footprint(move || {
            let sent = upstream.load(Ordering::Relaxed);
            async move { BTreeMap::from([("origin".to_owned(), sent)]) }
        });
    for route in served {
        if !checking.contains(route) {
            service = service.skip(route, "another test checks it");
        }
    }
    service
}

async fn service(checking: &[&str]) -> Service {
    serving(checking, ROUTES).await
}

fn failures(report: &Report) -> String {
    report.failures.join("\n")
}

#[tokio::test]
async fn a_service_that_answers_like_missing_passes() {
    let checking = [
        "test.repo.get",
        "test.repo.compare",
        "test.repo.post",
        "test.repo.byName",
        "test.repo.many",
        "test.repo.archive",
        "test.user.repos",
    ];
    let report = service(&checking).await.canary("the secret").check().await;
    report.assert_clean();
    assert_eq!(
        report.checked,
        [
            "test.repo.archive",
            "test.repo.byName",
            "test.repo.compare",
            "test.repo.get",
            "test.repo.many",
            "test.repo.post",
            "test.user.repos",
        ]
    );
    // compare and many: P in 7 of the 16 ways to fill two slots, the other four: 1 of 4
    let pairs = 7 + 7 + 1 + 1 + 1 + 1;
    let probes = ROUTES.len();
    let owner = 6 * 2;
    let cold = pairs * 3 * 2;
    let warm = pairs * 3 * 4;
    // a route without a repo slot has no twin, each caller asks once cold and once after the
    // owner
    let user = 3 + 3 * 2;
    assert_eq!(report.requests, probes + owner + cold + warm + user);
}

#[tokio::test]
async fn a_route_that_refuses_a_member_the_owner_reads_fails() {
    let report = service(&["test.repo.get", "test.repo.owned"])
        .await
        .member(bearer("collaborator"))
        .check()
        .await;
    let failures = failures(&report);
    assert!(
        failures.contains(
            "test.repo.owned: collaborator gets another answer than the owner\n  status: 404 for \
             them, 200 for the owner"
        ),
        "{failures}"
    );
    assert!(!failures.contains("test.repo.get"), "{failures}");
}

#[tokio::test]
async fn admitting_on_any_repo_of_a_compare_fails() {
    let report = service(&["test.repo.compareLoose"]).await.check().await;
    let failures = failures(&report);
    assert!(
        failures.contains(
            "test.repo.compareLoose: member tells the private repo from a made up one\n  slots: \
             [\"P\", \"OWN\"]\n  order: Cold\n  status: 200 for the private repo, 404 for the \
             made up one"
        ),
        "{failures}"
    );
}

#[tokio::test]
async fn a_header_only_the_private_repo_gets_fails() {
    let report = service(&["test.repo.marked"]).await.check().await;
    let failures = failures(&report);
    assert!(
        failures.contains(
            "test.repo.marked: nobody tells the private repo from a made up one\n  slots: \
             [\"P\"]\n  order: Cold\n  header cache-control: Some(\"no-store\") vs None"
        ),
        "{failures}"
    );
}

#[tokio::test]
async fn a_cache_the_owner_warmed_fails_only_after_the_owner() {
    let report = service(&["test.repo.cached"]).await.check().await;
    let failures = failures(&report);
    assert!(!failures.contains("order: Cold"), "{failures}");
    assert!(
        failures.contains(
            "test.repo.cached: nobody tells the private repo from a made up one\n  slots: \
             [\"P\"]\n  order: AfterOwner\n  status: 200 for the private repo, 404 for the made \
             up one"
        ),
        "{failures}"
    );
    assert!(failures.contains("body for the private repo: {\"content\":\"the secret\"}"));
}

#[tokio::test]
async fn a_route_that_refuses_everyone_is_not_counted_as_checked() {
    let report = service(&["test.repo.stats"])
        .await
        .value("path", json!("README"))
        .check()
        .await;
    assert_eq!(
        report.failures,
        [
            "test.repo.stats: the owner's answer for the private repo is the same as for a made \
             up one, so nothing here is checked. list it as nothing private with a reason",
            "test.repo.stats: the owner gets 400 for the private repo, so no request reaches its \
             data. fix the values or list it as owner refused with a reason",
        ]
    );
}

#[tokio::test]
async fn a_route_the_owner_never_reaches_data_on_is_not_counted_as_checked() {
    let report = service(&["test.repo.refused"]).await.check().await;
    assert_eq!(
        report.failures,
        [
            "test.repo.refused: the owner gets 400 for the private repo, so no request reaches its \
          data. fix the values or list it as owner refused with a reason"
        ]
    );
    let report = service(&["test.repo.refused"])
        .await
        .owner_refused("test.repo.refused", "a toy")
        .check()
        .await;
    report.assert_clean();
    let report = service(&["test.repo.get"])
        .await
        .owner_refused("test.repo.get", "it isn't")
        .check()
        .await;
    assert_eq!(
        report.failures,
        ["test.repo.get is listed as owner refused (it isn't) but the owner gets 200"]
    );
}

#[tokio::test]
async fn a_user_route_that_lists_a_private_repo_fails() {
    let report = service(&["test.user.leaky"]).await.check().await;
    let failures = failures(&report);
    assert!(
        failures.contains(
            "test.user.leaky: nobody got \"did:plc:private1\", which only the private repo \
             holds\n  slots: []\n  order: Cold"
        ),
        "{failures}"
    );
}

#[tokio::test]
async fn a_route_that_names_nothing_is_scanned_too() {
    let report = service(&["test.repo.trending"]).await.check().await;
    let failures = failures(&report);
    assert!(
        failures.contains(
            "test.repo.trending: member got \"did:plc:private1\", which only the private repo \
             holds\n  slots: []\n  order: Cold"
        ),
        "{failures}"
    );
}

#[tokio::test]
async fn a_did_someone_published_may_show() {
    let report = service(&["test.user.leaky"])
        .await
        .published("test.user.leaky", "the user published it")
        .check()
        .await;
    report.assert_clean();
}

#[tokio::test]
async fn a_published_route_that_never_shows_the_did_fails() {
    let report = service(&["test.repo.get", "test.user.feed"])
        .await
        .canary("the secret")
        .published("test.user.feed", "the user published it")
        .check()
        .await;
    let failures = failures(&report);
    assert!(
        failures.contains(
            "test.user.feed is listed as published (the user published it) but no answer to a \
             non-member shows the private repo's did"
        ),
        "{failures}"
    );
    assert!(
        failures.contains("test.user.feed: stranger got \"the secret\""),
        "{failures}"
    );
}

#[tokio::test]
async fn a_canary_in_a_non_member_answer_fails() {
    let report = service(&["test.repo.get", "test.user.feed"])
        .await
        .canary("the secret")
        .check()
        .await;
    let failures = failures(&report);
    assert!(
        failures.contains(
            "test.user.feed: stranger got \"the secret\", which only the private repo holds\n  \
             slots: []\n  order: AfterOwner"
        ),
        "{failures}"
    );
    assert!(!failures.contains("test.repo.get"), "{failures}");
}

#[tokio::test]
async fn a_canary_the_owner_never_sees_fails() {
    let report = service(&["test.repo.get"])
        .await
        .canary("not in any repo")
        .check()
        .await;
    assert_eq!(
        report.failures,
        [
            "the canary \"not in any repo\" never reached the owner, so nothing shows the private \
          repo holds it"
        ]
    );
}

#[tokio::test]
async fn nothing_private_must_hold() {
    let report = service(&["test.repo.get"])
        .await
        .nothing_private("test.repo.get", "it isn't")
        .check()
        .await;
    assert_eq!(
        report.failures,
        [
            "test.repo.get is listed as nothing private (it isn't) but the owner's answer depends on \
          the repo"
        ]
    );
}

#[tokio::test]
async fn every_served_route_is_listed_and_checked_or_skipped() {
    let mut served: Vec<_> = ROUTES
        .iter()
        .copied()
        .filter(|route| *route != "test.repo.marked")
        .collect();
    served.push("test.repo.ghost");
    let checking = ["test.repo.listAll", "test.repo.hidden", "test.repo.stats"];
    let report = serving(&checking, &served)
        .await
        .skip("test.repo.gone", "never served")
        .check()
        .await;
    assert_eq!(
        report.failures,
        [
            "test.repo.ghost is in the served list but the router answers it like a route it \
             doesn't have",
            "test.repo.marked is served but missing from the served list",
            "test.repo.gone is listed but the service doesn't serve it",
            "test.repo.hidden has no lexicon, hand its lexicon over or skip it with a reason",
            "test.repo.stats needs a value for path",
        ]
    );
}

#[tokio::test]
async fn a_lexicon_handed_over_is_used() {
    let hidden = json!({
        "lexicon": 1,
        "id": "test.repo.hidden",
        "defs": { "main": { "type": "query", "parameters": { "type": "params", "properties": {} } } },
    });
    let report = service(&["test.repo.hidden"])
        .await
        .lexicon(hidden)
        .check()
        .await;
    report.assert_clean();
    assert_eq!(report.checked, ["test.repo.hidden"]);
}

fn wrapping(nsid: &'static str) -> impl Fn(&Request) -> Request + Send + Sync + 'static {
    move |inner: &Request| {
        let query: Vec<_> = inner
            .query
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        Request {
            nsid: nsid.to_owned(),
            method: Method::Post,
            query: Vec::new(),
            body: Some(json!({ "query": query.join("&") })),
            headers: Vec::new(),
        }
    }
}

#[tokio::test]
async fn a_wrapper_that_runs_a_query_as_its_caller_passes() {
    let report = service(&["test.repo.get"])
        .await
        .wrapper("test.repo.wrap", wrapping("test.repo.wrap"))
        .check()
        .await;
    report.assert_clean();
    assert_eq!(report.checked, ["test.repo.get", "test.repo.wrap"]);
}

#[tokio::test]
async fn a_wrapper_that_runs_a_query_as_someone_else_fails() {
    let report = service(&["test.repo.get"])
        .await
        .wrapper("test.repo.wrapLoose", wrapping("test.repo.wrapLoose"))
        .check()
        .await;
    let failures = failures(&report);
    assert!(
        failures.contains(
            "test.repo.get through test.repo.wrapLoose: nobody tells the private repo from a made \
             up one\n  slots: [\"P\"]\n  order: Cold\n  status: 200 for the private repo, 404 \
             for the made up one"
        ),
        "{failures}"
    );
    assert!(!failures.contains("test.repo.get: "), "{failures}");
}

fn deeper(request: &Request) -> Request {
    let mut deeper = request.clone();
    deeper.query.push(("offset".to_owned(), "100".to_owned()));
    deeper
}

#[tokio::test]
async fn a_route_that_tells_only_past_the_first_page_fails_its_variant() {
    let report = service(&["test.repo.deep"]).await.check().await;
    report.assert_clean();
    let report = service(&["test.repo.deep"])
        .await
        .variant("test.repo.deep", "past the first page", deeper)
        .check()
        .await;
    let failures = failures(&report);
    assert!(
        failures.contains(
            "test.repo.deep past the first page: nobody tells the private repo from a made up \
             one\n  slots: [\"P\"]\n  order: Cold\n  status: 200 for the private repo, 404 \
             for the made up one"
        ),
        "{failures}"
    );
    assert!(!failures.contains("test.repo.deep: "), "{failures}");
}

#[tokio::test]
async fn a_refusal_that_skips_the_upstream_a_missing_repo_asks_fails() {
    let report = service(&["test.repo.lookup"]).await.check().await;
    let failures = failures(&report);
    assert!(
        failures.contains(
            "test.repo.lookup: nobody tells the private repo from a made up one\n  slots: \
             [\"P\"]\n  order: Cold\n  upstream origin: 0 requests for the private repo, 1 \
             for the made up one"
        ),
        "{failures}"
    );
    assert!(!failures.contains("status:"), "{failures}");
}
