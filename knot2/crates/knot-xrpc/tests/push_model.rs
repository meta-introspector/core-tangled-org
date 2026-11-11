mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::{Body, Bytes};
use http::StatusCode;
use knot_types::{AccountDid, RefName, RepoDid, UnixSeconds, Visibility};
use proptest::prelude::*;
use tower::ServiceExt;

use common::{
    World, bearer_headers_at, commit_file, committed_repo, ghost, git_router, kelp,
    knot_service_did, nsid, owner, post_raw, service_jwt, sh_git, squid, stranger,
};

const ZERO_OID: &str = "0000000000000000000000000000000000000000";
// an empty pack, since every commit this sends is already in the repo
const EMPTY_PACK: &str = "5041434b0000000200000000029d08823bd8a8eab510ad6ac75c823cfd3ed31e";
const BRANCHES: usize = 2;

static LANDED: AtomicUsize = AtomicUsize::new(0);
static REFUSED_MISSING: AtomicUsize = AtomicUsize::new(0);
static REFUSED_DENIED: AtomicUsize = AtomicUsize::new(0);
static HELD_REVOKED: AtomicUsize = AtomicUsize::new(0);
static LANDED_TOGETHER: AtomicUsize = AtomicUsize::new(0);
static LANDED_IN_FAULT: AtomicUsize = AtomicUsize::new(0);
static RETRY: AtomicUsize = AtomicUsize::new(0);

// a lock or slot that never gets released shows up as a timeout here, not a hang
const ANSWER_WITHIN: std::time::Duration = std::time::Duration::from_secs(30);

// 0 is the owner, 1 and 2 may be collaborators, 3 is always a stranger
fn who(index: usize) -> AccountDid {
    [owner(), squid(), kelp(), stranger()][index].clone()
}

#[derive(Debug, Clone, Copy)]
enum Change {
    Add(usize),
    Remove(usize),
    Ban(usize),
    Publish,
    Delete,
}

#[derive(Debug, Clone, Copy)]
enum Op {
    Push {
        who: usize,
        branch: usize,
        to: Option<usize>,
        held: Option<Change>,
    },
    Together {
        who: [usize; BRANCHES],
        to: [Option<usize>; BRANCHES],
        held: Option<Change>,
    },
    Change(Change),
    // a second collaborator list breaks the roster until it's removed, and a restart unloads it
    Fault(bool),
}

fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        3 => (1usize..3).prop_map(Change::Add),
        3 => (1usize..3).prop_map(Change::Remove),
        1 => (1usize..4).prop_map(Change::Ban),
        1 => Just(Change::Publish),
        1 => Just(Change::Delete),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let to = || prop::option::of(0usize..2);
    let held = || prop::option::weighted(0.3, change());
    prop_oneof![
        6 => (0usize..4, 0..BRANCHES, to(), held())
            .prop_map(|(who, branch, to, held)| Op::Push { who, branch, to, held }),
        2 => (0usize..4, 0usize..4, to(), to(), held())
            .prop_map(|(first, second, one, other, held)| Op::Together {
                who: [first, second],
                to: [one, other],
                held,
            }),
        2 => change().prop_map(Op::Change),
        1 => any::<bool>().prop_map(Op::Fault),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Lands,
    Denied,
    Missing,
    // the knot couldn't check and the client should try again
    Retry,
}

struct Model {
    collaborators: BTreeSet<usize>,
    banned: BTreeSet<usize>,
    public: bool,
    gone: bool,
    faulted: bool,
    refs: BTreeMap<usize, usize>,
}

impl Model {
    fn reads(&self, who: usize) -> bool {
        !self.gone && (self.public || who == 0 || self.collaborators.contains(&who))
    }

    fn pushes(&self, who: usize) -> bool {
        !self.gone && !self.banned.contains(&who) && (who == 0 || self.collaborators.contains(&who))
    }

    // owners never need the roster. everyone else gets a fault answer while it's unreadable
    fn answer(&self, who: usize) -> Answer {
        match (self.gone, self.faulted && who != 0) {
            (true, _) => Answer::Missing,
            (false, true) if self.public => Answer::Retry,
            (false, true) => Answer::Missing,
            (false, false) if self.pushes(who) => Answer::Lands,
            (false, false) if self.reads(who) => Answer::Denied,
            (false, false) => Answer::Missing,
        }
    }

    // adding, removing or banning can't land during a fault, only publish and delete can
    fn applies(&self, change: Change) -> bool {
        !self.faulted || matches!(change, Change::Publish | Change::Delete)
    }

