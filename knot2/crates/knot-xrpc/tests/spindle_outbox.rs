mod common;

use common::{
    World, commit_file, create_patch, create_ticket, http_push, nsid, owner, post_as, post_authed,
    serve_pushes, sh_git,
};
use knot_types::{Oid, RepoDid, ServiceDid, UnixSeconds};

const SPINDLE: &str = "did:web:spindle.test";

async fn create_repo_on_spindle(world: &World) -> RepoDid {
    let (status, created) = post_authed(
        world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        serde_json::json!({ "name": "anemone", "defaultBranch": "main", "spindle": SPINDLE }),
    )
    .await;
    assert_eq!(status, http::StatusCode::OK, "create failed: {created}");
    RepoDid::new(created["did"].as_str().unwrap()).unwrap()
}

fn queued_refs(world: &World) -> Vec<(String, Vec<String>)> {
    world
        .state
        .outbox
        .queued()
        .into_iter()
        .map(|(spindle, body)| {
            assert_eq!(spindle.as_str(), SPINDLE);
            let options = body["event"]["pushOptions"]
                .as_array()
                .map(|options| {
                    options
                        .iter()
                        .map(|option| option.as_str().unwrap().to_string())
                        .collect()
                })
                .unwrap_or_default();
            (body["event"]["ref"].as_str().unwrap().to_string(), options)
        })
        .collect()
}

async fn seeded() -> (World, RepoDid, tempfile::TempDir) {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let did = create_repo_on_spindle(&world).await;
    let work = tempfile::tempdir().unwrap();
    sh_git(work.path(), &["init", "-q", "-b", "main"]);
    commit_file(
        work.path(),
        "README.md",
        b"# anemone\n",
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    (world, did, work)
}

#[tokio::test]
async fn a_push_is_queued_for_the_spindle_even_when_it_asks_to_skip_ci() {
    let (world, did, work) = seeded().await;
    let addr = serve_pushes(&world).await;

    let (ok, detail) = http_push(work.path(), addr, &did, &owner(), &["main"]).await;
    assert!(ok, "push failed: {detail}");
    commit_file(
        work.path(),
        "more.md",
        b"more\n",
        "second",
        "2026-06-01T12:31:00+02:00",
    );
    let (ok, detail) = http_push(
        work.path(),
        addr,
        &did,
        &owner(),
        &["--push-option=ci-skip", "main"],
    )
    .await;
    assert!(ok, "skip-ci push failed: {detail}");

    // the knot doesn't act on ci-skip, it still queues the push with the option
    assert_eq!(
        queued_refs(&world),
        [
            ("refs/heads/main".to_string(), vec![]),
            ("refs/heads/main".to_string(), vec!["ci-skip".to_string()]),
        ]
    );
}

#[tokio::test]
async fn a_merge_seal_is_queued_for_the_spindle() {
    let (world, did, work) = seeded().await;
    let main_sha = Oid::from_hex(&sh_git(work.path(), &["rev-parse", "HEAD"])).unwrap();
    sh_git(work.path(), &["checkout", "-q", "-b", "feature"]);
    commit_file(
        work.path(),
        "reef.rs",
        b"fn reef() {}\n",
        "reef",
        "2026-06-01T12:31:00+02:00",
    );
    let feature_sha = Oid::from_hex(&sh_git(work.path(), &["rev-parse", "HEAD"])).unwrap();
    let addr = serve_pushes(&world).await;
    let (ok, detail) = http_push(work.path(), addr, &did, &owner(), &["main", "feature"]).await;
    assert!(ok, "push failed: {detail}");
    let (ticket, _) = create_ticket(&world, &did, "kelp", "a forest").await;
    let (patch, _) = create_patch(&world, &did, &ticket, &main_sha, &feature_sha).await;

    let (status, merged) = post_as(
        &world,
        &nsid("org.tangled.review.mergePatch"),
        &owner(),
        &ServiceDid::new(did.as_str()).unwrap(),
        serde_json::json!({ "repo": did, "patch": patch }),
    )
    .await;
    assert_eq!(status, http::StatusCode::OK, "mergePatch failed: {merged}");

    let queued = world.state.outbox.queued();
    let body = &queued.last().unwrap().1;
    assert_eq!(body["event"]["ref"], "refs/heads/main");
    assert_eq!(body["event"]["newSha"], feature_sha.to_hex());
}
