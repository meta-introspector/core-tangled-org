mod common;

use axum::Router;
use axum::body::Body;
use http::{HeaderMap, Request, StatusCode};
use knot_types::{AccountDid, Indexers, RepoDid, ServiceDid, UnixSeconds, Visibility};
use tower::ServiceExt;

use common::{
    Answer, NO_DATE_OR_LENGTH, World, asked_as_missing, bearer_headers, create_ticket, declared,
    enable_chain, get_answer, git_router, knot_service_did, name_spindle, nsid, owner, post_as,
};

const LIST_REFS: &str = "org.tangled.git.listRefs";
const FETCH: &str = "org.tangled.git.uploadPack";
const PUSH: &str = "org.tangled.git.receivePack";
const CREATE: &str = "com.atproto.repo.createRecord";

fn ci() -> AccountDid {
    AccountDid::new("did:web:ci.example").unwrap()
}

fn other_ci() -> AccountDid {
    AccountDid::new("did:web:elsewhere.example").unwrap()
}

fn bearer(lxm: &str, actor: &AccountDid) -> HeaderMap {
    bearer_headers(&nsid(lxm), actor, &knot_service_did())
}

async fn list_refs_as(world: &World, repo: &RepoDid, actor: &AccountDid) -> Answer {
    let path = format!("/xrpc/{LIST_REFS}?repo={repo}");
    get_answer(
        world,
        &path,
        bearer(LIST_REFS, actor),
        repo,
        NO_DATE_OR_LENGTH,
    )
    .await
}

async fn read_as(
    world: &World,
    lxm: &str,
    query: &str,
    repo: &RepoDid,
    actor: &AccountDid,
) -> Answer {
    let path = format!("/xrpc/{lxm}?{query}");
    get_answer(world, &path, bearer(lxm, actor), repo, NO_DATE_OR_LENGTH).await
}

async fn git_as(
    router: &Router,
    repo: &RepoDid,
    service: &str,
    lxm: &str,
    actor: &AccountDid,
) -> StatusCode {
    let mut request = Request::builder()
        .method("GET")
        .uri(format!("/{repo}/info/refs?service={service}"))
        .body(Body::empty())
        .unwrap();
    request.headers_mut().extend(bearer(lxm, actor));
    router.clone().oneshot(request).await.unwrap().status()
}

async fn fetch_as(router: &Router, repo: &RepoDid, actor: &AccountDid) -> StatusCode {
    git_as(router, repo, "git-upload-pack", FETCH, actor).await
}

#[tokio::test]
async fn the_manifests_spindle_reads_a_private_repo_without_a_lease() {
    let world = World::new();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let router = git_router(&world);
    name_spindle(&world, &hidden, Some(&ci()));

    let (status, _, body) = list_refs_as(&world, &hidden, &ci()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        fetch_as(&router, &hidden, &ci()).await,
        StatusCode::OK,
        "git over https answers the same"
    );
    assert_eq!(
        world
            .state
            .index
            .take_unsaved_leases(UnixSeconds::new(1_000)),
        None,
        "the spindle needs no lease and its read makes none"
    );
    let private = asked_as_missing(
        &hidden,
        async |did| list_refs_as(&world, did, &other_ci()).await,
        "another service",
    )
    .await;
    assert_ne!(private.0, StatusCode::OK);
    let fetched = asked_as_missing(
        &hidden,
        async |did| fetch_as(&router, did, &other_ci()).await,
        "another service's fetch",
    )
    .await;
    assert_ne!(fetched, StatusCode::OK);
}

#[tokio::test]
async fn the_manifests_spindle_reads_a_private_repos_records() {
    let world = World::new();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    name_spindle(&world, &hidden, Some(&ci()));
    enable_chain(&world, &hidden);
    let (rkey, _) = create_ticket(&world, &hidden, "flaky", "ci is red").await;
    let tickets = common::ticket_collection();
    let reads = |repo: &RepoDid| {
        [
            (
                "com.atproto.repo.getRecord",
                format!("repo={repo}&collection={tickets}&rkey={rkey}"),
            ),
            (
                "com.atproto.repo.listRecords",
                format!("repo={repo}&collection={tickets}"),
            ),
            (
                "org.tangled.repo.listRecordVersions",
                format!("uri=at://{repo}/{tickets}/{rkey}"),
            ),
            ("com.atproto.sync.getRepoStatus", format!("did={repo}")),
        ]
    };

    for (lxm, query) in reads(&hidden) {
        let (status, _, body) = read_as(&world, lxm, &query, &hidden, &ci()).await;
        assert_eq!(status, StatusCode::OK, "{lxm}: {body}");
    }
    for (index, (lxm, _)) in reads(&hidden).into_iter().enumerate() {
        asked_as_missing(
            &hidden,
            async |did| {
                let query = &reads(did)[index].1;
                read_as(&world, lxm, query, did, &other_ci()).await
            },
            lxm,
        )
        .await;
    }
}

