use knot_cob::CobStore;
use knot_cobs::{BlocklistChange, RegistryChange};
use knot_git::Repo;
use knot_index::{CoveredPairs, Index, IndexConfig, LeaseBounds, LeaseRecord, LeaseTtl, Resolved};
use knot_types::{AccountDid, CobId, RecordCid, RepoDid, ServiceDid, UnixSeconds, Visibility};

mod common;
use common::{Entry, World, acc, at, grant, meta_home, registration, repo_did};

const DAY: i64 = 86_400;
const TTL: i64 = 3 * DAY;
const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const BOBBIN: &str = "did:web:bobbin.example";
const DELIBERI: &str = "did:web:deliberi.example";
const CORMORANT: &str = "did:web:cormorant.example";

fn bobbin() -> ServiceDid {
    ServiceDid::new(BOBBIN).unwrap()
}

fn deliberi() -> ServiceDid {
    ServiceDid::new(DELIBERI).unwrap()
}

fn cormorant() -> ServiceDid {
    ServiceDid::new(CORMORANT).unwrap()
}

fn entry(did: &'static str, ttl: Option<i64>) -> Entry<'static> {
    Entry {
        did,
        lxm: &[DESCRIBE],
        ttl: ttl.map(|seconds| seconds as u64),
    }
}

fn private(owner: &str, key: &str, repo: &RepoDid, seconds: i64) -> RegistryChange {
    RegistryChange::Register(
        registration(owner, key, repo, seconds).with_visibility(Visibility::Private),
    )
}

struct Shore {
    world: World,
    registry: CobId,
    mussel_blocks: (CobId, RecordCid),
    collaboration: CobId,
}

fn shore() -> Shore {
    let world = World::new();
    let (limpet, mussel, winkle) = (repo_did("limpet"), repo_did("mussel"), repo_did("winkle"));
    let collaboration = world.seed_collaborator(&mussel, "lyna");
    world.layout.create(&winkle).unwrap();
    world.layout.create(&limpet).unwrap();
    let both: [(&str, &[&str]); 2] = [(BOBBIN, &[DESCRIBE]), (DELIBERI, &[DESCRIBE])];
    let mussel_blocks = world.list_indexers(&mussel, "nel", &both, 2);
    world.list_indexers(&winkle, "olaren", &[(BOBBIN, &[DESCRIBE])], 3);

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let registry = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration("nel", "limpet", &limpet, 1)),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;
    world.on_meta(registry, &private("nel", "mussel", &mussel, 2), 2);
    world.on_meta(registry, &private("olaren", "winkle", &winkle, 3), 3);
    Shore {
        world,
        registry,
        mussel_blocks,
        collaboration,
    }
}

fn ready(shore: &Shore) -> Index {
    let index = shore.world.index();
    index.rebuild().unwrap();
    index.warm_collaborators();
    index
}

// a dump keeps leases for as long as the longest ttl an entry may ask for
fn ready_within_default_ttl(shore: &Shore) -> Index {
    let index = shore.world.index_with(IndexConfig {
        lease_bounds: LeaseBounds {
            min: LeaseTtl::from_days(1),
            max: LeaseTtl::from_days(3),
        },
        ..IndexConfig::default()
    });
    index.rebuild().unwrap();
    index.warm_collaborators();
    index
}

fn covered(index: &Index, now: UnixSeconds) -> CoveredPairs {
    let Resolved::Ready(covered) = index.covered_pairs(now) else {
        panic!("covered pairs are still warming");
    };
    covered
}

fn ttl_from(seconds: i64) -> UnixSeconds {
    at(seconds + TTL)
}

