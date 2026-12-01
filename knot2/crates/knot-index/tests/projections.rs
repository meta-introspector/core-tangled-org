use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use knot_cob::{ChangePayload, CobHome, CobStore, KnotAuthored, Record};
use knot_cobs::{CollaboratorsChange, MembersChange, RegistryChange, Removal, Rename, RepoRef};
use knot_git::{RefUpdate, Repo};
use knot_index::{
    Coverage, HostedCoverage, IndexConfig, IndexError, KeptAccounts, KeyBudget, KeyRecord,
    KeyReprieve, KeyReprieved, KeyTtl, Resolved, SocialEntryState, SocialResidencyBytes,
    SweepInterval,
};
use knot_types::{
    ClonePath, CobId, OfferedKey, RecordAddress, RecordCid, RefName, RepoDid, RepoName,
    SubjectNumber, Visibility,
};
use serde::{Deserialize, Serialize};

mod common;
use common::{
    NoteBody, NoteCob, World, acc, at, comment_at, comment_collection, comment_type_name,
    contribution_of, erased, grant, label_def_collection, label_set, meta_home, note_address,
    note_record, own, patch_at, patch_collection, patch_type_name, reaction_collection,
    registration, registration_with_name, repo_did, rkey, ticket_at, ticket_collection,
    ticket_type_name, tid,
};
use knot_record::reaction::ReactionKind;

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", content = "data", rename_all = "snake_case")]
enum BadMembers {
    Explode(u8),
}
impl ChangePayload for BadMembers {
    const TYPE: &'static str = "org.tangled.knot.member";
}
impl KnotAuthored for BadMembers {}

#[test]
fn a_concurrent_reader_never_sees_a_net_absent_subject() {
    let world = World::new();
    let object = world.seed_members();
    let index = Arc::new(world.index());
    index.rebuild().unwrap();
    assert_eq!(index.effective_member(&acc("teq")), Resolved::Ready(false));

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    store
        .update(
            &meta_home(),
            object,
            &MembersChange::Add(grant("teq", "nel", 10)),
            &world.signer,
            at(10),
        )
        .unwrap();
    (0..1000).for_each(|i| {
        store
            .update(
                &meta_home(),
                object,
                &MembersChange::Add(grant(&format!("f{i}"), "nel", 11 + i)),
                &world.signer,
                at(11 + i),
            )
            .unwrap();
    });
    store
        .update(
            &meta_home(),
            object,
            &MembersChange::Remove(Removal {
                subject: acc("teq"),
            }),
            &world.signer,
            at(20_000),
        )
        .unwrap();

    let done = Arc::new(AtomicBool::new(false));
    let leaked = Arc::new(AtomicBool::new(false));
    std::thread::scope(|scope| {
        let reader = Arc::clone(&index);
        let reader_done = Arc::clone(&done);
        let reader_leaked = Arc::clone(&leaked);
        scope.spawn(move || {
            while !reader_done.load(Ordering::Acquire) {
                if reader.effective_member(&acc("teq")) == Resolved::Ready(true) {
                    reader_leaked.store(true, Ordering::Release);
                }
            }
        });
        index.refresh_members().unwrap();
        done.store(true, Ordering::Release);
    });

    assert!(
        !leaked.load(Ordering::Acquire),
        "Net-absent subject is never written, so no reader can observe it mid-delta"
    );
    assert_eq!(index.effective_member(&acc("teq")), Resolved::Ready(false));
    assert_eq!(index.effective_member(&acc("f0")), Resolved::Ready(true));
    assert_eq!(index.effective_member(&acc("f999")), Resolved::Ready(true));
}

