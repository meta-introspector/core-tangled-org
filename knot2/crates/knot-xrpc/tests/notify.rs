mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jacquard_common::types::tid::Tid;
use k256::ecdsa::signature::Verifier;
use knot_git::{RefUpdate, Repo};
use knot_index::{LeaseBounds, LeaseTtl};
use knot_types::{
    Did, Indexers, RecordRkey, RefName, RepoDid, ServiceDid, UnixSeconds, Visibility,
};

use common::{Sent, World, declared, nsid, owner, post_as, post_authed};
use knot_xrpc::notify::SweepMemory;

const WRITE: &str = "org.tangled.space.notifyWrite";
const DELETED: &str = "org.tangled.space.notifySpaceDeleted";
const LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
const GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";
const REFRESH: &str = "org.tangled.space.refreshLease";
const DESCRIBE: &str = "com.atproto.repo.describeRepo";

fn bobbin() -> Did {
    Did::new_owned("did:web:bobbin.example").unwrap()
}

fn deliberi() -> Did {
    Did::new_owned("did:web:deliberi.example").unwrap()
}

fn world_with(indexers: &[&Did]) -> World {
    let declared = indexers
        .iter()
        .map(|did| declared(did.as_str(), &[DESCRIBE]))
        .collect();
    let world = World::declaring_administered(Indexers::new(declared).unwrap());
    for did in indexers {
        let host = did.as_str().strip_prefix("did:web:").unwrap();
        world.publish_service(did, "#tangled_indexer", &format!("https://{host}"));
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
const DAY: Duration = Duration::from_secs(86_400);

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

#[tokio::test(flavor = "multi_thread")]
async fn a_private_write_goes_to_a_covered_indexer() {
    let bobbin = bobbin();
    let world = world_with(&[&bobbin]);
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
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_op_carries_no_value() {
    let bobbin = bobbin();
    let world = world_with(&[&bobbin]);
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, 1).await;
    world.sent();

    write(&world, &hidden, &[], 2_000);
    settled(&world, 2).await;

    let op = &world.sent()[0].body["ops"][0];
    assert_eq!(op["action"], "delete");
    assert_eq!(op["rkey"], "reef");
    assert!(op.get("cid").is_none() && op.get("value").is_none());
    assert!(op["prev"].is_string());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_with_no_covering_lease_is_not_sent_and_not_kept_for_later() {
    let bobbin = bobbin();
    let world = world_with(&[&bobbin]);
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
    let world = world_with(&[&bobbin]);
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
async fn an_indexer_without_an_endpoint_entry_is_skipped() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let declared = [&bobbin, &deliberi].map(|did| declared(did.as_str(), &[DESCRIBE]));
    let world = World::declaring_administered(Indexers::new(declared.to_vec()).unwrap());
    world.publish_service(&bobbin, "#tangled_indexer", "https://bobbin.example");
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);

    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, 2).await;

    let sent = world.sent();
    assert_eq!(
        sent.len(),
        1,
        "deliberi lists no endpoint, so it is skipped"
    );
    assert_eq!(sent[0].url.host_str(), Some("bobbin.example"));
}

async fn delete(world: &World, did: &RepoDid) {
    let (status, body) = post_authed(
        world,
        &nsid("org.tangled.repo.deleteRepo"),
        &owner(),
        serde_json::json!({ "repo": did, "force": true }),
    )
    .await;
    assert_eq!(status, http::StatusCode::OK, "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_private_repo_tells_every_listed_indexer_without_asking_for_a_lease() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let world = world_with(&[&bobbin, &deliberi]);
    let hidden = private_repo(&world, "hidden");

    delete(&world, &hidden).await;
    settled(&world, 2).await;

    let mut sent: Vec<(String, serde_json::Value)> = world
        .sent()
        .into_iter()
        .map(|sent| (sent.url.to_string(), sent.body))
        .collect();
    sent.sort_by(|left, right| left.0.cmp(&right.0));
    let told = |host| {
        (
            endpoint(DELETED, host),
            serde_json::json!({ "space": hidden }),
        )
    };
    assert_eq!(sent, [told("bobbin.example"), told("deliberi.example")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_public_repo_notifies_no_indexer() {
    let bobbin = bobbin();
    let world = world_with(&[&bobbin]);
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

fn lapse_world() -> World {
    world_with(&[&bobbin()])
}

fn lapsed_to_bobbin(heard: &[Sent], repos: &[&RepoDid]) {
    assert_eq!(bodies(heard), vec![lapse(repos)]);
    assert_eq!(heard[0].url.as_str(), endpoint(LAPSED, "bobbin.example"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapsed_lease_is_reported_once() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();

    sweep(&world, &mut last).await;
    assert!(fence(&world).await.is_empty(), "nothing lapsed yet");

    world.advance(TTL);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);

    sweep(&world, &mut last).await;
    assert!(
        fence(&world).await.is_empty(),
        "the lapse was reported twice"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapse_while_the_knot_was_down_is_still_reported() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    sweep(&world, &mut SweepMemory::default()).await;

    world.advance(TTL);
    sweep(&world, &mut SweepMemory::default()).await;

    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_repo_hears_its_deletion_again_instead_of_a_lapse() {
    let world = lapse_world();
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
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;
    world.sent();

    world.set_host_down("bobbin.example", true);
    delete(&world, &hidden).await;
    sweep(&world, &mut last).await;
    assert_eq!(stored_covered(&world), vec![hidden.to_string()]);

    world.advance(LeaseBounds::DEFAULT.max.get());
    sweep(&world, &mut last).await;
    assert_eq!(stored_covered(&world), Vec::<String>::new());

    world.set_host_down("bobbin.example", false);
    sweep(&world, &mut last).await;
    assert!(
        world.sent().is_empty(),
        "a deletion went out after giving up on it"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deletion_to_a_down_indexer_is_resent_on_the_next_sweep() {
    let world = lapse_world();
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
    sweep(&world, &mut last).await;
    assert_eq!(
        bodies(&world.sent()),
        vec![serde_json::json!({ "space": hidden })]
    );
    assert_eq!(stored_covered(&world), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lease_that_runs_out_is_reported_when_the_clock_passes_its_expiry() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    world.advance(TTL - Duration::from_secs(1));
    sweep(&world, &mut last).await;
    assert!(fence(&world).await.is_empty(), "reported a second early");

    world.advance(Duration::from_secs(1));
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);

    sweep(&world, &mut last).await;
    assert!(
        fence(&world).await.is_empty(),
        "the lapse was reported twice"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn each_indexer_hears_only_the_lapse_of_its_own_lease() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let world = world_with(&[&bobbin, &deliberi]);
    let hidden = private_repo(&world, "hidden");
    let refresh = |indexer: &Did| {
        let indexer = knot_types::ServiceDid::new(indexer.as_str()).unwrap();
        world
            .state
            .index
            .refresh_lease(&hidden, &indexer, world.state.now());
    };
    refresh(&bobbin);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    world.advance(DAY);
    refresh(&deliberi);
    sweep(&world, &mut last).await;

    world.advance(TTL - DAY);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);

    world.advance(DAY);
    sweep(&world, &mut last).await;
    let heard = fence(&world).await;
    assert_eq!(bodies(&heard), vec![lapse(&[&hidden])]);
    assert_eq!(heard[0].url.as_str(), endpoint(LAPSED, "deliberi.example"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_goes_only_to_the_listed_indexers_holding_a_lease() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let world = world_with(&[&bobbin, &deliberi]);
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
async fn a_lease_renewed_before_it_runs_out_is_not_reported() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    world.advance(2 * DAY);
    cover(&world, &hidden);
    sweep(&world, &mut last).await;

    world.advance(2 * DAY);
    sweep(&world, &mut last).await;
    assert!(
        fence(&world).await.is_empty(),
        "past the first expiry but the renewal holds"
    );

    world.advance(DAY);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapse_then_a_new_cover_then_another_lapse_is_reported_twice() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    world.advance(TTL);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);

    cover(&world, &hidden);
    sweep(&world, &mut last).await;
    assert!(
        fence(&world).await.is_empty(),
        "a repo that is covered again lapsed"
    );

    world.advance(TTL);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

fn granted_to(heard: &[Sent], host: &str, repos: &[&RepoDid]) {
    assert_eq!(bodies(heard), vec![serde_json::json!({ "spaces": repos })]);
    assert_eq!(heard[0].url.as_str(), endpoint(GRANTED, host));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_lease_is_granted_once() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;
    assert!(granted(&world).await.is_empty(), "nothing is leased yet");

    cover(&world, &hidden);
    sweep(&world, &mut last).await;
    granted_to(&granted(&world).await, "bobbin.example", &[&hidden]);

    sweep(&world, &mut last).await;
    assert!(granted(&world).await.is_empty(), "the grant was sent twice");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lease_renewed_before_it_runs_out_is_not_granted_again() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;
    granted_to(&granted(&world).await, "bobbin.example", &[&hidden]);

    world.advance(DAY);
    cover(&world, &hidden);
    sweep(&world, &mut last).await;
    assert!(
        granted(&world).await.is_empty(),
        "a renewal was granted again"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lease_after_a_lapse_is_granted_again() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;
    granted_to(&granted(&world).await, "bobbin.example", &[&hidden]);

    world.advance(TTL);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);

    cover(&world, &hidden);
    sweep(&world, &mut last).await;
    granted_to(&granted(&world).await, "bobbin.example", &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_grant_is_not_sent_again_after_a_restart() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    sweep(&world, &mut SweepMemory::default()).await;
    granted_to(&granted(&world).await, "bobbin.example", &[&hidden]);

    sweep(&world, &mut SweepMemory::default()).await;
    assert!(
        granted(&world).await.is_empty(),
        "a restart sent the grant again"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn each_indexer_hears_only_the_grant_of_its_own_lease() {
    let world = world_with(&[&bobbin(), &deliberi()]);
    let hidden = private_repo(&world, "hidden");
    let deliberi = knot_types::ServiceDid::new(deliberi().as_str()).unwrap();
    world
        .state
        .index
        .refresh_lease(&hidden, &deliberi, world.state.now());
    sweep(&world, &mut SweepMemory::default()).await;
    granted_to(&granted(&world).await, "deliberi.example", &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_grant_to_a_down_indexer_is_retried_on_the_next_sweep() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let world = world_with(&[&bobbin, &deliberi]);
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    world.set_host_down("deliberi.example", true);

    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;
    granted_to(&world.sent(), "bobbin.example", &[&hidden]);
    assert_eq!(
        stored_pairs(&world),
        vec![(hidden.to_string(), bobbin.to_string())]
    );

    world.set_host_down("deliberi.example", false);
    sweep(&world, &mut last).await;
    granted_to(&world.sent(), "deliberi.example", &[&hidden]);
    assert_eq!(
        stored_pairs(&world),
        vec![
            (hidden.to_string(), bobbin.to_string()),
            (hidden.to_string(), deliberi.to_string()),
        ]
    );
}

async fn refresh(world: &World, repo: &RepoDid) {
    let audience = ServiceDid::new(repo.as_str()).unwrap();
    let input = serde_json::json!({ "repo": repo });
    let (status, answer) = post_as(world, &nsid(REFRESH), &owner(), &audience, input).await;
    assert_eq!(status, http::StatusCode::OK, "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lease_granted_by_a_refresh_is_sent_without_waiting_for_a_sweep() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    refresh(&world, &hidden).await;
    granted_to(&granted(&world).await, "bobbin.example", &[&hidden]);

    sweep(&world, &mut SweepMemory::default()).await;
    assert!(granted(&world).await.is_empty(), "the sweep sent it again");
    assert_eq!(
        stored_pairs(&world),
        vec![(hidden.to_string(), bobbin().to_string())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refresh_that_renews_a_live_lease_sends_no_grant() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    refresh(&world, &hidden).await;
    granted_to(&granted(&world).await, "bobbin.example", &[&hidden]);

    refresh(&world, &hidden).await;
    assert!(granted(&world).await.is_empty(), "a renewal was granted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_grant_from_a_refresh_that_failed_is_sent_by_the_next_sweep() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    world.set_host_down("bobbin.example", true);
    refresh(&world, &hidden).await;
    settled(&world, 1).await;
    assert!(world.sent().is_empty(), "bobbin is down");

    world.set_host_down("bobbin.example", false);
    sweep(&world, &mut SweepMemory::default()).await;
    granted_to(&world.sent(), "bobbin.example", &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_grant_from_a_refresh_just_before_a_restart_still_lapses() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    refresh(&world, &hidden).await;
    granted_to(&granted(&world).await, "bobbin.example", &[&hidden]);

    let world = world.restarted().await;
    world.advance(TTL);
    sweep(&world, &mut SweepMemory::default()).await;

    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapse_to_a_down_indexer_is_retried_on_the_next_sweep() {
    let world = lapse_world();
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;
    world.sent();

    world.advance(TTL);
    world.set_host_down("bobbin.example", true);
    sweep(&world, &mut last).await;
    assert!(world.sent().is_empty(), "bobbin is down");
    assert_eq!(stored_covered(&world), vec![hidden.to_string()]);

    world.set_host_down("bobbin.example", false);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&world.sent(), &[&hidden]);
    assert_eq!(stored_covered(&world), Vec::<String>::new());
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

#[tokio::test(flavor = "multi_thread")]
async fn every_listed_indexer_hears_its_own_lapse_and_the_covered_set_empties() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let world = world_with(&[&bobbin, &deliberi]);
    let hidden = private_repo(&world, "hidden");
    cover(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;
    assert_eq!(
        stored_pairs(&world),
        vec![
            (hidden.to_string(), bobbin.to_string()),
            (hidden.to_string(), deliberi.to_string()),
        ]
    );

    world.advance(TTL);
    sweep(&world, &mut last).await;

    let mut heard: Vec<String> = fence(&world)
        .await
        .into_iter()
        .inspect(|sent| assert_eq!(sent.body, lapse(&[&hidden])))
        .map(|sent| sent.url.to_string())
        .collect();
    heard.sort();
    assert_eq!(
        heard,
        [
            endpoint(LAPSED, "bobbin.example"),
            endpoint(LAPSED, "deliberi.example")
        ]
    );
    assert_eq!(stored_covered(&world), Vec::<String>::new());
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

    world.advance(TTL);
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
    let world = lapse_world();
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
    let world = lapse_world();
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
    let world = lapse_world();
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

    world.advance(TTL);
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
    let world = lapse_world();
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
    let world = lapse_world();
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

    world.advance(TTL);
    sweep(&world, &mut SweepMemory::default()).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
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
    let world = world_with(&[&bobbin]);
    let hidden = private_repo(&world, "hidden");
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
