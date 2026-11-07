use std::sync::{Arc, Mutex};
use std::time::Duration;

use bobbin_resolver::IdentityResolver;
use bobbin_runtime::Clock;
use tokio::time::Instant;

#[derive(Default)]
struct Deferral {
    since: Option<Instant>,
    wanted: bool,
}

pub(crate) struct ReadyWait {
    clock: Arc<dyn Clock>,
    max_wait: Duration,
    deferral: Mutex<Deferral>,
}

impl ReadyWait {
    pub(crate) fn new(clock: Arc<dyn Clock>, max_wait: Duration) -> Self {
        Self {
            clock,
            max_wait,
            deferral: Mutex::new(Deferral::default()),
        }
    }

    fn expired(&self, since: Instant) -> bool {
        self.clock.now_instant().duration_since(since) >= self.max_wait
    }

    /// the max wait counts from the first blocked call
    pub(crate) fn keep_waiting(&self, blocked: bool) -> bool {
        let mut deferral = self.deferral.lock().expect("deferral mutex poisoned");
        if !blocked {
            deferral.since = None;
            return false;
        }
        let since = *deferral
            .since
            .get_or_insert_with(|| self.clock.now_instant());
        if self.expired(since) {
            return false;
        }
        deferral.wanted = true;
        true
    }

    pub(crate) fn wait_over(&self, blocked: bool) -> bool {
        let mut deferral = self.deferral.lock().expect("deferral mutex poisoned");
        if !deferral.wanted {
            return false;
        }
        if blocked && !deferral.since.is_some_and(|since| self.expired(since)) {
            return false;
        }
        deferral.wanted = false;
        true
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        let deferral = self.deferral.lock().expect("deferral mutex poisoned");
        deferral
            .since
            .filter(|_| deferral.wanted)
            .map(|since| since + self.max_wait)
    }
}

const WARMED_PERCENT: u64 = 90;

fn mostly_warmed(resolved: u64, queued: u64) -> bool {
    resolved * 100 >= queued * WARMED_PERCENT
}

/// coverage waits until most queued identities have resolved, because a read of one
/// that hasn't shows a bare did. a failed lookup doesn't count
pub struct IdentityWait {
    identity: Arc<IdentityResolver>,
    wait: ReadyWait,
}

impl IdentityWait {
    pub fn new(
        identity: Arc<IdentityResolver>,
        clock: Arc<dyn Clock>,
        max_wait: Duration,
    ) -> Arc<Self> {
        Arc::new(Self {
            identity,
            wait: ReadyWait::new(clock, max_wait),
        })
    }

    fn blocked(&self) -> bool {
        let stats = self.identity.stats();
        !mostly_warmed(stats.warm_resolved, stats.warm_queued)
    }

    pub fn keep_waiting(&self) -> bool {
        self.wait.keep_waiting(self.blocked())
    }

    pub fn wait_over(&self) -> bool {
        self.wait.wait_over(self.blocked())
    }

    pub fn backlog(&self) -> usize {
        self.identity.warm_backlog()
    }
}

#[cfg(test)]
mod tests {
    use super::mostly_warmed;

    #[test]
    fn nine_tenths_of_the_queued_identities_must_have_resolved() {
        for (queued, resolved, ready) in [
            (0, 0, true),
            (100, 90, true),
            (100, 89, false),
            (10, 9, true),
            (10, 8, false),
            (1, 1, true),
            (1, 0, false),
        ] {
            assert_eq!(
                mostly_warmed(resolved, queued),
                ready,
                "{resolved} resolved of {queued}"
            );
        }
    }
}
