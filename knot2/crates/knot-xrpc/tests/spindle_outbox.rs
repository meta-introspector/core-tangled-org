mod common;

use common::{
    World, basic_auth, commit_file, http_push, name_spindle, name_spindle_of, nsid, owner,
    post_authed, post_raw, serve_pushes, sh_git,
};
use knot_index::Resolved;
use knot_types::{AccountDid, Did, RepoDid, ServiceDid, UnixSeconds};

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

const NOTIFY_EVENT: &str = "/xrpc/org.tangled.event.notifyEvent";

// the wait covers several tries because the outbox backs off up to a minute between them
async fn heard_until_settled(world: &World) -> Vec<String> {
    let mut heard = Vec::new();
    let settled = tokio::time::timeout(std::time::Duration::from_secs(150), async {
        loop {
            heard.extend(
                world
                    .sent()
                    .into_iter()
                    .filter(|sent| sent.url.path() == NOTIFY_EVENT)
                    .map(|sent| sent.url.to_string()),
            );
            if world.state.outbox.queued().is_empty() || !heard.is_empty() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(settled.is_ok(), "the push event stayed queued");
    heard
}

async fn held_push(switch_to: Option<&str>) -> Vec<String> {
    let (world, did, work) = seeded().await;
    let spindle = Did::new_owned(SPINDLE).unwrap();
    world.publish_service(&spindle, "#tangled_spindle", "https://spindle.test");
    world.set_host_down("spindle.test", true);
    let shutdown = tokio_util::sync::CancellationToken::new();
    tokio::spawn(knot_xrpc::outbox::run(
        std::sync::Arc::clone(&world.state),
        shutdown.clone(),
    ));
    let addr = serve_pushes(&world).await;
    let (ok, detail) = http_push(work.path(), addr, &did, &owner(), &["main"]).await;
    assert!(ok, "push failed: {detail}");
    assert_eq!(
        queued_refs(&world).len(),
        1,
        "the push waits for its spindle"
    );

    if let Some(other) = switch_to {
        name_spindle(&world, &did, Some(&AccountDid::new(other).unwrap()));
    }
    world.set_host_down("spindle.test", false);
    let heard = heard_until_settled(&world).await;
    shutdown.cancel();
    heard
}

#[tokio::test(flavor = "multi_thread")]
async fn a_spindle_that_comes_back_hears_the_push_it_missed() {
    assert_eq!(
        held_push(None).await,
        [format!("https://spindle.test{NOTIFY_EVENT}")]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_spindle_the_repo_stopped_naming_hears_nothing_of_a_push_it_missed() {
    assert_eq!(
        held_push(Some("did:web:other.test")).await,
        Vec::<String>::new(),
        "no spindle hears of the push after the switch"
    );
}

const FOSTER_SECRET: &str = "foster-pearl";
const FOSTER_OWNER: &str = "did:plc:boltfulboy";
const FOSTER_REPO_DID: &str = "did:plc:feralpearl";

// the seeded manifest lists the spindle as well as the owner
async fn fostered_on_spindle(world: &World) -> RepoDid {
    let seed = serde_json::json!({
        "repoDid": FOSTER_REPO_DID,
        "manifest": {
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": FOSTER_OWNER, "name": "boltfulboy" },
            "spindle": SPINDLE,
        },
        "records": [],
    });
    let (status, body) = post_raw(
        world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        basic_auth("admin", FOSTER_SECRET),
        seed,
    )
    .await;
    assert_eq!(
        status,
        http::StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    RepoDid::new(FOSTER_REPO_DID).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fostered_repos_push_reaches_the_spindle_its_manifest_names() {
    let world = World::fostering(FOSTER_SECRET);
    let did = fostered_on_spindle(&world).await;
    world.publish_service(
        &Did::new_owned(SPINDLE).unwrap(),
        "#tangled_spindle",
        "https://spindle.test",
    );
    let shutdown = tokio_util::sync::CancellationToken::new();
    tokio::spawn(knot_xrpc::outbox::run(
        std::sync::Arc::clone(&world.state),
        shutdown.clone(),
    ));
    let work = tempfile::tempdir().unwrap();
    sh_git(work.path(), &["init", "-q", "-b", "main"]);
    commit_file(
        work.path(),
        "README.md",
        b"# boltfulboy\n",
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    let addr = serve_pushes(&world).await;
    let pusher = AccountDid::new(FOSTER_OWNER).unwrap();
    let (ok, detail) = http_push(work.path(), addr, &did, &pusher, &["main"]).await;
    assert!(ok, "push failed: {detail}");

    let heard = heard_until_settled(&world).await;
    shutdown.cancel();
    assert_eq!(heard, [format!("https://spindle.test{NOTIFY_EVENT}")]);
}

#[tokio::test]
async fn a_boot_puts_back_the_spindle_a_repos_manifest_names() {
    let world = World::fostering(FOSTER_SECRET);
    let did = fostered_on_spindle(&world).await;
    // a repo fostered before the registry followed manifests has no spindle in the registry
    name_spindle_of(&world, &AccountDid::new(FOSTER_OWNER).unwrap(), &did, None);
    assert_eq!(world.state.index.spindle_of(&did), Resolved::Ready(None));

    let state = std::sync::Arc::clone(&world.state);
    let failed =
        tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&state))
            .await
            .unwrap();
    assert_eq!(failed, 0);
    assert_eq!(
        world.state.index.spindle_of(&did),
        Resolved::Ready(Some(ServiceDid::new(SPINDLE).unwrap()))
    );
}
