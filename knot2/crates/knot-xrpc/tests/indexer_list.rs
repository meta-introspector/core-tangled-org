mod common;

use http::StatusCode;
use knot_types::{AccountDid, Did, Indexers, RepoDid, ServiceDid, UnixSeconds};
use serde_json::{Value, json};

use common::{
    World, bearer_headers, declared, get_with_headers, knot_service_did, nsid, owner, post_as,
    post_authed, stranger,
};

const ALLOW: &str = "org.tangled.space.indexer.allow";
const BLOCKS: &str = "org.tangled.space.indexer.blocks";
const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const GET_REPO: &str = "com.atproto.sync.getRepo";
const GET_RECORD: &str = "com.atproto.repo.getRecord";
const PUT_RECORD: &str = "com.atproto.repo.putRecord";
const CREATE_RECORD: &str = "com.atproto.repo.createRecord";
const DELETE_RECORD: &str = "com.atproto.repo.deleteRecord";
const NOTIFY_WRITE: &str = "org.tangled.space.notifyWrite";
const LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
const GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";
const DAY: u64 = 86_400;

fn helper() -> AccountDid {
    AccountDid::new("did:plc:helper").unwrap()
}

fn deliberi() -> &'static str {
    "did:web:deliberi.example"
}

fn ghost() -> &'static str {
    "did:web:ghost.example"
}

