//! after every step, the mirror's real router is asked for each repo as bobbin.
//! the expected answer comes from what the knot did and which notices reached the mirror.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use axum::http::StatusCode;
use jacquard_axum::service_auth::ServiceAuthConfig;
use jacquard_common::types::nsid::Nsid;
use k256::ecdsa::SigningKey;
use knotmirror_types::ProxiedService;
use proptest::prelude::*;
use proptest::test_runner::TestCaseResult;
use tokio::time::timeout;

use super::recovery::{EPOCH, GRACE_SECS, TestClock, at, dispatch_notice, notice, sync_step, tick};
use super::*;

const NAMES: [&str; 2] = ["reef", "kelp"];
const GET_REF: &str = "org.tangled.temp.git.getRef";
const GET_ARCHIVE: &str = "org.tangled.temp.git.getArchive";
const BOBBIN_SEED: u8 = 2;

/// random bytes git can't pack down. 2 mib is more than the buffers between mirror and bobbin,
/// or a revoke would find the whole archive already read.
fn noise(dir: &Path) -> String {
    static NOISE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let noise = NOISE.get_or_init(|| {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        (0..2 << 20)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect()
    });
    std::fs::write(dir.join("noise.bin"), noise).unwrap();
    git(dir, &["add", "."]);
    commit(dir)
}

#[derive(Clone, Debug)]
enum Op {
    Grant {
        repo: usize,
        secs: u64,
        told: bool,
    },
    /// renewing sends no notice. the mirror keeps the old expiry until it syncs
    Renew {
        repo: usize,
        secs: u64,
    },
    Push {
        repo: usize,
        told: bool,
    },
    Revoke {
        repo: usize,
        told: bool,
    },
    /// going public sends no notice, the refs go straight into the public repos table
    Publish {
        repo: usize,
    },
    /// the did doc moves the repo to the other knot, or back. while it's away the old knot
    /// keeps listing and leasing the repo, and the mirror only picks up leases from the doc's knot
    Move {
        repo: usize,
    },
    Outage(bool),
    /// every page says there's another one. the mirror only reads up to its page limit
    Endless(bool),
    Plc(bool),
    /// the knot lists fine but every pack fetch gets a 500
    Packs(bool),
    /// the notices for these changes reach the mirror in one batch
    Together {
        ops: Vec<Op>,
        tick: bool,
    },
    /// bobbin reads the first chunk of an archive and leaves the stream open
    Read {
        repo: usize,
    },
    Advance(u64),
    Tick,
    Restart,
    /// the knot is back and resends notices for live leases and missed lapses.
    /// two sync and tick rounds come after
    Settle,
}

