use std::sync::{Arc, Mutex};
use std::time::Duration;

use bobbin_runtime::Clock;
use thiserror::Error;
use tokio::time::Instant;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FailureThreshold(u32);

#[derive(Clone, Copy, Debug, Error)]
#[error("failure threshold must be at least 1")]
pub struct ThresholdError;

impl FailureThreshold {
    pub const fn new(n: u32) -> Result<Self, ThresholdError> {
        match n {
            0 => Err(ThresholdError),
            other => Ok(Self(other)),
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug)]
enum BreakerState {
    Closed {
        failures: u32,
        struck: Option<Instant>,
    },
    Open {
        until: Instant,
    },
    HalfOpen,
}

impl BreakerState {
    const FRESH: Self = Self::Closed {
        failures: 0,
        struck: None,
    };
}

#[derive(Clone, Copy, Debug, Error)]
#[error("circuit breaker open")]
pub struct CircuitOpen;

pub struct Breaker {
    host: Box<str>,
    state: Mutex<BreakerState>,
    threshold: FailureThreshold,
    cooldown: Duration,
    burst_window: Duration,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for Breaker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Breaker")
            .field("host", &self.host)
            .field("state", &self.state)
            .field("threshold", &self.threshold)
            .field("cooldown", &self.cooldown)
            .field("burst_window", &self.burst_window)
            .finish_non_exhaustive()
    }
}

