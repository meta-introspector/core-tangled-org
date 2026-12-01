mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use knot_cob::{CobHome, CobStore};
use knot_cobs::{RepoRef, RepoRegistryCob};
use knot_git::Repo;
use knot_index::LeaseTtl;
use knot_types::{AccountDid, Did, Indexers, OwnerDid, RepoDid, RepoRkey, ServiceDid, Visibility};
use knot_xrpc::notify::SweepMemory;
use proptest::prelude::*;

use common::{
    Sent, World, bearer_headers_at, declared, enable_chain, kelp, knot_service_did, nsid, owner,
    post_raw, squid,
};

const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
const GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";
const DELETED: &str = "org.tangled.space.notifySpaceDeleted";
const TTL_SECS: i64 = LeaseTtl::DEFAULT.get().as_secs() as i64;
const RENEW_AFTER_SECS: i64 = 3_600;
const STEPS: [u64; 4] = [600, 3_601, 86_400, 2 * 86_400];
const HOSTS: [&str; 2] = ["bobbin.example", "deliberi.example"];
const NAMES: [&str; 2] = ["alpha", "bravo"];
const REPOS: usize = NAMES.len();

static LAPSES: AtomicUsize = AtomicUsize::new(0);
static GRANTS: AtomicUsize = AtomicUsize::new(0);
static IMMEDIATE_GRANTS: AtomicUsize = AtomicUsize::new(0);
static DELETES: AtomicUsize = AtomicUsize::new(0);
static SWEPT_DELETES: AtomicUsize = AtomicUsize::new(0);

fn indexer(index: usize) -> ServiceDid {
    ServiceDid::new(format!("did:web:{}", HOSTS[index])).unwrap()
}

fn people() -> [AccountDid; 2] {
    [squid(), kelp()]
}

#[derive(Debug, Clone, Copy)]
enum Editor {
    Owner,
    Collaborator(usize),
}

#[derive(Debug, Clone)]
enum Op {
    Refresh(usize, usize),
    Add(usize, usize),
    Remove(usize, usize),
    Ban(usize),
    Publish(usize),
    Delete(usize),
    // the registry forgets the repo and nobody is told until the sweeper runs
    Deregister(usize),
    Advance(usize),
    Sweep,
    Restart,
}

fn editor() -> impl Strategy<Value = Editor> {
    prop_oneof![
        Just(Editor::Owner),
        (0usize..2).prop_map(Editor::Collaborator)
    ]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        5 => (0..REPOS, 0..HOSTS.len()).prop_map(|(repo, index)| Op::Refresh(repo, index)),
        2 => (0..REPOS, 0usize..2).prop_map(|(repo, who)| Op::Add(repo, who)),
        3 => (0..REPOS, 0usize..2).prop_map(|(repo, who)| Op::Remove(repo, who)),
        1 => (0usize..2).prop_map(Op::Ban),
        1 => (0..REPOS).prop_map(Op::Publish),
        1 => (0..REPOS).prop_map(Op::Delete),
        1 => (0..REPOS).prop_map(Op::Deregister),
        3 => (0..STEPS.len()).prop_map(Op::Advance),
        5 => Just(Op::Sweep),
        1 => Just(Op::Restart),
    ]
}

type Pair = (usize, usize);

// this is what the knot knows, not what the indexers hold
struct Model {
    now: i64,
    editors: [Editor; REPOS],
    collaborators: [BTreeSet<usize>; REPOS],
    banned: BTreeSet<usize>,
    public: [bool; REPOS],
    gone: [bool; REPOS],
    leases: BTreeMap<Pair, (i64, i64)>,
    swept: BTreeMap<Pair, i64>,
}

impl Model {
    // a lease counts only while the editor who listed it still has access
    // publishing ends every listing
    fn listed(&self, (repo, _): Pair) -> bool {
        !self.gone[repo]
            && !self.public[repo]
            && match self.editors[repo] {
                Editor::Owner => true,
                Editor::Collaborator(who) => self.collaborators[repo].contains(&who),
            }
    }

    fn covered(&self) -> BTreeMap<Pair, i64> {
        self.leases
            .iter()
            .filter(|(pair, (expiry, _))| *expiry > self.now && self.listed(**pair))
            .map(|(pair, (expiry, _))| (*pair, *expiry))
            .collect()
    }