#[test]
fn a_concurrent_reader_never_sees_a_collaborator_grant_list_emptied_mid_refresh() {
    let world = World::new();
    let repo = repo_did("squid");
    world.seed_registry(&repo);
    let git = world.layout.create(&repo).unwrap();
    let store = CobStore::new(&git);
    let object = store
        .create(
            &CobHome::from(&repo),
            &CollaboratorsChange::Add(grant("anchor", "nel", 1)),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;
    (0..128).for_each(|i| {
        store
            .update(
                &CobHome::from(&repo),
                object,
                &CollaboratorsChange::Add(grant(&format!("c{i}"), "nel", 2 + i)),
                &world.signer,
                at(2 + i),
            )
            .unwrap();
    });

    let index = Arc::new(world.index());
    index.rebuild().unwrap();
    index.ensure_collaborators(&repo).unwrap();
    assert_eq!(
        index.effective_collaborator(&repo, &acc("anchor")),
        Resolved::Ready(true)
    );

    let done = Arc::new(AtomicBool::new(false));
    let leaked = Arc::new(AtomicBool::new(false));
    std::thread::scope(|scope| {
        let reader = Arc::clone(&index);
        let reader_done = Arc::clone(&done);
        let reader_leaked = Arc::clone(&leaked);
        let target = repo.clone();
        scope.spawn(move || {
            while !reader_done.load(Ordering::Acquire) {
                if reader.effective_collaborator(&target, &acc("anchor")) != Resolved::Ready(true) {
                    reader_leaked.store(true, Ordering::Release);
                }
            }
        });
        (0..500).for_each(|_| index.refresh_collaborators(&repo).unwrap());
        done.store(true, Ordering::Release);
    });

    assert!(
        !leaked.load(Ordering::Acquire),
        "a concurrent reader never sees anchor absent or warming mid-refresh, since the in-place \
            `mem::take` runs under the per-repo lock"
    );
    assert_eq!(
        index.effective_collaborator(&repo, &acc("anchor")),
        Resolved::Ready(true)
    );
}

fn cob_ref(type_name: &str, object: CobId) -> RefName {
    RefName::new(format!("refs/cobs/{type_name}/{}", object.oid())).unwrap()
}

#[test]
fn a_diverged_collaborators_tip_purges_the_grant_list_instead_of_serving_it_stale() {
    let world = World::new();
    let repo = repo_did("squid");
    world.seed_registry(&repo);
    let git = world.layout.create(&repo).unwrap();
    let store = CobStore::new(&git);
    let created = store
        .create(
            &CobHome::from(&repo),
            &CollaboratorsChange::Add(grant("lyna", "nel", 1)),
            &world.signer,
            at(1),
        )
        .unwrap();
    let tip = store
        .update(
            &CobHome::from(&repo),
            created.object,
            &CollaboratorsChange::Add(grant("bailey", "nel", 2)),
            &world.signer,
            at(2),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();
    index.ensure_collaborators(&repo).unwrap();
    assert_eq!(
        index.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Ready(true)
    );

    git.update_ref(&RefUpdate::Update {
        name: cob_ref(CollaboratorsChange::TYPE, created.object),
        old: tip.oid(),
        new: created.object.oid(),
    })
    .unwrap();

    assert!(
        index.refresh_collaborators(&repo).is_err(),
        "Tip that doesn't descend from the materialized tip anymore is structural error"
    );
    assert_eq!(
        index.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Warming,
        "diverged COB tip purges the grant list and fails closed without serving \
            pre-divergence collaborators"
    );
}

#[test]
fn a_diverged_members_tip_fails_closed_to_warming() {
    let world = World::new();
    let object = world.seed_members();
    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let tip = store
        .update(
            &meta_home(),
            object,
            &MembersChange::Add(grant("teq", "nel", 3)),
            &world.signer,
            at(3),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();
    assert_eq!(index.effective_member(&acc("nel")), Resolved::Ready(true));

    meta.update_ref(&RefUpdate::Update {
        name: cob_ref(MembersChange::TYPE, object),
        old: tip.oid(),
        new: object.oid(),
    })
    .unwrap();

    assert!(
        index.refresh_members().is_err(),
        "Tip that doesn't descend from the materialized tip anymore is structural error"
    );
    assert_eq!(index.coverage().members, Coverage::Warming);
    assert_eq!(
        index.effective_member(&acc("nel")),
        Resolved::Warming,
        "diverged members COB fails projection closed instead of serving stale members"
    );
}

#[test]
fn an_undecodable_change_fails_closed_with_no_partial_apply() {
    let world = World::new();
    let object = world.seed_members();
    let index = world.index();
    index.rebuild().unwrap();

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    store
        .update(
            &meta_home(),
            object,
            &MembersChange::Add(grant("teq", "nel", 3)),
            &world.signer,
            at(3),
        )
        .unwrap();
    store
        .update(
            &meta_home(),
            object,
            &BadMembers::Explode(0),
            &world.signer,
            at(4),
        )
        .unwrap();
    store
        .update(
            &meta_home(),
            object,
            &MembersChange::Remove(Removal {
                subject: acc("teq"),
            }),
            &world.signer,
            at(5),
        )
        .unwrap();

    assert!(matches!(
        index.refresh_members(),
        Err(IndexError::Decode { .. })
    ));

    assert_eq!(index.coverage().members, Coverage::Warming);
    assert_eq!(
        index.effective_member(&acc("teq")),
        Resolved::Warming,
        "no partial apply: teq from pre-error change was never committed"
    );
    assert_eq!(
        index.effective_member(&acc("nel")),
        Resolved::Warming,
        "structurally broken COB fails whole projection closed"
    );

    assert!(matches!(
        index.refresh_members(),
        Err(IndexError::Decode { .. })
    ));
    assert_eq!(index.coverage().members, Coverage::Warming);
}

#[test]
fn neither_registry_replay_hosts_a_deleted_did_again() {
    use knot_cob::Checkpoint;
    use knot_cobs::{RegistryError, RepoRegistryCob, mark_repo_deleted, register_repo};

    let world = World::new();
    let did = repo_did("clam");
    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let home = meta_home();
    let object = world.seed_registry(&did);
    let live = world.index();
    live.rebuild().unwrap();
    assert_eq!(live.owner_of(&did), Resolved::Ready(Some(own("nel"))));

    mark_repo_deleted(
        &store,
        &home,
        object,
        RepoRef {
            owner: own("nel"),
            rkey: rkey("anemone"),
        },
        did.clone(),
        &world.signer,
        at(2),
    )
    .unwrap();
    let rename = RegistryChange::Rename(Rename {
        owner: own("nel"),
        rkey: rkey("anemone"),
        name: RepoName::new("anemone").unwrap(),
        repo: did.clone(),
    });
    let later = RepoRegistryCob::SNAPSHOT_STRIDE.get() as i64 + 2;
    for n in 3..later {
        store
            .update(&home, object, &rename, &world.signer, at(n))
            .unwrap();
    }
    let (snapshot, _) = store.materialize::<RepoRegistryCob>(object).unwrap();
    assert!(snapshot.was_deleted(&did));
    let checkpoint = knot_cob::checkpoint_ref_name(&RegistryChange::type_name(), object).unwrap();
    assert!(meta.find_ref(&checkpoint).unwrap().is_some());

    let reused = registration("nel", "anemone", &did, later);
    assert!(matches!(
        register_repo(
            &store,
            &home,
            object,
            reused.clone(),
            &world.signer,
            at(later)
        ),
        Err(RegistryError::RepoDeleted)
    ));
    store
        .update(
            &home,
            object,
            &RegistryChange::Register(reused),
            &world.signer,
            at(later),
        )
        .unwrap();

    let (folded, _) = store.materialize::<RepoRegistryCob>(object).unwrap();
    assert!(folded.was_deleted(&did));
    assert!(folded.record_of(&did).is_none());
    live.refresh_registry().unwrap();
    let cold = world.index();
    cold.rebuild().unwrap();
    for index in [live, cold] {
        assert_eq!(index.was_deleted(&did), Resolved::Ready(true));
        assert_eq!(index.owner_of(&did), Resolved::Ready(None));
        assert_eq!(
            index.resolve_repo(&own("nel"), &rkey("anemone")),
            Resolved::Ready(None)
        );
    }
}

#[test]
fn deregister_purges_collaborators_fail_closed() {
    let world = World::new();
    let repo = repo_did("clam");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let registry = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration("nel", "anemone", &repo, 1)),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;

    let git = world.layout.create(&repo).unwrap();
    let cstore = CobStore::new(&git);
    cstore
        .create(
            &CobHome::from(&repo),
            &CollaboratorsChange::Add(grant("lyna", "nel", 1)),
            &world.signer,
            at(1),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();
    index.warm_collaborators();
    assert_eq!(
        index.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Ready(true)
    );

    store
        .update(
            &meta_home(),
            registry,
            &RegistryChange::Deregister(
                RepoRef {
                    owner: own("nel"),
                    rkey: rkey("anemone"),
                }
                .into(),
            ),
            &world.signer,
            at(2),
        )
        .unwrap();
    index.refresh_registry().unwrap();

    assert_eq!(
        index.resolve_repo(&own("nel"), &rkey("anemone")),
        Resolved::Ready(None)
    );
    assert_eq!(
        index.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Warming,
        "Deregistered repo's collaborators are purged and fail closed, not served stale"
    );
}

#[test]
fn a_renamed_repo_keeps_both_rkeys_and_its_collaborators() {
    let world = World::new();
    let repo = repo_did("squid");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let registry = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration("nel", "anemone", &repo, 1)),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;

    let git = world.layout.create(&repo).unwrap();
    CobStore::new(&git)
        .create(
            &CobHome::from(&repo),
            &CollaboratorsChange::Add(grant("lyna", "nel", 1)),
            &world.signer,
            at(1),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();
    index.warm_collaborators();
    assert_eq!(index.rkey_of(&repo), Resolved::Ready(Some(rkey("anemone"))));

    store
        .update(
            &meta_home(),
            registry,
            &RegistryChange::Rename(Rename {
                owner: own("nel"),
                rkey: rkey("barnacle"),
                name: RepoName::new("barnacle").unwrap(),
                repo: repo.clone(),
            }),
            &world.signer,
            at(2),
        )
        .unwrap();
    index.refresh_registry().unwrap();

    assert_eq!(
        index.resolve_repo(&own("nel"), &rkey("anemone")),
        Resolved::Ready(Some(repo.clone())),
        "Prior rkey keeps resolving as alias after rename is delta-applied"
    );
    assert_eq!(
        index.resolve_repo(&own("nel"), &rkey("barnacle")),
        Resolved::Ready(Some(repo.clone()))
    );
    assert_eq!(
        index.rkey_of(&repo),
        Resolved::Ready(Some(rkey("barnacle"))),
        "New rkey is canonical"
    );
    assert_eq!(
        index.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Ready(true),
        "Rename never evacuates repo, so its collaborators survive"
    );

    store
        .update(
            &meta_home(),
            registry,
            &RegistryChange::Deregister(
                RepoRef {
                    owner: own("nel"),
                    rkey: rkey("anemone"),
                }
                .into(),
            ),
            &world.signer,
            at(3),
        )
        .unwrap();
    index.refresh_registry().unwrap();
    assert_eq!(
        index.resolve_repo(&own("nel"), &rkey("barnacle")),
        Resolved::Ready(None),
        "Deregistering through retained alias removes repo and every alias"
    );
    assert_eq!(
        index.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Warming,
        "Deregistered repo's collaborators are evacuated"
    );
}

#[test]
fn a_repo_moved_within_one_delta_is_not_evacuated() {
    let world = World::new();
    let repo = repo_did("squid");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let registry = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration("nel", "anemone", &repo, 1)),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;

    let git = world.layout.create(&repo).unwrap();
    CobStore::new(&git)
        .create(
            &CobHome::from(&repo),
            &CollaboratorsChange::Add(grant("lyna", "nel", 1)),
            &world.signer,
            at(1),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();
    index.warm_collaborators();
    assert_eq!(
        index.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Ready(true)
    );

    store
        .update(
            &meta_home(),
            registry,
            &RegistryChange::Deregister(
                RepoRef {
                    owner: own("nel"),
                    rkey: rkey("anemone"),
                }
                .into(),
            ),
            &world.signer,
            at(2),
        )
        .unwrap();
    store
        .update(
            &meta_home(),
            registry,
            &RegistryChange::Register(registration("nel", "barnacle", &repo, 3)),
            &world.signer,
            at(3),
        )
        .unwrap();
    index.refresh_registry().unwrap();

    assert_eq!(
        index.resolve_repo(&own("nel"), &rkey("anemone")),
        Resolved::Ready(None)
    );
    assert_eq!(
        index.resolve_repo(&own("nel"), &rkey("barnacle")),
        Resolved::Ready(Some(repo.clone()))
    );
    assert_eq!(
        index.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Ready(true),
        "deregister and re-register within single delta leaves repo hosted, so its collaborators survive"
    );
}

#[test]
fn recording_and_retaining_track_who_still_publishes_each_key() {
    let world = World::new();
    let index = world.index();
    let key = |i: u32| OfferedKey::from_bytes(i.to_le_bytes().to_vec());

    index
        .keys()
        .record(&acc("nel"), vec![key(0), key(1)], hour(0));
    index
        .keys()
        .record(&acc("nel"), vec![key(1), key(2)], hour(0));
    assert_eq!(
        index.owner_of_key(&key(0), at(0)),
        Resolved::Ready(None),
        "A key the account stopped publishing stops resolving to it"
    );
    assert_eq!(
        index.owner_of_key(&key(1), at(0)),
        Resolved::Ready(Some(acc("nel"))),
        "A key present in both sets survives the replacement"
    );

    index
        .keys()
        .record(&acc("cuttle"), vec![key(1), key(3)], hour(0));
    assert_eq!(
        index
            .keys()
            .publisher_among(&[acc("cuttle")], &key(1), at(0)),
        Some(acc("cuttle")),
        "a deploy key two accounts publish must answer for the candidate that may push here, \
            whichever of them the knot happened to read first"
    );
    assert_eq!(
        index.keys().publisher_among(&[acc("teq")], &key(1), at(0)),
        None,
        "The key mustn't answer for an account that doesn't publish it"
    );

    index.keys().retain(&KeptAccounts::new(vec![acc("nel")]));
    assert_eq!(
        index.owner_of_key(&key(3), at(0)),
        Resolved::Ready(None),
        "An account outside the grant set has its keys released"
    );
    assert_eq!(
        index.owner_of_key(&key(1), at(0)),
        Resolved::Ready(Some(acc("nel"))),
        "one account leaving the grant set mustn't take a shared deploy key away from the \
            account that still publishes it"
    );

    index.keys().record(&acc("nel"), vec![key(2)], hour(0));
    assert_eq!(
        index.owner_of_key(&key(1), at(0)),
        Resolved::Ready(None),
        "With its last publisher not offering it anymore, the key stops answering for anybody"
    );
}

#[test]
fn full_budget_reports_unheld_readings_and_then_stops_growing_entirely() {
    let world = World::new();
    let index = world.index_within(KeyBudget::from_bytes(560));
    let fat = |seed: u8| OfferedKey::from_bytes(vec![seed; 48]);

    assert_eq!(
        index.keys().record(&acc("nel"), vec![fat(1)], hour(0)),
        KeyRecord::Stored
    );
    assert!(
        !index.keys().any_unheld(),
        "A set that kept every reading it took can vouch for its misses"
    );

    assert_eq!(
        index.keys().record(&acc("cuttle"), vec![fat(2)], hour(0)),
        KeyRecord::Unheld,
        "a budget too small for another account's keys still has room to record that the \
            knot read the account"
    );
    assert!(
        index.keys().any_unheld(),
        "a reading the budget couldn't fit means an unknown key may still belong to a \
            candidate, so the handshake must defer to the push check instead of refusing"
    );
    assert!(
        !index.keys().is_fresh(&acc("cuttle"), at(0)),
        "the refused account stays stale, so the fill keeps reporting the set incomplete and \
            the knot keeps checking its pushes against its PDS"
    );
    assert_eq!(
        index.owner_of_key(&fat(2), at(0)),
        Resolved::Ready(None),
        "A key the budget refused mustn't answer for anybody"
    );

    assert_eq!(
        index.keys().record(&acc("teq"), vec![fat(3)], hour(0)),
        KeyRecord::Saturated,
        "A knot whose grant set publishes more key bytes than it budgeted for must stop growing"
    );
    assert_eq!(
        index.owner_of_key(&fat(1), at(0)),
        Resolved::Ready(Some(acc("nel"))),
        "Refusing the accounts that didn't fit mustn't release the accounts already on file"
    );

    index.keys().retain(&KeptAccounts::new(vec![acc("cuttle")]));
    assert!(
        index.keys().any_unheld(),
        "Releasing a different account mustn't clear the report while the unheld reading stays"
    );
    assert_eq!(
        index.keys().record(&acc("cuttle"), vec![fat(2)], hour(0)),
        KeyRecord::Stored,
        "The budget frees up with the accounts that leave the grant set"
    );
    assert!(
        !index.keys().any_unheld(),
        "with every reading back on file the handshake can refuse unknown keys outright"
    );

    assert_eq!(
        index.keys().record(&acc("teq"), vec![fat(3)], hour(0)),
        KeyRecord::Unheld
    );
    assert_eq!(
        index
            .keys()
            .reprieve(&acc("teq"), at(21_601), grace(), hour(21_601)),
        KeyReprieved::Exhausted
    );
    assert!(
        !index.keys().any_unheld(),
        "an account the knot gave up rereading is recorded with an empty key set, so its \
            unheld reading mustn't keep the handshake open"
    );
}

#[test]
fn a_pass_renews_at_the_lease_halfway_and_rereads_once_per_miss_outside_the_floor() {
    let (_world, index) = materialized();
    index
        .keys()
        .record(&acc("nel"), vec![OfferedKey::from_bytes(vec![7])], hour(0));

    assert!(
        matches!(index.keys().work(at(0), sweep()), Resolved::Ready(work)
            if work.due.is_empty() && work.suspected.is_empty()),
        "with every account's keys read inside the ttl the fill won't fetch anything"
    );

    index.keys().note_miss();
    let Resolved::Ready(work) = index.keys().work(at(100), sweep()) else {
        panic!("The registry is materialized, so the knot knows who may push");
    };
    assert_eq!(
        work.suspected.len(),
        1,
        "A key the accounts on file don't publish is the only evidence the knot gets that an \
            account published a new key, so the next pass must reread rather than wait out the TTL"
    );
    assert!(
        work.due.is_empty(),
        "a reread a stranger asked for must stay separate from the reads coverage waits on, or \
            the knot spends a whole pass on it without renewing anything"
    );
    assert!(
        matches!(index.keys().work(at(100), sweep()), Resolved::Ready(work) if work.suspected.is_empty()),
        "one miss is worth one reread, so a stranger offering keys can't set the fill's pace"
    );

    index.keys().note_miss();
    assert!(
        matches!(index.keys().work(at(159), sweep()), Resolved::Ready(work) if work.suspected.is_empty()),
        "a stranger can offer an unsigned key for free, so a knot that swept a moment ago \
            mustn't spend another read at every PDS in the grant set"
    );
    assert!(
        matches!(index.keys().work(at(160), sweep()), Resolved::Ready(work) if work.suspected.len() == 1),
        "the miss the floor delayed is honored once the floor has passed, so a key published \
            between passes is still picked up"
    );

    assert!(
        matches!(index.keys().work(at(1_799), sweep()), Resolved::Ready(work) if work.due.is_empty()),
        "an account inside the first half of its lease is left alone"
    );
    let Resolved::Ready(work) = index.keys().work(at(1_800), sweep()) else {
        panic!("The registry is materialized, so the knot knows who may push");
    };
    assert_eq!(
        work.due.len(),
        1,
        "the fill renews at the halfway mark, so a pass no longer than the lease it is working \
            to finishes before anything expires"
    );
    assert!(
        work.complete,
        "the lease the account still has answers for it, so a knot busy renewing keeps \
            refusing keys the accounts on file don't publish instead of opening the handshake \
                to every stranger"
    );
}

#[test]
fn an_unmaterialized_repo_keeps_the_pass_partial_and_an_unopenable_repo_never_grants() {
    let world = World::new();
    let created = repo_did("squid");
    let never_created = repo_did("limpet");
    world.layout.create(&created).unwrap();
    let registry = world.seed_registry(&created);
    world.register_owned(&never_created, "limpet", "cuttle", registry);
    let index = world.index();
    index.refresh_registry().unwrap();
    index.refresh_collaborators(&created).unwrap();

    let Resolved::Ready(work) = index.keys().work(at(0), sweep()) else {
        panic!(
            "One repo the knot hasn't materialized mustn't stop it filling the keys it can enumerate"
        );
    };
    assert_eq!(
        work.hosted,
        HostedCoverage::Partial { unread: 1 },
        "the pass must report it read less than the whole grant list, or it evicts the accounts it \
            couldn't enumerate"
    );
    assert!(
        !work.due.is_empty(),
        "the owner of the repo that did materialize still needs its keys read"
    );
    assert!(
        !work.complete,
        "a partial grant list mustn't read as complete, or the knot rejects a \
            pusher whose repo it couldn't read"
    );

    assert_eq!(
        index.warm_collaborators(),
        1,
        "the repo registered without ever being created is what the knot can't open"
    );
    let Resolved::Ready(work) = index.keys().work(at(0), sweep()) else {
        panic!("The registry is materialized, so the knot knows who may push");
    };
    assert_eq!(
        work.hosted,
        HostedCoverage::Whole,
        "a repo the knot can't open won't serve a push, so counting it as unread would leave \
            the set warming and the handshake open to every stranger for good"
    );
    assert_eq!(
        work.pushers.as_slice(),
        [acc("nel")],
        "only the repo the knot can open grants anybody"
    );

    index
        .keys()
        .record(&acc("nel"), vec![OfferedKey::from_bytes(vec![7])], hour(0));
    assert!(
        pushers_complete(&index, at(0)),
        "with the one readable repo's owner on file the set is complete, so the knot can go \
            back to refusing keys the accounts on file don't publish"
    );
}

#[test]
fn an_acl_write_puts_the_key_set_back_to_warming_even_mid_pass() {
    let (world, index) = materialized();
    index
        .keys()
        .record(&acc("nel"), vec![OfferedKey::from_bytes(vec![7])], hour(0));
    let Resolved::Ready(work) = index.keys().work(at(0), sweep()) else {
        panic!("The registry is materialized, so the knot knows who may push");
    };
    assert!(work.complete, "The one pusher's keys are on file");
    assert!(index.keys().claim_ready(&work, at(0)));
    assert_eq!(index.keys().coverage(), Coverage::Ready);

    let members = world.seed_members();
    index.refresh_members().unwrap();
    assert_eq!(
        index.keys().coverage(),
        Coverage::Warming,
        "the knot mustn't check a grant it has never read keys for against a set it calls \
            complete, or a new collaborator is refused until the next fill pass"
    );

    let Resolved::Ready(rereading) = index.keys().work(at(0), sweep()) else {
        panic!("The registry is materialized, so the knot knows who may push");
    };
    world.add_member(members, "teq", 5);
    index.refresh_members().unwrap();
    assert!(index.keys().claim_ready(&rereading, at(0)));
    assert_eq!(
        index.keys().coverage(),
        Coverage::Warming,
        "a pass claims the grant set it read, so a grant written while it was reading keys \
            mustn't count as covered, or whoever it grants is refused at the handshake"
    );
}

#[test]
fn a_social_refresh_leaves_the_key_set_covered() {
    let (world, repo, _) = kelp_ticket();
    world.seed_registry(&repo);
    let (index, social) = world.index().split_social();
    index.refresh_registry().unwrap();
    index.warm_collaborators();
    index
        .keys()
        .record(&acc("nel"), vec![OfferedKey::from_bytes(vec![7])], hour(0));
    claim_ready(&index);
    let before = index.generation();
    social.for_repo(&repo).refresh().unwrap();
    social.for_repo(&repo).ensure().unwrap();
    assert_ne!(
        index.generation(),
        before,
        "a social refresh still counts as the index changing"
    );
    assert_eq!(
        index.keys().coverage(),
        Coverage::Ready,
        "tickets and comments don't change who may push, so they mustn't send the key set back \
            to warming and wake keyfill"
    );
}

#[test]
fn an_account_the_budget_cant_fit_is_checked_against_its_pds_without_delaying_coverage() {
    let world = World::new();
    let hosted = repo_did("squid");
    let second = repo_did("limpet");
    world.layout.create(&hosted).unwrap();
    world.layout.create(&second).unwrap();
    let registry = world.seed_registry(&hosted);
    world.register_owned(&second, "limpet", "cuttle", registry);
    let index = world.index_within(KeyBudget::from_bytes(560));
    index.refresh_registry().unwrap();
    index.warm_collaborators();
    let fat = |seed: u8| OfferedKey::from_bytes(vec![seed; 48]);

    assert_eq!(
        index.keys().record(&acc("nel"), vec![fat(1)], hour(0)),
        KeyRecord::Stored
    );
    assert_eq!(
        index.keys().record(&acc("cuttle"), vec![fat(2)], hour(0)),
        KeyRecord::Unheld
    );
    assert!(
        pushers_complete(&index, at(0)),
        "a full budget mustn't leave the set warming for good, or the knot spends the rest of \
            its life accepting every key offered to it"
    );
    let Resolved::Ready(later) = index.keys().work(at(3_601), sweep()) else {
        panic!("The registry is materialized, so the knot knows who may push");
    };
    assert!(
        later.due.as_slice().contains(&acc("cuttle")),
        "the knot tries the account again once the lease runs out, so a budget that frees up \
            starts keeping its keys. Every pass until then costs one read rather than a reread \
                of the whole grant set"
    );
}

#[test]
fn a_key_read_outside_its_lease_stops_answering_for_its_publisher() {
    let world = World::new();
    let index = world.index();
    let key = OfferedKey::from_bytes(vec![7]);
    index.keys().record(&acc("nel"), vec![key.clone()], hour(0));

    assert_eq!(
        index.owner_of_key(&key, at(3_599)),
        Resolved::Ready(Some(acc("nel"))),
        "inside the lease the set answers for the account that published the key"
    );
    assert_eq!(
        index.keys().publisher_among(&[acc("nel")], &key, at(3_599)),
        Some(acc("nel"))
    );
    assert_eq!(
        index.owner_of_key(&key, at(3_601)),
        Resolved::Ready(None),
        "past the lease the knot no longer knows the account publishes the key, so a key \
            revoked while the fill was behind mustn't keep clearing the handshake"
    );
    assert_eq!(
        index.keys().publisher_among(&[acc("nel")], &key, at(3_601)),
        None,
        "a push check is bound by the same lease, or a key revoked while the fill was behind \
            keeps authorizing pushes"
    );
}

#[test]
fn a_warming_member_grant_list_still_yields_the_accounts_that_may_push() {
    let (_world, index) = materialized();

    let Resolved::Ready(work) = index.keys().work(at(0), sweep()) else {
        panic!("The registry is materialized, so the knot knows who may push");
    };
    assert_eq!(work.pushers.len(), 1, "The one hosted repo has one owner");
    assert_eq!(
        work.due.len(),
        1,
        "the owner of the one hosted repo may push and hasn't had its keys read yet"
    );
    assert!(
        work.members.is_warming(),
        "the knot still reads the push keys while the member grant list is warming"
    );
}

#[test]
fn the_sweep_retains_keys_a_push_recorded_for_a_collaborator() {
    let world = World::new();
    let repo = repo_did("squid");
    world.seed_collaborator(&repo, "lyna");
    world.seed_registry(&repo);
    let index = world.index();
    index.rebuild().unwrap();
    index.warm_collaborators();

    let kept = || match index.keys().work(at(0), sweep()).map(|work| work.members) {
        Resolved::Ready(Resolved::Ready(members)) => members.kept,
        _ => panic!("The registry or the member grant list is still warming"),
    };
    index
        .keys()
        .record(&acc("lyna"), vec![OfferedKey::from_bytes(vec![7])], hour(0));
    let vouching = kept();
    assert!(
        vouching.as_slice().contains(&acc("lyna")),
        "a collaborator may push, so the sweep keeps the keys a push already read"
    );

    index.keys().retain(&vouching);
    assert_eq!(
        index.owner_of_key(&OfferedKey::from_bytes(vec![7]), at(0)),
        Resolved::Ready(Some(acc("lyna"))),
        "retain kept the key, so owner_of_key still finds lyna between sweeps"
    );
}

#[test]
fn a_reprieve_coasts_on_the_last_read_until_its_budget_runs_out() {
    let (_world, index) = materialized();
    let key = OfferedKey::from_bytes(vec![7]);
    index.keys().record(&acc("nel"), vec![key.clone()], hour(0));

    assert_eq!(
        index
            .keys()
            .reprieve(&acc("nel"), at(10), grace(), hour(10)),
        KeyReprieved::Extended
    );
    assert!(
        index.keys().is_fresh(&acc("nel"), at(3_599)),
        "a reread the knot attempted early and couldn't finish mustn't cut the lease it already \
            has down to one retry, or a flaky PDS multiplies what the knot reads from it"
    );

    assert_eq!(
        index
            .keys()
            .reprieve(&acc("nel"), at(4_000), grace(), hour(4_000)),
        KeyReprieved::Extended
    );
    assert!(
        pushers_complete(&index, at(4_000)),
        "the reprieve keeps the keys the knot last read, so one unreachable PDS mustn't reopen \
            the knot to every offered key"
    );
    assert_eq!(
        index.owner_of_key(&key, at(4_000)),
        Resolved::Ready(Some(acc("nel")))
    );
    assert!(
        !index.keys().is_fresh(&acc("nel"), at(4_301)),
        "a reprieve is one retry's worth, so the knot tries the account again shortly"
    );

    assert_eq!(
        index
            .keys()
            .reprieve(&acc("nel"), at(21_500), grace(), hour(21_500)),
        KeyReprieved::Extended
    );
    assert!(
        !index.keys().is_fresh(&acc("nel"), at(21_600)),
        "the last reprieve before the budget runs out mustn't stretch past it"
    );

    assert_eq!(
        index
            .keys()
            .reprieve(&acc("nel"), at(21_601), grace(), hour(21_601)),
        KeyReprieved::Exhausted,
        "past the reprieve budget the knot stops coasting on keys it hasn't reread"
    );
    assert_eq!(
        index.owner_of_key(&key, at(21_601)),
        Resolved::Ready(None),
        "a key revoked while its PDS was unreachable mustn't keep authorizing pushes forever"
    );
}

#[test]
fn an_account_the_knot_never_reads_stops_delaying_the_whole_set() {
    let (_world, index) = materialized();
    let offered = OfferedKey::from_bytes(vec![7]);

    assert_eq!(
        index.keys().reprieve(&acc("nel"), at(0), grace(), hour(0)),
        KeyReprieved::Pending,
        "an account the knot has never managed to read is still unread after a reprieve"
    );
    assert!(
        !pushers_complete(&index, at(0)),
        "an unread account mustn't count toward a complete set, or the knot refuses the keys \
            the account publishes"
    );
    assert!(
        matches!(index.keys().work(at(299), sweep()), Resolved::Ready(work) if work.due.is_empty()),
        "a PDS that just refused the knot is left alone until the retry comes round"
    );
    assert!(
        matches!(index.keys().work(at(400), sweep()), Resolved::Ready(work) if work.due.len() == 1),
        "the knot retries an unread account every reprieve interval rather than every pass"
    );

    assert_eq!(
        index
            .keys()
            .reprieve(&acc("nel"), at(21_601), grace(), hour(21_601)),
        KeyReprieved::Exhausted,
        "the reprieve budget runs from the first failure, so a PDS that never answers stops \
            being a pending read"
    );
    assert!(
        pushers_complete(&index, at(21_601)),
        "one dead account mustn't keep the set warming forever, or the knot spends its whole \
            life accepting every key offered to it"
    );
    assert_eq!(
        index
            .keys()
            .publisher_among(&[acc("nel")], &offered, at(21_601)),
        None,
        "giving up on an account records what the knot knows, an empty key set"
    );
}

#[test]
fn concurrent_reads_of_one_account_never_leave_a_key_answering_for_a_set_it_left() {
    let world = World::new();
    let index = Arc::new(world.index());
    let hour = KeyTtl::from_secs(3_600).lease_from(at(0));
    let key = |i: u8| OfferedKey::from_bytes(vec![i]);

    (0..2_000u32).for_each(|round| {
        let first = key((round % 7) as u8);
        let second = key(7 + (round % 7) as u8);
        let start = std::sync::Barrier::new(6);
        std::thread::scope(|scope| {
            (0..6).for_each(|slot| {
                let index = Arc::clone(&index);
                let keys = match slot % 2 {
                    0 => vec![first.clone()],
                    _ => vec![second.clone()],
                };
                let start = &start;
                scope.spawn(move || {
                    start.wait();
                    index.keys().record(&acc("nel"), keys, hour)
                });
            });
        });

        [first, second].iter().for_each(|key| {
            let reverse = index.owner_of_key(key, at(0));
            let forward = index.keys().publisher_among(&[acc("nel")], key, at(0));
            assert_eq!(
                reverse,
                Resolved::Ready(forward),
                "a key the account no longer publishes must stop answering for it, or two reads \
                    arriving at once leave a revoked key authorizing pushes for good"
            );
        });
    });
}

fn materialized() -> (World, knot_index::Index) {
    let world = World::new();
    let repo = repo_did("squid");
    world.layout.create(&repo).unwrap();
    world.seed_registry(&repo);
    let index = world.index();
    index.refresh_registry().unwrap();
    index.warm_collaborators();
    (world, index)
}

fn grace() -> KeyReprieve {
    KeyReprieve::from_secs(300, 21_600)
}

fn hour(from: i64) -> knot_index::KeyLease {
    KeyTtl::from_secs(3_600).lease_from(at(from))
}

fn sweep() -> SweepInterval {
    SweepInterval::from_secs(60)
}

fn claim_ready(index: &knot_index::Index) {
    let Resolved::Ready(work) = index.keys().work(at(0), sweep()) else {
        panic!("The registry is materialized, so the knot knows who may push");
    };
    assert!(
        index.keys().claim_ready(&work, at(0)),
        "every pusher's keys are on file"
    );
}

fn pushers_complete(index: &knot_index::Index, now: knot_types::UnixSeconds) -> bool {
    matches!(index.keys().work(now, sweep()), Resolved::Ready(work) if work.complete)
}

fn path(raw: &str) -> ClonePath {
    ClonePath::parse(raw).unwrap()
}

#[test]
fn a_clone_path_resolves_by_name_when_the_record_key_is_a_tid() {
    let world = World::new();
    let repo = repo_did("squid");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration_with_name(
                "nel",
                "3mizfnpxii522",
                "substratum.cloud",
                &repo,
                1,
            )),
            &world.signer,
            at(1),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();

    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("substratum.cloud")),
        Resolved::Ready(Some(repo.clone())),
        "a PDS-native record key leaves the display name as the only human clone path"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("3mizfnpxii522")),
        Resolved::Ready(Some(repo.clone())),
        "the record key still resolves"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("substratum.cloud.git")),
        Resolved::Ready(Some(repo)),
        "the conventional .git suffix strips before the name lookup"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("periwinkle")),
        Resolved::Ready(None)
    );
}

