//! sync git repository objects (packfile)
#![allow(
    clippy::result_large_err,
    reason = "gix's own error types are this large"
)]

use std::sync::Arc;
use std::time::Duration;

use bobbin_runtime::Clock;

use crate::admission::BackfillAdmission;
use crate::runner::{Outcome, Queue, Runner};
use gix_hash::ObjectId;
use jacquard_common::types::did::Did;
use knotmirror_db::{Db, DbError, RepoRow};
use knotmirror_git::layout::Layout;
use knotmirror_types::{KnotPolicy, now_us};
use metrics::{gauge, histogram};
use tokio::sync::{Notify, OwnedSemaphorePermit};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

mod admission;
mod private;
mod runner;
mod task;

pub use private::{NotifyUpstream, PrivateRuntime, PrivateWorker, probe_client};

/// The identity resolver, same concrete type the XRPC side uses.
pub type Directory = jacquard_identity::JacquardResolver<bobbin_runtime::ReqwestHttp>;

/// Rows pulled per queue scan. Not a config knob: it only bounds one pass's memory, and the
/// semaphore is what actually limits work in flight.
const BATCH_SIZE: i64 = 64;

/// How long a repo is parked when the knot was busy rather than broken. Short, because this is
/// not a backoff: it only has to be long enough to get the row out of the scan window.
const DEFER_HOLD_US: i64 = 5 * 1_000_000;

/// Metric-only split between `backoff` and `error`; retries continue past it.
const MAX_RETRY: i32 = 12;

const STATE_METRICS_INTERVAL: Duration = Duration::from_secs(30);

pub const DEFAULT_CONCURRENCY: usize = 8;
pub const DEFAULT_PER_KNOT_CONCURRENCY: usize = 4;
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone)]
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
    pub index_notify: Arc<Notify>,
    /// ingest wakes this when it queues a repo, so a sync doesn't wait out `poll_interval`
    pub notify: Arc<Notify>,
}

// NOTE: see hydrant/src/backfill/worker.rs as reference

pub struct BackfillWorker {
    runner: Runner<PublicQueue>,
    cancel: CancellationToken,
    clock: Arc<dyn Clock>,
    poll_interval: Duration,
    queued: Arc<Notify>,
}

struct PublicQueue {
    db: Db,
    http: reqwest::Client,
    directory: Arc<Directory>,
    layout: Layout,
    knot_policy: KnotPolicy,
    index_notify: Arc<Notify>,
}

impl BackfillWorker {
    pub fn new(rt: SyncRuntime, config: SyncConfig) -> Self {
        let queue = PublicQueue {
            db: rt.db,
            http: rt.http,
            directory: rt.directory,
            layout: rt.layout,
            knot_policy: rt.knot_policy,
            index_notify: rt.index_notify,
        };
        Self {
            runner: Runner::new(
                Arc::new(queue),
                rt.clock.clone(),
                config.concurrency,
                config.per_knot_concurrency,
            ),
            cancel: rt.cancel,
            clock: rt.clock,
            poll_interval: config.poll_interval,
            queued: rt.notify,
        }
    }
}

impl Queue for PublicQueue {
    type Row = RepoRow;
    type Landed = Option<ObjectId>;
    type Error = task::BackfillError;

    fn did(row: &RepoRow) -> &Did {
        &row.did
    }

    fn retry_count(row: &RepoRow) -> i32 {
        row.retry_count
    }

    async fn due(&self, now_us: i64, limit: i64) -> Result<Vec<RepoRow>, DbError> {
        self.db.pending_repos(now_us, limit).await
    }

    async fn sync(
        &self,
        row: &RepoRow,
        admission: &BackfillAdmission,
        permit: OwnedSemaphorePermit,
    ) -> Result<Outcome<Option<ObjectId>>, task::BackfillError> {
        let disposition = task::did_task(
            &self.http,
            &self.directory,
            &self.layout,
            self.knot_policy,
            row,
            admission,
            permit,
        )
        .await?;
        Ok(match disposition {
            task::TaskDisposition::Finished {
                default_branch_commit,
            } => Outcome::Landed(default_branch_commit),
            task::TaskDisposition::Deferred => Outcome::Deferred,
        })
    }

    async fn landed(&self, row: &RepoRow, commit: &Option<ObjectId>) -> Result<(), DbError> {
        let commit = commit.map(|oid| oid.to_string());
        self.db.mark_synced(row, commit.as_deref()).await?;
        self.index_notify.notify_one();
        Ok(())
    }

    async fn deferred(&self, row: &RepoRow, retry_after_us: i64) -> Result<(), DbError> {
        self.db.mark_deferred(row, retry_after_us).await
    }

    async fn failed(&self, row: &RepoRow, error: &str, retry_after_us: i64) -> Result<(), DbError> {
        self.db.mark_sync_failed(row, error, retry_after_us).await
    }

    fn span(&self, row: &RepoRow) -> tracing::Span {
        tracing::info_span!(
            "backfill",
            did = %row.did,
            tangled.visibility = "public",
            knot = tracing::field::Empty
        )
    }

    fn entered(&self) {
        gauge!("gitmirror_sync_in_flight", "tangled.visibility" => "public").increment(1);
    }

    fn left(&self) {
        gauge!("gitmirror_sync_in_flight", "tangled.visibility" => "public").decrement(1);
    }