fn told() -> impl Strategy<Value = Op> {
    let repo = 0..NAMES.len();
    let secs = prop_oneof![Just(300u64), Just(3_600), Just(3 * 86_400)];
    prop_oneof![
        (repo.clone(), secs).prop_map(|(repo, secs)| Op::Grant {
            repo,
            secs,
            told: true
        }),
        repo.clone().prop_map(|repo| Op::Push { repo, told: true }),
        repo.prop_map(|repo| Op::Revoke { repo, told: true }),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let repo = 0..NAMES.len();
    let secs = prop_oneof![Just(300u64), Just(3_600), Just(3 * 86_400)];
    prop_oneof![
        3 => (repo.clone(), secs.clone(), any::<bool>())
            .prop_map(|(repo, secs, told)| Op::Grant { repo, secs, told }),
        1 => (repo.clone(), secs).prop_map(|(repo, secs)| Op::Renew { repo, secs }),
        2 => (repo.clone(), any::<bool>()).prop_map(|(repo, told)| Op::Push { repo, told }),
        2 => (repo.clone(), any::<bool>()).prop_map(|(repo, told)| Op::Revoke { repo, told }),
        1 => repo.clone().prop_map(|repo| Op::Publish { repo }),
        3 => repo.prop_map(|repo| Op::Move { repo }),
        2 => any::<bool>().prop_map(Op::Outage),
        1 => any::<bool>().prop_map(Op::Plc),
        2 => any::<bool>().prop_map(Op::Endless),
        1 => any::<bool>().prop_map(Op::Packs),
        8 => (0..NAMES.len()).prop_map(|repo| Op::Read { repo }),
        2 => (proptest::collection::vec(told(), 2..5), any::<bool>())
            .prop_map(|(ops, tick)| Op::Together { ops, tick }),
        3 => prop_oneof![Just(30u64), Just(700), Just(3_700), Just(86_400)].prop_map(Op::Advance),
        4 => Just(Op::Tick),
        2 => Just(Op::Restart),
        1 => Just(Op::Settle),
    ]
}

#[derive(Default, Debug)]
struct Truth {
    source: Option<PathBuf>,
    tip: String,
    lease: Option<u64>,
    /// the latest expiry the knot handed out. a revoke leaves it alone, and only a grant
    /// after a revoke the mirror heard resets it
    until: Option<u64>,
    /// the mirror heard of the revoke, from a notice or from a restart's listing
    told_revoked: bool,
    /// a lapse the mirror never heard of. the knot sends it again on settle
    missed_lapse: bool,
    /// the expiry the mirror holds a lease under, and must keep serving until then
    known: Option<u64>,
    /// the did doc moved the repo away, and the mirror may serve until the expiry it had then
    moved: Option<Option<u64>>,
    published: bool,
}

#[derive(Debug, PartialEq)]
struct Answer {
    status: StatusCode,
    headers: BTreeMap<String, String>,
    body: String,
}

struct Model {
    world: World,
    router: axum::Router,
    reading: BTreeMap<usize, axum::body::BodyDataStream>,
    clock: Arc<TestClock>,
    now: u64,
    truth: Vec<Truth>,
    outage: bool,
    endless: bool,
    plc_down: bool,
    packs_fail: bool,
    told: Option<Vec<PrivateNotice>>,
    url: String,
    public: tempfile::TempDir,
    jti: AtomicU64,
}

impl Model {
    fn did(&self, repo: usize) -> Did {
        did(NAMES[repo])
    }

    async fn serve_mirror(&mut self) {
        let rig = &self.world.rig;
        let state = knotmirror_xrpc::AppState::new(
            rig.db.clone(),
            Arc::new(self.public.path().to_owned()),
            rig.http.clone(),
            ServiceAuthConfig::new(
                Did::new_owned(self.world.mirror.as_str()).unwrap(),
                rig.directory.clone(),
            )
            .disable_replay_protection(),
            rig.policy,
            rig.clock.clone(),
            None,
            1 << 20,
            8 << 20,
        )
        .with_signer(rig.signer.clone(), None)
        .with_proxy(
            vec![ProxiedService {
                did: Did::new_owned(plc("bobbin")).unwrap(),
                lxm: [GET_REF, GET_ARCHIVE]
                    .map(|lxm| Nsid::new_owned(lxm).unwrap())
                    .to_vec(),
            }],
            None,
            None,
        )
        .unwrap()
        .with_private(self.world.layout.clone());
        self.router = knotmirror_xrpc::router(state);
        self.url = serve(self.router.clone()).await;
        self.reading.clear();
    }

    fn token(&self, repo: &str, lxm: &str) -> String {
        let now = EPOCH + self.now;
        let claims = json!({
            "iss": plc("bobbin"),
            "aud": self.world.mirror,
            "lxm": lxm,
            "iat": now,
            "exp": now + 60,
            "jti": format!("{:x}", self.jti.fetch_add(1, Ordering::SeqCst)),
            "repos": [repo],
        });
        let key = SigningKey::from_slice(&[BOBBIN_SEED; 32]).unwrap();
        service_jwt::sign(&key, "JWT", &claims)
    }

    /// asks as bobbin. the mirror never sees the reader, only bobbin's token
    async fn ask(&self, repo: &str) -> Answer {
        let token = self.token(repo, GET_REF);
        let url = reqwest::Url::parse_with_params(
            &format!("{}/xrpc/{GET_REF}", self.url),
            [("repo", repo), ("ref", "refs/heads/main")],
        )
        .unwrap();
        let response = reqwest::Client::new()
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        Answer {
            status: response.status(),
            headers: response
                .headers()
                .iter()
                .filter(|(name, _)| *name != "date")
                .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned()))
                .collect(),
            body: response.text().await.unwrap(),
        }
    }

    fn files(&self, repo: usize) -> bool {
        self.world.private_dirs().contains(&plc(NAMES[repo]))
    }

    fn may_serve(&self, repo: usize) -> bool {
        let truth = &self.truth[repo];
        let until = match truth.moved {
            Some(until) => until,
            None => truth.until,
        };
        !truth.told_revoked && until.is_some_and(|until| self.now < until)
    }

    /// the knot still holds the lease the mirror picked up, nothing ended it, and plc is up
    fn must_serve(&self, repo: usize) -> bool {
        let truth = &self.truth[repo];
        !self.plc_down
            && truth.lease.is_some()
            && !truth.told_revoked
            && !truth.published
            && truth.known.is_some_and(|known| self.now < known)
    }

    /// a refused repo has to answer like a made-up one, once its did is swapped out of the body
    async fn check(&self, step: &str) -> TestCaseResult {
        let never = plc("nobody");
        let missing = self.ask(&never).await;
        prop_assert!(
            !missing.status.is_success(),
            "{step}: a made-up repo was served"
        );
        for repo in 0..NAMES.len() {
            let did = plc(NAMES[repo]);
            let answer = self.ask(&did).await;
            if answer.status.is_success() {
                prop_assert!(
                    self.may_serve(repo),
                    "{step}: {} served at {} past what the knot allows: {:?}",
                    NAMES[repo],
                    self.now,
                    self.truth[repo]
                );
                prop_assert_eq!(
                    answer.headers.get("cache-control").map(String::as_str),
                    Some("no-store"),
                    "{}: a private answer can be cached",
                    step
                );
            } else {
                prop_assert!(
                    !self.must_serve(repo),
                    "{step}: {} refused at {} while the mirror holds its live lease: {:?} {:?}",
                    NAMES[repo],
                    self.now,
                    answer,
                    self.truth[repo]
                );
                let answer = Answer {
                    body: answer.body.replace(&did, &never),
                    ..answer
                };
                prop_assert_eq!(
                    &answer,
                    &missing,
                    "{}: {} differs from missing",
                    step,
                    NAMES[repo]
                );
            }
            if self.truth[repo].told_revoked {
                prop_assert!(
                    !self.files(repo),
                    "{step}: {} kept its copy after the mirror was told it's gone",
                    NAMES[repo]
                );
            }
        }
        Ok(())
    }

    /// a stream the mirror can't serve anymore has to error before it ends.
    /// going public is the exception because it revokes nothing
    async fn check_reading(&mut self, step: &str) -> TestCaseResult {
        let ended: Vec<usize> = self
            .reading
            .keys()
            .copied()
            .filter(|&repo| !self.may_serve(repo) && !self.truth[repo].published)
            .collect();
        for repo in ended {
            let mut body = self.reading.remove(&repo).unwrap();
            let cut = timeout(Duration::from_secs(20), async {
                while let Some(chunk) = body.next().await {
                    if chunk.is_err() {
                        return true;
                    }
                }
                false
            })
            .await;
            prop_assert_eq!(
                cut,
                Ok(true),
                "{}: {} streamed on past what the knot allows: {:?}",
                step,
                NAMES[repo],
                self.truth[repo]
            );
        }
        Ok(())
    }

    async fn start_reading(&mut self, step: &str, repo: usize) -> TestCaseResult {
        use tower::ServiceExt as _;
        let did = plc(NAMES[repo]);
        let request = axum::http::Request::get(format!(
            "/xrpc/{GET_ARCHIVE}?repo={did}&ref=main&prefix=model"
        ))
        .header(
            "authorization",
            format!("Bearer {}", self.token(&did, GET_ARCHIVE)),
        )
        .body(axum::body::Body::empty())
        .unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        if !response.status().is_success() {
            let status = response.status();
            let body = axum::body::to_bytes(response.into_body(), 1 << 16).await;
            prop_assert!(
                !self.must_serve(repo),
                "{step}: {} archive refused while the mirror holds its live lease: {status} {body:?}",
                NAMES[repo],
            );
            return Ok(());
        }
        prop_assert!(
            self.may_serve(repo),
            "{step}: {} archive served",
            NAMES[repo]
        );
        let mut body = response.into_body().into_data_stream();
        let first = timeout(Duration::from_secs(20), body.next()).await;
        prop_assert!(
            matches!(first, Ok(Some(Ok(_)))),
            "{step}: {} archive never started",
            NAMES[repo]
        );
        self.reading.entry(repo).or_insert(body);
        Ok(())
    }

    /// after a tick, a copy outlives its lease only by the grace, and only if the knot is down
    fn check_retention(&self, step: &str) -> TestCaseResult {
        let grace = if self.outage { GRACE_SECS } else { 0 };
        for (repo, truth) in self.truth.iter().enumerate() {
            if self.files(repo) {
                prop_assert!(
                    truth.until.is_some_and(|until| self.now < until + grace),
                    "{step}: {} kept past its lease and grace at {}: {:?}",
                    NAMES[repo],
                    self.now,
                    truth
                );
                prop_assert!(
                    !truth.published,
                    "{step}: {} kept a private copy after a tick saw it published",
                    NAMES[repo]
                );
            }
        }
        Ok(())
    }

    /// after settle, the answer, the copy on disk and the db row all agree with the lease
    async fn check_settled(&self, step: &str) -> TestCaseResult {
        let rows = self.world.db.private_repos().await.unwrap();
        let held: Vec<Did> = rows.iter().map(|row| row.did.clone()).collect();
        let seen = format!("rows {rows:?}, dirs {:?}", self.world.private_dirs());
        for (repo, truth) in self.truth.iter().enumerate() {
            let leased = truth.lease.is_some_and(|until| self.now < until)
                && !truth.published
                && truth.moved.is_none();
            let answer = self.ask(&plc(NAMES[repo])).await;
            prop_assert_eq!(
                answer.status.is_success(),
                leased,
                "{}: {} answered {:?} while the knot leases it {}; {}",
                step,
                NAMES[repo],
                answer,
                leased,
                seen
            );
            if leased {
                prop_assert!(
                    answer.body.contains(&truth.tip),
                    "{step}: {} serves a stale tip: {}",
                    NAMES[repo],
                    answer.body
                );
            }
            prop_assert_eq!(
                self.files(repo),
                leased,
                "{}: {} copy on disk",
                step,
                NAMES[repo]
            );
            prop_assert_eq!(
                held.contains(&self.did(repo)),
                leased,
                "{}: {} held row",
                step,
                NAMES[repo]
            );
        }
        Ok(())
    }

    fn knot_lease(&self, repo: usize, until: u64) {
        let name = plc(NAMES[repo]);
        let expires_at = Some(at(until).to_rfc3339());
        match self.truth[repo].lease {
            Some(_) => self
                .world
                .knot
                .edit(&name, |entry| entry.expires_at = expires_at),
            None => self.world.knot.lease(
                &name,
                self.truth[repo].source.as_deref().unwrap(),
                expires_at.as_deref(),
            ),
        }
    }

    fn set_outage(&mut self, down: bool) {
        self.outage = down;
        self.world.knot.state.listing_outage.set(down);
        self.world
            .knot
            .state
            .fails_packs
            .store(down, Ordering::SeqCst);
    }

    async fn restart(&mut self) -> TestCaseResult {
        self.world.worker.settled().await;
        self.world.worker.idle().await;
        let layout = PrivateLayout::new(self.world.layout.root().to_owned());
        let (mut worker, notices) = self.world.rig.worker(layout.clone());
        worker.poll_interval = Duration::ZERO;
        self.world.worker = worker;
        self.world.notices = notices;
        self.world.layout = layout;
        self.serve_mirror().await;
        // the check runs while the boot round still waits on the knot
        self.world.knot.hold_listings();
        self.world.worker.start().await;
        self.check("restart, before the boot round").await?;
        self.world.knot.release_listings();
        self.world.worker.settled().await;
        sync_step(&mut self.world).await;
        // a failed or endless listing can't show that a repo was revoked, and neither can one
        // whose knot plc can't vouch for
        if !self.outage && !self.endless && !self.plc_down {
            for truth in &mut self.truth {
                truth.told_revoked |= truth.lease.is_none() && truth.until.is_some();
            }
        }
        Ok(())
    }

    async fn tell(&mut self, change: PrivateNotice) {
        match &mut self.told {
            Some(told) => told.push(change),
            None => notice(&mut self.world, change).await,
        }
    }

    fn set_plc(&mut self, down: bool) {
        self.plc_down = down;
        self.world.plc_outage.set(down);
    }

    fn set_packs(&mut self, fail: bool) {
        self.packs_fail = fail;
        self.world
            .knot
            .state
            .fails_packs
            .store(fail, Ordering::SeqCst);
    }

    async fn change(&mut self, op: &Op) {
        match *op {
            Op::Grant { repo, secs, told } => {
                if self.truth[repo].published {
                    return;
                }
                if self.truth[repo].source.is_none() {
                    let (dir, _) = source_repo(self.world.sources.path(), NAMES[repo]);
                    self.truth[repo].tip = noise(&dir);
                    self.truth[repo].source = Some(dir);
                }
                let until = self.now + secs;
                let fresh = self.truth[repo].lease.is_none();
                // the mirror keeps no row after a told revoke or for a new repo. the notice
                // makes it pick up the lease
                let taken = fresh
                    && (self.truth[repo].told_revoked || self.truth[repo].until.is_none())
                    && told
                    && !self.outage
                    && !self.plc_down
                    && !self.packs_fail
                    && self.truth[repo].moved.is_none();
                let until = match fresh {
                    true => until,
                    false => until.max(self.truth[repo].lease.unwrap()),
                };
                self.knot_lease(repo, until);
                let truth = &mut self.truth[repo];
                // a revoke the mirror never heard of doesn't reset the expiry.
                // the grant can only push it later
                if fresh && truth.told_revoked {
                    truth.told_revoked = false;
                    truth.until = Some(until);
                } else {
                    truth.until = truth.until.max(Some(until));
                }
                truth.lease = Some(until);
                if taken {
                    truth.known = Some(until);
                } else if fresh {
                    truth.known = None;
                }
                if told {
                    self.tell(changed(NAMES[repo])).await;
                }
            }
            Op::Renew { repo, secs } => {
                let Some(lease) = self.truth[repo].lease else {
                    return;
                };
                let until = lease.max(self.now + secs);
                self.knot_lease(repo, until);
                let truth = &mut self.truth[repo];
                truth.lease = Some(until);
                truth.until = truth.until.max(Some(until));
            }
            Op::Push { repo, told } => {
                let Some(source) = self.truth[repo].source.clone() else {
                    return;
                };
                self.truth[repo].tip = commit(&source);
                if told {
                    self.tell(changed(NAMES[repo])).await;
                }
            }
            Op::Revoke { repo, told } => {
                if self.truth[repo].lease.take().is_none() {
                    return;
                }
                self.world.knot.unlease(&plc(NAMES[repo]));
                self.truth[repo].missed_lapse = !told;
                self.truth[repo].known = None;
                if told {
                    self.truth[repo].told_revoked = true;
                    self.tell(gone(NAMES[repo])).await;
                }
            }
            Op::Publish { repo } => {
                if self.truth[repo].lease.take().is_none() || self.truth[repo].published {
                    return;
                }
                self.world.knot.unlease(&plc(NAMES[repo]));
                self.truth[repo].published = true;
                self.truth[repo].known = None;
                self.world
                    .db
                    .upsert_refs(RefsUpsert {
                        did: &self.did(repo),
                        refs_cid: "bafyrefs",
                        refs: &GitRefs {
                            default_branch: "main".into(),
                            refs: Default::default(),
                        },
                    })
                    .await
                    .unwrap();
            }
            Op::Move { repo } => {
                let truth = &mut self.truth[repo];
                let home = match truth.moved.take() {
                    Some(_) => &self.world.knot,
                    None => {
                        truth.moved = Some(truth.until);
                        truth.known = None;
                        &self.world.other_knot
                    }
                };
                self.world.move_to(NAMES[repo], home);
                // the old knot keeps leasing a moved repo, at least three days out
                if self.truth[repo].moved.is_some()
                    && let Some(lease) = self.truth[repo].lease
                {
                    let until = lease.max(self.now + 3 * 86_400);
                    self.knot_lease(repo, until);
                    self.truth[repo].lease = Some(until);
                    self.truth[repo].until = Some(until);
                }
            }
            _ => unreachable!("{op:?} isn't a knot change"),
        }
    }

    async fn apply(&mut self, op: &Op) -> TestCaseResult {
        let step = format!("{op:?} at {}", self.now);
        match *op {
            Op::Grant { .. }
            | Op::Renew { .. }
            | Op::Push { .. }
            | Op::Revoke { .. }
            | Op::Publish { .. }
            | Op::Move { .. } => self.change(op).await,
            Op::Together { ref ops, tick } => {
                self.told = Some(Vec::new());
                for op in ops {
                    self.change(op).await;
                }
                for change in self.told.take().unwrap() {
                    dispatch_notice(&mut self.world, change).await;
                }
                if tick {
                    self.world.worker.advance_tick().await;
                }
                self.world.worker.settled().await;
                sync_step(&mut self.world).await;
                // a sync running across a drop and retake holds the retake until the next pass
                self.world.synced().await;
                self.check(&step).await?;
                if tick {
                    return self.check_retention(&step);
                }
                return Ok(());
            }
            Op::Outage(down) => self.set_outage(down),
            Op::Plc(down) => self.set_plc(down),
            Op::Packs(fail) => self.set_packs(fail),
            Op::Read { repo } => self.start_reading(&step, repo).await?,
            Op::Endless(endless) => {
                self.endless = endless;
                self.world
                    .knot
                    .state
                    .endless
                    .store(endless, Ordering::SeqCst);
            }
            Op::Advance(secs) => {
                self.now += secs;
                self.clock.set(self.now);
            }
            Op::Tick => {
                tick(&mut self.world).await;
                self.check(&step).await?;
                return self.check_retention(&step);
            }
            Op::Restart => self.restart().await?,
            Op::Settle => {
                self.set_outage(false);
                self.set_plc(false);
                self.set_packs(false);
                // all in one burst. a pickup can land while another run is listing the knot
                for repo in 0..NAMES.len() {
                    let truth = &self.truth[repo];
                    let (lapsed, leased) = (
                        truth.missed_lapse && !truth.published,
                        truth.lease.is_some(),
                    );
                    if lapsed {
                        dispatch_notice(&mut self.world, gone(NAMES[repo])).await;
                    }
                    if leased {
                        dispatch_notice(&mut self.world, changed(NAMES[repo])).await;
                    }
                }
                self.world.worker.settled().await;
                for _ in 0..2 {
                    sync_step(&mut self.world).await;
                    tick(&mut self.world).await;
                }
                for truth in &mut self.truth {
                    truth.told_revoked |= truth.lease.is_none() && truth.until.is_some();
                    truth.missed_lapse = false;
                    truth.known = truth
                        .lease
                        .filter(|_| !truth.published && truth.moved.is_none());
                }
                self.check(&step).await?;
                self.check_retention(&step)?;
                return self.check_settled(&step).await;
            }
        }
        self.check(&step).await
    }
}

