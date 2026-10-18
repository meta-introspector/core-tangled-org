mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jacquard_common::types::tid::Tid;
use k256::ecdsa::signature::Verifier;
use knot_git::{RefUpdate, Repo};
use knot_index::LeaseTtl;
use knot_types::{Did, RecordRkey, RefName, RepoDid, Syncers, UnixSeconds, Visibility};

use common::{Sent, World, declared, fencer, kelp, nsid, owner, post_authed, squid};
use knot_xrpc::notify::SweepMemory;

const WRITE: &str = "org.tangled.space.notifyWrite";
const DELETED: &str = "org.tangled.space.notifySpaceDeleted";
const LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
const DESCRIBE: &str = "com.atproto.repo.describeRepo";

fn bobbin() -> Did {
    Did::new_owned("did:web:bobbin.example").unwrap()
}

fn deliberi() -> Did {
    Did::new_owned("did:web:deliberi.example").unwrap()
}

fn world_with(syncers: &[(&Did, &[&str])]) -> World {
    let declared = syncers
        .iter()
        .map(|(did, lxm)| declared(did.as_str(), lxm))
        .collect();
    let world = World::declaring_administered(Syncers::new(declared).unwrap());
    for (did, _) in syncers {
        let host = did.as_str().strip_prefix("did:web:").unwrap();
        world.publish_service(did, "#tangled_syncer", &format!("https://{host}"));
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

// notices go through one dispatcher and a queue per syncer so once the fence's notice reached
// everyone anything queued before it was either sent or never will be
async fn heard_until(world: &World, method: &str, is_fence: impl Fn(&Sent) -> bool) -> Vec<Sent> {
    let listeners = world
        .state
        .syncers
        .iter()
        .filter(|syncer| syncer.allows(&nsid(method)))
        .count();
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
    .expect("the fence reaches every syncer that listens for it");
    heard.retain(|sent| !is_fence(sent));
    heard
}

fn fence_repo(world: &World) -> RepoDid {
    let name = format!("fence{}", FENCES.fetch_add(1, Ordering::SeqCst));
    world.fixture_repo(&name, Visibility::Private)
}

// not the owner because an owner request would renew their lease and cover the repos under test
async fn fence(world: &World) -> Vec<Sent> {
    let repo = fence_repo(world);
    world.add_collaborator(&repo, &fencer(), &owner(), UnixSeconds::new(1_000));
    world.state.index.renew_lease(&fencer(), world.state.now());
    write(world, &repo, &["fence"], 1_000);
    let mut heard = heard_until(world, WRITE, |sent| sent.body["space"] == repo.as_str()).await;
    // the fencer's lease expires along with everyone else's and fence repos lapsing isn't news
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

// for worlds where nobody listens for writes
async fn deletion_fence(world: &World) -> Vec<Sent> {
    let repo = fence_repo(world);
    delete(world, &repo).await;
    heard_until(world, DELETED, |sent| {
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

fn covered_owner(world: &World) {
    world.state.index.renew_lease(&owner(), world.state.now());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_write_goes_to_a_covered_syncer_that_lists_the_nsid() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let world = world_with(&[(&bobbin, &[WRITE]), (&deliberi, &[DESCRIBE])]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    covered_owner(&world);

    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, 1).await;

    let sent = world.sent();
    assert_eq!(
        sent.len(),
        1,
        "only the syncer that lists the nsid hears it"
    );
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
    let world = world_with(&[(&bobbin, &[WRITE])]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    covered_owner(&world);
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
    let world = world_with(&[(&bobbin, &[WRITE, DELETED])]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);

    write(&world, &hidden, &["reef"], 1_000);
    assert!(
        fence(&world).await.is_empty(),
        "an uncovered write went out"
    );

    covered_owner(&world);
    write(&world, &hidden, &["reef", "tide"], 2_000);
    let heard = fence(&world).await;
    assert_eq!(heard.len(), 1, "only the write made under a lease goes out");
    let ops = heard[0].body["ops"].as_array().unwrap();
    assert!(ops.iter().any(|op| op["rkey"] == "tide"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_public_repo_write_is_not_sent() {
    let bobbin = bobbin();
    let world = world_with(&[(&bobbin, &[WRITE, DELETED])]);
    let open = world.fixture_repo("open", Visibility::Public);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    covered_owner(&world);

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
async fn a_write_nobody_listens_for_is_not_sent() {
    let deliberi = deliberi();
    let world = world_with(&[(&deliberi, &[DESCRIBE, DELETED])]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    covered_owner(&world);

    write(&world, &hidden, &["reef"], 1_000);

    assert!(
        deletion_fence(&world).await.is_empty(),
        "a write nobody listens for went out"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_syncer_without_an_endpoint_entry_is_skipped() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let declared = [&bobbin, &deliberi].map(|did| declared(did.as_str(), &[WRITE]));
    let world = World::declaring_administered(Syncers::new(declared.to_vec()).unwrap());
    world.publish_service(&bobbin, "#tangled_syncer", "https://bobbin.example");
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    covered_owner(&world);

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
async fn deleting_a_private_repo_sends_space_deleted_without_asking_for_a_lease() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let world = world_with(&[(&bobbin, &[DELETED]), (&deliberi, &[WRITE])]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);

    delete(&world, &hidden).await;
    settled(&world, 1).await;

    let sent = world.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url.as_str(), endpoint(DELETED, "bobbin.example"));
    assert_eq!(sent[0].body, serde_json::json!({ "space": hidden }));
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_public_repo_notifies_no_syncer() {
    let bobbin = bobbin();
    let world = world_with(&[(&bobbin, &[DELETED])]);
    let open = world.fixture_repo("open", Visibility::Public);

    delete(&world, &open).await;

    assert!(
        deletion_fence(&world).await.is_empty(),
        "a public repo's deletion went out"
    );
}

fn lease_for_a_collaborator(world: &World, hidden: &RepoDid) {
    world.add_collaborator(hidden, &squid(), &owner(), UnixSeconds::new(1_000));
    world.state.index.renew_lease(&squid(), world.state.now());
}

async fn sweep(world: &World, memory: &mut SweepMemory) {
    knot_xrpc::notify::sweep(&world.state, memory).await;
}

fn lapse_world() -> World {
    world_with(&[(&bobbin(), &[LAPSED, WRITE, DELETED])])
}

fn lapsed_to_bobbin(heard: &[Sent], repos: &[&RepoDid]) {
    assert_eq!(bodies(heard), vec![lapse(repos)]);
    assert_eq!(heard[0].url.as_str(), endpoint(LAPSED, "bobbin.example"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapsed_lease_is_reported_once() {
    let world = lapse_world();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    lease_for_a_collaborator(&world, &hidden);
    let mut last = SweepMemory::default();

    sweep(&world, &mut last).await;
    assert!(fence(&world).await.is_empty(), "nothing lapsed yet");

    world.remove_collaborator(&hidden, &squid(), UnixSeconds::new(2_000));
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
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    lease_for_a_collaborator(&world, &hidden);
    sweep(&world, &mut SweepMemory::default()).await;

    world.remove_collaborator(&hidden, &squid(), UnixSeconds::new(2_000));
    sweep(&world, &mut SweepMemory::default()).await;

    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_repo_is_not_reported_as_lapsed() {
    let world = lapse_world();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    lease_for_a_collaborator(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    delete(&world, &hidden).await;
    sweep(&world, &mut last).await;

    let heard = fence(&world).await;
    assert_eq!(bodies(&heard), vec![serde_json::json!({ "space": hidden })]);
    assert_eq!(heard[0].url.as_str(), endpoint(DELETED, "bobbin.example"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lease_that_runs_out_is_reported_when_the_clock_passes_its_expiry() {
    let world = lapse_world();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    covered_owner(&world);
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
async fn no_lapse_is_reported_while_another_member_still_covers_the_repo() {
    let world = lapse_world();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    covered_owner(&world);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    world.advance(DAY);
    lease_for_a_collaborator(&world, &hidden);
    sweep(&world, &mut last).await;

    world.advance(TTL - DAY);
    sweep(&world, &mut last).await;
    assert!(
        fence(&world).await.is_empty(),
        "the owner's lease ran out but the collaborator's is live"
    );

    world.advance(DAY - Duration::from_secs(1));
    sweep(&world, &mut last).await;
    assert!(fence(&world).await.is_empty(), "reported a second early");

    world.advance(Duration::from_secs(1));
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lease_renewed_before_it_runs_out_is_not_reported() {
    let world = lapse_world();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    covered_owner(&world);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    world.advance(2 * DAY);
    covered_owner(&world);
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
async fn blocking_the_only_leaseholder_reports_the_lapse_of_just_their_repos() {
    let world = lapse_world();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let other = world.fixture_repo("other", Visibility::Private);
    lease_for_a_collaborator(&world, &hidden);
    world.add_collaborator(&other, &kelp(), &owner(), UnixSeconds::new(1_000));
    world.state.index.renew_lease(&kelp(), world.state.now());
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    world.ban(&squid(), UnixSeconds::new(2_000));
    sweep(&world, &mut last).await;

    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapse_then_a_new_cover_then_another_lapse_is_reported_twice() {
    let world = lapse_world();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    covered_owner(&world);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    world.advance(TTL);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);

    covered_owner(&world);
    sweep(&world, &mut last).await;
    assert!(
        fence(&world).await.is_empty(),
        "a repo that is covered again lapsed"
    );

    world.advance(TTL);
    sweep(&world, &mut last).await;
    lapsed_to_bobbin(&fence(&world).await, &[&hidden]);
}

fn stored_covered(world: &World) -> Vec<String> {
    let meta = Repo::open(&world.state.meta_path).unwrap();
    let oid = meta
        .find_ref(&covered_ref())
        .unwrap()
        .expect("a stored covered set");
    let blob = meta.git().find_object(oid.object_id()).unwrap();
    let stored: Vec<String> = serde_json::from_slice(&blob.detach().data).unwrap();
    stored
        .into_iter()
        .filter(|repo| !repo.starts_with("did:plc:fence"))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_syncer_that_does_not_list_the_lapse_hears_nothing_but_the_covered_set_still_advances() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let world = world_with(&[
        (&bobbin, &[LAPSED, DELETED]),
        (&deliberi, &[WRITE, DELETED]),
    ]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    covered_owner(&world);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;
    assert_eq!(stored_covered(&world), vec![hidden.to_string()]);

    world.advance(TTL);
    sweep(&world, &mut last).await;

    let heard = fence(&world).await;
    lapsed_to_bobbin(&heard, &[&hidden]);
    assert_eq!(stored_covered(&world), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapse_nobody_listens_for_is_dropped_and_not_reported_again_later() {
    let deliberi = deliberi();
    let world = world_with(&[(&deliberi, &[WRITE])]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    covered_owner(&world);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    world.advance(TTL);
    sweep(&world, &mut last).await;
    assert!(
        fence(&world).await.is_empty(),
        "deliberi never listed the lapse"
    );
    assert_eq!(stored_covered(&world), Vec::<String>::new());

    covered_owner(&world);
    sweep(&world, &mut last).await;
    assert_eq!(stored_covered(&world), vec![hidden.to_string()]);
    assert!(fence(&world).await.is_empty());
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
    lease_for_a_collaborator(world, hidden);
    let mut memory = SweepMemory::default();
    sweep(world, &mut memory).await;
    assert_eq!(stored_covered(world), vec![hidden.to_string()]);

    world.remove_collaborator(hidden, &squid(), UnixSeconds::new(2_000));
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
    let hidden = world.fixture_repo("hidden", Visibility::Private);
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
    let hidden = world.fixture_repo("hidden", Visibility::Private);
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
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    lease_for_a_collaborator(&world, &hidden);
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

    world.remove_collaborator(&hidden, &squid(), UnixSeconds::new(2_000));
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
async fn a_failed_write_is_retried_on_the_next_sweep() {
    let world = lapse_world();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    lease_for_a_collaborator(&world, &hidden);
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

    world.remove_collaborator(&hidden, &squid(), UnixSeconds::new(2_000));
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
async fn the_notification_is_a_service_token_from_the_knot_to_the_syncer() {
    let bobbin = bobbin();
    let world = world_with(&[(&bobbin, &[DELETED])]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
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