#[test]
fn a_listed_indexers_lease_covers_its_repo_until_it_expires() {
    let shore = shore();
    let index = ready(&shore);
    let mussel = repo_did("mussel");

    assert_eq!(index.lease_expiry(&mussel, &bobbin(), at(1_000)), None);
    assert_eq!(
        index.refresh_lease(&mussel, &bobbin(), at(1_000)),
        Some(ttl_from(1_000))
    );

    assert_eq!(
        index.lease_expiry(&mussel, &bobbin(), at(1_000 + TTL - 1)),
        Some(ttl_from(1_000))
    );
    assert_eq!(
        index.lease_expiry(&mussel, &bobbin(), ttl_from(1_000)),
        None,
        "a lease that expires this second no longer covers"
    );
    assert_eq!(
        index.lease_expiry(&mussel, &deliberi(), at(1_000)),
        None,
        "bobbin's lease says nothing about deliberi"
    );
    assert_eq!(
        index.lease_expiry(&repo_did("winkle"), &bobbin(), at(1_000)),
        None,
        "bobbin's lease on mussel says nothing about winkle"
    );
}

#[test]
fn an_indexer_off_the_list_gets_no_lease() {
    let shore = shore();
    let index = ready(&shore);

    assert_eq!(
        index.refresh_lease(&repo_did("winkle"), &deliberi(), at(1_000)),
        None
    );
    assert_eq!(
        index.refresh_lease(&repo_did("limpet"), &bobbin(), at(1_000)),
        None,
        "a public repo lists nobody"
    );
    assert_eq!(index.take_unsaved_leases(at(1_000)), None);
    assert_eq!(covered(&index, at(1_000)).live, vec![]);
}

#[test]
fn a_lease_stops_counting_once_its_indexer_is_blocked_and_returns_when_unblocked() {
    let shore = shore();
    let index = ready(&shore);
    let mussel = repo_did("mussel");
    index.refresh_lease(&mussel, &bobbin(), at(1_000));
    index.refresh_lease(&mussel, &deliberi(), at(1_000));

    let (object, from) = shore.mussel_blocks;
    let blocked = shore
        .world
        .reblock_indexers(&mussel, object, "nel", from, &[BOBBIN], 10);
    index.refresh_indexers(&mussel).unwrap();

    assert_eq!(index.lease_expiry(&mussel, &bobbin(), at(1_001)), None);
    assert_eq!(
        covered(&index, at(1_001)).live,
        vec![(mussel.clone(), deliberi(), ttl_from(1_000))]
    );
    assert_eq!(index.leases_of(&bobbin(), at(1_001)), vec![]);
    assert_eq!(index.refresh_lease(&mussel, &bobbin(), at(1_002)), None);
    assert_eq!(
        index.indexer_entry(&mussel, &AccountDid::new(BOBBIN).unwrap()),
        Resolved::Ready(None),
        "a blocked indexer has no entry that counts or waits for an editor"
    );

    shore
        .world
        .reblock_indexers(&mussel, object, "nel", blocked, &[], 11);
    index.refresh_indexers(&mussel).unwrap();
    assert_eq!(
        index.lease_expiry(&mussel, &bobbin(), at(1_001)),
        Some(ttl_from(1_000)),
        "the lease was never dropped here, so unblocking brings it back"
    );
    assert!(index.drop_lease(&mussel, &deliberi()));
    assert_eq!(covered(&index, at(1_001)).live.len(), 1);
}

#[test]
fn a_concurrent_list_refresh_keeps_an_unchanged_lease_live() {
    use std::sync::{Barrier, mpsc};
    use std::thread;

    let shore = shore();
    let index = ready(&shore);
    let repo = repo_did("mussel");
    let now = at(1_000);
    let expiry = ttl_from(1_000);
    let unchanged = [(repo.clone(), bobbin(), expiry)];
    let both = [unchanged[0].clone(), (repo.clone(), deliberi(), expiry)];
    index.refresh_lease(&repo, &bobbin(), now);
    index.refresh_lease(&repo, &deliberi(), now);
    assert_eq!(covered(&index, now).live, both);

    let start = Barrier::new(2);
    let (done, after) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let _done = done;
            let (object, mut from) = shore.mussel_blocks;
            start.wait();
            for round in 0..12 {
                let blocked: &[&str] = if round % 2 == 0 { &[] } else { &[DELIBERI] };
                from =
                    shore
                        .world
                        .reblock_indexers(&repo, object, "nel", from, blocked, 10 + round);
                index.refresh_indexers(&repo).unwrap();
            }
        });

        start.wait();
        loop {
            let seen = covered(&index, now);
            assert!(seen.unknown.is_empty());
            assert!(seen.live == both || seen.live == unchanged, "{seen:?}");
            if after.try_recv() == Err(mpsc::TryRecvError::Disconnected) {
                break;
            }
            thread::yield_now();
        }
        writer.join().unwrap();
    });
    assert_eq!(covered(&index, now).live, unchanged);
}

