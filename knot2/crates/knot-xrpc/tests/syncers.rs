mod common;

use http::StatusCode;
use knot_types::{AccountDid, RepoDid, Visibility};

use common::{
    Answer, NO_DATE_OR_LENGTH, World, asked_as_missing, bearer_headers, bobbin, get_answer,
    knot_service_did, nsid, owner, post_as, world_declaring,
};

const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const CREATE: &str = "com.atproto.repo.createRecord";

async fn describe_as(world: &World, did: &RepoDid, actor: &AccountDid) -> Answer {
    let headers = bearer_headers(&nsid(DESCRIBE), actor, &knot_service_did());
    let path = format!("/xrpc/{DESCRIBE}?repo={did}");
    get_answer(world, &path, headers, did, NO_DATE_OR_LENGTH).await
}

#[tokio::test]
async fn a_declared_syncer_reads_a_public_repo_like_anyone() {
    let world = world_declaring(&[DESCRIBE]);
    let open = world.fixture_repo("open", Visibility::Public);
    let (status, _, body) = describe_as(&world, &open, &bobbin()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_declared_syncer_reads_a_private_repo_only_while_a_member_holds_a_lease() {
    let world = world_declaring(&[DESCRIBE]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);

    let private = asked_as_missing(
        &hidden,
        async |did| describe_as(&world, did, &bobbin()).await,
        "nobody holds a lease yet",
    )
    .await;
    assert_ne!(private.0, StatusCode::OK);

    let (member, _, _) = describe_as(&world, &hidden, &owner()).await;
    assert_eq!(
        member,
        StatusCode::OK,
        "the owner's read renews their lease"
    );
    let (covered, _, body) = describe_as(&world, &hidden, &bobbin()).await;
    assert_eq!(covered, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_declared_syncer_is_refused_a_method_outside_its_list() {
    let world = world_declaring(&["com.atproto.sync.getRepo"]);
    let open = world.fixture_repo("open", Visibility::Public);
    let (status, _, body) = describe_as(&world, &open, &bobbin()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
}

#[tokio::test]
async fn an_undeclared_service_did_is_a_stranger() {
    let world = world_declaring(&[DESCRIBE]);
    let open = world.fixture_repo("open", Visibility::Public);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let deliberi = AccountDid::new("did:web:deliberi.example").unwrap();

    let (status, _, body) = describe_as(&world, &open, &deliberi).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let private = asked_as_missing(
        &hidden,
        async |did| describe_as(&world, did, &deliberi).await,
        "an undeclared service",
    )
    .await;
    assert_ne!(private.0, StatusCode::OK);
}

#[tokio::test]
async fn a_declared_syncer_cant_write_even_when_its_list_names_the_write() {
    let world = world_declaring(&[DESCRIBE, CREATE]);
    let open = world.fixture_repo("open", Visibility::Public);
    let collection = common::ticket_collection();
    let (status, answer) = post_as(
        &world,
        &nsid(CREATE),
        &bobbin(),
        &knot_types::ServiceDid::new(open.as_str()).unwrap(),
        serde_json::json!({
            "repo": open,
            "collection": &collection,
            "record": {
                "$type": &collection,
                "repo": open,
                "title": "let me in",
                "body": "",
                "state": "open",
                "createdAt": "2026-09-11T00:00:00Z"
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{answer}");
}