#[test]
fn a_private_repo_is_hosted_but_not_public() {
    let world = World::new();
    let open = repo_did("limpet");
    let hidden = repo_did("mussel");
    let missing = repo_did("whelk");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration("nel", "limpet", &open, 1)),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;
    store
        .update(
            &meta_home(),
            object,
            &RegistryChange::Register(
                registration("nel", "mussel", &hidden, 2).with_visibility(Visibility::Private),
            ),
            &world.signer,
            at(2),
        )
        .unwrap();

    let index = world.index();
    assert_eq!(index.visibility_of(&open), Resolved::Warming);
    index.rebuild().unwrap();

    assert_eq!(
        index.visibility_of(&open),
        Resolved::Ready(Some(Visibility::Public))
    );
    assert_eq!(
        index.visibility_of(&hidden),
        Resolved::Ready(Some(Visibility::Private))
    );
    assert_eq!(index.visibility_of(&missing), Resolved::Ready(None));
    assert_eq!(index.hosted_repos(), vec![open.clone(), hidden.clone()]);
    assert_eq!(
        index.public_repos().map(|repos| repos
            .iter()
            .map(|public| public.repo().clone())
            .collect::<Vec<_>>()),
        Resolved::Ready(vec![open])
    );
}

#[test]
fn a_record_key_outranks_another_repos_name() {
    let world = World::new();
    let by_name = repo_did("limpet");
    let by_rkey = repo_did("mussel");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration_with_name(
                "nel", "limpet", "mussel", &by_name, 1,
            )),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;
    store
        .update(
            &meta_home(),
            object,
            &RegistryChange::Register(registration_with_name(
                "nel", "mussel", "scallop", &by_rkey, 2,
            )),
            &world.signer,
            at(2),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();

    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("mussel")),
        Resolved::Ready(Some(by_rkey)),
        "a record key match wins over another repo holding that string as its name"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("scallop")),
        Resolved::Ready(Some(repo_did("mussel")))
    );
}

