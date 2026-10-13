use std::path::Path;
use std::sync::Arc;

use axum::body::Bytes;
use futures::future::join_all;
use futures::stream::StreamExt;
use serde_json::json;

use knot_runtime::{K256Signer, SeededEntropy};
use knot_types::{
    AccountDid, HttpStatus, KnotHostname, Nsid, OwnerDid, RecordCollection, RecordRkey, RepoDid,
};

use crate::harness::{Harness, SocialProgress, SocialStage};
use crate::trace::{OperationIndex, Outcome, RoundNumber, Snapshot, Step, Trace, fnv1a};
use crate::workload::OpSlot;
use crate::workload::{
    Request, Rng, block_collection, body_digest, collaborator_collection, drive_kill, enc,
    grant_body, http_call, iso_utc, maintain_outcome, member_collection, repo_did_of, signed_post,
};

pub(crate) const SAMPLE_TAG: u64 = 0x5a3d_e005;
pub(crate) const SAMPLED_REPOS: SampledRepos = SampledRepos(24);
pub(crate) const SUBJECT_POOL: SubjectPool = SubjectPool(16);
pub(crate) const STRANGER_POOL: StrangerPool = StrangerPool(32);
const ADMIN_SIGNER_TAG: u64 = 0x0ad0_0001;
const DRIVE_TAG: u64 = 0x11c7_0005;
const TICKET_COLLECTION: &str = "org.tangled.track.ticket";
const PATCH_COLLECTION: &str = "org.tangled.review.patch";
const CREATE_RECORD_NSID: &str = "com.atproto.repo.createRecord";
const DELETE_RECORD_NSID: &str = "com.atproto.repo.deleteRecord";
const PULL_MERGE_NSID: &str = "org.tangled.review.mergePatch";

fn nsid(name: &str) -> Nsid {
    Nsid::new_owned(name).expect("the xrpc method is an NSID")
}

fn ticket_collection() -> RecordCollection {
    RecordCollection::new(TICKET_COLLECTION).unwrap()
}

fn patch_collection() -> RecordCollection {
    RecordCollection::new(PATCH_COLLECTION).unwrap()
}

#[derive(Clone, Copy)]
pub(crate) struct SampledRepos(usize);

#[derive(Clone, Copy)]
pub(crate) struct SubjectPool(usize);

#[derive(Clone, Copy)]
pub(crate) struct StrangerPool(usize);

impl SampledRepos {
    pub(crate) fn sample(self, source: &[RepoDid], rng: &Rng) -> Vec<RepoDid> {
        pick(source, self.0, rng)
    }
}

impl SubjectPool {
    pub(crate) fn sample(self, source: &[AccountDid], rng: &Rng) -> Vec<AccountDid> {
        pick(source, self.0, rng)
    }
}

impl StrangerPool {
    pub(crate) fn count(self) -> usize {
        self.0
    }
}

pub struct RealActors {
    pub(crate) owner_repos: Vec<(RepoDid, OwnerDid)>,
    pub(crate) seed: u64,
}

pub(crate) fn owner_signer(seed: u64, owner: &OwnerDid) -> K256Signer {
    K256Signer::generate(&SeededEntropy::new(seed ^ fnv1a(owner.as_str().as_bytes())))
}

pub(crate) fn admin_signer(seed: u64) -> K256Signer {
    K256Signer::generate(&SeededEntropy::new(seed ^ ADMIN_SIGNER_TAG))
}

fn pick<T: Clone>(source: &[T], count: usize, rng: &Rng) -> Vec<T> {
    if source.is_empty() {
        return Vec::new();
    }
    (0..count.min(source.len()))
        .scan(Vec::<usize>::new(), |taken, _| {
            let start = rng.below(source.len() as u64) as usize;
            let index = (start..source.len())
                .chain(0..start)
                .find(|candidate| !taken.contains(candidate))
                .expect("distinct index exists while count <= len");
            taken.push(index);
            Some(source[index].clone())
        })
        .collect()
}