    fn finished(
        &self,
        row: &RepoRow,
        result: Result<&Outcome<Option<ObjectId>>, &task::BackfillError>,
        elapsed: Duration,
    ) {
        let duration = elapsed.as_secs_f64();
        let outcome = match result {
            Ok(Outcome::Landed(_)) => "finished",
            Ok(Outcome::Deferred) => "deferred",
            Ok(Outcome::Dropped) => "dropped",
            Err(_) => "failed",
        };
        histogram!(
            "gitmirror_sync_task_duration_seconds",
            "outcome" => outcome,
            "tangled.visibility" => "public"
        )
        .record(duration);
        info!(
            outcome,
            duration_ms = duration * 1e3,
            retry_count = row.retry_count,
            error = result.err().map(tracing::field::display),
            "sync finished"
        );
    }
}

impl BackfillWorker {
    pub async fn run(self) {
        info!("backfill worker started");

        loop {
            if self.cancel.is_cancelled() {
                break;
            }

            let spawned = self.runner.spawn_due().await.unwrap_or_else(|error| {
                warn!(%error, "listing repos due for sync failed");
                0
            });

            if spawned == 0
                && !woken(
                    &self.cancel,
                    self.runner.drained(),
                    &self.queued,
                    &*self.clock,
                    self.poll_interval,
                )
                .await
            {
                break;
            }
            // loop immediately since we might have more tasks
        }

        info!("backfill worker stopped");
    }
}

async fn woken(
    cancel: &CancellationToken,
    drained: &Notify,
    queued: &Notify,
    clock: &dyn Clock,
    poll_interval: Duration,
) -> bool {
    tokio::select! {
        () = cancel.cancelled() => false,
        () = drained.notified() => true,
        () = queued.notified() => true,
        () = clock.sleep(poll_interval) => true,
    }
}

/// Publishes `knotmirror_sync_repos` from the DB until cancelled.
pub async fn report_repo_states(db: Db, clock: Arc<dyn Clock>, cancel: CancellationToken) {
    loop {
        match db.repo_state_counts(now_us(&*clock), MAX_RETRY).await {
            Ok(rows) => {
                for state in ["pending", "active", "backoff", "error"] {
                    for due in [true, false] {
                        let count = rows
                            .iter()
                            .find(|(s, d, _)| s == state && *d == due)
                            .map_or(0, |(_, _, c)| *c);
                        gauge!(
                            "gitmirror_sync_repos",
                            "state" => state,
                            "due" => due.to_string(),
                            "tangled.visibility" => "public"
                        )
                        .set(count as f64);
                    }
                }
            }
            Err(e) => warn!(error = %e, "counting repo states failed"),
        }

        tokio::select! {
            () = cancel.cancelled() => break,
            () = clock.sleep(STATE_METRICS_INTERVAL) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_runtime::{ReqwestHttp, SystemClock};
    use jacquard_common::deps::bytes::Bytes;
    use jacquard_common::deps::fluent_uri::Uri as BaseUri;
    use jacquard_identity::JacquardResolver;
    use jacquard_identity::resolver::PlcSource;
    use knotmirror_db::test_support::test_db;
    use knotmirror_db::{GitRefs, RefsUpsert};

    #[tokio::test]
    async fn a_queued_repo_ends_the_idle_wait_before_the_poll() {
        let (cancel, drained, queued) = (CancellationToken::new(), Notify::new(), Notify::new());
        let clock = SystemClock::new();
        let waiting = woken(
            &cancel,
            &drained,
            &queued,
            &clock,
            Duration::from_secs(3600),
        );
        let queueing = async {
            tokio::task::yield_now().await;
            queued.notify_one();
        };
        let woke = tokio::time::timeout(Duration::from_secs(1), async {
            tokio::join!(waiting, queueing).0
        })
        .await;
        assert_eq!(woke, Ok(true));
    }

    #[tokio::test]
    async fn a_database_error_in_a_pass_leaves_the_worker_running_for_the_next_pass() {
        let Some(db) = test_db().await else {
            return;
        };
        let did = Did::new_owned("did:plc:aaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let refs = GitRefs {
            default_branch: "main".into(),
            refs: Bytes::new(),
        };
        db.upsert_refs(RefsUpsert {
            did: &did,
            refs_cid: "cid",
            refs: &refs,
        })
        .await
        .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let http = reqwest::Client::new();
        let plc = BaseUri::parse("http://127.0.0.1:1/").unwrap().to_owned();
        let cancel = CancellationToken::new();
        let worker = BackfillWorker::new(
            SyncRuntime {
                db: db.clone(),
                clock: Arc::new(SystemClock::new()),
                cancel: cancel.clone(),
                http: http.clone(),
                directory: Arc::new(
                    JacquardResolver::new(ReqwestHttp::new(http), Default::default())
                        .with_plc_source(PlcSource::PlcDirectory { base: plc }),
                ),
                layout: Layout::new(dir.path().to_path_buf()),
                knot_policy: KnotPolicy {
                    allow_private: true,
                    require_https: false,
                },
                index_notify: Arc::default(),
                notify: Arc::default(),
            },
            SyncConfig {
                poll_interval: Duration::from_millis(10),
                ..SyncConfig::default()
            },
        );

        sqlx::query("alter table repos rename to repos_away")
            .execute(db.pool())
            .await
            .unwrap();
        let mut task = tokio::spawn(worker.run());
        let exited = tokio::time::timeout(Duration::from_millis(300), &mut task).await;
        assert!(exited.is_err(), "the worker exited with {exited:?}");

        sqlx::query("alter table repos_away rename to repos")
            .execute(db.pool())
            .await
            .unwrap();
        let retried = async {
            loop {
                let retries: i32 = sqlx::query_scalar("select retry_count from repos")
                    .fetch_one(db.pool())
                    .await
                    .unwrap();
                if retries > 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), retried)
            .await
            .expect("the next pass never synced the repo");
        cancel.cancel();
        task.await.unwrap();
    }
}
