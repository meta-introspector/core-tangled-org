mod common;

use axum::Router;
use axum::body::Body;
use http::{HeaderMap, HeaderValue, Request, StatusCode, header};
use knot_cob::{CobHome, CobStore};
use knot_cobs::{RepoRegistryCob, Spindle, set_repo_spindle};
use knot_git::Repo;
use knot_types::{
    AccountDid, OwnerDid, RepoDid, RepoName, RepoRkey, ServiceDid, Syncers, UnixSeconds, Visibility,
};
use tower::ServiceExt;

use common::{World, declared, get_with_headers, git_router, nsid, owner, post_as, service_jwt};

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

fn service(did: &AccountDid) -> ServiceDid {
    ServiceDid::new(did.as_str()).unwrap()
}

fn repo(world: &World, name: &str, visibility: Visibility) -> RepoDid {
    let did = RepoDid::new(format!("did:plc:{name}fixture")).unwrap();
    world.layout.create(&did).unwrap();
    world.register_as(
        &did,
        &RepoName::new(name).unwrap(),
        &RepoRkey::new(name).unwrap(),
        visibility,
    );
    world.state.index.ensure_collaborators(&did).unwrap();
    did
}

fn name_spindle(world: &World, repo: &RepoDid, spindle: Option<&AccountDid>) {
    let meta = Repo::open(&world.state.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store.list::<RepoRegistryCob>().unwrap()[0];
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    set_repo_spindle(
        &store,
        &CobHome::from(&world.state.knot_did),
        object,
        Spindle {
            owner: OwnerDid::from(owner()),
            repo: repo.clone(),
            spindle: spindle.map(service),
        },
        &signer,
        UnixSeconds::new(1_000),
    )
    .unwrap();
    world.state.index.refresh_registry().unwrap();
}

fn bearer(lxm: &str, actor: &AccountDid) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let token = service_jwt(&nsid(lxm), actor);
    headers.insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    headers
}

async fn list_refs_as(world: &World, repo: &RepoDid, actor: &AccountDid) -> (StatusCode, String) {
    let path = format!("/xrpc/{LIST_REFS}?repo={repo}");
    let (status, _, body) = get_with_headers(world, &path, bearer(LIST_REFS, actor)).await;
    let body = String::from_utf8_lossy(&body).replace(repo.as_str(), "<repo>");
    (status, body)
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
    let hidden = repo(&world, "hidden", Visibility::Private);
    let router = git_router(&world);
    name_spindle(&world, &hidden, Some(&ci()));

    let (status, body) = list_refs_as(&world, &hidden, &ci()).await;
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
            .lease_covers(&hidden, UnixSeconds::new(1_000)),
        knot_index::Resolved::Ready(false),
        "no member held a lease, and the read didn't make one"
    );
}

#[tokio::test]
async fn another_service_gets_the_missing_repo_answer() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
    let ghost = RepoDid::new("did:plc:ghostfixture").unwrap();
    let router = git_router(&world);
    name_spindle(&world, &hidden, Some(&ci()));

    let private = list_refs_as(&world, &hidden, &other_ci()).await;
    assert_ne!(private.0, StatusCode::OK);
    assert_eq!(private, list_refs_as(&world, &ghost, &other_ci()).await);
    assert_eq!(
        fetch_as(&router, &hidden, &other_ci()).await,
        fetch_as(&router, &ghost, &other_ci()).await
    );
    assert_ne!(
        fetch_as(&router, &hidden, &other_ci()).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_spindle_reads_only_the_repo_that_names_it() {
    let world = World::new();
    let ours = repo(&world, "ours", Visibility::Private);
    let theirs = repo(&world, "theirs", Visibility::Private);
    let router = git_router(&world);
    name_spindle(&world, &ours, Some(&ci()));
    name_spindle(&world, &theirs, Some(&other_ci()));

    assert_eq!(list_refs_as(&world, &ours, &ci()).await.0, StatusCode::OK);
    let refused = list_refs_as(&world, &theirs, &ci()).await;
    let ghost = RepoDid::new("did:plc:ghostfixture").unwrap();
    assert_eq!(refused, list_refs_as(&world, &ghost, &ci()).await);
    assert_ne!(fetch_as(&router, &theirs, &ci()).await, StatusCode::OK);
}

#[tokio::test]
async fn changing_the_manifests_spindle_moves_the_grant_at_once() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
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
    let hidden = repo(&world, "hidden", Visibility::Private);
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
async fn a_spindle_that_is_also_a_declared_syncer_keeps_both_rules() {
    let declared = declared(ci().as_str(), &[FETCH, LIST_REFS]);
    let world = World::declaring(Syncers::new(vec![declared]).unwrap());
    let named = repo(&world, "named", Visibility::Private);
    let leased = repo(&world, "leased", Visibility::Private);
    let router = git_router(&world);
    name_spindle(&world, &named, Some(&ci()));

    assert_eq!(fetch_as(&router, &named, &ci()).await, StatusCode::OK);
    assert_ne!(fetch_as(&router, &leased, &ci()).await, StatusCode::OK);
    assert_eq!(
        list_refs_as(&world, &leased, &owner()).await.0,
        StatusCode::OK,
        "the owner's read renews their lease on the other repo"
    );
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
    let hidden = repo(&world, "hidden", Visibility::Private);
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