    fn apply(&mut self, change: Change) {
        if !self.applies(change) {
            return;
        }
        match change {
            Change::Add(who) if !self.gone && !self.banned.contains(&who) => {
                self.collaborators.insert(who);
            }
            Change::Remove(who) => {
                self.collaborators.remove(&who);
            }
            Change::Ban(who) => {
                self.banned.insert(who);
                self.collaborators.remove(&who);
            }
            Change::Publish => self.public = true,
            Change::Delete => self.gone = true,
            Change::Add(_) => {}
        }
    }
}

async fn apply(world: &World, repo: &RepoDid, model: &Model, change: Change) {
    let now = world.state.now();
    if !model.applies(change) {
        return;
    }
    match change {
        Change::Add(who) if !model.gone && !model.banned.contains(&who) => {
            world.add_collaborator(repo, &self::who(who), &owner(), now)
        }
        Change::Remove(who) if !model.gone && model.collaborators.contains(&who) => {
            world.remove_collaborator(repo, &self::who(who), now)
        }
        Change::Ban(who) => world.ban(&self::who(who), now),
        Change::Publish if !model.gone && !model.public => world.make_public(repo),
        Change::Delete if !model.gone => {
            const DELETE: &str = "org.tangled.repo.deleteRepo";
            let headers = bearer_headers_at(&nsid(DELETE), &owner(), &knot_service_did(), now);
            let body = serde_json::json!({ "repo": repo });
            let (status, answer) = post_raw(world, &format!("/xrpc/{DELETE}"), headers, body).await;
            assert_eq!(status, StatusCode::OK, "delete: {answer:?}");
        }
        _ => {}
    }
}

fn command(old: Option<&str>, new: Option<&str>, branch: usize) -> Vec<u8> {
    let line = format!(
        "{} {} refs/heads/b{branch}\0report-status delete-refs\n",
        old.unwrap_or(ZERO_OID),
        new.unwrap_or(ZERO_OID)
    );
    let pack = match new {
        Some(_) => (0..EMPTY_PACK.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&EMPTY_PACK[at..at + 2], 16).unwrap())
            .collect(),
        None => Vec::new(),
    };
    [
        format!("{:04x}{line}", line.len() + 4).into_bytes(),
        b"0000".to_vec(),
        pack,
    ]
    .concat()
}

fn receive(repo: &RepoDid, pusher: &AccountDid, body: Body) -> http::Request<Body> {
    use base64::Engine;
    let token = service_jwt(&nsid("org.tangled.git.receivePack"), pusher);
    let basic =
        base64::engine::general_purpose::STANDARD.encode(format!("x-tangled-token:{token}"));
    http::Request::builder()
        .method("POST")
        .uri(format!("/{repo}/git-receive-pack"))
        .header(http::header::AUTHORIZATION, format!("Basic {basic}"))
        .header(
            http::header::CONTENT_TYPE,
            "application/x-git-receive-pack-request",
        )
        .body(body)
        .unwrap()
}

