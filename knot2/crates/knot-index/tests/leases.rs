use knot_cob::{CobHome, CobStore};
use knot_cobs::{BlocklistChange, CollaboratorsChange, RegistryChange};
use knot_git::Repo;
use knot_index::{Index, IndexConfig, LeaseRecord, LeaseTtl, Resolved};
use knot_types::{CobId, UnixSeconds, Visibility};

mod common;
use common::{World, acc, at, grant, meta_home, registration, repo_did};

const DAY: i64 = 86_400;
const TTL: i64 = 3 * DAY;

fn private(owner: &str, key: &str, repo: &knot_types::RepoDid, seconds: i64) -> RegistryChange {
    RegistryChange::Register(
        registration(owner, key, repo, seconds).with_visibility(Visibility::Private),
    )
}

struct Shore {
    world: World,
    registry: CobId,
    collaborators: CobId,
}

fn shore() -> Shore {
    let world = World::new();
    let (limpet, mussel, winkle) = (repo_did("limpet"), repo_did("mussel"), repo_did("winkle"));
    let collaborators = world.seed_collaborator(&mussel, "lyna");
    world.layout.create(&winkle).unwrap();
    world.layout.create(&limpet).unwrap();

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
        collaborators,
    }
}

fn ready(shore: &Shore) -> Index {
    let index = shore.world.index();
    index.rebuild().unwrap();
    index.warm_collaborators();
    index
}

fn covered(index: &Index, now: UnixSeconds) -> knot_index::CoveredRepos {
    let Resolved::Ready(covered) = index.covered_private_repos(now) else {
        panic!("covered repos are still warming");
    };
    covered
}

fn live(index: &Index, now: UnixSeconds) -> Resolved<Vec<(knot_types::RepoDid, UnixSeconds)>> {
    index.covered_private_repos(now).map(|covered| covered.live)
}

fn ttl_from(seconds: i64) -> UnixSeconds {
    at(seconds + TTL)
}

#[test]
fn a_members_lease_covers_until_it_expires() {
    let shore = shore();
    let index = ready(&shore);
    let mussel = repo_did("mussel");

    assert_eq!(
        index.lease_covers(&mussel, at(1_000)),
        Resolved::Ready(false)
    );
    index.renew_lease(&acc("nel"), at(1_000));

    assert_eq!(
        index.lease_covers(&mussel, at(1_000)),
        Resolved::Ready(true)
    );
    assert_eq!(
        index.lease_covers(&mussel, at(1_000 + TTL - 1)),
        Resolved::Ready(true)
    );
    assert_eq!(
        index.lease_covers(&mussel, ttl_from(1_000)),
        Resolved::Ready(false),
        "a lease that expires this second no longer covers"
    );
    assert_eq!(
        index.lease_covers(&repo_did("winkle"), at(1_000)),
        Resolved::Ready(false),
        "nel's lease says nothing about a repo nel isn't in"
    );
}

#[test]
fn the_ttl_comes_from_the_constructor() {
    let shore = shore();
    let index = shore.world.index_with(IndexConfig {
        lease_ttl: LeaseTtl::from_days(2),
        ..IndexConfig::default()
    });
    index.rebuild().unwrap();
    index.warm_collaborators();

    index.renew_lease(&acc("nel"), at(1_000));

    assert_eq!(
        live(&index, at(1_000)),
        Resolved::Ready(vec![(repo_did("mussel"), at(1_000 + 2 * DAY))])
    );
}

#[test]
fn removing_a_collaborator_stops_their_lease_covering_at_once() {
    let shore = shore();
    let index = ready(&shore);
    let mussel = repo_did("mussel");
    index.renew_lease(&acc("lyna"), at(1_000));
    assert_eq!(
        index.lease_covers(&mussel, at(1_001)),
        Resolved::Ready(true)
    );
    assert_eq!(
        index.private_repos_of(&acc("lyna")),
        Resolved::Ready(vec![mussel.clone()])
    );

    shore
        .world
        .remove_collaborator(&mussel, shore.collaborators, "lyna", 10);
    index.refresh_collaborators(&mussel).unwrap();

    assert_eq!(
        index.lease_covers(&mussel, at(1_001)),
        Resolved::Ready(false)
    );
    assert_eq!(
        index.private_repos_of(&acc("lyna")),
        Resolved::Ready(vec![])
    );
    assert_eq!(live(&index, at(1_001)), Resolved::Ready(vec![]));
}

