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

use super::*;

const GET_REPO: &str = "org.tangled.repo.getRepoByRepoDid";
const RESOLVE: &str = "org.tangled.temp.identity.resolveActor";
const MANIFEST: &str = "org.tangled.repo.manifest";
const COLLABORATOR: &str = "org.tangled.graph.collaborator";
const TICKET: &str = "org.tangled.track.ticket";
// plc still knows a deleted repo's did. same length as PRIVATE so the bodies can be compared
const GONE: &str = "did:plc:gone";
const KNOT_DID: &str = "did:web:knot.example";
const POCKET_DID: &str = "did:web:pocket.example";
// the shortest lease a knot grants, so a case can outlive one
const LEASE: u64 = 86_400;
// what bobbin promises for a write whose notice got lost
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

/// whether the knot's notice about a change reaches bobbin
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
    /// the knot bans an account. a collaborator is removed everywhere, an owner's repos stay as
    /// they are on the knot
    Ban(Who, Heard),
    Transfer(Who, Heard),
    Write(Heard),
    /// the knot ends bobbin's lease, as when the repo stops listing it as an indexer
    Lapse(Heard),
    Renew(Heard),
    Delete(Heard),
    Publish(Heard),
    KnotDown(bool),
    SlingshotDown(bool),
    Process,
    Tick,
    Advance(u64),
    Restart,
    Check,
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

/// a moment of the knot, as far as who may read the repo goes
#[derive(Clone, Debug)]
struct Version {
    at: u64,
    live: bool,
    members: BTreeSet<&'static str>,
}

struct Op {
    n: u64,
    action: &'static str,
    collection: &'static str,
    rkey: String,
}

/// the knot, pocket and hydrant in one. the oracle reads only this
struct Knot {
    owner: Who,
    collaborators: BTreeSet<Who>,
    declared: BTreeSet<Who>,
    tickets: u64,
    log: Vec<Op>,
    rev: u64,
    expires: u64,
    lapsed: bool,
    deleted: bool,
    published: bool,
    down: bool,
    origin: String,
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

    /// what the knot tells indexers about its latest commit
    fn members_changed(&self) -> Notice {
        let rev = Tid::new(tid(self.rev)).unwrap();
        Box::new(move |spaces| SpaceNotice::Members(spaces, Some(rev)))
    }

