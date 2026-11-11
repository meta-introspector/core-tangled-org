use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use knot_types::{AccountDid, RepoDid, ServiceDid};

use crate::common::{Entry, World, repo_did};
use crate::{Index, Resolved};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Point {
    BeforeCollaboratorsRead,
    BeforeRosterRefresh,
    BeforeListRead,
    BeforeListPublish,
    ListPublished,
    BeforeLeaseRecord,
}

const WAIT: Duration = Duration::from_secs(15);

struct Probe {
    point: Point,
    reached: Sender<()>,
    release: Receiver<()>,
}

struct Pause {
    point: Point,
    reached: Receiver<()>,
    release: Sender<()>,
}

impl Pause {
    fn at(point: Point) -> (Self, Probe) {
        let (reached, arrival) = mpsc::channel();
        let (release, proceed) = mpsc::channel();
        (
            Self {
                point,
                reached: arrival,
                release,
            },
            Probe {
                point,
                reached,
                release: proceed,
            },
        )
    }

    fn wait(&self) {
        self.reached
            .recv_timeout(WAIT)
            .unwrap_or_else(|error| panic!("worker did not reach {:?}: {error}", self.point));
    }

    fn resume(self) {
        self.release.send(()).unwrap();
    }
}

thread_local! {
    static PROBES: RefCell<VecDeque<Probe>> = const { RefCell::new(VecDeque::new()) };
}

fn arm(probes: impl IntoIterator<Item = Probe>) {
    PROBES.with(|armed| armed.borrow_mut().extend(probes));
}

pub(crate) fn checkpoint(point: Point) {
    let probe = PROBES.with(|armed| {
        let mut armed = armed.borrow_mut();
        if armed.front()?.point == point {
            armed.pop_front()
        } else {
            None
        }
    });
    if let Some(probe) = probe
        && probe.reached.send(()).is_ok()
    {
        assert_ne!(
            probe.release.recv_timeout(WAIT),
            Err(RecvTimeoutError::Timeout),
            "reader or other writer did not complete while the worker was paused at {point:?}",
        );
    }
}

const FIRST: &str = "did:web:first.example";
const SECOND: &str = "did:web:second.example";
const METHODS: &[&str] = &["com.atproto.repo.describeRepo"];

fn account(did: &str) -> AccountDid {
    AccountDid::new(did).unwrap()
}

fn assert_lists(index: &Index, repo: &RepoDid, entries: &[&str], blocked: &[&str]) {
    let Resolved::Ready(entries_seen) = index.indexer_entries(repo) else {
        panic!("a loaded list became warming during refresh");
    };
    let Resolved::Ready(blocked_seen) = index.blocked_indexers(repo) else {
        panic!("a loaded block list became warming during refresh");
    };
    assert_eq!(
        entries_seen
            .iter()
            .map(|entry| entry.did().as_str())
            .collect::<Vec<_>>(),
        entries,
        "allow snapshot",
    );
    assert_eq!(
        blocked_seen
            .iter()
            .map(ServiceDid::as_str)
            .collect::<Vec<_>>(),
        blocked,
        "block snapshot",
    );
}