pub async fn run(
    target: &Path,
    seed: u64,
    rounds: u32,
) -> Result<Trace, crate::harness::OpenError> {
    let (harness, actors) = Harness::open(target, seed)?;
    harness.boot_surfaces().await;
    Ok(drive(Arc::new(harness), actors, rounds).await)
}

struct OpResult {
    step: Step,
    created: Option<RepoDid>,
    social: Option<SocialOutcome>,
}

struct SocialOutcome {
    repo: RepoDid,
    stage: SocialStage,
    rkey: Option<RecordRkey>,
}

enum Exec {
    Http {
        op: &'static str,
        actor: String,
        fault: &'static str,
        request: Request,
        killed: bool,
        capture_create: bool,
        social: Option<(RepoDid, SocialStage)>,
    },
    Maintain {
        repo: RepoDid,
    },
}

async fn drive(harness: Arc<Harness>, actors: RealActors, rounds: u32) -> Trace {
    let seed = actors.seed;
    let rng = Rng::new(seed ^ DRIVE_TAG);
    let harness_ref = &harness;
    let actors_ref = &actors;
    let rng_ref = &rng;
    let base: Vec<RepoDid> = actors
        .owner_repos
        .iter()
        .map(|(repo, _)| repo.clone())
        .collect();
    let (_created, steps, snapshots) = futures::stream::iter(0..rounds)
        .fold(
            (
                Vec::<RepoDid>::new(),
                Vec::<Step>::new(),
                Vec::<Snapshot>::new(),
            ),
            |(created, mut steps, mut snapshots), round_index| {
                let harness = Arc::clone(harness_ref);
                let base = &base;
                async move {
                    let round = RoundNumber::new(round_index);
                    let working: Vec<RepoDid> =
                        base.iter().chain(created.iter()).cloned().collect();
                    let execs = if round_index % 2 == 0 {
                        mutate(&harness, actors_ref, &working, rng_ref, round)
                    } else {
                        reads(&working, rng_ref)
                    };
                    let dropped = arm_drops(&harness, &execs);

                    let tasks = execs
                        .into_iter()
                        .enumerate()
                        .map(|(position, exec)| {
                            let harness = Arc::clone(&harness);
                            let index = OperationIndex::new(position as u32);
                            tokio::spawn(async move { run_op(&harness, round, index, exec).await })
                        })
                        .collect::<Vec<_>>();
                    let results: Vec<OpResult> = join_all(tasks)
                        .await
                        .into_iter()
                        .map(|joined| joined.expect("real-data op task mustn't panic"))
                        .collect();
                    dropped
                        .iter()
                        .for_each(|host| harness.faults.clear_host(host));

                    let fresh: Vec<RepoDid> = results
                        .iter()
                        .filter_map(|result| result.created.clone())
                        .collect();
                    fresh.iter().for_each(|did| harness.seed_social(did));
                    results
                        .iter()
                        .filter_map(|result| result.social.as_ref())
                        .for_each(|outcome| {
                            let complete = harness
                                .social
                                .lock()
                                .expect("social lock")
                                .get_mut(&outcome.repo)
                                .map(|progress| {
                                    progress.record(outcome.stage, outcome.rkey.clone())
                                })
                                .unwrap_or(false);
                            if complete {
                                harness.seed_social(&outcome.repo);
                            }
                        });
                    steps.extend(results.into_iter().map(|result| result.step));

                    let mut created = created;
                    created.extend(fresh);
                    harness.advance(round_advance(rng_ref));
                    let snapshot_repos: Vec<RepoDid> =
                        base.iter().chain(created.iter()).cloned().collect();
                    snapshots.push(harness.snapshot(round, &snapshot_repos));
                    (created, steps, snapshots)
                }
            },
        )
        .await;
    Trace {
        seed,
        steps,
        snapshots,
    }
}

fn round_advance(rng: &Rng) -> std::time::Duration {
    std::time::Duration::from_micros(rng.below(3_000_000))
}

