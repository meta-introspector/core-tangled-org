use knot_cob::{ChangePayload, Checkpoint, CobHome, CobStore};
use knot_cobs::{
    CollaboratorsChange, MembersChange, Registration, RegistryChange, RepoRegistryCob,
};
use knot_git::{Layout, Repo};
use knot_index::{Index, Resolved};
use knot_runtime::{K256Signer, SeededEntropy};
use knot_types::{KnotId, RepoDid, RepoName};

mod common;
use common::{acc, at, grant, own, rkey};

#[test]
fn the_meta_repo_round_trips_every_projection_from_git() {
    let dir = tempfile::tempdir().unwrap();
    let layout = Layout::new(dir.path());
    let knot = KnotId::new("did:web:oyster.cafe").unwrap();
    let signer = K256Signer::generate(&SeededEntropy::new(1));

    let meta = layout.bootstrap_meta(&knot).unwrap();
    let store = CobStore::new(&meta);
    let members = store
        .create(
            &CobHome::from(&knot),
            &MembersChange::Add(grant("nel", "nel", 1)),
            &signer,
            at(1),
        )
        .unwrap();
    store
        .update(
            &CobHome::from(&knot),
            members.object,
            &MembersChange::Add(grant("olaren", "nel", 2)),
            &signer,
            at(2),
        )
        .unwrap();

    let repo = RepoDid::new("did:plc:squid").unwrap();
    let shadow = RepoDid::new("did:plc:feralpearl").unwrap();
    let registry = store
        .create(
            &CobHome::from(&knot),
            &RegistryChange::Register(Registration {
                owner: own("nel"),
                rkey: rkey("anemone"),
                name: RepoName::new("anemone").unwrap(),
                repo: repo.clone(),
                created_at: at(1),
                policy: knot_types::ContributionPolicy::default(),
                fostered: false,
                retired_at: None,
                visibility: knot_types::Visibility::default(),
                spindle: None,
            }),
            &signer,
            at(1),
        )
        .unwrap();
    store
        .update(
            &CobHome::from(&knot),
            registry.object,
            &RegistryChange::Register(Registration {
                owner: own("nel"),
                rkey: rkey("pearl"),
                name: RepoName::new("pearl").unwrap(),
                repo: shadow.clone(),
                created_at: at(2),
                policy: knot_types::ContributionPolicy::default(),
                fostered: true,
                retired_at: None,
                visibility: knot_types::Visibility::default(),
                spindle: None,
            }),
            &signer,
            at(2),
        )
        .unwrap();

    let git = layout.create(&repo).unwrap();
    CobStore::new(&git)
        .create(
            &CobHome::from(&repo),
            &CollaboratorsChange::Add(grant("lyna", "nel", 1)),
            &signer,
            at(1),
        )
        .unwrap();

    let meta_path = layout.meta_path(&knot).unwrap();
    let boot = || {
        let index = Index::new(meta_path.clone(), layout.clone());
        index.rebuild().unwrap();
        index.warm_collaborators();
        index
    };

    let first = boot();
    assert_eq!(first.effective_member(&acc("nel")), Resolved::Ready(true));
    assert_eq!(
        first.hosted_repos(),
        vec![shadow.clone(), repo.clone()],
        "registry should be able to host native and fostered repos"
    );
    assert_eq!(
        first.native_repos(),
        vec![repo.clone()],
        "PLC sweeper's candidateset shouldn't include fostered repos"
    );
    assert_eq!(
        first.effective_member(&acc("olaren")),
        Resolved::Ready(true)
    );
    assert_eq!(
        first.resolve_repo(&own("nel"), &rkey("anemone")),
        Resolved::Ready(Some(repo.clone()))
    );
    assert_eq!(
        first.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Ready(true)
    );

    let second = boot();
    ["nel", "olaren", "lyna", "stranger"]
        .into_iter()
        .for_each(|who| {
            assert_eq!(
                first.effective_member(&acc(who)),
                second.effective_member(&acc(who))
            );
            assert_eq!(
                first.effective_collaborator(&repo, &acc(who)),
                second.effective_collaborator(&repo, &acc(who)),
            );
        });
    assert_eq!(
        first.resolve_repo(&own("nel"), &rkey("anemone")),
        second.resolve_repo(&own("nel"), &rkey("anemone")),
    );
    assert_eq!(
        second.native_repos(),
        vec![repo.clone()],
        "a rebuilt index still leaves the fostered repo out of the sweeper's candidates"
    );
}

#[test]
fn when_rebuilding_we_save_checkpoint_that_can_be_used_later() {
    let world = common::World::new();
    let repo = RepoDid::new("did:plc:anemone").unwrap();
    let registry = world.seed_registry(&repo);
    let total = <RepoRegistryCob as Checkpoint>::SNAPSHOT_STRIDE.get();
    (1..total).for_each(|index| {
        world.register_extra(
            &RepoDid::new(format!("did:plc:repo{index:03}")).unwrap(),
            &format!("repo{index:03}"),
            registry,
        );
    });

    world.index().rebuild().unwrap();
    let meta = Repo::open(&world.meta_path).unwrap();
    let checkpoint = knot_cob::checkpoint_ref_name(&RegistryChange::type_name(), registry).unwrap();
    assert!(
        meta.find_ref(&checkpoint).unwrap().is_some(),
        "When rebuilding, we saved a registry checkpoint"
    );

    let rebooted = world.index();
    rebooted.rebuild().unwrap();
    assert_eq!(
        rebooted.hosted_repos().len(),
        total,
        "same exact length of checkpoint rebuild vs non-checkpoint"
    );
}