async fn answer(response: axum::response::Response) -> (StatusCode, Bytes) {
    let status = response.status();
    (
        status,
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
}

fn refs_of(world: &World, repo: &RepoDid, commits: &[String; 2]) -> BTreeMap<usize, usize> {
    let git = world.layout.open(repo).unwrap();
    (0..BRANCHES)
        .filter_map(|branch| {
            let name = RefName::new(format!("refs/heads/b{branch}")).unwrap();
            let oid = git.find_ref(&name).unwrap()?.to_string();
            let at = commits
                .iter()
                .position(|commit| *commit == oid)
                .expect("a known commit");
            Some((branch, at))
        })
        .collect()
}

struct Held {
    asked: tokio::sync::oneshot::Receiver<()>,
    release: tokio::sync::oneshot::Sender<()>,
    pushing: tokio::task::JoinHandle<axum::response::Response>,
}

// the body only goes out once released, like a client sitting on its push
fn hold(router: &axum::Router, repo: &RepoDid, who: usize, body: Vec<u8>) -> Held {
    let (asked, asking) = tokio::sync::oneshot::channel();
    let (release, released) = tokio::sync::oneshot::channel::<()>();
    let stream = futures::stream::once(async move {
        let _ = asked.send(());
        let _ = released.await;
        Ok::<_, std::io::Error>(Bytes::from(body))
    });
    let request = receive(repo, &self::who(who), Body::from_stream(stream));
    let router = router.clone();
    let pushing = tokio::spawn(async move { router.oneshot(request).await.unwrap() });
    Held {
        asked: asking,
        release,
        pushing,
    }
}

async fn within<T>(step: usize, what: impl Future<Output = T>) -> T {
    tokio::time::timeout(ANSWER_WITHIN, what)
        .await
        .unwrap_or_else(|_| panic!("step {step}: a push never answered"))
}

struct Pushing {
    who: usize,
    branch: usize,
    to: Option<usize>,
    body: Vec<u8>,
}

async fn judge(
    router: &axum::Router,
    model: &mut Model,
    step: usize,
    push: &Pushing,
    pushed: (StatusCode, Bytes),
    expected: Answer,
) {
    let context = format!(
        "step {step}: {} on b{} to {:?}",
        push.who, push.branch, push.to
    );
    match expected {
        Answer::Lands => {
            assert_eq!(pushed.0, StatusCode::OK, "{context} lands: {pushed:?}");
            match push.to {
                Some(at) => model.refs.insert(push.branch, at),
                None => model.refs.remove(&push.branch),
            };
            LANDED.fetch_add(1, Ordering::SeqCst);
            if model.faulted {
                LANDED_IN_FAULT.fetch_add(1, Ordering::SeqCst);
            }
        }
        Answer::Denied => {
            assert_eq!(pushed.0, StatusCode::FORBIDDEN, "{context} is denied");
            REFUSED_DENIED.fetch_add(1, Ordering::SeqCst);
        }
        Answer::Retry => {
            assert!(
                pushed.0.is_server_error(),
                "{context} is retried: {pushed:?}"
            );
            RETRY.fetch_add(1, Ordering::SeqCst);
        }
        Answer::Missing => {
            let ghost_push = receive(
                &ghost(),
                &self::who(push.who),
                Body::from(push.body.clone()),
            );
            let missing = answer(
                within(step, router.clone().oneshot(ghost_push))
                    .await
                    .unwrap(),
            )
            .await;
            assert_eq!(pushed, missing, "{context} answers like a missing repo");
            REFUSED_MISSING.fetch_add(1, Ordering::SeqCst);
        }
    }
}

async fn drive(ops: Vec<Op>) {
    let mut world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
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
    let commits = [first, second];
    for branch in 0..BRANCHES {
        sh_git(
            &bare,
            &["update-ref", &format!("refs/heads/b{branch}"), &commits[0]],
        );
    }
    world.add_collaborator(&repo, &squid(), &owner(), UnixSeconds::new(1_000));
    let mut model = Model {
        collaborators: BTreeSet::from([1]),
        banned: BTreeSet::new(),
        public: false,
        gone: false,
        faulted: false,
        refs: (0..BRANCHES).map(|branch| (branch, 0)).collect(),
    };
    let mut router = git_router(&world);
    let mut fault = None;
    for (step, op) in ops.into_iter().enumerate() {
        match op {
            Op::Change(change) => {
                apply(&world, &repo, &model, change).await;
                model.apply(change);
            }
            Op::Fault(true) if !model.faulted && !model.gone => {
                fault = Some(break_roster(&world, &repo));
                world = world.restarted().await;
                router = git_router(&world);
                model.faulted = true;
            }
            Op::Fault(false) if model.faulted => {
                let (path, bytes) = fault.take().unwrap();
                if !model.gone {
                    std::fs::write(&path, bytes).unwrap();
                    world.state.repo_indexes.forget(&repo);
                    world.state.index.refresh_collaborators(&repo).unwrap();
                }
                model.faulted = false;
            }
            Op::Fault(_) => continue,
            Op::Push {
                who,
                branch,
                to,
                held,
            } => {
                let old = model.refs.get(&branch).map(|at| commits[*at].as_str());
                let new = to.map(|at| commits[at].as_str());
                if old == new {
                    continue;
                }
                let push = Pushing {
                    who,
                    branch,
                    to,
                    body: command(old, new, branch),
                };
                let (pushed, expected) = match held {
                    None => {
                        let request =
                            receive(&repo, &self::who(who), Body::from(push.body.clone()));
                        let response = within(step, router.clone().oneshot(request)).await.unwrap();
                        (answer(response).await, model.answer(who))
                    }
                    Some(change) => {
                        let before = model.answer(who);
                        let held = hold(&router, &repo, who, push.body.clone());
                        let authorized = within(step, held.asked).await.is_ok();
                        assert_eq!(
                            authorized,
                            before == Answer::Lands,
                            "step {step}: {op:?} is authorized up front"
                        );
                        apply(&world, &repo, &model, change).await;
                        model.apply(change);
                        let _ = held.release.send(());
                        let response = within(step, held.pushing).await.unwrap();
                        let after = model.answer(who);
                        if authorized && after != Answer::Lands {
                            HELD_REVOKED.fetch_add(1, Ordering::SeqCst);
                        }
                        (
                            answer(response).await,
                            if authorized { after } else { before },
                        )
                    }
                };
                judge(&router, &mut model, step, &push, pushed, expected).await;
            }
            Op::Together { who, to, held } => {
                let pushes: Vec<Pushing> = (0..BRANCHES)
                    .filter_map(|branch| {
                        let old = model.refs.get(&branch).map(|at| commits[*at].as_str());
                        let new = to[branch].map(|at| commits[at].as_str());
                        (old != new).then(|| Pushing {
                            who: who[branch],
                            branch,
                            to: to[branch],
                            body: command(old, new, branch),
                        })
                    })
                    .collect();
                let before: Vec<Answer> =
                    pushes.iter().map(|push| model.answer(push.who)).collect();
                let mut holding = Vec::new();
                for push in &pushes {
                    holding.push(hold(&router, &repo, push.who, push.body.clone()));
                }
                let mut released = Vec::new();
                for (held, before) in holding.into_iter().zip(&before) {
                    let authorized = within(step, held.asked).await.is_ok();
                    assert_eq!(
                        authorized,
                        *before == Answer::Lands,
                        "step {step}: {op:?} is authorized up front"
                    );
                    released.push((authorized, held.release, held.pushing));
                }
                if let Some(change) = held {
                    apply(&world, &repo, &model, change).await;
                    model.apply(change);
                }
                let mut answered = Vec::new();
                for (authorized, release, pushing) in released {
                    let _ = release.send(());
                    answered.push((authorized, pushing));
                }
                let mut landed = 0;
                for ((push, before), (authorized, pushing)) in
                    pushes.iter().zip(before).zip(answered)
                {
                    let pushed = answer(within(step, pushing).await.unwrap()).await;
                    let expected = if authorized {
                        model.answer(push.who)
                    } else {
                        before
                    };
                    landed += usize::from(expected == Answer::Lands);
                    judge(&router, &mut model, step, push, pushed, expected).await;
                }
                if landed == BRANCHES {
                    LANDED_TOGETHER.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
        if !model.gone {
            assert_eq!(
                refs_of(&world, &repo, &commits),
                model.refs,
                "step {step}: {op:?}"
            );
        }
    }
}

fn roster_blob(world: &World, repo: &RepoDid) -> std::path::PathBuf {
    let key =
        knot_record::grant::record_key(&squid(), knot_record::grant::GrantCollection::Collaborator)
            .unwrap();
    let address = knot_types::RecordAddress::parse_path(key.as_str()).unwrap();
    let bytes = world
        .state
        .repo_indexes
        .of(&knot_acl::ReadGrant::internal(repo.clone()))
        .unwrap()
        .lock()
        .unwrap()
        .store
        .record_bytes_at_tip(&knot_index::chain_address(&address))
        .unwrap()
        .expect("squid's grant is on the roster");
    let git = world.layout.open(repo).unwrap();
    let blob = git
        .git()
        .write_blob(&bytes)
        .unwrap()
        .detach()
        .to_hex()
        .to_string();
    git.git()
        .common_dir()
        .join("objects")
        .join(&blob[..2])
        .join(&blob[2..])
}

fn break_roster(world: &World, repo: &RepoDid) -> (std::path::PathBuf, Vec<u8>) {
    let path = roster_blob(world, repo);
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    (path, bytes)
}

#[test]
fn refs_only_move_for_whoever_may_push_when_they_land() {
    let cases = std::env::var("KNOT_PUSH_MODEL_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(32);
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases,
        ..ProptestConfig::default()
    });
    let push = |branch, to| Op::Push {
        who: 0,
        branch,
        to: Some(to),
        held: None,
    };
    // the test world has 8 receive slots, and a slot that never came back stalls 12 pushes
    let flips = (0..12).map(|at| push(0, (at + 1) % 2)).collect();
    let fault = vec![
        Op::Fault(true),
        push(0, 1),
        Op::Together {
            who: [0, 1],
            to: [Some(0), Some(1)],
            held: None,
        },
        Op::Fault(false),
        Op::Push {
            who: 1,
            branch: 1,
            to: Some(1),
            held: None,
        },
    ];
    for ops in [flips, fault] {
        tokio::runtime::Runtime::new().unwrap().block_on(drive(ops));
    }
    runner
        .run(&prop::collection::vec(op(), 1..30), |ops| {
            tokio::runtime::Runtime::new().unwrap().block_on(drive(ops));
            Ok(())
        })
        .unwrap();
    for (name, count) in [
        ("landed push", &LANDED),
        ("denied push", &REFUSED_DENIED),
        ("missing-repo refusal", &REFUSED_MISSING),
        ("held push revoked", &HELD_REVOKED),
        ("two pushes landing together", &LANDED_TOGETHER),
        ("owner push during a roster fault", &LANDED_IN_FAULT),
        ("retryable refusal", &RETRY),
    ] {
        assert!(count.load(Ordering::SeqCst) > 0, "no {name} ever happened");
    }
}
