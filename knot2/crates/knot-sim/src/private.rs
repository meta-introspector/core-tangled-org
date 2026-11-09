use std::net::SocketAddr;
use std::time::Duration;

use bytes::Bytes;
use http::Method;
use http::header::AUTHORIZATION;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tower::ServiceExt;

use knot_record::chain;
use knot_runtime::K256Signer;
use knot_types::{AccountDid, HttpStatus, RepoDid, ServiceDid, Syncer, Syncers, UnixSeconds};

use crate::harness::{Actor, Harness, plc_signer, subject_dids};
use crate::trace::{OperationIndex, Outcome, PrivateAudit, RoundNumber, Snapshot, Step, fnv1a};
use crate::workload::{
    Model, OpResult, RepoIndex, Rng, body_digest, enc, iso_utc, jwt_window, mint, nsid, repo_at,
};

pub(crate) const SYNCER_HOSTS: [&str; 2] = ["bobbin.nel.pet", "deliberi.nel.pet"];
pub(crate) const OPERATOR_HOST: &str = "operator.nel.pet";
const ADMIN_DID: &str = "did:web:admin.nel.pet";
const OPERATOR_DID: &str = "did:web:operator.nel.pet";
const GHOST_DID: &str = "did:plc:ghostsimghostsimghostsim";
const GHOST_NAME: &str = "ghost-missing-repo";
const LEASE_TTL_SECS: i64 = 3 * 86_400;
const RENEW_AFTER_SECS: i64 = 3_600;
const DESCRIBE_REPO: &str = "com.atproto.repo.describeRepo";
const LIST_REFS: &str = "org.tangled.git.listRefs";
const GET_REPO: &str = "com.atproto.sync.getRepo";
const GET_TREE: &str = "org.tangled.git.getTree";
const GET_BLOB: &str = "org.tangled.git.getBlob";
const LIST_BRANCHES: &str = "org.tangled.git.listBranches";
const LIST_COMMITS: &str = "org.tangled.git.listCommits";
const LIST_LANGUAGES: &str = "org.tangled.git.listLanguages";
const LIST_RECORDS: &str = "com.atproto.repo.listRecords";
const GET_LATEST_COMMIT: &str = "com.atproto.sync.getLatestCommit";
const GET_REPO_STATUS: &str = "com.atproto.sync.getRepoStatus";
const LIST_REPO_OPS: &str = "org.tangled.space.listRepoOps";
const UPLOAD_PACK: &str = "org.tangled.git.uploadPack";
const LIST_SPACES: &str = "org.tangled.space.listSpaces";
const REFRESH_LEASE: &str = "org.tangled.space.refreshLease";
const BOBBIN_LIST: [&str; 14] = [
    DESCRIBE_REPO,
    LIST_REFS,
    GET_REPO,
    GET_TREE,
    GET_BLOB,
    LIST_BRANCHES,
    LIST_COMMITS,
    LIST_LANGUAGES,
    LIST_RECORDS,
    GET_LATEST_COMMIT,
    GET_REPO_STATUS,
    LIST_REPO_OPS,
    UPLOAD_PACK,
    LIST_SPACES,
];
const DELIBERI_LIST: [&str; 1] = [DESCRIBE_REPO];
const SUBJECTS: usize = 8;

fn syncer_list(index: usize) -> &'static [&'static str] {
    match index {
        0 => &BOBBIN_LIST,
        _ => &DELIBERI_LIST,
    }
}

fn syncer_lists(index: usize, lxm: &str) -> bool {
    syncer_list(index).contains(&lxm)
}

fn syncer_did(index: usize) -> String {
    format!("did:web:{}", SYNCER_HOSTS[index])
}

pub(crate) fn declared_syncers(actors: &[Actor]) -> Syncers {
    let declared = actors
        .iter()
        .enumerate()
        .map(|(index, actor)| {
            let did = ServiceDid::new(actor.did.as_str()).expect("syncer did");
            let lxm = syncer_list(index)
                .iter()
                .map(|method| nsid(method))
                .collect();
            Syncer::new(did, lxm).expect("syncer lists a method")
        })
        .collect();
    Syncers::new(declared).expect("syncers are distinct")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    Anon,
    Admin,
    Operator,
    Subject(usize),
    Stranger(usize),
    Syncer(usize),
}

impl Who {
    fn label(self) -> String {
        match self {
            Who::Anon => "anon".to_string(),
            Who::Admin => "admin".to_string(),
            Who::Operator => "operator".to_string(),
            Who::Subject(index) => format!("subject{index}"),
            Who::Stranger(index) => format!("stranger{index}"),
            Who::Syncer(index) => format!("syncer{index}"),
        }
    }

