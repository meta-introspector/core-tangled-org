//! a stateful model of the knot and the mirror: after every step the mirror's real router is
//! asked for each repo as bobbin, and the answer is judged only from what the knot did and
//! which notices reached the mirror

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
const BOBBIN_SEED: u8 = 2;

#[derive(Clone, Debug)]
enum Op {
    /// the knot leases the repo to the mirror, and maybe tells it
    Grant {
        repo: usize,
        secs: u64,
        told: bool,
    },
    /// knots send no notice when a lease renews
    Renew {
        repo: usize,
        secs: u64,
    },
    Push {
        repo: usize,
        told: bool,
    },
    /// a lapse or a delete: the knot stops leasing, and maybe tells the mirror
    Revoke {
        repo: usize,
        told: bool,
    },
    /// the repo goes public; the mirror learns it from its public repos table
    Publish {
        repo: usize,
    },
    Outage(bool),
    /// did docs can't be read
    Plc(bool),
    /// told changes whose notices reach the mirror together, maybe while a tick runs
    Together {
        ops: Vec<Op>,
        tick: bool,
    },
    Advance(u64),
    Tick,
    Restart,
    /// the knot is up and resends every grant and revocation, then two ticks pass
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
        1 => repo.prop_map(|repo| Op::Publish { repo }),
        2 => any::<bool>().prop_map(Op::Outage),
        1 => any::<bool>().prop_map(Op::Plc),
        2 => (proptest::collection::vec(told(), 2..5), any::<bool>())
            .prop_map(|(ops, tick)| Op::Together { ops, tick }),
        3 => prop_oneof![Just(30u64), Just(700), Just(3_700), Just(86_400)].prop_map(Op::Advance),
        3 => Just(Op::Tick),
        2 => Just(Op::Restart),
        1 => Just(Op::Settle),
    ]
}

/// the knot's side of one repo, plus which of its changes reached the mirror
#[derive(Default, Debug)]
struct Truth {
    source: Option<PathBuf>,
    tip: String,
    /// the knot's current lease to the mirror
    lease: Option<u64>,
    /// the latest expiry the knot handed out since this lease began, kept after a revoke
    until: Option<u64>,
    /// a revocation reached the mirror, by notice or by the listing a restart makes
    told_revoked: bool,
    /// a lapse notice that didn't land, which the knot sends again before any later grant
    missed_lapse: bool,
    /// the expiry a take handed the mirror, which it has to keep answering under
    known: Option<u64>,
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
    clock: Arc<TestClock>,
    now: u64,
    truth: Vec<Truth>,
    outage: bool,
    plc_down: bool,
    /// notices held back to reach the mirror together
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
            1 << 20,
        )
        .with_signer(rig.signer.clone(), None)
        .with_proxy(
            vec![ProxiedService {
                did: Did::new_owned(plc("bobbin")).unwrap(),
                lxm: vec![Nsid::new_owned(GET_REF).unwrap()],
            }],
            None,
            None,
        )
        .unwrap()
        .with_private(self.world.layout.clone());
        self.url = serve(knotmirror_xrpc::router(state)).await;
    }

    /// bobbin vouching for a reader of `repo`, which is all the mirror ever sees of a member
    async fn ask(&self, repo: &str) -> Answer {
        let now = EPOCH + self.now;
        let claims = json!({
            "iss": plc("bobbin"),
            "aud": self.world.mirror,
            "lxm": GET_REF,
            "iat": now,
            "exp": now + 60,
            "jti": format!("{:x}", self.jti.fetch_add(1, Ordering::SeqCst)),
            "repos": [repo],
        });
        let key = SigningKey::from_slice(&[BOBBIN_SEED; 32]).unwrap();
        let token = service_jwt::sign(&key, "JWT", &claims);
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
        !truth.told_revoked && truth.until.is_some_and(|until| self.now < until)
    }

    /// a lease the mirror took that the knot still holds and nothing has ended since
    fn must_serve(&self, repo: usize) -> bool {
        let truth = &self.truth[repo];
        !self.plc_down
            && truth.lease.is_some()
            && !truth.told_revoked
            && !truth.published
            && truth.known.is_some_and(|known| self.now < known)
    }

    /// served only while a lease the knot gave is live and no revocation reached the mirror,
    /// and otherwise the same bytes as a repo that never existed; and served whenever it must be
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

    /// after a tick, a copy outlives its lease only while the knot is down, by the grace it gets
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

    /// once the knot has told the mirror everything, the mirror holds exactly what it leases
    async fn check_settled(&self, step: &str) -> TestCaseResult {
        let rows = self.world.db.private_repos().await.unwrap();
        let held: Vec<Did> = rows.iter().map(|row| row.did.clone()).collect();
        let seen = format!("rows {rows:?}, dirs {:?}", self.world.private_dirs());
        for (repo, truth) in self.truth.iter().enumerate() {
            let leased = truth.lease.is_some_and(|until| self.now < until) && !truth.published;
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
        // the server is up while the boot round still waits on the knot
        self.world.knot.hold_listings();
        self.world.worker.start().await;
        self.check("restart, before the boot round").await?;
        self.world.knot.release_listings();
        self.world.worker.settled().await;
        sync_step(&mut self.world).await;
        if !self.outage {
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

    /// what the knot does, and the notices it sends
    async fn change(&mut self, op: &Op) {
        match *op {
            Op::Grant { repo, secs, told } => {
                if self.truth[repo].published {
                    return;
                }
                if self.truth[repo].source.is_none() {
                    let (dir, tip) = source_repo(self.world.sources.path(), NAMES[repo]);
                    self.truth[repo].source = Some(dir);
                    self.truth[repo].tip = tip;
                }
                let until = self.now + secs;
                let fresh = self.truth[repo].lease.is_none();
                // the mirror holds no row for the repo, so the notice makes it take the lease
                let taken = fresh
                    && (self.truth[repo].told_revoked || self.truth[repo].until.is_none())
                    && told
                    && !self.outage
                    && !self.plc_down;
                let until = match fresh {
                    true => until,
                    false => until.max(self.truth[repo].lease.unwrap()),
                };
                self.knot_lease(repo, until);
                let truth = &mut self.truth[repo];
                // a revocation the mirror never heard leaves the older lease standing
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
            _ => unreachable!("{op:?} isn't a knot change"),
        }
    }

    async fn apply(&mut self, op: &Op) -> TestCaseResult {
        let step = format!("{op:?} at {}", self.now);
        match *op {
            Op::Grant { .. } | Op::Renew { .. } | Op::Push { .. } | Op::Revoke { .. } | Op::Publish { .. } => {
                self.change(op).await
            }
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
                // a sync that was running when its repo was dropped and taken again holds the
                // retake back until the next pass
                self.world.synced().await;
                self.check(&step).await?;
                if tick {
                    return self.check_retention(&step);
                }
                return Ok(());
            }
            Op::Outage(down) => self.set_outage(down),
            Op::Plc(down) => self.set_plc(down),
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
                // all at once, so a take can land while another run lists the knot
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
                    truth.known = truth.lease.filter(|_| !truth.published);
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
        clock,
        now: 0,
        truth: NAMES.iter().map(|_| Truth::default()).collect(),
        outage: false,
        plc_down: false,
        told: None,
        url: String::new(),
        public: tempfile::tempdir().unwrap(),
        jti: AtomicU64::new(1),
    };
    model.serve_mirror().await;
    for op in ops.iter().chain([&Op::Settle]) {
        model.apply(op).await?;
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
