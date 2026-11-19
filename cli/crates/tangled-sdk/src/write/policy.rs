//! Retry policies for writes.
//!
//! The types in this module are also in [`write`](crate::write).

use std::future::Future;
use std::time::Duration;

use backon::BackoffBuilder as _;
use backon::Retryable as _;
pub use backon::{ConstantBuilder, ExponentialBuilder};

use crate::error::{Error, Result};

const MIN_DELAY: Duration = Duration::from_millis(250);
const MAX_DELAY: Duration = Duration::from_secs(8);
const MAX_WAIT: Duration = Duration::from_secs(30);

/// The time between attempts.
#[derive(Debug, Clone, Copy)]
pub enum Backoff {
    /// No wait.
    None,
    /// The same wait each time.
    Constant(ConstantBuilder),
    /// A wait that increases each time.
    Exponential(ExponentialBuilder),
}

/// The errors that start a new attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryOn {
    /// Do not try again.
    Never,
    /// Try again after an error where [`Error::is_transient`] is `true`.
    Transient,
}

/// How the SDK tries one step again.
#[derive(Debug, Clone, Copy)]
pub struct Retry {
    /// The maximum number of attempts, including the first.
    pub max_attempts: usize,
    /// The time between attempts.
    pub backoff: Backoff,
    /// The errors that start a new attempt.
    pub retry_on: RetryOn,
    /// The maximum time to wait when the server sends `Retry-After`.
    pub max_wait: Duration,
}

type Delays = Box<dyn Iterator<Item = Duration> + Send + Sync + Unpin>;

impl Retry {
    /// One attempt. No retry.
    pub const fn once() -> Self {
        Self {
            max_attempts: 1,
            backoff: Backoff::None,
            retry_on: RetryOn::Never,
            max_wait: MAX_WAIT,
        }
    }

    /// A maximum of `max_attempts` attempts, with no wait between them.
    pub const fn immediate(max_attempts: usize) -> Self {
        Self {
            max_attempts,
            backoff: Backoff::None,
            retry_on: RetryOn::Transient,
            max_wait: MAX_WAIT,
        }
    }

    /// A maximum of `max_attempts` attempts. The wait starts at 250 ms and
    /// increases to a maximum of 8 seconds, with jitter.
    pub const fn exponential(max_attempts: usize) -> Self {
        Self {
            max_attempts,
            backoff: Backoff::Exponential(
                ExponentialBuilder::new()
                    .with_min_delay(MIN_DELAY)
                    .with_max_delay(MAX_DELAY)
                    .with_jitter(),
            ),
            retry_on: RetryOn::Transient,
            max_wait: MAX_WAIT,
        }
    }

    fn delays(&self) -> Delays {
        let times = match self.retry_on {
            RetryOn::Never => 0,
            RetryOn::Transient => self.max_attempts.saturating_sub(1),
        };
        match self.backoff {
            Backoff::None => Box::new(
                ConstantBuilder::new()
                    .with_delay(Duration::ZERO)
                    .with_max_times(times)
                    .build(),
            ),
            Backoff::Constant(builder) => Box::new(builder.with_max_times(times).build()),
            Backoff::Exponential(builder) => Box::new(builder.with_max_times(times).build()),
        }
    }
}

/// What the SDK does when the attestation fails after all attempts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnExhausted {
    /// Undo the write to the knot.
    Rollback,
    /// Keep the record with no attestation.
    Keep,
    /// Keep the record and return the attestation for later.
    Defer,
}

/// How a [`Writer`](crate::write::Writer) tries each step, and what it does
/// when the attestation fails.
///
/// | Policy | Attempts | On failure |
/// | --- | --- | --- |
/// | [`strict`](WritePolicy::strict) (default) | 1 | Roll back |
/// | [`retrying(n)`](WritePolicy::retrying) | `n`, with waits | Roll back |
/// | [`deferred`](WritePolicy::deferred) | 3, with waits | Defer |
/// | [`best_effort`](WritePolicy::best_effort) | 3, with waits | Keep |
#[derive(Debug, Clone, Copy)]
pub struct WritePolicy {
    /// The retry of the attestation.
    pub attest: Retry,
    /// The retry of the write to the knot.
    pub knot: Retry,
    /// The retry of the rollback.
    pub undo: Retry,
    /// What the SDK does when the attestation fails.
    pub on_exhausted: OnExhausted,
}

