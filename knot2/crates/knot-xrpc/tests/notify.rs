mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jacquard_common::types::tid::Tid;
use k256::ecdsa::signature::Verifier;
use knot_git::{RefUpdate, Repo};
use knot_index::LeaseTtl;
use knot_types::{
    Did, Indexers, RecordRkey, RefName, RepoDid, ServiceDid, UnixSeconds, Visibility,
};
use proptest::prelude::*;

use common::{Sent, World, declared, nsid, owner};
use knot_xrpc::notify::SweepMemory;

const WRITE: &str = "org.tangled.space.notifyWrite";
const DELETED: &str = "org.tangled.space.notifySpaceDeleted";
const LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
const GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";
const REFRESH: &str = "org.tangled.space.refreshLease";
const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const GET_RECORD: &str = "com.atproto.repo.getRecord";
const GET_BLOCKS: &str = "com.atproto.sync.getBlocks";

fn bobbin() -> Did {
    Did::new_owned("did:web:bobbin.example").unwrap()
}

fn deliberi() -> Did {
    Did::new_owned("did:web:deliberi.example").unwrap()
}

fn unregistered_world_with(indexers: &[&Did]) -> World {
    unregistered_world_with_lxm(indexers, &[DESCRIBE])
}

fn unregistered_world_with_lxm(indexers: &[&Did], lxm: &[&str]) -> World {
    let declared = indexers
        .iter()
        .map(|did| declared(did.as_str(), lxm))
        .collect();
    let world = World::declaring_administered(Indexers::new(declared).unwrap());
    for did in indexers {
        let host = did.as_str().strip_prefix("did:web:").unwrap();
        world.publish_service(did, "#tangled_indexer", &format!("https://{host}"));
    }
    world
}

async fn world_with(indexers: &[&Did]) -> World {
    world_with_lxm(indexers, &[DESCRIBE]).await
}

async fn world_with_lxm(indexers: &[&Did], lxm: &[&str]) -> World {
    let world = unregistered_world_with_lxm(indexers, lxm);
    for did in indexers {
        let host = did.as_str().strip_prefix("did:web:").unwrap();
        world.register_notify(did, host).await;
    }
    world
}

fn write(world: &World, did: &RepoDid, rkeys: &[&str], at: i64) {
    let path = world.layout.repo_path(did).unwrap();
    let rkeys: Vec<RecordRkey> = rkeys
        .iter()
        .map(|rkey| RecordRkey::new(*rkey).unwrap())
        .collect();
    world.publish(did, &path, &rkeys, UnixSeconds::new(at));
}

async fn settled(world: &World, count: usize) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while world.state.notify.settled() < count {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the notifier settles");
}

static FENCES: AtomicUsize = AtomicUsize::new(0);