    fn account(self) -> Option<AccountDid> {
        match self {
            Who::Anon | Who::Syncer(_) => None,
            Who::Admin => Some(AccountDid::new(ADMIN_DID).expect("admin did")),
            Who::Operator => Some(AccountDid::new(OPERATOR_DID).expect("operator did")),
            Who::Subject(index) => Some(subject_dids()[index].clone()),
            Who::Stranger(index) => Some(
                AccountDid::new(format!("did:web:stranger{index}.nel.pet")).expect("stranger did"),
            ),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Route {
    DescribeRepo,
    ListRefs,
    GetRepo,
    GetTree,
    GetBlob,
    ListBranches,
    ListCommits,
    ListLanguages,
    ListRecords,
    GetLatestCommit,
    GetRepoStatus,
    ListRepoOps,
    InfoRefs,
}

impl Route {
    const ALL: [Self; 13] = [
        Self::DescribeRepo,
        Self::ListRefs,
        Self::GetRepo,
        Self::GetTree,
        Self::GetBlob,
        Self::ListBranches,
        Self::ListCommits,
        Self::ListLanguages,
        Self::ListRecords,
        Self::GetLatestCommit,
        Self::GetRepoStatus,
        Self::ListRepoOps,
        Self::InfoRefs,
    ];

    fn lxm(self) -> &'static str {
        match self {
            Route::DescribeRepo => DESCRIBE_REPO,
            Route::ListRefs => LIST_REFS,
            Route::GetRepo => GET_REPO,
            Route::GetTree => GET_TREE,
            Route::GetBlob => GET_BLOB,
            Route::ListBranches => LIST_BRANCHES,
            Route::ListCommits => LIST_COMMITS,
            Route::ListLanguages => LIST_LANGUAGES,
            Route::ListRecords => LIST_RECORDS,
            Route::GetLatestCommit => GET_LATEST_COMMIT,
            Route::GetRepoStatus => GET_REPO_STATUS,
            Route::ListRepoOps => LIST_REPO_OPS,
            Route::InfoRefs => UPLOAD_PACK,
        }
    }

    fn missing_status(self, who: Who) -> u16 {
        match self {
            Route::DescribeRepo
            | Route::GetRepo
            | Route::ListRecords
            | Route::GetLatestCommit
            | Route::GetRepoStatus
            | Route::ListRepoOps => 400,
            Route::InfoRefs if who == Who::Anon => 401,
            Route::ListRefs
            | Route::GetTree
            | Route::GetBlob
            | Route::ListBranches
            | Route::ListCommits
            | Route::ListLanguages
            | Route::InfoRefs => 404,
        }
    }

    fn step_name(self) -> &'static str {
        match self {
            Route::DescribeRepo => "readDescribeRepo",
            Route::ListRefs => "readListRefs",
            Route::GetRepo => "readGetRepo",
            Route::GetTree => "readGetTree",
            Route::GetBlob => "readGetBlob",
            Route::ListBranches => "readListBranches",
            Route::ListCommits => "readListCommits",
            Route::ListLanguages => "readListLanguages",
            Route::ListRecords => "readListRecords",
            Route::GetLatestCommit => "readGetLatestCommit",
            Route::GetRepoStatus => "readGetRepoStatus",
            Route::ListRepoOps => "readListRepoOps",
            Route::InfoRefs => "readInfoRefs",
        }
    }

    fn uri(self, did: &RepoDid) -> String {
        match self {
            Route::DescribeRepo => format!("/xrpc/{DESCRIBE_REPO}?repo={}", enc(did)),
            Route::ListRefs => format!("/xrpc/{LIST_REFS}?repo={}", enc(did)),
            Route::GetRepo => format!("/xrpc/{GET_REPO}?did={}", enc(did)),
            Route::GetTree => format!("/xrpc/{GET_TREE}?repo={}", enc(did)),
            Route::GetBlob => format!("/xrpc/{GET_BLOB}?repo={}&path=README.md&ref=HEAD", enc(did)),
            Route::ListBranches => format!("/xrpc/{LIST_BRANCHES}?repo={}", enc(did)),
            Route::ListCommits => format!("/xrpc/{LIST_COMMITS}?repo={}&ref=HEAD", enc(did)),
            Route::ListLanguages => format!("/xrpc/{LIST_LANGUAGES}?repo={}", enc(did)),
            Route::ListRecords => format!(
                "/xrpc/{LIST_RECORDS}?repo={}&collection=org.tangled.graph.collaborator",
                enc(did)
            ),
            Route::GetLatestCommit => format!("/xrpc/{GET_LATEST_COMMIT}?did={}", enc(did)),
            Route::GetRepoStatus => format!("/xrpc/{GET_REPO_STATUS}?did={}", enc(did)),
            Route::ListRepoOps => format!("/xrpc/{LIST_REPO_OPS}?space={}", enc(did)),
            Route::InfoRefs => format!("/{did}/info/refs?service=git-upload-pack"),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PrivateOp {
    Read {
        who: Who,
        repo: RepoIndex,
        route: Route,
    },
    Refresh {
        who: Who,
        repo: RepoIndex,
        syncer: Option<usize>,
    },
    Spaces {
        who: Who,
    },
    ListRepos,
    Drain,
}

pub(crate) fn lease_round(rng: &Rng, available: u32) -> Vec<PrivateOp> {
    let refreshers = [Who::Admin, Who::Operator]
        .into_iter()
        .chain((0..SUBJECTS).map(Who::Subject))
        .chain([Who::Stranger(0), Who::Syncer(0)]);
    let mut ops: Vec<PrivateOp> = refreshers
        .filter(|_| available > 0 && rng.chance(1, 2))
        .map(|who| PrivateOp::Refresh {
            who,
            repo: RepoIndex(rng.below(u64::from(available)) as usize),
            syncer: match rng.below(3) {
                2 => None,
                index => Some(index as usize),
            },
        })
        .collect();
    (0..available)
        .filter(|_| rng.chance(2, 3))
        .for_each(|repo| {
            let who = match rng.below(10) {
                0..=3 => Who::Admin,
                4..=8 => Who::Subject(rng.below(SUBJECTS as u64) as usize),
                _ => Who::Stranger(rng.below(4) as usize),
            };
            ops.push(PrivateOp::Read {
                who,
                repo: RepoIndex(repo as usize),
                route: Route::DescribeRepo,
            });
        });
    ops
}

pub(crate) fn watch_round(rng: &Rng, available: u32) -> Vec<PrivateOp> {
    let mut ops = vec![
        PrivateOp::ListRepos,
        PrivateOp::Drain,
        PrivateOp::Spaces {
            who: Who::Syncer(0),
        },
        PrivateOp::Spaces {
            who: Who::Syncer(1),
        },
        PrivateOp::Spaces { who: Who::Admin },
        PrivateOp::Spaces { who: Who::Operator },
        PrivateOp::Spaces {
            who: Who::Subject(rng.below(SUBJECTS as u64) as usize),
        },
        PrivateOp::Spaces {
            who: Who::Stranger(rng.below(4) as usize),
        },
    ];
    if rng.chance(1, 3) {
        ops.push(PrivateOp::Spaces { who: Who::Anon });
    }
    (0..available)
        .filter(|_| rng.chance(3, 4))
        .for_each(|repo| {
            let who = match rng.below(9) {
                0 => Who::Anon,
                1 => Who::Operator,
                2 | 3 => Who::Stranger(rng.below(4) as usize),
                4..=6 => Who::Syncer(0),
                _ => Who::Syncer(1),
            };
            let route = Route::ALL[rng.below(Route::ALL.len() as u64) as usize];
            ops.push(PrivateOp::Read {
                who,
                repo: RepoIndex(repo as usize),
                route,
            });
        });
    ops
}

#[derive(Clone, Copy)]
pub(crate) struct Lease {
    renewed: i64,
    expires: i64,
}

#[derive(Debug, PartialEq, Eq)]
enum Expect {
    Unauthorized,
    Missing,
    Served,
}

impl Model {
    fn is_member(&self, who: &AccountDid, repo: usize) -> bool {
        who.as_str() == ADMIN_DID
            || self
                .collaborators
                .get(&repo)
                .is_some_and(|roster| roster.contains(who))
    }

    fn admitted(&self, who: &AccountDid, repo: usize) -> bool {
        self.private[repo] && self.is_member(who, repo) && !self.blocked.contains(who)
    }

    // createRepo lists both syncers on every private repo, only the leases differ
    pub(crate) fn covered(&self) -> Vec<(usize, usize, i64)> {
        self.leases
            .iter()
            .filter(|((repo, _), lease)| self.private[*repo] && lease.expires > self.now())
            .map(|((repo, syncer), lease)| (*repo, *syncer, lease.expires))
            .collect()
    }

    pub(crate) fn covers(&self, repo: usize, syncer: usize) -> bool {
        self.covered()
            .iter()
            .any(|(covered, by, _)| (*covered, *by) == (repo, syncer))
    }

    fn spaces_of(&self, who: &AccountDid) -> Vec<usize> {
        match self.blocked.contains(who) {
            true => Vec::new(),
            false => (0..self.private.len())
                .filter(|repo| self.private[*repo] && self.is_member(who, *repo))
                .collect(),
        }
    }

    fn refresh(&mut self, repo: usize, syncer: usize) {
        let now = self.now();
        let fresh = Lease {
            renewed: now,
            expires: now + LEASE_TTL_SECS,
        };
        match self.leases.get_mut(&(repo, syncer)) {
            Some(held) if (0..RENEW_AFTER_SECS).contains(&(now - held.renewed)) => {}
            Some(held) => {
                *held = Lease {
                    expires: held.expires.max(fresh.expires),
                    ..fresh
                }
            }
            None => {
                self.leases.insert((repo, syncer), fresh);
            }
        }
    }

    fn refresh_answer(&self, who: Who, repo: usize) -> u16 {
        match who.account() {
            None => 401,
            Some(_) if !self.private[repo] => 400,
            Some(account) if self.admitted(&account, repo) => 200,
            Some(_) => 404,
        }
    }

    pub(crate) fn apply_private(&mut self, op: PrivateOp) {
        match op {
            PrivateOp::Refresh { who, repo, syncer } => {
                if self.refresh_answer(who, repo.0) == 200 {
                    let syncers = syncer.map_or(0..SYNCER_HOSTS.len(), |one| one..one + 1);
                    syncers.for_each(|syncer| self.refresh(repo.0, syncer));
                }
            }
            PrivateOp::Read { .. }
            | PrivateOp::Spaces { .. }
            | PrivateOp::ListRepos
            | PrivateOp::Drain => {}
        }
    }

    fn expect(&self, who: Who, repo: usize, route: Route) -> Expect {
        let private = self.private[repo];
        match who {
            Who::Syncer(_) if !private => Expect::Served,
            Who::Syncer(index) if !syncer_lists(index, route.lxm()) => Expect::Unauthorized,
            Who::Syncer(index) if !self.covers(repo, index) => Expect::Missing,
            Who::Anon if private => Expect::Missing,
            Who::Admin | Who::Operator | Who::Subject(_) | Who::Stranger(_) if private => {
                let account = who.account().expect("accounts have dids");
                match self.admitted(&account, repo) {
                    true => Expect::Served,
                    false => Expect::Missing,
                }
            }
            _ => Expect::Served,
        }
    }
}

pub(crate) struct Seen {
    named: Option<RepoDid>,
    body: Vec<u8>,
}

impl Seen {
    pub(crate) fn new(named: Option<RepoDid>, body: Vec<u8>) -> Self {
        Self { named, body }
    }
}

struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn masked(&self, did: &RepoDid) -> (u16, &[(String, String)], Vec<u8>) {
        (
            self.status,
            &self.headers,
            replace_bytes(&self.body, did.as_str().as_bytes(), b"<repo>"),
        )
    }
}

fn replace_bytes(haystack: &[u8], needle: &[u8], with: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(haystack.len());
    let mut at = 0;
    while at < haystack.len() {
        if haystack[at..].starts_with(needle) {
            out.extend_from_slice(with);
            at += needle.len();
        } else {
            out.push(haystack[at]);
            at += 1;
        }
    }
    out
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

fn ghost() -> RepoDid {
    RepoDid::new(GHOST_DID).expect("ghost did")
}

async fn ask(harness: &Harness, method: Method, uri: &str, token: Option<&str>) -> Answer {
    ask_with(harness, method, uri, token, Vec::new()).await
}

async fn ask_with(
    harness: &Harness,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Vec<u8>,
) -> Answer {
    let mut request = http::Request::builder()
        .method(method)
        .uri(uri)
        .header(http::header::CONTENT_TYPE, "application/json")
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
    let response = harness
        .router()
        .oneshot(request)
        .await
        .expect("router must return a response");
    let status = response.status().as_u16();
    let mut headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .filter(|(name, _)| !["date", "content-length"].contains(&name.as_str()))
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect();
    headers.sort();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body")
        .to_vec();
    Answer {
        status,
        headers,
        body,
    }
}

fn token_for(
    harness: &Harness,
    who: Who,
    lxm: &str,
    round: RoundNumber,
    slot: u32,
) -> Option<String> {
    let method = nsid(lxm);
    let window = jwt_window(harness, false);
    let signed = |signer: &K256Signer, did: &AccountDid| {
        mint(
            signer,
            did,
            &harness.knot_aud,
            &method,
            window,
            round,
            OperationIndex::new(slot),
        )
    };
    match who {
        Who::Anon => None,
        Who::Admin => Some(signed(&harness.admin.signer, &harness.admin.did)),
        Who::Operator => {
            let actor = harness.operator.as_ref().expect("operator in private sim");
            Some(signed(&actor.signer, &actor.did))
        }
        Who::Subject(index) => Some(signed(&plc_signer(), &harness.subjects[index])),
        Who::Stranger(index) => {
            let actor = &harness.strangers[index % harness.strangers.len()];
            Some(signed(&actor.signer, &actor.did))
        }
        Who::Syncer(index) => {
            let actor = &harness.syncers[index];
            Some(signed(&actor.signer, &actor.did))
        }
    }
}

fn served(
    op: &'static str,
    who: Who,
    round: RoundNumber,
    index: OperationIndex,
    status: u16,
    body: u64,
) -> Step {
    Step {
        round,
        index,
        op,
        actor: who.label(),
        fault: "none",
        outcome: Outcome::Served {
            status: HttpStatus::new(status),
            body,
        },
    }
}

pub(crate) async fn run(
    harness: &Harness,
    repos: &[RepoDid],
    model: &Model,
    round: RoundNumber,
    index: OperationIndex,
    op: PrivateOp,
) -> OpResult {
    let slot = index.get() * 8;
    let at = format!("round {} op {}", round.get(), index.get());
    let mut audit = PrivateAudit::default();
    let mut seen = Vec::new();
    let step = match op {
        PrivateOp::Read { who, repo, route } => {
            let did = repo_at(repos, repo);
            let token = token_for(harness, who, route.lxm(), round, slot);
            let hidden = ask(harness, Method::GET, &route.uri(did), token.as_deref()).await;
            let missing = ask(harness, Method::GET, &route.uri(&ghost()), token.as_deref()).await;
            let label = format!("{at}: {} {} on repo #{}", who.label(), route.lxm(), repo.0);
            let expected = model.expect(who, repo.0, route);
            let private = model.private[repo.0];
            match expected {
                // only a listed syncer gets a 401, anyone else would learn the repo exists
                Expect::Unauthorized => {
                    check(&mut audit, hidden.status == 401, || {
                        format!(
                            "{label}: a method outside the syncer's entry answered {}, not 401",
                            hidden.status
                        )
                    });
                }
                Expect::Missing => {
                    check(
                        &mut audit,
                        missing.status == route.missing_status(who),
                        || {
                            format!(
                                "{label}: the missing repo answered {}, not {}",
                                missing.status,
                                route.missing_status(who)
                            )
                        },
                    );
                    check(
                        &mut audit,
                        hidden.masked(did) == missing.masked(&ghost()),
                        || {
                            format!(
                                "{label}: a hidden private repo doesn't answer like a missing one: {} {:?} vs {} {:?}",
                                hidden.status,
                                String::from_utf8_lossy(&hidden.body),
                                missing.status,
                                String::from_utf8_lossy(&missing.body)
                            )
                        },
                    );
                }
                Expect::Served => {
                    check(&mut audit, hidden.status == 200, || {
                        format!(
                            "{label}: an allowed read answered {}: {}",
                            hidden.status,
                            String::from_utf8_lossy(&hidden.body)
                        )
                    });
                }
            }
            if let Who::Syncer(_) = who {
                if private && expected == Expect::Served {
                    audit.syncer_allowed += 1;
                }
                if private && expected == Expect::Missing {
                    audit.syncer_denied += 1;
                }
            }
            if private && expected == Expect::Served && !matches!(who, Who::Syncer(_)) {
                audit.member_reads += 1;
            }
            let entitled = private && expected == Expect::Served;
            let digest = match route {
                Route::GetRepo
                | Route::ListRecords
                | Route::GetLatestCommit
                | Route::GetRepoStatus
                | Route::ListRepoOps => 0,
                _ => body_digest(&Bytes::from(hidden.body.clone())),
            };
            if !entitled {
                seen.push(Seen::new(Some(did.clone()), hidden.body.clone()));
            }
            served(route.step_name(), who, round, index, hidden.status, digest)
        }
        PrivateOp::Refresh { who, repo, syncer } => {
            let token = token_for(harness, who, REFRESH_LEASE, round, slot);
            let uri = format!("/xrpc/{REFRESH_LEASE}");
            let mut input = serde_json::json!({ "repo": repo_at(repos, repo) });
            if let Some(syncer) = syncer {
                input["syncer"] = Value::String(syncer_did(syncer));
            }
            let body = serde_json::to_vec(&input).expect("refresh input encodes");
            let answer = ask_with(harness, Method::POST, &uri, token.as_deref(), body).await;
            let want = model.refresh_answer(who, repo.0);
            check(&mut audit, answer.status == want, || {
                format!(
                    "{at}: {} refreshLease on repo #{} answered {}, not {want}: {}",
                    who.label(),
                    repo.0,
                    answer.status,
                    String::from_utf8_lossy(&answer.body)
                )
            });
            if !model.private[repo.0] || want != 200 {
                seen.push(Seen::new(
                    Some(repo_at(repos, repo).clone()),
                    answer.body.clone(),
                ));
            }
            served("refreshLease", who, round, index, answer.status, 0)
        }
        PrivateOp::Spaces { who } => {
            let token = token_for(harness, who, LIST_SPACES, round, slot);
            let uri = format!("/xrpc/{LIST_SPACES}");
            let answer = ask(harness, Method::GET, &uri, token.as_deref()).await;
            audit.spaces_checked += 1;
            check_spaces(&mut audit, repos, model, who, &answer, &at);
            served("listSpaces", who, round, index, answer.status, 0)
        }
        PrivateOp::ListRepos => {
            let (dids, bodies) = list_all_repos(harness, &mut audit, &at).await;
            let public: Vec<String> = std::iter::once(harness.knot_repo().to_string())
                .chain(
                    repos
                        .iter()
                        .enumerate()
                        .filter(|(repo, _)| !model.private[*repo])
                        .map(|(_, did)| did.to_string()),
                )
                .collect();
            dids.iter().for_each(|did| {
                check(&mut audit, public.contains(did), || {
                    format!("{at}: listRepos names {did}, which is not a public repo")
                })
            });
            audit.listed_repos += dids.len();
            seen.extend(bodies.into_iter().map(|body| Seen::new(None, body)));
            let mut sorted = dids;
            sorted.sort();
            served(
                "listRepos",
                Who::Anon,
                round,
                index,
                200,
                fnv1a(sorted.join(",").as_bytes()),
            )
        }
        PrivateOp::Drain => {
            let addr = harness.socket_addr().await;
            let tag = format!("sim-canary-{}-{}", round.get(), index.get());
            harness.publish_canary(tag.as_bytes());
            match drain_frames(addr, tag.as_bytes()).await {
                Ok(frames) => {
                    audit.drained_frames += frames.len();
                    let count = frames.len() as u64;
                    seen.extend(frames.into_iter().map(|frame| Seen::new(None, frame)));
                    served("drain", Who::Anon, round, index, 200, count)
                }
                Err(error) => {
                    audit
                        .violations
                        .push(format!("{at}: the firehose drain failed: {error}"));
                    served("drain", Who::Anon, round, index, 599, 0)
                }
            }
        }
    };
    OpResult {
        step,
        created: None,
        audit,
        seen,
    }
}

fn check(audit: &mut PrivateAudit, holds: bool, message: impl FnOnce() -> String) {
    if !holds {
        audit.violations.push(message());
    }
}

fn check_spaces(
    audit: &mut PrivateAudit,
    repos: &[RepoDid],
    model: &Model,
    who: Who,
    answer: &Answer,
    at: &str,
) {
    let label = format!("{at}: listSpaces as {}", who.label());
    let wanted: Option<Vec<(String, Option<String>)>> = match who {
        Who::Anon => None,
        Who::Syncer(_) if !model.private.contains(&true) => Some(Vec::new()),
        Who::Syncer(index) if !syncer_lists(index, LIST_SPACES) => None,
        Who::Syncer(index) => Some(
            model
                .covered()
                .into_iter()
                .filter(|(_, syncer, _)| *syncer == index)
                .map(|(repo, _, expiry)| {
                    let when = iso_utc(UnixSeconds::new(expiry));
                    (
                        repos[repo].to_string(),
                        Some(when.as_str()[..19].to_string()),
                    )
                })
                .collect(),
        ),
        account => {
            let did = account.account().expect("accounts have dids");
            Some(
                model
                    .spaces_of(&did)
                    .into_iter()
                    .map(|repo| (repos[repo].to_string(), None))
                    .collect(),
            )
        }
    };
    let Some(mut wanted) = wanted else {
        check(audit, answer.status == 401, || {
            format!("{label} answered {}, not 401", answer.status)
        });
        return;
    };
    wanted.sort();
    check(audit, answer.status == 200, || {
        format!(
            "{label} answered {}: {}",
            answer.status,
            String::from_utf8_lossy(&answer.body)
        )
    });
    let parsed: Value = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
    let mut listed: Vec<(String, Option<String>)> = parsed["spaces"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|space| {
            (
                space["uri"].as_str().unwrap_or_default().to_string(),
                space["expiresAt"]
                    .as_str()
                    .map(|at| at[..19.min(at.len())].to_string()),
            )
        })
        .collect();
    listed.sort();
    check(audit, listed == wanted, || {
        format!("{label} lists {listed:?}, the model says {wanted:?}")
    });
    if let Who::Syncer(_) = who {
        audit.syncer_allowed += wanted.len();
        audit.syncer_denied += model
            .private
            .iter()
            .filter(|private| **private)
            .count()
            .saturating_sub(wanted.len());
    }
}

async fn list_all_repos(
    harness: &Harness,
    audit: &mut PrivateAudit,
    at: &str,
) -> (Vec<String>, Vec<Vec<u8>>) {
    let mut dids = Vec::new();
    let mut bodies = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..64 {
        let tail = cursor
            .as_ref()
            .map(|cursor| format!("&cursor={cursor}"))
            .unwrap_or_default();
        let uri = format!("/xrpc/com.atproto.sync.listRepos?limit=2{tail}");
        let answer = ask(harness, Method::GET, &uri, None).await;
        if answer.status != 200 {
            audit
                .violations
                .push(format!("{at}: listRepos answered {}", answer.status));
            break;
        }
        let page: Value = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
        dids.extend(
            page["repos"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|repo| repo["did"].as_str().map(str::to_string)),
        );
        bodies.push(answer.body);
        cursor = page["cursor"].as_str().map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }
    (dids, bodies)
}

async fn drain_frames(addr: SocketAddr, canary: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let io = |error: std::io::Error| error.to_string();
    let drain = async {
        let mut stream = TcpStream::connect(addr).await.map_err(io)?;
        let request = format!(
            "GET /xrpc/com.atproto.sync.subscribeRepos?cursor=0 HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.map_err(io)?;
        let mut reader = BufReader::new(stream);
        let mut status = String::new();
        reader.read_line(&mut status).await.map_err(io)?;
        if !status.contains(" 101 ") {
            return Err(format!("the upgrade was refused: {status}"));
        }
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).await.map_err(io)?;
            if line == "\r\n" {
                break;
            }
        }
        let mut frames = Vec::new();
        loop {
            let head = reader.read_u16().await.map_err(io)?;
            let opcode = ((head >> 8) & 0x0f) as u8;
            let len = match head & 0x7f {
                126 => u64::from(reader.read_u16().await.map_err(io)?),
                127 => reader.read_u64().await.map_err(io)?,
                short => u64::from(short),
            };
            let mut payload = vec![0u8; len as usize];
            reader.read_exact(&mut payload).await.map_err(io)?;
            match opcode {
                2 if payload == canary => return Ok(frames),
                2 => frames.push(payload),
                8 => return Err("the stream closed before the canary".to_string()),
                _ => {}
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(60), drain)
        .await
        .map_err(|_| "the canary never arrived".to_string())?
}

struct Forbidden {
    dids: Vec<String>,
    cids: Vec<(String, Vec<u8>)>,
}

async fn chain_cids(repo: &knot_git::Repo) -> Vec<cid::Cid> {
    let Ok(Some(tip)) = chain::tip(repo) else {
        return Vec::new();
    };
    let mut cids = vec![tip.data];
    if let Some(commit) = chain::commit_bytes(repo, &tip)
        .ok()
        .and_then(|bytes| chain::commit_cid(&bytes).ok())
    {
        cids.push(commit);
    }
    if let Ok(leaves) = chain::leaves(repo).await {
        cids.extend(leaves.into_values());
    }
    cids
}

impl Forbidden {
    async fn collect(harness: &Harness, repos: &[RepoDid], model: &Model) -> Self {
        let mut hidden = Vec::new();
        let mut open_cids = Vec::new();
        for (index, did) in repos.iter().enumerate() {
            let Ok(repo) = harness.layout.open(did) else {
                continue;
            };
            let cids = chain_cids(&repo).await;
            match model.private[index] {
                true => hidden.extend(cids),
                false => open_cids.extend(cids),
            }
        }
        if let Ok(meta) = harness
            .layout
            .meta_path(&harness.knot_aud)
            .map_err(|_| ())
            .and_then(|path| knot_git::Repo::open(path).map_err(|_| ()))
        {
            open_cids.extend(chain_cids(&meta).await);
        }
        Self {
            dids: repos
                .iter()
                .enumerate()
                .filter(|(index, _)| model.private[*index])
                .map(|(_, did)| did.to_string())
                .collect(),
            cids: hidden
                .iter()
                .filter(|cid| !open_cids.contains(cid))
                .map(|cid| (cid.to_string(), cid.to_bytes()))
                .collect(),
        }
    }
}

pub(crate) async fn scan(
    harness: &Harness,
    model: &Model,
    repos: &[RepoDid],
    seen: &[Seen],
) -> PrivateAudit {
    let forbidden = Forbidden::collect(harness, repos, model).await;
    let mut audit = PrivateAudit {
        stranger_observations: seen.len(),
        private_cids: forbidden.cids.len(),
        ..PrivateAudit::default()
    };
    seen.iter().enumerate().for_each(|(number, seen)| {
        let body = match &seen.named {
            Some(did) => replace_bytes(&seen.body, did.as_str().as_bytes(), b"<repo>"),
            None => seen.body.clone(),
        };
        forbidden
            .dids
            .iter()
            .filter(|did| contains(&body, did.as_bytes()))
            .for_each(|did| {
                audit.violations.push(format!(
                    "stranger observation #{number} names the private repo {did}"
                ))
            });
        forbidden
            .cids
            .iter()
            .filter(|(text, raw)| contains(&body, text.as_bytes()) || contains(&body, raw))
            .for_each(|(text, _)| {
                audit.violations.push(format!(
                    "stranger observation #{number} carries the private chain cid {text}"
                ))
            });
    });
    audit
}

pub(crate) fn compare_snapshot(
    model: &Model,
    repos: &[RepoDid],
    snapshot: &Snapshot,
) -> PrivateAudit {
    let mut audit = PrivateAudit::default();
    let mut private: Vec<RepoDid> = repos
        .iter()
        .enumerate()
        .filter(|(index, _)| model.private[*index])
        .map(|(_, did)| did.clone())
        .collect();
    private.sort();
    let mut visible = snapshot.private.clone();
    visible.sort();
    check(&mut audit, private == visible, || {
        format!(
            "round {}: the registry says {visible:?} are private, the model says {private:?}",
            snapshot.round.get()
        )
    });
    let mut covered: Vec<(RepoDid, ServiceDid, UnixSeconds)> = model
        .covered()
        .into_iter()
        .map(|(repo, syncer, expiry)| {
            let syncer = ServiceDid::new(syncer_did(syncer)).expect("syncer did");
            (repos[repo].clone(), syncer, UnixSeconds::new(expiry))
        })
        .collect();
    covered.sort();
    check(&mut audit, covered == snapshot.covered, || {
        let held: Vec<_> = model
            .leases
            .iter()
            .map(|((repo, syncer), lease)| (*repo, *syncer, lease.renewed, lease.expires))
            .collect();
        format!(
            "round {} at {}s: the index covers {:?}, the model says {covered:?} (leases {held:?}, private {:?})",
            snapshot.round.get(),
            model.now(),
            snapshot.covered,
            model.private
        )
    });
    audit
}

fn non_readers(harness: &Harness, model: &Model, repo: usize) -> Vec<Who> {
    let mut actors = vec![Who::Anon, Who::Operator, Who::Stranger(0)];
    let mut plain_outsider = None;
    let mut blocked_member = None;
    for (subject, did) in harness.subjects.iter().enumerate() {
        if !model.admitted(did, repo) {
            if model.is_member(did, repo) && model.blocked.contains(did) {
                blocked_member.get_or_insert(Who::Subject(subject));
            } else {
                plain_outsider.get_or_insert(Who::Subject(subject));
            }
        }
    }
    actors.extend(plain_outsider);
    actors.extend(blocked_member);
    for syncer in 0..SYNCER_HOSTS.len() {
        if !model.covers(repo, syncer) {
            actors.push(Who::Syncer(syncer));
        }
    }
    actors
}

pub(crate) async fn sweep_non_readers(
    harness: &Harness,
    repos: &[RepoDid],
    model: &Model,
    round: RoundNumber,
) -> (PrivateAudit, Vec<Seen>) {
    let mut audit = PrivateAudit::default();
    let mut seen = Vec::new();
    let mut slot = 10_000u32;

    for (repo_idx, did) in repos.iter().enumerate() {
        if !model.private[repo_idx] {
            continue;
        }
        let rkey = match harness.index.rkey_of(did) {
            knot_index::Resolved::Ready(Some(rkey)) => Some(rkey),
            _ => None,
        };
        for who in non_readers(harness, model, repo_idx) {
            for route in Route::ALL {
                slot += 1;
                let token = token_for(harness, who, route.lxm(), round, slot);
                let hidden = ask(harness, Method::GET, &route.uri(did), token.as_deref()).await;
                let missing =
                    ask(harness, Method::GET, &route.uri(&ghost()), token.as_deref()).await;
                let label = format!(
                    "sweep: {} {} on private repo #{repo_idx}",
                    who.label(),
                    route.lxm()
                );
                match model.expect(who, repo_idx, route) {
                    Expect::Unauthorized => {
                        check(&mut audit, hidden.status == 401, || {
                            format!("{label}: answered {}, not 401", hidden.status)
                        });
                    }
                    Expect::Missing => {
                        check(
                            &mut audit,
                            missing.status == route.missing_status(who),
                            || {
                                format!(
                                    "{label}: missing repo answered {}, not {}",
                                    missing.status,
                                    route.missing_status(who)
                                )
                            },
                        );
                        check(
                            &mut audit,
                            hidden.masked(did) == missing.masked(&ghost()),
                            || {
                                format!(
                                    "{label}: private repo answered {} {:?}, missing answered {} {:?}",
                                    hidden.status,
                                    String::from_utf8_lossy(&hidden.body),
                                    missing.status,
                                    String::from_utf8_lossy(&missing.body)
                                )
                            },
                        );
                    }
                    Expect::Served => {
                        audit.violations.push(format!(
                            "{label}: non-reader was unexpectedly marked Served"
                        ));
                    }
                }
                seen.push(Seen::new(Some(did.clone()), hidden.body));
            }

            if let Some(rkey) = &rkey {
                if let Who::Syncer(index) = who
                    && !syncer_lists(index, UPLOAD_PACK)
                {
                    continue;
                }
                slot += 1;
                let token = token_for(harness, who, UPLOAD_PACK, round, slot);
                let hidden_uri = format!(
                    "/{}/{}/info/refs?service=git-upload-pack",
                    harness.admin.did, rkey
                );
                let missing_uri = format!(
                    "/{}/{GHOST_NAME}/info/refs?service=git-upload-pack",
                    harness.admin.did
                );
                let hidden = ask(harness, Method::GET, &hidden_uri, token.as_deref()).await;
                let missing = ask(harness, Method::GET, &missing_uri, token.as_deref()).await;
                let want = Route::InfoRefs.missing_status(who);
                let label = format!(
                    "sweep: {} owner/name info/refs on private repo #{repo_idx}",
                    who.label()
                );
                check(&mut audit, missing.status == want, || {
                    format!(
                        "{label}: missing path answered {}, not {want}",
                        missing.status
                    )
                });
                check(
                    &mut audit,
                    (hidden.status, &hidden.headers, &hidden.body)
                        == (missing.status, &missing.headers, &missing.body),
                    || {
                        format!(
                            "{label}: private path answered {} {:?}, missing answered {} {:?}",
                            hidden.status,
                            String::from_utf8_lossy(&hidden.body),
                            missing.status,
                            String::from_utf8_lossy(&missing.body)
                        )
                    },
                );
                seen.push(Seen::new(Some(did.clone()), hidden.body));
            }
        }
    }

    let (dids, bodies) = list_all_repos(harness, &mut audit, "sweep").await;
    let public: Vec<String> = std::iter::once(harness.knot_repo().to_string())
        .chain(
            repos
                .iter()
                .enumerate()
                .filter(|(repo, _)| !model.private[*repo])
                .map(|(_, did)| did.to_string()),
        )
        .collect();
    dids.iter().for_each(|did| {
        check(&mut audit, public.contains(did), || {
            format!("sweep: listRepos names {did}, which is not a public repo")
        })
    });
    seen.extend(bodies.into_iter().map(|body| Seen::new(None, body)));

    let addr = harness.socket_addr().await;
    let tag = format!("sim-sweep-canary-{}", round.get());
    harness.publish_canary(tag.as_bytes());
    match drain_frames(addr, tag.as_bytes()).await {
        Ok(frames) => {
            audit.drained_frames += frames.len();
            seen.extend(frames.into_iter().map(|frame| Seen::new(None, frame)));
        }
        Err(error) => {
            audit
                .violations
                .push(format!("sweep: firehose drain failed: {error}"));
        }
    }

    (audit, seen)
}
