mod common;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::{Body, Bytes};
use http::{HeaderMap, StatusCode};
use knot_types::{
    AccountDid, Did, Indexers, RefName, RepoDid, ServiceDid, UnixSeconds, Visibility,
};
use proptest::prelude::*;
use serde_json::{Value, json};
use tower::ServiceExt;

use common::{
    Answer, World, answer_from, bearer_headers_at, commit_file, committed_repo, declared, ghost,
    git_router, kelp, knot_service_did, nsid, owner, post_raw, service_jwt, sh_git, squid,
    stranger,
};

const OPS: &str = "org.tangled.space.listRepoOps";
const REFRESH: &str = "org.tangled.space.refreshLease";
const GET_REPO: &str = "com.atproto.sync.getRepo";
const CREATE_RECORD: &str = "com.atproto.repo.createRecord";
const DELETE_RECORD: &str = "com.atproto.repo.deleteRecord";
const PUT_RECORD: &str = "com.atproto.repo.putRecord";
const COLLABORATOR: &str = "org.tangled.graph.collaborator";
const BLOCKS: &str = "org.tangled.space.indexer.blocks";
const HOSTS: [&str; 2] = ["bobbin.example", "deliberi.example"];
// zero objects, every commit it names is already in the repo
const EMPTY_PACK: &str = "5041434b0000000200000000029d08823bd8a8eab510ad6ac75c823cfd3ed31e";
const ANSWER_WITHIN: Duration = Duration::from_secs(30);

static SERVED_IN_RACE: AtomicUsize = AtomicUsize::new(0);
static HIDDEN_IN_RACE: AtomicUsize = AtomicUsize::new(0);
static EITHER_WAY: AtomicUsize = AtomicUsize::new(0);
static OPS_SERVED: AtomicUsize = AtomicUsize::new(0);
static PUSHED: AtomicUsize = AtomicUsize::new(0);

fn person(index: usize) -> AccountDid {
    [owner(), squid(), kelp(), stranger()][index].clone()
}

fn indexer(index: usize) -> ServiceDid {
    ServiceDid::new(format!("did:web:{}", HOSTS[index])).unwrap()
}

#[derive(Debug, Clone, Copy)]
enum Ask {
    Clone(usize),
    Push(usize, usize),
    Ops(usize),
    Refresh(usize, usize),
}

#[derive(Debug, Clone, Copy)]
enum Write {
    Grant(usize),
    Revoke(usize),
    Block(usize, bool),
}

#[derive(Debug, Clone)]
enum Step {
    Together {
        asks: Vec<Ask>,
        write: Option<Write>,
        refreshing: bool,
    },
    Restart,
}

fn ask() -> impl Strategy<Value = Ask> {
    prop_oneof![
        2 => (0usize..4).prop_map(Ask::Clone),
        1 => (0usize..4, 0usize..2).prop_map(|(who, to)| Ask::Push(who, to)),
        2 => (0usize..2).prop_map(Ask::Ops),
        2 => (0usize..4, 0usize..2).prop_map(|(who, index)| Ask::Refresh(who, index)),
    ]
}