fn arm_drops(harness: &Harness, execs: &[Exec]) -> Vec<KnotHostname> {
    let hosts: Vec<KnotHostname> = execs
        .iter()
        .filter_map(|exec| match exec {
            Exec::Http {
                op: "probe",
                fault: "drop_identity",
                actor,
                ..
            } => KnotHostname::new(actor).ok(),
            _ => None,
        })
        .collect();
    hosts.iter().for_each(|host| harness.faults.drop_host(host));
    hosts
}

fn member_verb(draw: u64) -> (&'static str, RecordCollection, bool) {
    match draw {
        0 => ("addMember", member_collection(), true),
        1 => ("removeMember", member_collection(), false),
        2 => ("ban", block_collection(), true),
        _ => ("unban", block_collection(), false),
    }
}

fn mutate(
    harness: &Harness,
    actors: &RealActors,
    working: &[RepoDid],
    rng: &Rng,
    round: RoundNumber,
) -> Vec<Exec> {
    let subjects = &harness.subjects;
    let mut execs: Vec<Exec> = Vec::new();

    subjects
        .iter()
        .filter(|_| rng.chance(2, 3))
        .for_each(|subject| {
            let (short, collection, creates) = member_verb(rng.below(4));
            let method = nsid(if creates {
                CREATE_RECORD_NSID
            } else {
                DELETE_RECORD_NSID
            });
            let skew = rng.chance(1, 5);
            let body = grant_body(
                harness.knot_repo(),
                &collection,
                subject,
                creates.then(|| iso_utc(harness.now_seconds())).as_ref(),
            );
            let request = signed_post(
                harness,
                &harness.admin.signer,
                &harness.admin.did,
                &method,
                &harness.knot_aud,
                body,
                OpSlot {
                    skew,
                    round,
                    index: OperationIndex::new(execs.len() as u32),
                },
            );
            execs.push(Exec::Http {
                op: short,
                actor: format!("admin:{short}"),
                fault: skew_fault(skew),
                request,
                killed: false,
                capture_create: false,
                social: None,
            });
        });

    let collaborated: Vec<RepoDid> = if subjects.is_empty() {
        Vec::new()
    } else {
        actors
            .owner_repos
            .iter()
            .filter(|_| rng.chance(1, 2))
            .map(|(repo, owner)| {
                let subject = &subjects[rng.below(subjects.len() as u64) as usize];
                let skew = rng.chance(1, 6);
                let request = signed_post(
                    harness,
                    &owner_signer(actors.seed, owner),
                    &AccountDid::from(owner.clone()),
                    &nsid(CREATE_RECORD_NSID),
                    repo,
                    grant_body(
                        repo,
                        &collaborator_collection(),
                        subject,
                        Some(&iso_utc(harness.now_seconds())),
                    ),
                    OpSlot {
                        skew,
                        round,
                        index: OperationIndex::new(execs.len() as u32),
                    },
                );
                execs.push(Exec::Http {
                    op: "addCollaborator",
                    actor: format!("owner:{owner}"),
                    fault: skew_fault(skew),
                    request,
                    killed: false,
                    capture_create: false,
                    social: None,
                });
                repo.clone()
            })
            .collect()
    };

    working
        .iter()
        .filter(|repo| !collaborated.contains(*repo))
        .filter(|_| rng.chance(1, 3))
        .for_each(|repo| execs.push(Exec::Maintain { repo: repo.clone() }));

    (0..rng.below(3)).for_each(|key| {
        let name = format!("sim-repo-{}-{}", round.get(), key);
        let skew = rng.chance(1, 8);
        let request = signed_post(
            harness,
            &harness.admin.signer,
            &harness.admin.did,
            &nsid("org.tangled.repo.createRepo"),
            &harness.knot_aud,
            json!({ "name": name }),
            OpSlot {
                skew,
                round,
                index: OperationIndex::new(execs.len() as u32),
            },
        );
        execs.push(Exec::Http {
            op: "createRepo",
            actor: "admin:create".to_string(),
            fault: skew_fault(skew),
            request,
            killed: false,
            capture_create: !skew,
            social: None,
        });
    });

    if !subjects.is_empty() {
        let probes = rng.below(3) as usize;
        let slots: Vec<usize> = (0..harness.strangers.len()).collect();
        pick(&slots, probes, rng).into_iter().for_each(|slot| {
            let stranger = &harness.strangers[slot];
            let drop = rng.chance(1, 2);
            let request = signed_post(
                harness,
                &stranger.signer,
                &stranger.did,
                &nsid(CREATE_RECORD_NSID),
                &harness.knot_aud,
                grant_body(
                    harness.knot_repo(),
                    &member_collection(),
                    &subjects[0],
                    Some(&iso_utc(harness.now_seconds())),
                ),
                OpSlot {
                    skew: false,
                    round,
                    index: OperationIndex::new(execs.len() as u32),
                },
            );
            execs.push(Exec::Http {
                op: "probe",
                actor: stranger.host.to_string(),
                fault: if drop { "drop_identity" } else { "none" },
                request,
                killed: false,
                capture_create: false,
                social: None,
            });
        });
    }

    let social_repos: Vec<(RepoDid, SocialProgress)> = {
        let social = harness.social.lock().expect("social lock");
        let mut repos: Vec<_> = social
            .iter()
            .map(|(repo, progress)| (repo.clone(), progress.clone()))
            .collect();
        repos.sort_by(|a, b| a.0.cmp(&b.0));
        repos
    };

    social_repos.into_iter().for_each(|(repo, progress)| {
        let SocialProgress {
            stage,
            base,
            head,
            ticket,
            pull,
        } = progress;
        let (signer, did) = actors
            .owner_repos
            .iter()
            .find(|(candidate, _)| candidate == &repo)
            .map(|(_, owner)| {
                (
                    owner_signer(actors.seed, owner),
                    AccountDid::from(owner.clone()),
                )
            })
            .unwrap_or_else(|| (admin_signer(actors.seed), harness.admin.did.clone()));
        let (op, method, body) = match stage {
            SocialStage::Ticket => (
                "createTicket",
                nsid(CREATE_RECORD_NSID),
                json!({
                    "repo": repo,
                    "collection": &ticket_collection(),
                    "record": {
                        "$type": &ticket_collection(),
                        "repo": repo,
                        "title": "sim ticket",
                        "body": "a ticket from the sim",
                        "state": "open",
                        "createdAt": "2026-09-11T00:00:00Z"
                    }
                }),
            ),
            SocialStage::Patch => (
                "createPatch",
                nsid(CREATE_RECORD_NSID),
                json!({
                    "repo": repo,
                    "collection": &patch_collection(),
                    "record": {
                        "$type": &patch_collection(),
                        "ticket": ticket.expect("ticket rkey"),
                        "base": { "oid": base.to_hex() },
                        "head": { "oid": head.to_hex() },
                        "createdAt": "2026-09-11T00:00:00Z"
                    }
                }),
            ),
            SocialStage::Merge => (
                "mergePull",
                nsid(PULL_MERGE_NSID),
                json!({
                    "repo": repo,
                    "patch": pull.expect("pull rkey")
                }),
            ),
        };
        let request = signed_post(
            harness,
            &signer,
            &did,
            &method,
            &repo,
            body,
            OpSlot {
                skew: false,
                round,
                index: OperationIndex::new(execs.len() as u32),
            },
        );
        execs.push(Exec::Http {
            op,
            actor: format!("owner:{op}"),
            fault: "none",
            request,
            killed: false,
            capture_create: false,
            social: Some((repo, stage)),
        });
    });

    execs
}