#[test]
fn a_name_two_repos_share_resolves_to_the_older_registration() {
    let world = World::new();
    let first = repo_did("whelk");
    let second = repo_did("conch");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration_with_name(
                "nel",
                "3lubrptx57d22",
                "kelp",
                &first,
                1,
            )),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;
    store
        .update(
            &meta_home(),
            object,
            &RegistryChange::Register(registration_with_name(
                "nel",
                "3mqydma3re27z",
                "kelp",
                &second,
                2,
            )),
            &world.signer,
            at(2),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();

    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("kelp")),
        Resolved::Ready(Some(first.clone())),
        "a contested name resolves to whichever repo registered first, ordered by \
            created_at so a cold seed and an incremental replay agree"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("3lubrptx57d22")),
        Resolved::Ready(Some(first)),
        "each record key stays unambiguous"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("3mqydma3re27z")),
        Resolved::Ready(Some(second)),
        "the repo that lost the name is still reachable by its record key"
    );
}

#[test]
fn a_repo_registered_later_never_takes_a_contested_name_by_renaming_onto_it() {
    let world = World::new();
    let holder = repo_did("whelk");
    let latecomer = repo_did("conch");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration_with_name(
                "nel",
                "3lubrptx57d22",
                "kelp",
                &holder,
                1,
            )),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;
    store
        .update(
            &meta_home(),
            object,
            &RegistryChange::Register(registration_with_name(
                "nel",
                "3mqydma3re27z",
                "uni",
                &latecomer,
                2,
            )),
            &world.signer,
            at(2),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();

    store
        .update(
            &meta_home(),
            object,
            &RegistryChange::Rename(Rename {
                owner: own("nel"),
                rkey: rkey("3mqydma3re27z"),
                name: RepoName::new("kelp").unwrap(),
                repo: latecomer.clone(),
            }),
            &world.signer,
            at(3),
        )
        .unwrap();
    index.refresh_registry().unwrap();

    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("kelp")),
        Resolved::Ready(Some(holder)),
        "a rename keeps the repo's original created_at, so renaming onto a name \
            another repo registered earlier can't take it"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("uni")),
        Resolved::Ready(None),
        "the renamed repo's previous name stops resolving"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("3mqydma3re27z")),
        Resolved::Ready(Some(latecomer))
    );
}

