use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use bobbin_runtime::UnixMicros;

/// where the ingest's stream session stands. the instant a state was entered is
/// what makes a wedged ingest visible, because a connect that never answers
/// looks like a healthy one otherwise.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StreamState {
    Connecting,
    Connected,
    Backoff,
}

impl StreamState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::Backoff => "backoff",
        }
    }

    const fn encode(self) -> u8 {
        match self {
            Self::Connecting => 0,
            Self::Connected => 1,
            Self::Backoff => 2,
        }
    }

    const fn decode(raw: u8) -> Self {
        match raw {
            1 => Self::Connected,
            2 => Self::Backoff,
            _ => Self::Connecting,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StreamHealthSnapshot {
    pub state: StreamState,
    pub state_since_unix_micros: UnixMicros,
    /// why the session last ended, cleared once a session is up again
    pub last_error: Option<Box<str>>,
}

/// the ingest stream's liveness, written by the ingest task and read by whoever
/// asks for coverage.
#[derive(Debug, Default)]
pub struct StreamHealth {
    state: AtomicU8,
    state_since: AtomicU64,
    last_error: Mutex<Option<Box<str>>>,
}

impl StreamHealth {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn connecting(&self, now: UnixMicros) {
        self.enter(StreamState::Connecting, now);
    }

    /// the failure that ended the last session is stale once a session is up
    pub fn connected(&self, now: UnixMicros) {
        self.enter(StreamState::Connected, now);
        self.record_error(None);
    }

    pub fn disconnected(&self, now: UnixMicros, error: Option<&str>) {
        self.enter(StreamState::Backoff, now);
        self.record_error(error);
    }

    pub fn snapshot(&self) -> StreamHealthSnapshot {
        StreamHealthSnapshot {
            state: StreamState::decode(self.state.load(Ordering::Relaxed)),
            state_since_unix_micros: UnixMicros::new(self.state_since.load(Ordering::Relaxed)),
            last_error: self.errors().clone(),
        }
    }

    fn enter(&self, state: StreamState, now: UnixMicros) {
        self.state.store(state.encode(), Ordering::Relaxed);
        self.state_since.store(now.raw(), Ordering::Relaxed);
    }

    fn record_error(&self, error: Option<&str>) {
        *self.errors() = error.map(Box::from);
    }

    fn errors(&self) -> MutexGuard<'_, Option<Box<str>>> {
        self.last_error.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn micros(value: u64) -> UnixMicros {
        UnixMicros::new(value)
    }

    #[test]
    fn a_fresh_health_reports_a_connect_in_flight() {
        let snap = StreamHealth::new().snapshot();
        assert_eq!(snap.state, StreamState::Connecting);
        assert_eq!(snap.state_since_unix_micros, micros(0));
        assert_eq!(snap.last_error, None);
    }

    #[test]
    fn state_since_moves_only_with_the_state() {
        let health = StreamHealth::new();
        health.connecting(micros(10));
        health.connected(micros(20));
        health.disconnected(micros(30), None);
        let snap = health.snapshot();
        assert_eq!(snap.state, StreamState::Backoff);
        assert_eq!(snap.state_since_unix_micros, micros(30));
    }

    #[test]
    fn a_session_up_clears_the_failure_that_ended_the_last_one() {
        let health = StreamHealth::new();
        health.disconnected(micros(1), Some("hydrant did not answer"));
        assert_eq!(
            health.snapshot().last_error.as_deref(),
            Some("hydrant did not answer"),
        );
        health.connected(micros(2));
        assert_eq!(health.snapshot().last_error, None);
    }

    #[test]
    fn a_clean_close_leaves_no_error_behind() {
        let health = StreamHealth::new();
        health.disconnected(micros(1), Some("network: reset"));
        health.disconnected(micros(2), None);
        assert_eq!(health.snapshot().last_error, None);
    }
}
