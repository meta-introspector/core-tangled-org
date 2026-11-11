use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use knot_index::Resolved;
use knot_types::OfferedKey;

mod common;
use common::{World, acc, at, own, repo_did, rkey};

#[test]
fn rebuild_materializes_members_and_collaborators_materialize_on_access() {
    let world = World::new();
    let repo = repo_did("squid");
    world.seed_members();
    world.seed_manifest(&repo, "nel", "anemone");
    world.seed_collaborator(&repo, "lyna");

    let index = world.index();
    index.rebuild().unwrap();
    index.warm_declarations();

    let empty = World::new();
    let empty_index = empty.index();
    empty_index.rebuild().unwrap();
    empty_index.warm_declarations();
    assert_eq!(
        empty_index.effective_member(&acc("nel")),
        Resolved::Ready(false),
        "a boot over a meta repo with no cobs reads empty, not warming"
    );
    assert_eq!(empty_index.lookup_repo(&own("nel"), &rkey("anemone")), None);

    assert_eq!(index.effective_member(&acc("nel")), Resolved::Ready(true));
    assert_eq!(
        index.effective_member(&acc("olaren")),
        Resolved::Ready(true)
    );
    assert_eq!(index.effective_member(&acc("teq")), Resolved::Ready(false));
    assert_eq!(
        index.lookup_repo(&own("nel"), &rkey("anemone")),
        Some(repo.clone())
    );
    assert_eq!(index.lookup_repo(&own("nel"), &rkey("nautilus")), None);
    assert_eq!(
        index.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Warming,
        "rebuild doesn't materialize collaborators, so the grant list reads warming until first access"
    );

    index.ensure_collaborators(&repo).unwrap();
    assert_eq!(
        index.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Ready(true)
    );
    assert_eq!(
        index.effective_collaborator(&repo, &acc("bailey")),
        Resolved::Ready(false)
    );
}

#[test]
fn every_accessor_fails_closed_while_warming() {
    let world = World::new();
    world.seed_members();
    world.seed_collaborator(&repo_did("squid"), "lyna");
    let index = world.index();

    assert_eq!(index.effective_member(&acc("nel")), Resolved::Warming);
    assert_eq!(index.effective_members(), Resolved::Warming);
    assert_eq!(
        index.effective_collaborator(&repo_did("squid"), &acc("lyna")),
        Resolved::Warming
    );
    assert_eq!(
        index.effective_collaborators(&repo_did("squid")),
        Resolved::Warming,
        "A grant list that hasn't materialized fails closed"
    );

    assert_eq!(
        index.owner_of_key(&OfferedKey::from_bytes(vec![1, 2, 3]), at(0)),
        Resolved::Ready(None),
        "a key lookup answers from the first request, even while the key set is warming"
    );
}

#[test]
fn a_removed_collaborator_leaves_the_grant_list_and_a_re_added_one_returns() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _runtime = runtime.enter();
    let world = World::new();
    let repo = repo_did("squid");
    world.seed_manifest(&repo, "nel", "squid");
    world.seed_collaborator(&repo, "lyna");
    world.set_collaborator(&repo, "bailey", true);
    world.set_collaborator(&repo, "lyna", false);

    let index = world.index();
    index.rebuild().unwrap();
    index.ensure_collaborators(&repo).unwrap();
    assert_eq!(
        index.effective_collaborators(&repo),
        Resolved::Ready(vec![acc("bailey")]),
        "a tombstoned collaborator record grants nothing"
    );

    world.set_collaborator(&repo, "lyna", true);
    index.refresh_collaborators(&repo).unwrap();
    assert_eq!(
        index.effective_collaborators(&repo),
        Resolved::Ready(vec![acc("bailey"), acc("lyna")]),
        "a re-added collaborator is back on the grant list"
    );
}