#[test]
fn deregistering_the_older_registration_moves_a_shared_name_to_the_survivor() {
    let world = World::new();
    let first = repo_did("whelk");
    let survivor = repo_did("conch");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration_with_name(
                "nel",
                "3lubrptx57d22",
                "kelp",
                &first,
                1,
            )),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;
    store
        .update(
            &meta_home(),
            object,
            &RegistryChange::Register(registration_with_name(
                "nel",
                "3mqydma3re27z",
                "kelp",
                &survivor,
                2,
            )),
            &world.signer,
            at(2),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("kelp")),
        Resolved::Ready(Some(first)),
        "the name resolves to the older registration while both exist"
    );

    store
        .update(
            &meta_home(),
            object,
            &RegistryChange::Deregister(
                RepoRef {
                    owner: own("nel"),
                    rkey: rkey("3lubrptx57d22"),
                }
                .into(),
            ),
            &world.signer,
            at(3),
        )
        .unwrap();
    index.refresh_registry().unwrap();

    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("kelp")),
        Resolved::Ready(Some(survivor)),
        "the name resolves to the remaining repo once the older one is deregistered"
    );
}

#[test]
fn a_rename_moves_name_resolution_off_the_old_name() {
    let world = World::new();
    let repo = repo_did("squid");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration_with_name(
                "nel",
                "3mizfnpxii522",
                "anemone",
                &repo,
                1,
            )),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;

    let index = world.index();
    index.rebuild().unwrap();
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("anemone")),
        Resolved::Ready(Some(repo.clone()))
    );

    store
        .update(
            &meta_home(),
            object,
            &RegistryChange::Rename(Rename {
                owner: own("nel"),
                rkey: rkey("3mizfnpxii522"),
                name: RepoName::new("barnacle").unwrap(),
                repo: repo.clone(),
            }),
            &world.signer,
            at(2),
        )
        .unwrap();
    index.refresh_registry().unwrap();

    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("barnacle")),
        Resolved::Ready(Some(repo.clone())),
        "the new name resolves after a rename that keeps the record key"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("anemone")),
        Resolved::Ready(None),
        "the superseded name stops resolving"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("3mizfnpxii522")),
        Resolved::Ready(Some(repo))
    );
}

#[test]
fn a_rename_that_changes_only_the_record_key_keeps_the_name_resolving() {
    let world = World::new();
    let repo = repo_did("squid");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration_with_name(
                "nel",
                "3lubrptx57d22",
                "kelp",
                &repo,
                1,
            )),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;

    let index = world.index();
    index.rebuild().unwrap();

    store
        .update(
            &meta_home(),
            object,
            &RegistryChange::Rename(Rename {
                owner: own("nel"),
                rkey: rkey("3mqydma3re27z"),
                name: RepoName::new("kelp").unwrap(),
                repo: repo.clone(),
            }),
            &world.signer,
            at(2),
        )
        .unwrap();
    index.refresh_registry().unwrap();

    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("kelp")),
        Resolved::Ready(Some(repo.clone())),
        "the unchanged name survives a rename that swaps the record key"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("3mqydma3re27z")),
        Resolved::Ready(Some(repo.clone()))
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("3lubrptx57d22")),
        Resolved::Ready(Some(repo)),
        "the superseded record key keeps resolving through its retained alias"
    );
}

#[test]
fn seeding_and_replaying_agree_on_name_resolution() {
    let world = World::new();
    let first = repo_did("whelk");
    let second = repo_did("conch");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration_with_name(
                "nel",
                "3lubrptx57d22",
                "kelp",
                &first,
                1,
            )),
            &world.signer,
            at(1),
        )
        .unwrap()
        .object;

    let replayed = world.index();
    replayed.rebuild().unwrap();

    store
        .update(
            &meta_home(),
            object,
            &RegistryChange::Register(registration_with_name(
                "nel",
                "3mqydma3re27z",
                "uni",
                &second,
                2,
            )),
            &world.signer,
            at(2),
        )
        .unwrap();
    replayed.refresh_registry().unwrap();

    let seeded = world.index();
    seeded.rebuild().unwrap();

    ["kelp", "uni", "3lubrptx57d22", "3mqydma3re27z", "nautilus"]
        .into_iter()
        .for_each(|segment| {
            assert_eq!(
                replayed.resolve_clone_path(&own("nel"), &path(segment)),
                seeded.resolve_clone_path(&own("nel"), &path(segment)),
                "incremental replay and a cold seed disagree on {segment}"
            );
        });
}

#[test]
fn a_name_differing_from_its_record_key_only_by_case_resolves() {
    let world = World::new();
    let repo = repo_did("squid");

    let meta = Repo::open(&world.meta_path).unwrap();
    let store = CobStore::new(&meta);
    store
        .create(
            &meta_home(),
            &RegistryChange::Register(registration_with_name(
                "nel",
                "runic_lang",
                "Runic_lang",
                &repo,
                1,
            )),
            &world.signer,
            at(1),
        )
        .unwrap();

    let index = world.index();
    index.rebuild().unwrap();

    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("Runic_lang")),
        Resolved::Ready(Some(repo.clone())),
        "the appview lowercases the record key but keeps the display name's case, \
            so the mixed-case path resolves by name"
    );
    assert_eq!(
        index.resolve_clone_path(&own("nel"), &path("runic_lang")),
        Resolved::Ready(Some(repo)),
        "the lowercased record key still resolves"
    );
}

fn kelp_ticket() -> (World, RepoDid, CobId) {
    let world = World::new();
    let repo = repo_did("squid");
    let object = world.ticket(&repo, "3lubrptx57d22", &acc("nel"), 1, "kelp", 10);
    (world, repo, object)
}

fn materialized_kelp() -> (World, RepoDid, CobId, knot_index::SocialIndex) {
    let (world, repo, object) = kelp_ticket();
    let index = world.social();
    index.for_repo(&repo).refresh().unwrap();
    (world, repo, object, index)
}

fn assert_projections_agree(
    incremental: &knot_index::SocialIndex,
    cold: &knot_index::SocialIndex,
    repo: &RepoDid,
    objects: &[CobId],
    addresses: &[RecordAddress],
) {
    let (incremental, cold) = (incremental.for_repo(repo), cold.for_repo(repo));
    [
        ticket_collection(),
        comment_collection(),
        reaction_collection(),
        label_def_collection(),
        patch_collection(),
    ]
    .into_iter()
    .for_each(|collection| {
        assert_eq!(
            incremental.of_kind(&collection),
            cold.of_kind(&collection),
            "Incremental replay and cold rebuild mustn't disagree about which {collection} objects exist"
        );
        assert_eq!(
            incremental.next_subject_number(&collection),
            cold.next_subject_number(&collection),
            "nor must they disagree about the next number {collection} hands out"
        );
    });
    assert_eq!(
        incremental.structure(),
        cold.structure(),
        "bytes repository has are the same, whichever way projection got there"
    );
    assert_eq!(
        incremental.entries(),
        cold.entries(),
        "and so should every object's address and serving state"
    );
    objects.iter().for_each(|object| {
        assert_eq!(incremental.address_of(*object), cold.address_of(*object));
    });
    addresses.iter().for_each(|at| {
        assert_eq!(
            incremental.object_at(at),
            cold.object_at(at),
            "incremental replay, and cold replay, disagree about which object serves at {at}"
        );
        assert_eq!(
            incremental.children_of(at),
            cold.children_of(at),
            "Incremental replay and cold replay disagree about children of {at}"
        );
        assert_eq!(
            incremental.labels_of(at),
            cold.labels_of(at),
            "Incremental replay and cold replay disagree about the current labels on {at}"
        );
        [
            ticket_collection(),
            comment_collection(),
            reaction_collection(),
            patch_collection(),
        ]
        .into_iter()
        .for_each(|collection| {
            assert_eq!(
                incremental.latest_child(at, &collection),
                cold.latest_child(at, &collection),
                "Incremental replay and cold rebuild mustn't disagree about the latest \
                        {collection} under {at}"
            );
        });
    });
}

