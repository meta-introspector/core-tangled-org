mod common;

use http::StatusCode;
use knot_index::Resolved;
use knot_types::{AccountDid, Did, Indexers, RecordCollection, RepoDid, ServiceDid, UnixSeconds};
use serde_json::{Value, json};

use common::{
    World, collaborator_collection, declared, grant_body, grant_delete_body, nsid, owner, post_as,
    post_authed,
};

const CREATE_RECORD: &str = "com.atproto.repo.createRecord";
const DELETE_RECORD: &str = "com.atproto.repo.deleteRecord";

fn world() -> World {
    let bobbin = Did::new_owned(common::bobbin().as_str()).unwrap();
    let defaults = declared(bobbin.as_str(), &["com.atproto.repo.describeRepo"]);
    let world = World::declaring_administered(Indexers::new(vec![defaults]).unwrap());
    world.publish_service(&bobbin, "#tangled_indexer", "https://bobbin.example");
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    world
}

fn limpet() -> AccountDid {
    AccountDid::new("did:plc:limpet").unwrap()
}

async fn create_repo(world: &World, name: &str, private: bool) -> RepoDid {
    let (status, created) = post_authed(
        world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        json!({ "name": name, "private": private }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "creating {name}: {created}");
    RepoDid::new(created["did"].as_str().unwrap()).unwrap()
}

async fn offer(world: &World, repo: &RepoDid, subject: &AccountDid) -> (StatusCode, Value) {
    post_as(
        world,
        &nsid(CREATE_RECORD),
        &owner(),
        &ServiceDid::new(repo.as_str()).unwrap(),
        grant_body(
            repo,
            &collaborator_collection(),
            subject,
            "2026-09-11T00:00:00Z",
        ),
    )
    .await
}

fn knot_repo(world: &World) -> RepoDid {
    RepoDid::new(world.state.knot_did.as_str()).unwrap()
}

fn block_collection() -> RecordCollection {
    RecordCollection::new("org.tangled.knot.block").unwrap()
}

async fn ban(world: &World, subject: &AccountDid) {
    let body = grant_body(
        &knot_repo(world),
        &block_collection(),
        subject,
        "1970-01-01T00:16:40Z",
    );
    let (status, answer) = post_authed(world, &nsid(CREATE_RECORD), &owner(), body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

async fn unban(world: &World, subject: &AccountDid) {
    let body = grant_delete_body(&knot_repo(world), &block_collection(), subject);
    let (status, answer) = post_authed(world, &nsid(DELETE_RECORD), &owner(), body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

fn collaborates(world: &World, repo: &RepoDid, did: &AccountDid) -> bool {
    world.state.index.ensure_collaborators(repo).unwrap();
    match world.state.index.effective_collaborator(repo, did) {
        Resolved::Ready(collaborates) => collaborates,
        Resolved::Warming => panic!("{repo}'s collaborators are still warming"),
    }
}

fn record_listed(world: &World, repo: &RepoDid, did: &AccountDid) -> bool {
    let key = format!("{}/{}", collaborator_collection(), did);
    let git = knot_git::Repo::open(world.layout.repo_path(repo).unwrap()).unwrap();
    futures::executor::block_on(knot_record::chain::leaves(&git))
        .unwrap()
        .keys()
        .any(|leaf| leaf.as_str() == key)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ban_takes_the_account_off_every_repos_collaborators() {
    let world = world();
    let vault = create_repo(&world, "vault", true).await;
    let atrium = create_repo(&world, "atrium", false).await;
    for repo in [&vault, &atrium] {
        let (status, answer) = offer(&world, repo, &limpet()).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert!(record_listed(&world, repo, &limpet()), "{repo}");
    }
    assert_eq!(
        world.state.index.can_access(&vault, &limpet()),
        Resolved::Ready(true)
    );

    ban(&world, &limpet()).await;
    for repo in [&vault, &atrium] {
        assert!(!collaborates(&world, repo, &limpet()), "{repo}");
        assert!(!record_listed(&world, repo, &limpet()), "{repo}");
    }
    assert_eq!(
        world.state.index.can_access(&vault, &limpet()),
        Resolved::Ready(false)
    );

    unban(&world, &limpet()).await;
    assert!(
        !collaborates(&world, &vault, &limpet()),
        "an unban doesn't bring collaborations back"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_banned_account_cant_be_made_a_collaborator() {
    let world = world();
    let vault = create_repo(&world, "vault", true).await;
    ban(&world, &limpet()).await;

    let (status, answer) = offer(&world, &vault, &limpet()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert!(!collaborates(&world, &vault, &limpet()));

    unban(&world, &limpet()).await;
    let (status, answer) = offer(&world, &vault, &limpet()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(collaborates(&world, &vault, &limpet()));
}
