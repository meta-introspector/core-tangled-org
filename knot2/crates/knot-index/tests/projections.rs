use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use knot_index::{
    Coverage, HostedCoverage, KeptAccounts, KeyBudget, KeyRecord, KeyReprieve, KeyReprieved,
    KeyTtl, Resolved, SweepInterval,
};
use knot_record::manifest::ManifestMeta;
use knot_types::{OfferedKey, Visibility};

mod common;
use common::{World, acc, at, repo_did};

#[test]
fn a_concurrent_reader_never_sees_a_net_absent_subject() {
    let world = World::new();
    world.seed_members();
    let index = Arc::new(world.index());
    index.rebuild().unwrap();
    assert_eq!(index.effective_member(&acc("teq")), Resolved::Ready(false));

    world.set_members(
        std::iter::once("teq".to_owned())
            .chain((0..1000).map(|i| format!("f{i}")))
            .map(|subject| (acc(&subject), true)),
    );
    world.set_members([(acc("teq"), false)]);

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
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _runtime = runtime.enter();
    let world = World::new();
    let repo = repo_did("squid");
    world.seed_manifest(&repo, "nel", "squid");
    world.seed_collaborator(&repo, "anchor");
    let writer = world.repo_indexes();
    (0..128).for_each(|i| {
        writer
            .set_collaborator(&repo, &acc(&format!("c{i}")), true)
            .unwrap();
    });
    drop(writer);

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
    let warming = repo_did("whelk");
    let unopenable = repo_did("limpet");
    world.seed_manifest(&created, "nel", "anemone");
    world.seed_manifest(&warming, "nel", "barnacle");
    std::fs::create_dir_all(world.layout.repo_path(&unopenable).unwrap()).unwrap();
    let index = world.index();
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
        "the directory that isn't a repo is what the knot can't open"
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
        "only the repos the knot can open grant anybody"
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

    world.seed_members();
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
    world.add_member("teq");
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
fn an_account_the_budget_cant_fit_is_checked_against_its_pds_without_delaying_coverage() {
    let world = World::new();
    let hosted = repo_did("squid");
    let second = repo_did("limpet");
    world.seed_manifest(&hosted, "nel", "anemone");
    world.seed_manifest(&second, "cuttle", "limpet");
    let index = world.index_within(KeyBudget::from_bytes(560));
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
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _runtime = runtime.enter();
    let world = World::new();
    let repo = repo_did("squid");
    world.seed_collaborator(&repo, "lyna");
    world.seed_manifest(&repo, "nel", "anemone");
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
    world.seed_manifest(&repo, "nel", "anemone");
    let index = world.index();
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

fn pushers_complete(index: &knot_index::Index, now: knot_types::UnixSeconds) -> bool {
    matches!(index.keys().work(now, sweep()), Resolved::Ready(work) if work.complete)
}

#[test]
fn a_private_repo_is_hosted_but_not_public() {
    let world = World::new();
    let open = repo_did("limpet");
    let hidden = repo_did("mussel");
    let missing = repo_did("whelk");
    world.seed_manifest(&open, "nel", "limpet");
    world.seed_manifest_with(
        &hidden,
        "nel",
        "mussel",
        ManifestMeta {
            visibility: Some(Visibility::Private),
            ..ManifestMeta::default()
        },
    );

    let index = world.index();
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
    let mut hosted = index.hosted_repos().unwrap();
    hosted.sort();
    assert_eq!(hosted, vec![open.clone(), hidden.clone()]);
    assert_eq!(
        index.public_repos().map(|repos| repos
            .iter()
            .map(|public| public.repo().clone())
            .collect::<Vec<_>>()),
        Resolved::Ready(vec![open])
    );
}
