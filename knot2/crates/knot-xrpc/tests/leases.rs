mod common;

use axum::body::Body;
use http::{Request, StatusCode, header};
use serde_json::{Value, json};
use tower::ServiceExt;

use knot_git::{RefUpdate, Repo};
use knot_index::{CoveredPairs, Index, Resolved};
use knot_types::{
    AccountDid, Indexers, RefName, RepoDid, RepoName, RepoRkey, ServiceDid, UnixSeconds, Visibility,
};

use common::{
    World, declared, ghost, knot_service_did, name_spindle, nsid, owner, post_as, post_authed,
    stranger,
};

const REFRESH: &str = "org.tangled.space.refreshLease";
const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const PUSH: &str = "org.tangled.git.receivePack";
const DELIBERI: &str = "did:web:deliberi.example";

fn helper() -> AccountDid {
    AccountDid::new("did:plc:helper").unwrap()
}

fn bobbin() -> ServiceDid {
    ServiceDid::from(common::bobbin())
}

fn deliberi() -> ServiceDid {
    ServiceDid::new(DELIBERI).unwrap()
}

fn world() -> World {
    World::declaring(
        Indexers::new(vec![
            declared(common::bobbin().as_str(), &[DESCRIBE]),
            declared(DELIBERI, &[DESCRIBE]),
        ])
        .unwrap(),
    )
}

fn hidden_repo(world: &World) -> RepoDid {
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    world.list_default_indexers(&hidden);
    world.add_collaborator(&hidden, &helper(), &owner(), UnixSeconds::new(1_000));
    hidden
}

fn repo_audience(repo: &RepoDid) -> ServiceDid {
    ServiceDid::new(repo.as_str()).unwrap()
}

async fn refresh(
    world: &World,
    actor: &AccountDid,
    audience: &ServiceDid,
    input: Value,
) -> (StatusCode, Value) {
    post_as(world, &nsid(REFRESH), actor, audience, input).await
}

fn expiry(world: &World, repo: &RepoDid, indexer: &ServiceDid) -> Option<UnixSeconds> {
    world
        .state
        .index
        .lease_expiry(repo, indexer, world.state.now())
}

