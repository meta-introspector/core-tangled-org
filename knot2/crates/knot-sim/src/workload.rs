use axum::body::Bytes;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::future::join_all;
use futures::stream::StreamExt;
use http::Method;
use http::header::AUTHORIZATION;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::Arc;
use tower::ServiceExt;

use knot_runtime::{Entropy, K256Signer, SeededEntropy, Signer};
use knot_types::{
    AccountDid, Datetime, HttpStatus, KnotHostname, Nsid, RecordCollection, RepoDid, UnixSeconds,
};

use crate::harness::{Harness, START_MICROS, subject_dids};
use crate::private::{self, PrivateOp};
use crate::trace::{
    OperationIndex, Outcome, PrivateAudit, Projection, RoundNumber, Step, Trace, fnv1a,
};

const SKEW_BACKDATE_SECS: i64 = 600;
const SKEW_LIFETIME_SECS: i64 = 60;
const CREATE_RECORD_NSID: &str = "com.atproto.repo.createRecord";
const DELETE_RECORD_NSID: &str = "com.atproto.repo.deleteRecord";
pub(crate) fn member_collection() -> RecordCollection {
    RecordCollection::new("org.tangled.knot.member").expect("literal NSID parses")
}

pub(crate) fn block_collection() -> RecordCollection {
    RecordCollection::new("org.tangled.knot.block").expect("literal NSID parses")
}