    fn refresh(&mut self, pair: Pair) {
        if !self.listed(pair) {
            return;
        }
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
}

type Told = BTreeMap<(&'static str, usize), BTreeSet<String>>;

const WRITE: &str = "org.tangled.space.notifyWrite";

// a publish also sends a write notice to lease holders, and the model skips those
fn lease_notices(heard: &[Sent]) -> impl Iterator<Item = &Sent> {
    heard
        .iter()
        .filter(|sent| !sent.url.path().ends_with(WRITE))
}

fn told(heard: &[Sent]) -> Told {
    let mut told = Told::new();
    for sent in lease_notices(heard) {
        let (method, index) = [LAPSED, GRANTED, DELETED]
            .into_iter()
            .flat_map(|method| (0..HOSTS.len()).map(move |index| (method, index)))
            .find(|(method, index)| {
                sent.url.as_str() == format!("https://{}/xrpc/{method}", HOSTS[*index])
            })
            .unwrap_or_else(|| panic!("an unexpected notice went out: {}", sent.url));
        let spaces = match method {
            DELETED => vec![sent.body["space"].as_str().unwrap().to_string()],
            _ => sent.body["spaces"]
                .as_array()
                .unwrap()
                .iter()
                .map(|space| space.as_str().unwrap().to_string())
                .collect(),
        };
        told.entry((method, index)).or_default().extend(spaces);
    }
    told
}

async fn indexer_world() -> World {
    let declared = (0..HOSTS.len())
        .map(|index| declared(indexer(index).as_str(), &[DESCRIBE]))
        .collect();
    let world = World::declaring_administered(Indexers::new(declared).unwrap());
    world.add_member(&owner(), &owner(), world.state.now());
    for host in HOSTS {
        let did = Did::new_owned(format!("did:web:{host}")).unwrap();
        world.publish_service(&did, "#tangled_indexer", &format!("https://{host}"));
        world.register_notify(&did, host).await;
    }
    world
}

fn deregister(world: &World, repo: &RepoDid, name: &str) {
    let meta = Repo::open(&world.state.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let [object] = store.list::<RepoRegistryCob>().unwrap()[..] else {
        panic!("one registry object");
    };
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    knot_cobs::deregister_repo(
        &store,
        &CobHome::from(&world.state.knot_did),
        object,
        RepoRef {
            owner: OwnerDid::from(owner()),
            rkey: RepoRkey::new(name).unwrap(),
        },
        repo.clone(),
        &signer,
        world.state.now(),
    )
    .unwrap();
    world.state.index.refresh_registry().unwrap();
}

async fn delete(world: &World, repo: &RepoDid) {
    const DELETE: &str = "org.tangled.repo.deleteRepo";
    let headers = bearer_headers_at(
        &nsid(DELETE),
        &owner(),
        &knot_service_did(),
        world.state.now(),
    );
    let body = serde_json::json!({ "repo": repo });
    let (status, answer) = post_raw(world, &format!("/xrpc/{DELETE}"), headers, body).await;
    assert_eq!(status, http::StatusCode::OK, "delete {repo}: {answer:?}");
}

async fn refresh(
    world: &World,
    repo: &RepoDid,
    indexer: &ServiceDid,
) -> (http::StatusCode, serde_json::Value) {
    const REFRESH: &str = "org.tangled.space.refreshLease";
    let audience = ServiceDid::new(repo.as_str()).unwrap();
    let headers = bearer_headers_at(&nsid(REFRESH), &owner(), &audience, world.state.now());
    let body = serde_json::json!({ "repo": repo, "indexer": indexer });
    let (status, answer) = post_raw(world, &format!("/xrpc/{REFRESH}"), headers, body).await;
    (status, serde_json::from_slice(&answer).unwrap_or_default())
}

// the owner flips the manifest to public with a putRecord
async fn publish(
    world: &World,
    repo: &RepoDid,
    name: &str,
    version: &str,
) -> (http::StatusCode, String) {
    const PUT_RECORD: &str = "com.atproto.repo.putRecord";
    const MANIFEST: &str = "org.tangled.repo.manifest";
    let audience = ServiceDid::new(repo.as_str()).unwrap();
    let headers = bearer_headers_at(&nsid(PUT_RECORD), &owner(), &audience, world.state.now());
    let body = serde_json::json!({
        "repo": repo,
        "collection": MANIFEST,
        "rkey": "self",
        "swapRecord": version,
        "record": {
            "$type": MANIFEST,
            "declaration": {
                "$type": format!("{MANIFEST}#declaration"),
                "owner": owner(),
                "name": name,
            },
            "visibility": "public",
            "createdAt": "1970-01-01T00:16:40Z",
        },
    });
    let (status, answer) = post_raw(world, &format!("/xrpc/{PUT_RECORD}"), headers, body).await;
    (status, format!("{answer:?}"))
}

fn stored_lease_repos(world: &World) -> BTreeSet<String> {
    let meta = Repo::open(&world.state.meta_path).unwrap();
    let reference = knot_types::RefName::new(knot_xrpc::LEASES_REF).unwrap();
    let Some(oid) = meta.find_ref(&reference).unwrap() else {
        return BTreeSet::new();
    };
    let blob = meta.git().find_object(oid.object_id()).unwrap();
    let stored: serde_json::Value = serde_json::from_slice(&blob.detach().data).unwrap();
    stored["leases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|lease| lease["repo"].as_str().unwrap().to_string())
        .collect()
}

// settling isn't enough on its own, a setup write can settle while this step's notice
// is still on the way
async fn heard_after(world: &World, settled_before: usize, expected: usize) -> Vec<Sent> {
    let mut heard = Vec::new();
    let settled = tokio::time::timeout(Duration::from_secs(10), async {
        while world.state.notify.settled() < settled_before + expected
            || lease_notices(&heard).count() < expected
        {
            heard.extend(world.sent());
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await;
    heard.extend(world.sent());
    assert!(
        settled.is_ok(),
        "expected {expected} notices to settle, heard {:?}",
        heard
            .iter()
            .map(|sent| sent.url.to_string())
            .collect::<Vec<_>>()
    );
    heard
}

fn expect(told: &mut Told, method: &'static str, (repo, index): Pair, repos: &[RepoDid]) {
    told.entry((method, index))
        .or_default()
        .insert(repos[repo].to_string());
}

async fn drive(editors: [Editor; REPOS], ops: Vec<Op>) {
    let mut world = indexer_world().await;
    let (repos, manifests): (Vec<RepoDid>, Vec<String>) = NAMES
        .iter()
        .zip(editors)
        .map(|(name, editor)| {
            let repo = world.fixture_repo(name, Visibility::Private);
            for person in people() {
                world.add_collaborator(&repo, &person, &owner(), world.state.now());
            }
            let listed_by = match editor {
                Editor::Owner => owner(),
                Editor::Collaborator(who) => people()[who].clone(),
            };
            world.list_indexers_as(&repo, &world.state.indexers.clone(), &listed_by, &[]);
            let manifest = world.open_manifest(&repo, name, Visibility::Private);
            enable_chain(&world, &repo);
            (repo, manifest)
        })
        .unzip();
    let mut model = Model {
        now: world.state.now().get(),
        editors,
        collaborators: std::array::from_fn(|_| BTreeSet::from([0, 1])),
        banned: BTreeSet::new(),
        public: [false; REPOS],
        gone: [false; REPOS],
        leases: BTreeMap::new(),
        swept: BTreeMap::new(),
    };
    let mut memory = SweepMemory::default();
    for (step, op) in ops.into_iter().enumerate() {
        let settled_before = world.state.notify.settled();
        let mut expected = Told::new();
        match op {
            Op::Refresh(repo, index) => {
                let pair = (repo, index);
                let (answered, answer) = refresh(&world, &repos[repo], &indexer(index)).await;
                let wanted = if model.gone[repo] {
                    http::StatusCode::NOT_FOUND
                } else if model.public[repo] || !model.listed(pair) {
                    http::StatusCode::BAD_REQUEST
                } else {
                    http::StatusCode::OK
                };
                assert_eq!(answered, wanted, "step {step}: {op:?} {answer}");
                if wanted == http::StatusCode::OK {
                    assert_eq!(
                        answer["leases"][0]["indexer"],
                        indexer(index).as_str(),
                        "step {step}: an allowed refresh hands back its lease: {answer}"
                    );
                }
                // a fresh grant is told here and marked swept, and the next sweep skips it
                let granted =
                    wanted == http::StatusCode::OK && !model.covered().contains_key(&pair);
                model.refresh(pair);
                if granted {
                    expect(&mut expected, GRANTED, pair, &repos);
                    IMMEDIATE_GRANTS.fetch_add(1, Ordering::SeqCst);
                    model.swept.insert(pair, model.leases[&pair].0);
                }
            }
            Op::Add(repo, who) => {
                if model.gone[repo] || model.banned.contains(&who) {
                    continue;
                }
                world.add_collaborator(&repos[repo], &people()[who], &owner(), world.state.now());
                model.collaborators[repo].insert(who);
            }
            Op::Remove(repo, who) => {
                if model.gone[repo] || !model.collaborators[repo].contains(&who) {
                    continue;
                }
                world.remove_collaborator(&repos[repo], &people()[who], world.state.now());
                model.collaborators[repo].remove(&who);
            }
            Op::Ban(who) => {
                world.ban(&people()[who], world.state.now());
                model.banned.insert(who);
                for (repo, roster) in model.collaborators.iter_mut().enumerate() {
                    if !model.gone[repo] {
                        roster.remove(&who);
                    }
                }
            }
            Op::Publish(repo) => {
                if model.gone[repo] || model.public[repo] {
                    continue;
                }
                let (status, answer) =
                    publish(&world, &repos[repo], NAMES[repo], &manifests[repo]).await;
                assert_eq!(status, http::StatusCode::OK, "step {step}: {op:?} {answer}");
                model.public[repo] = true;
                model.leases.retain(|(of, _), _| *of != repo);
            }
            Op::Delete(repo) | Op::Deregister(repo) => {
                if model.gone[repo] {
                    continue;
                }
                if matches!(op, Op::Delete(_)) {
                    for pair in model.covered().into_keys().filter(|(of, _)| *of == repo) {
                        expect(&mut expected, DELETED, pair, &repos);
                        DELETES.fetch_add(1, Ordering::SeqCst);
                    }
                    delete(&world, &repos[repo]).await;
                } else {
                    deregister(&world, &repos[repo], NAMES[repo]);
                }
                model.gone[repo] = true;
            }
            Op::Advance(which) => {
                world.advance(Duration::from_secs(STEPS[which]));
                model.now += STEPS[which] as i64;
            }
            Op::Restart => {
                world = world.restarted().await;
                memory = SweepMemory::default();
                let stored = stored_lease_repos(&world);
                for repo in (0..REPOS).filter(|repo| model.public[*repo]) {
                    assert!(
                        !stored.contains(repos[repo].as_str()),
                        "step {step}: a published repo's leases were kept"
                    );
                }
            }
            Op::Sweep => {
                knot_xrpc::notify::sweep(&world.state, &mut memory).await;
                let covered = model.covered();
                for pair in covered
                    .keys()
                    .filter(|pair| !model.swept.contains_key(*pair))
                {
                    expect(&mut expected, GRANTED, *pair, &repos);
                    GRANTS.fetch_add(1, Ordering::SeqCst);
                }
                for (pair, expiry) in &model.swept {
                    if *expiry <= model.now || covered.contains_key(pair) {
                        continue;
                    }
                    let (repo, _) = *pair;
                    if model.gone[repo] {
                        expect(&mut expected, DELETED, *pair, &repos);
                        SWEPT_DELETES.fetch_add(1, Ordering::SeqCst);
                    } else if !model.public[repo] {
                        expect(&mut expected, LAPSED, *pair, &repos);
                        LAPSES.fetch_add(1, Ordering::SeqCst);
                    }
                }
                model.swept = covered;
            }
        }
        let count = expected.values().map(BTreeSet::len).sum::<usize>();
        // sweep waits on its own deliveries. nothing left to wait for
        let waiting = if matches!(op, Op::Sweep) { 0 } else { count };
        let heard = match waiting {
            0 => world.sent(),
            _ => heard_after(&world, settled_before, waiting).await,
        };
        assert_eq!(told(&heard), expected, "step {step}: {op:?}");
    }
}

fn editors() -> impl Strategy<Value = [Editor; REPOS]> {
    (editor(), editor()).prop_map(|(first, second)| [first, second])
}

#[test]
fn every_indexer_hears_exactly_what_the_rosters_visibility_and_deletes_imply() {
    let cases = std::env::var("KNOT_LEASE_CAUSES_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(48);
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases,
        ..ProptestConfig::default()
    });
    let named = [
        (
            [Editor::Collaborator(0), Editor::Collaborator(1)],
            vec![
                Op::Refresh(0, 0),
                Op::Refresh(1, 1),
                Op::Sweep,
                Op::Remove(0, 0),
                Op::Ban(1),
                Op::Sweep,
            ],
        ),
        // a delete tells its lease holders at once, a deregister only hears from the
        // sweeper, and a publish tells nobody
        (
            [Editor::Owner, Editor::Owner],
            vec![
                Op::Refresh(0, 0),
                Op::Refresh(1, 1),
                Op::Sweep,
                Op::Delete(0),
                Op::Deregister(1),
                Op::Restart,
                Op::Sweep,
            ],
        ),
        (
            [Editor::Owner, Editor::Owner],
            vec![
                Op::Refresh(0, 0),
                Op::Sweep,
                Op::Publish(0),
                Op::Sweep,
                Op::Restart,
            ],
        ),
        (
            [Editor::Collaborator(0), Editor::Owner],
            vec![
                Op::Refresh(0, 0),
                Op::Sweep,
                Op::Remove(0, 0),
                Op::Sweep,
                Op::Add(0, 0),
                Op::Sweep,
            ],
        ),
    ];
    for (editors, ops) in named {
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(drive(editors, ops));
    }
    runner
        .run(
            &(editors(), prop::collection::vec(op(), 1..40)),
            |(editors, ops)| {
                tokio::runtime::Runtime::new()
                    .unwrap()
                    .block_on(drive(editors, ops));
                Ok(())
            },
        )
        .unwrap();
    for (name, count) in [
        ("lapse", &LAPSES),
        ("grant", &GRANTS),
        ("immediate grant", &IMMEDIATE_GRANTS),
        ("immediate delete", &DELETES),
        ("swept delete", &SWEPT_DELETES),
    ] {
        assert!(
            count.load(Ordering::SeqCst) > 0,
            "no {name} was ever expected"
        );
    }
}
