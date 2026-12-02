use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};

use bobbin_knot_proxy::{KnotHttpConfig, KnotProxy, KnotProxyConfig, MirrorProxy, Scheme};
use bobbin_resolver::HydrantClient;
use bobbin_runtime::{Clock, ReqwestHttp, SleepFuture, UnixMicros};
use bobbin_space_sync::{Notices, SpaceNotice, SyncWorker, track_served};
use chrono::{DateTime, SecondsFormat};
use jacquard_common::types::tid::Tid;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestRunner};
use tokio::sync::mpsc;

use super::*;

const GET_REPO: &str = "org.tangled.repo.getRepoByRepoDid";
const RESOLVE: &str = "org.tangled.temp.identity.resolveActor";
const MANIFEST: &str = "org.tangled.repo.manifest";
const COLLABORATOR: &str = "org.tangled.graph.collaborator";
const TICKET: &str = "org.tangled.track.ticket";
const REFS: &str = "org.tangled.git.refs";
const LIST_LANGUAGES: &str = "sh.tangled.git.temp.listLanguages";
// plc still knows the deleted repo. same length as PRIVATE so the two answers can be compared
const GONE: &str = "did:plc:gone";
const KNOT_DID: &str = "did:plc:knot";
const POCKET_DID: &str = "did:web:pocket.example";
// a lease short enough that a case can run past it
const LEASE: u64 = 86_400;
// a lost notice gets caught up by a tick once the write is this old
const RESYNC: u64 = 3_600;
const TID_BASE: u64 = 1_700_000_000_000_000;
const S32: &[u8] = b"234567abcdefghijklmnopqrstuvwxyz";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Who {
    Owner,
    Helper,
    Stranger,
}

impl Who {
    const ALL: [Who; 3] = [Who::Owner, Who::Helper, Who::Stranger];

    fn did(self) -> &'static str {
        match self {
            Who::Owner => OWNER,
            Who::Helper => HELPER,
            Who::Stranger => STRANGER,
        }
    }

    fn signer(self, w: &World) -> &ServiceSigner {
        match self {
            Who::Owner => &w.owner,
            Who::Helper => &w.helper,
            Who::Stranger => &w.stranger,
        }
    }
}

/// Never means the knot's notice is lost, and bobbin only learns of the change on a later pull
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    Now,
    Never,
}

type Notice = Box<dyn FnOnce(Vec<Did<DefaultStr>>) -> SpaceNotice>;

#[derive(Clone, Debug)]
enum Step {
    Add(Who, Heard),
    Remove(Who, Heard),
    /// a ban removes a collaborator the same way a remove does, but an owner's repo stays up
    Ban(Who, Heard),
    Transfer(Who, Heard),
    Write(Heard),
    /// the repo stops listing bobbin as an indexer, and the notice says the space is gone
    Lapse(Heard),
    Renew(Heard),
    Delete(Heard),
    Publish(Heard),
    KnotDown(bool),
    SlingshotDown(bool),
    /// without plc, bobbin can't tell which knot holds the repo, and a tick can't catch up
    PlcDown(bool),
    PocketDown(bool),
    /// the knot changes while bobbin pulls, and bobbin may or may not hear the change
    Racing(Box<Step>),
    Process,
    Tick,
    Advance(u64),
    Restart,
    Check,
}

/// a 503 with the SpaceUpdating error, which members get while the roster changes
fn told_updating(answer: &(StatusCode, Vec<(String, String)>, String)) -> bool {
    answer.0 == StatusCode::SERVICE_UNAVAILABLE && answer.2.contains("\"SpaceUpdating\"")
}

fn tid(n: u64) -> String {
    let value = (TID_BASE + n) << 10;
    (0..13)
        .rev()
        .map(|i| S32[((value >> (5 * i)) & 31) as usize] as char)
        .collect()
}

fn untid(tid: &str) -> u64 {
    let value = tid.bytes().fold(0u64, |acc, c| {
        acc << 5 | S32.iter().position(|s| *s == c).unwrap() as u64
    });
    (value >> 10) - TID_BASE
}

/// one point in the knot's history, and who could read the repo at that point
#[derive(Clone, Debug)]
struct Version {
    at: u64,
    live: bool,
    members: BTreeSet<&'static str>,
}

struct Op {
    n: u64,
    value: Option<Value>,
    action: &'static str,
    collection: &'static str,
    rkey: String,
}

struct Landed {
    version: Version,
    heard: Option<SpaceNotice>,
}

impl Landed {
    fn on(knot: &mut Knot, at: u64, heard: Heard, notice: Notice, index: &PrivateIndex) -> Self {
        let version = Version {
            at,
            live: knot.live(),
            members: knot.members(),
        };
        let heard = (heard == Heard::Now).then(|| notice(vec![Did::new_owned(PRIVATE).unwrap()]));
        if let Some(notice) = &heard {
            match notice {
                SpaceNotice::LeaseGranted(_) | SpaceNotice::Changed(_) => {}
                SpaceNotice::Members(repos, rev) => {
                    knot.told_changed();
                    index.notice(repos, rev.as_ref());
                }
                SpaceNotice::Gone(repos) => {
                    knot.told_gone();
                    index.gone(repos);
                }
                SpaceNotice::Write(_) => unreachable!("model injects wake notices"),
            }
        }
        Self { version, heard }
    }
}

/// who could read the repo when bobbin last pulled its ops
struct Pull {
    at: u64,
    live: bool,
    owner: Who,
    members: BTreeSet<&'static str>,
    /// the knot changed during the pull, and the roster may be from either side of it
    raced: bool,
}

/// one state behind the mock knot, pocket and plc directory. the checks treat it as ground truth
struct Knot {
    owner: Who,
    collaborators: BTreeSet<Who>,
    declared: BTreeSet<Who>,
    tickets: u64,
    refs: String,
    log: Vec<Op>,
    rev: u64,
    expires: u64,
    lapsed: bool,
    deleted: bool,
    published: bool,
    down: bool,
    plc_down: bool,
    pocket_down: bool,
    declaration_answered: Option<Who>,
    vouched: Option<Who>,
    origin: String,
    /// pulls and heard changes share this counter, which puts them in order
    events: u64,
    pulled: Option<Pull>,
    heard_change: u64,
    heard_gone: u64,
    seen_expiry: Option<u64>,
}

impl Knot {
    fn listed(&self, now: u64) -> bool {
        self.live() && self.expires > now
    }

    fn live(&self) -> bool {
        !self.lapsed && !self.deleted && !self.published
    }

