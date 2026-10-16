mod common;

use axum::body::Body;
use http::{Request, StatusCode, header};
use tower::ServiceExt;

use knot_git::{RefUpdate, Repo};
use knot_index::{Index, Resolved};
use knot_types::{AccountDid, RefName, RepoDid, RepoName, RepoRkey, UnixSeconds, Visibility};

use common::{World, git_router, knot_service_did, nsid, owner, post_as, post_authed, service_jwt};

const RENEW: &str = "org.tangled.knot.renewLease";
const PUSH: &str = "org.tangled.git.receivePack";

fn stranger() -> AccountDid {
    AccountDid::new("did:plc:urchin").unwrap()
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

fn now(world: &World) -> UnixSeconds {
    world.state.now()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_renews_and_a_stranger_gets_the_same_answer_and_no_lease() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
    let method = nsid(RENEW);

    let (stranger_status, stranger_body) =
        post_authed(&world, &method, &stranger(), serde_json::json!({})).await;
    assert_eq!(
        world.state.index.lease_covers(&hidden, now(&world)),
        Resolved::Ready(false)
    );
    assert_eq!(world.state.index.take_unsaved_leases(now(&world)), None);

    let (member_status, member_body) =
        post_authed(&world, &method, &owner(), serde_json::json!({})).await;

    assert_eq!(member_status, StatusCode::OK);
    assert_eq!(
        (stranger_status, stranger_body),
        (member_status, member_body)
    );
    assert_eq!(
        world.state.index.lease_covers(&hidden, now(&world)),
        Resolved::Ready(true)
    );
    let held = world.state.index.take_unsaved_leases(now(&world)).unwrap();
    assert_eq!(held.len(), 1, "only the member holds a lease");
    assert_eq!(held[0].account, owner());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_for_the_wrong_audience_or_method_is_unauthorized() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
    let method = nsid(RENEW);

    let other_audience = knot_types::ServiceDid::new("did:web:elsewhere.example").unwrap();
    let (status, _) = post_as(
        &world,
        &method,
        &owner(),
        &other_audience,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "aud is another service");

    let token = common::service_jwt_for(&nsid(PUSH), &owner(), &knot_service_did());
    let request = Request::builder()
        .method("POST")
        .uri(format!("/xrpc/{RENEW}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = world.router.clone().oneshot(request).await.unwrap();
    assert_eq!(
        response.status(),
        StatusCode::UNAUTHORIZED,
        "lxm is another method"
    );

    let anonymous = Request::builder()
        .method("POST")
        .uri(format!("/xrpc/{RENEW}"))
        .body(Body::empty())
        .unwrap();
    let response = world.router.clone().oneshot(anonymous).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "no token");

    assert_eq!(
        world.state.index.lease_covers(&hidden, now(&world)),
        Resolved::Ready(false),
        "none of them made a lease"
    );
}

async fn upload_pack_refs(world: &World, did: &RepoDid, actor: &AccountDid) -> StatusCode {
    let token = service_jwt(&nsid(PUSH), actor);
    let request = Request::builder()
        .method("GET")
        .uri(format!("/{did}/info/refs?service=git-upload-pack"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    git_router(world).oneshot(request).await.unwrap().status()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_members_read_of_a_private_repo_renews_their_lease() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
    assert_eq!(
        world.state.index.lease_covers(&hidden, now(&world)),
        Resolved::Ready(false)
    );

    assert_eq!(
        upload_pack_refs(&world, &hidden, &stranger()).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        world.state.index.lease_covers(&hidden, now(&world)),
        Resolved::Ready(false),
        "a refused read renews nothing"
    );

    assert_eq!(
        upload_pack_refs(&world, &hidden, &owner()).await,
        StatusCode::OK
    );
    assert_eq!(
        world.state.index.lease_covers(&hidden, now(&world)),
        Resolved::Ready(true)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reading_a_public_repo_creates_no_lease() {
    let world = World::new();
    let open = repo(&world, "open", Visibility::Public);
    let hidden = repo(&world, "hidden", Visibility::Private);

    assert_eq!(
        upload_pack_refs(&world, &open, &stranger()).await,
        StatusCode::OK
    );
    assert_eq!(
        upload_pack_refs(&world, &open, &owner()).await,
        StatusCode::OK
    );

    assert_eq!(world.state.index.take_unsaved_leases(now(&world)), None);
    assert_eq!(
        world.state.index.lease_covers(&hidden, now(&world)),
        Resolved::Ready(false)
    );
}

fn fresh_index(world: &World) -> Index {
    let index = Index::new(&world.state.meta_path, world.layout.clone());
    index.rebuild().unwrap();
    index.warm_collaborators();
    index
}

fn persist(world: &World, at: UnixSeconds) {
    knot_xrpc::persist_leases(
        &world.state.index,
        &world.state.repos,
        &world.state.knot_did,
        at,
    );
}

fn load(world: &World, index: &Index, at: UnixSeconds) {
    knot_xrpc::load_leases(index, &world.state.repos, &world.state.knot_did, at);
}

#[tokio::test(flavor = "multi_thread")]
async fn persisted_leases_load_back_and_expired_ones_are_dropped() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
    let started = now(&world);
    world.state.index.renew_lease(&owner(), started);
    persist(&world, started);

    let reloaded = fresh_index(&world);
    assert_eq!(
        reloaded.lease_covers(&hidden, started),
        Resolved::Ready(false)
    );
    load(&world, &reloaded, started);
    assert_eq!(
        reloaded.lease_covers(&hidden, started),
        Resolved::Ready(true)
    );
    assert_eq!(
        reloaded.covered_private_repos(started),
        world.state.index.covered_private_repos(started),
        "the same lease with the same expiry"
    );

    let long_after = UnixSeconds::new(started.get() + 15 * 86_400);
    let lapsed = fresh_index(&world);
    load(&world, &lapsed, long_after);
    assert_eq!(
        lapsed.lease_covers(&hidden, long_after),
        Resolved::Ready(false)
    );
    assert_eq!(lapsed.take_unsaved_leases(long_after), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_written_when_nothing_changed() {
    let world = World::new();
    repo(&world, "hidden", Visibility::Private);
    let meta = Repo::open(&world.state.meta_path).unwrap();
    let name = RefName::new(knot_xrpc::LEASES_REF).unwrap();

    persist(&world, now(&world));
    assert_eq!(meta.find_ref(&name).unwrap(), None, "no lease, no blob");

    world.state.index.renew_lease(&owner(), now(&world));
    persist(&world, now(&world));
    let written = meta
        .find_ref(&name)
        .unwrap()
        .expect("the renewal is persisted");

    persist(&world, now(&world));
    assert_eq!(meta.find_ref(&name).unwrap(), Some(written));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_blob_boots_with_no_leases() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
    let meta = Repo::open(&world.state.meta_path).unwrap();
    let blob = meta.git().write_blob(b"{ not leases").unwrap().detach();
    meta.update_ref(&RefUpdate::Create {
        name: RefName::new(knot_xrpc::LEASES_REF).unwrap(),
        new: knot_types::Oid::from(blob),
    })
    .unwrap();

    let index = fresh_index(&world);
    load(&world, &index, now(&world));

    assert_eq!(
        index.lease_covers(&hidden, now(&world)),
        Resolved::Ready(false)
    );
    assert_eq!(index.take_unsaved_leases(now(&world)), None);
}