pub(crate) fn collaborator_collection() -> RecordCollection {
    RecordCollection::new("org.tangled.graph.collaborator").expect("literal NSID parses")
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct RepoIndex(pub(crate) usize);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SubjectIndex(pub(crate) usize);

#[derive(Clone, Copy)]
pub(crate) struct StrangerIndex(usize);

#[derive(Clone, Copy)]
pub(crate) enum ReadOp {
    Version,
    DescribeKnot,
    ListMembers,
    DidJson,
    InfoRefs(RepoIndex),
    Branches(RepoIndex),
    Log(RepoIndex),
    DescribeRepo(RepoIndex),
    Tree(RepoIndex),
    Blob(RepoIndex),
    Languages(RepoIndex),
    ListCollaborators(RepoIndex),
}

impl ReadOp {
    fn name(self) -> &'static str {
        match self {
            ReadOp::Version => "version",
            ReadOp::DescribeKnot => "describeKnot",
            ReadOp::ListMembers => "listMembers",
            ReadOp::DidJson => "didJson",
            ReadOp::InfoRefs(_) => "infoRefs",
            ReadOp::Branches(_) => "branches",
            ReadOp::Log(_) => "log",
            ReadOp::DescribeRepo(_) => "describeRepo",
            ReadOp::Tree(_) => "tree",
            ReadOp::Blob(_) => "blob",
            ReadOp::Languages(_) => "languages",
            ReadOp::ListCollaborators(_) => "listCollaborators",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum AdminOp {
    AddMember(SubjectIndex),
    RemoveMember(SubjectIndex),
    Ban(SubjectIndex),
    Unban(SubjectIndex),
    CreateRepo(u32),
    CreatePrivateRepo(u32),
    AddCollaborator(RepoIndex, SubjectIndex),
    RemoveCollaborator(RepoIndex, SubjectIndex),
}

impl AdminOp {
    fn name(self) -> &'static str {
        match self {
            AdminOp::AddMember(_) => "addMember",
            AdminOp::RemoveMember(_) => "removeMember",
            AdminOp::Ban(_) => "ban",
            AdminOp::Unban(_) => "unban",
            AdminOp::CreateRepo(_) | AdminOp::CreatePrivateRepo(_) => "createRepo",
            AdminOp::AddCollaborator(_, _) => "addCollaborator",
            AdminOp::RemoveCollaborator(_, _) => "removeCollaborator",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Mutation {
    Admin { op: AdminOp, skew: bool },
    Probe { stranger: StrangerIndex, drop: bool },
    Maintain { repo: RepoIndex },
}

#[derive(Clone, Copy)]
pub(crate) struct Observation {
    op: ReadOp,
    killed: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum Planned {
    Mutate(Mutation),
    Observe(Observation),
    Private(PrivateOp),
}

impl Planned {
    fn creates_a_repo(self) -> bool {
        matches!(
            self,
            Planned::Mutate(Mutation::Admin {
                op: AdminOp::CreateRepo(_) | AdminOp::CreatePrivateRepo(_),
                skew: false,
            })
        )
    }
}

enum Phase {
    Mutate(Vec<Mutation>),
    Observe(Vec<Observation>),
    Lease(Vec<PrivateOp>),
    Watch(Vec<PrivateOp>),
}

impl Phase {
    fn ops(&self) -> Vec<Planned> {
        match self {
            Phase::Mutate(ops) => ops.iter().copied().map(Planned::Mutate).collect(),
            Phase::Observe(ops) => ops.iter().copied().map(Planned::Observe).collect(),
            Phase::Lease(ops) | Phase::Watch(ops) => {
                ops.iter().copied().map(Planned::Private).collect()
            }
        }
    }

    fn reads_as_strangers(&self) -> bool {
        matches!(self, Phase::Observe(_) | Phase::Watch(_))
    }
}

pub(crate) struct Round {
    phase: Phase,
    advance: std::time::Duration,
}

impl Round {
    pub(crate) fn ops(&self) -> Vec<Planned> {
        self.phase.ops()
    }
}

pub(crate) struct Rng(SeededEntropy);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(SeededEntropy::new(seed ^ 0x57ee_d000))
    }

    pub(crate) fn below(&self, n: u64) -> u64 {
        self.0.next_u64() % n.max(1)
    }

    pub(crate) fn chance(&self, num: u64, den: u64) -> bool {
        assert!(num <= den, "chance numerator exceeds denominator");
        self.below(den) < num
    }
}

#[derive(Clone, Copy)]
enum Slot {
    Mutate,
    Observe,
    Lease,
    Watch,
}

impl Slot {
    fn of(round: u32, private: bool) -> Self {
        match (private, round % if private { 4 } else { 2 }) {
            (_, 0) => Slot::Mutate,
            (false, _) | (true, 2) => Slot::Observe,
            (true, 1) => Slot::Lease,
            (true, _) => Slot::Watch,
        }
    }
}

pub(crate) fn plan(seed: u64, rounds: u32, subjects: usize, private: bool) -> Vec<Round> {
    let rng = Rng::new(seed);
    let mut available: u32 = 1;
    let mut rkey: u32 = 0;
    let mut stranger: usize = 0;
    (0..rounds)
        .map(|round| {
            let (phase, fresh_repos) = match Slot::of(round, private) {
                Slot::Mutate => {
                    let (ops, fresh_repos) =
                        mutate_round(&rng, subjects, available, &mut rkey, &mut stranger, private);
                    (Phase::Mutate(ops), fresh_repos)
                }
                Slot::Observe => (Phase::Observe(observe_round(&rng, available)), 0),
                Slot::Lease => (Phase::Lease(private::lease_round(&rng, available)), 0),
                Slot::Watch => (Phase::Watch(private::watch_round(&rng, available)), 0),
            };
            let mut advance = std::time::Duration::from_micros(rng.below(3_000_000));
            if private && rng.chance(1, 5) {
                advance += std::time::Duration::from_secs(43_200 + rng.below(2 * 86_400));
            }
            available += fresh_repos;
            Round { phase, advance }
        })
        .collect()
}

#[derive(Clone)]
pub(crate) struct Model {
    members: BTreeSet<AccountDid>,
    pub(crate) blocked: BTreeSet<AccountDid>,
    pub(crate) collaborators: BTreeMap<usize, BTreeSet<AccountDid>>,
    pub(crate) private: Vec<bool>,
    pub(crate) leases: BTreeMap<(usize, usize), private::Lease>,
    pub(crate) micros: u64,
}

impl Model {
    pub(crate) fn new() -> Self {
        Self {
            members: BTreeSet::new(),
            blocked: BTreeSet::new(),
            collaborators: BTreeMap::new(),
            private: vec![false],
            leases: BTreeMap::new(),
            micros: START_MICROS,
        }
    }

    pub(crate) fn now(&self) -> i64 {
        (self.micros / 1_000_000) as i64
    }

    pub(crate) fn advance(&mut self, by: std::time::Duration) {
        self.micros += by.as_micros() as u64;
    }

    pub(crate) fn apply(&mut self, planned: Planned) {
        let subjects = subject_dids();
        let subject_did = |subject: SubjectIndex| subjects[subject.0].clone();
        match planned {
            Planned::Mutate(Mutation::Admin { op, skew: false }) => match op {
                AdminOp::AddMember(subject) => {
                    self.members.insert(subject_did(subject));
                }
                AdminOp::RemoveMember(subject) => {
                    self.members.remove(&subject_did(subject));
                }
                AdminOp::Ban(subject) => {
                    let banned = subject_did(subject);
                    for roster in self.collaborators.values_mut() {
                        roster.remove(&banned);
                    }
                    self.blocked.insert(banned);
                }
                AdminOp::Unban(subject) => {
                    self.blocked.remove(&subject_did(subject));
                }
                AdminOp::AddCollaborator(repo, subject)
                    if !self.blocked.contains(&subject_did(subject)) =>
                {
                    self.collaborators
                        .entry(repo.0)
                        .or_default()
                        .insert(subject_did(subject));
                }
                AdminOp::AddCollaborator(..) => {}
                AdminOp::RemoveCollaborator(repo, subject) => {
                    self.collaborators
                        .entry(repo.0)
                        .or_default()
                        .remove(&subject_did(subject));
                }
                AdminOp::CreateRepo(_) => self.private.push(false),
                AdminOp::CreatePrivateRepo(_) => self.private.push(true),
            },
            Planned::Private(op) => self.apply_private(op),
            Planned::Mutate(Mutation::Admin { skew: true, .. })
            | Planned::Mutate(Mutation::Probe { .. })
            | Planned::Mutate(Mutation::Maintain { .. })
            | Planned::Observe(_) => {}
        }
    }
}

pub(crate) fn predict(seed: u64, rounds: u32, private: bool) -> Projection {
    let plan = plan(seed, rounds, subject_dids().len(), private);
    let model = plan.iter().fold(Model::new(), |mut model, round| {
        round
            .ops()
            .into_iter()
            .for_each(|planned| model.apply(planned));
        model.advance(round.advance);
        model
    });
    let repos = model.private.len();
    let mut rosters = model.collaborators;
    Projection {
        members: model.members.into_iter().collect(),
        blocked: model.blocked.into_iter().collect(),
        collaborators: (0..repos)
            .map(|repo| {
                rosters
                    .remove(&repo)
                    .unwrap_or_default()
                    .into_iter()
                    .collect()
            })
            .collect(),
        private: model.private,
    }
}

fn mutate_round(
    rng: &Rng,
    subjects: usize,
    available: u32,
    rkey: &mut u32,
    stranger: &mut usize,
    private: bool,
) -> (Vec<Mutation>, u32) {
    let mut ops: Vec<Mutation> = (0..subjects)
        .filter(|_| rng.chance(2, 3))
        .map(|subject| {
            let subject = SubjectIndex(subject);
            let op = match rng.below(4) {
                0 => AdminOp::AddMember(subject),
                1 => AdminOp::RemoveMember(subject),
                2 => AdminOp::Ban(subject),
                _ => AdminOp::Unban(subject),
            };
            Mutation::Admin {
                op,
                skew: rng.chance(1, 5),
            }
        })
        .collect();
    let banned_or_unbanned: Vec<SubjectIndex> = ops
        .iter()
        .filter_map(|op| match op {
            Mutation::Admin {
                op: AdminOp::Ban(subject) | AdminOp::Unban(subject),
                ..
            } => Some(*subject),
            _ => None,
        })
        .collect();

    (0..available)
        .filter(|_| rng.chance(1, 2))
        .for_each(|repo| {
            let repo = RepoIndex(repo as usize);
            let planned = if private && rng.chance(1, 3) {
                let subject = SubjectIndex(rng.below(subjects as u64) as usize);
                Mutation::Admin {
                    op: AdminOp::RemoveCollaborator(repo, subject),
                    skew: rng.chance(1, 6),
                }
            } else if rng.chance(1, 2) {
                let subject = SubjectIndex(rng.below(subjects as u64) as usize);
                let skew = rng.chance(1, 6);
                // an add racing its subject's ban or unban lands or gets refused depending on
                // which runs first, so the two never share a round
                match banned_or_unbanned.contains(&subject) {
                    true => Mutation::Maintain { repo },
                    false => Mutation::Admin {
                        op: AdminOp::AddCollaborator(repo, subject),
                        skew,
                    },
                }
            } else {
                Mutation::Maintain { repo }
            };
            ops.push(planned);
        });

    let mut fresh_repos = 0;
    let mut made_private = false;
    (0..rng.below(3)).for_each(|_| {
        let key = *rkey;
        *rkey += 1;
        let skew = rng.chance(1, 8);
        if !skew {
            fresh_repos += 1;
        }
        let op = match private && !made_private && rng.chance(1, 2) {
            true => {
                made_private = true;
                AdminOp::CreatePrivateRepo(key)
            }
            false => AdminOp::CreateRepo(key),
        };
        ops.push(Mutation::Admin { op, skew });
    });

    (0..rng.below(3)).for_each(|_| {
        let stranger_index = StrangerIndex(*stranger);
        *stranger += 1;
        ops.push(Mutation::Probe {
            stranger: stranger_index,
            drop: rng.chance(1, 2),
        });
    });

    (ops, fresh_repos)
}

fn observe_round(rng: &Rng, available: u32) -> Vec<Observation> {
    let mut ops: Vec<Observation> = [
        ReadOp::Version,
        ReadOp::DescribeKnot,
        ReadOp::ListMembers,
        ReadOp::DidJson,
    ]
    .into_iter()
    .map(|op| Observation {
        op,
        killed: rng.chance(1, 5),
    })
    .collect();
    (0..available)
        .filter(|_| rng.chance(2, 3))
        .for_each(|repo| {
            let repo = RepoIndex(repo as usize);
            let op = match rng.below(8) {
                0 => ReadOp::Branches(repo),
                1 => ReadOp::Log(repo),
                2 => ReadOp::DescribeRepo(repo),
                3 => ReadOp::InfoRefs(repo),
                4 => ReadOp::Tree(repo),
                5 => ReadOp::Blob(repo),
                6 => ReadOp::ListCollaborators(repo),
                _ => ReadOp::Languages(repo),
            };
            ops.push(Observation {
                op,
                killed: rng.chance(1, 5),
            });
        });
    ops
}

pub(crate) struct OpResult {
    pub(crate) step: Step,
    pub(crate) created: Option<RepoDid>,
    pub(crate) audit: PrivateAudit,
    pub(crate) seen: Vec<private::Seen>,
}

impl OpResult {
    fn plain(step: Step, created: Option<RepoDid>) -> Self {
        Self {
            step,
            created,
            audit: PrivateAudit::default(),
            seen: Vec::new(),
        }
    }
}

struct Progress {
    repos: Vec<RepoDid>,
    steps: Vec<Step>,
    snapshots: Vec<crate::trace::Snapshot>,
    model: Model,
    audit: PrivateAudit,
}

pub(crate) async fn execute(
    harness: Arc<Harness>,
    seed: u64,
    plan: Vec<Round>,
    private: bool,
) -> (Trace, PrivateAudit) {
    let initial = Progress {
        repos: vec![harness.seed_repo.clone()],
        steps: Vec::new(),
        snapshots: Vec::new(),
        model: Model::new(),
        audit: PrivateAudit::default(),
    };
    let harness = &harness;
    let done = futures::stream::iter(plan.into_iter().enumerate())
        .fold(initial, |progress, (round_index, round)| {
            let harness = Arc::clone(harness);
            async move {
                let Progress {
                    repos,
                    mut steps,
                    mut snapshots,
                    mut model,
                    mut audit,
                } = progress;
                let round_no = RoundNumber::new(round_index as u32);
                let ops = round.phase.ops();
                let drops = arm_drops(&harness, &ops);
                let repos = Arc::new(repos);
                let at = private.then(|| Arc::new(model.clone()));
                let tasks = ops
                    .iter()
                    .enumerate()
                    .map(|(index, planned)| {
                        let harness = Arc::clone(&harness);
                        let repos = Arc::clone(&repos);
                        let at = at.clone();
                        let planned = *planned;
                        tokio::spawn(async move {
                            run_op(
                                &harness,
                                &repos,
                                at.as_deref(),
                                round_no,
                                OperationIndex::new(index as u32),
                                planned,
                            )
                            .await
                        })
                    })
                    .collect::<Vec<_>>();
                let mut results: Vec<OpResult> = join_all(tasks)
                    .await
                    .into_iter()
                    .map(|joined| joined.expect("sim op task mustn't panic"))
                    .collect();
                drops
                    .iter()
                    .for_each(|host| harness.faults.clear_host(host));

                let created: Vec<RepoDid> = results
                    .iter()
                    .filter_map(|result| result.created.clone())
                    .collect();
                let planned_creates = ops
                    .iter()
                    .filter(|planned| planned.creates_a_repo())
                    .count();
                assert_eq!(
                    planned_creates,
                    created.len(),
                    "round {}: {planned_creates} non-skew creates planned but \
                     {} materialized, so plan/execute repo indices have drifted apart",
                    round_no.get(),
                    created.len()
                );
                created.iter().for_each(|did| harness.populate(did));
                let seen: Vec<private::Seen> = results
                    .iter_mut()
                    .flat_map(|result| std::mem::take(&mut result.seen))
                    .collect();
                results
                    .iter_mut()
                    .for_each(|result| audit.absorb(std::mem::take(&mut result.audit)));
                steps.extend(results.into_iter().map(|result| result.step));
                let mut repos =
                    Arc::into_inner(repos).expect("all op tasks released the round repo snapshot");
                repos.extend(created);

                if private {
                    if round.phase.reads_as_strangers() {
                        audit.absorb(private::scan(&harness, &model, &repos, &seen).await);
                    }
                    let before = model.covered();
                    ops.iter().for_each(|planned| model.apply(*planned));
                    audit.private_repos = model.private.iter().filter(|private| **private).count();
                    harness.advance(round.advance);
                    model.advance(round.advance);
                    audit.lapses += before
                        .iter()
                        .filter(|(repo, indexer, _)| !model.covers(*repo, *indexer))
                        .count();
                } else {
                    harness.advance(round.advance);
                }
                let snapshot = harness.snapshot(round_no, &repos);
                if private {
                    audit.absorb(private::compare_snapshot(&model, &repos, &snapshot));
                }
                snapshots.push(snapshot);
                Progress {
                    repos,
                    steps,
                    snapshots,
                    model,
                    audit,
                }
            }
        })
        .await;
    let Progress {
        repos,
        steps,
        snapshots,
        model,
        mut audit,
    } = done;
    if private {
        let round = RoundNumber::new(snapshots.len() as u32);
        let (swept, seen) = private::sweep_non_readers(harness, &repos, &model, round).await;
        audit.absorb(swept);
        audit.absorb(private::scan(harness, &model, &repos, &seen).await);
    }
    let no_fault_creates = steps
        .iter()
        .filter(|step| step.op == "createRepo" && step.fault == "none")
        .count();
    let materialized = repos.len() - 1;
    assert_eq!(
        no_fault_creates, materialized,
        "no-fault createRepo count {no_fault_creates} doesn't match the {materialized} repos \
         materialized: a planned create silently failed and repo_at would have masked the drift"
    );
    (
        Trace {
            seed,
            steps,
            snapshots,
        },
        audit,
    )
}

fn arm_drops(harness: &Harness, ops: &[Planned]) -> Vec<KnotHostname> {
    let hosts: Vec<KnotHostname> = ops
        .iter()
        .filter_map(|planned| match planned {
            Planned::Mutate(Mutation::Probe {
                stranger,
                drop: true,
            }) => Some(harness.strangers[stranger.0].host.clone()),
            _ => None,
        })
        .collect();
    hosts.iter().for_each(|host| harness.faults.drop_host(host));
    hosts
}

async fn run_op(
    harness: &Harness,
    repos: &[RepoDid],
    model: Option<&Model>,
    round: RoundNumber,
    index: OperationIndex,
    planned: Planned,
) -> OpResult {
    let make = |op: &'static str, actor: String, fault: &'static str, outcome: Outcome| Step {
        round,
        index,
        op,
        actor,
        fault,
        outcome,
    };

    match planned {
        Planned::Private(op) => {
            let model = model.expect("private ops run only in the private mode");
            private::run(harness, repos, model, round, index, op).await
        }
        Planned::Mutate(Mutation::Maintain { repo }) => {
            let repo = repo_at(repos, repo);
            OpResult::plain(
                make(
                    "maintain",
                    "knot".to_string(),
                    "none",
                    maintain_outcome(harness, repo),
                ),
                None,
            )
        }
        Planned::Observe(Observation { op, killed }) => {
            let request = read_request(harness, repos, op);
            if killed {
                drive_kill(harness.router(), request.method, &request.uri, request.body).await;
                return OpResult::plain(
                    make(op.name(), request.actor, "killed", Outcome::Killed),
                    None,
                );
            }
            let (status, body) = http_call(
                harness.router(),
                request.method,
                &request.uri,
                None,
                request.body,
            )
            .await;
            let mut result = OpResult::plain(
                make(
                    op.name(),
                    request.actor,
                    "none",
                    Outcome::Served {
                        status,
                        body: body_digest(&body),
                    },
                ),
                None,
            );
            if model.is_some() {
                result
                    .seen
                    .push(private::Seen::new(named_repo(repos, op), body.to_vec()));
            }
            result
        }
        Planned::Mutate(Mutation::Admin { op, skew }) => {
            let request = admin_request(harness, repos, op, skew, round, index);
            let (status, body) = http_call(
                harness.router(),
                request.method,
                &request.uri,
                request.token.as_deref(),
                request.body,
            )
            .await;
            let created = match op {
                AdminOp::CreateRepo(_) | AdminOp::CreatePrivateRepo(_)
                    if status == HttpStatus::new(200) =>
                {
                    repo_did_of(&body)
                }
                _ => None,
            };
            OpResult::plain(
                make(
                    op.name(),
                    request.actor,
                    if skew { "clock_skew" } else { "none" },
                    Outcome::Served {
                        status,
                        body: body_digest(&body),
                    },
                ),
                created,
            )
        }
        Planned::Mutate(Mutation::Probe { stranger, drop }) => {
            let request = probe_request(harness, stranger, round, index);
            let (status, body) = http_call(
                harness.router(),
                request.method,
                &request.uri,
                request.token.as_deref(),
                request.body,
            )
            .await;
            OpResult::plain(
                make(
                    "probe",
                    request.actor,
                    if drop { "drop_identity" } else { "none" },
                    Outcome::Served {
                        status,
                        body: body_digest(&body),
                    },
                ),
                None,
            )
        }
    }
}

fn named_repo(repos: &[RepoDid], op: ReadOp) -> Option<RepoDid> {
    match op {
        ReadOp::InfoRefs(repo)
        | ReadOp::Branches(repo)
        | ReadOp::Log(repo)
        | ReadOp::DescribeRepo(repo)
        | ReadOp::Tree(repo)
        | ReadOp::Blob(repo)
        | ReadOp::Languages(repo)
        | ReadOp::ListCollaborators(repo) => Some(repo_at(repos, repo).clone()),
        ReadOp::Version | ReadOp::DescribeKnot | ReadOp::ListMembers | ReadOp::DidJson => None,
    }
}

pub(crate) struct Request {
    pub(crate) method: Method,
    pub(crate) uri: String,
    pub(crate) token: Option<String>,
    pub(crate) body: Bytes,
    pub(crate) actor: String,
}

impl Request {
    pub(crate) fn get(uri: impl Into<String>) -> Self {
        Self {
            method: Method::GET,
            uri: uri.into(),
            token: None,
            body: Bytes::new(),
            actor: "anon".to_string(),
        }
    }
}

fn read_request(harness: &Harness, repos: &[RepoDid], op: ReadOp) -> Request {
    match op {
        ReadOp::Version => get("/xrpc/org.tangled.knot.describeKnot"),
        ReadOp::DescribeKnot => get("/xrpc/org.tangled.knot.describeKnot"),
        ReadOp::ListMembers => get(format!(
            "/xrpc/com.atproto.repo.listRecords?repo={}&collection={}",
            enc(&harness.knot_aud),
            member_collection()
        )
        .as_str()),
        ReadOp::DidJson => get("/.well-known/did.json"),
        ReadOp::InfoRefs(repo) => Request {
            method: Method::GET,
            uri: format!(
                "/{}/info/refs?service=git-upload-pack",
                repo_at(repos, repo)
            ),
            token: None,
            body: Bytes::new(),
            actor: "anon".to_string(),
        },
        ReadOp::Branches(repo) => repo_get("org.tangled.git.listBranches", repo_at(repos, repo)),
        ReadOp::Log(repo) => get(format!(
            "/xrpc/org.tangled.git.listCommits?repo={}&ref=HEAD",
            enc(repo_at(repos, repo))
        )
        .as_str()),
        ReadOp::DescribeRepo(repo) => {
            repo_get("com.atproto.repo.describeRepo", repo_at(repos, repo))
        }
        ReadOp::Tree(repo) => repo_get("org.tangled.git.getTree", repo_at(repos, repo)),
        ReadOp::Languages(repo) => repo_get("org.tangled.git.listLanguages", repo_at(repos, repo)),
        ReadOp::ListCollaborators(repo) => get(format!(
            "/xrpc/com.atproto.repo.listRecords?repo={}&collection={}",
            enc(repo_at(repos, repo)),
            collaborator_collection()
        )
        .as_str()),
        ReadOp::Blob(repo) => Request {
            method: Method::GET,
            uri: format!(
                "/xrpc/org.tangled.git.getBlob?repo={}&path=README.md&ref=HEAD",
                enc(repo_at(repos, repo))
            ),
            token: None,
            body: Bytes::new(),
            actor: "anon".to_string(),
        },
    }
}

fn admin_request(
    harness: &Harness,
    repos: &[RepoDid],
    op: AdminOp,
    skew: bool,
    round: RoundNumber,
    index: OperationIndex,
) -> Request {
    let subjects = &harness.subjects;
    let now = iso_utc(harness.now_seconds());
    match op {
        AdminOp::AddMember(subject) => admin_post(
            harness,
            "addMember",
            &nsid(CREATE_RECORD_NSID),
            &harness.knot_aud,
            grant_body(
                harness.knot_repo(),
                &member_collection(),
                &subjects[subject.0],
                Some(&now),
            ),
            OpSlot { skew, round, index },
        ),
        AdminOp::RemoveMember(subject) => admin_post(
            harness,
            "removeMember",
            &nsid(DELETE_RECORD_NSID),
            &harness.knot_aud,
            grant_body(
                harness.knot_repo(),
                &member_collection(),
                &subjects[subject.0],
                None,
            ),
            OpSlot { skew, round, index },
        ),
        AdminOp::Ban(subject) => admin_post(
            harness,
            "ban",
            &nsid(CREATE_RECORD_NSID),
            &harness.knot_aud,
            grant_body(
                harness.knot_repo(),
                &block_collection(),
                &subjects[subject.0],
                Some(&now),
            ),
            OpSlot { skew, round, index },
        ),
        AdminOp::Unban(subject) => admin_post(
            harness,
            "unban",
            &nsid(DELETE_RECORD_NSID),
            &harness.knot_aud,
            grant_body(
                harness.knot_repo(),
                &block_collection(),
                &subjects[subject.0],
                None,
            ),
            OpSlot { skew, round, index },
        ),
        AdminOp::CreateRepo(key) => create_repo(harness, key, false, OpSlot { skew, round, index }),
        AdminOp::CreatePrivateRepo(key) => {
            create_repo(harness, key, true, OpSlot { skew, round, index })
        }
        AdminOp::RemoveCollaborator(repo, subject) => admin_post(
            harness,
            "removeCollaborator",
            &nsid(DELETE_RECORD_NSID),
            &repo_at(repos, repo),
            grant_body(
                repo_at(repos, repo),
                &collaborator_collection(),
                &subjects[subject.0],
                None,
            ),
            OpSlot { skew, round, index },
        ),
        AdminOp::AddCollaborator(repo, subject) => admin_post(
            harness,
            "addCollaborator",
            &nsid(CREATE_RECORD_NSID),
            &repo_at(repos, repo),
            grant_body(
                repo_at(repos, repo),
                &collaborator_collection(),
                &subjects[subject.0],
                Some(&now),
            ),
            OpSlot { skew, round, index },
        ),
    }
}

fn create_repo(harness: &Harness, key: u32, private: bool, slot: OpSlot) -> Request {
    let name = format!("repo{key}");
    let body = match private {
        true => json!({ "name": name, "private": true }),
        false => json!({ "name": name }),
    };
    admin_post(
        harness,
        "create",
        &nsid("org.tangled.repo.createRepo"),
        &harness.knot_aud,
        body,
        slot,
    )
}

fn probe_request(
    harness: &Harness,
    stranger: StrangerIndex,
    round: RoundNumber,
    index: OperationIndex,
) -> Request {
    let actor = &harness.strangers[stranger.0];
    let mut request = signed_post(
        harness,
        &actor.signer,
        &actor.did,
        &nsid(CREATE_RECORD_NSID),
        &harness.knot_aud,
        grant_body(
            harness.knot_repo(),
            &member_collection(),
            &harness.subjects[0],
            Some(&iso_utc(harness.now_seconds())),
        ),
        OpSlot {
            skew: false,
            round,
            index,
        },
    );
    request.actor = actor.host.to_string();
    request
}

fn get(path: &str) -> Request {
    Request::get(path)
}

fn repo_get(method: &str, repo: &RepoDid) -> Request {
    Request::get(format!("/xrpc/{method}?repo={}", enc(repo)))
}

pub(crate) fn nsid(name: &str) -> Nsid {
    Nsid::new_owned(name).expect("the xrpc method is an NSID")
}

pub(crate) fn signed_post(
    harness: &Harness,
    signer: &K256Signer,
    did: &AccountDid,
    method: &Nsid,
    aud: &impl AsRef<str>,
    body: Value,
    OpSlot { skew, round, index }: OpSlot,
) -> Request {
    let token = mint(
        signer,
        did,
        aud,
        method,
        jwt_window(harness, skew),
        round,
        index,
    );
    Request {
        method: Method::POST,
        uri: format!("/xrpc/{method}"),
        token: Some(token),
        body: encode_body(body),
        actor: String::new(),
    }
}

pub(crate) fn maintain_outcome(harness: &Harness, repo: &RepoDid) -> Outcome {
    match harness.maintain(repo) {
        Ok(()) => Outcome::Served {
            status: HttpStatus::new(200),
            body: 0,
        },
        Err(error) => Outcome::Served {
            status: HttpStatus::new(500),
            body: fnv1a(error.to_string().as_bytes()),
        },
    }
}

pub(crate) struct OpSlot {
    pub(crate) skew: bool,
    pub(crate) round: RoundNumber,
    pub(crate) index: OperationIndex,
}

fn admin_post(
    harness: &Harness,
    method_short: &str,
    method: &Nsid,
    aud: &impl AsRef<str>,
    body: Value,
    OpSlot { skew, round, index }: OpSlot,
) -> Request {
    let mut request = signed_post(
        harness,
        &harness.admin.signer,
        &harness.admin.did,
        method,
        aud,
        body,
        OpSlot { skew, round, index },
    );
    request.actor = format!("admin:{method_short}");
    request
}

pub(crate) fn jwt_window(harness: &Harness, skew: bool) -> (UnixSeconds, UnixSeconds) {
    let now = harness.now_seconds();
    if skew {
        (
            now.saturating_sub_secs(SKEW_BACKDATE_SECS + SKEW_LIFETIME_SECS),
            now.saturating_sub_secs(SKEW_BACKDATE_SECS),
        )
    } else {
        (now, now.saturating_add_secs(60))
    }
}

pub(crate) fn mint(
    signer: &K256Signer,
    issuer: &AccountDid,
    aud: &impl AsRef<str>,
    nsid: &Nsid,
    window: (UnixSeconds, UnixSeconds),
    round: RoundNumber,
    index: OperationIndex,
) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256K","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(
        serde_json::to_vec(&json!({
            "iss": issuer,
            "aud": aud.as_ref(),
            "iat": window.0.get(),
            "exp": window.1.get(),
            "jti": format!("sim-{}-{}", round.get(), index.get()),
            "lxm": nsid,
        }))
        .expect("claims serialize"),
    );
    let signing_input = format!("{header}.{payload}");
    let signature = signer.sign(signing_input.as_bytes());
    format!(
        "{signing_input}.{}",
        URL_SAFE_NO_PAD.encode(signature.as_bytes())
    )
}

pub(crate) async fn http_call(
    router: axum::Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Bytes,
) -> (HttpStatus, Bytes) {
    let mut request = http::Request::builder()
        .method(method)
        .uri(uri)
        .body(axum::body::Body::from(body))
        .expect("request builds");
    if let Some(token) = token {
        request.headers_mut().insert(
            AUTHORIZATION,
            http::HeaderValue::from_str(&format!("Bearer {token}")).expect("bearer header"),
        );
    }
    request.extensions_mut().insert(knot_pack::EarlyData::No);
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(SocketAddr::from((
            [127, 0, 0, 1],
            4242,
        ))));
    let response = router
        .oneshot(request)
        .await
        .expect("router must return a response");
    let status = HttpStatus::from(response.status());
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body");
    (status, bytes)
}

pub(crate) async fn drive_kill(router: axum::Router, method: Method, uri: &str, body: Bytes) {
    let call = http_call(router, method, uri, None, body);
    futures::pin_mut!(call);
    tokio::select! {
        biased;
        _ = &mut call => {}
        _ = tokio::task::yield_now() => {}
    }
}

pub(crate) fn repo_did_of(body: &Bytes) -> Option<RepoDid> {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| value.get("did").and_then(Value::as_str).map(str::to_string))
        .and_then(|did| RepoDid::new(did).ok())
}

pub(crate) fn body_digest(body: &Bytes) -> u64 {
    match serde_json::from_slice::<Value>(body) {
        Ok(mut value) => {
            canonicalize(&mut value);
            fnv1a(&serde_json::to_vec(&value).expect("canonical body serializes"))
        }
        Err(_) => fnv1a(body),
    }
}

fn canonicalize(value: &mut Value) {
    match value {
        Value::Array(items) => {
            items.iter_mut().for_each(canonicalize);
            items.sort_by_cached_key(|item| serde_json::to_string(item).expect("array item"));
        }
        Value::Object(map) => map.values_mut().for_each(canonicalize),
        _ => {}
    }
}

pub(crate) fn encode_body(value: Value) -> Bytes {
    Bytes::from(serde_json::to_vec(&value).expect("request body serializes"))
}

pub(crate) fn enc(value: impl std::fmt::Display) -> String {
    value.to_string().replace(':', "%3A")
}

pub(crate) fn grant_body(
    repo: &RepoDid,
    collection: &RecordCollection,
    rkey: &AccountDid,
    created_at: Option<&Datetime>,
) -> Value {
    match created_at {
        Some(now) => json!({
            "repo": repo,
            "collection": collection,
            "rkey": rkey,
            "record": { "createdAt": now }
        }),
        None => json!({
            "repo": repo,
            "collection": collection,
            "rkey": rkey,
        }),
    }
}

pub(crate) fn iso_utc(seconds: UnixSeconds) -> Datetime {
    let seconds = seconds.get();
    let (days, secs_of_day) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let (month, year) = if mp < 10 {
        (mp + 3, yoe + era * 400)
    } else {
        (mp - 9, yoe + era * 400 + 1)
    };
    Datetime::raw_str(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs_of_day / 3600,
        secs_of_day % 3600 / 60,
        secs_of_day % 60
    ))
}

pub(crate) fn repo_at(repos: &[RepoDid], index: RepoIndex) -> &RepoDid {
    repos.get(index.0).unwrap_or_else(|| {
        panic!(
            "plan/execute repo drift: index {} exceeds {} repos created so far",
            index.0,
            repos.len()
        )
    })
}
