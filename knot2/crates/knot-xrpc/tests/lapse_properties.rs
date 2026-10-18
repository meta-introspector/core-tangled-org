mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use knot_index::LeaseTtl;
use knot_types::{AccountDid, Did, RepoDid, Syncers, UnixSeconds, Visibility};
use knot_xrpc::notify::SweepMemory;
use proptest::prelude::*;

use common::{Sent, World, declared, fencer, kelp, owner, squid};

const WRITE: &str = "org.tangled.space.notifyWrite";
const LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
const TTL_SECS: i64 = LeaseTtl::DEFAULT.get().as_secs() as i64;
const RENEW_AFTER_SECS: i64 = 3_600;
const STEPS: [u64; 5] = [600, 3_601, 86_400, 2 * 86_400, 3 * 86_400];

static SWEEPS: AtomicUsize = AtomicUsize::new(0);
static REPORTED: AtomicUsize = AtomicUsize::new(0);
static QUIET_AFTER_COVERED: AtomicUsize = AtomicUsize::new(0);

fn account(index: u8) -> AccountDid {
    match index {
        0 => owner(),
        1 => squid(),
        _ => kelp(),
    }
}

#[derive(Debug, Clone)]
enum Op {
    Renew(u8),
    AddCollab(usize, u8),
    RemoveCollab(usize, u8),
    Block(u8),
    Advance(usize),
    Sweep,
    Restart,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (0u8..3).prop_map(Op::Renew),
        2 => (0usize..2, 1u8..3).prop_map(|(repo, who)| Op::AddCollab(repo, who)),
        2 => (0usize..2, 1u8..3).prop_map(|(repo, who)| Op::RemoveCollab(repo, who)),
        1 => (1u8..3).prop_map(Op::Block),
        3 => (0..STEPS.len()).prop_map(Op::Advance),
        5 => Just(Op::Sweep),
        1 => Just(Op::Restart),
    ]
}

struct Model {
    now: i64,
    collaborators: [BTreeSet<u8>; 2],
    blocked: BTreeSet<u8>,
    leases: BTreeMap<u8, (i64, i64)>,
    swept: BTreeSet<usize>,
}

impl Model {
    fn is_member(&self, who: u8) -> bool {
        who == 0 || self.collaborators.iter().any(|set| set.contains(&who))
    }

    fn renew(&mut self, who: u8) {
        if !self.is_member(who) {
            return;
        }
        let fresh = (self.now + TTL_SECS, self.now);
        let stored = match self.leases.get(&who) {
            Some(&(expiry, renewed)) if (0..RENEW_AFTER_SECS).contains(&(self.now - renewed)) => {
                (expiry, renewed)
            }
            Some(&(expiry, _)) => (fresh.0.max(expiry), fresh.1),
            None => fresh,
        };
        self.leases.insert(who, stored);
    }

    fn covered(&self) -> BTreeSet<usize> {
        (0..2)
            .filter(|repo| {
                let mut members = self.collaborators[*repo].iter().copied().chain([0]);
                members.any(|who| {
                    !self.blocked.contains(&who)
                        && self
                            .leases
                            .get(&who)
                            .is_some_and(|(expiry, _)| *expiry > self.now)
                })
            })
            .collect()
    }
}

fn syncer_world() -> World {
    let bobbin = Did::new_owned("did:web:bobbin.example").unwrap();
    let declared = vec![declared(bobbin.as_str(), &[LAPSED, WRITE])];
    let world = World::declaring_administered(Syncers::new(declared).unwrap());
    world.publish_service(&bobbin, "#tangled_syncer", "https://bobbin.example");
    world
}

// all notices share one queue so the fence arrives after every lapse queued before it
async fn heard_since_last_fence(world: &World, fence: &RepoDid, round: usize) -> Vec<Sent> {
    world.state.index.renew_lease(&fencer(), world.state.now());
    let path = world.layout.repo_path(fence).unwrap();
    let rkey = knot_types::RecordRkey::new(format!("fence{round}")).unwrap();
    world.publish(fence, &path, &[rkey], world.state.now());
    let mut heard = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            heard.extend(world.sent());
            if heard
                .iter()
                .any(|sent| sent.body["space"] == fence.as_str())
            {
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

fn reported(heard: &[Sent], fence: &RepoDid) -> Vec<BTreeSet<String>> {
    heard
        .iter()
        .map(|sent| {
            assert_eq!(
                sent.url.as_str(),
                format!("https://bobbin.example/xrpc/{LAPSED}")
            );
            sent.body["spaces"]
                .as_array()
                .expect("only lapses are expected here")
                .iter()
                .map(|space| space.as_str().unwrap().to_string())
                .filter(|space| space != fence.as_str())
                .collect()
        })
        .collect()
}

async fn drive(ops: Vec<Op>) {
    let world = syncer_world();
    let repos = [
        world.fixture_repo("alpha", Visibility::Private),
        world.fixture_repo("bravo", Visibility::Private),
    ];
    let fence = world.fixture_repo("fence", Visibility::Private);
    world.add_collaborator(&fence, &fencer(), &owner(), UnixSeconds::new(1_000));
    let mut model = Model {
        now: world.state.now().get(),
        collaborators: Default::default(),
        blocked: BTreeSet::new(),
        leases: BTreeMap::new(),
        swept: BTreeSet::new(),
    };
    let mut memory = SweepMemory::default();
    for (step, op) in ops.into_iter().enumerate() {
        let at = UnixSeconds::new(2_000 + step as i64);
        match op {
            Op::Renew(who) => {
                world
                    .state
                    .index
                    .renew_lease(&account(who), world.state.now());
                model.renew(who);
            }
            Op::AddCollab(repo, who) => {
                if model.collaborators[repo].insert(who) {
                    world.add_collaborator(&repos[repo], &account(who), &owner(), at);
                }
            }
            Op::RemoveCollab(repo, who) => {
                if model.collaborators[repo].remove(&who) {
                    world.remove_collaborator(&repos[repo], &account(who), at);
                }
            }
            Op::Block(who) => {
                if model.blocked.insert(who) {
                    world.ban(&account(who), at);
                }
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
                let expected: BTreeSet<String> = model
                    .swept
                    .difference(&covered)
                    .map(|repo| repos[*repo].to_string())
                    .collect();
                let got = reported(&heard, &fence);
                let got: Vec<&BTreeSet<String>> =
                    got.iter().filter(|set| !set.is_empty()).collect();
                match expected.is_empty() {
                    true => assert!(got.is_empty(), "step {step}: a false lapse {got:?}"),
                    false => assert_eq!(got, vec![&expected], "step {step}: each transition once"),
                }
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
        "no sweep ever saw a still covered repo and stayed quiet"
    );
}