#[test]
fn list_readers_can_finish_on_both_sides_of_publication() {
    let world = World::new();
    let repo = repo_did("anemone");
    world.seed_manifest(&repo, "nel", "anemone");
    world.list_indexers(&repo, "nel", &[(FIRST, METHODS)], 2);
    let index = world.index();
    index.rebuild().unwrap();
    index.refresh_indexers(&repo).unwrap();
    assert_lists(&index, &repo, &[FIRST], &[]);
    let first = account(FIRST);
    let second = account(SECOND);

    world.allow_indexer(
        &repo,
        "nel",
        Entry {
            did: SECOND,
            lxm: METHODS,
            ttl: None,
        },
        3,
    );
    world.block_indexers(&repo, "nel", &[FIRST], 4);

    let (before, before_probe) = Pause::at(Point::BeforeListPublish);
    let (after, after_probe) = Pause::at(Point::ListPublished);
    thread::scope(|scope| {
        let (index, repo) = (&index, &repo);
        let refresh = scope.spawn(move || {
            arm([before_probe, after_probe]);
            index.refresh_indexers(repo).unwrap();
        });
        before.wait();
        assert_lists(index, repo, &[FIRST], &[]);
        assert_eq!(
            index
                .indexer_entry(repo, &first)
                .map(|entry| entry.is_some()),
            Resolved::Ready(true),
        );
        assert!(index.repos_listing(&second).is_empty());
        before.resume();
        after.wait();
        assert_lists(index, repo, &[FIRST, SECOND], &[FIRST]);
        assert_eq!(index.indexer_entry(repo, &first), Resolved::Ready(None));
        let listed = index.repos_listing(&second);
        // `repos_listing` doesn't have to flip atomically with the per-repo list
        assert!(listed.is_empty() || listed.as_slice() == std::slice::from_ref(repo));
        after.resume();
        refresh.join().unwrap();
    });
    assert_lists(&index, &repo, &[FIRST, SECOND], &[FIRST]);
    assert_eq!(index.indexer_entry(&repo, &first), Resolved::Ready(None));
    assert_eq!(index.repos_listing(&second), vec![repo]);
}

#[test]
fn unreadable_retry_and_list_write_can_finish_in_either_order() {
    for retry_finishes_first in [false, true] {
        let world = World::new();
        let repo = repo_did("anemone");
        let path = world.layout.repo_path(&repo).unwrap();
        std::fs::create_dir_all(&path).unwrap();
        let index = world.index();
        index.rebuild().unwrap();
        assert!(index.refresh_collaborators(&repo).is_err());
        assert!(index.unreadable_repo(&repo));
        assert_eq!(index.indexer_entries(&repo), Resolved::Warming);
        std::fs::remove_dir(&path).unwrap();
        world.seed_manifest(&repo, "nel", "anemone");

        let write = || {
            world.list_indexers(&repo, "nel", &[(FIRST, METHODS)], 2);
            index.refresh_indexers(&repo).unwrap();
        };
        let retry = || assert_eq!(index.retry_unreadable(), 0);
        let assert_written = || {
            assert_lists(&index, &repo, &[FIRST], &[]);
            assert_eq!(index.repos_listing(&account(FIRST)), vec![repo.clone()]);
        };

        let (before, probe) = Pause::at(Point::BeforeListRead);
        thread::scope(|scope| {
            let later = scope.spawn(move || {
                arm([probe]);
                if retry_finishes_first {
                    write();
                } else {
                    retry();
                }
            });
            before.wait();
            assert_eq!(index.indexer_entries(&repo), Resolved::Warming);
            if retry_finishes_first {
                retry();
                assert!(!index.unreadable_repo(&repo));
            } else {
                write();
            }
            assert_written();
            before.resume();
            later.join().unwrap();
        });
        assert_written();
        assert!(!index.unreadable_repo(&repo));
    }
}

#[test]
fn a_repo_deleted_during_an_unreadable_retry_stays_unflagged() {
    let world = World::new();
    let repo = repo_did("anemone");
    let path = world.layout.repo_path(&repo).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    let index = world.index();
    index.rebuild().unwrap();
    assert!(index.refresh_collaborators(&repo).is_err());
    assert!(index.unreadable_repo(&repo));

    let (before, probe) = Pause::at(Point::BeforeCollaboratorsRead);
    thread::scope(|scope| {
        let retry = scope.spawn(|| {
            arm([probe]);
            index.retry_unreadable()
        });
        before.wait();
        std::fs::remove_dir(&path).unwrap();
        index.forget_repo(&repo);
        assert!(!index.unreadable_repo(&repo));
        before.resume();
        assert_eq!(retry.join().unwrap(), 1);
    });
    assert!(!index.unreadable_repo(&repo));
    assert_eq!(index.retry_unreadable(), 0);
}

