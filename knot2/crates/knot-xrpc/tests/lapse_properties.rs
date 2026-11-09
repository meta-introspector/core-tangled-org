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
const TTL_SECS: i64 = LeaseTtl::DEFAULT.get().as_secs() as i64;
const RENEW_AFTER_SECS: i64 = 3_600;
const STEPS: [u64; 5] = [600, 3_601, 86_400, 2 * 86_400, 3 * 86_400];
const HOSTS: [&str; 2] = ["bobbin.example", "deliberi.example"];

static SWEEPS: AtomicUsize = AtomicUsize::new(0);
static REPORTED: AtomicUsize = AtomicUsize::new(0);
static QUIET_AFTER_COVERED: AtomicUsize = AtomicUsize::new(0);

fn indexer(index: usize) -> ServiceDid {
    ServiceDid::new(format!("did:web:{}", HOSTS[index])).unwrap()
}

#[derive(Debug, Clone)]
enum Op {
    Refresh(usize, usize),
    Advance(usize),
    Sweep,
    Restart,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0usize..2, 0usize..2).prop_map(|(repo, indexer)| Op::Refresh(repo, indexer)),
        3 => (0..STEPS.len()).prop_map(Op::Advance),
        5 => Just(Op::Sweep),
        1 => Just(Op::Restart),
    ]
}

type Pair = (usize, usize);

struct Model {
    now: i64,
    leases: BTreeMap<Pair, (i64, i64)>,
    swept: BTreeSet<Pair>,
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

fn indexer_world() -> World {
    let declared = (0..HOSTS.len())
        .map(|index| declared(indexer(index).as_str(), &[DESCRIBE]))
        .collect();
    let world = World::declaring_administered(Indexers::new(declared).unwrap());
    for host in HOSTS {
        let did = Did::new_owned(format!("did:web:{host}")).unwrap();
        world.publish_service(&did, "#tangled_indexer", &format!("https://{host}"));
    }
    world
}

fn private_repo(world: &World, name: &str) -> RepoDid {
    let repo = world.fixture_repo(name, Visibility::Private);
    world.list_default_indexers(&repo);
    repo
}

// all notices share one queue so the fence arrives after every lapse queued before it
async fn heard_since_last_fence(world: &World, fence: &RepoDid, round: usize) -> Vec<Sent> {
    for index in 0..HOSTS.len() {
        world
            .state
            .index
            .refresh_lease(fence, &indexer(index), world.state.now());
    }
    let path = world.layout.repo_path(fence).unwrap();
    let rkey = knot_types::RecordRkey::new(format!("fence{round}")).unwrap();
    world.publish(fence, &path, &[rkey], world.state.now());
    let mut heard = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            heard.extend(world.sent());
            let fences = heard
                .iter()
                .filter(|sent| sent.body["space"] == fence.as_str())
                .count();
            if fences == HOSTS.len() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the fence write lands");
    heard.retain(|sent| sent.body["space"] != fence.as_str());
    heard
}

fn reported(heard: &[Sent], fence: &RepoDid) -> BTreeMap<usize, Vec<BTreeSet<String>>> {
    let mut told: BTreeMap<usize, Vec<BTreeSet<String>>> = BTreeMap::new();
    for sent in heard {
        let index = HOSTS
            .iter()
            .position(|host| sent.url.as_str() == format!("https://{host}/xrpc/{LAPSED}"))
            .expect("only lapses are expected here");
        let spaces: BTreeSet<String> = sent.body["spaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|space| space.as_str().unwrap().to_string())
            .filter(|space| space != fence.as_str())
            .collect();
        if !spaces.is_empty() {
            told.entry(index).or_default().push(spaces);
        }
    }
    told
}

async fn drive(ops: Vec<Op>) {
    let world = indexer_world();
    let repos = [private_repo(&world, "alpha"), private_repo(&world, "bravo")];
    let fence = private_repo(&world, "fence");
    let mut model = Model {
        now: world.state.now().get(),
        leases: BTreeMap::new(),
        swept: BTreeSet::new(),
    };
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
            Op::Advance(which) => {
                world.advance(Duration::from_secs(STEPS[which]));
                model.now += STEPS[which] as i64;
            }
            Op::Restart => memory = SweepMemory::default(),
            Op::Sweep => {
                knot_xrpc::notify::sweep(&world.state, &mut memory).await;
                let heard = heard_since_last_fence(&world, &fence, step).await;
                let covered = model.covered();
                let mut expected: BTreeMap<usize, Vec<BTreeSet<String>>> = BTreeMap::new();
                for (repo, index) in model.swept.difference(&covered) {
                    let lapsed = expected
                        .entry(*index)
                        .or_insert_with(|| vec![BTreeSet::new()]);
                    lapsed[0].insert(repos[*repo].to_string());
                }
                let got = reported(&heard, &fence);
                assert_eq!(
                    got, expected,
                    "step {step}: each pair's transition once, to its indexer"
                );
                SWEEPS.fetch_add(1, Ordering::SeqCst);
                REPORTED.fetch_add(got.len(), Ordering::SeqCst);
                if expected.is_empty() && !model.swept.is_empty() && covered == model.swept {
                    QUIET_AFTER_COVERED.fetch_add(1, Ordering::SeqCst);
                }
                model.swept = covered;
            }
        }
    }
}

#[test]
fn every_covered_to_uncovered_transition_is_reported_once_and_nothing_else() {
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 32,
        ..ProptestConfig::default()
    });
    runner
        .run(&prop::collection::vec(op(), 1..30), |ops| {
            tokio::runtime::Runtime::new().unwrap().block_on(drive(ops));
            Ok(())
        })
        .unwrap();
    assert!(SWEEPS.load(Ordering::SeqCst) > 0, "no sweep ran");
    assert!(
        REPORTED.load(Ordering::SeqCst) > 0,
        "no lapse was ever reported"
    );
    assert!(
        QUIET_AFTER_COVERED.load(Ordering::SeqCst) > 0,
        "no sweep ever saw a still covered pair and stayed quiet"
    );
}