#[test]
fn an_entry_stops_counting_when_its_editor_loses_access_until_the_owner_updates_it() {
    let shore = shore();
    let mussel = repo_did("mussel");
    let (object, added) = shore
        .world
        .allow_indexer(&mussel, "lyna", entry(CORMORANT, None), 3, 20);
    let index = ready(&shore);
    assert_eq!(
        index.refresh_lease(&mussel, &cormorant(), at(1_000)),
        Some(ttl_from(1_000)),
        "the collaborator's entry counts while they have access"
    );

    shore
        .world
        .remove_collaborator(&mussel, shore.collaboration, "lyna", 30);
    index.refresh_collaborators(&mussel).unwrap();
    assert_eq!(index.lease_expiry(&mussel, &cormorant(), at(1_001)), None);
    assert_eq!(index.refresh_lease(&mussel, &cormorant(), at(1_002)), None);
    assert!(
        covered(&index, at(1_001))
            .live
            .iter()
            .all(|(_, indexer, _)| *indexer != cormorant())
    );
    assert_eq!(
        index.indexer_entry(&mussel, &AccountDid::new(CORMORANT).unwrap()),
        Resolved::Ready(Some(
            knot_types::Indexer::new(
                cormorant(),
                vec![knot_types::Nsid::new_owned(DESCRIBE).unwrap()]
            )
            .unwrap()
        )),
        "the entry is still there, so a lapse can name it"
    );

    shore
        .world
        .reallow_indexer(&mussel, object, "nel", added, entry(CORMORANT, None), 40);
    index.refresh_indexers(&mussel).unwrap();
    assert_eq!(
        index.refresh_lease(&mussel, &cormorant(), at(2_000)),
        Some(ttl_from(1_000)),
        "the owner's update makes them the editor, and the lease it already held counts again"
    );
}

#[test]
fn an_entrys_ttl_sets_its_expiry_and_a_change_applies_at_once() {
    let shore = shore();
    let mussel = repo_did("mussel");
    let (object, first) =
        shore
            .world
            .allow_indexer(&mussel, "nel", entry(CORMORANT, Some(DAY)), 3, 20);
    let index = ready(&shore);

    assert_eq!(
        index.refresh_lease(&mussel, &cormorant(), at(1_000)),
        Some(at(1_000 + DAY))
    );
    assert_eq!(
        index.refresh_lease(&mussel, &bobbin(), at(1_000)),
        Some(ttl_from(1_000)),
        "an entry without a ttl takes the default"
    );

    let longer = shore.world.reallow_indexer(
        &mussel,
        object,
        "nel",
        first,
        entry(CORMORANT, Some(2 * DAY)),
        30,
    );
    index.refresh_indexers(&mussel).unwrap();
    assert_eq!(
        index.lease_expiry(&mussel, &cormorant(), at(1_000 + DAY)),
        Some(at(1_000 + 2 * DAY)),
        "a longer ttl stretches the lease already held"
    );

    shore.world.reallow_indexer(
        &mussel,
        object,
        "nel",
        longer,
        entry(CORMORANT, Some(DAY / 2)),
        40,
    );
    index.refresh_indexers(&mussel).unwrap();
    assert_eq!(
        index.lease_expiry(&mussel, &cormorant(), at(1_000 + DAY / 2)),
        None,
        "a shorter ttl cuts it right away"
    );
}

