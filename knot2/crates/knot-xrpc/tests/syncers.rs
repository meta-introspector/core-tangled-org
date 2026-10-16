mod common;

use http::{HeaderMap, HeaderValue, StatusCode, header};
use knot_types::{AccountDid, RepoDid, RepoName, RepoRkey, Syncers, Visibility};

use common::{World, declared, get_with_headers, nsid, owner, post_as, service_jwt};

const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const CREATE: &str = "com.atproto.repo.createRecord";

fn bobbin() -> AccountDid {
    AccountDid::new("did:web:bobbin.example").unwrap()
}

fn world_declaring(lxm: &[&str]) -> World {
    let bobbin = declared(bobbin().as_str(), lxm);
    World::declaring(Syncers::new(vec![bobbin]).unwrap())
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

async fn describe_as(world: &World, did: &RepoDid, actor: &AccountDid) -> (StatusCode, String) {
    let mut headers = HeaderMap::new();
    let token = service_jwt(&nsid(DESCRIBE), actor);
    headers.insert(
        header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    let path = format!("/xrpc/{DESCRIBE}?repo={did}");
    let (status, _, body) = get_with_headers(world, &path, headers).await;
    let body = String::from_utf8_lossy(&body).replace(did.as_str(), "<repo>");
    (status, body)
}

#[tokio::test]
async fn a_declared_syncer_reads_a_public_repo_like_anyone() {
    let world = world_declaring(&[DESCRIBE]);
    let open = repo(&world, "open", Visibility::Public);
    let (status, body) = describe_as(&world, &open, &bobbin()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_declared_syncer_reads_a_private_repo_only_while_a_member_holds_a_lease() {
    let world = world_declaring(&[DESCRIBE]);
    let hidden = repo(&world, "hidden", Visibility::Private);
    let ghost = RepoDid::new("did:plc:ghostfixture").unwrap();

    let private = describe_as(&world, &hidden, &bobbin()).await;
    let missing = describe_as(&world, &ghost, &bobbin()).await;
    assert_ne!(private.0, StatusCode::OK);
    assert_eq!(private, missing, "nobody holds a lease yet");

    let (member, _) = describe_as(&world, &hidden, &owner()).await;
    assert_eq!(
        member,
        StatusCode::OK,
        "the owner's read renews their lease"
    );
    let (covered, body) = describe_as(&world, &hidden, &bobbin()).await;
    assert_eq!(covered, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_declared_syncer_is_refused_a_method_outside_its_list() {
    let world = world_declaring(&["com.atproto.sync.getRepo"]);
    let open = repo(&world, "open", Visibility::Public);
    let (status, body) = describe_as(&world, &open, &bobbin()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
}

#[tokio::test]
async fn an_undeclared_service_did_is_a_stranger() {
    let world = world_declaring(&[DESCRIBE]);
    let open = repo(&world, "open", Visibility::Public);
    let hidden = repo(&world, "hidden", Visibility::Private);
    let ghost = RepoDid::new("did:plc:ghostfixture").unwrap();
    let deliberi = AccountDid::new("did:web:deliberi.example").unwrap();

    let (status, body) = describe_as(&world, &open, &deliberi).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let private = describe_as(&world, &hidden, &deliberi).await;
    assert_eq!(private, describe_as(&world, &ghost, &deliberi).await);
    assert_ne!(private.0, StatusCode::OK);
}

#[tokio::test]
async fn a_declared_syncer_cant_write_even_when_its_list_names_the_write() {
    let world = world_declaring(&[DESCRIBE, CREATE]);
    let open = repo(&world, "open", Visibility::Public);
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