impl Default for WritePolicy {
    fn default() -> Self {
        Self::strict()
    }
}

impl WritePolicy {
    /// One attempt for each step. Rolls back on failure. The rollback gets two attempts.
    pub const fn strict() -> Self {
        Self {
            attest: Retry::once(),
            knot: Retry::once(),
            undo: Retry::immediate(2),
            on_exhausted: OnExhausted::Rollback,
        }
    }

    /// A maximum of `max_attempts` attempts for each step, with waits. Rolls back on failure.
    pub const fn retrying(max_attempts: usize) -> Self {
        Self {
            attest: Retry::exponential(max_attempts),
            knot: Retry::exponential(max_attempts),
            undo: Retry::exponential(max_attempts),
            on_exhausted: OnExhausted::Rollback,
        }
    }

    /// Three attempts for each step, with waits. Returns the attestation for later on failure.
    pub const fn deferred() -> Self {
        Self {
            attest: Retry::exponential(3),
            knot: Retry::exponential(3),
            undo: Retry::exponential(3),
            on_exhausted: OnExhausted::Defer,
        }
    }

    /// Three attempts for each step, with waits. Keeps the record on failure.
    pub const fn best_effort() -> Self {
        Self {
            attest: Retry::exponential(3),
            knot: Retry::exponential(3),
            undo: Retry::exponential(3),
            on_exhausted: OnExhausted::Keep,
        }
    }
}

/// Runs `op` again and again, as `retry` tells it to.
///
/// The SDK starts a new attempt only if [`Error::is_transient`] is `true` and
/// `safe` returns `true` for the error. It calls `notify` with the wait before
/// each new attempt. If the server sends `Retry-After`, the SDK uses that time,
/// to a maximum of [`Retry::max_wait`].
pub(crate) async fn retry_with<T, F, Fut, S, N>(
    retry: &Retry,
    safe: S,
    notify: N,
    op: F,
) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T>>,
    S: Fn(&Error) -> bool,
    N: Fn(Duration),
{
    let retry_on = retry.retry_on;
    let max_wait = retry.max_wait;
    op.retry(retry.delays())
        .sleep(backon::FuturesTimerSleeper)
        .when(|error: &Error| retry_on == RetryOn::Transient && error.is_transient() && safe(error))
        .notify(|_: &Error, delay: Duration| notify(delay))
        .adjust(move |error: &Error, delay: Option<Duration>| {
            delay.map(|delay| {
                error
                    .retry_after()
                    .map_or(delay, |after| after.min(max_wait))
            })
        })
        .await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use futures::executor::block_on;

    use super::*;

    fn unavailable() -> Error {
        Error::Xrpc {
            nsid: "org.tangled.test".into(),
            status: http::StatusCode::SERVICE_UNAVAILABLE,
            error: "Unavailable".into(),
            message: None,
            retry_after: None,
        }
    }

    fn attempts_until_done(retry: Retry, fail_times: usize, safe: bool) -> (usize, Result<()>) {
        let calls = AtomicUsize::new(0);
        let result = block_on(retry_with(
            &retry,
            |_: &Error| safe,
            |_| {},
            || {
                let call = calls.fetch_add(1, Ordering::SeqCst);
                async move {
                    if call < fail_times {
                        Err(unavailable())
                    } else {
                        Ok(())
                    }
                }
            },
        ));
        (calls.load(Ordering::SeqCst), result)
    }

    #[test]
    fn stops_at_max_attempts() {
        let (calls, result) = attempts_until_done(Retry::immediate(3), 5, true);
        assert_eq!(calls, 3);
        assert!(result.is_err());
    }

    #[test]
    fn succeeds_within_budget() {
        let (calls, result) = attempts_until_done(Retry::immediate(3), 2, true);
        assert_eq!(calls, 3);
        assert!(result.is_ok());
    }

    #[test]
    fn unsafe_failures_are_not_retried() {
        let (calls, _) = attempts_until_done(Retry::immediate(5), 5, false);
        assert_eq!(calls, 1);
    }
}
