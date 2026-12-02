use std::sync::atomic::AtomicU64;
use std::time::Duration;

use bobbin_runtime::{SleepFuture, UnixMicros};
use proptest::prelude::*;
use proptest::test_runner::TestCaseResult;
use tokio::time::{Instant, timeout};

use super::*;

pub(super) const EPOCH: u64 = 1_800_000_000;
pub(super) const GRACE_SECS: u64 = 3_600;

#[derive(Default)]
pub(super) struct TestClock {
    elapsed_secs: AtomicU64,
    instant_offset_secs: AtomicU64,
    monotonic: SystemClock,
}

impl TestClock {
    pub(super) fn set(&self, elapsed: u64) {
        self.elapsed_secs.store(elapsed, Ordering::SeqCst);
    }

    pub(super) fn advance_monotonic(&self, seconds: u64) {
        self.instant_offset_secs
            .fetch_add(seconds, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now_unix_micros(&self) -> UnixMicros {
        UnixMicros::new((EPOCH + self.elapsed_secs.load(Ordering::SeqCst)) * 1_000_000)
    }

    fn now_instant(&self) -> Instant {
        self.monotonic.now_instant()
            + Duration::from_secs(self.instant_offset_secs.load(Ordering::SeqCst))
    }

    fn sleep(&self, duration: Duration) -> SleepFuture {
        self.monotonic.sleep(duration)
    }

    fn sleep_until(&self, deadline: Instant) -> SleepFuture {
        self.sleep(deadline.saturating_duration_since(self.now_instant()))
    }
}

pub(super) fn at(seconds: u64) -> DateTime<Utc> {
    DateTime::from_timestamp((EPOCH + seconds) as i64, 0).unwrap()
}

pub(super) async fn sync_step(world: &mut World) {
    world.worker.step_once().await;
    world.worker.idle().await;
}

pub(super) async fn tick(world: &mut World) {
    world.worker.tick().await;
    sync_step(world).await;
}

pub(super) async fn dispatch_notice(world: &mut World, change: PrivateNotice) {
    let capacity = world.notices.capacity();
    world.notices.send(change).await.unwrap();
    while world.notices.capacity() != capacity {
        world.worker.step_once().await;
    }
}

pub(super) async fn notice(world: &mut World, change: PrivateNotice) {
    dispatch_notice(world, change).await;
    world.worker.settled().await;
    sync_step(world).await;
}

#[derive(Clone, Copy)]
struct Lease<'a> {
    expiry: u64,
    tip: &'a str,
}

impl Lease<'_> {
    fn during_outage(self, now: u64) -> Option<Self> {
        (now.saturating_sub(self.expiry) < GRACE_SECS).then_some(self)
    }
}

async fn check_mirror(
    world: &World,
    phase: &str,
    now: u64,
    expected: [(&str, Option<Lease<'_>>); 2],
) -> TestCaseResult {
    let rows: Vec<_> = world
        .db
        .private_repos()
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.did.to_string(), row.knot, row.lease_expires_at))
        .collect();
    let mut held = Vec::new();
    for (name, lease) in expected {
        if let Some(lease) = lease {
            held.push((plc(name), world.knot_url(), Some(at(lease.expiry))));
        }
    }
    held.sort();
    prop_assert_eq!(&rows, &held, "{} at {}: held lease rows", phase, now);
    let dirs: Vec<_> = held.into_iter().map(|(name, ..)| name).collect();
    prop_assert_eq!(
        world.private_dirs(),
        dirs,
        "{} at {}: stored copies",
        phase,
        now
    );
    for (name, lease) in expected {
        let repo = did(name);
        prop_assert_eq!(
            world.layout.leased(&repo, at(now)),
            lease.is_some_and(|lease| now < lease.expiry),
            "{} at {}: live lease for {}",
            phase,
            now,
            name,
        );
        if let Some(lease) = lease {
            prop_assert_eq!(
                world.tip(&repo, "refs/heads/main"),
                lease.tip,
                "{}: tip of {}",
                phase,
                name
            );
        }
    }
    prop_assert!(
        world
            .db
            .pending_private_repos(i64::MAX, 10)
            .await
            .unwrap()
            .is_empty(),
        "{}: unfinished sync",
        phase
    );
    Ok(())
}

