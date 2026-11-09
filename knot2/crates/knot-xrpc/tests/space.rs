mod common;

use http::{HeaderMap, StatusCode};
use knot_index::Resolved;
use knot_record::chain;
use knot_types::{AccountDid, RepoDid, ServiceDid, UnixSeconds, Visibility};

use common::{
    World, bearer_headers, bobbin, create_ticket, enable_chain, get_with_headers, ghost, nsid,
    owner, stranger, world_declaring,
};

const OPS: &str = "org.tangled.space.listRepoOps";
const SPACES: &str = "org.tangled.space.listSpaces";
const ANCIENT: &str = "2222222222222";

fn repo(world: &World, name: &str, visibility: Visibility) -> RepoDid {
    let did = world.fixture_repo(name, visibility);
    enable_chain(world, &did);
    if visibility == Visibility::Private {
        world.list_default_indexers(&did);
    }
    did
}

fn lease_bobbin(world: &World, repo: &RepoDid) {
    world
        .state
        .index
        .refresh_lease(repo, &ServiceDid::from(bobbin()), world.state.now());
}

// aud is the repo for listRepoOps and the knot for listSpaces
async fn get_as(
    world: &World,
    method: &str,
    query: &str,
    actor: &AccountDid,
    audience: &str,
) -> (StatusCode, serde_json::Value) {
    let audience = knot_types::ServiceDid::new(audience).unwrap();
    let headers = bearer_headers(&nsid(method), actor, &audience);
    let (status, _, body) =
        get_with_headers(world, &format!("/xrpc/{method}?{query}"), headers).await;
    (status, serde_json::from_slice(&body).unwrap_or_default())
}

async fn raw_ops(
    world: &World,
    did: &RepoDid,
    actor: Option<&AccountDid>,
) -> (StatusCode, axum::body::Bytes) {
    let audience = knot_types::ServiceDid::new(did.as_str()).unwrap();
    let headers = actor.map_or_else(HeaderMap::new, |actor| {
        bearer_headers(&nsid(OPS), actor, &audience)
    });
    let path = format!("/xrpc/{OPS}?space={did}");
    let (status, _, body) = get_with_headers(world, &path, headers).await;
    (status, body)
}

async fn ops_as(
    world: &World,
    did: &RepoDid,
    extra: &str,
    actor: &AccountDid,
) -> (StatusCode, serde_json::Value) {
    get_as(
        world,
        OPS,
        &format!("space={did}{extra}"),
        actor,
        did.as_str(),
    )
    .await
}

async fn spaces_as(
    world: &World,
    extra: &str,
    actor: &AccountDid,
) -> (StatusCode, serde_json::Value) {
    get_as(
        world,
        SPACES,
        extra,
        actor,
        common::knot_service_did().as_str(),
    )
    .await
}

