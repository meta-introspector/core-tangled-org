mod common;

use common::{World, get_json, nsid, owner, post_as, post_authed};
use knot_index::Resolved;
use knot_types::{ContributionPolicy, RepoDid, ServiceDid, UnixSeconds};

async fn create_repo(world: &World, name: &str) -> RepoDid {
    let (status, created) = post_authed(
        world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        serde_json::json!({ "name": name, "defaultBranch": "main" }),
    )
    .await;
    assert_eq!(status, http::StatusCode::OK, "create failed: {created}");
    RepoDid::new(created["did"].as_str().unwrap()).unwrap()
}

fn reconciled_policy(world: &World, did: &RepoDid) -> ContributionPolicy {
    match world.state.index.contribution_policy(did) {
        Resolved::Ready(Some(row)) => row.policy(),
        Resolved::Ready(None) => panic!("registry row for {did} went missing"),
        Resolved::Warming => panic!("registry projection is still warming after boot"),
    }
}

#[tokio::test]
async fn drifted_registry_rows_reopen_to_manifest_policy_at_boot() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let did = create_repo(&world, "anemone").await;

    world.set_policy(&did, ContributionPolicy::Collaborators);
    let state = std::sync::Arc::clone(&world.state);
    let failed =
        tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&state))
            .await
            .unwrap();
    assert_eq!(failed, 0, "boot pass reconciles state");

    assert_eq!(
        reconciled_policy(&world, &did),
        ContributionPolicy::Anyone,
        "manifests that never narrowed reopen registry rows that wandered"
    );
}

#[tokio::test]
async fn deliberate_narrowing_in_manifests_survives_boot_reconcile() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let did = create_repo(&world, "conch").await;

    let live = get_json(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={did}&collection=org.tangled.repo.manifest&rkey=self"
        ),
    )
    .await;
    let mut record = live["value"].clone();
    record["contributionPolicy"] = serde_json::json!("members");
    let (status, body) = post_as(
        &world,
        &nsid("com.atproto.repo.putRecord"),
        &owner(),
        &ServiceDid::new(did.as_str()).unwrap(),
        serde_json::json!({
            "repo": did,
            "collection": "org.tangled.repo.manifest",
            "rkey": "self",
            "record": record,
            "swapRecord": live["cid"],
        }),
    )
    .await;
    assert_eq!(
        status,
        http::StatusCode::OK,
        "owners narrow repos through their manifests: {body}"
    );

    world.set_policy(&did, ContributionPolicy::Collaborators);
    let state = std::sync::Arc::clone(&world.state);
    let failed =
        tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&state))
            .await
            .unwrap();
    assert_eq!(failed, 0, "boot pass reconciles state");

    assert_eq!(
        reconciled_policy(&world, &did),
        ContributionPolicy::Members,
        "boot pass takes manifest's word for it and keeps owner's narrowing"
    );
}