    fn members(&self) -> BTreeSet<&'static str> {
        let mut members: BTreeSet<_> = self.collaborators.iter().map(|who| who.did()).collect();
        members.insert(self.owner.did());
        members
    }

    /// None when nothing changes, like removing a collaborator who was never added
    fn edit(&mut self, step: &Step) -> Option<(Heard, Notice)> {
        if self.deleted || self.published {
            return None;
        }
        match *step {
            Step::Add(who, heard) if who != self.owner && self.collaborators.insert(who) => {
                self.log("create", COLLABORATOR, who.did().to_owned());
                Some((heard, self.members_changed()))
            }
            Step::Remove(who, heard) | Step::Ban(who, heard) if self.collaborators.remove(&who) => {
                self.log("delete", COLLABORATOR, who.did().to_owned());
                Some((heard, self.members_changed()))
            }
            Step::Transfer(to, heard) if to != self.owner => {
                // a manifest with a new owner makes bobbin drop its claim and ask pocket again
                self.vouched = None;
                self.owner = to;
                self.declared.insert(to);
                if self.collaborators.remove(&to) {
                    self.log("delete", COLLABORATOR, to.did().to_owned());
                }
                self.log("update", MANIFEST, "self".to_owned());
                Some((heard, self.members_changed()))
            }
            Step::Write(heard) => {
                self.tickets += 1;
                let rkey = format!("t{}", self.tickets);
                self.log("create", TICKET, rkey);
                Some((heard, Box::new(SpaceNotice::Changed)))
            }
            _ => None,
        }
    }

    /// bobbin heard the read roster changed, and may hold the space locked until a pull
    fn told_changed(&mut self) {
        self.events += 1;
        self.heard_change = self.events;
    }

    /// bobbin drops the space and its claim on a gone notice, and asks pocket again to get it back
    fn told_gone(&mut self) {
        self.told_changed();
        self.heard_gone = self.events;
        self.vouched = None;
    }

    fn members_changed(&self) -> Notice {
        let rev = Tid::new(tid(self.rev)).unwrap();
        Box::new(move |spaces| SpaceNotice::Members(spaces, Some(rev)))
    }

    fn log(&mut self, action: &'static str, collection: &'static str, rkey: String) {
        self.rev += 1;
        let n = self.rev;
        let value = (action != "delete").then(|| {
            self.records(collection)
                .into_iter()
                .find(|(key, _)| key == &rkey)
                .unwrap()
                .1
        });
        self.log.push(Op {
            n,
            value,
            action,
            collection,
            rkey,
        });
    }

    fn manifest(&self) -> Value {
        json!({
            "$type": MANIFEST,
            "declaration": {"owner": self.owner.did(), "name": "Shell-Cove"},
            "createdAt": "2026-11-10T00:00:00Z",
        })
    }

    fn records(&self, collection: &str) -> Vec<(String, Value)> {
        match collection {
            MANIFEST => vec![("self".to_owned(), self.manifest())],
            COLLABORATOR => self
                .collaborators
                .iter()
                .map(|who| {
                    let value = json!({"$type": COLLABORATOR, "createdAt": "2026-11-10T00:00:00Z"});
                    (who.did().to_owned(), value)
                })
                .collect(),
            TICKET => (1..=self.tickets)
                .map(|n| (format!("t{n}"), common::ticket(false)))
                .collect(),
            REFS => vec![(
                "self".to_owned(),
                json!({"$type": REFS, "defaultBranch": "main", "refs": {"$bytes": self.refs}}),
            )],
            _ => Vec::new(),
        }
    }

    fn record(collection: &str, rkey: &str, value: Value) -> Value {
        json!({"uri": format!("at://{PRIVATE}/{collection}/{rkey}"), "cid": common::CID, "value": value})
    }

    fn answer(&mut self, request: &wiremock::Request, now: u64) -> ResponseTemplate {
        let param = |name: &str| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
        };
        let refuse = || ResponseTemplate::new(404).set_body_json(json!({"error": "SpaceNotFound"}));
        let path = request.url.path();
        if let Some(did @ (PRIVATE | KNOT_DID)) = path.strip_prefix('/') {
            return if self.plc_down {
                ResponseTemplate::new(503)
            } else {
                ResponseTemplate::new(200).set_body_json(json!({
                    "id": did,
                    "service": [{
                        "id": "#tangled_knot",
                        "type": "TangledKnot",
                        "serviceEndpoint": self.origin,
                    }],
                }))
            };
        }
        if self.down {
            self.declaration_answered = None;
            return ResponseTemplate::new(503).set_body_json(json!({"error": "UpstreamFailed"}));
        }
        let listed = self.listed(now);
        let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
        match path.trim_start_matches("/xrpc/") {
            "com.atproto.repo.describeRepo" => ok(json!({
                "did": PRIVATE,
                "collections": [MANIFEST, COLLABORATOR, TICKET, REFS],
            })),
            "com.atproto.sync.getRepoStatus" => {
                let did = param("did");
                if self
                    .declaration_answered
                    .is_some_and(|owner| Some(owner.did()) == did.as_deref())
                {
                    self.vouched = self.declaration_answered.take();
                }
                ok(json!({"did": did, "active": true}))
            }
            "org.tangled.knot.describeKnot" => ok(json!({"did": KNOT_DID})),
            "org.tangled.space.registerNotify" => ok(json!({"created": false})),
            "org.tangled.space.listSpaces" => {
                let expires = DateTime::from_timestamp(self.expires as i64, 0)
                    .unwrap()
                    .to_rfc3339_opts(SecondsFormat::Secs, true);
                let spaces: Vec<_> = listed
                    .then(|| json!({"uri": PRIVATE, "expiresAt": expires}))
                    .into_iter()
                    .collect();
                // bobbin drops its claim once the lease it last saw has run out
                if self.seen_expiry.is_some_and(|until| now >= until) {
                    self.vouched = None;
                }
                match listed {
                    true => self.seen_expiry = Some(self.expires),
                    false => self.told_gone(),
                }
                ok(json!({ "spaces": spaces }))
            }
            "org.tangled.temp.repo.listPrivateRepos" => {
                let spaces: Vec<_> = listed
                    .then(|| json!({"uri": PRIVATE}))
                    .into_iter()
                    .collect();
                ok(json!({ "spaces": spaces }))
            }
            _ if !listed => {
                self.told_gone();
                refuse()
            }
            "com.atproto.sync.getLatestCommit" => {
                ok(json!({"cid": common::CID, "rev": tid(self.rev)}))
            }
            "org.tangled.space.listRepoOps" => {
                let since = param("since").map_or(0, |since| untid(&since));
                self.events += 1;
                self.pulled = Some(Pull {
                    at: self.events,
                    live: self.live(),
                    owner: self.owner,
                    members: self.members(),
                    raced: false,
                });
                let mut blocks = bobbin_testkit::car::Blocks::new();
                let ops: Vec<_> = self
                    .log
                    .iter()
                    .filter(|op| op.n > since)
                    .map(|op| {
                        let cid = op.value.as_ref().map(|value| {
                            bobbin_testkit::car::block(&mut blocks, value).to_string()
                        });
                        json!({"rev": tid(op.n), "action": op.action, "collection": op.collection, "rkey": op.rkey, "cid": cid})
                    })
                    .collect();
                ok(json!({ "ops": ops }))
            }
            "com.atproto.repo.listRecords" => {
                let collection = param("collection").unwrap_or_default();
                let records: Vec<_> = self
                    .records(&collection)
                    .into_iter()
                    .map(|(rkey, value)| Self::record(&collection, &rkey, value))
                    .collect();
                ok(json!({ "records": records }))
            }
            "com.atproto.sync.getRepo" => {
                let mut blocks = bobbin_testkit::car::Blocks::new();
                let Some(since) = param("since") else {
                    let mut leaves = Vec::new();
                    for collection in [MANIFEST, COLLABORATOR, TICKET, REFS] {
                        for (key, value) in self.records(collection) {
                            let cid = bobbin_testkit::car::block(&mut blocks, &value);
                            leaves.push((format!("{collection}/{key}"), cid));
                        }
                    }
                    return ResponseTemplate::new(200).set_body_bytes(
                        bobbin_testkit::car::snapshot_car(blocks, PRIVATE, &tid(self.rev), leaves),
                    );
                };
                let since = untid(&since);
                let data = bobbin_testkit::car::block(&mut blocks, &json!({"l": null, "e": []}));
                for value in self
                    .log
                    .iter()
                    .filter(|op| op.n > since)
                    .filter_map(|op| op.value.as_ref())
                {
                    bobbin_testkit::car::block(&mut blocks, value);
                }
                ResponseTemplate::new(200).set_body_bytes(bobbin_testkit::car::commit_car(
                    blocks,
                    PRIVATE,
                    &tid(self.rev),
                    data,
                ))
            }
            "com.atproto.repo.getRecord" => {
                let (collection, rkey) = (param("collection").unwrap_or_default(), param("rkey"));
                self.records(&collection)
                    .into_iter()
                    .find(|(key, _)| Some(key) == rkey.as_ref())
                    .map_or_else(
                        || {
                            ResponseTemplate::new(404)
                                .set_body_json(json!({"error": "RecordNotFound"}))
                        },
                        |(rkey, value)| ok(Self::record(&collection, &rkey, value)),
                    )
            }
            _ => ResponseTemplate::new(404),
        }
    }

    fn declaration(&mut self, request: &wiremock::Request) -> ResponseTemplate {
        if self.pocket_down {
            return ResponseTemplate::new(503);
        }
        let asked = request
            .url
            .query_pairs()
            .find(|(key, _)| key == "repo")
            .map(|(_, value)| value.into_owned());
        let declared = self
            .declared
            .iter()
            .find(|who| Some(who.did()) == asked.as_deref());
        self.declaration_answered = declared.copied();
        match declared {
            Some(who) => ResponseTemplate::new(200).set_body_json(json!({
                "uri": format!("at://{}/org.tangled.repo.declaration/shell-cove", who.did()),
                "value": {"$type": "org.tangled.repo.declaration", "repo": PRIVATE, "createdAt": "2026-11-10T00:00:00Z"},
            })),
            None => ResponseTemplate::new(404).set_body_json(json!({"error": "RecordNotFound"})),
        }
    }
}

