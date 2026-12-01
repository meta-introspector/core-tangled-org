mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use knot_index::LeaseTtl;
use knot_types::{Did, Indexers, RepoDid, ServiceDid, Visibility};
use knot_xrpc::notify::SweepMemory;
use proptest::prelude::*;

use common::{Sent, World, declared};

const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
const GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";
const TTL_SECS: i64 = LeaseTtl::DEFAULT.get().as_secs() as i64;
const RENEW_AFTER_SECS: i64 = 3_600;
const RETIRE_AFTER_SECS: i64 = 86_400;
const STEPS: [u64; 5] = [600, 3_601, 86_400, 2 * 86_400, 3 * 86_400];
const HOSTS: [&str; 2] = ["bobbin.example", "deliberi.example"];

static SWEEPS: AtomicUsize = AtomicUsize::new(0);
static LAPSES: AtomicUsize = AtomicUsize::new(0);
static GRANTS: AtomicUsize = AtomicUsize::new(0);
static RETRIED: AtomicUsize = AtomicUsize::new(0);
static QUIET_AFTER_COVERED: AtomicUsize = AtomicUsize::new(0);

fn indexer(index: usize) -> ServiceDid {
    ServiceDid::new(format!("did:web:{}", HOSTS[index])).unwrap()
}

#[derive(Debug, Clone)]
enum Op {
    Refresh(usize, usize),
    Revoke(usize, usize),
    Advance(usize),
    Outage(usize, bool),
    Sweep,
    Restart,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0usize..2, 0usize..2).prop_map(|(repo, indexer)| Op::Refresh(repo, indexer)),
        2 => (0usize..2, 0usize..2).prop_map(|(repo, indexer)| Op::Revoke(repo, indexer)),
        3 => (0..STEPS.len()).prop_map(Op::Advance),
        2 => (0usize..2, any::<bool>()).prop_map(|(indexer, down)| Op::Outage(indexer, down)),
        5 => Just(Op::Sweep),
        1 => Just(Op::Restart),
    ]
}

type Pair = (usize, usize);

struct Model {
    now: i64,
    leases: BTreeMap<Pair, (i64, i64)>,
    swept: BTreeMap<Pair, i64>,
}

impl Model {
    fn refresh(&mut self, pair: Pair) {
        let fresh = (self.now + TTL_SECS, self.now);
        let stored = match self.leases.get(&pair) {
            Some(&(expiry, renewed)) if (0..RENEW_AFTER_SECS).contains(&(self.now - renewed)) => {
                (expiry, renewed)
            }
            Some(&(expiry, _)) => (fresh.0.max(expiry), fresh.1),
            None => fresh,
        };
        self.leases.insert(pair, stored);
    }

    fn covered(&self) -> BTreeSet<Pair> {
        self.leases
            .iter()
            .filter(|(_, (expiry, _))| *expiry > self.now)
            .map(|(pair, _)| *pair)
            .collect()
    }
}

async fn indexer_world() -> World {
    let declared = (0..HOSTS.len())
        .map(|index| declared(indexer(index).as_str(), &[DESCRIBE]))
        .collect();
    let world = World::declaring_administered(Indexers::new(declared).unwrap());
    for host in HOSTS {
        let did = Did::new_owned(format!("did:web:{host}")).unwrap();
        world.publish_service(&did, "#tangled_indexer", &format!("https://{host}"));
        world.register_notify(&did, host).await;
    }
    world
}

fn private_repo(world: &World, name: &str) -> RepoDid {
    let repo = world.fixture_repo(name, Visibility::Private);
    world.list_default_indexers(&repo);
    repo
}