#[test]
fn each_pair_holds_its_own_lease() {
    let shore = shore();
    let index = ready(&shore);
    let (mussel, winkle) = (repo_did("mussel"), repo_did("winkle"));
    index.refresh_lease(&mussel, &bobbin(), at(1_000));
    index.refresh_lease(&winkle, &bobbin(), at(9_000));
    index.refresh_lease(&mussel, &deliberi(), at(5_000));

    assert_eq!(
        covered(&index, at(10_000)).live,
        vec![
            (mussel.clone(), bobbin(), ttl_from(1_000)),
            (mussel.clone(), deliberi(), ttl_from(5_000)),
            (winkle.clone(), bobbin(), ttl_from(9_000)),
        ]
    );
    assert_eq!(
        index.leases_of(&bobbin(), at(10_000)),
        vec![(mussel.clone(), ttl_from(1_000)), (winkle, ttl_from(9_000))]
    );
    assert_eq!(
        index.leases_of(&bobbin(), ttl_from(1_000)),
        vec![(repo_did("winkle"), ttl_from(9_000))],
        "bobbin's mussel lease has lapsed"
    );
}

#[test]
fn a_refresh_inside_the_hour_changes_nothing() {
    let shore = shore();
    let index = ready(&shore);
    let mussel = repo_did("mussel");
    index.refresh_lease(&mussel, &bobbin(), at(1_000));
    let first = index.take_unsaved_leases(at(1_000)).unwrap();

    assert_eq!(
        index.refresh_lease(&mussel, &bobbin(), at(1_000 + 3_599)),
        Some(ttl_from(1_000)),
        "a throttled refresh still answers the expiry it has"
    );
    assert_eq!(index.take_unsaved_leases(at(1_000)), None);

    index.refresh_lease(&mussel, &bobbin(), at(1_000 + 3_600));
    let second = index.take_unsaved_leases(at(1_000)).unwrap();
    assert_eq!(first[0].renewed_at, at(1_000));
    assert_eq!(second[0].renewed_at, at(1_000 + 3_600));
}

#[test]
fn nothing_answers_while_the_index_is_warming() {
    let shore = shore();
    let index = shore.world.index();
    let mussel = repo_did("mussel");

    assert_eq!(index.refresh_lease(&mussel, &bobbin(), at(1_000)), None);
    assert_eq!(index.covered_pairs(at(1_000)), Resolved::Warming);
    assert_eq!(index.private_repos_of(&acc("nel")), Resolved::Warming);
    assert_eq!(index.take_unsaved_leases(at(1_000)), None);
}

#[test]
fn restored_lease_waits_for_both_the_registry_and_indexer_list() {
    #[derive(Clone, Copy, Debug)]
    enum Load {
        Registry,
        List,
        Renewal,
    }
    use Load::*;

    let shore = shore();
    let repo = repo_did("mussel");
    let now = at(1_000);
    let renewal = LeaseRecord {
        repo: repo.clone(),
        indexer: bobbin(),
        renewed_at: now,
    };
    for order in [
        [Registry, List, Renewal],
        [Registry, Renewal, List],
        [List, Registry, Renewal],
        [List, Renewal, Registry],
        [Renewal, Registry, List],
        [Renewal, List, Registry],
    ] {
        let index = shore.world.index();
        let (mut registry, mut lists, mut renewed) = (false, false, false);
        assert_eq!(index.lease_expiry(&repo, &bobbin(), now), None);
        for load in order {
            match load {
                Registry => {
                    index.refresh_registry().unwrap();
                    registry = true;
                }
                List => {
                    index.refresh_indexers(&repo).unwrap();
                    lists = true;
                }
                Renewal => {
                    index.load_leases(vec![renewal.clone()], now);
                    renewed = true;
                }
            }
            assert_eq!(index.visibility_of(&repo).is_warming(), !registry);
            assert_eq!(index.indexer_entries(&repo).is_warming(), !lists);
            assert_eq!(
                index.lease_expiry(&repo, &bobbin(), now),
                (registry && lists && renewed).then(|| ttl_from(1_000)),
                "{order:?} after {load:?}"
            );
        }
    }
}