struct ModelClock {
    inner: SystemClock,
    offset_micros: AtomicU64,
}

impl ModelClock {
    fn secs(&self) -> u64 {
        self.now_unix_micros().raw() / 1_000_000
    }

    fn offset_micros(&self) -> u64 {
        self.offset_micros.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl Clock for ModelClock {
    fn now_unix_micros(&self) -> UnixMicros {
        UnixMicros::new(self.inner.now_unix_micros().raw() + self.offset_micros())
    }

    fn now_instant(&self) -> tokio::time::Instant {
        self.inner.now_instant() + Duration::from_micros(self.offset_micros())
    }

    fn sleep(&self, duration: Duration) -> SleepFuture {
        self.inner.sleep(duration)
    }

    fn sleep_until(&self, deadline: tokio::time::Instant) -> SleepFuture {
        self.sleep(deadline.saturating_duration_since(self.now_instant()))
    }
}

struct Bobbin {
    world: World,
    languages: Arc<bobbin_languages::LanguageIndex>,
    index: Arc<PrivateIndex>,
    worker: SyncWorker,
    notices: Notices,
}

struct Model {
    knot: Arc<Mutex<Knot>>,
    knot_server: MockServer,
    pocket: MockServer,
    clock: Arc<ModelClock>,
    slingshot_down: Arc<AtomicBool>,
    bobbin: Bobbin,
    versions: Vec<Version>,
    /// index into versions. bobbin may still answer from this one or a newer one
    oldest: usize,
    granted: u64,
    pending: VecDeque<SpaceNotice>,
    trace: Vec<String>,
}

impl Model {
    async fn start() -> Self {
        let model = Self::unbootstrapped().await;
        model.bobbin.worker.tick().await;
        model
    }

    async fn unbootstrapped() -> Self {
        let clock = Arc::new(ModelClock {
            inner: SystemClock::new(),
            offset_micros: AtomicU64::new(0),
        });
        let knot_server = MockServer::start().await;
        let pocket = MockServer::start().await;
        let now = clock.secs();
        let knot = Arc::new(Mutex::new(Knot {
            owner: Who::Owner,
            collaborators: BTreeSet::from([Who::Helper]),
            declared: BTreeSet::from([Who::Owner]),
            tickets: 1,
            refs: String::new(),
            log: Vec::new(),
            rev: 0,
            expires: now + LEASE,
            lapsed: false,
            deleted: false,
            published: false,
            down: false,
            plc_down: false,
            pocket_down: false,
            declaration_answered: None,
            vouched: None,
            origin: knot_server.uri(),
            events: 0,
            pulled: None,
            heard_change: 0,
            heard_gone: 0,
            seen_expiry: None,
        }));
        let (answers, at) = (Arc::clone(&knot), Arc::clone(&clock));
        Mock::given(wiremock::matchers::any())
            .respond_with(move |request: &wiremock::Request| {
                answers.lock().unwrap().answer(request, at.secs())
            })
            .mount(&knot_server)
            .await;
        let declarations = Arc::clone(&knot);
        Mock::given(wiremock::matchers::any())
            .respond_with(move |request: &wiremock::Request| {
                declarations.lock().unwrap().declaration(request)
            })
            .mount(&pocket)
            .await;
        let slingshot_down = Arc::new(AtomicBool::new(false));
        let bobbin = Self::boot(&knot_server, &pocket, &clock, &slingshot_down, false).await;
        let first = Version {
            at: now,
            live: true,
            members: knot.lock().unwrap().members(),
        };
        Self {
            knot,
            knot_server,
            pocket,
            clock,
            slingshot_down,
            bobbin,
            versions: vec![first],
            oldest: 0,
            granted: now + LEASE,
            pending: VecDeque::new(),
            trace: Vec::new(),
        }
    }

    async fn empty_startup_recall(&self) {
        Mock::given(wiremock::matchers::path(
            "/xrpc/org.tangled.temp.repo.listPrivateRepos",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"spaces": []})))
        .with_priority(1)
        .mount(&self.knot_server)
        .await;
    }