fn world() -> World {
    let defaults = declared(common::bobbin().as_str(), &[DESCRIBE]);
    let world = World::declaring_administered(Indexers::new(vec![defaults]).unwrap());
    world.publish_service(
        &Did::new_owned(common::bobbin().as_str()).unwrap(),
        "#tangled_indexer",
        "https://bobbin.example",
    );
    world.publish_service(
        &Did::new_owned(deliberi()).unwrap(),
        "#tangled_indexer",
        "https://deliberi.example",
    );
    world.publish_service(
        &Did::new_owned("did:web:plain.example").unwrap(),
        "#tangled_knot",
        "https://plain.example",
    );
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

async fn record(
    world: &World,
    repo: &RepoDid,
    collection: &str,
    rkey: &str,
) -> (StatusCode, Value) {
    let path = format!("/xrpc/{GET_RECORD}?repo={repo}&collection={collection}&rkey={rkey}");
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

fn entry(lxm: &[&str], ttl: Option<u64>) -> Value {
    let mut entry = json!({ "$type": ALLOW, "lxm": lxm, "createdAt": "2026-10-01T00:00:00Z" });
    if let Some(ttl) = ttl {
        entry["ttl"] = json!(ttl);
    }
    entry
}

async fn add_entry(
    world: &World,
    actor: &AccountDid,
    repo: &RepoDid,
    did: &str,
    record: Value,
) -> (StatusCode, Value) {
    let input = json!({ "repo": repo, "collection": ALLOW, "rkey": did, "record": record });
    write_as(world, CREATE_RECORD, actor, repo, input).await
}

async fn update_entry(
    world: &World,
    actor: &AccountDid,
    repo: &RepoDid,
    did: &str,
    record: Value,
) -> (StatusCode, Value) {
    let (_, current) = self::record(world, repo, ALLOW, did).await;
    let input = json!({
        "repo": repo,
        "collection": ALLOW,
        "rkey": did,
        "swapRecord": current["cid"],
        "record": record,
    });
    write_as(world, PUT_RECORD, actor, repo, input).await
}

async fn put_blocks(
    world: &World,
    actor: &AccountDid,
    repo: &RepoDid,
    indexers: Value,
) -> (StatusCode, Value) {
    let (_, current) = record(world, repo, BLOCKS, "self").await;
    let input = json!({
        "repo": repo,
        "collection": BLOCKS,
        "rkey": "self",
        "swapRecord": current["cid"],
        "record": { "$type": BLOCKS, "indexers": indexers, "createdAt": "2026-10-01T00:00:00Z" },
    });
    write_as(world, PUT_RECORD, actor, repo, input).await
}

async fn refresh(world: &World, repo: &RepoDid) -> Value {
    let (status, answer) = write_as(
        world,
        "org.tangled.space.refreshLease",
        &owner(),
        repo,
        json!({ "repo": repo }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    answer
}

fn counting(world: &World, repo: &RepoDid) -> Vec<String> {
    match world.state.index.indexers_of(repo) {
        knot_index::Resolved::Ready(indexers) => indexers
            .iter()
            .map(|indexer| indexer.did().to_string())
            .collect(),
        knot_index::Resolved::Warming => panic!("the indexers of {repo} aren't loaded"),
    }
}

fn leased(world: &World, repo: &RepoDid, did: &str) -> Option<UnixSeconds> {
    let indexer = ServiceDid::new(did).unwrap();
    world
        .state
        .index
        .lease_expiry(repo, &indexer, world.state.now())
}

async fn describe_as_bobbin(world: &World, repo: &RepoDid) -> common::Answer {
    let headers = bearer_headers(&nsid(DESCRIBE), &common::bobbin(), &knot_service_did());
    let path = format!("/xrpc/{DESCRIBE}?repo={repo}");
    common::get_answer(world, &path, headers, repo, common::NO_DATE_OR_LENGTH).await
}

#[tokio::test]
async fn a_private_repo_starts_with_the_knots_default_entries_and_empty_blocks() {
    let defaults = vec![
        declared(common::bobbin().as_str(), &[DESCRIBE]),
        declared(deliberi(), &[DESCRIBE]).with_ttl(Some(std::time::Duration::from_secs(5 * DAY))),
    ];
    let world = World::declaring_administered(Indexers::new(defaults).unwrap());
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let hidden = create_repo(&world, "vault", true).await;
    let open = create_repo(&world, "daisy", false).await;

    let (status, entry) = record(&world, &hidden, ALLOW, common::bobbin().as_str()).await;
    assert_eq!(status, StatusCode::OK, "{entry}");
    assert_eq!(entry["value"]["lxm"], json!([DESCRIBE]));
    assert_eq!(entry["value"]["x-tngl-editor"], owner().as_str());
    assert!(entry["value"].get("ttl").is_none());
    let (status, timed) = record(&world, &hidden, ALLOW, deliberi()).await;
    assert_eq!(status, StatusCode::OK, "{timed}");
    assert_eq!(timed["value"]["ttl"], json!(5 * DAY));
    let (status, blocks) = record(&world, &hidden, BLOCKS, "self").await;
    assert_eq!(status, StatusCode::OK, "{blocks}");
    assert_eq!(blocks["value"]["indexers"], json!([]));
    assert_eq!(
        counting(&world, &hidden),
        vec![common::bobbin().to_string(), deliberi().to_string()]
    );

    let (status, _) = record(&world, &open, ALLOW, common::bobbin().as_str()).await;
    assert_ne!(status, StatusCode::OK, "a public repo has no entries");
    let (status, _) = record(&world, &open, BLOCKS, "self").await;
    assert_ne!(status, StatusCode::OK, "a public repo has no blocks");
    assert!(counting(&world, &open).is_empty());
}

#[tokio::test]
async fn a_collaborator_adds_an_entry_and_a_stranger_gets_a_missing_repo() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    world.add_collaborator(&hidden, &helper(), &owner(), UnixSeconds::new(1_000));

    let (status, answer) = add_entry(
        &world,
        &stranger(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], None),
    )
    .await;
    let (missing, _) = write_as(
        &world,
        CREATE_RECORD,
        &stranger(),
        &RepoDid::new("did:plc:absentfixture").unwrap(),
        json!({ "repo": "did:plc:absentfixture", "collection": ALLOW, "rkey": deliberi(), "record": entry(&[DESCRIBE], None) }),
    )
    .await;
    assert_eq!(status, missing, "{answer}");
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        counting(&world, &hidden),
        vec![common::bobbin().to_string()]
    );

    let (status, answer) = add_entry(
        &world,
        &helper(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(counting(&world, &hidden).len(), 2);
    let (_, stored) = record(&world, &hidden, ALLOW, deliberi()).await;
    assert_eq!(stored["value"]["x-tngl-editor"], helper().as_str());
}

#[tokio::test]
async fn an_owner_can_block_a_configured_indexer_but_not_narrow_it_below_the_config() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    let (status, answer) = update_entry(
        &world,
        &owner(),
        &hidden,
        common::bobbin().as_str(),
        entry(&[GET_REPO], None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    refresh(&world, &hidden).await;

    let (status, _, body) = describe_as_bobbin(&world, &hidden).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the config's describeRepo outlives an entry that left it out: {body}"
    );

    let (status, answer) = put_blocks(&world, &owner(), &hidden, json!([common::bobbin()])).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let blocked = common::asked_as_missing(
        &hidden,
        async |repo| describe_as_bobbin(&world, repo).await,
        "a blocked configured indexer",
    )
    .await;
    assert_ne!(blocked.0, StatusCode::OK);
}

#[tokio::test]
async fn a_second_entry_for_one_indexer_conflicts() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;

    let (status, answer) = add_entry(
        &world,
        &owner(),
        &hidden,
        common::bobbin().as_str(),
        entry(&[DESCRIBE], None),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    let (status, answer) = add_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (status, answer) = add_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], None),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
}

#[tokio::test]
async fn only_the_owner_updates_an_entry() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    world.add_collaborator(&hidden, &helper(), &owner(), UnixSeconds::new(1_000));
    let did = common::bobbin();
    let wanted = entry(&[DESCRIBE, "org.tangled.git.listRefs"], Some(2 * DAY));

    let (status, answer) =
        update_entry(&world, &helper(), &hidden, did.as_str(), wanted.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");

    let (status, answer) = update_entry(&world, &owner(), &hidden, did.as_str(), wanted).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (_, stored) = record(&world, &hidden, ALLOW, did.as_str()).await;
    assert_eq!(stored["value"]["ttl"], 2 * DAY);
    assert_eq!(stored["value"]["lxm"][1], "org.tangled.git.listRefs");
}

#[tokio::test]
async fn an_entry_is_never_deleted() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    let did = common::bobbin();
    let (_, current) = record(&world, &hidden, ALLOW, did.as_str()).await;

    for actor in [owner(), helper()] {
        let (status, answer) = write_as(
            &world,
            DELETE_RECORD,
            &actor,
            &hidden,
            json!({ "repo": hidden, "collection": ALLOW, "rkey": did, "swapRecord": current["cid"] }),
        )
        .await;
        assert_ne!(status, StatusCode::OK, "{answer}");
    }
    let (status, answer) = write_as(
        &world,
        DELETE_RECORD,
        &owner(),
        &hidden,
        json!({ "repo": hidden, "collection": ALLOW, "rkey": did, "swapRecord": current["cid"] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert!(answer.to_string().contains("block"), "{answer}");
    assert_eq!(counting(&world, &hidden), vec![did.to_string()]);
}

#[tokio::test]
async fn an_entry_takes_read_methods_and_a_ttl_inside_the_bounds() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    let refused = [
        entry(&[CREATE_RECORD], None),
        entry(&["org.tangled.git.receivePack"], None),
        entry(&["org.tangled.knot.describeKnot"], None),
        entry(&[NOTIFY_WRITE], None),
        entry(&[], None),
        entry(&[DESCRIBE], Some(0)),
        entry(&[DESCRIBE], Some(DAY - 1)),
        entry(&[DESCRIBE], Some(31 * DAY)),
    ];
    for record in refused {
        let (status, answer) =
            add_entry(&world, &owner(), &hidden, deliberi(), record.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{record}: {answer}");
    }
    assert_eq!(
        counting(&world, &hidden),
        vec![common::bobbin().to_string()]
    );

    let (status, answer) = add_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], Some(DAY)),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the lower bound is allowed: {answer}"
    );
    let (status, answer) = update_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], Some(30 * DAY)),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the upper bound is allowed: {answer}"
    );
    let (status, answer) = update_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], Some(30 * DAY + 1)),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "an update obeys the bounds too: {answer}"
    );
}