fn write() -> impl Strategy<Value = Write> {
    prop_oneof![
        (1usize..3).prop_map(Write::Grant),
        (1usize..3).prop_map(Write::Revoke),
        (0usize..2, any::<bool>()).prop_map(|(index, on)| Write::Block(index, on)),
    ]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        12 => (
            prop::collection::vec(ask(), 0..4),
            prop::option::weighted(0.7, write()),
            prop::bool::weighted(0.3),
        )
            .prop_map(|(asks, write, refreshing)| Step::Together { asks, write, refreshing }),
        1 => Just(Step::Restart),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Truth {
    collaborators: BTreeSet<usize>,
    blocked: [bool; 2],
    leased: [bool; 2],
    branch: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expect {
    Served,
    Refused,
    Missing,
}

impl Truth {
    fn reads(&self, who: usize) -> bool {
        who == 0 || self.collaborators.contains(&who)
    }

    fn expect(&self, ask: Ask) -> Expect {
        match ask {
            Ask::Clone(who) | Ask::Push(who, _) if self.reads(who) => Expect::Served,
            Ask::Ops(index) if !self.blocked[index] && self.leased[index] => Expect::Served,
            Ask::Refresh(who, _) if !self.reads(who) => Expect::Missing,
            Ask::Refresh(_, index) if self.blocked[index] => Expect::Refused,
            Ask::Refresh(..) => Expect::Served,
            Ask::Clone(_) | Ask::Push(..) | Ask::Ops(_) => Expect::Missing,
        }
    }

    // a refresh in the batch may land before a racing listRepoOps, so count it
    fn leased_by(&self, asks: &[Ask]) -> Self {
        let mut leased = self.clone();
        for ask in asks {
            if let Ask::Refresh(who, index) = *ask
                && self.reads(who)
                && !self.blocked[index]
            {
                leased.leased[index] = true;
            }
        }
        leased
    }

    fn after(&self, write: Option<Write>) -> Self {
        let mut after = self.clone();
        match write {
            Some(Write::Grant(who)) => {
                after.collaborators.insert(who);
            }
            Some(Write::Revoke(who)) => {
                after.collaborators.remove(&who);
            }
            Some(Write::Block(index, on)) => {
                if on && !after.blocked[index] {
                    after.leased[index] = false;
                }
                after.blocked[index] = on;
            }
            None => {}
        }
        after
    }
}

struct Knot {
    world: World,
    git: axum::Router,
    repo: RepoDid,
    commits: [String; 2],
    blocks: String,
}

impl Knot {
    fn headers(&self, method: &str, who: &AccountDid, audience: &ServiceDid) -> HeaderMap {
        bearer_headers_at(&nsid(method), who, audience, self.world.state.now())
    }

    async fn get(&self, method: &str, who: &AccountDid, query: String, repo: &RepoDid) -> Answer {
        let mut request = http::Request::builder()
            .method("GET")
            .uri(format!("/xrpc/{method}?{query}"))
            .body(Body::empty())
            .unwrap();
        let headers = self.headers(method, who, &knot_service_did());
        request.headers_mut().extend(headers);
        answer_from(
            &self.world.router,
            request,
            &[(repo.as_str(), "<repo>")],
            common::NO_DATE_OR_LENGTH,
        )
        .await
    }

    async fn post(&self, method: &str, who: &AccountDid, repo: &RepoDid, body: Value) -> Answer {
        let audience = ServiceDid::new(repo.as_str()).unwrap();
        let headers = self.headers(method, who, &audience);
        let (status, body) = post_raw(&self.world, &format!("/xrpc/{method}"), headers, body).await;
        let body = String::from_utf8_lossy(&body).replace(repo.as_str(), "<repo>");
        (status, Vec::new(), body)
    }

    async fn push(&self, who: usize, to: usize, repo: &RepoDid, old: usize) -> Answer {
        let body = command(&self.commits[old], &self.commits[to]);
        let token = service_jwt(&nsid("org.tangled.git.receivePack"), &person(who));
        use base64::Engine;
        let basic =
            base64::engine::general_purpose::STANDARD.encode(format!("x-tangled-token:{token}"));
        let request = http::Request::builder()
            .method("POST")
            .uri(format!("/{repo}/git-receive-pack"))
            .header(http::header::AUTHORIZATION, format!("Basic {basic}"))
            .header(
                http::header::CONTENT_TYPE,
                "application/x-git-receive-pack-request",
            )
            .body(Body::from(body))
            .unwrap();
        let response = self.git.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body: Bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = String::from_utf8_lossy(&body).replace(repo.as_str(), "<repo>");
        (status, Vec::new(), body)
    }

    async fn ask(&self, ask: Ask, repo: &RepoDid, branch: usize) -> Answer {
        match ask {
            Ask::Clone(who) => {
                self.get(GET_REPO, &person(who), format!("did={repo}"), repo)
                    .await
            }
            Ask::Push(who, to) => self.push(who, to, repo, branch).await,
            Ask::Ops(index) => {
                let who = AccountDid::from(indexer(index));
                self.get(OPS, &who, format!("space={repo}"), repo).await
            }
            Ask::Refresh(who, index) => {
                let body = json!({ "repo": repo, "indexer": indexer(index) });
                self.post(REFRESH, &person(who), repo, body).await
            }
        }
    }

    async fn write(&self, write: Write, blocked: [bool; 2]) -> Answer {
        let repo = &self.repo;
        match write {
            Write::Grant(who) => {
                let body = json!({
                    "repo": repo,
                    "collection": COLLABORATOR,
                    "rkey": person(who),
                    "record": { "$type": COLLABORATOR, "createdAt": "2026-09-11T00:00:00Z" },
                });
                self.post(CREATE_RECORD, &owner(), repo, body).await
            }
            Write::Revoke(who) => {
                let body = json!({ "repo": repo, "collection": COLLABORATOR, "rkey": person(who) });
                self.post(DELETE_RECORD, &owner(), repo, body).await
            }
            Write::Block(..) => {
                let indexers: Vec<ServiceDid> = (0..HOSTS.len())
                    .filter(|index| blocked[*index])
                    .map(indexer)
                    .collect();
                let body = json!({
                    "repo": repo,
                    "collection": BLOCKS,
                    "rkey": "self",
                    "swapRecord": self.blocks,
                    "record": {
                        "$type": BLOCKS,
                        "indexers": indexers,
                        "createdAt": "2026-10-01T00:00:00Z",
                    },
                });
                self.post(PUT_RECORD, &owner(), repo, body).await
            }
        }
    }

    fn branch(&self) -> usize {
        let git = self.world.layout.open(&self.repo).unwrap();
        let name = RefName::new("refs/heads/b0").unwrap();
        let oid = git.find_ref(&name).unwrap().unwrap().to_string();
        self.commits
            .iter()
            .position(|commit| *commit == oid)
            .expect("a known commit")
    }
}

fn command(old: &str, new: &str) -> Vec<u8> {
    let line = format!("{old} {new} refs/heads/b0\0report-status delete-refs\n");
    let pack = (0..EMPTY_PACK.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&EMPTY_PACK[at..at + 2], 16).unwrap());
    [
        format!("{:04x}{line}", line.len() + 4).into_bytes(),
        b"0000".to_vec(),
    ]
    .concat()
    .into_iter()
    .chain(pack)
    .collect()
}

async fn boot() -> Knot {
    let declared = (0..HOSTS.len())
        .map(|index| declared(indexer(index).as_str(), &[OPS]))
        .collect();
    let world = World::declaring_unmetered(Indexers::new(declared).unwrap());
    world.add_member(&owner(), &owner(), world.state.now());
    for host in HOSTS {
        let did = Did::new_owned(format!("did:web:{host}")).unwrap();
        world.publish_service(&did, "#tangled_indexer", &format!("https://{host}"));
        world.register_notify(&did, host).await;
    }
    let (repo, work, first) = committed_repo(&world, "reef", Visibility::Private);
    commit_file(
        work.path(),
        "more.md",
        b"more\n",
        "second",
        "2026-06-01T12:31:00+02:00",
    );
    let bare = world.layout.repo_path(&repo).unwrap();
    sh_git(work.path(), &["push", "-q", bare.to_str().unwrap(), "main"]);
    let second = sh_git(work.path(), &["rev-parse", "HEAD"])
        .trim()
        .to_string();
    sh_git(&bare, &["update-ref", "refs/heads/b0", &first]);
    world.add_collaborator(&repo, &squid(), &owner(), world.state.now());
    world.list_indexers_as(&repo, &world.state.indexers.clone(), &owner(), &[]);
    common::enable_chain(&world, &repo);
    let git = git_router(&world);
    let mut knot = Knot {
        world,
        git,
        repo,
        commits: [first, second],
        blocks: String::new(),
    };
    // must match the empty record list_indexers_as wrote, or the swap cid is wrong
    let blocks =
        knot_record::indexers::BlocksRecord::new(Vec::new(), UnixSeconds::new(1_000), owner())
            .unwrap()
            .body()
            .unwrap();
    knot.blocks = blocks.cid().to_string();
    knot
}

async fn within<T>(step: usize, what: impl Future<Output = T>) -> T {
    tokio::time::timeout(ANSWER_WITHIN, what)
        .await
        .unwrap_or_else(|_| panic!("step {step}: a request never answered"))
}

async fn missing(knot: &Knot, ask: Ask) -> Answer {
    let ghost = ghost();
    let answer = match ask {
        Ask::Push(who, to) => knot.push(who, to, &ghost, 1 - to).await,
        _ => knot.ask(ask, &ghost, 0).await,
    };
    let ghost = ghost.as_str().to_owned();
    (answer.0, answer.1, answer.2.replace(&ghost, "<repo>"))
}

async fn judge(knot: &Knot, step: usize, ask: Ask, answer: &Answer, allowed: &[Expect]) -> Expect {
    let context = format!("step {step}: {ask:?} answered {answer:?}, allowed {allowed:?}");
    let missing = missing(knot, ask).await;
    let got = if answer.0 == StatusCode::OK {
        Expect::Served
    } else if *answer == missing {
        Expect::Missing
    } else {
        Expect::Refused
    };
    if matches!(ask, Ask::Refresh(..)) && got == Expect::Refused {
        assert_eq!(answer.0, StatusCode::BAD_REQUEST, "{context}");
    }
    assert!(
        allowed.contains(&got),
        "{context}, a missing repo gets {missing:?}"
    );
    got
}

async fn drive(steps: Vec<Step>) {
    let mut knot = boot().await;
    let mut truth = Truth {
        collaborators: BTreeSet::from([1]),
        blocked: [false, false],
        leased: [false, false],
        branch: 0,
    };
    for (at, step) in steps.into_iter().enumerate() {
        match step {
            Step::Restart => {
                knot.world = knot.world.restarted().await;
                knot.git = git_router(&knot.world);
            }
            Step::Together {
                asks,
                write,
                refreshing,
            } => {
                let write = write.filter(|write| truth.after(Some(*write)) != truth);
                let after = truth.after(write);
                let pushes = asks
                    .iter()
                    .filter(|ask| matches!(ask, Ask::Push(..)))
                    .count();
                let asks: Vec<Ask> = asks
                    .into_iter()
                    .filter(|ask| match ask {
                        Ask::Push(_, to) => pushes == 1 && *to != truth.branch,
                        _ => true,
                    })
                    .collect();
                let repo = knot.repo.clone();
                let branch = truth.branch;
                let index = std::sync::Arc::clone(&knot.world.state.index);
                let background = refreshing.then(|| {
                    let repo = repo.clone();
                    tokio::task::spawn_blocking(move || {
                        let _ = index.refresh_collaborators(&repo);
                    })
                });
                let blocked = after.blocked;
                let answered = {
                    let knot = &knot;
                    let racing = futures::future::join_all(
                        asks.iter().map(|ask| knot.ask(*ask, &repo, branch)),
                    );
                    let writing = async {
                        match write {
                            Some(write) => Some(knot.write(write, blocked).await),
                            None => None,
                        }
                    };
                    within(at, futures::future::join(racing, writing)).await
                };
                let (answers, wrote) = answered;
                if let Some(background) = background {
                    within(at, background).await.unwrap();
                }
                if let Some(wrote) = &wrote {
                    assert_eq!(wrote.0, StatusCode::OK, "step {at}: {write:?} {wrote:?}");
                    if matches!(write, Some(Write::Block(..))) {
                        let written: Value = serde_json::from_str(&wrote.2).unwrap();
                        knot.blocks = written["cid"].as_str().unwrap().to_owned();
                    }
                }
                let mut next = after;
                for (ask, answer) in asks.iter().zip(&answers) {
                    let states = [
                        &truth,
                        &next,
                        &truth.leased_by(&asks),
                        &next.leased_by(&asks),
                    ];
                    let allowed: Vec<Expect> =
                        states.iter().map(|state| state.expect(*ask)).collect();
                    let got = judge(&knot, at, *ask, answer, &allowed).await;
                    if allowed.iter().any(|expect| *expect != allowed[0]) {
                        EITHER_WAY.fetch_add(1, Ordering::SeqCst);
                        match got {
                            Expect::Served => SERVED_IN_RACE.fetch_add(1, Ordering::SeqCst),
                            _ => HIDDEN_IN_RACE.fetch_add(1, Ordering::SeqCst),
                        };
                    }
                    match (*ask, got) {
                        (Ask::Refresh(_, index), Expect::Served) => {
                            let blocked_here = matches!(write, Some(Write::Block(i, true)) if i == index)
                                && !truth.blocked[index];
                            next.leased[index] = !blocked_here;
                        }
                        (Ask::Push(_, to), Expect::Served) => {
                            next.branch = to;
                            PUSHED.fetch_add(1, Ordering::SeqCst);
                        }
                        (Ask::Ops(_), Expect::Served) => {
                            OPS_SERVED.fetch_add(1, Ordering::SeqCst);
                        }
                        _ => {}
                    }
                }
                truth = next;
            }
        }
        assert_eq!(
            knot.branch(),
            truth.branch,
            "step {at}: the branch moved only for landed pushes"
        );
        for ask in (0..4).map(Ask::Clone).chain((0..2).map(Ask::Ops)) {
            let answer = within(at, knot.ask(ask, &knot.repo.clone(), truth.branch)).await;
            judge(&knot, at, ask, &answer, &[truth.expect(ask)]).await;
        }
    }
}

fn run(steps: Vec<Step>) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap();
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runtime.block_on(drive(steps));
    }));
    // a plain drop waits forever on a request stuck on a lock
    runtime.shutdown_timeout(Duration::from_secs(1));
    if let Err(panic) = ran {
        std::panic::resume_unwind(panic);
    }
}

