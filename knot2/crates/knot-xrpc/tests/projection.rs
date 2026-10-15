mod common;

use std::collections::BTreeMap;

use common::{
    World, commit_file, create_patch, create_ticket, get_json, http_push, nsid, owner, post_as,
    post_authed, serve_pushes, sh_git, ticket_collection,
};
use knot_index::Resolved;
use knot_record::chain;
use knot_record::git_refs;
use knot_record::grant::{self, GrantCollection};
use knot_types::{AccountDid, MstKey, Oid, RepoDid, ServiceDid, UnixSeconds};

async fn assert_projection(world: &World, did: &RepoDid) {
    let git = world.layout.open(did).unwrap();
    let leaves = chain::leaves(&git).await.unwrap();

    world
        .state
        .social
        .of(&knot_acl::ReadGrant::internal(did.clone()))
        .refresh()
        .unwrap();
    let entries = match world
        .state
        .social
        .of(&knot_acl::ReadGrant::internal(did.clone()))
        .entries()
    {
        Resolved::Ready(entries) => entries,
        Resolved::Warming => panic!("social projection must be ready"),
    };
    let mut desired: BTreeMap<MstKey, cid::Cid> = BTreeMap::new();
    for entry in &entries {
        if let Some(serving) = entry.state.serving() {
            desired.insert(entry.address.mst_key(), serving.cid());
        }
    }

    for (key, body) in git_refs::desired_record(&git).unwrap() {
        desired.insert(key, body.cid().cid());
    }

    world.state.index.refresh_collaborators(did).unwrap();
    let collaborators = match world.state.index.collaborator_entries(did) {
        Resolved::Ready(entries) => entries,
        Resolved::Warming => panic!("collaborator projection must be ready"),
    };
    for (subject, entry) in &collaborators {
        let key = grant::record_key(subject, GrantCollection::Collaborator).unwrap();
        let bodies = grant::bodies([(subject, entry.created_at)], GrantCollection::Collaborator);
        desired.insert(key.clone(), bodies[&key].cid().cid());
    }

    assert_eq!(leaves, desired, "MST projection mismatch for {did}");
}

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

async fn push_main(world: &World, did: &RepoDid, work: &std::path::Path) {
    let addr = serve_pushes(world).await;
    let (ok, detail) = http_push(work, addr, did, &owner(), &["main"]).await;
    assert!(ok, "push failed: {detail}");
}