#[test]
fn a_lease_granted_while_its_indexer_is_blocked_goes_with_the_block() {
    let world = World::new();
    let repo = repo_did("anemone");
    world.seed_manifest(&repo, "nel", "anemone");
    world.list_indexers(&repo, "nel", &[(FIRST, METHODS)], 2);
    let index = world.index();
    index.rebuild().unwrap();
    index.refresh_indexers(&repo).unwrap();
    let first = ServiceDid::new(FIRST).unwrap();
    let now = crate::common::at(100);

    let (granting, probe) = Pause::at(Point::BeforeLeaseRecord);
    thread::scope(|scope| {
        let grant = scope.spawn(|| {
            arm([probe]);
            index.refresh_lease(&repo, &first, now)
        });
        granting.wait();
        let (done, finished) = mpsc::channel();
        let (world, index, repo, first) = (&world, &index, &repo, &first);
        let block = scope.spawn(move || {
            world.block_indexers(repo, "nel", &[FIRST], 4);
            index.refresh_indexers(repo).unwrap();
            index.drop_lease(repo, first);
            let _ = done.send(());
        });
        // the block should stall on the grant, so timing out here is the good outcome
        let _ = finished.recv_timeout(Duration::from_millis(500));
        granting.resume();
        grant.join().unwrap();
        block.join().unwrap();
    });
    world.block_indexers(&repo, "nel", &[], 5);
    index.refresh_indexers(&repo).unwrap();
    assert_eq!(index.lease_expiry(&repo, &first, now), None);
}

const INDEXERS: [&str; 2] = [FIRST, SECOND];
const NAMES: [&str; 2] = ["anemone", "kelp"];
const PEOPLE: [&str; 2] = ["urchin", "limpet"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refresher {
    Lists,
    // refresh_collaborators reads the roster first, then the lists
    Collaborators,
    Roster,
}

#[derive(Debug, Clone)]
enum Step {
    Allow(usize, usize, Option<u64>),
    Disallow(usize, usize),
    Block(usize, [bool; 2]),
    Grant(usize, usize),
    Revoke(usize, usize),
    // refreshes take no write lock, so a write can land while one reads
    Begin(usize, Refresher),
    Read(usize),
    Finish(usize),
    Deregister(usize),
    Register(usize),
}

struct Written {
    ttl: Option<u64>,
}

// what was written to the repos and registry, not what the index says
struct Truth {
    entries: [[Option<Written>; 2]; 2],
    blocks: [[bool; 2]; 2],
    roster: [BTreeSet<usize>; 2],
    registered: [bool; 2],
    // only a refresh that started in this registration sets it
    loaded: [bool; 2],
    roster_loaded: [bool; 2],
    registration: [u32; 2],
    changes: [u32; 2],
}

impl Truth {
    fn allowed(&self, repo: usize) -> Vec<(String, Option<u64>)> {
        (0..INDEXERS.len())
            .filter_map(|indexer| {
                let written = self.entries[repo][indexer].as_ref()?;
                Some((INDEXERS[indexer].to_owned(), written.ttl))
            })
            .collect()
    }

    fn blocked(&self, repo: usize) -> Vec<String> {
        (0..INDEXERS.len())
            .filter(|indexer| self.blocks[repo][*indexer])
            .map(|indexer| INDEXERS[indexer].to_owned())
            .collect()
    }

    fn counting(&self, repo: usize) -> Vec<(String, Option<u64>)> {
        let blocked = self.blocked(repo);
        self.allowed(repo)
            .into_iter()
            .filter(|(did, _)| !blocked.contains(did))
            .collect()
    }
}

static OVERTAKEN: AtomicUsize = AtomicUsize::new(0);
static STARTED_AWAY: AtomicUsize = AtomicUsize::new(0);

struct Flight<'scope> {
    repo: usize,
    refresher: Refresher,
    // change count when the read ran, a later write overtakes it
    read_after: Option<u32>,
    registration: Option<u32>,
    read: Option<Pause>,
    publish: Pause,
    refresh: thread::ScopedJoinHandle<'scope, ()>,
}