#[test]
fn racing_reads_answer_as_before_or_after_a_write_and_settle_once_it_lands() {
    let cases = std::env::var("KNOT_READ_RACES_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(24);
    let together = |asks: Vec<Ask>, write| Step::Together {
        asks,
        write,
        refreshing: false,
    };
    let named = [
        vec![
            together(
                vec![Ask::Refresh(1, 0), Ask::Clone(1), Ask::Push(1, 1)],
                Some(Write::Revoke(1)),
            ),
            together(vec![Ask::Ops(0), Ask::Clone(2)], Some(Write::Grant(2))),
        ],
        vec![
            together(vec![Ask::Refresh(0, 0)], None),
            together(
                vec![Ask::Ops(0), Ask::Refresh(0, 0)],
                Some(Write::Block(0, true)),
            ),
            together(vec![Ask::Ops(0)], Some(Write::Block(0, false))),
            Step::Restart,
            together(vec![Ask::Refresh(2, 1), Ask::Ops(1)], Some(Write::Grant(2))),
        ],
    ];
    for steps in named {
        run(steps);
    }
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases,
        ..ProptestConfig::default()
    });
    runner
        .run(&prop::collection::vec(step(), 1..20), |steps| {
            run(steps);
            Ok(())
        })
        .unwrap();
    for (name, count) in [
        ("ask that could go either way", &EITHER_WAY),
        ("racing ask served", &SERVED_IN_RACE),
        ("racing ask hidden", &HIDDEN_IN_RACE),
        ("listRepoOps served", &OPS_SERVED),
        ("push landed", &PUSHED),
    ] {
        assert!(count.load(Ordering::SeqCst) > 0, "no {name} ever happened");
    }
}