fn leased(answer: &Value) -> Vec<&str> {
    answer["leases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|lease| lease["indexer"].as_str().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_refreshes_every_indexer_on_the_list() {
    let world = world();
    let hidden = hidden_repo(&world);

    let (status, answer) = refresh(
        &world,
        &owner(),
        &repo_audience(&hidden),
        json!({ "repo": hidden }),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(leased(&answer), vec![bobbin().as_str(), DELIBERI]);
    assert!(answer["leases"][0]["expiresAt"].is_string());
    assert!(expiry(&world, &hidden, &bobbin()).is_some());
    assert!(expiry(&world, &hidden, &deliberi()).is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_collaborator_refreshes_one_indexer_with_a_knot_token() {
    let world = world();
    let hidden = hidden_repo(&world);

    let input = json!({ "repo": hidden, "indexer": bobbin() });
    let (status, answer) = refresh(&world, &helper(), &knot_service_did(), input).await;

    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(leased(&answer), vec![bobbin().as_str()]);
    assert!(expiry(&world, &hidden, &bobbin()).is_some());
    assert_eq!(expiry(&world, &hidden, &deliberi()), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_indexer_off_the_list_gets_no_lease() {
    let world = world();
    let hidden = hidden_repo(&world);

    let input = json!({ "repo": hidden, "indexer": "did:web:elsewhere.example" });
    let (status, answer) = refresh(&world, &owner(), &repo_audience(&hidden), input).await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert_eq!(
        world.state.index.take_unsaved_leases(world.state.now()),
        None
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn strangers_blocked_collaborators_spindles_and_indexers_get_no_lease() {
    let world = world();
    let hidden = hidden_repo(&world);
    let blocked = AccountDid::new("did:plc:blocked").unwrap();
    let ci = AccountDid::new("did:web:ci.example").unwrap();
    world.add_collaborator(&hidden, &blocked, &owner(), UnixSeconds::new(1_000));
    world.ban(&blocked, UnixSeconds::new(1_001));
    name_spindle(&world, &hidden, Some(&ci));

    let (missing, missing_answer) = refresh(
        &world,
        &owner(),
        &knot_service_did(),
        json!({ "repo": ghost() }),
    )
    .await;
    assert_eq!(missing, StatusCode::NOT_FOUND);
    for refused in [stranger(), blocked, ci] {
        let (status, answer) = refresh(
            &world,
            &refused,
            &knot_service_did(),
            json!({ "repo": hidden }),
        )
        .await;
        assert_eq!(
            (status, &answer),
            (missing, &missing_answer),
            "{refused} gets what a missing repo gets"
        );
    }
    let (status, answer) = refresh(
        &world,
        &common::bobbin(),
        &repo_audience(&hidden),
        json!({ "repo": hidden }),
    )
    .await;
    assert_eq!(
        (status, &answer),
        (missing, &missing_answer),
        "an unleased indexer gets what a missing repo gets"
    );
    let (status, answer) = refresh(
        &world,
        &common::bobbin(),
        &knot_service_did(),
        json!({ "repo": hidden }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{answer}");

    assert_eq!(
        world.state.index.take_unsaved_leases(world.state.now()),
        None
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_gets_the_missing_answer_while_collaborators_are_still_loading() {
    let world = world();
    let loading = RepoDid::new("did:plc:loadingfixture").unwrap();
    world.layout.create(&loading).unwrap();
    world.register_as(
        &loading,
        &RepoName::new("loading").unwrap(),
        &RepoRkey::new("loading").unwrap(),
        Visibility::Private,
    );

    let hidden = refresh(
        &world,
        &stranger(),
        &knot_service_did(),
        json!({ "repo": loading }),
    )
    .await;
    let missing = refresh(
        &world,
        &stranger(),
        &knot_service_did(),
        json!({ "repo": ghost() }),
    )
    .await;

    assert_eq!(hidden, missing);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_public_repo_has_no_leases() {
    let world = world();
    let open = world.fixture_repo("open", Visibility::Public);

    let (status, answer) = refresh(
        &world,
        &owner(),
        &knot_service_did(),
        json!({ "repo": open }),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_for_the_wrong_audience_or_method_is_unauthorized() {
    let world = world();
    let hidden = hidden_repo(&world);
    let body = serde_json::to_vec(&json!({ "repo": hidden })).unwrap();

    let other_audience = ServiceDid::new("did:web:elsewhere.example").unwrap();
    let (status, _) = refresh(&world, &owner(), &other_audience, json!({ "repo": hidden })).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "aud is another service");

    let token = common::service_jwt_for(&nsid(PUSH), &owner(), &knot_service_did());
    let request = Request::builder()
        .method("POST")
        .uri(format!("/xrpc/{REFRESH}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.clone()))
        .unwrap();
    let response = world.router.clone().oneshot(request).await.unwrap();
    assert_eq!(
        response.status(),
        StatusCode::UNAUTHORIZED,
        "lxm is another method"
    );

    let anonymous = Request::builder()
        .method("POST")
        .uri(format!("/xrpc/{REFRESH}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap();
    let response = world.router.clone().oneshot(anonymous).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "no token");

    assert_eq!(
        world.state.index.take_unsaved_leases(world.state.now()),
        None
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

fn live(index: &Index, at: UnixSeconds) -> CoveredPairs {
    let Resolved::Ready(covered) = index.covered_pairs(at) else {
        panic!("the covered pairs are warming");
    };
    covered
}

#[tokio::test(flavor = "multi_thread")]
async fn persisted_leases_load_back_and_expired_ones_are_dropped() {
    let world = world();
    let hidden = hidden_repo(&world);
    let started = world.state.now();
    world.state.index.refresh_lease(&hidden, &bobbin(), started);
    persist(&world, started);

    let reloaded = fresh_index(&world);
    assert_eq!(reloaded.lease_expiry(&hidden, &bobbin(), started), None);
    load(&world, &reloaded, started);
    assert_eq!(
        live(&reloaded, started),
        live(&world.state.index, started),
        "the same lease with the same expiry"
    );
    assert_eq!(live(&reloaded, started).live.len(), 1);

    let long_after = UnixSeconds::new(started.get() + 15 * 86_400);
    let lapsed = fresh_index(&world);
    load(&world, &lapsed, long_after);
    assert_eq!(lapsed.lease_expiry(&hidden, &bobbin(), long_after), None);
    assert_eq!(lapsed.take_unsaved_leases(long_after), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_written_when_nothing_changed() {
    let world = world();
    let hidden = hidden_repo(&world);
    let meta = Repo::open(&world.state.meta_path).unwrap();
    let name = RefName::new(knot_xrpc::LEASES_REF).unwrap();

    persist(&world, world.state.now());
    assert_eq!(meta.find_ref(&name).unwrap(), None, "no lease, no blob");

    world
        .state
        .index
        .refresh_lease(&hidden, &bobbin(), world.state.now());
    persist(&world, world.state.now());
    let written = meta
        .find_ref(&name)
        .unwrap()
        .expect("the refresh is persisted");

    persist(&world, world.state.now());
    assert_eq!(meta.find_ref(&name).unwrap(), Some(written));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blob_that_wont_parse_or_is_an_old_shape_boots_with_no_leases() {
    let old_shape =
        br#"{"leases":[{"repo":"did:plc:squid","indexer":"did:web:bobbin.example","expires_at":99999999,"renewed_at":1000}]}"#;
    for stored in [&b"{ not leases"[..], old_shape] {
        let world = world();
        let hidden = hidden_repo(&world);
        let meta = Repo::open(&world.state.meta_path).unwrap();
        let blob = meta.git().write_blob(stored).unwrap().detach();
        meta.update_ref(&RefUpdate::Create {
            name: RefName::new(knot_xrpc::LEASES_REF).unwrap(),
            new: knot_types::Oid::from(blob),
        })
        .unwrap();

        let index = fresh_index(&world);
        load(&world, &index, world.state.now());

        assert_eq!(
            index.lease_expiry(&hidden, &bobbin(), world.state.now()),
            None
        );
        assert_eq!(index.take_unsaved_leases(world.state.now()), None);
    }
}

#[tokio::test]
async fn the_boot_spindle_backfill_masks_lease_refresh() {
    let world = world();
    let spindle = helper();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let (created, answer) = post_authed(
        &world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        json!({
            "name": "hidden", "defaultBranch": "main", "private": true, "spindle": spindle,
        }),
    )
    .await;
    assert_eq!(created, StatusCode::OK, "{answer}");
    let hidden = RepoDid::new(answer["did"].as_str().unwrap()).unwrap();
    world.list_default_indexers(&hidden);
    world.add_collaborator(&hidden, &spindle, &owner(), UnixSeconds::new(1_000));
    name_spindle(&world, &hidden, None);
    let world = world.restarted().await;
    world.state.index.defer_boot_spindles();

    let audience = knot_service_did();
    let missing = refresh(&world, &spindle, &audience, json!({ "repo": ghost() })).await;
    assert_eq!(missing.0, StatusCode::NOT_FOUND);
    let pending = refresh(&world, &spindle, &audience, json!({ "repo": hidden })).await;
    assert_eq!(
        pending, missing,
        "the warming spindle is not a member for leases"
    );
    assert_eq!(expiry(&world, &hidden, &bobbin()), None);

    assert!(!knot_xrpc::materialize::retry_spindles(&world.state));
    let reconciled = refresh(&world, &spindle, &audience, json!({ "repo": hidden })).await;
    assert_eq!(
        reconciled, missing,
        "the resolved spindle still can't grant leases"
    );
    let member = refresh(&world, &owner(), &audience, json!({ "repo": hidden })).await;
    assert_eq!(member.0, StatusCode::OK, "{}", member.1);
    assert!(expiry(&world, &hidden, &bobbin()).is_some());
}