#[tokio::test]
async fn the_full_lifecycle_keeps_the_mst_projection_exact() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));

    let did = create_repo(&world, "anemone").await;
    assert_projection(&world, &did).await;

    let work = tempfile::tempdir().unwrap();
    sh_git(work.path(), &["init", "-q", "-b", "main"]);
    commit_file(
        work.path(),
        "README.md",
        b"# anemone\n",
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    push_main(&world, &did, work.path()).await;
    assert_projection(&world, &did).await;

    let main_sha = Oid::from_hex(&sh_git(work.path(), &["rev-parse", "HEAD"])).unwrap();
    let refs = get_json(
        &world,
        &format!(
            "/xrpc/org.tangled.git.listRefs?repo={}",
            common::percent_encode(did.as_str())
        ),
    )
    .await;
    assert_eq!(
        refs["refs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["ref"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["refs/heads/main"],
        "the read surface lists the pushed branch"
    );

    let (ticket, ticket_cid) = create_ticket(&world, &did, "kelp", "a forest").await;
    assert_projection(&world, &did).await;

    sh_git(work.path(), &["checkout", "-q", "-b", "feature"]);
    commit_file(
        work.path(),
        "src/lib.rs",
        b"pub fn reef() {}\n",
        "add reef",
        "2026-06-01T12:31:00+02:00",
    );
    let feature_sha = Oid::from_hex(&sh_git(work.path(), &["rev-parse", "HEAD"])).unwrap();
    let addr = serve_pushes(&world).await;
    let (ok, detail) = http_push(work.path(), addr, &did, &owner(), &["feature"]).await;
    assert!(ok, "feature push failed: {detail}");
    assert_projection(&world, &did).await;

    create_patch(&world, &did, &ticket, &main_sha, &feature_sha).await;
    assert_projection(&world, &did).await;

    let collection = ticket_collection();
    let (status, completed) = post_as(
        &world,
        &nsid("com.atproto.repo.putRecord"),
        &owner(),
        &ServiceDid::new(did.as_str()).unwrap(),
        serde_json::json!({
            "repo": did,
            "collection": &collection,
            "rkey": ticket,
            "swapRecord": ticket_cid.to_string(),
            "record": {
                "$type": &collection,
                "repo": did,
                "title": "kelp",
                "body": "a forest",
                "state": "completed",
                "createdAt": "2026-09-11T00:00:00Z"
            }
        }),
    )
    .await;
    assert_eq!(
        status,
        http::StatusCode::OK,
        "completing failed: {completed}"
    );
    assert_projection(&world, &did).await;

    let (status, deleted) = post_authed(
        &world,
        &nsid("org.tangled.git.deleteBranch"),
        &owner(),
        serde_json::json!({ "repo": did, "branch": "feature" }),
    )
    .await;
    assert_eq!(
        status,
        http::StatusCode::OK,
        "deleteBranch failed: {deleted}"
    );
    assert_projection(&world, &did).await;

    let refs = get_json(
        &world,
        &format!(
            "/xrpc/org.tangled.git.listRefs?repo={}",
            common::percent_encode(did.as_str())
        ),
    )
    .await;
    assert_eq!(
        refs["refs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["ref"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["refs/heads/main"],
        "the deleted branch is gone from the read surface"
    );

    let collaborator = AccountDid::new("did:plc:limpet").unwrap();
    let (status, offered) = post_as(
        &world,
        &nsid("com.atproto.repo.createRecord"),
        &owner(),
        &ServiceDid::new(did.as_str()).unwrap(),
        common::grant_body(
            &did,
            &GrantCollection::Collaborator.records(),
            &collaborator,
            "2026-09-11T00:00:00Z",
        ),
    )
    .await;
    assert_eq!(status, http::StatusCode::OK, "offer failed: {offered}");
    assert_projection(&world, &did).await;

    let (status, revoked) = post_as(
        &world,
        &nsid("com.atproto.repo.deleteRecord"),
        &owner(),
        &ServiceDid::new(did.as_str()).unwrap(),
        common::grant_delete_body(
            &did,
            &GrantCollection::Collaborator.records(),
            &collaborator,
        ),
    )
    .await;
    assert_eq!(status, http::StatusCode::OK, "revoke failed: {revoked}");
    assert_projection(&world, &did).await;
}

#[tokio::test]
async fn branch_churn_keeps_the_refs_record_exact() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));

    let did = create_repo(&world, "coral").await;
    let work = tempfile::tempdir().unwrap();
    sh_git(work.path(), &["init", "-q", "-b", "main"]);
    commit_file(
        work.path(),
        "README.md",
        b"# coral\n",
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    push_main(&world, &did, work.path()).await;
    assert_projection(&world, &did).await;

    let addr = serve_pushes(&world).await;
    for branch in ["one", "two", "three"] {
        sh_git(work.path(), &["branch", branch, "main"]);
        let (ok, detail) = http_push(work.path(), addr, &did, &owner(), &[branch]).await;
        assert!(ok, "push {branch} failed: {detail}");
        assert_projection(&world, &did).await;
    }

    sh_git(work.path(), &["tag", "v1", "main"]);
    let (ok, detail) = http_push(work.path(), addr, &did, &owner(), &["v1"]).await;
    assert!(ok, "tag push failed: {detail}");
    assert_projection(&world, &did).await;

    let (status, deleted) = post_authed(
        &world,
        &nsid("org.tangled.git.deleteBranch"),
        &owner(),
        serde_json::json!({ "repo": did, "branch": "two" }),
    )
    .await;
    assert_eq!(
        status,
        http::StatusCode::OK,
        "deleteBranch failed: {deleted}"
    );
    assert_projection(&world, &did).await;

    let refs = get_json(
        &world,
        &format!(
            "/xrpc/org.tangled.git.listRefs?repo={}",
            common::percent_encode(did.as_str())
        ),
    )
    .await;
    let listed = refs["refs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["ref"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        listed,
        [
            "refs/heads/main",
            "refs/heads/one",
            "refs/heads/three",
            "refs/tags/v1"
        ],
        "the read surface lists exactly the live refs"
    );
}

#[tokio::test]
async fn keep_refs_stay_out_of_the_read_surface_and_the_projection() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));

    let did = create_repo(&world, "kelp").await;
    let work = tempfile::tempdir().unwrap();
    sh_git(work.path(), &["init", "-q", "-b", "main"]);
    commit_file(
        work.path(),
        "README.md",
        b"# kelp\n",
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    push_main(&world, &did, work.path()).await;

    let main_sha = Oid::from_hex(&sh_git(work.path(), &["rev-parse", "HEAD"])).unwrap();
    sh_git(work.path(), &["checkout", "-q", "-b", "feature"]);
    commit_file(
        work.path(),
        "src/lib.rs",
        b"pub fn kelp() {}\n",
        "add kelp",
        "2026-06-01T12:31:00+02:00",
    );
    let feature_sha = Oid::from_hex(&sh_git(work.path(), &["rev-parse", "HEAD"])).unwrap();
    let addr = serve_pushes(&world).await;
    let (ok, detail) = http_push(work.path(), addr, &did, &owner(), &["feature"]).await;
    assert!(ok, "feature push failed: {detail}");

    let (ticket, _) = create_ticket(&world, &did, "kelp", "a forest").await;
    let (_patch, _) = create_patch(&world, &did, &ticket, &main_sha, &feature_sha).await;

    let refs = get_json(
        &world,
        &format!(
            "/xrpc/org.tangled.git.listRefs?repo={}",
            common::percent_encode(did.as_str())
        ),
    )
    .await;
    let listed = refs["refs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["ref"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        listed,
        ["refs/heads/feature", "refs/heads/main"],
        "the keep refs the patch wrote stay out of listRefs"
    );
    assert_projection(&world, &did).await;

    let bare = world.layout.repo_path(&did).unwrap();
    let keep = sh_git(
        &bare,
        &["for-each-ref", "--format=%(refname)", "refs/tngl/keep"],
    );
    assert!(
        !keep.is_empty(),
        "the patch wrote keep refs into the bare repo"
    );
}