#[test]
fn social_projection_answers_by_address_by_kind_and_by_parent() {
    let (world, repo, issue_object) = kelp_ticket();
    let second_object = world.ticket(&repo, "3lubrptx57d33", &acc("olaren"), 2, "urchin", 20);
    let comment_object = world.comment(
        &repo,
        "3lubrptx57d44",
        &acc("nel"),
        1,
        &ticket_at("3lubrptx57d22"),
        "kelp reply",
        30,
    );

    let index = world.social();
    index.for_repo(&repo).refresh().unwrap();

    assert_eq!(
        index.for_repo(&repo).object_at(&ticket_at("3lubrptx57d22")),
        Resolved::Ready(Some(issue_object)),
        "Rkey resolves to object that materializes there"
    );
    assert_eq!(
        index.for_repo(&repo).address_of(issue_object),
        Resolved::Ready(Some(ticket_at("3lubrptx57d22"))),
        "and object resolves back to its address"
    );
    assert_eq!(
        index.for_repo(&repo).of_kind(&ticket_collection()),
        Resolved::Ready(vec![issue_object, second_object]),
        "Kind must read in write order: number first, then createdAt"
    );
    assert_eq!(
        index.for_repo(&repo).of_kind(&comment_collection()),
        Resolved::Ready(vec![comment_object]),
        "under its own collection, never the ticket's, a comment should read"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .children_of(&ticket_at("3lubrptx57d22")),
        Resolved::Ready(vec![comment_object]),
        "child names its parent's address, and parent reads its children back"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .latest_child(&ticket_at("3lubrptx57d22"), &comment_collection()),
        Resolved::Ready(Some(comment_at("3lubrptx57d44"))),
        "Latest comment is the one replay's order puts last"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .latest_child(&ticket_at("3lubrptx57d22"), &ticket_collection()),
        Resolved::Ready(None),
        "asking under a kind without children under this parent shouldn't hand back the \
            comment either"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .children_of(&ticket_at("3lubrptx57d33")),
        Resolved::Ready(Vec::new()),
        "Object nobody answered has no children"
    );
}

#[test]
fn backdated_comment_still_ranks_latest_by_write_order() {
    let (world, repo, _issue) = kelp_ticket();
    let parent = ticket_at("3lubrptx57d22");
    world.comment(&repo, "3lubrptx57d44", &acc("nel"), 1, &parent, "first", 30);
    world.comment(&repo, "3lubrptx57d55", &acc("nel"), 2, &parent, "second", 5);
    let index = world.social();
    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        index
            .for_repo(&repo)
            .latest_child(&parent, &comment_collection()),
        Resolved::Ready(Some(comment_at("3lubrptx57d55"))),
        "the third write must be current even though its clock read earlier than the second's"
    );
}

#[test]
fn erased_subject_stops_answering_children_and_comment_keeps_serving() {
    let (world, repo, issue_object) = kelp_ticket();
    let parent = ticket_at("3lubrptx57d22");
    let comment_object = world.comment(
        &repo,
        "3lubrptx57d33",
        &acc("nel"),
        1,
        &parent,
        "kelp reply",
        20,
    );
    let index = world.social();
    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        index.for_repo(&repo).children_of(&parent),
        Resolved::Ready(vec![comment_object]),
        "while the issue exists, comments on it ought to be listed under it"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .latest_child(&parent, &comment_collection()),
        Resolved::Ready(Some(comment_at("3lubrptx57d33"))),
        "the newest comment under the issue should probably come back too"
    );
    let before = state_of(&index, &repo, comment_object).expect("Index should contain the comment");

    world.erase::<knot_cobs::Ticket>(
        &repo,
        issue_object,
        &acc("nel"),
        version_of(&index, &repo, issue_object).expect("Issue should probably have a version"),
        30,
    );
    index.for_repo(&repo).refresh().unwrap();

    assert_eq!(
        index.for_repo(&repo).children_of(&parent),
        Resolved::Ready(Vec::new()),
        "comments on a deleted issue mustn't be listed"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .latest_child(&parent, &comment_collection()),
        Resolved::Ready(None),
        "nor should the newest comment be listed"
    );
    assert_eq!(
        state_of(&index, &repo, comment_object),
        Some(before),
        "deleting the issue shouldn't change the comment's own record"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .object_at(&comment_at("3lubrptx57d33")),
        Resolved::Ready(Some(comment_object)),
        "the comment should still be findable by address"
    );
}

#[test]
fn reaction_index_answers_live_reactions_only() {
    let (world, repo, _issue) = kelp_ticket();
    let parent = ticket_at("3lubrptx57d22");
    let nels_like = world.reaction(
        &repo,
        "3lubrptx57d44",
        &acc("nel"),
        1,
        &parent,
        ReactionKind::new("👍").unwrap(),
        20,
    );
    let olarens_like = world.reaction(
        &repo,
        "3lubrptx57d55",
        &acc("olaren"),
        2,
        &parent,
        ReactionKind::new("👍").unwrap(),
        30,
    );
    let nels_heart = world.reaction(
        &repo,
        "3lubrptx57d66",
        &acc("nel"),
        3,
        &parent,
        ReactionKind::new("❤️").unwrap(),
        40,
    );
    let index = world.social();
    index.for_repo(&repo).refresh().unwrap();
    let cold = world.social();
    cold.for_repo(&repo).refresh().unwrap();

    for (actor, kind, expected) in [
        (
            &acc("nel"),
            ReactionKind::new("👍").unwrap(),
            Some(nels_like),
        ),
        (
            &acc("olaren"),
            ReactionKind::new("👍").unwrap(),
            Some(olarens_like),
        ),
        (
            &acc("nel"),
            ReactionKind::new("❤️").unwrap(),
            Some(nels_heart),
        ),
        (&acc("olaren"), ReactionKind::new("❤️").unwrap(), None),
        (&acc("nel"), ReactionKind::new("👀").unwrap(), None),
    ] {
        assert_eq!(
            index.for_repo(&repo).live_reaction(&parent, actor, kind),
            Resolved::Ready(expected),
            "existing reactions have to be found by actor, subject, & kind"
        );
        assert_eq!(
            index.for_repo(&repo).live_reaction(&parent, actor, kind),
            cold.for_repo(&repo).live_reaction(&parent, actor, kind),
            "an index rebuilt from scratch must match the incrementally updated index"
        );
    }

    world.erase::<knot_cobs::Reaction>(
        &repo,
        nels_like,
        &acc("nel"),
        version_of(&index, &repo, nels_like).expect("Reaction should have a version"),
        50,
    );
    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        index
            .for_repo(&repo)
            .live_reaction(&parent, &acc("nel"), ReactionKind::new("👍").unwrap()),
        Resolved::Ready(None),
        "a deleted reaction should probably stop being found"
    );
    assert_eq!(
        index.for_repo(&repo).live_reaction(
            &parent,
            &acc("olaren"),
            ReactionKind::new("👍").unwrap()
        ),
        Resolved::Ready(Some(olarens_like)),
        "another actor's same-kind reaction should still be found"
    );
}

#[test]
fn untouched_repo_stays_warming_until_write_reaches_answer() {
    let (world, repo, object) = kelp_ticket();
    let index = world.social();

    assert_eq!(
        index.for_repo(&repo).object_at(&ticket_at("3lubrptx57d22")),
        Resolved::Warming,
        "unmaterialized repository fails closed, turning away write that reads it"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .next_subject_number(&ticket_collection()),
        Resolved::Warming
    );

    index.for_repo(&repo).ensure().unwrap();
    assert_eq!(
        index
            .for_repo(&repo)
            .next_subject_number(&ticket_collection()),
        Resolved::Ready(SubjectNumber::new(2)),
        "Next number is one past the highest the projection has"
    );

    world.edit_ticket(
        &repo,
        object,
        &acc("nel"),
        note_record("kelp").1,
        "kelp forest",
        None,
        20,
    );
    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        version_of(&index, &repo, object),
        Some(note_record("kelp forest").1),
        "Projection follows version latest change produced"
    );

    world.erase::<knot_cobs::Ticket>(&repo, object, &acc("nel"), note_record("kelp forest").1, 30);
    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        state_of(&index, &repo, object),
        Some(SocialEntryState::Erased),
        "Erased object doesn't have version"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .next_subject_number(&ticket_collection()),
        Resolved::Ready(SubjectNumber::new(2)),
        "Deletion leaves its number spent, as every forge does"
    );
}

fn state_of(
    index: &knot_index::SocialIndex,
    repo: &RepoDid,
    object: CobId,
) -> Option<SocialEntryState> {
    let Resolved::Ready(entries) = index.for_repo(repo).entries() else {
        return None;
    };
    entries
        .into_iter()
        .find(|entry| entry.object == object)
        .map(|entry| entry.state)
}

fn version_of(index: &knot_index::SocialIndex, repo: &RepoDid, object: CobId) -> Option<RecordCid> {
    state_of(index, repo, object).and_then(SocialEntryState::serving)
}