#[test]
fn a_materialized_repo_serves_while_unaccessed_repos_stay_warming() {
    let world = World::new();
    let present = repo_did("squid");
    let absent = repo_did("kelp");
    world.seed_manifest(&absent, "nel", "kelp");
    world.seed_manifest(&present, "nel", "squid");
    world.seed_collaborator(&present, "lyna");

    let index = world.index();
    index.rebuild().unwrap();
    index.ensure_collaborators(&present).unwrap();

    assert_eq!(
        index.effective_collaborator(&present, &acc("lyna")),
        Resolved::Ready(true)
    );
    assert_eq!(
        index
            .effective_collaborators(&present)
            .map(|entries| entries.len()),
        Resolved::Ready(1),
        "an accessed repo serves its grant list"
    );
    assert_eq!(
        index.effective_collaborators(&absent),
        Resolved::Warming,
        "hosted repo that was never accessed stays fail-closed until materialized"
    );
    assert_eq!(
        index.effective_collaborator(&repo_did("conch"), &acc("lyna")),
        Resolved::Warming,
        "a repo the index never read can't be checked, so access must be denied"
    );
}

#[test]
fn a_repo_missing_on_disk_does_not_fail_the_boot_and_isolates_its_materialization() {
    let world = World::new();
    let present = repo_did("squid");
    let absent = repo_did("kelp");
    world.seed_members();
    world.seed_manifest(&present, "nel", "squid");
    world.seed_collaborator(&present, "lyna");
    std::fs::create_dir_all(world.layout.repo_path(&absent).unwrap()).unwrap();

    let index = world.index();
    index
        .rebuild()
        .expect("boot materializes members only, so a missing repo dir never fails it");

    index.ensure_collaborators(&present).unwrap();
    assert_eq!(
        index.effective_collaborator(&present, &acc("lyna")),
        Resolved::Ready(true)
    );
    assert!(
        index.ensure_collaborators(&absent).is_err(),
        "materializing a repo with no dir on disk fails for that repo alone"
    );
    assert_eq!(
        index.effective_collaborator(&absent, &acc("lyna")),
        Resolved::Warming,
        "repo the index couldn't materialize stays fail-closed"
    );
}

#[test]
fn concurrent_refreshes_of_distinct_repos_all_land() {
    let world = World::new();
    let repos = ["squid", "clam", "whelk", "conch"];
    repos.iter().for_each(|repo| {
        world.seed_manifest(&repo_did(repo), "nel", repo);
        world.seed_collaborator(&repo_did(repo), "lyna");
    });

    let index = Arc::new(world.index());
    std::thread::scope(|scope| {
        repos.iter().for_each(|repo| {
            let index = Arc::clone(&index);
            let repo = repo_did(repo);
            scope.spawn(move || index.refresh_collaborators(&repo).unwrap());
        });
    });

    repos.iter().for_each(|repo| {
        assert_eq!(
            index.effective_collaborator(&repo_did(repo), &acc("lyna")),
            Resolved::Ready(true)
        );
    });
}

#[test]
fn a_refresh_is_eventually_consistent_not_an_atomic_snapshot() {
    let world = World::new();
    world.seed_members();
    let index = Arc::new(world.index());
    index.rebuild().unwrap();

    world.set_members((0..32).map(|i| (acc(&format!("m{i}")), true)));

    let done = Arc::new(AtomicBool::new(false));
    std::thread::scope(|scope| {
        let writer = Arc::clone(&index);
        let writer_done = Arc::clone(&done);
        scope.spawn(move || {
            writer.refresh_members().unwrap();
            writer_done.store(true, Ordering::Release);
        });

        let reader = Arc::clone(&index);
        let reader_done = Arc::clone(&done);
        scope.spawn(move || {
            while !reader_done.load(Ordering::Acquire) {
                assert_eq!(
                    reader.effective_member(&acc("nel")),
                    Resolved::Ready(true),
                    "stable member stays visible and read never blocks on writer"
                );
                assert!(
                    !reader.effective_member(&acc("m0")).is_warming(),
                    "already-ready projection serves reads mid-refresh, it never re-warms"
                );
            }
        });
    });

    (0..32).for_each(|i| {
        assert_eq!(
            index.effective_member(&acc(&format!("m{i}"))),
            Resolved::Ready(true),
            "once writer returns, whole delta has converged"
        );
    });
}