    async fn rate_limit_once(
        &self,
        path: &'static str,
        retry_after: &'static str,
    ) -> mpsc::UnboundedReceiver<Instant> {
        let (knot, clock) = (Arc::clone(&self.knot), Arc::clone(&self.clock));
        let (attempt, attempts) = mpsc::unbounded_channel();
        let first = AtomicBool::new(true);
        Mock::given(wiremock::matchers::path(path))
            .respond_with(move |request: &wiremock::Request| {
                attempt.send(Instant::now()).unwrap();
                if first.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    ResponseTemplate::new(429).insert_header("retry-after", retry_after)
                } else {
                    knot.lock().unwrap().answer(request, clock.secs())
                }
            })
            .with_priority(1)
            .mount(&self.knot_server)
            .await;
        attempts
    }

    async fn boot(
        knot: &MockServer,
        pocket: &MockServer,
        clock: &Arc<ModelClock>,
        slingshot_down: &Arc<AtomicBool>,
        published: bool,
    ) -> Bobbin {
        let index = Arc::new(PrivateIndex::with_clock(Arc::clone(clock) as Arc<dyn Clock>));
        let reader = index.reader();
        // no update wait. a pull never lands while a route waits here, and waiting only slows cases
        let languages = Arc::new(bobbin_languages::LanguageIndex::new());
        let public_languages = Arc::clone(&languages);
        let world = world_with(move |state| {
            state
                .with_private(reader)
                .with_languages(public_languages)
                .with_update_wait(Duration::ZERO)
        })
        .await;
        if published {
            common::claim_in(&world.claims, PRIVATE, OWNER, "shell-cove");
        }
        let down = Arc::clone(slingshot_down);
        Mock::given(method("GET"))
            .and(wiremock::matchers::path(
                "/xrpc/blue.microcosm.identity.resolveMiniDoc",
            ))
            .respond_with(move |request: &wiremock::Request| {
                if down.load(std::sync::atomic::Ordering::SeqCst) {
                    return ResponseTemplate::new(503);
                }
                let identifier = request
                    .url
                    .query_pairs()
                    .find(|(key, _)| key == "identifier")
                    .map(|(_, value)| value.into_owned())
                    .unwrap_or_default();
                let handle = match identifier.as_str() {
                    PRIVATE | GONE => "handle.invalid".to_owned(),
                    did => format!("{}.test", did.trim_start_matches("did:plc:")),
                };
                ResponseTemplate::new(200).set_body_json(
                    json!({"did": identifier, "handle": handle, "pds": "https://pds.example"}),
                )
            })
            .with_priority(1)
            .mount(&world.slingshot)
            .await;
        let url = Url::parse(&knot.uri()).unwrap();
        let http = || Arc::new(ReqwestHttp::new(reqwest::Client::new()));
        let proxy = KnotProxy::new(
            KnotProxyConfig {
                allow_private_hosts: true,
                require_https: false,
                ..Default::default()
            },
            KnotHttpConfig::default(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
        )
        .unwrap()
        .without_breaker();
        let mirror =
            MirrorProxy::new(&url, Arc::new(SystemClock::new()), RuntimeHasher::default()).unwrap();
        let bobbin = Arc::new(signer(BOBBIN, 5, None));
        let registration =
            NotifyRegistration::new(Url::parse("https://bobbin.example").unwrap(), &bobbin);
        let worker = SyncWorker::new(
            HydrantClient::new(url.clone(), http()).unwrap(),
            &url,
            Arc::new(proxy),
            bobbin,
            Arc::clone(&index),
            Arc::clone(&world.claims),
            Arc::clone(clock) as Arc<dyn Clock>,
            Duration::from_secs(60),
            Scheme::Http,
        )
        .unwrap()
        .with_pocket(
            http(),
            Url::parse(&pocket.uri()).unwrap(),
            Did::new_owned(POCKET_DID).unwrap(),
        )
        .with_mirror(
            Arc::new(mirror),
            Did::new_owned(MIRROR).unwrap(),
            Arc::new(registration),
        )
        .unwrap();
        let notices = worker.notices();
        Bobbin {
            world,
            languages,
            index,
            worker,
            notices,
        }
    }

    fn now(&self) -> u64 {
        self.clock.secs()
    }

    fn change(&mut self, heard: Heard, notice: Notice) {
        let landed = {
            let mut knot = self.knot.lock().unwrap();
            Landed::on(
                &mut knot,
                self.clock.secs(),
                heard,
                notice,
                &self.bobbin.index,
            )
        };
        self.record(landed);
    }

    /// bobbin drops the space once it handles a gone notice, even if a later pull saw a lease
    fn handled(&self, notice: &SpaceNotice) {
        if matches!(notice, SpaceNotice::Gone(_)) {
            self.knot.lock().unwrap().told_gone();
        }
    }

    fn record(&mut self, landed: Landed) {
        self.versions.push(landed.version);
        if let Some(notice) = landed.heard {
            // a plain write doesn't move oldest. a removal bobbin missed still counts
            // until a pull or the resync
            if !matches!(
                notice,
                SpaceNotice::LeaseGranted(_) | SpaceNotice::Changed(_)
            ) {
                self.oldest = self.versions.len() - 1;
            }
            self.pending.push_back(notice);
        }
    }

    /// the knot changes while bobbin pulls or handles a notice, not before or after
    async fn race(&mut self, step: &Step) {
        let first = self.pending.pop_front();
        if let Some(notice) = &first {
            self.handled(notice);
        }
        let (knot, index, clock) = (
            Arc::clone(&self.knot),
            Arc::clone(&self.bobbin.index),
            Arc::clone(&self.clock),
        );
        let worker = &self.bobbin.worker;
        let ((), landed) = tokio::join!(
            async {
                match first {
                    Some(notice) => worker.handle(notice).await,
                    None => worker.tick().await,
                }
            },
            async {
                tokio::time::sleep(Duration::from_millis(1)).await;
                let mut knot = knot.lock().unwrap();
                let (heard, notice) = knot.edit(step)?;
                Some(Landed::on(&mut knot, clock.secs(), heard, notice, &index))
            },
        );
        if let Some(landed) = landed {
            if let Some(pull) = self.knot.lock().unwrap().pulled.as_mut() {
                pull.raced = true;
            }
            self.record(landed);
        }
    }

    async fn step(&mut self, step: &Step) {
        match *step {
            Step::SlingshotDown(down) => {
                self.slingshot_down
                    .store(down, std::sync::atomic::Ordering::SeqCst);
            }
            Step::Process => {
                if let Some(notice) = self.pending.pop_front() {
                    self.handled(&notice);
                    self.bobbin.worker.handle(notice).await;
                }
            }
            Step::Tick => {
                // the hourly pull only catches bobbin up when the knot and plc directory both answer
                let down = {
                    let knot = self.knot.lock().unwrap();
                    knot.down || knot.plc_down
                };
                self.bobbin.worker.tick().await;
                if !down {
                    let horizon = self.now().saturating_sub(RESYNC);
                    if let Some(caught) = self.versions.iter().rposition(|v| v.at <= horizon) {
                        self.oldest = self.oldest.max(caught);
                    }
                }
            }
            Step::Advance(secs) => {
                self.clock
                    .offset_micros
                    .fetch_add(secs * 1_000_000, std::sync::atomic::Ordering::SeqCst);
            }
            Step::Restart => {
                let published = self.published();
                self.pending.clear();
                // a restarted bobbin forgets its last pull and what pocket vouched for
                {
                    let mut knot = self.knot.lock().unwrap();
                    knot.pulled = None;
                    knot.declaration_answered = None;
                    knot.vouched = None;
                }
                self.bobbin = Self::boot(
                    &self.knot_server,
                    &self.pocket,
                    &self.clock,
                    &self.slingshot_down,
                    published,
                )
                .await;
            }
            Step::Check => self.check_routes().await,
            Step::Racing(ref inner) => self.race(inner).await,
            _ => self.change_knot(step),
        }
    }

    fn change_knot(&mut self, step: &Step) {
        let now = self.now();
        let mut knot = self.knot.lock().unwrap();
        let ended = knot.deleted || knot.published;
        let change: Option<(Heard, Notice)> = match *step {
            Step::Add(..)
            | Step::Remove(..)
            | Step::Ban(..)
            | Step::Transfer(..)
            | Step::Write(_) => knot.edit(step),
            Step::Lapse(heard) if !ended && !knot.lapsed => {
                knot.lapsed = true;
                Some((heard, Box::new(SpaceNotice::Gone)))
            }
            Step::Renew(heard) if !ended => {
                let was_listed = knot.listed(now);
                knot.lapsed = false;
                knot.expires = now + LEASE;
                self.granted = knot.expires;
                // a renewal of a lease still listed goes unannounced, a lapsed one is announced
                (!was_listed).then(|| (heard, Box::new(SpaceNotice::Changed) as Notice))
            }
            Step::Delete(heard) if !ended => {
                knot.deleted = true;
                Some((heard, Box::new(SpaceNotice::Gone)))
            }
            Step::Publish(heard) if !ended => {
                knot.published = true;
                common::claim_in(&self.bobbin.world.claims, PRIVATE, OWNER, "shell-cove");
                Some((heard, Box::new(SpaceNotice::Gone)))
            }
            Step::KnotDown(down) => {
                knot.down = down;
                None
            }
            Step::PlcDown(down) => {
                knot.plc_down = down;
                None
            }
            Step::PocketDown(down) => {
                knot.pocket_down = down;
                None
            }
            _ => None,
        };
        drop(knot);
        if let Some((heard, notice)) = change {
            self.change(heard, notice);
        }
    }

    fn published(&self) -> bool {
        self.knot.lock().unwrap().published
    }

    /// a member of a version bobbin may still answer from, and never past the granted lease
    fn may_read(&self, who: Who, now_micros: u64) -> bool {
        now_micros < self.granted * 1_000_000
            && self.versions[self.oldest..]
                .iter()
                .any(|version| version.live && version.members.contains(who.did()))
    }

    async fn reads(&self, who: Option<Who>) -> bool {
        let repo = Did::new_owned(PRIVATE).unwrap();
        let viewer = who.map(|who| Did::new_owned(who.did()).unwrap());
        track_served(async { self.bobbin.index.permits(&repo, viewer.as_ref()) })
            .await
            .0
    }

    async fn check_index(&self) {
        if self.published() {
            return;
        }
        assert!(
            !self.reads(None).await,
            "nobody signed in reads it\n{}",
            self.trail()
        );
        for who in Who::ALL {
            let now = self.clock.now_unix_micros().raw();
            if self.reads(Some(who)).await {
                assert!(
                    self.may_read(who, now),
                    "{who:?} reads it\n{}",
                    self.trail()
                );
            }
        }
        // a pulled roster with a verified owner stays readable through ordinary errors
        let held = self
            .bobbin
            .index
            .contains(&Did::new_owned(PRIVATE).unwrap());
        if !held {
            self.knot.lock().unwrap().vouched = None;
        }
        let expected = {
            let knot = self.knot.lock().unwrap();
            let leased = knot.seen_expiry.is_some_and(|until| self.now() < until);
            knot.pulled
                .as_ref()
                .filter(|pull| leased && pull.at > knot.heard_change)
                .map(|pull| {
                    let vouched = knot.vouched == Some(pull.owner);
                    // records are read after the ops, and only members still on the knot count
                    let members: BTreeSet<_> = match pull.live {
                        true => pull
                            .members
                            .intersection(&knot.members())
                            .copied()
                            .collect(),
                        false => BTreeSet::new(),
                    };
                    (knot.listed(self.now()), vouched, members)
                })
        };
        let Some((listed, vouched, members)) = expected else {
            return;
        };
        // an error alone never drops a space the knot still leases
        assert!(
            held || !listed,
            "a space the knot leases was dropped\n{}",
            self.trail()
        );
        if held && vouched {
            for who in Who::ALL
                .into_iter()
                .filter(|who| members.contains(who.did()))
            {
                assert!(
                    self.reads(Some(who)).await,
                    "{who:?} is kept out after a pull\n{}",
                    self.trail()
                );
            }
        }
    }

    /// the last pulled roster, held back while a roster change bobbin heard of waits for a pull
    fn updating(&self, held: bool) -> Option<(Who, BTreeSet<&'static str>)> {
        let knot = self.knot.lock().unwrap();
        let leased = knot.seen_expiry.is_some_and(|until| self.now() < until);
        knot.pulled
            .as_ref()
            .filter(|pull| {
                held && leased
                    && pull.live
                    && !pull.raced
                    && knot.heard_gone < pull.at
                    && pull.at < knot.heard_change
                    && knot.vouched == Some(pull.owner)
            })
            .map(|pull| (pull.owner, pull.members.clone()))
    }

    /// bobbin saw them in a roster, and may say updating instead of missing
    fn knew(&self, who: Option<Who>) -> bool {
        let Some(who) = who else { return false };
        match &self.knot.lock().unwrap().pulled {
            Some(pull) if !pull.raced => pull.members.contains(who.did()),
            _ => self
                .versions
                .iter()
                .any(|version| version.members.contains(who.did())),
        }
    }

    async fn check_routes(&self) {
        if self.published() {
            return;
        }
        let w = &self.bobbin.world;
        let held = self
            .bobbin
            .index
            .contains(&Did::new_owned(PRIVATE).unwrap());
        let updating = self.updating(held);
        let slingshot_down = self
            .slingshot_down
            .load(std::sync::atomic::Ordering::SeqCst);
        for who in [
            None,
            Some(Who::Owner),
            Some(Who::Helper),
            Some(Who::Stranger),
        ] {
            let reads = self.reads(who).await;
            let waits = who.is_some_and(|who| {
                updating
                    .as_ref()
                    .is_some_and(|(_, roster)| roster.contains(who.did()))
            });
            let knew = self.knew(who);
            let signer = who.map(|who| who.signer(w));
            let label = format!("{who:?} reads={reads} waits={waits}\n{}", self.trail());

            let repo = w.get(GET_REPO, &format!("repoDid={PRIVATE}"), signer).await;
            if reads {
                assert_eq!(repo.status(), StatusCode::OK, "getRepo {label}");
                assert_eq!(
                    repo.headers()["cache-control"],
                    "no-store",
                    "getRepo {label}"
                );
            } else {
                let repo = snapshot(repo, PRIVATE).await;
                // a member on the old roster gets updating during a roster change, never missing
                assert!(!waits || told_updating(&repo), "getRepo is missing {label}");
                if !(knew && told_updating(&repo)) {
                    let missing = w.get(GET_REPO, &format!("repoDid={UNKNOWN}"), signer).await;
                    assert_eq!(repo, snapshot(missing, UNKNOWN).await, "getRepo {label}");
                }
            }

            let resolve = |did: &'static str| async move {
                let answer = w.get(RESOLVE, &format!("identifier={did}"), signer).await;
                snapshot(answer, did).await
            };
            if reads {
                if !slingshot_down {
                    assert_eq!(
                        resolve(PRIVATE).await.0,
                        StatusCode::OK,
                        "resolveActor {label}"
                    );
                }
            } else {
                // asked before and after, which stops a cached answer passing for the other
                let gone_first = resolve(GONE).await;
                let hidden = resolve(PRIVATE).await;
                let gone_after = resolve(GONE).await;
                assert!(
                    !waits || told_updating(&hidden),
                    "resolveActor is missing {label}"
                );
                if !(knew && told_updating(&hidden)) {
                    assert_eq!(hidden, gone_first, "resolveActor {label}");
                    assert_eq!(hidden, gone_after, "resolveActor {label}");
                }
            }

            let manifest = format!("at://{PRIVATE}/{MANIFEST}/self");
            for subject in Who::ALL {
                let listed = w
                    .get(LIST_REPOS, &format!("subject={}", subject.did()), signer)
                    .await;
                let listed = snapshot(listed, PRIVATE).await;
                let body: Value = serde_json::from_str(&listed.2).unwrap();
                let shown = body["items"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item["uri"] == manifest));
                assert!(!shown || reads, "listRepos {subject:?} {label}");
                assert!(
                    knew || !told_updating(&listed),
                    "listRepos {subject:?} {label}"
                );
                let owns = updating
                    .as_ref()
                    .is_some_and(|(owner, _)| *owner == subject);
                assert!(
                    !(waits && owns) || told_updating(&listed),
                    "listRepos {subject:?} leaves it out {label}"
                );
            }

            let Some(signer) = signer else { continue };
            let pusher = |repo: &str| {
                signer.token(
                    &Did::new_owned(repo).unwrap(),
                    &Nsid::new_owned(PUSH).unwrap(),
                    now(),
                )
            };
            let merge = w
                .post(
                    MERGE,
                    "",
                    &merge_of(PRIVATE, PRIVATE),
                    Some(&pusher(PRIVATE)),
                )
                .await;
            if reads {
                assert_eq!(merge.status(), StatusCode::OK, "merge {label}");
            } else {
                let merge = snapshot(merge, PRIVATE).await;
                assert!(!waits || told_updating(&merge), "merge is missing {label}");
                if !(knew && told_updating(&merge)) {
                    let missing = w
                        .post(
                            MERGE,
                            "",
                            &merge_of(UNKNOWN, UNKNOWN),
                            Some(&pusher(UNKNOWN)),
                        )
                        .await;
                    assert_eq!(merge, snapshot(missing, UNKNOWN).await, "merge {label}");
                }
            }
        }
    }

    /// with the knot back, bobbin handles pending notices and does one pull, then must match it
    async fn settle(&mut self) {
        for step in [
            Step::KnotDown(false),
            Step::SlingshotDown(false),
            Step::PlcDown(false),
            Step::PocketDown(false),
            Step::Advance(RESYNC),
        ] {
            self.step(&step).await;
        }
        while !self.pending.is_empty() {
            self.step(&Step::Process).await;
        }
        self.step(&Step::Tick).await;
        self.check_index().await;
        let now = self.now();
        let (listed, members, ended) = {
            let knot = self.knot.lock().unwrap();
            (
                knot.listed(now),
                knot.members(),
                knot.published || knot.deleted,
            )
        };
        let held = self
            .bobbin
            .index
            .contains(&Did::new_owned(PRIVATE).unwrap());
        if self.published() {
            assert!(
                !held,
                "a published repo leaves the private index\n{}",
                self.trail()
            );
            return;
        }
        if listed {
            assert!(held, "a listed space is held at {now}\n{}", self.trail());
        }
        if held && !ended {
            for who in Who::ALL {
                let expected = listed && members.contains(who.did());
                assert_eq!(
                    self.reads(Some(who)).await,
                    expected,
                    "{who:?}\n{}",
                    self.trail()
                );
            }
        }
        self.check_routes().await;
    }

    fn trail(&self) -> String {
        self.trace.join("\n")
    }
}

