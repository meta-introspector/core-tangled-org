use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bobbin_runtime::Clock;
use jacquard_common::types::did::Did;
use knotmirror_db::{Db, DbError, IndexRow};
use knotmirror_git::layout::Layout;
use knotmirror_types::{backoff_us, now_us};
use thiserror::Error;
use tokio::sync::{Notify, Semaphore};
use tokio_util::sync::CancellationToken;
use tracing::{Instrument as _, debug, error, info, warn};

pub mod activity;

const BATCH_SIZE: i64 = 64;

#[derive(Clone, Debug)]
pub struct IndexConfig {
    pub concurrency: usize,
    pub poll_interval: Duration,
    pub langs_timeout: Duration,
}

pub struct IndexRuntime {
    pub db: Db,
    pub clock: Arc<dyn Clock>,
    pub cancel: CancellationToken,
    pub layout: Layout,
    pub notify: Arc<Notify>,
}

#[derive(Debug, Error)]
pub enum IndexError {
    #[error("database: {0}")]
    Db(#[from] DbError),
}

struct Job {
    db: Db,
    clock: Arc<dyn Clock>,
    layout: Layout,
    langs_timeout: Duration,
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

pub async fn run(config: IndexConfig, rt: IndexRuntime) {
    info!("index worker started");

    let job = Arc::new(Job {
        db: rt.db.clone(),
        clock: rt.clock.clone(),
        layout: rt.layout.clone(),
        langs_timeout: config.langs_timeout,
    });
    let semaphore = Arc::new(Semaphore::new(config.concurrency));
    let in_flight: Arc<scc::HashSet<Did>> = Arc::new(scc::HashSet::new());
    let drained = Arc::new(Notify::new());

    loop {
        if rt.cancel.is_cancelled() {
            break;
        }

        let due = rt
            .db
            .pending_index(now_us(&*rt.clock), BATCH_SIZE)
            .await
            .unwrap_or_else(|error| {
                warn!(%error, "listing repos due for indexing failed");
                Vec::new()
            });
        let mut spawned = 0;
        for row in due {
            if in_flight.contains_sync(&row.did) {
                continue;
            }
            let Ok(permit) = semaphore.clone().try_acquire_owned() else {
                break;
            };
            if in_flight.insert_sync(row.did.clone()).is_err() {
                continue;
            }
            let guard = InFlightGuard {
                did: row.did.clone(),
                set: in_flight.clone(),
            };

            let job = job.clone();
            let drained = drained.clone();
            let span = tracing::info_span!("index", did = %row.did);
            tokio::spawn(
                async move {
                    let _guard = guard;
                    let _permit = permit;
                    job.run(row).await;
                    drained.notify_one();
                }
                .instrument(span),
            );
            spawned += 1;
        }

        if spawned == 0 {
            tokio::select! {
                () = rt.cancel.cancelled() => break,
                () = drained.notified() => {}
                () = rt.notify.notified() => {}
                () = rt.clock.sleep(config.poll_interval) => {}
            }
        }
    }

    info!("index worker stopped");
}

impl Job {
    async fn run(&self, row: IndexRow) {
        let commit = row.default_branch_commit.as_deref();

        let langs = match commit {
            Some(commit) => {
                index_languages(self.layout.repo_path(&row.did), commit, self.langs_timeout).await
            }
            None => Ok(Vec::new()),
        };
        let write = match langs {
            Ok(langs) => self.db.set_languages(&row.did, commit, &langs).await,
            Err(e) => {
                self.db
                    .mark_index_failed(
                        &row.did,
                        commit,
                        &e,
                        now_us(&*self.clock) + backoff_us(row.index_retry_count),
                    )
                    .await
            }
        };
        if let Err(e) = write {
            error!(error = %e, "recording index outcome failed");
        }
    }
}

async fn index_languages(
    path: PathBuf,
    commit: &str,
    timeout: Duration,
) -> Result<Vec<(String, i64)>, String> {
    let commit = knot_types::Oid::from_hex(commit).map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        let repo = knot_git::Repo::open(path).map_err(|e| e.to_string())?;
        let started = Instant::now();
        let sizes = knot_langs::analyze(repo.reads(), commit, Some(started + timeout))
            .map_err(|e| e.to_string())?;
        debug!(elapsed = ?started.elapsed(), langs = sizes.len(), "analyzed languages");
        Ok(sizes
            .into_iter()
            .map(|(name, bytes)| {
                (
                    name.as_str().to_owned(),
                    i64::try_from(bytes.get()).unwrap_or(i64::MAX),
                )
            })
            .collect())
    })
    .await
    .map_err(|_| "language index task panicked".to_owned())?
}

#[cfg(test)]
mod tests {
    use bobbin_runtime::SystemClock;
    use jacquard_common::deps::bytes::Bytes;
    use knotmirror_db::test_support::test_db;
    use knotmirror_db::{GitRefs, RefsUpsert};

    use super::*;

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
        sqlx::query("update repos set state = 'active', default_branch_commit = 'not-an-oid'")
            .execute(db.pool())
            .await
            .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let config = IndexConfig {
            concurrency: 1,
            poll_interval: Duration::from_millis(10),
            langs_timeout: Duration::from_secs(1),
        };
        let runtime = IndexRuntime {
            db: db.clone(),
            clock: Arc::new(SystemClock::new()),
            cancel: cancel.clone(),
            layout: Layout::new(dir.path().to_path_buf()),
            notify: Arc::default(),
        };

        sqlx::query("alter table repos rename to repos_away")
            .execute(db.pool())
            .await
            .unwrap();
        let mut task = tokio::spawn(run(config, runtime));
        let exited = tokio::time::timeout(Duration::from_millis(300), &mut task).await;
        assert!(exited.is_err(), "the worker exited with {exited:?}");

        sqlx::query("alter table repos_away rename to repos")
            .execute(db.pool())
            .await
            .unwrap();
        let retried = async {
            loop {
                let retries: i32 = sqlx::query_scalar("select index_retry_count from repos")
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
            .expect("the next pass never indexed the repo");
        cancel.cancel();
        task.await.unwrap();
    }
}