#[test]
fn a_lease_taken_before_the_grant_covers_once_the_grant_lands() {
    let shore = shore();
    let index = ready(&shore);
    let winkle = repo_did("winkle");
    index.renew_lease(&acc("lyna"), at(1_000));
    assert_eq!(
        index.lease_covers(&winkle, at(1_001)),
        Resolved::Ready(false)
    );

    let git = shore.world.layout.open(&winkle).unwrap();
    CobStore::new(&git)
        .create(
            &CobHome::from(&winkle),
            &CollaboratorsChange::Add(grant("lyna", "olaren", 11)),
            &shore.world.signer,
            at(11),
        )
        .unwrap();
    index.refresh_collaborators(&winkle).unwrap();

    assert_eq!(
        index.lease_covers(&winkle, at(1_001)),
        Resolved::Ready(true)
    );
    assert!(
        index
            .private_repos_of(&acc("lyna"))
            .ready_or_default()
            .contains(&winkle)
    );
}

#[test]
fn a_blocked_member_covers_nothing() {
    let shore = shore();
    let meta = Repo::open(&shore.world.meta_path).unwrap();
    CobStore::new(&meta)
        .create(
            &meta_home(),
            &BlocklistChange::Add(grant("lyna", "nel", 4)),
            &shore.world.signer,
            at(4),
        )
        .unwrap();
    let index = ready(&shore);
    let mussel = repo_did("mussel");

    index.renew_lease(&acc("lyna"), at(1_000));

    assert_eq!(
        index.take_unsaved_leases(at(1_000)),
        None,
        "a blocked member's renewal stores nothing, or it covers again once they're unbanned"
    );
    assert_eq!(
        index.lease_covers(&mussel, at(1_001)),
        Resolved::Ready(false)
    );
    assert_eq!(live(&index, at(1_001)), Resolved::Ready(vec![]));
    assert_eq!(
        index.private_repos_of(&acc("lyna")),
        Resolved::Ready(vec![])
    );

    index.renew_lease(&acc("nel"), at(1_000));
    assert_eq!(
        index.lease_covers(&mussel, at(1_001)),
        Resolved::Ready(true),
        "the unblocked owner still covers the repo the blocked collaborator is in"
    );
}

#[test]
fn a_renewal_inside_the_hour_changes_nothing() {
    let shore = shore();
    let index = ready(&shore);
    let nel = acc("nel");

    index.renew_lease(&nel, at(1_000));
    let first = index.take_unsaved_leases(at(1_000)).unwrap();
    index.renew_lease(&nel, at(1_000 + 3_599));

    assert_eq!(index.take_unsaved_leases(at(1_000)), None);
    assert_eq!(
        live(&index, at(1_000)),
        Resolved::Ready(vec![(repo_did("mussel"), ttl_from(1_000))])
    );

    index.renew_lease(&nel, at(1_000 + 3_600));

    assert_eq!(
        live(&index, at(1_000)),
        Resolved::Ready(vec![(repo_did("mussel"), ttl_from(1_000 + 3_600))])
    );
    let second = index.take_unsaved_leases(at(1_000)).unwrap();
    assert_ne!(first, second);
}

#[test]
fn a_stranger_renewing_stores_nothing() {
    let shore = shore();
    let index = ready(&shore);

    index.renew_lease(&acc("urchin"), at(1_000));
    index.renew_lease(&acc("cowrie"), at(1_000));

    assert_eq!(index.take_unsaved_leases(at(1_000)), None);
    assert_eq!(live(&index, at(1_000)), Resolved::Ready(vec![]));
}

#[test]
fn an_owner_of_only_public_repos_stores_nothing() {
    let shore = shore();
    let cowrie = repo_did("cowrie");
    shore.world.layout.create(&cowrie).unwrap();
    shore.world.on_meta(
        shore.registry,
        &RegistryChange::Register(registration("cowrie", "cowrie", &cowrie, 5)),
        5,
    );
    let index = ready(&shore);

    index.renew_lease(&acc("cowrie"), at(1_000));

    assert_eq!(index.take_unsaved_leases(at(1_000)), None);
}

