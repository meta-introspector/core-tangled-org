mod common;

use http::StatusCode;
use knot_types::{AccountDid, Indexers, RepoDid, ServiceDid, UnixSeconds};
use serde_json::{Value, json};

use common::{
    World, bearer_headers, declared, get_with_headers, knot_service_did, nsid, owner, post_as,
    post_authed,
};

const INDEXERS: &str = "org.tangled.space.syncers";
const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const GET_RECORD: &str = "com.atproto.repo.getRecord";
const PUT_RECORD: &str = "com.atproto.repo.putRecord";
const CREATE_RECORD: &str = "com.atproto.repo.createRecord";
const DELETE_RECORD: &str = "com.atproto.repo.deleteRecord";
const NOTIFY_WRITE: &str = "org.tangled.space.notifyWrite";

fn helper() -> AccountDid {
    AccountDid::new("did:plc:helper").unwrap()
}

fn deliberi() -> &'static str {
    "did:web:deliberi.example"
}

fn world() -> World {
    let defaults = declared(common::bobbin().as_str(), &[DESCRIBE]);
    let world = World::declaring(Indexers::new(vec![defaults]).unwrap());
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    world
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

async fn indexers_record(world: &World, repo: &RepoDid) -> (StatusCode, Value) {
    let path = format!("/xrpc/{GET_RECORD}?repo={repo}&collection={INDEXERS}&rkey=self");
    let headers = bearer_headers(&nsid(GET_RECORD), &owner(), &knot_service_did());
    let (status, _, body) = get_with_headers(world, &path, headers).await;
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

async fn write_as(
    world: &World,
    method: &str,
    actor: &AccountDid,
    repo: &RepoDid,
    input: Value,
) -> (StatusCode, Value) {
    let audience = ServiceDid::new(repo.as_str()).unwrap();
    post_as(world, &nsid(method), actor, &audience, input).await
}

async fn put_indexers(
    world: &World,
    actor: &AccountDid,
    repo: &RepoDid,
    indexers: Value,
) -> (StatusCode, Value) {
    let (_, current) = indexers_record(world, repo).await;
    write_as(
        world,
        PUT_RECORD,
        actor,
        repo,
        json!({
            "repo": repo,
            "collection": INDEXERS,
            "rkey": "self",
            "swapRecord": current["cid"],
            "record": { "$type": INDEXERS, "syncers": indexers, "createdAt": "2026-10-01T00:00:00Z" },
        }),
    )
    .await
}

fn listed(world: &World, repo: &RepoDid) -> Vec<String> {
    match world.state.index.indexers_of(repo) {
        knot_index::Resolved::Ready(indexers) => indexers
            .iter()
            .map(|indexer| indexer.did().to_string())
            .collect(),
        knot_index::Resolved::Warming => panic!("the indexer list of {repo} isn't loaded"),
    }
}

#[tokio::test]
async fn a_private_repo_starts_with_the_knots_default_indexers() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    let open = create_repo(&world, "daisy", false).await;

    let (status, record) = indexers_record(&world, &hidden).await;
    assert_eq!(status, StatusCode::OK, "{record}");
    assert_eq!(
        record["value"]["syncers"],
        json!([{ "did": common::bobbin(), "lxm": [DESCRIBE] }])
    );
    assert_eq!(listed(&world, &hidden), vec![common::bobbin().to_string()]);

    let (status, _) = indexers_record(&world, &open).await;
    assert_ne!(status, StatusCode::OK, "a public repo has no indexer list");
    assert!(listed(&world, &open).is_empty());
}

#[tokio::test]
async fn only_the_owner_edits_the_indexer_list() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    world.add_collaborator(&hidden, &helper(), &owner(), UnixSeconds::new(1_000));
    let wanted = json!([{ "did": deliberi(), "lxm": [DESCRIBE] }]);

    let (status, answer) = put_indexers(&world, &helper(), &hidden, wanted.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(listed(&world, &hidden), vec![common::bobbin().to_string()]);

    let (status, answer) = put_indexers(&world, &owner(), &hidden, wanted).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(listed(&world, &hidden), vec![deliberi().to_owned()]);
    let (_, record) = indexers_record(&world, &hidden).await;
    assert_eq!(record["value"]["syncers"][0]["did"], deliberi());
}

#[tokio::test]
async fn the_indexer_list_takes_read_methods_and_each_did_once() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    let refused = [
        json!([{ "did": deliberi(), "lxm": [CREATE_RECORD] }]),
        json!([{ "did": deliberi(), "lxm": ["org.tangled.git.receivePack"] }]),
        json!([{ "did": deliberi(), "lxm": ["org.tangled.knot.describeKnot"] }]),
        json!([{ "did": deliberi(), "lxm": [] }]),
        json!([{ "did": deliberi(), "lxm": [NOTIFY_WRITE] }]),
        json!([
            { "did": deliberi(), "lxm": [DESCRIBE] },
            { "did": deliberi(), "lxm": [GET_RECORD] }
        ]),
    ];
    for indexers in refused {
        let (status, answer) = put_indexers(&world, &owner(), &hidden, indexers.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{indexers}: {answer}");
    }
    assert_eq!(listed(&world, &hidden), vec![common::bobbin().to_string()]);

    let (status, answer) = put_indexers(&world, &owner(), &hidden, json!([])).await;
    assert_eq!(status, StatusCode::OK, "an empty list is fine: {answer}");
    assert!(listed(&world, &hidden).is_empty());
}

#[tokio::test]
async fn a_client_can_neither_create_nor_delete_the_indexer_list() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    let (status, answer) = write_as(
        &world,
        CREATE_RECORD,
        &owner(),
        &hidden,
        json!({
            "repo": hidden,
            "collection": INDEXERS,
            "rkey": "self",
            "record": { "$type": INDEXERS, "syncers": [], "createdAt": "2026-10-01T00:00:00Z" },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");

    let (_, current) = indexers_record(&world, &hidden).await;
    let (status, answer) = write_as(
        &world,
        DELETE_RECORD,
        &owner(),
        &hidden,
        json!({ "repo": hidden, "collection": INDEXERS, "rkey": "self", "swapRecord": current["cid"] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert_eq!(listed(&world, &hidden), vec![common::bobbin().to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_an_indexer_ends_its_lease_and_tells_it_at_once() {
    const LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
    let bobbin = knot_types::Did::new_owned(common::bobbin().as_str()).unwrap();
    let deliberi_did = knot_types::Did::new_owned(deliberi()).unwrap();
    let defaults = vec![
        declared(bobbin.as_str(), &[DESCRIBE]),
        declared(deliberi(), &[DESCRIBE]),
    ];
    let world = World::declaring_administered(Indexers::new(defaults).unwrap());
    world.publish_service(&bobbin, "#tangled_indexer", "https://bobbin.example");
    world.publish_service(
        &deliberi_did,
        "#tangled_indexer",
        "https://deliberi.example",
    );
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let hidden = create_repo(&world, "vault", true).await;
    let (status, answer) = write_as(
        &world,
        "org.tangled.space.refreshLease",
        &owner(),
        &hidden,
        json!({ "repo": hidden }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let mut memory = knot_xrpc::notify::SweepMemory::default();
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;

    let wanted = json!([{ "did": deliberi(), "lxm": [DESCRIBE] }]);
    let (status, answer) = put_indexers(&world, &owner(), &hidden, wanted).await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    let index = &world.state.index;
    let now = world.state.now();
    let (bobbin, deliberi) = (
        ServiceDid::from(common::bobbin()),
        ServiceDid::new(deliberi()).unwrap(),
    );
    assert_eq!(index.lease_expiry(&hidden, &bobbin, now), None);
    assert!(index.lease_expiry(&hidden, &deliberi, now).is_some());
    let sent = lapses(&world).await;
    assert_eq!(sent.len(), 1, "only bobbin was dropped");
    assert_eq!(
        sent[0].url.as_str(),
        format!("https://bobbin.example/xrpc/{LAPSED}")
    );
    assert_eq!(sent[0].body, json!({ "spaces": [hidden] }));

    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    let (status, _) = put_indexers(&world, &owner(), &hidden, json!([])).await;
    assert_eq!(status, StatusCode::OK);
    let sent = lapses(&world).await;
    assert_eq!(
        sent.len(),
        1,
        "the sweep didn't tell bobbin twice, deliberi heard once"
    );
    assert_eq!(
        sent[0].url.as_str(),
        format!("https://deliberi.example/xrpc/{LAPSED}")
    );
}

// a list edit is a write every leased indexer hears, only lapses count here.
// waits a bit past the first lapse in case a second one follows
async fn lapses(world: &World) -> Vec<common::Sent> {
    let notices = |world: &World| {
        world
            .sent()
            .into_iter()
            .filter(|sent| sent.url.path() == "/xrpc/org.tangled.knot.notifyLeaseLapsed")
    };
    let mut sent = Vec::new();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while sent.is_empty() {
            sent.extend(notices(world));
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("an indexer hears a lapse");
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    sent.extend(notices(world));
    sent
}
