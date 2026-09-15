#![allow(dead_code)]

use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use url::Url;

#[derive(Clone)]
pub(crate) struct BackfillAdmission {
    gates: Arc<scc::HashMap<Url, Arc<Semaphore>>>,
    per_knot_limit: usize,
}

impl BackfillAdmission {
    pub(crate) fn new(global_limit: usize, per_knot_limit: usize) -> Self {
        // leave room for another knot whenever the global limit allows it
        let fair_limit = global_limit.saturating_sub(1).max(1);
        Self {
            gates: Arc::new(scc::HashMap::new()),
            per_knot_limit: per_knot_limit.min(fair_limit).max(1),
        }
    }

    pub(crate) async fn try_acquire(&self, knot: &Url) -> Option<OwnedSemaphorePermit> {
        let limit = self.per_knot_limit;
        let gate = self
            .gates
            .entry_async(knot.clone())
            .await
            .or_insert_with(|| Arc::new(Semaphore::new(limit)))
            .get()
            .clone();
        gate.try_acquire_owned().ok()
    }
}
