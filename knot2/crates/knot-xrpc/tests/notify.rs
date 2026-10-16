mod common;

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jacquard_common::types::tid::Tid;
use k256::ecdsa::signature::Verifier;
use knot_git::{RefUpdate, Repo};
use knot_types::{
    AccountDid, Did, RecordRkey, RefName, RepoDid, RepoName, RepoRkey, Syncers, UnixSeconds,
    Visibility,
};

use common::{Sent, World, declared, nsid, owner, post_authed};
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

fn squid() -> AccountDid {
    AccountDid::new("did:plc:squid").unwrap()
}

// every syncer publishes its endpoint at https://<host>, like did:web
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

// for asserting nothing got sent, there's no signal to wait on
async fn quiet(world: &World) {
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(world.sent().is_empty(), "a notification went out");
}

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
    let hidden = repo(&world, "hidden", Visibility::Private);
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
    let hidden = repo(&world, "hidden", Visibility::Private);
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
async fn a_write_with_no_covering_lease_is_not_sent() {
    let bobbin = bobbin();
    let world = world_with(&[(&bobbin, &[WRITE])]);
    let hidden = repo(&world, "hidden", Visibility::Private);

    write(&world, &hidden, &["reef"], 1_000);
    settled(&world, 1).await;

    quiet(&world).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_public_repo_write_is_not_sent() {
    let bobbin = bobbin();
    let world = world_with(&[(&bobbin, &[WRITE])]);
    let open = repo(&world, "open", Visibility::Public);
    covered_owner(&world);

    write(&world, &open, &["reef"], 1_000);

    quiet(&world).await;
    assert_eq!(world.state.notify.settled(), 0, "nothing was even queued");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_nobody_listens_for_is_not_sent() {
    let deliberi = deliberi();
    let world = world_with(&[(&deliberi, &[DESCRIBE])]);
    let hidden = repo(&world, "hidden", Visibility::Private);
    covered_owner(&world);

    write(&world, &hidden, &["reef"], 1_000);

    quiet(&world).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_syncer_without_an_endpoint_entry_is_skipped() {
    let (bobbin, deliberi) = (bobbin(), deliberi());
    let declared = [&bobbin, &deliberi].map(|did| declared(did.as_str(), &[WRITE]));
    let world = World::declaring_administered(Syncers::new(declared.to_vec()).unwrap());
    world.publish_service(&bobbin, "#tangled_syncer", "https://bobbin.example");
    let hidden = repo(&world, "hidden", Visibility::Private);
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
    let hidden = repo(&world, "hidden", Visibility::Private);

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
    let open = repo(&world, "open", Visibility::Public);

    delete(&world, &open).await;

    quiet(&world).await;
}

fn lease_for_a_collaborator(world: &World, hidden: &RepoDid) {
    world.add_collaborator(hidden, &squid(), &owner(), UnixSeconds::new(1_000));
    world.state.index.renew_lease(&squid(), world.state.now());
}

async fn sweep(world: &World, memory: &mut SweepMemory) {
    knot_xrpc::notify::sweep(&world.state, memory).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapsed_lease_is_reported_once() {
    let bobbin = bobbin();
    let world = world_with(&[(&bobbin, &[LAPSED])]);
    let hidden = repo(&world, "hidden", Visibility::Private);
    lease_for_a_collaborator(&world, &hidden);
    let mut last = SweepMemory::default();

    sweep(&world, &mut last).await;
    quiet(&world).await;

    world.remove_collaborator(&hidden, &squid(), UnixSeconds::new(2_000));
    sweep(&world, &mut last).await;
    settled(&world, 1).await;
    let sent = world.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url.as_str(), endpoint(LAPSED, "bobbin.example"));
    assert_eq!(sent[0].body, serde_json::json!({ "spaces": [hidden] }));

    sweep(&world, &mut last).await;
    quiet(&world).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapse_while_the_knot_was_down_is_still_reported() {
    let bobbin = bobbin();
    let world = world_with(&[(&bobbin, &[LAPSED])]);
    let hidden = repo(&world, "hidden", Visibility::Private);
    lease_for_a_collaborator(&world, &hidden);
    sweep(&world, &mut SweepMemory::default()).await;

    world.remove_collaborator(&hidden, &squid(), UnixSeconds::new(2_000));
    sweep(&world, &mut SweepMemory::default()).await;
    settled(&world, 1).await;

    assert_eq!(
        world.sent()[0].body,
        serde_json::json!({ "spaces": [hidden] })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_repo_is_not_reported_as_lapsed() {
    let bobbin = bobbin();
    let world = world_with(&[(&bobbin, &[DELETED, LAPSED])]);
    let hidden = repo(&world, "hidden", Visibility::Private);
    lease_for_a_collaborator(&world, &hidden);
    let mut last = SweepMemory::default();
    sweep(&world, &mut last).await;

    delete(&world, &hidden).await;
    settled(&world, 1).await;
    sweep(&world, &mut last).await;

    let sent = world.sent();
    assert_eq!(sent.len(), 1, "{} sends", sent.len());
    assert_eq!(sent[0].url.as_str(), endpoint(DELETED, "bobbin.example"));
}

const COVERED_REF: &str = "refs/knot/notify-covered";

fn covered_ref() -> RefName {
    RefName::new(COVERED_REF).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_stored_set_is_kept_and_a_later_read_still_reports_the_lapse() {
    let bobbin = bobbin();
    let world = world_with(&[(&bobbin, &[LAPSED])]);
    let hidden = repo(&world, "hidden", Visibility::Private);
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
    quiet(&world).await;
    assert_eq!(meta.find_ref(&covered_ref()).unwrap(), Some(junk));

    meta.update_ref(&RefUpdate::Update {
        name: covered_ref(),
        old: junk,
        new: good,
    })
    .unwrap();
    sweep(&world, &mut memory).await;
    settled(&world, 1).await;
    assert_eq!(
        world.sent()[0].body,
        serde_json::json!({ "spaces": [hidden] })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_write_is_retried_on_the_next_sweep() {
    let bobbin = bobbin();
    let world = world_with(&[(&bobbin, &[LAPSED])]);
    let hidden = repo(&world, "hidden", Visibility::Private);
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
    settled(&world, 1).await;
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
    let hidden = repo(&world, "hidden", Visibility::Private);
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