impl Breaker {
    pub fn new(
        host: &str,
        threshold: FailureThreshold,
        cooldown: Duration,
        burst_window: Duration,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            host: host.into(),
            state: Mutex::new(BreakerState::FRESH),
            threshold,
            cooldown,
            burst_window,
            clock,
        }
    }

    pub fn try_acquire(self: &Arc<Self>) -> Result<BreakerPermit, CircuitOpen> {
        let now = self.clock.now_instant();
        let mut state = self.state.lock().expect("breaker mutex poisoned");
        match *state {
            BreakerState::Closed { .. } => Ok(BreakerPermit::new(Arc::clone(self), false)),
            BreakerState::Open { until } if now >= until => {
                tracing::info!(host = &*self.host, "breaker admitting a trial call");
                *state = BreakerState::HalfOpen;
                Ok(BreakerPermit::new(Arc::clone(self), true))
            }
            BreakerState::Open { .. } | BreakerState::HalfOpen => Err(CircuitOpen),
        }
    }

    // a half-open breaker only listens to its trial. anything admitted before the trip is stale
    fn settle(&self, trial: bool, outcome: Outcome) {
        let now = self.clock.now_instant();
        let mut state = self.state.lock().expect("breaker mutex poisoned");
        let next = match (*state, trial, outcome) {
            (BreakerState::HalfOpen, true, Outcome::Success) => BreakerState::FRESH,
            (BreakerState::HalfOpen, true, Outcome::Failure) => BreakerState::Open {
                until: now + self.cooldown,
            },
            (BreakerState::HalfOpen, true, Outcome::Abandoned) => BreakerState::Open { until: now },
            (BreakerState::Closed { .. }, false, Outcome::Success) => BreakerState::FRESH,
            (
                unchanged @ BreakerState::Closed {
                    struck: Some(at), ..
                },
                false,
                Outcome::Failure,
            ) if now.saturating_duration_since(at) < self.burst_window => unchanged,
            (BreakerState::Closed { failures, .. }, false, Outcome::Failure) => {
                let bumped = failures.saturating_add(1);
                if bumped >= self.threshold.get() {
                    BreakerState::Open {
                        until: now + self.cooldown,
                    }
                } else {
                    BreakerState::Closed {
                        failures: bumped,
                        struck: Some(now),
                    }
                }
            }
            (unchanged, _, _) => unchanged,
        };
        self.announce(&state, &next, outcome);
        *state = next;
    }

    fn announce(&self, from: &BreakerState, to: &BreakerState, outcome: Outcome) {
        let host = &*self.host;
        match (from, to, outcome) {
            (BreakerState::Closed { .. }, BreakerState::Open { .. }, _) => {
                tracing::warn!(host, cooldown = ?self.cooldown, "breaker opened");
            }
            (BreakerState::HalfOpen, BreakerState::Open { .. }, Outcome::Abandoned) => {
                tracing::debug!(host, "breaker trial abandoned");
            }
            (BreakerState::HalfOpen, BreakerState::Open { .. }, _) => {
                tracing::warn!(host, cooldown = ?self.cooldown, "breaker trial failed, staying open");
            }
            (BreakerState::HalfOpen, BreakerState::Closed { .. }, _) => {
                tracing::info!(host, "breaker closed");
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Outcome {
    Success,
    Failure,
    Abandoned,
}

#[must_use = "permit must outlive the upstream call so failures can be recorded"]
#[derive(Debug)]
pub struct BreakerPermit {
    breaker: Arc<Breaker>,
    trial: bool,
    resolved: bool,
}

impl BreakerPermit {
    fn new(breaker: Arc<Breaker>, trial: bool) -> Self {
        Self {
            breaker,
            trial,
            resolved: false,
        }
    }

    pub fn record_success(mut self) {
        self.resolve(Outcome::Success);
    }

    pub fn record_failure(mut self) {
        self.resolve(Outcome::Failure);
    }

    fn resolve(&mut self, outcome: Outcome) {
        self.resolved = true;
        self.breaker.settle(self.trial, outcome);
    }
}

impl Drop for BreakerPermit {
    fn drop(&mut self) {
        if !self.resolved {
            self.resolve(Outcome::Abandoned);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use bobbin_runtime::{SleepFuture, UnixMicros};

    use super::*;

    const COOLDOWN: Duration = Duration::from_secs(30);

    struct TestClock {
        base: Instant,
        elapsed_millis: AtomicU64,
    }

    impl TestClock {
        fn advance(&self, by: Duration) {
            let millis = u64::try_from(by.as_millis()).unwrap();
            self.elapsed_millis.fetch_add(millis, Ordering::SeqCst);
        }
    }

    impl Clock for TestClock {
        fn now_unix_micros(&self) -> UnixMicros {
            UnixMicros::new(self.elapsed_millis.load(Ordering::SeqCst) * 1_000)
        }

        fn now_instant(&self) -> Instant {
            self.base + Duration::from_millis(self.elapsed_millis.load(Ordering::SeqCst))
        }

        fn sleep(&self, _: Duration) -> SleepFuture {
            Box::pin(std::future::ready(()))
        }

        fn sleep_until(&self, _: Instant) -> SleepFuture {
            Box::pin(std::future::ready(()))
        }
    }

    fn breaker(threshold: u32) -> (Arc<Breaker>, Arc<TestClock>) {
        breaker_with_window(threshold, Duration::ZERO)
    }

    fn breaker_with_window(
        threshold: u32,
        burst_window: Duration,
    ) -> (Arc<Breaker>, Arc<TestClock>) {
        let clock = Arc::new(TestClock {
            base: Instant::now(),
            elapsed_millis: AtomicU64::new(0),
        });
        let breaker = Arc::new(Breaker::new(
            "knot.test",
            FailureThreshold::new(threshold).unwrap(),
            COOLDOWN,
            burst_window,
            clock.clone(),
        ));
        (breaker, clock)
    }

    fn fail(breaker: &Arc<Breaker>) {
        breaker.try_acquire().expect("admitted").record_failure();
    }

    fn trip(breaker: &Arc<Breaker>, threshold: u32) {
        (0..threshold).for_each(|_| fail(breaker));
        assert!(breaker.try_acquire().is_err(), "must be open");
    }

    const BURST: Duration = Duration::from_millis(50);

    fn fail_together(breaker: &Arc<Breaker>, calls: usize) {
        let permits: Vec<_> = (0..calls)
            .map(|_| breaker.try_acquire().expect("admitted"))
            .collect();
        permits.into_iter().for_each(BreakerPermit::record_failure);
    }

    #[test]
    fn closed_breaker_admits_all() {
        let (b, _) = breaker(3);
        (0..10).for_each(|_| b.try_acquire().unwrap().record_success());
    }

    #[test]
    fn opens_at_threshold() {
        let (b, _) = breaker(2);
        fail(&b);
        let below = b.try_acquire().expect("one failure is below the threshold");
        fail(&b);
        assert!(b.try_acquire().is_err(), "must be open after 2 failures");
        drop(below);
    }

    #[test]
    fn success_resets_failure_count() {
        let (b, _) = breaker(2);
        fail(&b);
        b.try_acquire().unwrap().record_success();
        fail(&b);
        assert!(
            b.try_acquire().is_ok(),
            "a success between failures must reset the count",
        );
    }

    #[test]
    fn cooldown_admits_one_trial_only() {
        let (b, clock) = breaker(1);
        trip(&b, 1);
        clock.advance(COOLDOWN - Duration::from_millis(1));
        assert!(b.try_acquire().is_err(), "still cooling down");
        clock.advance(Duration::from_millis(1));
        let trial = b.try_acquire().expect("trial admitted after cooldown");
        assert!(
            b.try_acquire().is_err(),
            "second concurrent half-open call must be rejected",
        );
        trial.record_success();
    }

    #[test]
    fn half_open_failure_reopens_for_a_full_cooldown() {
        let (b, clock) = breaker(1);
        trip(&b, 1);
        clock.advance(COOLDOWN);
        fail(&b);
        clock.advance(COOLDOWN - Duration::from_millis(1));
        assert!(
            b.try_acquire().is_err(),
            "half-open failure must restart the cooldown",
        );
        clock.advance(Duration::from_millis(1));
        assert!(b.try_acquire().is_ok());
    }

    #[test]
    fn half_open_success_closes() {
        let (b, clock) = breaker(1);
        trip(&b, 1);
        clock.advance(COOLDOWN);
        b.try_acquire().expect("trial").record_success();
        let first = b.try_acquire().expect("closed");
        let second = b.try_acquire().expect("closed admits concurrent calls");
        drop((first, second));
    }

    #[test]
    fn open_failure_does_not_extend_cooldown() {
        let (b, clock) = breaker(2);
        let late = b.try_acquire().unwrap();
        trip(&b, 2);
        clock.advance(COOLDOWN / 2);
        late.record_failure();
        clock.advance(COOLDOWN / 2);
        assert!(
            b.try_acquire().is_ok(),
            "a failure that lands while open must not push the cooldown out",
        );
    }

    #[test]
    fn dropped_permit_does_not_reset_failures() {
        let (b, _) = breaker(2);
        fail(&b);
        drop(b.try_acquire().expect("admitted"));
        fail(&b);
        assert!(
            b.try_acquire().is_err(),
            "a cancelled call says nothing about the host",
        );
    }

    #[test]
    fn dropped_trial_frees_the_probe_without_closing() {
        let (b, clock) = breaker(1);
        trip(&b, 1);
        clock.advance(COOLDOWN);
        drop(b.try_acquire().expect("trial"));
        let retry = b
            .try_acquire()
            .expect("a cancelled trial must hand the probe to the next caller");
        assert!(
            b.try_acquire().is_err(),
            "a cancelled trial must not close the breaker",
        );
        retry.record_failure();
        assert!(b.try_acquire().is_err());
    }

    #[test]
    fn success_from_before_the_trip_does_not_close_an_open_breaker() {
        let (b, _) = breaker(2);
        let late = b.try_acquire().unwrap();
        trip(&b, 2);
        late.record_success();
        assert!(
            b.try_acquire().is_err(),
            "a call admitted before the trip must not close the breaker",
        );
    }

    #[test]
    fn success_from_before_the_trip_does_not_close_during_the_trial() {
        let (b, clock) = breaker(2);
        let late = b.try_acquire().unwrap();
        trip(&b, 2);
        clock.advance(COOLDOWN);
        let trial = b.try_acquire().expect("trial");
        late.record_success();
        assert!(
            b.try_acquire().is_err(),
            "only the trial decides a half-open breaker",
        );
        trial.record_failure();
        assert!(b.try_acquire().is_err());
    }

    #[test]
    fn failure_from_before_the_trip_does_not_reopen_during_the_trial() {
        let (b, clock) = breaker(2);
        let late = b.try_acquire().unwrap();
        trip(&b, 2);
        clock.advance(COOLDOWN);
        let trial = b.try_acquire().expect("trial");
        late.record_failure();
        clock.advance(COOLDOWN);
        assert!(
            b.try_acquire().is_err(),
            "the trial is still out, so nothing else is admitted",
        );
        trial.record_success();
        assert!(b.try_acquire().is_ok());
    }

    #[test]
    fn calls_failing_together_are_one_strike() {
        let (b, _) = breaker_with_window(2, BURST);
        fail_together(&b, 5);
        assert!(
            b.try_acquire().is_ok(),
            "five calls lost to one reset must not reach a threshold of two",
        );
    }

    #[test]
    fn a_second_burst_after_the_window_is_a_second_strike() {
        let (b, clock) = breaker_with_window(2, BURST);
        fail_together(&b, 3);
        clock.advance(BURST);
        fail_together(&b, 3);
        assert!(b.try_acquire().is_err(), "two bursts are two strikes");
    }

    #[test]
    fn the_window_runs_from_the_strike_not_the_last_failure() {
        let (b, clock) = breaker_with_window(2, BURST);
        fail(&b);
        clock.advance(BURST - Duration::from_millis(1));
        fail(&b);
        clock.advance(Duration::from_millis(1));
        fail(&b);
        assert!(
            b.try_acquire().is_err(),
            "a trickle of failures must not keep extending one burst",
        );
    }
}
