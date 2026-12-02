mod common;

use http::StatusCode;
use knot_types::{AccountDid, Did, Indexers, RepoDid, ServiceDid, UnixSeconds, Visibility};

use common::{
    Answer, NO_DATE_OR_LENGTH, World, asked_as_missing, bearer_headers, bobbin, declared,
    get_answer, get_with_headers, knot_service_did, nsid, owner, post_as, world_declaring,
};

const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const GET_REPO: &str = "com.atproto.sync.getRepo";
const CREATE: &str = "com.atproto.repo.createRecord";
const LIST_SPACES: &str = "org.tangled.space.listSpaces";
const FETCH: &str = "org.tangled.git.uploadPack";

async fn describe_as(world: &World, did: &RepoDid, actor: &AccountDid) -> Answer {
    let headers = bearer_headers(&nsid(DESCRIBE), actor, &knot_service_did());
    let path = format!("/xrpc/{DESCRIBE}?repo={did}");
    get_answer(world, &path, headers, did, NO_DATE_OR_LENGTH).await
}

fn lease(world: &World, repo: &RepoDid) {
    let indexer = knot_types::ServiceDid::from(bobbin());
    world
        .state
        .index
        .refresh_lease(repo, &indexer, world.state.now());
}

#[tokio::test]
async fn an_indexer_reads_a_public_repo_like_anyone() {
    let world = world_declaring(&[DESCRIBE]);
    let open = world.fixture_repo("open", Visibility::Public);
    let (status, _, body) = describe_as(&world, &open, &bobbin()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn a_listed_indexer_is_refused_a_method_outside_its_entry() {
    let world = world_declaring(&["com.atproto.sync.getRepo"]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    world.list_default_indexers(&hidden);
    lease(&world, &hidden);
    let (status, _, body) = describe_as(&world, &hidden, &bobbin()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
}

fn list_as_written(world: &World, repo: &RepoDid, indexer: &AccountDid, lxm: &[&str]) {
    let entry = declared(indexer.as_str(), lxm);
    world.list_indexers(repo, &Indexers::new(vec![entry]).unwrap());
}

async fn listed_spaces(world: &World) -> Vec<String> {
    let headers = bearer_headers(&nsid(LIST_SPACES), &bobbin(), &knot_service_did());
    let (status, _, body) = get_with_headers(world, &format!("/xrpc/{LIST_SPACES}"), headers).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let page: serde_json::Value = serde_json::from_slice(&body).unwrap();
    page["spaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|space| space["uri"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn an_entry_written_before_the_config_gained_a_method_still_gets_and_lists_it() {
    let world = world_declaring(&[GET_REPO, DESCRIBE, LIST_SPACES]);
    let listed = world.fixture_repo("listed", Visibility::Private);
    list_as_written(&world, &listed, &bobbin(), &[GET_REPO]);
    lease(&world, &listed);
    let (status, _, body) = describe_as(&world, &listed, &bobbin()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(listed_spaces(&world).await, vec![listed.to_string()]);
}

#[tokio::test]
async fn an_entry_can_add_a_method_to_the_configured_ones() {
    let world = world_declaring(&[DESCRIBE]);
    let listed = world.fixture_repo("listed", Visibility::Private);
    list_as_written(&world, &listed, &bobbin(), &[DESCRIBE, LIST_SPACES]);
    lease(&world, &listed);
    assert_eq!(listed_spaces(&world).await, vec![listed.to_string()]);
}

#[tokio::test]
async fn an_indexer_outside_the_config_gets_only_its_entrys_methods() {
    let world = world_declaring(&[DESCRIBE]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let deliberi = AccountDid::new("did:web:deliberi.example").unwrap();
    list_as_written(&world, &hidden, &deliberi, &[GET_REPO]);
    world
        .state
        .index
        .refresh_lease(&hidden, &ServiceDid::from(&deliberi), world.state.now());
    let (status, _, body) = describe_as(&world, &hidden, &deliberi).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
}

#[tokio::test]
async fn an_indexer_off_a_repos_list_neither_reads_nor_lists_it() {
    let world = world_declaring(&[DESCRIBE, LIST_SPACES]);
    let listed = world.fixture_repo("listed", Visibility::Private);
    let unlisted = world.fixture_repo("unlisted", Visibility::Private);
    world.list_default_indexers(&listed);
    for repo in [&listed, &unlisted] {
        lease(&world, repo);
    }

    let (status, _, body) = describe_as(&world, &listed, &bobbin()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let private = asked_as_missing(
        &unlisted,
        async |did| describe_as(&world, did, &bobbin()).await,
        "a repo that doesn't list bobbin",
    )
    .await;
    assert_ne!(private.0, StatusCode::OK);
    assert_eq!(listed_spaces(&world).await, vec![listed.to_string()]);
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
async fn a_listed_indexer_cant_write_even_when_its_entry_names_the_write() {
    let world = world_declaring(&[DESCRIBE, CREATE]);
    let open = world.fixture_repo("open", Visibility::Public);
    world.list_default_indexers(&open);
    lease(&world, &open);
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

fn ink() -> AccountDid {
    AccountDid::new("did:plc:ink").unwrap()
}

async fn fetch_as(world: &World, actor: &AccountDid) -> StatusCode {
    post_as(
        world,
        &nsid(FETCH),
        actor,
        &knot_service_did(),
        serde_json::json!({}),
    )
    .await
    .0
}

#[tokio::test]
async fn an_inactive_entry_doesnt_make_an_account_an_indexer_knot_wide() {
    let world = World::new();
    let ex_collab = world.fixture_repo("ex-collab", Visibility::Private);
    let limpet = AccountDid::new("did:plc:limpet").unwrap();
    world.add_collaborator(&ex_collab, &limpet, &owner(), UnixSeconds::new(1_000));
    let entry = Indexers::new(vec![declared(ink().as_str(), &[DESCRIBE])]).unwrap();
    world.list_indexers_as(&ex_collab, &entry, &limpet, &[]);
    world.remove_collaborator(&ex_collab, &limpet, UnixSeconds::new(1_000));
    assert_eq!(fetch_as(&world, &ink()).await, StatusCode::OK);

    let blocked = world.fixture_repo("blocked", Visibility::Private);
    world.list_indexers_as(&blocked, &entry, &owner(), &[ServiceDid::from(ink())]);
    assert_eq!(fetch_as(&world, &ink()).await, StatusCode::OK);
}

#[tokio::test]
async fn a_did_that_listens_as_an_indexer_is_refused_as_an_account_with_no_entries() {
    let world = World::new();
    let quill = AccountDid::new("did:web:quill.example").unwrap();
    world.publish_service(
        &Did::new_owned(quill.as_str()).unwrap(),
        "#tangled_indexer",
        "https://quill.example",
    );

    assert_eq!(fetch_as(&world, &quill).await, StatusCode::UNAUTHORIZED);
    assert_eq!(fetch_as(&world, &ink()).await, StatusCode::OK);
}

async fn spaces_answer(world: &World, actor: &AccountDid) -> (StatusCode, String) {
    let headers = bearer_headers(&nsid(LIST_SPACES), actor, &knot_service_did());
    let (status, _, body) = get_with_headers(world, &format!("/xrpc/{LIST_SPACES}"), headers).await;
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn an_indexer_whose_every_entry_is_blocked_lists_what_an_indexer_listed_nowhere_lists() {
    let world = world_declaring(&[DESCRIBE, LIST_SPACES]);
    let nowhere = spaces_answer(&world, &bobbin()).await;
    assert_eq!(nowhere.0, StatusCode::OK, "{}", nowhere.1);

    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let entry = Indexers::new(vec![declared(bobbin().as_str(), &[DESCRIBE, LIST_SPACES])]).unwrap();
    world.list_indexers_as(&hidden, &entry, &owner(), &[ServiceDid::from(bobbin())]);
    lease(&world, &hidden);
    assert_eq!(spaces_answer(&world, &bobbin()).await, nowhere);
}

fn quill() -> AccountDid {
    AccountDid::new("did:web:quill.example").unwrap()
}

fn indexers_on_the_collaborators(world: &World, repo: &RepoDid) -> [AccountDid; 2] {
    world.publish_service(
        &Did::new_owned(quill().as_str()).unwrap(),
        "#tangled_indexer",
        "https://quill.example",
    );
    for indexer in [bobbin(), quill()] {
        world.add_collaborator(repo, &indexer, &owner(), UnixSeconds::new(1_000));
    }
    [bobbin(), quill()]
}

#[tokio::test]
async fn an_indexer_on_a_repos_collaborators_reads_it_like_a_stranger() {
    let world = world_declaring(&[DESCRIBE]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    for indexer in indexers_on_the_collaborators(&world, &hidden) {
        let private = asked_as_missing(
            &hidden,
            async |did| describe_as(&world, did, &indexer).await,
            &format!("{indexer} on the collaborators"),
        )
        .await;
        assert_ne!(private.0, StatusCode::OK);
    }
}

async fn ticket_as(world: &World, repo: &RepoDid, actor: &AccountDid) -> (StatusCode, String) {
    let collection = common::ticket_collection();
    let (status, answer) = post_as(
        world,
        &nsid(CREATE),
        actor,
        &ServiceDid::new(repo.as_str()).unwrap(),
        serde_json::json!({
            "repo": repo,
            "collection": &collection,
            "record": {
                "$type": &collection,
                "repo": repo,
                "title": "let me in",
                "body": "",
                "state": "open",
                "createdAt": "2026-09-11T00:00:00Z"
            }
        }),
    )
    .await;
    (status, answer.to_string().replace(repo.as_str(), "<repo>"))
}

#[tokio::test]
async fn an_indexer_on_a_repos_collaborators_cant_write_to_it() {
    let world = world_declaring(&[DESCRIBE]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    common::enable_chain(&world, &hidden);
    for indexer in indexers_on_the_collaborators(&world, &hidden) {
        let written = asked_as_missing(
            &hidden,
            async |did| ticket_as(&world, did, &indexer).await,
            &format!("{indexer} on the collaborators"),
        )
        .await;
        assert_ne!(written.0, StatusCode::OK);
    }
}

// a plain account has an entry only if its did doc stopped publishing #tangled_indexer
// after the entry was written
#[tokio::test]
async fn an_account_named_by_a_stale_entry_lists_its_own_private_repos() {
    let world = World::new();
    let listing = world.fixture_repo("listing", Visibility::Private);
    let entry = Indexers::new(vec![declared(ink().as_str(), &[DESCRIBE, LIST_SPACES])]).unwrap();
    world.list_indexers_as(&listing, &entry, &owner(), &[]);
    let own = world.fixture_repo("own", Visibility::Private);
    world.add_collaborator(&own, &ink(), &owner(), UnixSeconds::new(1_000));

    let (status, body) = spaces_answer(&world, &ink()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let page: serde_json::Value = serde_json::from_str(&body).unwrap();
    let spaces: Vec<&str> = page["spaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|space| space["uri"].as_str().unwrap())
        .collect();
    assert_eq!(spaces, vec![own.as_str()]);
}

#[tokio::test]
async fn a_listed_indexer_reads_a_private_repo_only_while_it_holds_a_lease() {
    let world = world_declaring(&[DESCRIBE]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    world.list_default_indexers(&hidden);

    let private = asked_as_missing(
        &hidden,
        async |did| describe_as(&world, did, &bobbin()).await,
        "nobody holds a lease yet",
    )
    .await;
    assert_ne!(private.0, StatusCode::OK);

    let (member, _, _) = describe_as(&world, &hidden, &owner()).await;
    assert_eq!(member, StatusCode::OK);
    let (still, _, _) = describe_as(&world, &hidden, &bobbin()).await;
    assert_ne!(still, StatusCode::OK, "the owner's read refreshes nothing");

    lease(&world, &hidden);
    let (covered, _, body) = describe_as(&world, &hidden, &bobbin()).await;
    assert_eq!(covered, StatusCode::OK, "{body}");
}

const LIST_RECORDS: &str = "com.atproto.repo.listRecords";
const LIST_OPS: &str = "org.tangled.space.listRepoOps";
const GET_ENTRY: &str = "org.tangled.git.getEntry";

fn publish_bobbin(world: &World) {
    world.publish_service(
        &Did::new_owned(bobbin().as_str()).unwrap(),
        "#tangled_indexer",
        "https://bobbin.example",
    );
}

async fn get_from_peer(
    world: &World,
    path: &str,
    headers: http::HeaderMap,
    peer: u8,
) -> StatusCode {
    let mut req = common::request("GET", path, None, None, axum::body::Body::empty());
    req.headers_mut().extend(headers);
    req.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [192, 0, 2, peer],
            443,
        ))));
    common::oneshot(&world.router, req).await.0
}

#[tokio::test]
async fn leased_private_sync_shares_a_budget_across_methods_and_peers() {
    let world = World::new();
    publish_bobbin(&world);
    let (repo, _work, _) = common::committed_repo(&world, "hidden", Visibility::Private);
    common::enable_chain(&world, &repo);
    let methods = [LIST_SPACES, LIST_RECORDS, GET_REPO, LIST_OPS, GET_ENTRY];
    list_as_written(&world, &repo, &bobbin(), &methods);
    lease(&world, &repo);
    let queries = [
        String::new(),
        format!("?repo={repo}&collection={}", common::fixture_collection()),
        format!("?did={repo}"),
        format!("?space={repo}"),
        format!("?repo={repo}&ref=main&path=README.md"),
    ];
    let read = |i: usize, peer| {
        let world = &world;
        let method = methods[i];
        let path = format!("/xrpc/{method}{}", queries[i]);
        async move {
            let headers = bearer_headers(&nsid(method), &bobbin(), &knot_service_did());
            get_from_peer(world, &path, headers, peer).await
        }
    };
    for wave in 0..9 {
        for (method, status) in methods
            .into_iter()
            .zip(futures::future::join_all((0..5).map(|i| read(i, 1))).await)
        {
            assert_eq!(status, StatusCode::OK, "{method} in wave {wave}");
        }
    }
    for i in 0..3 {
        assert_eq!(read(i, 1).await, StatusCode::OK);
    }
    assert_eq!(read(0, 2).await, StatusCode::OK);

    let path = format!("/xrpc/{DESCRIBE}?repo={}", world.state.knot_repo);
    for (peer, remaining) in [(1, 20), (2, 19)] {
        for _ in 0..remaining {
            assert_eq!(
                get_from_peer(&world, &path, Default::default(), peer).await,
                StatusCode::OK
            );
        }
        assert_eq!(
            get_from_peer(&world, &path, Default::default(), peer).await,
            StatusCode::TOO_MANY_REQUESTS
        );
    }
}

#[tokio::test]
async fn on_open_knots_only_configured_indexers_can_move_the_charge() {
    for configured in [false, true] {
        let entry = declared(bobbin().as_str(), &[LIST_SPACES]);
        let indexers = if configured {
            Indexers::new(vec![entry]).unwrap()
        } else {
            Indexers::default()
        };
        let world = World::declaring_under(indexers, knot_types::AdmissionPolicy::Open);
        publish_bobbin(&world);
        let repo = world.fixture_repo("hidden", Visibility::Private);
        list_as_written(&world, &repo, &bobbin(), &[LIST_SPACES]);
        lease(&world, &repo);
        for _ in 0..20 {
            assert_eq!(listed_spaces(&world).await, vec![repo.to_string()]);
        }
        let expected = if configured {
            StatusCode::OK
        } else {
            StatusCode::TOO_MANY_REQUESTS
        };
        assert_eq!(spaces_answer(&world, &bobbin()).await.0, expected);
    }
}

#[tokio::test]
async fn an_indexer_without_a_current_private_allowed_lease_still_spends_peer_tokens() {
    use std::time::Duration;

    let public = (Visibility::Public, true, LIST_SPACES, Duration::ZERO);
    let unlisted = (Visibility::Private, false, LIST_SPACES, Duration::ZERO);
    let disallowed = (Visibility::Private, true, DESCRIBE, Duration::ZERO);
    let expired = (
        Visibility::Private,
        true,
        LIST_SPACES,
        knot_index::LeaseTtl::DEFAULT.get(),
    );
    for (visibility, listed, method, age) in [public, unlisted, disallowed, expired] {
        let world = World::new();
        publish_bobbin(&world);
        let repo = world.fixture_repo("listed", visibility);
        if listed {
            list_as_written(&world, &repo, &bobbin(), &[method]);
        }
        lease(&world, &repo);
        world.advance(age);
        let headers = common::bearer_headers_at(
            &nsid(LIST_SPACES),
            &bobbin(),
            &knot_service_did(),
            world.state.now(),
        );
        for _ in 0..20 {
            let (status, _, _) = get_with_headers(
                &world,
                "/xrpc/org.tangled.space.listSpaces",
                headers.clone(),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
        }
        let (status, _, _) =
            get_with_headers(&world, "/xrpc/org.tangled.space.listSpaces", headers).await;
        assert_eq!(
            status,
            StatusCode::TOO_MANY_REQUESTS,
            "{visibility:?} {listed} {method} {age:?}"
        );
    }
}

#[tokio::test]
async fn signed_strangers_and_invalid_indexer_proofs_share_the_peer_budget() {
    let world = world_declaring(&[LIST_SPACES]);
    let repo = world.fixture_repo("hidden", Visibility::Private);
    world.list_default_indexers(&repo);
    lease(&world, &repo);
    let path = "/xrpc/org.tangled.space.listSpaces";
    let method = nsid(LIST_SPACES);
    let audience = knot_service_did();
    let mut forged = common::service_jwt_for(&method, &bobbin(), &audience);
    let start = forged.rfind('.').unwrap() + 1;
    let replacement = if &forged[start..start + 1] == "A" {
        "B"
    } else {
        "A"
    };
    forged.replace_range(start..start + 1, replacement);
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::AUTHORIZATION,
        format!("Bearer {forged}").parse().unwrap(),
    );

    for actor in [ink(), common::squid()].iter().cycle().take(10) {
        assert_eq!(
            get_from_peer(&world, path, headers.clone(), 1).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            get_from_peer(&world, path, bearer_headers(&method, actor, &audience), 1).await,
            StatusCode::OK
        );
    }
    assert_eq!(
        get_from_peer(&world, path, bearer_headers(&method, &ink(), &audience), 1).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}
