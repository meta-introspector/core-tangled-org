mod common;

use common::{
    World, basic_auth, commit_file, get_with_headers, http_push, name_spindle, name_spindle_of,
    nsid, owner, post_as, post_authed, post_raw, serve_pushes, sh_git,
};
use knot_index::Resolved;
use knot_types::{AccountDid, Did, RepoDid, ServiceDid, UnixSeconds, Visibility};

const SPINDLE: &str = "did:web:spindle.test";

async fn create_repo_on_spindle(world: &World, name: &str) -> RepoDid {
    let (status, created) = post_authed(
        world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        serde_json::json!({ "name": name, "defaultBranch": "main", "spindle": SPINDLE }),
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
    let did = create_repo_on_spindle(&world, "anemone").await;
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
            let settled = world.state.outbox.queued().is_empty();
            heard.extend(
                world
                    .sent()
                    .into_iter()
                    .filter(|sent| sent.url.path() == NOTIFY_EVENT)
                    .map(|sent| sent.url.to_string()),
            );
            if settled {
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

async fn clear_manifest_spindle(world: &World, repo: &RepoDid) {
    const MANIFEST: &str = "org.tangled.repo.manifest";
    let path =
        format!("/xrpc/com.atproto.repo.getRecord?repo={repo}&collection={MANIFEST}&rkey=self");
    let (status, _, raw) = get_with_headers(world, &path, http::HeaderMap::new()).await;
    assert_eq!(status, http::StatusCode::OK);
    let current: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    let mut manifest = current["value"].clone();
    manifest.as_object_mut().unwrap().remove("spindle").unwrap();
    let (status, reply) = post_as(
        world,
        &nsid("com.atproto.repo.putRecord"),
        &owner(),
        &ServiceDid::new(repo.as_str()).unwrap(),
        serde_json::json!({
            "repo": repo, "collection": MANIFEST, "rkey": "self",
            "record": manifest, "swapRecord": current["cid"],
        }),
    )
    .await;
    assert_eq!(status, http::StatusCode::OK, "{reply}");
}

#[derive(Debug)]
enum BootManifest {
    NamesIt,
    ClearsIt,
    Unreadable,
}

async fn boot_with_a_persisted_push(manifest: BootManifest) {
    let (world, did, work) = seeded().await;
    world.publish_service(
        &Did::new_owned(SPINDLE).unwrap(),
        "#tangled_spindle",
        "https://spindle.test",
    );
    let addr = serve_pushes(&world).await;
    let (ok, detail) = http_push(work.path(), addr, &did, &owner(), &["main"]).await;
    assert!(ok, "push failed: {detail}");
    let spindle = AccountDid::new(SPINDLE).unwrap();
    let chain_ref = knot_record::chain::CHAIN_REF;
    let bare = world.layout.repo_path(&did).unwrap();
    let saved = match manifest {
        BootManifest::NamesIt => {
            name_spindle(&world, &did, None);
            assert_eq!(world.state.index.spindle_of(&did), Resolved::Ready(None));
            None
        }
        BootManifest::ClearsIt => {
            clear_manifest_spindle(&world, &did).await;
            name_spindle(&world, &did, Some(&spindle));
            None
        }
        BootManifest::Unreadable => {
            name_spindle(&world, &did, None);
            let saved = sh_git(&bare, &["rev-parse", chain_ref]);
            sh_git(&bare, &["update-ref", chain_ref, "refs/heads/main"]);
            Some(saved)
        }
    };

    let sibling = world.fixture_repo("sibling", Visibility::Public);
    let world = world.restarted().await;
    world.state.index.defer_boot_spindles();
    let queued = queued_refs(&world);
    assert_eq!(queued.len(), 1, "the queue was reloaded from disk");
    let shutdown = tokio_util::sync::CancellationToken::new();
    let mut worker = std::pin::pin!(knot_xrpc::outbox::run(
        std::sync::Arc::clone(&world.state),
        shutdown,
    ));
    assert!(futures::poll!(&mut worker).is_pending());
    assert_eq!(
        queued_refs(&world),
        queued,
        "the first pass dropped the push"
    );
    assert_eq!(world.state.index.spindle_of(&sibling), Resolved::Warming);

    let state = std::sync::Arc::clone(&world.state);
    let failed =
        tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&state))
            .await
            .unwrap();
    assert_eq!(
        world.state.index.spindle_of(&sibling),
        Resolved::Ready(None)
    );
    if let Some(saved) = saved {
        assert_ne!(failed, 0);
        assert_eq!(world.state.index.spindle_of(&did), Resolved::Warming);
        assert!(knot_xrpc::materialize::retry_spindles(&world.state));
        assert!(futures::poll!(&mut worker).is_pending());
        assert_eq!(
            queued_refs(&world),
            queued,
            "an unreadable manifest is not unnamed"
        );
        assert!(world.sent().is_empty());
        sh_git(&bare, &["update-ref", chain_ref, &saved]);
        assert!(!knot_xrpc::materialize::retry_spindles(&world.state));
    } else {
        assert_eq!(failed, 0);
    }
    let expected = match manifest {
        BootManifest::NamesIt | BootManifest::Unreadable => {
            vec![format!("https://spindle.test{NOTIFY_EVENT}")]
        }
        BootManifest::ClearsIt => Vec::new(),
    };
    tokio::select! {
        heard = heard_until_settled(&world) => assert_eq!(heard, expected, "{manifest:?}"),
        () = worker => panic!("the worker stopped"),
    }
}

#[tokio::test]
async fn a_persisted_push_waits_for_the_boot_spindle_backfill() {
    for manifest in [
        BootManifest::NamesIt,
        BootManifest::ClearsIt,
        BootManifest::Unreadable,
    ] {
        boot_with_a_persisted_push(manifest).await;
    }
}

fn while_social_is_blocked(world: &World, ready: &RepoDid, check: impl FnOnce()) {
    world.state.index.defer_boot_spindles();
    std::thread::scope(|scope| {
        let meta = world.state.cob_locks.meta();
        let boot = scope.spawn(|| knot_xrpc::materialize::enable_surfaces(&world.state));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while world.state.index.spindle_of(ready) == Resolved::Warming
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            world.state.index.spindle_of(ready),
            Resolved::Ready(Some(ServiceDid::new(SPINDLE).unwrap()))
        );
        assert!(!boot.is_finished());
        check();
        drop(meta);
        assert_eq!(boot.join().unwrap(), 0);
    });
}