    fn log(&mut self, action: &'static str, collection: &'static str, rkey: String) {
        self.rev += 1;
        let n = self.rev;
        self.log.push(Op {
            n,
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
            _ => Vec::new(),
        }
    }

    fn record(collection: &str, rkey: &str, value: Value) -> Value {
        json!({"uri": format!("at://{PRIVATE}/{collection}/{rkey}"), "cid": common::CID, "value": value})
    }

    fn answer(&self, request: &wiremock::Request, now: u64) -> ResponseTemplate {
        let param = |name: &str| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
        };
        let refuse = || ResponseTemplate::new(404).set_body_json(json!({"error": "SpaceNotFound"}));
        if self.down {
            return ResponseTemplate::new(503).set_body_json(json!({"error": "UpstreamFailed"}));
        }
        let listed = self.listed(now);
        let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
        match request.url.path().trim_start_matches("/xrpc/") {
            "com.atproto.repo.describeRepo" => ok(json!({
                "did": PRIVATE,
                "collections": [MANIFEST, COLLABORATOR, TICKET],
                "didDoc": {"service": [{
                    "id": "#tangled_knot", "type": "TangledKnot", "serviceEndpoint": self.origin,
                }]},
            })),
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
                ok(json!({ "spaces": spaces }))
            }
            "org.tangled.temp.repo.listPrivateRepos" => {
                let spaces: Vec<_> = listed
                    .then(|| json!({"uri": PRIVATE}))
                    .into_iter()
                    .collect();
                ok(json!({ "spaces": spaces }))
            }
            _ if !listed => refuse(),
            "com.atproto.sync.getLatestCommit" => {
                ok(json!({"cid": common::CID, "rev": tid(self.rev)}))
            }
            "org.tangled.space.listRepoOps" => {
                let since = param("since").map_or(0, |since| untid(&since));
                let ops: Vec<_> = self
                    .log
                    .iter()
                    .filter(|op| op.n > since)
                    .map(|op| {
                        json!({"rev": tid(op.n), "action": op.action, "collection": op.collection, "rkey": op.rkey})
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

    fn declaration(&self, request: &wiremock::Request) -> ResponseTemplate {
        let asked = request
            .url
            .query_pairs()
            .find(|(key, _)| key == "repo")
            .map(|(_, value)| value.into_owned());
        let declared = self
            .declared
            .iter()
            .find(|who| Some(who.did()) == asked.as_deref());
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
}

impl Clock for ModelClock {
    fn now_unix_micros(&self) -> UnixMicros {
        UnixMicros::new(
            self.inner.now_unix_micros().raw()
                + self.offset_micros.load(std::sync::atomic::Ordering::SeqCst),
        )
    }

    fn now_instant(&self) -> tokio::time::Instant {
        self.inner.now_instant()
    }

    fn sleep(&self, duration: Duration) -> SleepFuture {
        self.inner.sleep(duration)
    }

    fn sleep_until(&self, deadline: tokio::time::Instant) -> SleepFuture {
        self.inner.sleep_until(deadline)
    }
}

struct Bobbin {
    world: World,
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
    /// the oldest version bobbin may still answer from
    oldest: usize,
    granted: u64,
    pending: VecDeque<SpaceNotice>,
    regrant_lost: bool,
    trace: Vec<String>,
}

impl Model {
    async fn start() -> Self {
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
            log: Vec::new(),
            rev: 0,
            expires: now + LEASE,
            lapsed: false,
            deleted: false,
            published: false,
            down: false,
            origin: knot_server.uri(),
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
        let model = Self {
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
            regrant_lost: false,
            trace: Vec::new(),
        };
        model.bobbin.worker.tick().await;
        model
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
        let world = world_with(move |state| state.with_private(reader)).await;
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
        let worker = SyncWorker::new(
            HydrantClient::new(url.clone(), http()).unwrap(),
            Arc::new(proxy),
            Arc::new(signer(BOBBIN, 5, None)),
            Arc::clone(&index),
            Arc::clone(&world.claims),
            Arc::clone(clock) as Arc<dyn Clock>,
            Duration::from_secs(60),
            Scheme::Http,
        )
        .with_pocket(
            http(),
            Url::parse(&pocket.uri()).unwrap(),
            Did::new_owned(POCKET_DID).unwrap(),
        )
        .with_mirror(
            Arc::new(mirror),
            Did::new_owned(MIRROR).unwrap(),
            Arc::new(NotifyRegistration::new(
                Url::parse("https://bobbin.example").unwrap(),
                &OsEntropy,
            )),
        )
        .unwrap();
        let notices = worker.notices();
        Bobbin {
            world,
            index,
            worker,
            notices,
        }
    }

    fn now(&self) -> u64 {
        self.clock.secs()
    }

    /// a change on the knot, told to bobbin or not
    fn change(&mut self, heard: Heard, notice: Notice) {
        let version = {
            let knot = self.knot.lock().unwrap();
            Version {
                at: self.clock.secs(),
                live: knot.live(),
                members: knot.members(),
            }
        };
        self.versions.push(version);
        if heard == Heard::Now {
            let notice = notice(vec![Did::new_owned(PRIVATE).unwrap()]);
            self.oldest = self.versions.len() - 1;
            let _ = self.bobbin.notices.send(notice.clone());
            self.pending.push_back(notice);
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
                    self.bobbin.worker.handle(notice).await;
                }
            }
            Step::Tick => {
                let down = self.knot.lock().unwrap().down;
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
                self.regrant_lost = false;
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
            _ => self.change_knot(step),
        }
    }

    fn change_knot(&mut self, step: &Step) {
        let now = self.now();
        let mut knot = self.knot.lock().unwrap();
        let ended = knot.deleted || knot.published;
        let change: Option<(Heard, Notice)> = match *step {
            Step::Add(who, heard)
                if !ended && who != knot.owner && knot.collaborators.insert(who) =>
            {
                knot.log("create", COLLABORATOR, who.did().to_owned());
                Some((heard, knot.members_changed()))
            }
            Step::Remove(who, heard) | Step::Ban(who, heard)
                if !ended && knot.collaborators.remove(&who) =>
            {
                knot.log("delete", COLLABORATOR, who.did().to_owned());
                Some((heard, knot.members_changed()))
            }
            Step::Lapse(heard) if !ended && !knot.lapsed => {
                knot.lapsed = true;
                Some((heard, Box::new(SpaceNotice::Gone)))
            }
            Step::Transfer(to, heard) if !ended && to != knot.owner => {
                knot.owner = to;
                knot.declared.insert(to);
                if knot.collaborators.remove(&to) {
                    knot.log("delete", COLLABORATOR, to.did().to_owned());
                }
                knot.log("update", MANIFEST, "self".to_owned());
                Some((heard, knot.members_changed()))
            }
            Step::Write(heard) if !ended => {
                knot.tickets += 1;
                let rkey = format!("t{}", knot.tickets);
                knot.log("create", TICKET, rkey);
                Some((heard, Box::new(SpaceNotice::Changed)))
            }
            Step::Renew(heard) if !ended => {
                let was_listed = knot.listed(now);
                knot.lapsed = false;
                knot.expires = now + LEASE;
                self.granted = knot.expires;
                // a renewal never reaches us, a lease granted again is announced
                if was_listed {
                    None
                } else {
                    self.regrant_lost = heard == Heard::Never;
                    Some((heard, Box::new(SpaceNotice::Changed)))
                }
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

    /// who may read now: someone who was a member at a version bobbin may still answer from,
    /// and never past a lease the knot granted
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
    }

    async fn check_routes(&self) {
        if self.published() {
            return;
        }
        let w = &self.bobbin.world;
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
            let signer = who.map(|who| who.signer(w));
            let label = format!("{who:?} reads={reads}\n{}", self.trail());

            let repo = w.get(GET_REPO, &format!("repoDid={PRIVATE}"), signer).await;
            if reads {
                assert_eq!(repo.status(), StatusCode::OK, "getRepo {label}");
                assert_eq!(
                    repo.headers()["cache-control"],
                    "no-store",
                    "getRepo {label}"
                );
            } else {
                let missing = w.get(GET_REPO, &format!("repoDid={UNKNOWN}"), signer).await;
                assert_eq!(
                    snapshot(repo, PRIVATE).await,
                    snapshot(missing, UNKNOWN).await,
                    "getRepo {label}"
                );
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
                // both orders, so neither answer leans on what the other left cached
                let gone_first = resolve(GONE).await;
                let hidden = resolve(PRIVATE).await;
                let gone_after = resolve(GONE).await;
                assert_eq!(hidden, gone_first, "resolveActor {label}");
                assert_eq!(hidden, gone_after, "resolveActor {label}");
            }

            let manifest = format!("at://{PRIVATE}/{MANIFEST}/self");
            for subject in Who::ALL {
                let listed = w
                    .get(LIST_REPOS, &format!("subject={}", subject.did()), signer)
                    .await;
                let body = to_bytes(listed.into_body(), 1 << 20).await.unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap();
                let shown = body["items"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item["uri"] == manifest));
                assert!(!shown || reads, "listRepos {subject:?} {label}");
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
                let missing = w
                    .post(
                        MERGE,
                        "",
                        &merge_of(UNKNOWN, UNKNOWN),
                        Some(&pusher(UNKNOWN)),
                    )
                    .await;
                assert_eq!(
                    snapshot(merge, PRIVATE).await,
                    snapshot(missing, UNKNOWN).await,
                    "merge {label}"
                );
            }
        }
    }

    /// once the knot answers again, every notice is handled and a lost one is due, bobbin agrees
    /// with the knot
    async fn settle(&mut self) {
        for step in [
            Step::KnotDown(false),
            Step::SlingshotDown(false),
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
        if listed && !self.regrant_lost {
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