#[test]
fn an_unreadable_list_does_not_leave_a_previous_allow_in_force() {
    let shore = shore();
    let index = ready(&shore);
    let (repo, unaffected) = (repo_did("mussel"), repo_did("winkle"));
    let indexer = bobbin();
    let now = at(1_000);
    index.load_leases(
        [&repo, &unaffected]
            .into_iter()
            .map(|repo| LeaseRecord {
                repo: repo.clone(),
                indexer: indexer.clone(),
                renewed_at: now,
            })
            .collect(),
        now,
    );
    assert_eq!(
        index.leases_of(&indexer, now),
        vec![
            (repo.clone(), ttl_from(1_000)),
            (unaffected.clone(), ttl_from(1_000)),
        ]
    );

    let path = shore.world.layout.repo_path(&repo).unwrap();
    let backup = path.with_extension("backup");
    std::fs::rename(&path, &backup).unwrap();
    assert!(index.refresh_indexers(&repo).is_err());
    assert_eq!(index.indexer_entries(&repo), Resolved::Warming);
    assert_eq!(index.refresh_lease(&repo, &indexer, now), None);
    assert_eq!(
        covered(&index, now).unknown,
        vec![(repo.clone(), indexer.clone())]
    );
    assert_eq!(
        index.leases_of(&indexer, now),
        vec![(unaffected.clone(), ttl_from(1_000))]
    );

    shore.world.layout.create(&repo).unwrap();
    assert_eq!(index.retry_unreadable(), 0);
    assert_eq!(index.indexer_entries(&repo), Resolved::Ready(vec![]));
    assert_eq!(index.lease_expiry(&repo, &indexer, now), None);
    assert_eq!(
        index.leases_of(&indexer, now),
        vec![(unaffected.clone(), ttl_from(1_000))]
    );
    assert!(covered(&index, now).unknown.is_empty());

    std::fs::rename(&path, path.with_extension("current")).unwrap();
    std::fs::rename(&backup, &path).unwrap();
    index.refresh_indexers(&repo).unwrap();
    assert_eq!(
        index.leases_of(&indexer, now),
        vec![(repo, ttl_from(1_000)), (unaffected, ttl_from(1_000))]
    );
}

#[test]
fn a_member_lists_the_private_repos_they_read() {
    let shore = shore();
    let index = ready(&shore);
    let (mussel, winkle) = (repo_did("mussel"), repo_did("winkle"));

    assert_eq!(
        index.private_repos_of(&acc("nel")),
        Resolved::Ready(vec![mussel.clone()])
    );
    assert_eq!(
        index.private_repos_of(&acc("lyna")),
        Resolved::Ready(vec![mussel.clone()])
    );
    assert_eq!(
        index.private_repos_of(&acc("olaren")),
        Resolved::Ready(vec![winkle])
    );
    assert_eq!(
        index.private_repos_of(&acc("urchin")),
        Resolved::Ready(vec![])
    );

    let meta = Repo::open(&shore.world.meta_path).unwrap();
    CobStore::new(&meta)
        .create(
            &meta_home(),
            &BlocklistChange::Add(grant("lyna", "nel", 4)),
            &shore.world.signer,
            at(4),
        )
        .unwrap();
    index.refresh_blocklist().unwrap();
    assert_eq!(
        index.private_repos_of(&acc("lyna")),
        Resolved::Ready(vec![mussel]),
        "the listing follows collaborations, a knot ban takes people off those instead"
    );
}

#[test]
fn a_repo_that_goes_public_or_away_drops_its_leases() {
    let shore = shore();
    let index = ready(&shore);
    let (mussel, winkle) = (repo_did("mussel"), repo_did("winkle"));
    index.refresh_lease(&mussel, &bobbin(), at(1_000));
    index.refresh_lease(&winkle, &bobbin(), at(1_000));

    shore.world.on_meta(
        shore.registry,
        &RegistryChange::Register(registration("nel", "mussel", &mussel, 20)),
        20,
    );
    shore.world.on_meta(
        shore.registry,
        &RegistryChange::Deregister(
            knot_cobs::RepoRef {
                owner: common::own("olaren"),
                rkey: common::rkey("winkle"),
            }
            .into(),
        ),
        21,
    );
    index.refresh_registry().unwrap();

    assert_eq!(index.private_repos_of(&acc("nel")), Resolved::Ready(vec![]));
    assert_eq!(index.lease_expiry(&winkle, &bobbin(), at(1_001)), None);
    assert!(
        !covered(&index, at(1_001))
            .live
            .iter()
            .any(|(repo, _, _)| *repo == winkle),
        "a deregistered repo's leases go with it"
    );
}