async fn outage_case(expiry: u64, gap: u64, renewal: u64) -> TestCaseResult {
    let clock = Arc::new(TestClock::default());
    let Some(mut world) = world_at(clock.clone()).await else {
        return Ok(());
    };
    world.worker.poll_interval = Duration::ZERO;
    let (reef, reef_dir, reef_tip) = world.leased("reef");
    let (kelp, _, kelp_tip) = world.leased("kelp");
    let reef_lease = Lease {
        expiry,
        tip: &reef_tip,
    };
    let kelp_lease = Lease {
        expiry: expiry + gap,
        tip: &kelp_tip,
    };
    for (repo, lease) in [(&reef, reef_lease), (&kelp, kelp_lease)] {
        world.knot.edit(repo.as_str(), |entry| {
            entry.expires_at = Some(at(lease.expiry).to_rfc3339());
        });
    }
    world.worker.start().await;
    world.worker.settled().await;
    sync_step(&mut world).await;
    check_mirror(
        &world,
        "boot",
        0,
        [("reef", Some(reef_lease)), ("kelp", Some(kelp_lease))],
    )
    .await?;

    let cutoff = expiry + GRACE_SECS;
    let knot = world.knot.clone();
    let outage = &knot.state.listing_outage;
    outage.set(true);
    let fetches = world.knot.fetches();
    for (prior_failures, now) in [expiry - 1, expiry, cutoff - 1, cutoff, cutoff + 1]
        .into_iter()
        .enumerate()
    {
        clock.set(now);
        tick(&mut world).await;
        prop_assert_eq!(
            outage.failures(),
            prior_failures + 1,
            "outage at {}: no failed listing",
            now
        );
        check_mirror(
            &world,
            "outage",
            now,
            [
                ("reef", reef_lease.during_outage(now)),
                ("kelp", kelp_lease.during_outage(now)),
            ],
        )
        .await?;
    }

    let now = cutoff + 1;
    let renewed = now + renewal;
    for repo in [&reef, &kelp] {
        world.knot.edit(repo.as_str(), |entry| {
            entry.expires_at = Some(at(renewed).to_rfc3339())
        });
    }
    let new_kelp = Lease {
        expiry: renewed,
        tip: &kelp_tip,
    };
    outage.set(false);
    tick(&mut world).await;
    check_mirror(
        &world,
        "renew retained repo",
        now,
        [("reef", None), ("kelp", Some(new_kelp))],
    )
    .await?;
    prop_assert_eq!(world.knot.fetches(), fetches, "renewal should not fetch");

    let new_tip = commit(&reef_dir);
    let new_reef = Lease {
        expiry: renewed,
        tip: &new_tip,
    };
    outage.set(true);
    let failed = outage.failures();
    notice(&mut world, changed("reef")).await;
    prop_assert_eq!(
        outage.failures(),
        failed + 1,
        "notice did not see the failed listing"
    );
    check_mirror(
        &world,
        "notice during outage",
        now,
        [("reef", None), ("kelp", Some(new_kelp))],
    )
    .await?;
    outage.set(false);
    tick(&mut world).await;
    check_mirror(
        &world,
        "retry notice after outage",
        now,
        [("reef", Some(new_reef)), ("kelp", Some(new_kelp))],
    )
    .await?;
    prop_assert!(
        world.knot.fetches() > fetches,
        "retry did not fetch the new repo"
    );
    Ok(())
}

async fn boot_case(failed_ticks: usize) -> TestCaseResult {
    let Some(mut world) = world().await else {
        return Ok(());
    };
    world.worker.poll_interval = Duration::ZERO;
    let (reef, _, tip) = world.leased("reef");
    let outage = world.host_outage.clone();
    outage.set(true);
    world.worker.start().await;
    world.worker.settled().await;
    sync_step(&mut world).await;
    for failures in 1..=failed_ticks + 1 {
        prop_assert_eq!(
            outage.failures(),
            failures,
            "startup and each down tick must attempt discovery"
        );
        prop_assert!(
            world.db.private_repos().await.unwrap().is_empty(),
            "host discovery is down but a lease was taken"
        );
        prop_assert!(
            world.private_dirs().is_empty(),
            "host discovery is down but a copy was stored"
        );
        if failures <= failed_ticks {
            tick(&mut world).await;
        }
    }

    outage.set(false);
    tick(&mut world).await;
    let rows = world.db.private_repos().await.unwrap();
    prop_assert_eq!(
        rows.len(),
        1,
        "host discovery recovery did not take the lease"
    );
    prop_assert_eq!(&rows[0].did, &reef);
    prop_assert_eq!(world.tip(&reef, "refs/heads/main"), tip);
    let listings = world.knot.listings();
    tick(&mut world).await;
    prop_assert_eq!(
        world.knot.listings(),
        listings,
        "successful boot listing repeated on the next tick"
    );
    Ok(())
}