// notices go through one dispatcher and a queue per indexer so once the fence's notice reached
// everyone anything queued before it was either sent or never will be
async fn heard_until(world: &World, is_fence: impl Fn(&Sent) -> bool) -> Vec<Sent> {
    let listeners = world.state.indexers.iter().count();
    let mut heard = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            heard.extend(world.sent());
            if heard.iter().filter(|sent| is_fence(sent)).count() == listeners {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the fence reaches every indexer");
    heard.retain(|sent| !is_fence(sent));
    heard
}

fn private_repo(world: &World, name: &str) -> RepoDid {
    let repo = world.fixture_repo(name, Visibility::Private);
    world.list_default_indexers(&repo);
    repo
}

fn fence_repo(world: &World) -> RepoDid {
    let name = format!("fence{}", FENCES.fetch_add(1, Ordering::SeqCst));
    private_repo(world, &name)
}

async fn heard_through_fence(world: &World) -> Vec<Sent> {
    let repo = fence_repo(world);
    cover(world, &repo);
    write(world, &repo, &["fence"], 1_000);
    let mut heard = heard_until(world, |sent| sent.body["space"] == repo.as_str()).await;
    // fence leases lapse too and aren't what this test checks
    heard.retain_mut(|sent| {
        match sent
            .body
            .get_mut("spaces")
            .and_then(|spaces| spaces.as_array_mut())
        {
            Some(spaces) => {
                spaces.retain(|space| !space.as_str().unwrap().starts_with("did:plc:fence"));
                !spaces.is_empty()
            }
            None => true,
        }
    });
    heard
}

fn is_grant(sent: &Sent) -> bool {
    sent.url.path() == format!("/xrpc/{GRANTED}")
}

// the tests using this assert exact lapse lists, and grants get their own tests below
async fn fence(world: &World) -> Vec<Sent> {
    let mut heard = heard_through_fence(world).await;
    heard.retain(|sent| !is_grant(sent));
    heard
}

async fn granted(world: &World) -> Vec<Sent> {
    let mut heard = heard_through_fence(world).await;
    heard.retain(is_grant);
    heard
}

async fn deletion_fence(world: &World) -> Vec<Sent> {
    let repo = fence_repo(world);
    cover(world, &repo);
    delete(world, &repo).await;
    heard_until(world, |sent| {
        sent.body == serde_json::json!({ "space": repo })
    })
    .await
}

fn bodies(heard: &[Sent]) -> Vec<serde_json::Value> {
    heard.iter().map(|sent| sent.body.clone()).collect()
}

fn lapse(repos: &[&RepoDid]) -> serde_json::Value {
    serde_json::json!({ "spaces": repos })
}

const TTL: Duration = LeaseTtl::DEFAULT.get();

fn endpoint(method: &str, host: &str) -> String {
    format!("https://{host}/xrpc/{method}")
}

fn cover(world: &World, repo: &RepoDid) {
    for indexer in world.state.indexers.iter() {
        world
            .state
            .index
            .refresh_lease(repo, indexer.did(), world.state.now());
    }
}

fn revoke(world: &World, repo: &RepoDid) {
    assert!(
        world
            .state
            .index
            .drop_lease(repo, &ServiceDid::new(bobbin().as_str()).unwrap())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_write_goes_to_a_covered_indexer() {
    let bobbin = bobbin();
    let world = world_with_lxm(&[&bobbin], &[GET_RECORD, GET_BLOCKS]).await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);

    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, 1).await;

    let sent = world.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url.as_str(), endpoint(WRITE, "bobbin.example"));
    let first = &sent[0].body;
    assert_eq!(first["space"], hidden.as_str());
    let rev: Tid = first["rev"].as_str().unwrap().parse().unwrap();
    assert!(
        first.get("prevRev").is_none(),
        "the first commit has no previous rev"
    );
    let ops = first["ops"].as_array().unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0]["action"], "create");
    assert_eq!(ops[0]["collection"], "org.tangled.test.record");
    assert_eq!(ops[0]["rkey"], "reef");
    assert!(ops[0]["cid"].as_str().unwrap().starts_with("bafy"));
    assert_eq!(ops[0]["value"]["$type"], "org.tangled.test.record");
    assert!(ops[0].get("prev").is_none());
    assert!(!first["blocks"]["$bytes"].as_str().unwrap().is_empty());

    write(&world, &hidden, &["reef"], 2_000);
    settled(&world, 2).await;
    let sent = world.sent();
    let second = &sent[0].body;
    assert_eq!(second["prevRev"], rev.as_str());
    let op = &second["ops"][0];
    assert_eq!(op["action"], "update");
    assert_eq!(op["prev"], ops[0]["cid"]);
    assert_ne!(op["cid"], ops[0]["cid"]);

    write(&world, &hidden, &[], 3_000);
    settled(&world, 3).await;
    let op = &world.sent()[0].body["ops"][0];
    assert_eq!(op["action"], "delete");
    assert_eq!(op["rkey"], "reef");
    assert!(op.get("cid").is_none() && op.get("value").is_none());
    assert!(op["prev"].is_string());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_too_big_to_inline_goes_out_without_blocks_or_values() {
    let bobbin = bobbin();
    let world = world_with_lxm(&[&bobbin], &[GET_RECORD, GET_BLOCKS]).await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);

    let rkeys: Vec<String> = (0..200)
        .map(|n| format!("did:plc:{n:03}{}", "reef".repeat(24)))
        .collect();
    let rkeys: Vec<&str> = rkeys.iter().map(String::as_str).collect();
    write(&world, &hidden, &rkeys, 1_000);
    settled(&world, 1).await;

    let sent = world.sent();
    assert_eq!(sent.len(), 1);
    let body = &sent[0].body;
    assert!(serde_json::to_vec(body).unwrap().len() <= 64 * 1024);
    assert_eq!(body["space"], hidden.as_str());
    assert!(body.get("blocks").is_none());
    let ops = body["ops"].as_array().unwrap();
    assert_eq!(ops.len(), 200);
    assert!(
        ops.iter()
            .all(|op| op["cid"].is_string() && op.get("value").is_none())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_with_no_covering_lease_is_not_sent_and_not_kept_for_later() {
    let bobbin = bobbin();
    let world = world_with(&[&bobbin]).await;
    let hidden = private_repo(&world, "hidden");

    write(&world, &hidden, &["reef"], 1_000);
    assert!(
        fence(&world).await.is_empty(),
        "an uncovered write went out"
    );

    cover(&world, &hidden);
    write(&world, &hidden, &["reef", "tide"], 2_000);
    let heard = fence(&world).await;
    assert_eq!(heard.len(), 1, "only the write made under a lease goes out");
    let ops = heard[0].body["ops"].as_array().unwrap();
    assert!(ops.iter().any(|op| op["rkey"] == "tide"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_public_repo_write_is_not_sent() {
    let bobbin = bobbin();
    let world = world_with(&[&bobbin]).await;
    let open = world.fixture_repo("open", Visibility::Public);
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);

    write(&world, &open, &["reef"], 1_000);
    assert!(fence(&world).await.is_empty(), "a public write went out");
    settled(&world, 1).await;
    assert_eq!(
        world.state.notify.settled(),
        1,
        "only the fence, so nothing was even queued"
    );

    write(&world, &hidden, &["reef"], 2_000);
    let heard = fence(&world).await;
    assert_eq!(heard.len(), 1, "the private write beside it goes out");
    assert_eq!(heard[0].body["space"], hidden.as_str());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_indexer_without_a_registration_is_skipped_even_with_a_did_endpoint() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let declared = [&bobbin, &deliberi].map(|did| declared(did.as_str(), &[DESCRIBE]));
    let world = World::declaring_administered(Indexers::new(declared.to_vec()).unwrap());
    world.publish_service(&deliberi, "#tangled_indexer", "https://deliberi.example");
    world.register_notify(&bobbin, "bobbin.example").await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);

    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, 2).await;

    let sent = world.sent();
    assert_eq!(
        sent.len(),
        1,
        "deliberi did not register, so its did endpoint is not used"
    );
    assert_eq!(sent[0].url.host_str(), Some("bobbin.example"));
}

async fn delete(world: &World, did: &RepoDid) {
    let method = nsid("org.tangled.repo.deleteRepo");
    let headers = common::bearer_headers_at(
        &method,
        &owner(),
        &common::knot_service_did(),
        world.state.now(),
    );
    let (status, body) = common::post_raw(
        world,
        &format!("/xrpc/{method}"),
        headers,
        serde_json::json!({ "repo": did, "force": true }),
    )
    .await;
    assert_eq!(status, http::StatusCode::OK, "{body:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_private_repo_tells_only_a_live_lease_holder() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let world = world_with(&[&bobbin, &deliberi]).await;
    let hidden = private_repo(&world, "hidden");
    lease_to_bobbin(&world, &hidden);

    delete(&world, &hidden).await;
    let heard = deletion_fence(&world).await;

    let sent: Vec<_> = heard
        .into_iter()
        .map(|sent| (sent.url.to_string(), sent.body))
        .collect();
    assert_eq!(
        sent,
        [(
            endpoint(DELETED, "bobbin.example"),
            serde_json::json!({ "space": hidden })
        )]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_public_repo_notifies_no_indexer() {
    let bobbin = bobbin();
    let world = world_with(&[&bobbin]).await;
    let open = world.fixture_repo("open", Visibility::Public);

    delete(&world, &open).await;

    assert!(
        deletion_fence(&world).await.is_empty(),
        "a public repo's deletion went out"
    );
}

async fn sweep(world: &World, memory: &mut SweepMemory) {
    knot_xrpc::notify::sweep(&world.state, memory).await;
}

async fn lapse_world() -> World {
    world_with(&[&bobbin()]).await
}

fn lapsed_to_bobbin(heard: &[Sent], repos: &[&RepoDid]) {
    assert_eq!(bodies(heard), vec![lapse(repos)]);
    assert_eq!(heard[0].url.as_str(), endpoint(LAPSED, "bobbin.example"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_repo_hears_its_deletion_again_instead_of_a_lapse() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    delete(&world, &hidden).await;
    sweep(&world, &mut last).await;

    let heard = fence(&world).await;
    let deleted = serde_json::json!({ "space": hidden });
    assert_eq!(bodies(&heard), vec![deleted.clone(), deleted]);
    assert!(
        heard
            .iter()
            .all(|sent| sent.url.as_str() == endpoint(DELETED, "bobbin.example"))
    );
    sweep(&world, &mut last).await;
    assert!(
        fence(&world).await.is_empty(),
        "a deletion bobbin got went out again"
    );
    assert_eq!(stored_covered(&world), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deletion_stops_going_to_a_dead_indexer_once_no_lease_could_be_left() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;
    world.sent();

    world.set_host_down("bobbin.example", true);
    delete(&world, &hidden).await;
    sweep(&world, &mut last).await;
    assert_eq!(stored_covered(&world), vec![hidden.to_string()]);

    world.advance(TTL);
    world.set_host_down("bobbin.example", false);
    sweep(&world, &mut SweepMemory::default()).await;
    let heard = world.sent();
    assert!(
        heard.is_empty(),
        "expired delete was sent: {:?}",
        bodies(&heard)
    );
    assert!(stored_covered(&world).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deletion_to_a_down_indexer_is_resent_on_the_next_sweep() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;
    world.sent();

    world.set_host_down("bobbin.example", true);
    delete(&world, &hidden).await;
    sweep(&world, &mut last).await;
    assert!(world.sent().is_empty(), "bobbin is down");
    assert_eq!(stored_covered(&world), vec![hidden.to_string()]);

    world.set_host_down("bobbin.example", false);
    sweep(&world, &mut SweepMemory::default()).await;
    assert_eq!(
        bodies(&world.sent()),
        vec![serde_json::json!({ "space": hidden })]
    );
    assert_eq!(stored_covered(&world), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lease_that_runs_out_is_not_reported() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    world.advance(TTL - Duration::from_secs(1));
    sweep(&world, &mut last).await;
    assert!(fence(&world).await.is_empty(), "reported a second early");

    world.advance(Duration::from_secs(1));
    sweep(&world, &mut last).await;
    let heard = fence(&world).await;
    assert!(
        heard.is_empty(),
        "expired lease was reported: {:?}",
        bodies(&heard)
    );
    assert!(stored_covered(&world).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_goes_only_to_the_listed_indexers_holding_a_lease() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let world = world_with(&[&bobbin, &deliberi]).await;
    let hidden = private_repo(&world, "hidden");
    let bobbin_did = knot_types::ServiceDid::new(bobbin.as_str()).unwrap();
    world
        .state
        .index
        .refresh_lease(&hidden, &bobbin_did, world.state.now());

    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, 1).await;

    let sent = world.sent();
    assert_eq!(sent.len(), 1, "deliberi holds no lease on hidden");
    assert_eq!(sent[0].url.as_str(), endpoint(WRITE, "bobbin.example"));

    let unlisted = world.fixture_repo("unlisted", Visibility::Private);
    world
        .state
        .index
        .refresh_lease(&unlisted, &bobbin_did, world.state.now());
    write(&world, &unlisted, &["reef"], 2_000);
    assert!(
        fence(&world).await.is_empty(),
        "a repo that lists nobody tells nobody"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_notice_includes_only_the_data_the_indexer_can_read() {
    for (lxm, values, blocks) in [
        (DESCRIBE, false, false),
        (GET_RECORD, true, false),
        (GET_BLOCKS, false, true),
    ] {
        let bobbin = bobbin();
        let world = world_with_lxm(&[&bobbin], &[lxm]).await;
        let hidden = private_repo(&world, "hidden");
        cover(&world, &hidden);

        write(&world, &hidden, &["reef"], 1_000);
        settled(&world, 1).await;

        let sent = world.sent();
        assert_eq!(sent.len(), 1, "{lxm}");
        let body = &sent[0].body;
        assert_eq!(sent[0].url.as_str(), endpoint(WRITE, "bobbin.example"));
        assert_eq!(body["space"], hidden.as_str());
        assert_eq!(body["ops"][0]["rkey"], "reef");
        assert_eq!(body["ops"][0].get("value").is_some(), values, "{lxm}");
        assert_eq!(body.get("blocks").is_some(), blocks, "{lxm}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_indexer_with_only_a_write_method_hears_nothing() {
    let bobbin = bobbin();
    let world = world_with_lxm(&[&bobbin], &[REFRESH]).await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    knot_xrpc::notify::sweep(&world.state, &mut SweepMemory::default()).await;

    let before = world.state.notify.settled();
    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, before + 1).await;
    assert!(world.sent().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapse_then_a_new_cover_then_another_lapse_is_reported_twice() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    revoke(&world, &hidden);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);

    cover(&world, &hidden);
    sweep(&world, &mut last).await;
    assert!(
        fence(&world).await.is_empty(),
        "a repo that is covered again lapsed"
    );

    revoke(&world, &hidden);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

fn granted_to(world: &World, heard: &[Sent], host: &str, repos: &[&RepoDid]) {
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].body["spaces"], serde_json::json!(repos));
    assert_eq!(heard[0].url.as_str(), endpoint(GRANTED, host));
    let leases = heard[0].body["leases"].as_array().unwrap();
    assert_eq!(leases.len(), repos.len());
    for (lease, repo) in leases.iter().zip(repos) {
        assert_eq!(lease["space"], repo.as_str());
        let expiry = chrono::DateTime::parse_from_rfc3339(lease["expiresAt"].as_str().unwrap())
            .unwrap()
            .timestamp();
        assert_eq!(
            world.state.index.lease_expiry(
                repo,
                &ServiceDid::new(bobbin().as_str()).unwrap(),
                world.state.now(),
            ),
            Some(knot_types::UnixSeconds::new(expiry)),
        );
    }
}

async fn refresh(world: &World, repo: &RepoDid) {
    let audience = ServiceDid::new(repo.as_str()).unwrap();
    let input = serde_json::json!({ "repo": repo });
    let headers = common::bearer_headers_at(&nsid(REFRESH), &owner(), &audience, world.state.now());
    let (status, answer) =
        common::post_raw(world, &format!("/xrpc/{REFRESH}"), headers, input).await;
    assert_eq!(status, http::StatusCode::OK, "{answer:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lease_granted_by_a_refresh_is_sent_without_waiting_for_a_sweep() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    refresh(&world, &hidden).await;
    granted_to(&world, &granted(&world).await, "bobbin.example", &[&hidden]);

    sweep(&world, &mut SweepMemory::default()).await;
    assert!(granted(&world).await.is_empty(), "the sweep sent it again");
    assert_eq!(
        stored_pairs(&world),
        vec![(hidden.to_string(), bobbin().to_string())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refresh_that_renews_a_live_lease_sends_no_grant() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    refresh(&world, &hidden).await;
    granted_to(&world, &granted(&world).await, "bobbin.example", &[&hidden]);

    refresh(&world, &hidden).await;
    assert!(granted(&world).await.is_empty(), "a renewal was granted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_grant_from_a_refresh_that_failed_is_sent_by_the_next_sweep() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    world.set_host_down("bobbin.example", true);
    refresh(&world, &hidden).await;
    settled(&world, 1).await;
    assert!(world.sent().is_empty(), "bobbin is down");

    world.set_host_down("bobbin.example", false);
    sweep(&world, &mut SweepMemory::default()).await;
    granted_to(&world, &world.sent(), "bobbin.example", &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_grant_from_a_refresh_just_before_a_restart_still_lapses_when_revoked() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    refresh(&world, &hidden).await;
    granted_to(&world, &granted(&world).await, "bobbin.example", &[&hidden]);

    let world = world.restarted().await;
    revoke(&world, &hidden);
    sweep(&world, &mut SweepMemory::default()).await;

    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapse_to_a_down_indexer_is_retried_on_the_next_sweep() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;
    world.sent();

    revoke(&world, &hidden);
    world.set_host_down("bobbin.example", true);
    sweep(&world, &mut last).await;
    assert!(world.sent().is_empty(), "bobbin is down");
    assert_eq!(stored_covered(&world), vec![hidden.to_string()]);

    world.set_host_down("bobbin.example", false);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&world.sent(), &[&hidden]);
    assert_eq!(stored_covered(&world), Vec::<String>::new());
}

fn unreadable_list(world: &World, repo: &RepoDid) {
    let path = world.layout.repo_path(repo).unwrap();
    let away = path.with_extension("away");
    std::fs::rename(&path, &away).unwrap();
    let read = world.state.index.refresh_indexers(repo);
    std::fs::rename(&away, &path).unwrap();
    assert!(
        read.is_err(),
        "the list read must fail while the repo is away"
    );
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 24,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn an_owed_grant_waits_while_the_indexer_list_is_unreadable(
        sweep_delays in prop::collection::vec(prop_oneof![Just(0), 0..TTL.as_secs() / 2], 1..5),
        recover_at in prop_oneof![Just(0), Just(TTL.as_secs()), 0..2 * TTL.as_secs()],
    ) {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(check_owed_grant(&sweep_delays, recover_at));
    }
}

async fn check_owed_grant(sweep_delays: &[u64], recover_at: u64) {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    let mut memory = SweepMemory::default();
    refresh(&world, &hidden).await;
    settled(&world, 1).await;
    granted_to(&world, &world.sent(), "bobbin.example", &[&hidden]);
    sweep(&world, &mut memory).await;
    assert!(world.sent().is_empty());
    assert_eq!(stored_covered(&world), vec![hidden.to_string()]);

    world.advance(TTL);
    world.set_host_down("bobbin.example", true);
    refresh(&world, &hidden).await;
    settled(&world, 2).await;
    assert!(world.sent().is_empty());
    world.set_host_down("bobbin.example", false);

    unreadable_list(&world, &hidden);
    let mut elapsed = 0;
    for &delay in sweep_delays {
        elapsed += delay;
        world.advance(Duration::from_secs(delay));
        sweep(&world, &mut memory).await;
        let heard = world.sent();
        let sent: Vec<_> = heard
            .iter()
            .map(|sent| (sent.url.path(), &sent.body))
            .collect();
        assert!(
            sent.is_empty(),
            "an unreadable list sends neither the owed grant nor a lapse ({elapsed}s after refresh): {sent:?}"
        );
        assert_eq!(stored_covered(&world), vec![hidden.to_string()]);
    }

    let recovery = recover_at.max(elapsed);
    world.advance(Duration::from_secs(recovery - elapsed));
    assert_eq!(world.state.index.retry_unreadable(), 0);
    sweep(&world, &mut memory).await;
    let heard = world.sent();
    if recovery < TTL.as_secs() {
        granted_to(&world, &heard, "bobbin.example", &[&hidden]);
    } else {
        assert!(
            heard.is_empty(),
            "expired lease was reported: {:?}",
            bodies(&heard)
        );
    }

    sweep(&world, &mut memory).await;
    assert!(world.sent().is_empty());
}

fn stored_pairs(world: &World) -> Vec<(String, String)> {
    let meta = Repo::open(&world.state.meta_path).unwrap();
    let oid = meta
        .find_ref(&covered_ref())
        .unwrap()
        .expect("a stored covered set");
    let blob = meta.git().find_object(oid.object_id()).unwrap();
    let stored: Vec<serde_json::Value> = serde_json::from_slice(&blob.detach().data).unwrap();
    stored
        .into_iter()
        .map(|pair| {
            let field = |name: &str| pair[name].as_str().unwrap().to_owned();
            (field("space"), field("indexer"))
        })
        .filter(|(repo, _)| !repo.starts_with("did:plc:fence"))
        .collect()
}

fn stored_covered(world: &World) -> Vec<String> {
    stored_pairs(world)
        .into_iter()
        .map(|(repo, _)| repo)
        .collect()
}

const COVERED_REF: &str = "refs/knot/notify-covered";

fn covered_ref() -> RefName {
    RefName::new(COVERED_REF).unwrap()
}

// what a crash in the middle of a ref update leaves behind
fn stale_lock(world: &World) -> std::path::PathBuf {
    world.state.meta_path.join(format!("{COVERED_REF}.lock"))
}

async fn lapse_that_could_not_be_stored(world: &World, hidden: &RepoDid) -> SweepMemory {
    cover(world, hidden);
    let mut memory = SweepMemory::default();
    sweep(world, &mut memory).await;
    assert_eq!(stored_covered(world), vec![hidden.to_string()]);

    revoke(world, hidden);
    std::fs::write(stale_lock(world), b"").unwrap();
    sweep(world, &mut memory).await;

    lapsed_to_bobbin(&fence(world).await, &[hidden]);
    assert_eq!(
        stored_covered(world),
        vec![hidden.to_string()],
        "the lapse went out but the new covered set could not be stored"
    );
    std::fs::remove_file(stale_lock(world)).unwrap();
    memory
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_between_sending_a_lapse_and_storing_it_reports_it_again() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    lapse_that_could_not_be_stored(&world, &hidden).await;

    sweep(&world, &mut SweepMemory::default()).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
    assert_eq!(stored_covered(&world), Vec::<String>::new());

    sweep(&world, &mut SweepMemory::default()).await;
    assert!(
        fence(&world).await.is_empty(),
        "it is reported at least once, not forever"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_store_without_a_restart_does_not_report_the_lapse_again() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    let mut memory = lapse_that_could_not_be_stored(&world, &hidden).await;

    sweep(&world, &mut memory).await;

    assert!(
        fence(&world).await.is_empty(),
        "the same process reported the lapse twice"
    );
    assert_eq!(
        stored_covered(&world),
        Vec::<String>::new(),
        "the store caught up"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_stored_set_is_kept_and_a_later_read_still_reports_the_lapse() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    sweep(&world, &mut SweepMemory::default()).await;

    let meta = Repo::open(&world.state.meta_path).unwrap();
    let good = meta.find_ref(&covered_ref()).unwrap().unwrap();
    let junk = meta.git().write_blob(b"{ not a set").unwrap().detach();
    let junk = knot_types::Oid::from(junk);
    meta.update_ref(&RefUpdate::Update {
        name: covered_ref(),
        old: good,
        new: junk,
    })
    .unwrap();

    revoke(&world, &hidden);
    let mut memory = SweepMemory::default();
    sweep(&world, &mut memory).await;
    assert!(
        fence(&world).await.is_empty(),
        "reported against a set it could not read"
    );
    assert_eq!(meta.find_ref(&covered_ref()).unwrap(), Some(junk));

    meta.update_ref(&RefUpdate::Update {
        name: covered_ref(),
        old: junk,
        new: good,
    })
    .unwrap();
    sweep(&world, &mut memory).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_set_in_an_old_shape_starts_empty() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    let meta = Repo::open(&world.state.meta_path).unwrap();
    let old = serde_json::to_vec(&serde_json::json!([hidden])).unwrap();
    let blob = meta.git().write_blob(&old).unwrap().detach();
    meta.update_ref(&RefUpdate::Create {
        name: covered_ref(),
        new: knot_types::Oid::from(blob),
    })
    .unwrap();
    cover(&world, &hidden);

    sweep(&world, &mut SweepMemory::default()).await;

    assert!(fence(&world).await.is_empty(), "nothing lapsed");
    assert_eq!(stored_covered(&world), vec![hidden.to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_write_is_retried_on_the_next_sweep() {
    let world = lapse_world().await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let meta = Repo::open(&world.state.meta_path).unwrap();
    let blob = meta.git().write_blob(b"[]").unwrap().detach();
    let blocker = RefName::new(format!("{COVERED_REF}/blocker")).unwrap();
    meta.update_ref(&RefUpdate::Create {
        name: blocker.clone(),
        new: knot_types::Oid::from(blob),
    })
    .unwrap();

    let mut memory = SweepMemory::default();
    sweep(&world, &mut memory).await;
    assert_eq!(meta.find_ref(&covered_ref()).unwrap(), None);

    meta.update_ref(&RefUpdate::Delete {
        name: blocker,
        old: knot_types::Oid::from(blob),
    })
    .unwrap();
    sweep(&world, &mut memory).await;
    assert!(meta.find_ref(&covered_ref()).unwrap().is_some());

    revoke(&world, &hidden);
    sweep(&world, &mut SweepMemory::default()).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

#[tokio::test(start_paused = true)]
async fn write_notice_retries_a_transient_response_with_fresh_auth() {
    use http::StatusCode;

    let world = world_with(&[&bobbin()]).await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    world.reply_to_writes([
        (StatusCode::SERVICE_UNAVAILABLE, None),
        (StatusCode::TOO_MANY_REQUESTS, Some("2")),
    ]);
    let start = tokio::time::Instant::now();
    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, 1).await;

    let sent = world.sent();
    assert_eq!(sent.len(), 3);
    assert!(sent.iter().all(|notice| notice.body == sent[0].body));
    let tokens: std::collections::BTreeSet<_> = sent.iter().map(|s| &s.authorization).collect();
    assert_eq!(tokens.len(), sent.len(), "each attempt has a fresh token");
    assert!(
        start.elapsed() >= Duration::from_secs(2),
        "honors Retry-After"
    );
    assert_eq!(world.state.notify.settled(), 1, "one logical outcome");
}

#[tokio::test(start_paused = true)]
async fn write_notice_does_not_retry_a_permanent_refusal() {
    let world = world_with(&[&bobbin()]).await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    world.reply_to_writes([(http::StatusCode::BAD_REQUEST, None)]);
    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, 1).await;
    assert_eq!(world.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn write_notice_does_not_retry_after_the_lease_has_lapsed() {
    let world = world_with(&[&bobbin()]).await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    world.reply_to_writes([(http::StatusCode::SERVICE_UNAVAILABLE, Some("1"))]);
    write(&world, &hidden, &["reef"], 1_000);
    tokio::time::timeout(Duration::from_secs(5), async {
        while world.sent().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    revoke(&world, &hidden);
    settled(&world, 1).await;
    assert!(world.sent().is_empty());
}

fn claims_of(sent: &Sent) -> (serde_json::Value, String, Vec<u8>) {
    let token = sent
        .authorization
        .as_deref()
        .and_then(|header| header.strip_prefix("Bearer "))
        .expect("the notification carries a bearer token");
    let (signing_input, signature) = token.rsplit_once('.').unwrap();
    let payload = signing_input.split_once('.').unwrap().1;
    let claims = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap();
    (
        claims,
        signing_input.to_string(),
        URL_SAFE_NO_PAD.decode(signature).unwrap(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn the_notification_is_a_service_token_from_the_knot_to_the_indexer() {
    let bobbin = bobbin();
    let world = world_with(&[&bobbin]).await;
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    delete(&world, &hidden).await;
    settled(&world, 1).await;
    let sent = world.sent();
    let (claims, signing_input, signature) = claims_of(&sent[0]);

    assert_eq!(claims["iss"], world.state.knot_did.as_str());
    assert_eq!(claims["aud"], bobbin.as_str());
    assert_eq!(claims["lxm"], DELETED);
    assert!(claims["jti"].as_str().is_some_and(|jti| !jti.is_empty()));
    let lifetime = claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap();
    assert!((0..=300).contains(&lifetime), "a short lived token");
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    let public = knot_runtime::Signer::public_key(&signer);
    let key = k256::ecdsa::VerifyingKey::from_sec1_bytes(public.as_bytes()).unwrap();
    let signature = k256::ecdsa::Signature::from_slice(&signature).unwrap();
    key.verify(signing_input.as_bytes(), &signature)
        .expect("the knot's own key signed it");
}

// the swap needs the cid of the empty blocks record private_repo seeds at 1_000
async fn block(world: &World, repo: &RepoDid, indexer: &Did) {
    const BLOCKS: &str = "org.tangled.space.indexer.blocks";
    let current =
        knot_record::indexers::BlocksRecord::new(Vec::new(), UnixSeconds::new(1_000), owner())
            .unwrap()
            .body()
            .unwrap()
            .cid();
    let (status, answer) = common::post_as(
        world,
        &nsid("com.atproto.repo.putRecord"),
        &owner(),
        &ServiceDid::new(repo.as_str()).unwrap(),
        serde_json::json!({
            "repo": repo,
            "collection": BLOCKS,
            "rkey": "self",
            "swapRecord": current.to_string(),
            "record": {
                "$type": BLOCKS,
                "indexers": [indexer],
                "createdAt": "2026-10-01T00:00:00Z",
            },
        }),
    )
    .await;
    assert_eq!(status, http::StatusCode::OK, "{answer}");
}

async fn wait_for_other_lane(world: &World, heard: impl Fn(&Sent) -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !world
            .sent()
            .iter()
            .any(|sent| sent.url.host_str() == Some("deliberi.example") && heard(sent))
        {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("deliberi hears the dispatcher fence");
}

fn lease_to_bobbin(world: &World, repo: &RepoDid) {
    world.state.index.refresh_lease(
        repo,
        &ServiceDid::new(bobbin().as_str()).unwrap(),
        world.state.now(),
    );
}

fn hold_bobbin_lane(world: &World) -> common::HeldHost {
    let in_flight = private_repo(world, "in-flight");
    lease_to_bobbin(world, &in_flight);
    let held = world.hold_host("bobbin.example");
    write(world, &in_flight, &["first"], 1_000);
    held
}

async fn dispatch_fence(world: &World) {
    let repo = fence_repo(world);
    cover(world, &repo);
    write(world, &repo, &["dispatched"], 1_000);
    wait_for_other_lane(world, |sent| sent.body["ops"][0]["rkey"] == "dispatched").await;
}

// hold_host blocks a worker thread on a condvar while other tasks still need to run
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_write_waits_for_its_send_to_check_the_indexer_still_counts() {
    for change in ["block", "publish"] {
        let (bobbin, deliberi) = (bobbin(), deliberi());
        let world = world_with(&[&bobbin, &deliberi]).await;
        let hidden = private_repo(&world, "hidden");
        cover(&world, &hidden);
        let held = world.hold_host("bobbin.example");

        write(&world, &hidden, &["first"], 1_000);
        world.waiting_on_held(1).await;
        write(&world, &hidden, &["second"], 2_000);
        wait_for_other_lane(&world, |sent| sent.body["ops"][0]["rkey"] == "second").await;

        match change {
            "block" => block(&world, &hidden, &bobbin).await,
            _ => world.make_public(&hidden),
        }
        drop(held);

        let to_bobbin: Vec<_> = heard_through_fence(&world)
            .await
            .into_iter()
            .filter(|sent| sent.url.as_str() == endpoint(WRITE, "bobbin.example"))
            .map(|sent| sent.body["ops"][0]["rkey"].clone())
            .collect();
        assert_eq!(
            to_bobbin,
            vec![serde_json::json!("first")],
            "after {change}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_grant_does_not_send_after_expiry() {
    let world = world_with(&[&bobbin(), &deliberi()]).await;
    let hidden = private_repo(&world, "hidden");
    let held = hold_bobbin_lane(&world);
    world.waiting_on_held(1).await;

    refresh(&world, &hidden).await;
    dispatch_fence(&world).await;
    world.advance(TTL);
    drop(held);

    let heard = granted(&world).await;
    assert!(
        heard.is_empty(),
        "expired grant was sent: {:?}",
        bodies(&heard)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_sweep_grant_omits_only_the_expired_space() {
    let world = world_with(&[&bobbin(), &deliberi()]).await;
    let short = private_repo(&world, "short");
    let long = private_repo(&world, "long");
    cover(&world, &short);
    world.advance(TTL - Duration::from_secs(1));
    cover(&world, &long);
    let held = world.hold_host("bobbin.example");
    write(&world, &short, &["first"], 1_000);
    world.waiting_on_held(1).await;

    let state = world.state.clone();
    let sweep = tokio::spawn(async move {
        knot_xrpc::notify::sweep(&state, &mut SweepMemory::default()).await;
    });
    wait_for_other_lane(&world, |sent| {
        is_grant(sent) && sent.body["spaces"] == serde_json::json!([&long, &short])
    })
    .await;
    world.advance(Duration::from_secs(1));
    cover(&world, &long);
    drop(held);
    sweep.await.unwrap();

    let heard: Vec<_> = granted(&world)
        .await
        .into_iter()
        .filter(|sent| sent.url.host_str() == Some("bobbin.example"))
        .collect();
    granted_to(&world, &heard, "bobbin.example", &[&long]);
    assert!(!stored_pairs(&world).contains(&(short.to_string(), bobbin().to_string())));
}

async fn check_queued_eviction(evict: &str) {
    let world = world_with(&[&bobbin(), &deliberi()]).await;
    let hidden = private_repo(&world, "hidden");
    lease_to_bobbin(&world, &hidden);
    let held = hold_bobbin_lane(&world);
    world.waiting_on_held(1).await;

    if evict == "delete" {
        delete(&world, &hidden).await;
    } else {
        common::enable_chain(&world, &hidden);
        block(&world, &hidden, &bobbin()).await;
    }
    dispatch_fence(&world).await;
    world.advance(TTL);
    drop(held);

    let heard = fence(&world).await;
    let evictions: Vec<_> = heard
        .iter()
        .filter(|sent| sent.url.path().ends_with(DELETED) || sent.url.path().ends_with(LAPSED))
        .collect();
    assert!(
        evictions.is_empty(),
        "after {evict}: {:?}",
        evictions.iter().map(|sent| &sent.body).collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_delete_does_not_send_after_expiry() {
    check_queued_eviction("delete").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_lapse_does_not_send_after_expiry() {
    check_queued_eviction("block").await;
}

const REGISTER: &str = "org.tangled.space.registerNotify";
const CONFIRM: &str = "org.tangled.space.confirmNotify";

async fn request_registration(
    world: &World,
    did: &Did,
    endpoint: &str,
    token: &str,
) -> (http::StatusCode, bytes::Bytes) {
    let headers = common::bearer_headers_at(
        &nsid(REGISTER),
        &knot_types::AccountDid::new(did.as_str()).unwrap(),
        &common::knot_service_did(),
        world.state.now(),
    );
    common::post_raw(
        world,
        &format!("/xrpc/{REGISTER}"),
        headers,
        serde_json::json!({"endpoint": endpoint, "token": token}),
    )
    .await
}

async fn register(world: &World, did: &Did, host: &str) {
    let token = URL_SAFE_NO_PAD.encode([5; 32]);
    world.notify_token(host, &token);
    let (status, body) = request_registration(world, did, &format!("https://{host}"), &token).await;
    assert_eq!(status, http::StatusCode::OK, "register {host}: {body:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({"created": true})
    );
}

fn hosts_for(sent: &[Sent], method: &str) -> Vec<String> {
    let mut hosts: Vec<_> = sent
        .iter()
        .filter(|sent| sent.url.path().ends_with(method))
        .map(|sent| sent.url.host_str().unwrap().to_owned())
        .collect();
    hosts.sort();
    hosts
}

#[tokio::test(flavor = "multi_thread")]
async fn registered_instances_both_get_grant_write_and_lapse() {
    let did = bobbin();
    let world = unregistered_world_with(&[&did]);
    let hidden = private_repo(&world, "hidden");
    let hosts = ["east.example", "west.example"];
    for host in hosts {
        register(&world, &did, host).await;
    }
    cover(&world, &hidden);
    let mut memory = SweepMemory::default();
    sweep(&world, &mut memory).await;
    assert_eq!(hosts_for(&world.sent(), GRANTED), hosts);
    let before = world.state.notify.settled();
    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, before + 2).await;
    assert_eq!(hosts_for(&world.sent(), WRITE), hosts);
    revoke(&world, &hidden);
    sweep(&world, &mut memory).await;
    assert_eq!(hosts_for(&world.sent(), LAPSED), hosts);
}

#[tokio::test(flavor = "multi_thread")]
async fn registered_endpoint_without_the_challenge_gets_no_notices() {
    let did = bobbin();
    let world = unregistered_world_with(&[&did]);
    let hidden = private_repo(&world, "hidden");
    let token = URL_SAFE_NO_PAD.encode([5; 32]);
    let (status, body) = request_registration(&world, &did, "https://bobbin.example", &token).await;
    assert_eq!(status, http::StatusCode::BAD_REQUEST, "{body:?}");
    let confirm = world.sent();
    assert_eq!(hosts_for(&confirm, CONFIRM), ["bobbin.example"]);
    let (claims, _, _) = claims_of(&confirm[0]);
    assert_eq!(claims["iss"], world.state.knot_did.as_str());
    assert_eq!(claims["aud"], did.as_str());
    assert_eq!(claims["lxm"], CONFIRM);
    cover(&world, &hidden);
    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, 1).await;
    assert!(world.sent().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn registered_endpoint_is_not_available_to_a_stranger() {
    let world = unregistered_world_with(&[&bobbin()]);
    let did = deliberi();
    world.publish_service(&did, "#tangled_indexer", "https://deliberi.example");
    let token = URL_SAFE_NO_PAD.encode([5; 32]);
    world.notify_token("deliberi.example", &token);
    let endpoint = "https://deliberi.example";
    let before = request_registration(&world, &did, endpoint, &token).await;
    private_repo(&world, "hidden");
    let after = request_registration(&world, &did, endpoint, &token).await;
    assert_eq!(before, after, "the private repo cannot change the refusal");
    assert_eq!(after.0, http::StatusCode::FORBIDDEN);
    assert!(
        world.sent().is_empty(),
        "an unlisted DID cannot get a callback"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn registered_instances_survive_a_restart() {
    let did = bobbin();
    let world = unregistered_world_with(&[&did]);
    let hidden = private_repo(&world, "hidden");
    register(&world, &did, "instance.example").await;
    cover(&world, &hidden);
    let world = world.restarted().await;
    let token = URL_SAFE_NO_PAD.encode([5; 32]);
    let (status, body) =
        request_registration(&world, &did, "https://instance.example", &token).await;
    assert_eq!(status, http::StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({"created": false})
    );
    assert!(
        world.sent().is_empty(),
        "restart must not cause a fresh confirmation"
    );
    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, 1).await;
    assert_eq!(hosts_for(&world.sent(), WRITE), ["instance.example"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarting_knot_asks_known_indexers_to_retry_registration() {
    let third = Did::new_owned("did:web:third.example").unwrap();
    let unlisted = Did::new_owned("did:web:unlisted.example").unwrap();
    let configured = bobbin();
    let world = unregistered_world_with(&[&configured]);
    world.publish_service(&unlisted, "#tangled_indexer", "https://unlisted.example");
    world.publish_service(&third, "#tangled_indexer", "https://third.example");
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let listed = Indexers::new(vec![declared(third.as_str(), &[DESCRIBE])]).unwrap();
    world.list_indexers(&hidden, &listed);
    world.register_notify(&third, "before.example").await;

    let world = world.restarted_while_warming().await;
    let stranger = knot_types::AccountDid::new(unlisted.as_str()).unwrap();
    let register = async |actor: &knot_types::AccountDid| {
        common::post_as(
            &world,
            &nsid("org.tangled.space.registerNotify"),
            actor,
            &common::knot_service_did(),
            serde_json::json!({}),
        )
        .await
    };
    for indexer in [&third, &configured] {
        let actor = knot_types::AccountDid::new(indexer.as_str()).unwrap();
        let (status, body) = register(&actor).await;
        assert_eq!(status, http::StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(body["error"], "ProjectionWarming");
    }
    let refused = register(&stranger).await;
    assert_eq!(refused.0, http::StatusCode::FORBIDDEN, "{}", refused.1);

    world.state.index.warm_collaborators();
    assert_eq!(register(&stranger).await, refused);
    world.register_notify(&third, "after.example").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn registered_instance_with_a_new_token_replaces_the_old_generation() {
    let did = bobbin();
    let world = unregistered_world_with(&[&did]);
    let hidden = private_repo(&world, "hidden");
    register(&world, &did, "instance.example").await;
    let token = URL_SAFE_NO_PAD.encode([6; 32]);
    let endpoint = "https://INSTANCE.example/";
    assert_eq!(
        request_registration(&world, &did, endpoint, &token).await.0,
        http::StatusCode::BAD_REQUEST
    );
    cover(&world, &hidden);
    let mut memory = SweepMemory::default();
    sweep(&world, &mut memory).await;
    let sent = world.sent();
    assert_eq!(hosts_for(&sent, CONFIRM), ["instance.example"; 2]);
    assert_eq!(hosts_for(&sent, GRANTED), ["instance.example"]);
    world.notify_token("instance.example", &token);
    for created in [true, false] {
        let (status, body) = request_registration(&world, &did, endpoint, &token).await;
        assert_eq!(status, http::StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({"created": created})
        );
    }
    assert_eq!(hosts_for(&world.sent(), CONFIRM), ["instance.example"]);
    sweep(&world, &mut memory).await;
    assert_eq!(hosts_for(&world.sent(), GRANTED), ["instance.example"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn registered_instance_after_a_day_of_failures_can_register_again() {
    let did = bobbin();
    let world = unregistered_world_with(&[&did]);
    let hidden = private_repo(&world, "hidden");
    register(&world, &did, "instance.example").await;
    cover(&world, &hidden);
    world.sent();
    world.set_host_down("instance.example", true);
    let mut memory = SweepMemory::default();
    sweep(&world, &mut memory).await;
    world.advance(Duration::from_secs(86_400));
    cover(&world, &hidden);
    sweep(&world, &mut memory).await;
    world.set_host_down("instance.example", false);
    sweep(&world, &mut memory).await;
    assert!(world.sent().is_empty());
    register(&world, &did, "instance.example").await;
    sweep(&world, &mut memory).await;
    let sent = world.sent();
    assert_eq!(hosts_for(&sent, CONFIRM), ["instance.example"]);
    assert_eq!(hosts_for(&sent, GRANTED), ["instance.example"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn registered_instances_at_the_cap_evict_the_longest_failing_one() {
    let did = bobbin();
    let world = unregistered_world_with(&[&did]);
    let hidden = private_repo(&world, "hidden");
    for i in 0..16 {
        register(&world, &did, &format!("i{i}.example")).await;
    }
    let token = URL_SAFE_NO_PAD.encode([5; 32]);
    world.notify_token("i16.example", &token);
    assert_eq!(
        request_registration(&world, &did, "https://i16.example", &token)
            .await
            .0,
        http::StatusCode::CONFLICT
    );
    cover(&world, &hidden);
    world.set_host_down("i1.example", true);
    let mut memory = SweepMemory::default();
    sweep(&world, &mut memory).await;
    world.advance(Duration::from_secs(1));
    world.set_host_down("i0.example", true);
    let before = world.state.notify.settled();
    write(&world, &hidden, &["before"], 1_000);
    settled(&world, before + 16).await;
    register(&world, &did, "i16.example").await;
    world.set_host_down("i0.example", false);
    world.set_host_down("i1.example", false);
    world.sent();
    let before = world.state.notify.settled();
    write(&world, &hidden, &["reef"], 1_001);
    settled(&world, before + 16).await;
    let hosts = hosts_for(&world.sent(), WRITE);
    assert_eq!(hosts.len(), 16);
    assert!(hosts.contains(&"i0.example".to_owned()));
    assert!(!hosts.contains(&"i1.example".to_owned()));
    assert!(hosts.contains(&"i16.example".to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn registered_instances_retry_a_lapse_only_where_it_was_missed() {
    let did = bobbin();
    let world = unregistered_world_with(&[&did]);
    let hidden = private_repo(&world, "hidden");
    for host in ["east.example", "west.example"] {
        world.register_notify(&did, host).await;
    }
    cover(&world, &hidden);
    let mut memory = SweepMemory::default();
    sweep(&world, &mut memory).await;
    assert_eq!(
        hosts_for(&world.sent(), GRANTED),
        ["east.example", "west.example"]
    );
    revoke(&world, &hidden);
    world.set_host_down("east.example", true);
    sweep(&world, &mut memory).await;
    assert_eq!(hosts_for(&world.sent(), LAPSED), ["west.example"]);
    world.set_host_down("east.example", false);
    sweep(&world, &mut memory).await;
    assert_eq!(hosts_for(&world.sent(), LAPSED), ["east.example"]);
    sweep(&world, &mut memory).await;
    assert!(world.sent().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn registered_endpoint_passes_the_knot_egress_guard_before_confirmation() {
    let did = bobbin();
    let world = unregistered_world_with(&[&did]);
    let token = URL_SAFE_NO_PAD.encode([5; 32]);
    for endpoint in [
        "http://bobbin.example",
        "https://127.0.0.1",
        "https://user@bobbin.example",
        "https://bobbin.example?q=foo",
    ] {
        let (status, body) = request_registration(&world, &did, endpoint, &token).await;
        assert_eq!(
            status,
            http::StatusCode::BAD_REQUEST,
            "{endpoint}: {body:?}"
        );
    }
    assert!(world.sent().is_empty(), "no confirm to a rejected endpoint");
}