#[test]
fn leases_survive_a_dump_and_a_load_but_expired_ones_do_not() {
    let shore = shore();
    let index = ready_within_default_ttl(&shore);
    let (mussel, winkle) = (repo_did("mussel"), repo_did("winkle"));
    index.refresh_lease(&mussel, &bobbin(), at(1_000));
    index.refresh_lease(&winkle, &bobbin(), at(1_000 + 2 * TTL));
    let dumped = index.take_unsaved_leases(at(1_000 + TTL + 1)).unwrap();
    assert_eq!(
        dumped.len(),
        1,
        "mussel's lease had expired by the time of the dump"
    );

    let fresh = ready_within_default_ttl(&shore);
    fresh.load_leases(
        vec![
            LeaseRecord {
                repo: mussel,
                indexer: bobbin(),
                renewed_at: at(1_000),
            },
            dumped[0].clone(),
        ],
        at(1_000 + TTL + 1),
    );

    assert_eq!(
        covered(&fresh, at(1_000 + TTL + 1)).live,
        vec![(winkle, bobbin(), ttl_from(1_000 + 2 * TTL))]
    );
}

#[test]
fn a_repo_whose_indexer_list_fails_to_load_does_not_stall_the_others() {
    let shore = shore();
    let index = ready(&shore);
    let (mussel, winkle) = (repo_did("mussel"), repo_did("winkle"));
    index.refresh_lease(&mussel, &bobbin(), at(1_000));
    index.refresh_lease(&winkle, &bobbin(), at(1_000));

    shore
        .world
        .list_indexers(&mussel, "nel", &[(BOBBIN, &[DESCRIBE])], 12);
    assert!(
        index.refresh_collaborators(&mussel).is_err(),
        "mussel has two indexer lists"
    );

    let covered = covered(&index, at(1_001));
    assert_eq!(covered.unknown, vec![(mussel.clone(), bobbin())]);
    assert_eq!(covered.live, vec![(winkle, bobbin(), ttl_from(1_000))]);
    assert_eq!(
        index.lease_expiry(&mussel, &bobbin(), at(1_001)),
        None,
        "an unknown list fails closed"
    );
}

#[test]
fn a_repo_whose_collaborators_wont_load_forgets_its_indexer_list() {
    let shore = shore();
    let index = ready(&shore);
    let mussel = repo_did("mussel");
    index.refresh_lease(&mussel, &bobbin(), at(1_000));
    assert_eq!(
        index.lease_expiry(&mussel, &bobbin(), at(1_001)),
        Some(ttl_from(1_000))
    );

    let path = shore.world.layout.repo_path(&mussel).unwrap();
    std::fs::rename(&path, path.with_extension("away")).unwrap();
    assert!(index.refresh_collaborators(&mussel).is_err());

    assert_eq!(index.indexer_entries(&mussel), Resolved::Warming);
    assert_eq!(index.lease_expiry(&mussel, &bobbin(), at(1_001)), None);
    assert_eq!(covered(&index, at(1_001)).unknown, vec![(mussel, bobbin())]);
}

#[test]
fn a_changed_default_ttl_applies_to_a_lease_already_held() {
    let shore = shore();
    let long = ready(&shore);
    let mussel = repo_did("mussel");
    long.refresh_lease(&mussel, &bobbin(), at(1_000));
    let granted = long.take_unsaved_leases(at(1_000)).unwrap();

    let short = shore.world.index_with(IndexConfig {
        lease_ttl: LeaseTtl::from_days(1),
        ..IndexConfig::default()
    });
    short.rebuild().unwrap();
    short.warm_collaborators();
    short.load_leases(granted, at(1_000));

    assert_eq!(
        covered(&short, at(1_000)).live,
        vec![(mussel, bobbin(), at(1_000 + DAY))],
        "the lease stores when it was refreshed, so a shorter ttl cuts it right away"
    );
}