pub(super) fn run_case(case: impl Future<Output = TestCaseResult>) -> TestCaseResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            timeout(Duration::from_secs(60), case)
                .await
                .expect("worker case stuck")
        })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(12),
        ..ProptestConfig::default()
    })]

    #[test]
    fn knot_outage_grace_and_recovery(expiry in 2..600u64, gap in 2..60u64, renewal in 601..86_400u64) {
        run_case(outage_case(expiry, gap, renewal))?;
    }

    #[test]
    fn host_discovery_recovers_on_tick(failed_ticks in 1..6usize) {
        run_case(boot_case(failed_ticks))?;
    }
}

#[tokio::test]
async fn boot_retries_only_the_knot_whose_listing_failed() {
    let Some(mut world) = world().await else {
        return;
    };
    world.worker.poll_interval = Duration::ZERO;
    let (reef, _, reef_tip) = world.leased("reef");
    let foreign = did("foreign");
    let (dir, foreign_tip) = source_repo(world.sources.path(), "foreign");
    world
        .other_knot
        .lease(foreign.as_str(), &dir, Some(&live_lease()));

    let failed_knot = world.other_knot.clone();
    let outage = &failed_knot.state.listing_outage;
    outage.set(true);
    world.worker.start().await;
    world.worker.settled().await;
    sync_step(&mut world).await;
    assert_eq!(outage.failures(), 1);
    assert_eq!(world.tip(&reef, "refs/heads/main"), reef_tip);
    assert_eq!(world.private_dirs(), [plc("reef")]);
    let healthy_listings = world.knot.listings();
    assert_eq!(healthy_listings, 1);

    tick(&mut world).await;
    assert_eq!(
        outage.failures(),
        2,
        "tick did not retry the failed boot listing"
    );
    assert_eq!(world.knot.listings(), healthy_listings);
    assert_eq!(world.private_dirs(), [plc("reef")]);

    outage.set(false);
    tick(&mut world).await;
    let held: Vec<_> = world
        .db
        .private_repos()
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.did)
        .collect();
    assert_eq!(held, [foreign.clone(), reef.clone()]);
    assert_eq!(world.tip(&foreign, "refs/heads/main"), foreign_tip);
    assert_eq!(world.tip(&reef, "refs/heads/main"), reef_tip);
    tick(&mut world).await;
    assert_eq!(world.knot.listings(), healthy_listings);
    assert_eq!(world.other_knot.listings(), 1);
    assert_eq!(outage.failures(), 2);
}

#[tokio::test]
async fn a_failed_wanted_listing_cannot_keep_a_copy_past_grace() {
    let clock = Arc::new(TestClock::default());
    let Some(mut world) = world_at(clock.clone()).await else {
        return;
    };
    world.worker.poll_interval = Duration::ZERO;
    let (reef, _, tip) = world.leased("reef");
    let lease = Lease {
        expiry: 60,
        tip: &tip,
    };
    world.knot.edit(reef.as_str(), |entry| {
        entry.expires_at = Some(at(lease.expiry).to_rfc3339());
    });
    world.worker.start().await;
    world.worker.settled().await;
    sync_step(&mut world).await;
    check_mirror(&world, "boot", 0, [("reef", Some(lease)), ("kelp", None)])
        .await
        .unwrap();

    // keep it short. ticks give up on the held listing instead of stalling
    world.worker.shared.listings.state().patience = Duration::from_millis(100);
    let knot = world.knot.clone();
    let outage = &knot.state.listing_outage;
    outage.set(true);
    knot.hold_listings();
    dispatch_notice(&mut world, changed("kelp")).await;
    timeout(Duration::from_secs(10), async {
        while outage.failures() == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the wanted listing never entered the outage");

    let cutoff = lease.expiry + GRACE_SECS;
    for now in [lease.expiry, cutoff - 1, cutoff, cutoff + 60] {
        clock.set(now);
        world.worker.advance_tick().await;
        timeout(Duration::from_secs(10), async {
            while world.worker.jobs.len() > 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("ticks backed up behind the wanted listing");
        assert_eq!(outage.failures(), 1, "a competing listing reached the knot");
        if now < cutoff {
            check_mirror(
                &world,
                "outage before grace",
                now,
                [("reef", Some(lease)), ("kelp", None)],
            )
            .await
            .unwrap();
        }
    }
    knot.release_listings();
    world.worker.settled().await;
    check_mirror(
        &world,
        "outage after grace with wanted repo",
        cutoff + 60,
        [("reef", None), ("kelp", None)],
    )
    .await
    .unwrap();
}