#[tokio::test]
async fn a_manifest_leaf_behind_its_cob_waits_for_social_repair() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    create_repo_on_spindle(&world, "anemone").await;
    create_repo_on_spindle(&world, "limpet").await;
    let world = world.restarted().await;
    let hosted = world.state.index.hosted_repos();
    let [recovering, ready] = hosted.as_slice() else {
        panic!("expected exactly two hosted repos");
    };
    let bare = world.layout.repo_path(recovering).unwrap();
    let chain_ref = knot_record::chain::CHAIN_REF;
    let old_leaf = sh_git(&bare, &["rev-parse", chain_ref]);
    clear_manifest_spindle(&world, recovering).await;
    sh_git(&bare, &["update-ref", chain_ref, &old_leaf]);
    name_spindle(&world, recovering, Some(&AccountDid::new(SPINDLE).unwrap()));

    while_social_is_blocked(&world, ready, || {
        assert_eq!(world.state.index.spindle_of(recovering), Resolved::Warming);
    });
    assert_eq!(
        world.state.index.spindle_of(recovering),
        Resolved::Ready(None)
    );
}

#[tokio::test]
async fn a_spindle_pass_recovers_the_registry_once() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let mut repos = Vec::new();
    for name in ["anemone", "conch", "limpet", "whelk"] {
        let repo = create_repo_on_spindle(&world, name).await;
        name_spindle(&world, &repo, None);
        repos.push(repo);
    }
    let world = world.restarted().await;
    world.state.index.defer_boot_spindles();
    let state = std::sync::Arc::clone(&world.state);
    let (pending, recoveries) = tokio::task::spawn_blocking(move || {
        knot_cob::instrument::append_recoveries::measure(|| {
            knot_xrpc::materialize::retry_spindles(&state)
        })
    })
    .await
    .unwrap();
    assert!(!pending);
    let spindle = Resolved::Ready(Some(ServiceDid::new(SPINDLE).unwrap()));
    for repo in &repos {
        assert_eq!(world.state.index.spindle_of(repo), spindle);
    }
    assert_eq!(
        recoveries.get(),
        1,
        "one registry recovery for {} changes",
        repos.len()
    );
}