impl Flight<'_> {
    fn read(&mut self, changes: u32) {
        if let Some(read) = self.read.take() {
            read.resume();
            self.publish.wait();
            self.read_after = Some(changes);
        }
    }
}

fn seen(entries: Resolved<Vec<knot_types::Indexer>>) -> Resolved<Vec<(String, Option<u64>)>> {
    entries.map(|entries| {
        entries
            .iter()
            .map(|entry| {
                let ttl = entry.ttl().map(|ttl| ttl.as_secs());
                (entry.did().as_str().to_owned(), ttl)
            })
            .collect()
    })
}

fn check(index: &Index, repos: &[RepoDid; 2], truth: &Truth, step: usize, at: &Step) {
    for (n, repo) in repos.iter().enumerate() {
        let listing: Vec<bool> = INDEXERS
            .iter()
            .map(|did| index.repos_listing(&account(did)).contains(repo))
            .collect();
        let roster: Resolved<Vec<String>> = index
            .effective_collaborators(repo)
            .map(|roster| roster.iter().map(|did| did.as_str().to_owned()).collect());
        let access: Vec<Resolved<bool>> = PEOPLE
            .iter()
            .map(|who| index.can_access(repo, &crate::common::acc(who)))
            .collect();
        if !truth.registered[n] {
            assert_eq!(
                roster,
                Resolved::Warming,
                "step {step} {at:?}: repo {n} left the registry but its roster stayed",
            );
            assert!(
                !access.contains(&Resolved::Ready(true)),
                "step {step} {at:?}: someone can still read repo {n} after it left: {access:?}",
            );
            assert_eq!(
                index.indexer_entries(repo),
                Resolved::Warming,
                "step {step} {at:?}: repo {n} left the registry but its list stayed",
            );
            assert_eq!(
                listing,
                [false, false],
                "step {step} {at:?}: repo {n} still listed"
            );
            continue;
        }
        assert_eq!(
            index.can_access(repo, &crate::common::acc("nel")),
            Resolved::Ready(true),
            "step {step} {at:?}: the owner of repo {n} can't read it",
        );
        let mut on_disk: Vec<String> = truth.roster[n]
            .iter()
            .map(|who| crate::common::acc(PEOPLE[*who]).as_str().to_owned())
            .collect();
        on_disk.sort();
        match &roster {
            Resolved::Warming => assert!(
                !truth.roster_loaded[n],
                "step {step} {at:?}: repo {n} was refreshed but its roster is warming",
            ),
            Resolved::Ready(roster) => {
                assert_eq!(*roster, on_disk, "step {step} {at:?}: repo {n} roster");
                let wanted: Vec<Resolved<bool>> = (0..PEOPLE.len())
                    .map(|who| Resolved::Ready(truth.roster[n].contains(&who)))
                    .collect();
                assert_eq!(access, wanted, "step {step} {at:?}: repo {n} access");
            }
        }
        let entries = seen(index.indexer_entries(repo));
        let blocked: Resolved<Vec<String>> = index
            .blocked_indexers(repo)
            .map(|blocked| blocked.iter().map(|did| did.as_str().to_owned()).collect());
        let counting = seen(
            index
                .indexers_of(repo)
                .map(|indexers| indexers.iter().cloned().collect()),
        );
        let allowed = truth.allowed(n);
        match (&entries, &blocked) {
            (Resolved::Warming, Resolved::Warming) => {
                assert!(
                    !truth.loaded[n],
                    "step {step} {at:?}: repo {n} was refreshed but its list is warming",
                );
                assert_eq!(
                    listing,
                    [false, false],
                    "step {step} {at:?}: repo {n} warming but listed"
                );
            }
            _ => {
                assert_eq!(
                    entries,
                    Resolved::Ready(allowed.clone()),
                    "step {step} {at:?}: repo {n} allow list"
                );
                assert_eq!(
                    blocked,
                    Resolved::Ready(truth.blocked(n)),
                    "step {step} {at:?}: repo {n} blocks"
                );
                assert_eq!(
                    counting,
                    Resolved::Ready(truth.counting(n)),
                    "step {step} {at:?}: repo {n} counting"
                );
                let wanted: Vec<bool> = INDEXERS
                    .iter()
                    .map(|did| allowed.iter().any(|(listed, _)| listed == did))
                    .collect();
                assert_eq!(listing, wanted, "step {step} {at:?}: repo {n} listing");
            }
        }
    }
}