async fn model_case(notify: bool, ops: Vec<Op>) -> TestCaseResult {
    let clock = Arc::new(TestClock::default());
    let notify = notify.then(|| {
        let endpoint = knotmirror_types::OpsEndpoint::parse("https://mirror.example").unwrap();
        Arc::new(NotifyClient::new(endpoint, &OsEntropy))
    });
    let Some(mut world) = world_at_with_notify(clock.clone(), notify).await else {
        return Ok(());
    };
    *world.hosts.lock().unwrap() = vec![world.knot.host()];
    world.worker.poll_interval = Duration::ZERO;
    world.docs.lock().unwrap().insert(
        plc("bobbin"),
        signer("bobbin", BOBBIN_SEED).1.did_document(),
    );
    world.worker.start().await;
    world.worker.settled().await;
    sync_step(&mut world).await;
    let mut model = Model {
        world,
        router: axum::Router::new(),
        reading: BTreeMap::new(),
        clock,
        now: 0,
        truth: NAMES.iter().map(|_| Truth::default()).collect(),
        outage: false,
        endless: false,
        plc_down: false,
        packs_fail: false,
        told: None,
        url: String::new(),
        public: tempfile::tempdir().unwrap(),
        jti: AtomicU64::new(1),
    };
    model.serve_mirror().await;
    for op in ops.iter().chain([&Op::Settle]) {
        model.apply(op).await?;
        model.check_reading(&format!("{op:?}")).await?;
    }
    Ok(())
}