fn who() -> impl Strategy<Value = Who> {
    prop_oneof![Just(Who::Owner), Just(Who::Helper), Just(Who::Stranger)]
}

fn heard() -> impl Strategy<Value = Heard> {
    prop_oneof![3 => Just(Heard::Now), 1 => Just(Heard::Never)]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        6 => (who(), heard()).prop_map(|(who, heard)| Step::Add(who, heard)),
        6 => (who(), heard()).prop_map(|(who, heard)| Step::Remove(who, heard)),
        2 => (who(), heard()).prop_map(|(who, heard)| Step::Ban(who, heard)),
        3 => (who(), heard()).prop_map(|(who, heard)| Step::Transfer(who, heard)),
        3 => heard().prop_map(Step::Write),
        1 => heard().prop_map(Step::Lapse),
        2 => heard().prop_map(Step::Renew),
        1 => heard().prop_map(Step::Delete),
        1 => heard().prop_map(Step::Publish),
        3 => any::<bool>().prop_map(Step::KnotDown),
        2 => any::<bool>().prop_map(Step::SlingshotDown),
        2 => any::<bool>().prop_map(Step::PlcDown),
        2 => any::<bool>().prop_map(Step::PocketDown),
        4 => prop_oneof![
            (who(), heard()).prop_map(|(who, heard)| Step::Add(who, heard)),
            (who(), heard()).prop_map(|(who, heard)| Step::Remove(who, heard)),
            (who(), heard()).prop_map(|(who, heard)| Step::Transfer(who, heard)),
            heard().prop_map(Step::Write),
        ]
        .prop_map(|step| Step::Racing(Box::new(step))),
        8 => Just(Step::Process),
        6 => Just(Step::Tick),
        6 => prop_oneof![Just(60u64), Just(600), Just(3_600), Just(43_200)].prop_map(Step::Advance),
        2 => Just(Step::Restart),
        4 => Just(Step::Check),
    ]
}