fn run_schedule(steps: &[Step]) {
    let world = World::new();
    let repos = [repo_did("anemone"), repo_did("kelp")];
    for (repo, name) in repos.iter().zip(NAMES) {
        world.seed_private_manifest(repo, "nel", name);
    }
    let mut seconds = 10;
    let entry = |repo: &RepoDid, indexer: usize, ttl: Option<u64>, seconds: i64| {
        let entry = Entry {
            did: INDEXERS[indexer],
            lxm: METHODS,
            ttl,
        };
        world.allow_indexer(repo, "nel", entry, seconds);
        Written { ttl }
    };
    let entries = [0, 1].map(|n| [Some(entry(&repos[n], 0, None, 2)), None]);
    let blocks = [0, 1].map(|n| {
        world.block_indexers(&repos[n], "nel", &[], 3);
        [false, false]
    });
    let index = world.index();
    index.rebuild().unwrap();
    for repo in &repos {
        index.refresh_collaborators(repo).unwrap();
    }
    let mut truth = Truth {
        entries,
        blocks,
        roster: [BTreeSet::new(), BTreeSet::new()],
        registered: [true, true],
        loaded: [true, true],
        roster_loaded: [true, true],
        registration: [0, 0],
        changes: [0, 0],
    };
    check(&index, &repos, &truth, 0, &Step::Finish(0));
    thread::scope(|scope| {
        let mut flights: Vec<Flight<'_>> = Vec::new();
        for (at, step) in steps.iter().enumerate() {
            seconds += 1;
            match *step {
                Step::Allow(n, indexer, ttl) => {
                    truth.entries[n][indexer] = Some(entry(&repos[n], indexer, ttl, seconds));
                }
                Step::Disallow(n, indexer) => {
                    if truth.entries[n][indexer].take().is_none() {
                        continue;
                    }
                    world.disallow_indexer(&repos[n], "nel", INDEXERS[indexer]);
                }
                Step::Block(n, blocked) => {
                    let dids: Vec<&str> = (0..INDEXERS.len())
                        .filter(|indexer| blocked[*indexer])
                        .map(|indexer| INDEXERS[indexer])
                        .collect();
                    world.block_indexers(&repos[n], "nel", &dids, seconds);
                    truth.blocks[n] = blocked;
                }
                Step::Grant(n, who) => {
                    if !truth.roster[n].insert(who) {
                        continue;
                    }
                    world.set_collaborator(&repos[n], PEOPLE[who], true);
                }
                Step::Revoke(n, who) => {
                    if !truth.roster[n].remove(&who) {
                        continue;
                    }
                    world.set_collaborator(&repos[n], PEOPLE[who], false);
                }
                Step::Begin(n, refresher) => {
                    if flights.len() == 2 {
                        continue;
                    }
                    let (started, reading) = match refresher {
                        Refresher::Roster => {
                            (Point::BeforeCollaboratorsRead, Point::BeforeRosterRefresh)
                        }
                        Refresher::Lists | Refresher::Collaborators => {
                            (Point::BeforeListRead, Point::BeforeListPublish)
                        }
                    };
                    let (read, read_probe) = Pause::at(started);
                    let (publish, publish_probe) = Pause::at(reading);
                    let (index, repo) = (&index, &repos[n]);
                    let refresh = scope.spawn(move || {
                        arm([read_probe, publish_probe]);
                        let refreshed = match refresher {
                            Refresher::Lists => index.refresh_indexers(repo),
                            Refresher::Collaborators | Refresher::Roster => {
                                index.refresh_collaborators(repo)
                            }
                        };
                        refreshed.unwrap();
                    });
                    read.wait();
                    flights.push(Flight {
                        repo: n,
                        refresher,
                        read_after: None,
                        registration: truth.registered[n].then_some(truth.registration[n]),
                        read: Some(read),
                        publish,
                        refresh,
                    });
                }
                Step::Read(slot) => {
                    if let Some(slot) = slot.checked_rem(flights.len()) {
                        let n = flights[slot].repo;
                        flights[slot].read(truth.changes[n]);
                    }
                }
                Step::Finish(slot) => {
                    let Some(slot) = slot.checked_rem(flights.len()) else {
                        continue;
                    };
                    let mut flight = flights.remove(slot);
                    let n = flight.repo;
                    flight.read(truth.changes[n]);
                    flight.publish.resume();
                    flight.refresh.join().unwrap();
                    if flight.read_after < Some(truth.changes[n]) {
                        OVERTAKEN.fetch_add(1, Ordering::Relaxed);
                    }
                    if flight.registration.is_none() {
                        STARTED_AWAY.fetch_add(1, Ordering::Relaxed);
                    }
                    if truth.registered[n] && flight.registration == Some(truth.registration[n]) {
                        truth.loaded[n] = true;
                        truth.roster_loaded[n] |= flight.refresher != Refresher::Lists;
                    }
                }
                Step::Deregister(n) => {
                    if !truth.registered[n] {
                        continue;
                    }
                    world.drop_manifest(&repos[n]);
                    index.forget_repo(&repos[n]);
                    truth.registered[n] = false;
                    truth.loaded[n] = false;
                    truth.roster_loaded[n] = false;
                    truth.registration[n] += 1;
                }
                Step::Register(n) => {
                    if truth.registered[n] {
                        continue;
                    }
                    world.seed_private_manifest(&repos[n], "nel", NAMES[n]);
                    index.refresh_manifest(&repos[n]);
                    truth.registered[n] = true;
                    truth.registration[n] += 1;
                }
            }
            if let Step::Allow(n, ..)
            | Step::Disallow(n, _)
            | Step::Block(n, _)
            | Step::Grant(n, _)
            | Step::Revoke(n, _)
            | Step::Deregister(n)
            | Step::Register(n) = *step
            {
                truth.changes[n] += 1;
            }
            // same as an xrpc write, which refreshes the index before it answers
            if let Step::Allow(n, ..) | Step::Disallow(n, _) | Step::Block(n, _) = *step
                && truth.registered[n]
            {
                index.refresh_indexers(&repos[n]).unwrap();
                truth.loaded[n] = true;
            }
            // grants also refresh the roster, like commit_collaborators
            if let Step::Grant(n, _) | Step::Revoke(n, _) = *step
                && truth.registered[n]
            {
                index.refresh_collaborators(&repos[n]).unwrap();
                truth.loaded[n] = true;
                truth.roster_loaded[n] = true;
            }
            check(&index, &repos, &truth, at + 1, step);
        }
        for mut flight in flights {
            flight.read(0);
            flight.publish.resume();
            flight.refresh.join().unwrap();
        }
    });
}

