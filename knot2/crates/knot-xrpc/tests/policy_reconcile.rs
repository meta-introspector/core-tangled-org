mod common;

use common::{
    World, bearer_headers, get_with_headers, knot_service_did, nsid, owner, post_as, post_authed,
};
use knot_index::Resolved;
use knot_types::{ContributionPolicy, RepoDid, ServiceDid, UnixSeconds};

async fn create_repo(world: &World, name: &str) -> RepoDid {
    create(world, name, false).await
}

async fn create(world: &World, name: &str, private: bool) -> RepoDid {
    let (status, created) = post_authed(
        world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        serde_json::json!({ "name": name, "defaultBranch": "main", "private": private }),
    )
    .await;
    assert_eq!(status, http::StatusCode::OK, "create failed: {created}");
    RepoDid::new(created["did"].as_str().unwrap()).unwrap()
}

async fn declare(
    world: &World,
    did: &RepoDid,
    policy: &str,
) -> (http::StatusCode, serde_json::Value) {
    let headers = bearer_headers(
        &nsid("com.atproto.repo.getRecord"),
        &owner(),
        &knot_service_did(),
    );
    let path = format!(
        "/xrpc/com.atproto.repo.getRecord?repo={did}&collection=org.tangled.repo.manifest&rkey=self"
    );
    let (_, _, body) = get_with_headers(world, &path, headers).await;
    let live: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let mut record = live["value"].clone();
    record["contributionPolicy"] = serde_json::json!(policy);
    post_as(
        world,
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
    .await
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
    let mut repos = Vec::new();
    for name in ["anemone", "limpet", "whelk"] {
        let repo = create_repo(&world, name).await;
        world.set_policy(&repo, ContributionPolicy::Collaborators);
        repos.push(repo);
    }
    let state = std::sync::Arc::clone(&world.state);
    let (failed, recoveries) = tokio::task::spawn_blocking(move || {
        knot_cob::instrument::append_recoveries::measure(|| {
            knot_xrpc::materialize::enable_surfaces(&state)
        })
    })
    .await
    .unwrap();
    assert_eq!(failed, 0, "boot pass reconciles state");
    for repo in &repos {
        assert_eq!(
            reconciled_policy(&world, repo),
            ContributionPolicy::Anyone,
            "manifests that never narrowed reopen registry rows that wandered"
        );
    }
    assert_eq!(
        recoveries.get(),
        1,
        "one registry recovery for {} changes",
        repos.len()
    );
}

#[tokio::test]
async fn deliberate_narrowing_in_manifests_survives_boot_reconcile() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let did = create_repo(&world, "conch").await;

    let (status, body) = declare(&world, &did, "members").await;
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

#[tokio::test]
async fn a_private_repos_row_follows_its_manifest_at_boot_like_a_public_ones() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let did = create(&world, "vault", true).await;
    let (status, body) = declare(&world, &did, "anyone").await;
    assert_eq!(status, http::StatusCode::OK, "{body}");
    world.set_policy(&did, ContributionPolicy::Collaborators);

    let state = std::sync::Arc::clone(&world.state);
    let failed =
        tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&state))
            .await
            .unwrap();
    assert_eq!(failed, 0, "boot pass reconciles state");
    assert_eq!(reconciled_policy(&world, &did), ContributionPolicy::Anyone);
}

#[tokio::test]
async fn a_live_registry_write_is_visible_to_the_pass_writer() {
    use knot_cob::{CheckpointedWriter, CobHome, CobStore};
    use knot_cobs::{Policy, RepoRegistryCob, set_repo_policy};
    use knot_types::OwnerDid;

    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let did = create_repo(&world, "anemone").await;
    let meta = world.state.repos.open_meta(&world.state.knot_did).unwrap();
    let store = CobStore::new(&meta);
    let home = CobHome::from(&world.state.knot_did);
    let object = store.list::<RepoRegistryCob>().unwrap()[0];
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    let write = |policy, writer: &mut CheckpointedWriter<RepoRegistryCob>| {
        set_repo_policy(
            &store,
            &home,
            object,
            Policy {
                owner: OwnerDid::from(owner()),
                repo: did.clone(),
                policy,
            },
            &signer,
            world.state.now(),
            Some(writer),
        )
        .unwrap()
    };
    let mut writer = CheckpointedWriter::default();
    assert!(write(ContributionPolicy::Members, &mut writer).is_some());
    world.set_policy(&did, ContributionPolicy::Collaborators);
    let (appended, recoveries) = knot_cob::instrument::append_recoveries::measure(|| {
        write(ContributionPolicy::Collaborators, &mut writer)
    });
    assert!(
        appended.is_none(),
        "the live writer already set that policy"
    );
    assert_eq!(recoveries.get(), 1, "the live write moved the tip");
}