fn skew_fault(skew: bool) -> &'static str {
    if skew { "clock_skew" } else { "none" }
}

fn reads(working: &[RepoDid], rng: &Rng) -> Vec<Exec> {
    let mut execs: Vec<_> = [
        ("version", "/xrpc/org.tangled.knot.describeKnot"),
        ("describeKnot", "/xrpc/org.tangled.knot.describeKnot"),
        ("didJson", "/.well-known/did.json"),
    ]
    .into_iter()
    .map(|(op, uri)| anon_read(op, uri, rng.chance(1, 5)))
    .collect();

    working
        .iter()
        .filter(|_| rng.chance(2, 3))
        .for_each(|repo| {
            let killed = rng.chance(1, 5);
            let exec = match rng.below(7) {
                0 => repo_read("branches", "org.tangled.git.listBranches", repo, killed),
                1 => anon_read(
                    "log",
                    &format!(
                        "/xrpc/org.tangled.git.listCommits?repo={}&ref=HEAD",
                        enc(repo)
                    ),
                    killed,
                ),
                2 => repo_read(
                    "describeRepo",
                    "com.atproto.repo.describeRepo",
                    repo,
                    killed,
                ),
                3 => anon_read(
                    "infoRefs",
                    &format!("/{}/info/refs?service=git-upload-pack", repo),
                    killed,
                ),
                4 => repo_read("tree", "org.tangled.git.getTree", repo, killed),
                5 => blob_read(repo, killed),
                _ => repo_read("languages", "org.tangled.git.listLanguages", repo, killed),
            };
            execs.push(exec);
        });
    execs
}