#[test]
fn a_refresh_that_read_before_a_write_publishes_nothing_after_it() {
    run_schedule(&[
        Step::Begin(0, Refresher::Lists),
        Step::Read(0),
        Step::Disallow(0, 0),
        Step::Finish(0),
    ]);
    run_schedule(&[
        Step::Begin(0, Refresher::Collaborators),
        Step::Read(0),
        Step::Block(0, [true, false]),
        Step::Finish(0),
    ]);
}

#[test]
fn a_refresh_that_started_late_but_read_early_publishes_nothing_after_a_write() {
    run_schedule(&[
        Step::Begin(0, Refresher::Lists),
        Step::Begin(0, Refresher::Lists),
        Step::Read(1),
        Step::Allow(0, 1, None),
        Step::Read(0),
        Step::Finish(1),
        Step::Finish(0),
    ]);
}

#[test]
fn a_refresh_that_read_before_an_evacuation_publishes_nothing_after_it() {
    run_schedule(&[
        Step::Begin(0, Refresher::Collaborators),
        Step::Read(0),
        Step::Deregister(0),
        Step::Finish(0),
    ]);
    run_schedule(&[
        Step::Begin(0, Refresher::Lists),
        Step::Read(0),
        Step::Deregister(0),
        Step::Disallow(0, 0),
        Step::Register(0),
        Step::Finish(0),
    ]);
}

