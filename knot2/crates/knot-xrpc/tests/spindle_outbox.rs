mod common;

use common::{World, commit_file, http_push, nsid, owner, post_authed, serve_pushes, sh_git};
use knot_types::{RepoDid, UnixSeconds};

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
async fn a_verbose_ci_push_is_queued_with_its_option_for_the_spindle_to_act_on() {
    let (world, did, work) = seeded().await;
    let addr = serve_pushes(&world).await;

    let (ok, detail) = http_push(
        work.path(),
        addr,
        &did,
        &owner(),
        &["--push-option=verbose-ci", "main"],
    )
    .await;
    assert!(ok, "verbose-ci push failed: {detail}");

    assert_eq!(
        queued_refs(&world),
        [(
            "refs/heads/main".to_string(),
            vec!["verbose-ci".to_string()]
        )]
    );
}