#[test]
fn git_rebuild_and_lone_rebuilds_agree_with_incremental_replay() {
    let (world, repo, object) = kelp_ticket();
    let untouched_object = world.ticket(&repo, "3lubrptx57d33", &acc("olaren"), 2, "urchin", 15);
    let parent = ticket_at("3lubrptx57d22");
    let reply_object = world.comment(
        &repo,
        "3lubrptx57d44",
        &acc("olaren"),
        1,
        &parent,
        "urchin reply",
        16,
    );

    let replayed = world.social();
    replayed.for_repo(&repo).refresh().unwrap();
    world.edit_ticket(
        &repo,
        object,
        &acc("nel"),
        note_record("kelp").1,
        "kelp forest",
        None,
        20,
    );
    replayed
        .for_repo(&repo)
        .refresh_object(&ticket_type_name(), object)
        .unwrap();

    let reopened_object = world.comment(
        &repo,
        "3lubrptx57d55",
        &acc("nel"),
        2,
        &parent,
        "kelp reply",
        21,
    );
    replayed
        .for_repo(&repo)
        .refresh_object(&comment_type_name(), reopened_object)
        .unwrap();
    assert_eq!(
        replayed
            .for_repo(&repo)
            .latest_child(&parent, &comment_collection()),
        Resolved::Ready(Some(comment_at("3lubrptx57d55"))),
        "a comment replayed on its own must still become the ticket's latest child"
    );

    let patch_object = world.patch(&repo, "3lubrptx57d66", &acc("nel"), 1, &parent, 22);
    replayed
        .for_repo(&repo)
        .refresh_object(&patch_type_name(), patch_object)
        .unwrap();
    assert_eq!(
        replayed
            .for_repo(&repo)
            .latest_child(&parent, &patch_collection()),
        Resolved::Ready(Some(patch_at("3lubrptx57d66"))),
        "a patch replayed on its own must still become the ticket's latest patch"
    );

    let cold = world.social();
    cold.for_repo(&repo).refresh().unwrap();
    assert_projections_agree(
        &replayed,
        &cold,
        &repo,
        &[
            object,
            untouched_object,
            reply_object,
            reopened_object,
            patch_object,
        ],
        &[
            ticket_at("3lubrptx57d22"),
            ticket_at("3lubrptx57d33"),
            comment_at("3lubrptx57d44"),
            comment_at("3lubrptx57d55"),
            patch_at("3lubrptx57d66"),
        ],
    );
    assert_eq!(
        cold.for_repo(&repo).children_of(&parent),
        Resolved::Ready(vec![reply_object, patch_object, reopened_object]),
        "in the child index, each reply oughtta list under the object it answered"
    );
    assert_eq!(
        version_of(&cold, &repo, object),
        Some(note_record("kelp forest").1),
        "the tree is missing the record blob, so the version ought to come off the signed payload"
    );
    assert_eq!(
        cold.for_repo(&repo).entries().map(|entries| entries
            .into_iter()
            .filter(|entry| entry.state.serving().is_some())
            .count()),
        Resolved::Ready(5)
    );
}

#[test]
fn ticket_labels_serve_the_tangled_set_and_an_unlabeled_ticket_serves_none() {
    let world = World::new();
    let repo = repo_did("squid");
    world.labeled_ticket(
        &repo,
        "3lubrptx57d22",
        &acc("nel"),
        1,
        label_set(&["wontfix", "reviewer"]),
        "kelp",
        10,
    );
    world.ticket(&repo, "3lubrptx57d22z", &acc("nel"), 2, "kelp", 11);

    let index = world.social();
    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        index.for_repo(&repo).labels_of(&ticket_at("3lubrptx57d22")),
        Resolved::Ready(label_set(&["wontfix", "reviewer"])),
        "the ticket's tangledLabels is the live set"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .labels_of(&ticket_at("3lubrptx57d22z")),
        Resolved::Ready(Vec::new()),
        "a ticket without tangledLabels serves an empty set"
    );
}

#[test]
fn incremental_label_refresh_matches_a_cold_replay() {
    let world = World::new();
    let repo = repo_did("squid");
    let labels = label_set(&["wontfix", "reviewer"]);
    let object = world.labeled_ticket(&repo, "3lubrptx57d22", &acc("nel"), 1, labels, "kelp", 10);
    let subject = ticket_at("3lubrptx57d22");

    let warmed = world.social();
    warmed.for_repo(&repo).refresh().unwrap();
    let cold = world.social();
    cold.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        cold.for_repo(&repo).labels_of(&subject),
        warmed.for_repo(&repo).labels_of(&subject),
        "a ticket replayed incrementally onto a warm projection serves the same tangled set \
         as a cold replay from the git history"
    );

    let labels = Some(label_set(&["reviewer"]));
    world.edit_ticket(
        &repo,
        object,
        &acc("nel"),
        note_record("kelp").1,
        "kelp forest",
        labels,
        20,
    );
    warmed
        .for_repo(&repo)
        .refresh_object(&ticket_type_name(), object)
        .unwrap();
    let replayed = world.social();
    replayed.for_repo(&repo).refresh().unwrap();
    let edited = Resolved::Ready(label_set(&["reviewer"]));
    assert_eq!(
        warmed.for_repo(&repo).labels_of(&subject),
        edited,
        "an edit's tangledLabels replaces the opened set on a warm projection"
    );
    assert_eq!(
        replayed.for_repo(&repo).labels_of(&subject),
        edited,
        "and a cold replay off the git history serves the edited set too"
    );
}

#[test]
fn edit_omitting_tangled_labels_clears_existing_set() {
    let world = World::new();
    let repo = repo_did("squid");
    let object = world.labeled_ticket(
        &repo,
        "3lubrptx57d22",
        &acc("nel"),
        1,
        label_set(&["wontfix", "reviewer"]),
        "kelp",
        10,
    );
    let subject = ticket_at("3lubrptx57d22");

    let index = world.social();
    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        index.for_repo(&repo).labels_of(&subject),
        Resolved::Ready(label_set(&["wontfix", "reviewer"])),
        "The indexed ticket serves its labels."
    );

    world.edit_ticket(
        &repo,
        object,
        &acc("nel"),
        note_record("kelp").1,
        "kelp forest",
        None,
        20,
    );

    let edited = world.social();
    edited.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        edited.for_repo(&repo).labels_of(&subject),
        Resolved::Ready(Vec::new()),
        "An edit that omits tangledLabels clears the existing set, so a client \
         must send the full live set on every ticket put."
    );
}

#[test]
fn deleted_subject_stops_serving_its_labels() {
    let world = World::new();
    let repo = repo_did("squid");
    let labels = label_set(&["wontfix"]);
    let issue = world.labeled_ticket(&repo, "3lubrptx57d22", &acc("nel"), 1, labels, "kelp", 10);

    let subject = ticket_at("3lubrptx57d22");
    let index = world.social();
    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        index.for_repo(&repo).labels_of(&subject),
        Resolved::Ready(label_set(&["wontfix"])),
        "while the ticket stands, so does the label"
    );

    let (_, live) = note_record("kelp");
    world.erase::<knot_cobs::Ticket>(&repo, issue, &acc("nel"), live, 30);
    index
        .for_repo(&repo)
        .refresh_object(&ticket_type_name(), issue)
        .unwrap();
    assert_eq!(
        index.for_repo(&repo).labels_of(&subject),
        Resolved::Ready(Vec::new()),
        "a deleted subject stops serving the label set along with the children"
    );
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", content = "data", rename_all = "snake_case")]
enum BadIssue {
    Explode(u8),
}
impl ChangePayload for BadIssue {
    const TYPE: &'static str = "org.tangled.track.ticket";
}
impl KnotAuthored for BadIssue {}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", content = "data", rename_all = "snake_case")]
enum BadNote {
    Explode(u8),
}
impl ChangePayload for BadNote {
    const TYPE: &'static str = "org.tangled.test.note";
}
impl KnotAuthored for BadNote {}

fn served(index: &knot_index::SocialIndex, repo: &RepoDid) -> u64 {
    match index.for_repo(repo).serving_bytes() {
        Resolved::Ready(bytes) => bytes.get(),
        Resolved::Warming => panic!("Projection oughtta be built"),
    }
}

#[test]
fn serving_bytes_answer_live_versions_and_erasure_frees_them() {
    let (world, repo, object) = kelp_ticket();
    let index = world.social();
    index.for_repo(&repo).refresh().unwrap();

    let urchin = world.ticket(&repo, "3lubrptx57d33", &acc("olaren"), 2, "urchin", 15);
    index
        .for_repo(&repo)
        .refresh_object(&ticket_type_name(), urchin)
        .unwrap();

    let kelp = note_record("kelp").0.len() as u64;
    let urchin_bytes = note_record("urchin").0.len() as u64;
    let forest = note_record("kelp forest").0.len() as u64;
    assert_eq!(
        served(&index, &repo),
        kelp + urchin_bytes,
        "each object answers the bytes of the version it serves, and no past version counts"
    );

    world.edit_ticket(
        &repo,
        object,
        &acc("nel"),
        note_record("kelp").1,
        "kelp forest",
        None,
        20,
    );
    index
        .for_repo(&repo)
        .refresh_object(&ticket_type_name(), object)
        .unwrap();
    assert_eq!(
        served(&index, &repo),
        forest + urchin_bytes,
        "an edit answers its new version, freed of the one it replaced"
    );

    world.erase::<knot_cobs::Ticket>(&repo, object, &acc("nel"), note_record("kelp forest").1, 30);
    index
        .for_repo(&repo)
        .refresh_object(&ticket_type_name(), object)
        .unwrap();
    assert_eq!(
        served(&index, &repo),
        urchin_bytes,
        "erasure frees the bytes"
    );

    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        served(&index, &repo),
        urchin_bytes,
        "a cold rebuild answers what the incremental replay answered"
    );
}

#[test]
fn contested_claims_stop_counting_toward_serving_bytes() {
    let world = World::new();
    let repo = repo_did("squid");
    world.ticket(&repo, "3lubrptx57d22", &acc("nel"), 1, "kelp", 10);

    world.ticket(&repo, "3lubrptx57d22", &acc("olaren"), 2, "urchin", 20);
    let index = world.social();
    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        served(&index, &repo),
        note_record("kelp").0.len() as u64,
        "the claim the projection settled on answers its bytes; the contested one is free"
    );
}

#[test]
fn unreadable_social_change_answers_warming_until_repo_or_object_refresh() {
    let (world, repo, object, index) = materialized_kelp();
    assert_eq!(
        index.for_repo(&repo).object_at(&ticket_at("3lubrptx57d22")),
        Resolved::Ready(Some(object))
    );

    world.on_repo(&repo, object, &BadIssue::Explode(0), 11);
    assert!(matches!(
        index.for_repo(&repo).refresh(),
        Err(IndexError::Decode { .. })
    ));
    assert_eq!(
        index.for_repo(&repo).object_at(&ticket_at("3lubrptx57d22")),
        Resolved::Warming,
        "object projection can't read, whole repository goes unanswered, and nobody else gets handed address it claimed"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .next_subject_number(&ticket_collection()),
        Resolved::Warming
    );
    assert!(matches!(
        index
            .for_repo(&repo)
            .refresh_object(&ticket_type_name(), object),
        Err(IndexError::Decode { .. })
    ));
    assert_eq!(
        index.for_repo(&repo).object_at(&ticket_at("3lubrptx57d22")),
        Resolved::Warming,
        "an object refresh that can't read git shouldn't leave a stale answer behind for the next write"
    );
}