#[test]
fn nothing_answers_while_the_index_is_warming() {
    let shore = shore();
    let index = shore.world.index();
    let mussel = repo_did("mussel");

    index.renew_lease(&acc("nel"), at(1_000));

    assert_eq!(index.lease_covers(&mussel, at(1_000)), Resolved::Warming);
    assert_eq!(live(&index, at(1_000)), Resolved::Warming);
    assert_eq!(index.private_repos_of(&acc("nel")), Resolved::Warming);
    assert_eq!(
        index.take_unsaved_leases(at(1_000)),
        None,
        "a renewal before the registry is read can't tell a member from a stranger"
    );
}

#[test]
fn a_public_repo_is_not_a_lease_question() {
    let shore = shore();
    let index = ready(&shore);
    index.renew_lease(&acc("nel"), at(1_000));

    assert_eq!(
        index.lease_covers(&repo_did("limpet"), at(1_000)),
        Resolved::Ready(false)
    );
    assert_eq!(
        index.lease_covers(&repo_did("whelk"), at(1_000)),
        Resolved::Ready(false)
    );
}

#[test]
fn the_listings_agree_with_the_coverage_rule() {
    let shore = shore();
    let index = ready(&shore);
    let (mussel, winkle) = (repo_did("mussel"), repo_did("winkle"));

    index.renew_lease(&acc("nel"), at(1_000));
    index.renew_lease(&acc("lyna"), at(9_000));
    index.renew_lease(&acc("olaren"), at(5_000));

    let covered = live(&index, at(10_000)).ready_or_default();
    assert_eq!(
        covered,
        vec![
            (mussel.clone(), ttl_from(9_000)),
            (winkle.clone(), ttl_from(5_000))
        ],
        "mussel keeps its latest member's expiry"
    );
    for repo in [&mussel, &winkle] {
        assert_eq!(index.lease_covers(repo, at(10_000)), Resolved::Ready(true));
    }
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
        Resolved::Ready(vec![winkle.clone()])
    );
    assert_eq!(
        index.private_repos_of(&acc("urchin")),
        Resolved::Ready(vec![])
    );

    assert_eq!(
        live(&index, ttl_from(5_000)).ready_or_default(),
        vec![(mussel, ttl_from(9_000))],
        "olaren's lease has lapsed so winkle drops out"
    );
}

#[test]
fn a_repo_that_turns_over_to_a_new_owner_follows_the_owner() {
    let shore = shore();
    let index = ready(&shore);
    let mussel = repo_did("mussel");
    index.renew_lease(&acc("nel"), at(1_000));
    index.renew_lease(&acc("olaren"), at(1_000));

    shore.world.on_meta(
        shore.registry,
        &private("olaren", "mussel", &mussel, 20),
        20,
    );
    index.refresh_registry().unwrap();

    assert_eq!(
        index.private_repos_of(&acc("nel")),
        Resolved::Ready(vec![]),
        "nel owned mussel until the re-register"
    );
    assert_eq!(
        index.private_repos_of(&acc("olaren")),
        Resolved::Ready(vec![mussel.clone(), repo_did("winkle")])
    );
    assert_eq!(
        index.lease_covers(&mussel, at(1_001)),
        Resolved::Ready(true)
    );
}

#[test]
fn a_repo_that_goes_public_or_away_leaves_the_listings() {
    let shore = shore();
    let index = ready(&shore);
    let (mussel, winkle) = (repo_did("mussel"), repo_did("winkle"));
    index.renew_lease(&acc("nel"), at(1_000));
    index.renew_lease(&acc("olaren"), at(1_000));

    shore.world.on_meta(
        shore.registry,
        &RegistryChange::Register(registration("nel", "mussel", &mussel, 20)),
        20,
    );
    shore.world.on_meta(
        shore.registry,
        &RegistryChange::Deregister(knot_cobs::RepoRef {
            owner: common::own("olaren"),
            rkey: common::rkey("winkle"),
        }),
        21,
    );
    index.refresh_registry().unwrap();

    assert_eq!(live(&index, at(1_001)), Resolved::Ready(vec![]));
    assert_eq!(index.private_repos_of(&acc("nel")), Resolved::Ready(vec![]));
    assert_eq!(
        index.private_repos_of(&acc("olaren")),
        Resolved::Ready(vec![])
    );
    assert_eq!(
        index.lease_covers(&winkle, at(1_001)),
        Resolved::Ready(false)
    );
}