#[test]
fn a_refresh_that_read_while_the_repo_was_away_publishes_nothing_after_it_returns() {
    run_schedule(&[
        Step::Deregister(0),
        Step::Begin(0, Refresher::Lists),
        Step::Read(0),
        Step::Disallow(0, 0),
        Step::Register(0),
        Step::Finish(0),
    ]);
}

#[test]
fn a_roster_refresh_that_read_before_the_first_add_installs_nothing_after_it() {
    run_schedule(&[
        Step::Begin(0, Refresher::Roster),
        Step::Read(0),
        Step::Grant(0, 0),
        Step::Finish(0),
    ]);
}

#[test]
fn a_roster_refresh_that_read_before_an_evacuation_installs_nothing_after_it() {
    run_schedule(&[
        Step::Begin(0, Refresher::Roster),
        Step::Read(0),
        Step::Deregister(0),
        Step::Finish(0),
    ]);
    run_schedule(&[
        Step::Begin(0, Refresher::Roster),
        Step::Read(0),
        Step::Deregister(0),
        Step::Grant(0, 0),
        Step::Register(0),
        Step::Finish(0),
    ]);
    run_schedule(&[
        Step::Deregister(0),
        Step::Begin(0, Refresher::Roster),
        Step::Read(0),
        Step::Finish(0),
    ]);
}

const TTLS: [Option<u64>; 2] = [None, Some(7_200)];

fn step() -> impl proptest::strategy::Strategy<Value = Step> {
    use proptest::prelude::*;
    let repo = || 0..NAMES.len();
    let indexer = || 0..INDEXERS.len();
    prop_oneof![
        3 => (repo(), indexer(), proptest::sample::select(TTLS.to_vec()))
            .prop_map(|(repo, indexer, ttl)| Step::Allow(repo, indexer, ttl)),
        3 => (repo(), indexer()).prop_map(|(repo, indexer)| Step::Disallow(repo, indexer)),
        1 => (repo(), any::<[bool; 2]>()).prop_map(|(repo, blocked)| Step::Block(repo, blocked)),
        2 => (repo(), 0..PEOPLE.len()).prop_map(|(repo, who)| Step::Grant(repo, who)),
        2 => (repo(), 0..PEOPLE.len()).prop_map(|(repo, who)| Step::Revoke(repo, who)),
        3 => (
            repo(),
            prop_oneof![
                Just(Refresher::Lists),
                Just(Refresher::Collaborators),
                Just(Refresher::Roster),
            ],
        )
            .prop_map(|(repo, refresher)| Step::Begin(repo, refresher)),
        2 => (0usize..2).prop_map(Step::Read),
        3 => (0usize..2).prop_map(Step::Finish),
        1 => repo().prop_map(Step::Deregister),
        1 => repo().prop_map(Step::Register),
    ]
}

#[test]
fn lists_settle_on_what_was_written_whatever_order_refreshes_publish_in() {
    let cases = std::env::var("KNOT_LIST_SCHEDULE_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(64);
    let mut runner = proptest::test_runner::TestRunner::new(proptest::test_runner::Config {
        cases,
        ..proptest::test_runner::Config::default()
    });
    runner
        .run(&proptest::collection::vec(step(), 1..30), |steps| {
            run_schedule(&steps);
            Ok(())
        })
        .unwrap();
    for (name, count) in [
        ("publish overtaken by a change", &OVERTAKEN),
        ("refresh started while the repo was away", &STARTED_AWAY),
    ] {
        assert!(count.load(Ordering::Relaxed) > 0, "no {name} ever happened");
    }
}