#[test]
fn unprojected_cob_skips_without_failing_repository() {
    let world = World::new();
    let repo = repo_did("squid");
    world.seed_collaborator(&repo, "olaren");
    let object = world.ticket(&repo, "3lubrptx57d22", &acc("nel"), 1, "kelp", 10);
    let (note, note_body) = contribution_of::<NoteBody>(
        "3lubrptx57d33",
        &acc("nel"),
        1,
        None,
        NoteBody {
            text: "foreign".to_owned(),
        },
        "foreign",
        at(11),
    );
    let foreign = world.open_cob::<NoteCob>(&repo, &note, Record::version(note_body), 11);
    world.on_repo(&repo, foreign, &BadNote::Explode(0), 12);

    let index = world.social();
    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        index.for_repo(&repo).of_kind(&ticket_collection()),
        Resolved::Ready(vec![object]),
        "without becoming social objects, a grant list and a COB of a type this crate doesn't project \
            ought to share the repository, and an unreadable one of them shouldn't take the \
            repository down"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .object_at(&note_address(&tid("3lubrptx57d33"))),
        Resolved::Ready(None),
        "the foreign object shouldn't claim an address here either"
    );
}

fn resident(multiple: u64) -> (World, Vec<RepoDid>, knot_index::SocialIndex) {
    let world = World::new();
    let repos: Vec<_> = ["squid", "anemone", "barnacle"]
        .into_iter()
        .map(repo_did)
        .collect();
    repos.iter().for_each(|repo| {
        world.ticket(repo, "3lubrptx57d22", &acc("nel"), 1, "kelp", 10);
    });
    let measured = world.social();
    measured.for_repo(&repos[0]).ensure().unwrap();
    let Resolved::Ready(one) = measured.for_repo(&repos[0]).structure() else {
        panic!("Projection oughtta be built");
    };
    let index = world
        .index_with(IndexConfig {
            social_residency: SocialResidencyBytes::new(one.get() * multiple),
            ..IndexConfig::default()
        })
        .split_social()
        .1;
    (world, repos, index)
}

#[test]
fn eviction_past_residency_forgets_coldest_and_skips_guarded_repo() {
    let (_world, repos, index) = resident(2);
    repos
        .iter()
        .for_each(|repo| index.for_repo(repo).ensure().unwrap());
    assert_eq!(
        index.for_repo(&repos[0]).of_kind(&ticket_collection()),
        Resolved::Warming,
        "repository rebuilt longest ago ought to make room for a newcomer"
    );
    assert!(matches!(
        index.for_repo(&repos[2]).of_kind(&ticket_collection()),
        Resolved::Ready(_)
    ));
    index.for_repo(&repos[0]).ensure().unwrap();
    assert!(
        matches!(
            index.for_repo(&repos[0]).of_kind(&ticket_collection()),
            Resolved::Ready(_)
        ),
        "touch must rebuild an evicted repository"
    );

    let (_world, repos, index) = resident(1);
    let guard = index.for_repo(&repos[0]).guard().unwrap();
    index.for_repo(&repos[1]).ensure().unwrap();
    assert!(
        matches!(
            index.for_repo(&repos[0]).of_kind(&ticket_collection()),
            Resolved::Ready(_)
        ),
        "a write keeping its repository resident oughtn't lose it to somebody else's publish"
    );
    assert!(
        matches!(
            index.for_repo(&repos[1]).of_kind(&ticket_collection()),
            Resolved::Ready(_)
        ),
        "the publish that couldn't make room should still serve what it rebuilt"
    );

    drop(guard);
    index.for_repo(&repos[2]).ensure().unwrap();
    assert_eq!(
        index.for_repo(&repos[0]).of_kind(&ticket_collection()),
        Resolved::Warming
    );
    assert_eq!(
        index.for_repo(&repos[1]).of_kind(&ticket_collection()),
        Resolved::Warming,
        "once the guard drops, eviction should run until the resident bytes fit"
    );
}

#[test]
fn two_creates_racing_on_one_repo_both_take_the_same_number() {
    let (world, repo, _first_object, index) = materialized_kelp();

    let read = std::sync::Barrier::new(2);
    let write = std::sync::Barrier::new(2);
    let numbers: Vec<SubjectNumber> = std::thread::scope(|scope| {
        let handles: Vec<_> = ["3lubrptx57d33", "3lubrptx57d44"]
            .into_iter()
            .map(|key| {
                let (index, world, repo, read, write) = (&index, &world, &repo, &read, &write);
                scope.spawn(move || {
                    read.wait();
                    let Resolved::Ready(Some(number)) = index
                        .for_repo(repo)
                        .next_subject_number(&ticket_collection())
                    else {
                        panic!("Projection is materialized before either create reads it");
                    };
                    write.wait();
                    let object = world.ticket(repo, key, &acc("nel"), number.get(), "raced", 20);
                    index
                        .for_repo(repo)
                        .refresh_object(&ticket_type_name(), object)
                        .unwrap();
                    number
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("Create thread runs to its answer"))
            .collect()
    });

    assert_eq!(
        numbers,
        vec![
            SubjectNumber::new(2).unwrap(),
            SubjectNumber::new(2).unwrap()
        ],
        "both creates read projection before either refreshed it: label #2 went"
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .next_subject_number(&ticket_collection()),
        Resolved::Ready(SubjectNumber::new(3)),
        "Projection that took both refreshes counts past the shared label once"
    );
    index.for_repo(&repo).refresh().unwrap();
    assert_eq!(
        index
            .for_repo(&repo)
            .of_kind(&ticket_collection())
            .map(|objects| objects.len()),
        Resolved::Ready(3),
        "both raced objects exist, each with its own address, and only label collides"
    );
}

#[test]
fn two_objects_claiming_one_address_leave_one_reachable() {
    let (world, repo, first_object, index) = materialized_kelp();
    let second_object = world.ticket(&repo, "3lubrptx57d22", &acc("olaren"), 2, "squatting", 20);
    index.for_repo(&repo).refresh().unwrap();

    assert_eq!(
        index.for_repo(&repo).object_at(&ticket_at("3lubrptx57d22")),
        Resolved::Ready(Some(first_object)),
        "Object that took its address first keeps said address, whatever order git lists refs in"
    );
    assert_eq!(
        index.for_repo(&repo).of_kind(&ticket_collection()),
        Resolved::Ready(vec![first_object]),
        "lookup by address, and one by kind, agree, loser doesn't answer listings"
    );
    assert_eq!(
        state_of(&index, &repo, second_object),
        Some(SocialEntryState::Contested),
        "the loser stays in the projection as contested"
    );
    assert_eq!(
        index.for_repo(&repo).address_of(second_object),
        Resolved::Ready(None),
        "but it doesn't answer its address, which keeps address_of and object_at one-to-one"
    );
    assert_eq!(
        index.for_repo(&repo).address_of(first_object),
        Resolved::Ready(Some(ticket_at("3lubrptx57d22")))
    );
    assert_eq!(
        index
            .for_repo(&repo)
            .next_subject_number(&ticket_collection()),
        Resolved::Ready(SubjectNumber::new(3)),
        "still keeping its number, the loser of an address mustn't answer any listing, or the \
            next create numbers two objects the same"
    );

    let cold = world.social();
    cold.for_repo(&repo).refresh().unwrap();
    assert_projections_agree(
        &index,
        &cold,
        &repo,
        &[first_object, second_object],
        &[ticket_at("3lubrptx57d22")],
    );
}

#[test]
fn refreshing_one_object_leaves_other_answers_where_cold_rebuild_puts_them() {
    let (world, repo, incumbent, index) = materialized_kelp();
    let untouched = world.ticket(&repo, "3lubrptx57d33", &acc("nel"), 2, "shell", 20);
    index.for_repo(&repo).refresh().unwrap();
    let before = index.for_repo(&repo).of_kind(&ticket_collection());

    let loser = world.ticket(&repo, "3lubrptx57d22", &acc("olaren"), 3, "squatting", 30);
    index
        .for_repo(&repo)
        .refresh_object(&ticket_type_name(), loser)
        .unwrap();

    assert_eq!(
        index.for_repo(&repo).object_at(&ticket_at("3lubrptx57d22")),
        Resolved::Ready(Some(incumbent)),
        "replaying the latecomer alone doesn't hand it incumbent's address"
    );
    assert_eq!(
        index.for_repo(&repo).of_kind(&ticket_collection()),
        before,
        "contested arrival leaves listing alone, and sibling's order where it was"
    );
    assert_eq!(
        index.for_repo(&repo).object_at(&ticket_at("3lubrptx57d33")),
        Resolved::Ready(Some(untouched)),
        "and object nobody contested answers for itself"
    );

    let cold = world.social();
    cold.for_repo(&repo).refresh().unwrap();
    assert_projections_agree(
        &index,
        &cold,
        &repo,
        &[incumbent, untouched, loser],
        &[ticket_at("3lubrptx57d22"), ticket_at("3lubrptx57d33")],
    );
}

#[test]
fn a_change_that_opens_no_object_still_costs_the_repository_its_bytes() {
    let (world, repo, object, index) = materialized_kelp();
    let Resolved::Ready(opened) = index.for_repo(&repo).structure() else {
        panic!("Projection must be built");
    };

    world.open_ticket(
        &repo,
        &erased(&acc("nel"), note_record("kelp").1, at(20)),
        Record::Tombstone,
        20,
    );
    index.for_repo(&repo).refresh().unwrap();
    let Resolved::Ready(both) = index.for_repo(&repo).structure() else {
        panic!("Projection must be built");
    };
    assert!(
        both > opened,
        "History that never opens its object still has bytes, and the budget \
            that skipped them wouldn't bound anything"
    );
    assert_eq!(
        index.for_repo(&repo).of_kind(&ticket_collection()),
        Resolved::Ready(vec![object]),
        "it shouldn't read as an object either"
    );
}

#[test]
fn a_repo_the_knot_couldnt_open_lets_its_collaborators_back_in_once_it_opens_again() {
    let world = World::new();
    let repo = repo_did("squid");
    world.seed_registry(&repo);
    world.seed_collaborator(&repo, "lyna");
    let path = world.layout.repo_path(&repo).unwrap();
    let away = path.with_extension("away");
    std::fs::rename(&path, &away).unwrap();

    let index = world.index();
    index.rebuild().unwrap();
    assert_eq!(index.warm_collaborators(), 1);
    std::fs::rename(&away, &path).unwrap();

    assert_eq!(index.retry_unreadable(), 0);
    assert_eq!(
        index.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Ready(true),
        "nobody may write to the repo again, so the retry is all that reads it back in"
    );
}