type Told = BTreeMap<(&'static str, usize), Vec<BTreeSet<String>>>;

fn reported(heard: &[Sent]) -> Told {
    let mut told = Told::new();
    for sent in heard {
        let key = [LAPSED, GRANTED]
            .into_iter()
            .flat_map(|method| (0..HOSTS.len()).map(move |index| (method, index)))
            .find(|(method, index)| {
                sent.url.as_str() == format!("https://{}/xrpc/{method}", HOSTS[*index])
            })
            .expect("only lapses and grants are expected here");
        let spaces: BTreeSet<String> = sent.body["spaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|space| space.as_str().unwrap().to_string())
            .collect();
        told.entry(key).or_default().push(spaces);
    }
    told
}

async fn drive(mut ops: Vec<Op>) {
    ops.extend([Op::Outage(0, false), Op::Outage(1, false), Op::Sweep]);
    let world = indexer_world().await;
    let repos = [private_repo(&world, "alpha"), private_repo(&world, "bravo")];
    let mut model = Model {
        now: world.state.now().get(),
        leases: BTreeMap::new(),
        swept: BTreeMap::new(),
    };
    let mut down = [false; HOSTS.len()];
    let mut deferred = [false; HOSTS.len()];
    let mut active = [true; HOSTS.len()];
    let mut failing_since: [Option<i64>; HOSTS.len()] = [None; HOSTS.len()];
    let mut memory = SweepMemory::default();
    for (step, op) in ops.into_iter().enumerate() {
        match op {
            Op::Refresh(repo, index) => {
                world
                    .state
                    .index
                    .refresh_lease(&repos[repo], &indexer(index), world.state.now());
                model.refresh((repo, index));
            }
            Op::Revoke(repo, index) => {
                world.state.index.drop_lease(&repos[repo], &indexer(index));
                model.leases.remove(&(repo, index));
            }
            Op::Advance(which) => {
                world.advance(Duration::from_secs(STEPS[which]));
                model.now += STEPS[which] as i64;
            }
            Op::Outage(index, is_down) => {
                world.set_host_down(HOSTS[index], is_down);
                down[index] = is_down;
                if !is_down && !active[index] {
                    let did = Did::new_owned(indexer(index).as_str()).unwrap();
                    world.register_notify(&did, HOSTS[index]).await;
                    active[index] = true;
                }
            }
            Op::Restart => memory = SweepMemory::default(),
            Op::Sweep => {
                knot_xrpc::notify::sweep(&world.state, &mut memory).await;
                let heard = world.sent();
                let covered = model.covered();
                let mut expected = Told::new();
                let mut attempted = [false; HOSTS.len()];
                let previously_covered = model.swept.keys().copied().collect();
                let revoked: BTreeSet<_> = model
                    .swept
                    .iter()
                    .filter(|(pair, expiry)| **expiry > model.now && !covered.contains(*pair))
                    .map(|(pair, _)| *pair)
                    .collect();
                let granted: BTreeSet<_> =
                    covered.difference(&previously_covered).copied().collect();
                let changes = [(LAPSED, revoked.iter()), (GRANTED, granted.iter())];
                for (method, pairs) in changes {
                    for (repo, index) in pairs {
                        if !active[*index] {
                            continue;
                        }
                        attempted[*index] = true;
                        if down[*index] {
                            deferred[*index] = true;
                            continue;
                        }
                        let told = expected
                            .entry((method, *index))
                            .or_insert_with(|| vec![BTreeSet::new()]);
                        told[0].insert(repos[*repo].to_string());
                    }
                }
                let got = reported(&heard);
                assert_eq!(
                    got, expected,
                    "step {step}: each pair's transition once, to its indexer"
                );
                SWEEPS.fetch_add(1, Ordering::SeqCst);
                for (method, index) in got.keys() {
                    let count = if *method == LAPSED { &LAPSES } else { &GRANTS };
                    count.fetch_add(1, Ordering::SeqCst);
                    if std::mem::replace(&mut deferred[*index], false) {
                        RETRIED.fetch_add(1, Ordering::SeqCst);
                    }
                }
                if expected.is_empty() && !model.swept.is_empty() && covered == previously_covered {
                    QUIET_AFTER_COVERED.fetch_add(1, Ordering::SeqCst);
                }
                for index in 0..HOSTS.len() {
                    if !attempted[index] {
                        continue;
                    }
                    if down[index] {
                        let begin = failing_since[index].get_or_insert(model.now);
                        if model.now - *begin >= RETIRE_AFTER_SECS {
                            active[index] = false;
                            failing_since[index] = None;
                            deferred[index] = false;
                        }
                    } else {
                        failing_since[index] = None;
                    }
                }
                model.swept.retain(|(repo, index), expiry| {
                    active[*index]
                        && down[*index]
                        && (*expiry > model.now || covered.contains(&(*repo, *index)))
                });
                for pair @ (_, index) in covered {
                    if active[index] && (!down[index] || model.swept.contains_key(&pair)) {
                        model.swept.insert(pair, model.leases[&pair].0);
                    }
                }
            }
        }
    }
}

#[test]
fn every_change_in_coverage_is_reported_once_and_nothing_else() {
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 32,
        ..ProptestConfig::default()
    });
    tokio::runtime::Runtime::new().unwrap().block_on(drive(vec![
        Op::Refresh(0, 0),
        Op::Sweep,
        Op::Sweep,
        Op::Revoke(0, 0),
        Op::Outage(0, true),
        Op::Sweep,
    ]));
    runner
        .run(&prop::collection::vec(op(), 1..30), |ops| {
            tokio::runtime::Runtime::new().unwrap().block_on(drive(ops));
            Ok(())
        })
        .unwrap();
    assert!(SWEEPS.load(Ordering::SeqCst) > 0, "no sweep ran");
    assert!(
        LAPSES.load(Ordering::SeqCst) > 0,
        "no lapse was ever reported"
    );
    assert!(
        GRANTS.load(Ordering::SeqCst) > 0,
        "no grant was ever reported"
    );
    assert!(
        RETRIED.load(Ordering::SeqCst) > 0,
        "no notice deferred by an outage was ever retried"
    );
    assert!(
        QUIET_AFTER_COVERED.load(Ordering::SeqCst) > 0,
        "no sweep ever saw a still covered pair and stayed quiet"
    );
}