async fn run(steps: Vec<Step>) {
    let mut model = Model::start().await;
    model.check_index().await;
    for step in &steps {
        model.trace.push(format!("{step:?}"));
        model.step(step).await;
        model.check_index().await;
    }
    model.trace.push("settle".to_owned());
    model.settle().await;
}

#[tokio::test]
async fn pocket_recovers_before_hydrant_after_a_transfer() {
    run(vec![
        Step::PocketDown(true),
        Step::Transfer(Who::Helper, Heard::Now),
        Step::Tick,
        Step::KnotDown(true),
        Step::PocketDown(false),
        Step::Racing(Box::new(Step::Write(Heard::Now))),
    ])
    .await;
}

#[test]
fn bobbin_answers_a_private_repo_from_what_the_knot_says_now() {
    let cases = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(32);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut runner = TestRunner::new(Config {
        cases,
        failure_persistence: None,
        ..Config::default()
    });
    let outcome = runner.run(&proptest::collection::vec(step(), 1..40), |steps| {
        runtime.block_on(run(steps));
        Ok::<(), TestCaseError>(())
    });
    if let Err(error) = outcome {
        panic!("{error}");
    }
}

async fn wait_for_owner(
    index: &Arc<PrivateIndex>,
    repo: &Did<DefaultStr>,
    owner: &Did<DefaultStr>,
) -> Result<(), tokio::time::error::Elapsed> {
    let reader = index.reader();
    tokio::time::timeout(Duration::from_secs(10), async {
        while !reader.settles(repo, Some(owner)).await {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
}

#[tokio::test]
async fn private_repo_view_retries_a_rate_limited_space_listing() {
    let model = Model::unbootstrapped().await;
    model.empty_startup_recall().await;
    let mut attempts = model
        .rate_limit_once("/xrpc/org.tangled.space.listSpaces", "3")
        .await;

    let Bobbin {
        world,
        worker,
        index,
        notices,
        ..
    } = model.bobbin;
    let repo = bobbin_testkit::did(PRIVATE);
    let owner = bobbin_testkit::did(OWNER);
    let route = "org.tangled.temp.repo.getRepoView";
    let query = format!("owner={OWNER}&name=shell-cove");
    assert_eq!(
        world.get(route, &query, Some(&world.owner)).await.status(),
        StatusCode::NOT_FOUND
    );

    let stop = tokio_util::sync::CancellationToken::new();
    let _stop_on_panic = stop.clone().drop_guard();
    let task = worker.spawn(stop.clone());
    notices
        .send(SpaceNotice::LeaseGranted(vec![repo.clone()]))
        .unwrap();

    let first = tokio::time::timeout(Duration::from_secs(10), attempts.recv())
        .await
        .unwrap()
        .unwrap();
    wait_for_owner(&index, &repo, &owner)
        .await
        .expect("the listing should retry before the periodic tick");
    assert!(attempts.try_recv().unwrap() - first >= Duration::from_secs(3));
    assert_eq!(
        world.get(route, &query, Some(&world.owner)).await.status(),
        StatusCode::OK
    );
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn repo_name_misses_wait_for_the_instance_bootstrapping_after_a_429() {
    let ready = Model::start().await;
    let lagging = Model::unbootstrapped().await;
    lagging.empty_startup_recall().await;
    let mut attempts = lagging
        .rate_limit_once("/xrpc/org.tangled.space.listSpaces", "1")
        .await;
    let Bobbin {
        world,
        worker,
        notices,
        ..
    } = lagging.bobbin;
    let routes = [
        "org.tangled.temp.repo.getRepoByName",
        "org.tangled.temp.repo.getRepoView",
    ];
    let query = format!("owner={OWNER}&name=shell-cove");
    let absent = format!("owner={OWNER}&name=not-a-repo");
    for route in routes {
        let a = &ready.bobbin.world;
        assert_eq!(
            a.get(route, &query, Some(&a.owner)).await.status(),
            StatusCode::OK
        );
        let miss = tokio::time::timeout(
            Duration::from_millis(500),
            world.get(route, &absent, Some(&world.stranger)),
        )
        .await
        .expect("a miss with nothing pending answers immediately");
        assert_eq!(miss.status(), StatusCode::NOT_FOUND);
    }

    let stop = tokio_util::sync::CancellationToken::new();
    let _stop_on_panic = stop.clone().drop_guard();
    let worker = worker.with_entropy(Arc::new(bobbin_runtime::SeededEntropy::new(1)));
    let task = worker.spawn(stop.clone());
    let repo = bobbin_testkit::did(PRIVATE);
    notices.send(SpaceNotice::LeaseGranted(vec![repo])).unwrap();
    tokio::time::timeout(Duration::from_secs(5), attempts.recv())
        .await
        .unwrap()
        .unwrap();

    let replies = futures::future::join_all(routes.into_iter().map(|route| {
        let (world, query, absent) = (&world, &query, &absent);
        async move {
            let (member, hidden, missing) = tokio::join!(
                world.get(route, query, Some(&world.owner)),
                async {
                    let response = world.get(route, query, Some(&world.stranger)).await;
                    (Instant::now(), snapshot(response, PRIVATE).await)
                },
                async {
                    let response = world.get(route, absent, Some(&world.stranger)).await;
                    (Instant::now(), snapshot(response, UNKNOWN).await)
                },
            );
            (route, member.status(), hidden, missing)
        }
    }));
    let replies = tokio::time::timeout(Duration::from_secs(4), replies)
        .await
        .unwrap();
    for (route, member, _, _) in &replies {
        assert_eq!(*member, StatusCode::OK, "{route} on the lagging instance");
    }
    let retry = attempts.try_recv().unwrap();
    for (route, _, (hidden_at, hidden), (missing_at, missing)) in replies {
        assert!(hidden_at >= retry && missing_at >= retry, "{route}");
        assert_eq!(hidden.0, StatusCode::NOT_FOUND, "{route}");
        assert_eq!(hidden, missing, "{route}");
    }
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn a_knot_that_keeps_refusing_stops_delaying_misses_after_the_notice_window() {
    let model = Model::unbootstrapped().await;
    model.empty_startup_recall().await;
    let (attempt, mut attempts) = mpsc::unbounded_channel();
    Mock::given(wiremock::matchers::path(
        "/xrpc/org.tangled.space.listSpaces",
    ))
    .respond_with(move |_: &wiremock::Request| {
        attempt.send(Instant::now()).unwrap();
        ResponseTemplate::new(429).insert_header("retry-after", "1")
    })
    .with_priority(1)
    .mount(&model.knot_server)
    .await;
    let Bobbin {
        world,
        worker,
        notices,
        ..
    } = model.bobbin;
    let clock = &model.clock;
    let stop = tokio_util::sync::CancellationToken::new();
    let _stop_on_panic = stop.clone().drop_guard();
    let worker = worker.with_entropy(Arc::new(bobbin_runtime::SeededEntropy::new(1)));
    let task = worker.spawn(stop.clone());
    let expiry = clock.now_instant() + Duration::from_secs(10);
    let repo = bobbin_testkit::did(PRIVATE);
    notices.send(SpaceNotice::LeaseGranted(vec![repo])).unwrap();
    tokio::time::timeout(Duration::from_secs(5), attempts.recv())
        .await
        .unwrap()
        .unwrap();
    let near_expiry = expiry - Duration::from_secs(1);
    clock.offset_micros.fetch_add(
        near_expiry
            .saturating_duration_since(clock.now_instant())
            .as_micros() as u64,
        std::sync::atomic::Ordering::SeqCst,
    );

    let route = "org.tangled.temp.repo.getRepoView";
    let absent = format!("owner={OWNER}&name=not-a-repo");
    let miss = || world.get(route, &absent, Some(&world.stranger));
    let refused = tokio::time::timeout(Duration::from_secs(2), miss())
        .await
        .expect("an outstanding miss should wake when the notice window ends");
    assert!(clock.now_instant() >= expiry);
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    let refused = tokio::time::timeout(Duration::from_millis(500), miss())
        .await
        .expect("a later miss should not wait on an expired notice");
    assert_eq!(refused.status(), StatusCode::NOT_FOUND);
    let expired_at = Instant::now();
    tokio::time::timeout(Duration::from_secs(6), async {
        while attempts.recv().await.unwrap() < expired_at {}
    })
    .await
    .expect("the worker should keep retrying after the notice window ends");
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn private_repo_views_wait_for_the_snapshot_and_retry_before_the_tick() {
    let model = Model::unbootstrapped().await;
    let mut attempts = model
        .rate_limit_once("/xrpc/com.atproto.sync.getRepo", "3")
        .await;
    let Model {
        knot,
        knot_server,
        bobbin,
        clock,
        pocket: _pocket,
        ..
    } = model;
    let roster_reads = AtomicU64::new(0);
    let (refusal, mut refused) = mpsc::unbounded_channel();
    let roster_knot = Arc::clone(&knot);
    Mock::given(wiremock::matchers::path(
        "/xrpc/com.atproto.repo.listRecords",
    ))
    .and(wiremock::matchers::query_param("collection", COLLABORATOR))
    .respond_with(move |request: &wiremock::Request| {
        if roster_reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 1 {
            refusal.send(Instant::now()).unwrap();
            ResponseTemplate::new(429).insert_header("retry-after", "3")
        } else {
            roster_knot.lock().unwrap().answer(request, clock.secs())
        }
    })
    .with_priority(1)
    .mount(&knot_server)
    .await;

    let Bobbin {
        world,
        worker,
        index,
        notices,
        ..
    } = bobbin;
    let repo = bobbin_testkit::did(PRIVATE);
    let owner = bobbin_testkit::did(OWNER);
    let stop = tokio_util::sync::CancellationToken::new();
    let _stop_on_panic = stop.clone().drop_guard();
    let task = worker.spawn(stop.clone());
    let first = tokio::time::timeout(Duration::from_secs(10), attempts.recv())
        .await
        .unwrap()
        .unwrap();
    let query = format!("owner={OWNER}&name=shell-cove");
    let absent = format!("owner={OWNER}&name=not-a-repo");
    let routes = [
        ("org.tangled.temp.repo.getRepoView", "/repo/git"),
        ("org.tangled.temp.repo.getRepoByName", "/git"),
    ];
    let strangers_see_absence = || async {
        for (route, _) in routes {
            let hidden = snapshot(
                world.get(route, &query, Some(&world.stranger)).await,
                PRIVATE,
            )
            .await;
            let missing = snapshot(
                world.get(route, &absent, Some(&world.stranger)).await,
                UNKNOWN,
            )
            .await;
            assert_eq!(hidden, missing, "{route}");
        }
    };
    strangers_see_absence().await;
    for (route, _) in routes {
        let answer = snapshot(world.get(route, &query, Some(&world.owner)).await, PRIVATE).await;
        assert!(told_updating(&answer), "{route}: {answer:?}");
        assert!(
            answer
                .1
                .iter()
                .any(|(k, v)| k == "cache-control" && v.contains("no-store"))
        );
    }

    let roster_retry = tokio::time::timeout(Duration::from_secs(10), refused.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(roster_retry - first >= Duration::from_secs(3));
    assert!(knot.lock().unwrap().collaborators.remove(&Who::Helper));
    for (route, _) in routes {
        for viewer in [&world.owner, &world.helper] {
            let answer = snapshot(world.get(route, &query, Some(viewer)).await, PRIVATE).await;
            assert!(told_updating(&answer), "{route}: {answer:?}");
        }
    }
    strangers_see_absence().await;

    wait_for_owner(&index, &repo, &owner)
        .await
        .expect("the bootstrap should retry before the periodic tick");
    let second = attempts.try_recv().unwrap();
    assert!(second - roster_retry >= Duration::from_secs(3));
    let completed_views = || async {
        for (route, git) in routes {
            let answer =
                snapshot(world.get(route, &query, Some(&world.owner)).await, PRIVATE).await;
            assert_eq!(answer.0, StatusCode::OK, "{route}: {answer:?}");
            let body: Value = serde_json::from_str(&answer.2).unwrap();
            assert_eq!(
                body.pointer(&format!("{git}/defaultBranch")),
                Some(&json!("main"))
            );
        }
    };
    completed_views().await;
    strangers_see_absence().await;
    for (route, _) in routes {
        let removed = snapshot(world.get(route, &query, Some(&world.helper)).await, PRIVATE).await;
        let absent = snapshot(
            world.get(route, &absent, Some(&world.helper)).await,
            UNKNOWN,
        )
        .await;
        assert_eq!(removed, absent, "{route}");
    }

    let pulling = Arc::new(tokio::sync::Notify::new());
    let started = Arc::clone(&pulling);
    Mock::given(wiremock::matchers::path(
        "/xrpc/org.tangled.space.listRepoOps",
    ))
    .respond_with(move |_: &wiremock::Request| {
        started.notify_one();
        ResponseTemplate::new(200)
            .set_body_json(json!({"ops": []}))
            .set_delay(Duration::from_secs(1))
    })
    .with_priority(1)
    .mount(&knot_server)
    .await;
    notices.send(SpaceNotice::Changed(vec![repo])).unwrap();
    tokio::time::timeout(Duration::from_secs(10), pulling.notified())
        .await
        .unwrap();
    completed_views().await;
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn private_languages_reach_members_without_entering_the_public_index() {
    let Model {
        knot,
        knot_server,
        bobbin,
        pocket: _pocket,
        ..
    } = Model::unbootstrapped().await;
    knot.lock().unwrap().refs =
        base64::engine::general_purpose::STANDARD.encode(format!("{COMMIT} refs/heads/main\n"));
    let tries = Arc::new(AtomicU64::new(0));
    let attempts = Arc::clone(&tries);
    Mock::given(wiremock::matchers::path(format!("/xrpc/{LIST_LANGUAGES}")))
        .and(wiremock::matchers::query_param("repo", PRIVATE))
        .and(wiremock::matchers::query_param("ref", COMMIT))
        .and(wiremock::matchers::query_param("indexedOnly", "true"))
        .respond_with(move |request: &wiremock::Request| {
            let claims = claims(&mirror_token(request).unwrap());
            assert_eq!(claims["iss"], BOBBIN);
            assert_eq!(claims["aud"], MIRROR);
            assert_eq!(claims["lxm"], LIST_LANGUAGES);
            assert_eq!(claims["repos"], json!([PRIVATE]));
            if attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                ResponseTemplate::new(400).set_body_json(json!({"error": "NotIndexed"}))
            } else {
                ResponseTemplate::new(200).set_body_json(json!({"languages": [
                    {"name": "Nix", "size": 2},
                    {"name": PRIVATE_LANGUAGE, "size": 12},
                    {"name": "Empty", "size": 0}
                ]}))
            }
        })
        .with_priority(1)
        .mount(&knot_server)
        .await;

    let Bobbin {
        world,
        worker,
        languages,
        ..
    } = bobbin;
    let cancel = tokio_util::sync::CancellationToken::new();
    let task = worker.spawn(cancel.clone());
    let query = format!("owner={OWNER}&name=shell-cove");
    let detail = "org.tangled.temp.repo.getRepoView";
    let sizes = json!([{"name": PRIVATE_LANGUAGE, "size": 12}, {"name": "Nix", "size": 2}]);
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let answer = snapshot(
                world.get(detail, &query, Some(&world.helper)).await,
                PRIVATE,
            )
            .await;
            let body: Value = serde_json::from_str(&answer.2).unwrap();
            if body.pointer("/repo/git/languages") == Some(&sizes) {
                assert_eq!(answer.0, StatusCode::OK);
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the member should see the private repo's ranked languages");

    let token = world.minted(&world.helper).await;
    let answer = world
        .enriching(
            LIST_REPOS,
            &format!("subject={OWNER}"),
            &[(VIEWER_HEADER, &token)],
        )
        .await;
    assert_eq!(answer.status(), StatusCode::OK);
    let bytes = to_bytes(answer.into_body(), 1 << 20).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let card = &body["data"][PRIVATE]["org.tangled.repo.manifest:."]["org.tangled.repo.defs#repoViewBasic"];
    assert_eq!(card["primaryLanguage"], json!(PRIVATE_LANGUAGE), "{body}");
    assert_eq!(tries.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert!(languages.get(&Did::new_owned(PRIVATE).unwrap()).is_none());
    assert!(languages.repos_with_primary([PRIVATE_LANGUAGE]).is_empty());

    for viewer in [None, Some(&world.stranger)] {
        for (route, hidden, absent) in [
            (
                detail,
                query.clone(),
                format!("owner={OWNER}&name=not-a-repo"),
            ),
            (
                "org.tangled.search.query",
                format!("repo={PRIVATE}&q=language:{PRIVATE_LANGUAGE}"),
                format!("repo={GONE}&q=language:{PRIVATE_LANGUAGE}"),
            ),
        ] {
            let hidden = snapshot(world.get(route, &hidden, viewer).await, PRIVATE).await;
            let absent = snapshot(world.get(route, &absent, viewer).await, GONE).await;
            assert_eq!(hidden, absent, "{route}");
            assert!(!hidden.2.contains(PRIVATE_LANGUAGE), "{route}");
        }
    }
    cancel.cancel();
    task.await.unwrap();
}