fn run_model(notify: bool, ops: Vec<Op>) -> TestCaseResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            timeout(Duration::from_secs(300), model_case(notify, ops))
                .await
                .expect("model case stuck")
        })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(16),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn the_mirror_serves_only_what_the_knot_leases_it(
        notify in any::<bool>(),
        ops in proptest::collection::vec(op(), 1..24),
    ) {
        run_model(notify, ops)?;
    }
}

/// random cases only sometimes reach a stream that outlives its lease. this pins that path
#[test]
fn a_revoke_ends_a_stream_bobbin_started() {
    use Op::*;
    let ops = vec![
        Grant {
            repo: 0,
            secs: 300,
            told: true,
        },
        Read { repo: 0 },
        Revoke {
            repo: 0,
            told: true,
        },
    ];
    run_model(false, ops).unwrap();
}

/// a restart while plc is down can't list the knot, so a revoke nobody sent waits for plc
#[test]
fn a_restart_without_plc_keeps_a_revoke_it_could_not_hear() {
    use Op::*;
    let ops = vec![
        Together {
            ops: vec![
                Grant {
                    repo: 1,
                    secs: 300,
                    told: true,
                },
                Grant {
                    repo: 0,
                    secs: 300,
                    told: true,
                },
            ],
            tick: false,
        },
        Plc(true),
        Revoke {
            repo: 0,
            told: false,
        },
        Restart,
    ];
    run_model(false, ops).unwrap();
}