fn revs(page: &serde_json::Value) -> Vec<String> {
    page["ops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|op| op["rev"].as_str().unwrap().to_owned())
        .collect()
}

fn rkeys(page: &serde_json::Value) -> Vec<String> {
    page["ops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|op| op["rkey"].as_str().unwrap().to_owned())
        .collect()
}

fn uris(page: &serde_json::Value) -> Vec<String> {
    page["spaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|space| space["uri"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn ops_after_since_come_oldest_first_without_values() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
    let (first, first_cid) = create_ticket(&world, &hidden, "kelp", "a forest").await;
    let (second, _) = create_ticket(&world, &hidden, "urchin", "spiky").await;
    let (third, _) = create_ticket(&world, &hidden, "eel", "long").await;

    let (status, all) = ops_as(&world, &hidden, "", &owner()).await;
    assert_eq!(status, StatusCode::OK, "{all}");
    assert_eq!(
        rkeys(&all),
        [first.to_string(), second.to_string(), third.to_string()]
    );
    let op = &all["ops"][0];
    assert_eq!(op["action"], "create");
    assert_eq!(op["collection"], common::ticket_collection().to_string());
    assert_eq!(op["cid"], first_cid.to_string());
    assert!(op["prev"].is_null(), "a create has no previous version");
    assert!(op.get("value").is_none() && op.get("record").is_none());
    assert!(all.get("cursor").is_none(), "nothing left to page");

    let seen = revs(&all);
    let (status, later) = ops_as(&world, &hidden, &format!("&since={}", seen[0]), &owner()).await;
    assert_eq!(status, StatusCode::OK, "{later}");
    assert_eq!(rkeys(&later), [second.to_string(), third.to_string()]);

    let (_, caught_up) = ops_as(&world, &hidden, &format!("&since={}", seen[2]), &owner()).await;
    assert_eq!(rkeys(&caught_up), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn ops_page_by_cursor_and_the_cursor_wins_over_since() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
    for title in ["kelp", "urchin", "eel"] {
        create_ticket(&world, &hidden, title, "").await;
    }
    let (_, all) = ops_as(&world, &hidden, "", &owner()).await;

    let mut paged = Vec::new();
    let mut extra = "&limit=1".to_owned();
    loop {
        let (status, page) = ops_as(&world, &hidden, &extra, &owner()).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["ops"].as_array().unwrap().len(), 1);
        paged.extend(rkeys(&page));
        match page["cursor"].as_str() {
            Some(cursor) => extra = format!("&limit=1&cursor={cursor}"),
            None => break,
        }
    }
    assert_eq!(paged, rkeys(&all), "the pages add up to the whole log");

    let seen = revs(&all);
    let newest = &seen[2];
    let (_, wins) = ops_as(
        &world,
        &hidden,
        &format!("&since={newest}&cursor={}", seen[0]),
        &owner(),
    )
    .await;
    assert_eq!(rkeys(&wins).len(), 2, "cursor, not since, picked the start");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_since_the_chain_cant_walk_back_to_is_since_too_old() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
    for title in ["kelp", "urchin"] {
        create_ticket(&world, &hidden, title, "").await;
    }
    let (status, whole) = ops_as(&world, &hidden, &format!("&since={ANCIENT}"), &owner()).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "an old since is fine while the chain walks"
    );
    assert_eq!(whole["ops"].as_array().unwrap().len(), 2);

    let git = knot_git::Repo::open(world.layout.repo_path(&hidden).unwrap()).unwrap();
    let tip = chain::tip(&git).unwrap().unwrap();
    let parent = git
        .git()
        .find_object(tip.git.object_id())
        .unwrap()
        .try_into_commit()
        .unwrap()
        .parent_ids()
        .next()
        .unwrap()
        .detach();
    let hex = parent.to_string();
    let loose = world
        .layout
        .repo_path(&hidden)
        .unwrap()
        .join("objects")
        .join(&hex[..2])
        .join(&hex[2..]);
    std::fs::remove_file(&loose).expect("the chain commit is a loose object");

    let (status, refused) = ops_as(&world, &hidden, &format!("&since={ANCIENT}"), &owner()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(refused["error"], "SinceTooOld");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_who_cant_see_the_repo_gets_the_missing_repo_answer_byte_for_byte() {
    let world = world_declaring(&[OPS]);
    let hidden = repo(&world, "hidden", Visibility::Private);
    let ghost = ghost();
    let deliberi = AccountDid::new("did:web:deliberi.example").unwrap();

    let missing = raw_ops(&world, &ghost, Some(&stranger())).await;
    assert_ne!(missing.0, StatusCode::OK);
    for (who, reader) in [
        ("a stranger", Some(stranger())),
        ("an undeclared service", Some(deliberi)),
        ("a listed indexer with no lease", Some(bobbin())),
        ("anonymous", None),
    ] {
        assert_eq!(
            raw_ops(&world, &hidden, reader.as_ref()).await,
            missing,
            "{who}"
        );
    }

    create_ticket(&world, &hidden, "kelp", "").await;
    assert_eq!(
        raw_ops(&world, &hidden, Some(&bobbin())).await,
        missing,
        "a member's own write refreshes no lease"
    );
    lease_bobbin(&world, &hidden);
    let (status, page) = ops_as(&world, &hidden, "", &bobbin()).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["ops"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_collaborator_lists_ops_and_a_public_repo_needs_no_login() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
    let open = repo(&world, "open", Visibility::Public);
    create_ticket(&world, &hidden, "kelp", "").await;
    create_ticket(&world, &open, "reef", "").await;
    let mate = AccountDid::new("did:plc:clownfish").unwrap();
    world.add_collaborator(&hidden, &mate, &owner(), world.state.now());

    let (status, page) = ops_as(&world, &hidden, "", &mate).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["ops"].as_array().unwrap().len(), 1);

    let (status, _, body) = get_with_headers(
        &world,
        &format!("/xrpc/{OPS}?space={open}"),
        HeaderMap::new(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
}

#[tokio::test(flavor = "multi_thread")]
async fn list_spaces_for_an_indexer_carries_the_lease_expiry() {
    let world = world_declaring(&[SPACES]);
    let hidden = repo(&world, "hidden", Visibility::Private);
    repo(&world, "open", Visibility::Public);

    let (status, none) = spaces_as(&world, "", &bobbin()).await;
    assert_eq!(status, StatusCode::OK, "{none}");
    assert!(uris(&none).is_empty(), "nobody refreshed a lease yet");

    lease_bobbin(&world, &hidden);
    let Resolved::Ready(covered) = world.state.index.covered_pairs(world.state.now()) else {
        panic!("the index is warm");
    };
    let (status, listed) = spaces_as(&world, "", &bobbin()).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(uris(&listed), [hidden.to_string()], "only private repos");
    let expires = listed["spaces"][0]["expiresAt"].as_str().unwrap();
    assert!(expires.starts_with("1970-01-"), "{expires}");
    assert_eq!(covered.live.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn list_spaces_for_users_and_anonymous() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);

    let (status, mine) = spaces_as(&world, "", &owner()).await;
    assert_eq!(status, StatusCode::OK, "{mine}");
    assert_eq!(uris(&mine), [hidden.to_string()]);
    assert!(
        mine["spaces"][0].get("expiresAt").is_none(),
        "a user has no expiry"
    );

    let (status, theirs) = spaces_as(&world, "", &stranger()).await;
    assert_eq!(status, StatusCode::OK, "{theirs}");
    assert!(uris(&theirs).is_empty());

    let (status, _, _) =
        get_with_headers(&world, &format!("/xrpc/{SPACES}"), HeaderMap::new()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

async fn strangers_spaces(world: &World) -> Vec<String> {
    let (status, page) = spaces_as(world, "", &stranger()).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    uris(&page)
}

#[tokio::test(flavor = "multi_thread")]
async fn adding_and_removing_a_collaborator_moves_the_repo_in_and_out_of_their_listing() {
    let world = World::new();
    let hidden = repo(&world, "hidden", Visibility::Private);
    assert!(strangers_spaces(&world).await.is_empty());

    world.add_collaborator(&hidden, &stranger(), &owner(), UnixSeconds::new(1_000));
    assert_eq!(strangers_spaces(&world).await, [hidden.to_string()]);

    world.remove_collaborator(&hidden, &stranger(), UnixSeconds::new(1_001));
    assert!(strangers_spaces(&world).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn list_spaces_pages_by_repo_did() {
    let world = World::new();
    let mut made: Vec<String> = ["anemone", "barnacle", "cowrie"]
        .iter()
        .map(|name| repo(&world, name, Visibility::Private).to_string())
        .collect();
    made.sort();

    let (_, first) = spaces_as(&world, "limit=2", &owner()).await;
    assert_eq!(uris(&first), made[..2]);
    let cursor = first["cursor"].as_str().unwrap();
    assert_eq!(cursor, made[1]);

    let (_, last) = spaces_as(&world, &format!("limit=2&cursor={cursor}"), &owner()).await;
    assert_eq!(uris(&last), made[2..]);
    assert!(last.get("cursor").is_none());
}
