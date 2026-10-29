use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use knot_cob::{CobHome, CobStore};
use knot_cobs::{Accept, CollaboratorsChange, CollaboratorsCob, Invite, MembersChange};
use knot_git::Repo;
use knot_index::{Coverage, Entry, IndexCoverage, IndexError, Resolved};
use knot_types::{AccountDid, OfferedKey};

mod common;
use common::{World, acc, at, grant, meta_home, own, repo_did, rkey};

#[test]
fn rebuild_materializes_members_and_registry_and_collaborators_materialize_on_access() {
    let world = World::new();
    let repo = repo_did("squid");
    world.seed_members();
    world.seed_registry(&repo);
    world.seed_collaborator(&repo, "lyna");

    let index = world.index();
    index.rebuild().unwrap();

    let empty = World::new();
    let empty_index = empty.index();
    empty_index.rebuild().unwrap();
    assert_eq!(
        empty_index.effective_member(&acc("nel")),
        Resolved::Ready(false),
        "a boot over a meta repo with no cobs reads empty, not warming"
    );
    assert_eq!(
        empty_index.resolve_repo(&own("nel"), &rkey("anemone")),
        Resolved::Ready(None)
    );

    assert_eq!(index.effective_member(&acc("nel")), Resolved::Ready(true));
    assert_eq!(
        index.effective_member(&acc("olaren")),
        Resolved::Ready(true)
    );
    assert_eq!(index.effective_member(&acc("teq")), Resolved::Ready(false));
    assert_eq!(
        index.resolve_repo(&own("nel"), &rkey("anemone")),
        Resolved::Ready(Some(repo.clone()))
    );
    assert_eq!(
        index.resolve_repo(&own("nel"), &rkey("nautilus")),
        Resolved::Ready(None)
    );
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
    assert_eq!(
        index.coverage(),
        IndexCoverage {
            members: Coverage::Ready,
            blocklist: Coverage::Ready,
            collaborators: Coverage::Ready,
            registry: Coverage::Ready,
            keys: Coverage::Warming,
        }
    );
}

#[test]
fn every_accessor_fails_closed_while_warming() {
    let world = World::new();
    world.seed_members();
    world.seed_collaborator(&repo_did("squid"), "lyna");
    let index = world.index();

    assert_eq!(index.effective_member(&acc("nel")), Resolved::Warming);
    assert_eq!(index.member_entries(), Resolved::Warming);
    assert_eq!(
        index.effective_collaborator(&repo_did("squid"), &acc("lyna")),
        Resolved::Warming
    );
    assert_eq!(
        index.collaborator_entries(&repo_did("squid")),
        Resolved::Warming,
        "A grant list that hasn't materialized fails closed"
    );
    assert_eq!(
        index.resolve_repo(&own("nel"), &rkey("anemone")),
        Resolved::Warming
    );
    assert_eq!(
        index.owner_of(&repo_did("squid")),
        Resolved::Warming,
        "repo lookup before rebuild fails closed"
    );
    assert_eq!(index.coverage().members, Coverage::Warming);

    assert_eq!(
        index.owner_of_key(&OfferedKey::from_bytes(vec![1, 2, 3]), at(0)),
        Resolved::Ready(None),
        "a key lookup answers from the first request, even while the key set is warming"
    );
}

fn asserted(added_by: &str, seconds: i64) -> Entry {
    Entry {
        added_by: acc(added_by),
        created_at: at(seconds),
    }
}

#[test]
fn member_entries_record_provenance() {
    let world = World::new();
    world.seed_members();
    let index = world.index();
    index.rebuild().unwrap();
    assert_eq!(
        index.member_entries(),
        Resolved::Ready(vec![
            (acc("nel"), asserted("nel", 1)),
            (acc("olaren"), asserted("nel", 2)),
        ])
    );
}

#[test]
fn a_re_added_member_keeps_the_first_provenance() {
    let world = World::new();
    let members = world.seed_members();
    let index = world.index();
    index.rebuild().unwrap();

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    store
        .update(
            &meta_home(),
            members,
            &MembersChange::Add(grant("olaren", "teq", 9)),
            &world.signer,
            at(9),
        )
        .unwrap();
    index.refresh_members().unwrap();

    assert_eq!(
        index.member_entries(),
        Resolved::Ready(vec![
            (acc("nel"), asserted("nel", 1)),
            (acc("olaren"), asserted("nel", 2)),
        ]),
        "duplicate add never rewrites original provenance, matching the canonical grant list"
    );
}