fn anon_read(op: &'static str, uri: &str, killed: bool) -> Exec {
    Exec::Http {
        op,
        actor: "anon".to_string(),
        fault: if killed { "killed" } else { "none" },
        request: Request::get(uri),
        killed,
        capture_create: false,
        social: None,
    }
}

fn repo_read(op: &'static str, method: &str, repo: &RepoDid, killed: bool) -> Exec {
    anon_read(op, &format!("/xrpc/{method}?repo={}", enc(repo)), killed)
}

fn blob_read(repo: &RepoDid, killed: bool) -> Exec {
    anon_read(
        "blob",
        &format!(
            "/xrpc/org.tangled.git.getBlob?repo={}&path=README.md&ref=HEAD",
            enc(repo)
        ),
        killed,
    )
}

async fn run_op(
    harness: &Harness,
    round: RoundNumber,
    index: OperationIndex,
    exec: Exec,
) -> OpResult {
    match exec {
        Exec::Maintain { repo } => OpResult {
            step: Step {
                round,
                index,
                op: "maintain",
                actor: "knot".to_string(),
                fault: "none",
                outcome: maintain_outcome(harness, &repo),
            },
            created: None,
            social: None,
        },
        Exec::Http {
            op,
            actor,
            fault,
            request,
            killed,
            capture_create,
            social,
        } => {
            if killed {
                drive_kill(harness.router(), request.method, &request.uri, request.body).await;
                return OpResult {
                    step: Step {
                        round,
                        index,
                        op,
                        actor,
                        fault: "killed",
                        outcome: Outcome::Killed,
                    },
                    created: None,
                    social: None,
                };
            }
            let (status, body) = http_call(
                harness.router(),
                request.method,
                &request.uri,
                request.token.as_deref(),
                request.body,
            )
            .await;
            let created = (capture_create && status == HttpStatus::new(200))
                .then(|| repo_did_of(&body).expect("200 createRepo response must include a did"));
            let social = social.and_then(|(repo, stage)| {
                (status == HttpStatus::new(200)).then(|| SocialOutcome {
                    repo,
                    stage,
                    rkey: rkey_of(&body),
                })
            });
            OpResult {
                step: Step {
                    round,
                    index,
                    op,
                    actor,
                    fault,
                    outcome: Outcome::Served {
                        status,
                        body: body_digest(&body),
                    },
                },
                created,
                social,
            }
        }
    }
}

fn rkey_of(body: &Bytes) -> Option<RecordRkey> {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("uri")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .and_then(|uri| uri.rsplit('/').next().map(str::to_string))
        .and_then(|rkey| RecordRkey::new(rkey).ok())
}