#[tokio::test]
async fn a_did_without_an_indexer_service_is_refused() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;

    for did in ["did:web:plain.example", ghost()] {
        let (status, answer) =
            add_entry(&world, &owner(), &hidden, did, entry(&[DESCRIBE], None)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{did}: {answer}");
        assert!(answer.to_string().contains(did), "{answer}");
    }
}

#[tokio::test]
async fn only_the_owner_edits_the_blocks_and_a_client_cant_create_or_delete_them() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    world.add_collaborator(&hidden, &helper(), &owner(), UnixSeconds::new(1_000));

    let (status, answer) = put_blocks(&world, &helper(), &hidden, json!([deliberi()])).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    let (status, answer) =
        put_blocks(&world, &owner(), &hidden, json!([deliberi(), deliberi()])).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "each did once: {answer}");
    let (status, answer) = put_blocks(&world, &owner(), &hidden, json!([deliberi()])).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (_, stored) = record(&world, &hidden, BLOCKS, "self").await;
    assert_eq!(stored["value"]["indexers"], json!([deliberi()]));

    let (status, answer) = write_as(
        &world,
        CREATE_RECORD,
        &owner(),
        &hidden,
        json!({
            "repo": hidden,
            "collection": BLOCKS,
            "rkey": "self",
            "record": { "$type": BLOCKS, "indexers": [], "createdAt": "2026-10-01T00:00:00Z" },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    let (status, answer) = write_as(
        &world,
        DELETE_RECORD,
        &owner(),
        &hidden,
        json!({ "repo": hidden, "collection": BLOCKS, "rkey": "self", "swapRecord": stored["cid"] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
}

#[tokio::test]
async fn a_blocked_indexer_cant_be_added() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    let (status, answer) = put_blocks(&world, &owner(), &hidden, json!([deliberi()])).await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    let (status, answer) = add_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], None),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(
        counting(&world, &hidden),
        vec![common::bobbin().to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn blocking_an_indexer_ends_its_lease_and_tells_it_at_once_and_unblocking_restores_the_entry()
{
    let world = world();
    let bobbin = Did::new_owned(common::bobbin().as_str()).unwrap();
    world.register_notify(&bobbin, "bobbin.example").await;
    let hidden = create_repo(&world, "vault", true).await;
    let (status, answer) = add_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    refresh(&world, &hidden).await;
    let mut memory = knot_xrpc::notify::SweepMemory::default();
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    let bobbin = common::bobbin().to_string();

    let (status, answer) = put_blocks(&world, &owner(), &hidden, json!([bobbin])).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(leased(&world, &hidden, &bobbin), None);
    assert!(leased(&world, &hidden, deliberi()).is_some());
    assert_eq!(counting(&world, &hidden), vec![deliberi().to_owned()]);
    let sent = lapses(&world).await;
    assert_eq!(sent.len(), 1, "only bobbin was blocked");
    assert_eq!(
        sent[0].url.as_str(),
        format!("https://bobbin.example/xrpc/{LAPSED}")
    );
    assert_eq!(sent[0].body, json!({ "spaces": [hidden] }));

    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    assert_eq!(lapses(&world).await.len(), 1);
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    assert!(lapses_now(&world).is_empty(), "then it stops");

    let (status, answer) = put_blocks(&world, &owner(), &hidden, json!([])).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        counting(&world, &hidden).len(),
        2,
        "unblocking lets the entry count"
    );
    assert_eq!(
        leased(&world, &hidden, &bobbin),
        None,
        "the lease stays dropped"
    );
    let answer = refresh(&world, &hidden).await;
    assert_eq!(answer["leases"].as_array().unwrap().len(), 2);
    assert!(leased(&world, &hidden, &bobbin).is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_indexer_that_missed_its_lapse_hears_it_from_the_sweep() {
    let world = world();
    let bobbin = Did::new_owned(common::bobbin().as_str()).unwrap();
    world.register_notify(&bobbin, "bobbin.example").await;
    let hidden = create_repo(&world, "vault", true).await;
    refresh(&world, &hidden).await;
    let mut memory = knot_xrpc::notify::SweepMemory::default();
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    let bobbin = common::bobbin().to_string();

    world.set_host_down("bobbin.example", true);
    let (status, answer) = put_blocks(&world, &owner(), &hidden, json!([bobbin])).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(lapses_now(&world).is_empty(), "bobbin was down");
    world.set_host_down("bobbin.example", false);

    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    let sent = lapses(&world).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].url.as_str(),
        format!("https://bobbin.example/xrpc/{LAPSED}")
    );
    assert_eq!(sent[0].body, json!({ "spaces": [hidden] }));

    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    assert!(
        lapses_now(&world).is_empty(),
        "once bobbin has it the sweep stops"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_entry_stops_counting_when_its_editor_loses_access_and_the_owner_revives_it() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    world.add_collaborator(&hidden, &helper(), &owner(), UnixSeconds::new(1_000));
    let (status, answer) = add_entry(
        &world,
        &helper(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let indexer = Did::new_owned(deliberi()).unwrap();
    world.register_notify(&indexer, "deliberi.example").await;
    refresh(&world, &hidden).await;
    let mut memory = knot_xrpc::notify::SweepMemory::default();
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    assert!(leased(&world, &hidden, deliberi()).is_some());
    world.sent();

    world.remove_collaborator(&hidden, &helper(), UnixSeconds::new(2_000));
    assert_eq!(
        counting(&world, &hidden),
        vec![common::bobbin().to_string()]
    );
    assert_eq!(leased(&world, &hidden, deliberi()), None);
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    let sent = lapses(&world).await;
    assert_eq!(
        sent.len(),
        1,
        "the sweep tells deliberi it stopped counting"
    );
    assert_eq!(
        sent[0].url.as_str(),
        format!("https://deliberi.example/xrpc/{LAPSED}")
    );
    assert_eq!(sent[0].body, json!({ "spaces": [hidden] }));
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    assert!(lapses_now(&world).is_empty(), "and only once");

    let (status, answer) = write_as(
        &world,
        "org.tangled.space.refreshLease",
        &owner(),
        &hidden,
        json!({ "repo": hidden, "indexer": deliberi() }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "no counting entry to refresh: {answer}"
    );

    let (status, answer) = update_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        counting(&world, &hidden).len(),
        2,
        "the owner is the editor now"
    );
    world.register_notify(&indexer, "deliberi.example").await;
    refresh(&world, &hidden).await;
    assert!(leased(&world, &hidden, deliberi()).is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn adding_a_collaborator_back_does_not_revive_the_indexer_entries_they_wrote_before_removal()
{
    check_erased_indexers(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ban_cascade_erases_indexer_entries_written_by_the_banned_account() {
    check_erased_indexers(true).await;
}

async fn check_erased_indexers(ban: bool) {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    world.add_collaborator(&hidden, &helper(), &owner(), UnixSeconds::new(1_000));
    let (status, answer) = add_entry(
        &world,
        &helper(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let indexer = Did::new_owned(deliberi()).unwrap();
    world.register_notify(&indexer, "deliberi.example").await;
    refresh(&world, &hidden).await;
    let mut memory = knot_xrpc::notify::SweepMemory::default();
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    assert!(leased(&world, &hidden, deliberi()).is_some());
    world.sent();
    world.set_host_down("deliberi.example", true);

    let subject = helper();
    if ban {
        let repo = &world.state.knot_repo;
        let collection = knot_record::grant::GrantCollection::Block.records();
        let body = common::grant_body(repo, &collection, &subject, "1970-01-01T00:16:40Z");
        let (status, answer) = post_authed(&world, &nsid(CREATE_RECORD), &owner(), body).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let body = common::grant_delete_body(repo, &collection, &subject);
        let (status, answer) = post_authed(&world, &nsid(DELETE_RECORD), &owner(), body).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
    } else {
        let collection = knot_record::grant::GrantCollection::Collaborator.records();
        let body = common::grant_delete_body(&hidden, &collection, &subject);
        let (status, answer) = write_as(&world, DELETE_RECORD, &owner(), &hidden, body).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
    }
    assert_eq!(
        counting(&world, &hidden),
        vec![common::bobbin().to_string()],
        "an entry its editor can no longer reach doesn't count"
    );

    let (status, body) = record(&world, &hidden, ALLOW, deliberi()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "RecordNotFound");
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    assert!(lapses_now(&world).is_empty());
    world.set_host_down("deliberi.example", false);
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    let sent = lapses_now(&world);
    assert_eq!(
        sent.len(),
        1,
        "the retired entry still owes the recipient a lapse"
    );
    assert_eq!(sent[0].body, json!({ "spaces": [hidden] }));
    world.add_collaborator(&hidden, &helper(), &owner(), UnixSeconds::new(3_000));
    assert_eq!(
        counting(&world, &hidden),
        vec![common::bobbin().to_string()],
        "the owner never agreed to that indexer again, only to the collaborator"
    );
    refresh(&world, &hidden).await;
    assert_eq!(leased(&world, &hidden, deliberi()), None);

    let (status, body) = add_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, current) = record(&world, &hidden, ALLOW, deliberi()).await;
    assert_eq!(status, StatusCode::OK, "{current}");
    assert_eq!(current["value"]["x-tngl-editor"], owner().as_str());
    assert_eq!(leased(&world, &hidden, deliberi()), None);

    let grant = knot_acl::ReadGrant::internal(hidden.clone());
    let handle = world.state.repo_indexes.of(&grant).unwrap();
    let address = knot_types::RecordAddress::new(
        knot_types::RecordCollection::new(ALLOW).unwrap(),
        knot_types::RecordRkey::new(deliberi()).unwrap(),
    );
    let erased = handle
        .lock()
        .unwrap()
        .store
        .record_bytes_at_tip(&knot_index::chain_address(&address))
        .unwrap()
        .expect("the old indexer entry stays erased in history");
    let owner = owner();
    let actor = if ban {
        AccountDid::new(world.state.knot_did.as_str()).unwrap()
    } else {
        owner
    };
    assert_eq!(
        erased,
        knot_types::RecordBody::tombstone(Some(&actor)).into_bytes()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ttl_change_applies_right_away_in_both_directions() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    let (status, answer) = add_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], Some(2 * DAY)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    refresh(&world, &hidden).await;
    let started = world.state.now().get() as u64;
    let expires = |did: &str| leased(&world, &hidden, did).map(|at| at.get() as u64);
    assert_eq!(expires(deliberi()), Some(started + 2 * DAY));
    assert_eq!(
        expires(common::bobbin().as_str()),
        Some(started + 3 * DAY),
        "an entry without a ttl takes the knot's default"
    );

    let (status, answer) = update_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], Some(5 * DAY)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(expires(deliberi()), Some(started + 5 * DAY));
    let (status, answer) = update_entry(
        &world,
        &owner(),
        &hidden,
        deliberi(),
        entry(&[DESCRIBE], Some(DAY)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(expires(deliberi()), Some(started + DAY));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refresh_after_a_block_whose_grant_failed_is_granted_by_the_sweep() {
    let world = world();
    let bobbin = Did::new_owned(common::bobbin().as_str()).unwrap();
    world.register_notify(&bobbin, "bobbin.example").await;
    let hidden = create_repo(&world, "vault", true).await;
    refresh(&world, &hidden).await;
    let mut memory = knot_xrpc::notify::SweepMemory::default();
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    let bobbin = common::bobbin().to_string();
    let (status, answer) = put_blocks(&world, &owner(), &hidden, json!([bobbin])).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(lapses(&world).await.len(), 1, "bobbin hears the block");

    world.set_host_down("bobbin.example", true);
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    let (status, answer) = put_blocks(&world, &owner(), &hidden, json!([])).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let before = world.state.notify.settled();
    refresh(&world, &hidden).await;
    while world.state.notify.settled() == before {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    world.set_host_down("bobbin.example", false);
    world.sent();

    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    let granted: Vec<Value> = world
        .sent()
        .into_iter()
        .filter(|sent| sent.url.path() == format!("/xrpc/{GRANTED}"))
        .map(|sent| sent.body)
        .collect();
    assert_eq!(
        granted,
        vec![json!({ "spaces": [hidden] })],
        "bobbin's last notice was the block's lapse, so the sweep sends the grant the refresh couldn't"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_grant_after_a_block_in_the_same_sweep_interval_is_granted() {
    let world = world();
    let bobbin = Did::new_owned(common::bobbin().as_str()).unwrap();
    world.register_notify(&bobbin, "bobbin.example").await;
    let hidden = create_repo(&world, "vault", true).await;
    refresh(&world, &hidden).await;
    let bobbin = common::bobbin().to_string();
    let (status, answer) = put_blocks(&world, &owner(), &hidden, json!([bobbin])).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(lapses(&world).await.len(), 1, "bobbin hears the block");
    let (status, answer) = put_blocks(&world, &owner(), &hidden, json!([])).await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    world.set_host_down("bobbin.example", true);
    let before = world.state.notify.settled();
    refresh(&world, &hidden).await;
    while world.state.notify.settled() == before {
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
    world.set_host_down("bobbin.example", false);
    world.sent();

    knot_xrpc::notify::sweep(&world.state, &mut knot_xrpc::notify::SweepMemory::default()).await;
    let granted: Vec<Value> = world
        .sent()
        .into_iter()
        .filter(|sent| sent.url.path() == format!("/xrpc/{GRANTED}"))
        .map(|sent| sent.body)
        .collect();
    assert_eq!(
        granted,
        vec![json!({ "spaces": [hidden] })],
        "bobbin heard the first grant and then the block, so the refused grant is owed"
    );
}

fn lapses_now(world: &World) -> Vec<common::Sent> {
    world
        .sent()
        .into_iter()
        .filter(|sent| sent.url.path() == format!("/xrpc/{LAPSED}"))
        .collect()
}

// every leased indexer hears writes too, so keep only lapses, and wait a little past the first
// in case another follows
async fn lapses(world: &World) -> Vec<common::Sent> {
    let mut sent = Vec::new();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while sent.is_empty() {
            sent.extend(lapses_now(world));
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("an indexer hears a lapse");
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    sent.extend(lapses_now(world));
    sent
}