#[test]
fn leases_survive_a_dump_and_a_load_but_expired_ones_do_not() {
    let shore = shore();
    let index = ready(&shore);
    index.renew_lease(&acc("nel"), at(1_000));
    index.renew_lease(&acc("lyna"), at(1_000 + 2 * TTL));
    let dumped = index.take_unsaved_leases(at(1_000 + TTL + 1)).unwrap();
    assert_eq!(
        dumped.len(),
        1,
        "nel's lease had expired by the time of the dump"
    );

    let fresh = ready(&shore);
    fresh.load_leases(
        vec![
            LeaseRecord {
                account: acc("nel"),
                expires_at: ttl_from(1_000),
                renewed_at: at(1_000),
            },
            dumped[0].clone(),
        ],
        at(1_000 + TTL + 1),
    );

    assert_eq!(
        live(&fresh, at(1_000 + TTL + 1)),
        Resolved::Ready(vec![(repo_did("mussel"), dumped[0].expires_at)])
    );
}

#[test]
fn private_repos_answer_warming_until_collaborators_load() {
    let shore = shore();
    let index = shore.world.index();
    index.rebuild().unwrap();
    let mussel = repo_did("mussel");

    assert_eq!(index.lease_covers(&mussel, at(1_001)), Resolved::Warming);
    assert_eq!(index.private_repos_of(&acc("lyna")), Resolved::Warming);
    assert_eq!(index.covered_private_repos(at(1_001)), Resolved::Warming);

    index.warm_collaborators();
    index.renew_lease(&acc("lyna"), at(1_000));

    assert_eq!(
        index.private_repos_of(&acc("lyna")),
        Resolved::Ready(vec![mussel.clone()])
    );
    let covered = covered(&index, at(1_001));
    assert!(covered.unknown.is_empty());
    assert_eq!(covered.live, vec![(mussel, ttl_from(1_000))]);
}

#[test]
fn a_repo_whose_collaborators_fail_to_load_does_not_stall_the_others() {
    let shore = shore();
    let index = shore.world.index();
    index.rebuild().unwrap();
    let (mussel, winkle) = (repo_did("mussel"), repo_did("winkle"));
    let git = shore.world.layout.open(&mussel).unwrap();
    CobStore::new(&git)
        .create(
            &CobHome::from(&mussel),
            &CollaboratorsChange::Add(grant("urchin", "nel", 12)),
            &shore.world.signer,
            at(12),
        )
        .unwrap();
    assert_eq!(
        index.warm_collaborators(),
        1,
        "mussel has two collaborator cobs"
    );
    index.renew_lease(&acc("olaren"), at(1_000));

    let covered = covered(&index, at(1_001));
    assert_eq!(covered.unknown, vec![mussel]);
    assert_eq!(covered.live, vec![(winkle.clone(), ttl_from(1_000))]);
    assert_eq!(
        index.private_repos_of(&acc("olaren")),
        Resolved::Ready(vec![winkle])
    );
}

#[test]
fn a_renewal_never_shortens_a_longer_lease() {
    let shore = shore();
    let long = ready(&shore);
    long.renew_lease(&acc("nel"), at(1_000));
    let granted = long.take_unsaved_leases(at(1_000)).unwrap();

    let short = shore.world.index_with(IndexConfig {
        lease_ttl: LeaseTtl::from_days(1),
        ..IndexConfig::default()
    });
    short.rebuild().unwrap();
    short.warm_collaborators();
    short.load_leases(granted, at(1_000));
    short.renew_lease(&acc("nel"), at(1_000 + 3_600));

    assert_eq!(
        live(&short, at(1_000 + 3_600)),
        Resolved::Ready(vec![(repo_did("mussel"), ttl_from(1_000))])
    );
}