#[tokio::test]
async fn a_reconciling_knot_asks_the_named_spindle_to_retry() {
    const STATUS: &str = "com.atproto.sync.getRepoStatus";
    let world = World::new();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    name_spindle(&world, &hidden, Some(&ci()));
    let query = format!("did={hidden}");
    let (status, _, body) = read_as(&world, STATUS, &query, &hidden, &ci()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let warm = read_as(&world, STATUS, &query, &hidden, &other_ci()).await;

    let world = world.restarted().await;
    world.state.index.defer_boot_spindles();
    let (status, headers, body) = read_as(&world, STATUS, &query, &hidden, &ci()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(
        headers
            .iter()
            .any(|(name, value)| name == "retry-after" && value == "60")
    );
    assert_eq!(
        fetch_as(&git_router(&world), &hidden, &ci()).await,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let warming = asked_as_missing(
        &hidden,
        async |repo| read_as(&world, STATUS, &format!("did={repo}"), repo, &other_ci()).await,
        "another spindle during reconciliation",
    )
    .await;
    assert_eq!(warming, warm);

    world.state.index.finish_spindle_backfill(&hidden);
    let (status, _, body) = read_as(&world, STATUS, &query, &hidden, &ci()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_spindle_reads_only_the_repo_that_names_it() {
    let world = World::new();
    let ours = world.fixture_repo("ours", Visibility::Private);
    let theirs = world.fixture_repo("theirs", Visibility::Private);
    let router = git_router(&world);
    name_spindle(&world, &ours, Some(&ci()));
    name_spindle(&world, &theirs, Some(&other_ci()));

    assert_eq!(list_refs_as(&world, &ours, &ci()).await.0, StatusCode::OK);
    asked_as_missing(
        &theirs,
        async |did| list_refs_as(&world, did, &ci()).await,
        "a spindle the repo doesn't name",
    )
    .await;
    assert_ne!(fetch_as(&router, &theirs, &ci()).await, StatusCode::OK);
}

#[tokio::test]
async fn changing_the_manifests_spindle_moves_the_grant_at_once() {
    let world = World::new();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let router = git_router(&world);

    assert_ne!(fetch_as(&router, &hidden, &ci()).await, StatusCode::OK);
    name_spindle(&world, &hidden, Some(&ci()));
    assert_eq!(fetch_as(&router, &hidden, &ci()).await, StatusCode::OK);

    name_spindle(&world, &hidden, Some(&other_ci()));
    assert_ne!(fetch_as(&router, &hidden, &ci()).await, StatusCode::OK);
    assert_ne!(list_refs_as(&world, &hidden, &ci()).await.0, StatusCode::OK);
    assert_eq!(
        fetch_as(&router, &hidden, &other_ci()).await,
        StatusCode::OK
    );

    name_spindle(&world, &hidden, None);
    assert_ne!(
        fetch_as(&router, &hidden, &other_ci()).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_spindle_token_cant_push_or_write() {
    let world = World::new();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let router = git_router(&world);
    name_spindle(&world, &hidden, Some(&ci()));

    assert_ne!(
        git_as(&router, &hidden, "git-receive-pack", PUSH, &ci()).await,
        StatusCode::OK,
        "the push advertisement is closed to it"
    );
    assert_ne!(
        git_as(&router, &hidden, "git-upload-pack", PUSH, &ci()).await,
        StatusCode::OK,
        "a push token isn't a read credential for a spindle"
    );
    let collection = common::ticket_collection();
    let (status, answer) = post_as(
        &world,
        &nsid(CREATE),
        &ci(),
        &ServiceDid::new(hidden.as_str()).unwrap(),
        serde_json::json!({
            "repo": hidden,
            "collection": &collection,
            "record": {
                "$type": &collection,
                "repo": hidden,
                "title": "let me in",
                "body": "",
                "state": "open",
                "createdAt": "2026-09-11T00:00:00Z"
            }
        }),
    )
    .await;
    assert_ne!(status, StatusCode::OK, "{answer}");
}

#[tokio::test]
async fn a_spindle_that_is_also_a_declared_indexer_keeps_both_rules() {
    let declared = declared(ci().as_str(), &[FETCH, LIST_REFS]);
    let world = World::declaring(Indexers::new(vec![declared]).unwrap());
    let named = world.fixture_repo("named", Visibility::Private);
    let leased = world.fixture_repo("leased", Visibility::Private);
    world.list_default_indexers(&leased);
    let router = git_router(&world);
    name_spindle(&world, &named, Some(&ci()));

    assert_eq!(fetch_as(&router, &named, &ci()).await, StatusCode::OK);
    assert_ne!(fetch_as(&router, &leased, &ci()).await, StatusCode::OK);
    assert_eq!(
        list_refs_as(&world, &leased, &owner()).await.0,
        StatusCode::OK,
        "the owner reads, which refreshes nothing"
    );
    assert_ne!(fetch_as(&router, &leased, &ci()).await, StatusCode::OK);
    let indexer = knot_types::ServiceDid::from(ci());
    world
        .state
        .index
        .refresh_lease(&leased, &indexer, world.state.now());
    assert_eq!(fetch_as(&router, &leased, &ci()).await, StatusCode::OK);
}

async fn lfs_batch_as(world: &World, uri: String, actor: &AccountDid) -> StatusCode {
    let body = serde_json::json!({
        "operation": "download",
        "transfers": ["basic"],
        "objects": [],
        "hash_algo": "sha256",
    });
    let mut request = Request::post(uri)
        .header(http::header::CONTENT_TYPE, "application/vnd.git-lfs+json")
        .body(Body::from(body.to_string()))
        .unwrap();
    request.headers_mut().extend(bearer(FETCH, actor));
    world
        .router
        .clone()
        .oneshot(request)
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn the_manifests_spindle_reads_lfs_through_every_url_form() {
    let world = World::new();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    name_spindle(&world, &hidden, Some(&ci()));
    let urls = [
        format!("/{hidden}/info/lfs/objects/batch"),
        format!("/{}/hidden/info/lfs/objects/batch", owner()),
    ];

    for url in urls {
        assert_eq!(
            lfs_batch_as(&world, url.clone(), &ci()).await,
            StatusCode::OK,
            "{url}"
        );
        assert_ne!(
            lfs_batch_as(&world, url.clone(), &other_ci()).await,
            StatusCode::OK,
            "{url}"
        );
    }
}