#[test]
fn collaborator_entries_match_the_canonical_grant_list() {
    let world = World::new();
    let repo = repo_did("squid");
    world.seed_registry(&repo);
    let object = world.seed_collaborator(&repo, "lyna");
    let git = world.layout.open(&repo).unwrap();
    let store = CobStore::new(&git);
    store
        .update(
            &CobHome::from(&repo),
            object,
            &CollaboratorsChange::Add(grant("bailey", "olaren", 2)),
            &world.signer,
            at(2),
        )
        .unwrap();
    world.remove_collaborator(&repo, object, "lyna", 3);
    store
        .update(
            &CobHome::from(&repo),
            object,
            &CollaboratorsChange::Add(grant("lyna", "teq", 5)),
            &world.signer,
            at(5),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();
    index.ensure_collaborators(&repo).unwrap();

    let canonical = store.get::<CollaboratorsCob>(object).unwrap();
    let expected: Vec<(AccountDid, Entry)> = canonical
        .state()
        .entries()
        .map(|(subject, entry)| (subject.clone(), entry.clone()))
        .collect();
    assert_eq!(
        index.collaborator_entries(&repo),
        Resolved::Ready(expected),
        "projected entries disagree with the canonical Evaluate replay"
    );
}

#[test]
fn a_legacy_invite_admits_and_its_acceptance_changes_nothing() {
    let world = World::new();
    let members = world.seed_members();
    let repo = repo_did("squid");
    world.seed_registry(&repo);
    let collaborators = world.seed_collaborator(&repo, "lyna");
    let meta = Repo::open(&world.meta_path).unwrap();
    let meta_store = CobStore::new(&meta);
    let git = world.layout.open(&repo).unwrap();
    let repo_store = CobStore::new(&git);
    let home = CobHome::from(&repo);
    let on_knot = |change: MembersChange, seconds: i64| {
        meta_store
            .update(&meta_home(), members, &change, &world.signer, at(seconds))
            .unwrap();
    };
    let on_repo = |change: CollaboratorsChange, seconds: i64| {
        repo_store
            .update(&home, collaborators, &change, &world.signer, at(seconds))
            .unwrap();
    };
    let invite = |added_by: &str| Invite(grant("teq", added_by, 4));
    let accepted = Accept {
        subject: acc("teq"),
        verified_at: at(6),
    };

    on_knot(MembersChange::Invite(invite("nel")), 4);
    on_repo(CollaboratorsChange::Invite(invite("olaren")), 4);
    let index = world.index();
    index.rebuild().unwrap();
    index.ensure_collaborators(&repo).unwrap();
    let acl = || {
        (
            index.effective_member(&acc("teq")),
            index.effective_collaborator(&repo, &acc("teq")),
            index.effective_members(),
            index.effective_collaborators(&repo),
        )
    };

    let admitted = (
        Resolved::Ready(true),
        Resolved::Ready(true),
        Resolved::Ready(vec![acc("nel"), acc("olaren"), acc("teq")]),
        Resolved::Ready(vec![acc("lyna"), acc("teq")]),
    );
    assert_eq!(
        acl(),
        admitted,
        "an invite replayed out of a live chain is a membership, and it doesn't take an acceptance"
    );

    on_knot(MembersChange::Accept(accepted.clone()), 6);
    on_repo(CollaboratorsChange::Accept(accepted), 6);
    index.refresh_members().unwrap();
    index.refresh_collaborators(&repo).unwrap();
    assert_eq!(
        acl(),
        admitted,
        "an acceptance from the consent model doesn't change the grant list"
    );
}

#[test]
fn a_materialized_repo_serves_while_unaccessed_repos_stay_warming() {
    let world = World::new();
    let present = repo_did("squid");
    let absent = repo_did("kelp");
    let registry = world.seed_registry(&present);
    world.register_extra(&absent, "barnacle", registry);
    world.seed_collaborator(&present, "lyna");

    let index = world.index();
    index.rebuild().unwrap();
    assert_eq!(
        index.coverage().collaborators,
        Coverage::Ready,
        "collaborators projection is operational from boot"
    );
    index.ensure_collaborators(&present).unwrap();

    assert_eq!(
        index.effective_collaborator(&present, &acc("lyna")),
        Resolved::Ready(true)
    );
    assert_eq!(
        index
            .collaborator_entries(&present)
            .map(|entries| entries.len()),
        Resolved::Ready(1),
        "an accessed repo serves its grant list"
    );
    assert_eq!(
        index.collaborator_entries(&absent),
        Resolved::Warming,
        "registered repo that was never accessed stays fail-closed until materialized"
    );
    assert_eq!(
        index.effective_collaborator(&repo_did("conch"), &acc("lyna")),
        Resolved::Warming,
        "a repo the index never read can't be checked, so access must be denied"
    );
}

#[test]
fn an_ambiguous_meta_cob_fails_refresh_and_rebuild() {
    let world = World::new();
    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    store
        .create(
            &meta_home(),
            &MembersChange::Add(grant("nel", "nel", 1)),
            &world.signer,
            at(1),
        )
        .unwrap();
    store
        .create(
            &meta_home(),
            &MembersChange::Add(grant("olaren", "olaren", 2)),
            &world.signer,
            at(2),
        )
        .unwrap();

    let index = world.index();
    assert!(matches!(
        index.refresh_members(),
        Err(IndexError::Ambiguous { count: 2, .. })
    ));
    assert!(
        matches!(index.rebuild(), Err(IndexError::Ambiguous { .. })),
        "broken meta COB fails whole boot instead of reporting partial one"
    );
}

#[test]
fn a_repo_missing_on_disk_does_not_fail_the_boot_and_isolates_its_materialization() {
    let world = World::new();
    let present = repo_did("squid");
    let absent = repo_did("kelp");
    world.seed_members();
    let registry = world.seed_registry(&present);
    world.register_extra(&absent, "barnacle", registry);
    world.seed_collaborator(&present, "lyna");

    let index = world.index();
    index.rebuild().expect(
        "boot materializes members and registry only, so a missing repo dir never fails it",
    );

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
    let members = world.seed_members();
    let index = Arc::new(world.index());
    index.rebuild().unwrap();

    (0..32).for_each(|i| world.add_member(members, &format!("m{i}"), 10 + i as i64));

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
