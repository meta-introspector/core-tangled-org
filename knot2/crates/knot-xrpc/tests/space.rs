mod common;

use http::{HeaderMap, StatusCode};
use knot_index::Resolved;
use knot_types::{AccountDid, RepoDid, ServiceDid, UnixSeconds, Visibility};
use proptest::prelude::*;
use proptest::test_runner::TestCaseResult;

use common::{
    World, bearer_headers, bobbin, create_ticket, enable_chain, get_with_headers, nsid, owner,
    stranger, world_declaring,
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

fn uris(page: &serde_json::Value) -> Vec<String> {
    page["spaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|space| space["uri"].as_str().unwrap().to_owned())
        .collect()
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
    assert_eq!(
        whole["ops"].as_array().unwrap().len(),
        1 + world.state.indexers.iter().count() + 2,
        "the indexer lists the fixture seeds come before the tickets"
    );

    let git = knot_git::Repo::open(world.layout.repo_path(&hidden).unwrap()).unwrap();
    let tip = knot_cob2::Store::open(git.git().clone())
        .tip()
        .unwrap()
        .unwrap();
    let parent = git
        .git()
        .find_object(tip)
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
async fn collaborators_leased_indexers_and_public_readers_list_ops() {
    let world = world_declaring(&[OPS]);
    let hidden = repo(&world, "hidden", Visibility::Private);
    let open = repo(&world, "open", Visibility::Public);
    create_ticket(&world, &hidden, "kelp", "").await;
    create_ticket(&world, &open, "reef", "").await;
    let mate = AccountDid::new("did:plc:clownfish").unwrap();
    world.add_collaborator(&hidden, &mate, &owner(), world.state.now());

    let expected = 1 + world.state.indexers.iter().count() + 1;
    let (status, page) = ops_as(&world, &hidden, "", &mate).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["ops"].as_array().unwrap().len(), expected);

    lease_bobbin(&world, &hidden);
    let (status, page) = ops_as(&world, &hidden, "", &bobbin()).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["ops"].as_array().unwrap().len(), expected);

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

// bobbin drops any held repo a listing leaves out, so a warming knot answers 503
#[tokio::test(flavor = "multi_thread")]
async fn a_restarting_knot_asks_its_indexer_to_retry_listing() {
    let world = world_declaring(&[SPACES]);
    let hidden = repo(&world, "hidden", Visibility::Private);
    lease_bobbin(&world, &hidden);
    let (status, listed) = spaces_as(&world, "", &bobbin()).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(
        uris(&listed),
        [hidden.to_string()],
        "leased before the restart"
    );

    let world = world.restarted_while_warming().await;
    let headers = bearer_headers(&nsid(SPACES), &bobbin(), &common::knot_service_did());
    let (status, headers, body) =
        get_with_headers(&world, &format!("/xrpc/{SPACES}"), headers).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body:?}");
    assert_eq!(headers[http::header::RETRY_AFTER], "60");

    world.state.index.warm_collaborators();
    let (status, listed) = spaces_as(&world, "", &bobbin()).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(uris(&listed), [hidden.to_string()]);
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

fn check_cursor(page: &serde_json::Value, expected: Option<&str>) -> TestCaseResult {
    match expected {
        Some(expected) => prop_assert_eq!(page["cursor"].as_str(), Some(expected)),
        None => prop_assert!(page.get("cursor").is_none(), "extra page after {page}"),
    }
    Ok(())
}

async fn check_space_pages(
    repos: Vec<(bool, bool)>,
    as_indexer: bool,
    limit: usize,
) -> TestCaseResult {
    let world = world_declaring(&[SPACES]);
    let actor = if as_indexer { bobbin() } else { owner() };
    let mut expected = Vec::new();
    for (n, (private, leased)) in repos.into_iter().enumerate().rev() {
        let visibility = if private {
            Visibility::Private
        } else {
            Visibility::Public
        };
        let did = world.fixture_repo(&format!("page{n}"), visibility);
        if private {
            world.list_default_indexers(&did);
            if leased {
                lease_bobbin(&world, &did);
            }
            if !as_indexer || leased {
                expected.push(did.to_string());
            }
        }
    }
    expected.sort();

    let mut query = format!("limit={limit}");
    for start in (0..expected.len().max(1)).step_by(limit) {
        let (status, page) = spaces_as(&world, &query, &actor).await;
        prop_assert_eq!(status, StatusCode::OK, "{}", page);
        let end = (start + limit).min(expected.len());
        let got = uris(&page);
        prop_assert_eq!(got.as_slice(), &expected[start..end], "{}", query);
        let next = (end < expected.len()).then(|| expected[end - 1].as_str());
        check_cursor(&page, next)?;
        if let Some(cursor) = page["cursor"].as_str() {
            query = format!("limit={limit}&cursor={cursor}");
        }
    }
    Ok(())
}

async fn check_ops_pages(prefix: usize, count: usize, limit: usize) -> TestCaseResult {
    let world = World::new();
    let did = repo(&world, "pageops", Visibility::Private);
    let git = world.layout.open(&did).unwrap();
    let actor = owner();
    let tip_rev = || {
        let (_, rev) = knot_cob2::Store::open(git.git().clone())
            .signed_tip()
            .unwrap()
            .unwrap();
        rev.to_string()
    };
    let seeded = tip_rev();
    let mut written = Vec::new();
    for n in 0..prefix + count {
        let (key, cid) = create_ticket(&world, &did, &format!("ticket {n}"), "").await;
        written.push((key.to_string(), tip_rev(), cid.to_string()));
    }

    let since = match prefix {
        0 => seeded,
        _ => written[prefix - 1].1.clone(),
    };
    let mut query = format!("&limit={limit}&since={since}");
    for start in (prefix..prefix + count.max(1)).step_by(limit) {
        let (status, page) = ops_as(&world, &did, &query, &actor).await;
        prop_assert_eq!(status, StatusCode::OK, "{}", page);
        let end = (start + limit).min(written.len());
        let ops = page["ops"].as_array().unwrap();
        let got: Vec<_> = ops
            .iter()
            .map(|op| {
                (
                    op["rkey"].as_str().unwrap().to_owned(),
                    op["rev"].as_str().unwrap().to_owned(),
                    op["cid"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        prop_assert_eq!(got.as_slice(), &written[start..end], "{}", query);
        let collection = common::ticket_collection();
        for op in ops {
            prop_assert_eq!(op["action"].as_str(), Some("create"));
            prop_assert_eq!(op["collection"].as_str(), Some(collection.as_str()));
            prop_assert!(op["prev"].is_null());
            prop_assert!(op.get("value").is_none() && op.get("record").is_none());
        }
        let next = (end < written.len()).then(|| written[end - 1].1.as_str());
        check_cursor(&page, next)?;
        if let Some(cursor) = page["cursor"].as_str() {
            query = format!("&limit={limit}&cursor={cursor}&since={since}");
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn spaces_pages_walk_sorted_fixture_dids(
        repos in prop::collection::vec((any::<bool>(), any::<bool>()), 0..=12),
        as_indexer in any::<bool>(),
        limit in 1usize..=5,
    ) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
            .block_on(check_space_pages(repos, as_indexer, limit))?;
    }

    #[test]
    fn ops_pages_walk_fixture_writes_after_since(
        prefix in 0usize..=3,
        count in 0usize..=7,
        limit in 1usize..=5,
    ) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
            .block_on(check_ops_pages(prefix, count, limit))?;
    }
}
