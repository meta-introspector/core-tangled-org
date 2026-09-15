//! sync git repository objects (packfile)

use std::sync::Arc;
use std::time::Duration;

use bobbin_runtime::Clock;

use crate::admission::BackfillAdmission;
use gitmirror_db::{Db, DbError};
use gitmirror_git::layout::Layout;
use gitmirror_types::KnotPolicy;
use jacquard_common::types::did::Did;
use thiserror::Error;
use tokio::sync::{Notify, Semaphore};
use tokio_util::sync::CancellationToken;
use tracing::{error, info, Instrument as _};

mod admission;
mod task;

/// The identity resolver, same concrete type the XRPC side uses.
pub type Directory = jacquard_identity::JacquardResolver<bobbin_runtime::ReqwestHttp>;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("database: {0}")]
    Db(#[from] DbError),
}

/// Rows pulled per queue scan. Not a config knob: it only bounds one pass's memory, and the
/// semaphore is what actually limits work in flight.
const BATCH_SIZE: i64 = 64;

/// Ceiling on the exponential retry backoff.
const MAX_BACKOFF_SECS: i64 = 60 * 60;

/// How long a repo is parked when the knot was busy rather than broken. Short, because this is
/// not a backoff: it only has to be long enough to get the row out of the scan window.
const DEFER_HOLD_US: i64 = 5 * 1_000_000;

pub const DEFAULT_CONCURRENCY: usize = 8;
pub const DEFAULT_PER_KNOT_CONCURRENCY: usize = 4;
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(5);

pub struct SyncConfig {
    pub concurrency: usize,
    pub per_knot_concurrency: usize,
    pub poll_interval: Duration,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            concurrency: DEFAULT_CONCURRENCY,
            per_knot_concurrency: DEFAULT_PER_KNOT_CONCURRENCY,
            poll_interval: DEFAULT_POLL_INTERVAL,
        }
    }
}

pub struct SyncRuntime {
    pub db: Db,
    pub clock: Arc<dyn Clock>,
    pub cancel: CancellationToken,
    pub http: reqwest::Client,
    pub directory: Arc<Directory>,
    pub layout: Layout,
    pub knot_policy: KnotPolicy,
}

// NOTE: see hydrant/src/backfill/worker.rs as reference

pub struct BackfillWorker {
    rt: SyncRuntime,
    poll_interval: Duration,
    semaphore: Arc<Semaphore>,
    admission: BackfillAdmission,
    in_flight: Arc<scc::HashSet<Did>>,
    /// Woken by a finishing task so a pass that hit the concurrency limit picks up the next repo
    /// immediately instead of waiting out `poll_interval`.
    drained: Arc<Notify>,
}

impl BackfillWorker {
    pub fn new(rt: SyncRuntime, config: SyncConfig) -> Self {
        Self {
            rt,
            poll_interval: config.poll_interval,
            semaphore: Arc::new(Semaphore::new(config.concurrency)),
            admission: BackfillAdmission::new(config.concurrency, config.per_knot_concurrency),
            in_flight: Arc::new(scc::HashSet::new()),
            drained: Arc::new(Notify::new()),
        }
    }
}

struct InFlightGuard {
    did: Did,
    set: Arc<scc::HashSet<Did>>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let _ = self.set.remove_sync(&self.did);
    }
}

/// The clock reading `retry_after_us` is written from and compared against.
fn now_us(clock: &dyn Clock) -> i64 {
    i64::try_from(clock.now_unix_micros().raw()).unwrap_or(i64::MAX)
}

/// 2^n seconds in micros, capped.
fn backoff_us(retry_count: i32) -> i64 {
    let shift = retry_count.clamp(0, 62) as u32;
    // cap before scaling; the shift alone would overflow the multiply
    (1i64 << shift).min(MAX_BACKOFF_SECS) * 1_000_000
}

impl BackfillWorker {
    pub async fn run(self) -> Result<(), SyncError> {
        info!("backfill worker started");

        loop {
            if self.rt.cancel.is_cancelled() {
                break;
            }

            let mut spawned = 0;
            for row in self
                .rt
                .db
                .pending_repos(now_us(&*self.rt.clock), BATCH_SIZE)
                .await?
            {
                if self.in_flight.contains_sync(&row.did) {
                    continue;
                }

                let permit = match self.semaphore.clone().try_acquire_owned() {
                    Ok(p) => p,
                    Err(_) => break,
                };

                // only mark as in flight if we can acquire a permit
                if self.in_flight.insert_sync(row.did.clone()).is_err() {
                    // a task is already running, weh
                    // so we don't need this one anymore...
                    break;
                }

                let guard = InFlightGuard {
                    did: row.did.clone(),
                    set: self.in_flight.clone(),
                };

                let db = self.rt.db.clone();
                let clock = self.rt.clock.clone();
                let http = self.rt.http.clone();
                let directory = self.rt.directory.clone();
                let layout = self.rt.layout.clone();
                let knot_policy = self.rt.knot_policy;
                let admission = self.admission.clone();
                let drained = self.drained.clone();

                let span = tracing::info_span!("backfill", did = %row.did);
                tokio::spawn(
                    async move {
                        let _guard = guard;
                        let res = task::did_task(
                            &http,
                            &directory,
                            &layout,
                            knot_policy,
                            &row,
                            &admission,
                            permit,
                        )
                        .await;

                        let write = match &res {
                            Ok(task::TaskDisposition::Finished) => {
                                db.mark_synced(&row.did, &row.refs_cid).await
                            }
                            Ok(task::TaskDisposition::Deferred) => {
                                db.mark_deferred(
                                    &row.did,
                                    &row.refs_cid,
                                    now_us(&*clock) + DEFER_HOLD_US,
                                )
                                .await
                            }
                            Err(e) => {
                                db.mark_sync_failed(
                                    &row.did,
                                    &row.refs_cid,
                                    &e.to_string(),
                                    now_us(&*clock) + backoff_us(row.retry_count),
                                )
                                .await
                            }
                        };

                        if let Err(e) = write {
                            error!(error = %e, "recording sync outcome failed");
                        }

                        // wake worker to pick up more (in case we were sleeping at limit)
                        drained.notify_one();
                    }
                    .instrument(span),
                );

                spawned += 1;
            }

            if spawned == 0 {
                // wait for a task to finish, or for a `retry_after` to come due
                tokio::select! {
                    () = self.rt.cancel.cancelled() => break,
                    () = self.drained.notified() => {}
                    () = self.rt.clock.sleep(self.poll_interval) => {}
                }
            }
            // loop immediately since we might have more tasks
        }

        info!("backfill worker stopped");
        Ok(())
    }
}
