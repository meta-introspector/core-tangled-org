use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bobbin_runtime::Clock;
use knotmirror_db::{Db, DbError, IndexRow};
use knotmirror_git::layout::Layout;
use knotmirror_types::{backoff_us, now_us};
use jacquard_common::types::did::Did;
use thiserror::Error;
use tokio::sync::{Notify, Semaphore};
use tokio_util::sync::CancellationToken;
use tracing::{Instrument as _, debug, error, info, warn};

const BATCH_SIZE: i64 = 64;

#[derive(Clone, Debug)]
pub struct IndexConfig {
    pub concurrency: usize,
    pub poll_interval: Duration,
    pub langs_timeout: Duration,
    pub zoekt_url: Option<String>,
}

pub struct IndexRuntime {
    pub db: Db,
    pub clock: Arc<dyn Clock>,
    pub cancel: CancellationToken,
    pub http: reqwest::Client,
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
    http: reqwest::Client,
    layout: Layout,
    langs_timeout: Duration,
    zoekt_url: Option<String>,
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

pub async fn run(config: IndexConfig, rt: IndexRuntime) -> Result<(), IndexError> {
    info!("index worker started");

    let job = Arc::new(Job {
        db: rt.db.clone(),
        clock: rt.clock.clone(),
        http: rt.http.clone(),
        layout: rt.layout.clone(),
        langs_timeout: config.langs_timeout,
        zoekt_url: config.zoekt_url.clone(),
    });
    let semaphore = Arc::new(Semaphore::new(config.concurrency));
    let in_flight: Arc<scc::HashSet<Did>> = Arc::new(scc::HashSet::new());
    let drained = Arc::new(Notify::new());

    loop {
        if rt.cancel.is_cancelled() {
            break;
        }

        let mut spawned = 0;
        for row in rt.db.pending_index(now_us(&*rt.clock), BATCH_SIZE).await? {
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
    Ok(())
}

impl Job {
    async fn run(&self, row: IndexRow) {
        let commit = row.default_branch_commit.as_deref();

        // trigger zoekt code index
        // TODO(post-1.0): zoekt can sync on its own, not relying on here.
        if let (Some(url), Some(commit)) = (&self.zoekt_url, commit) {
            tokio::spawn(
                request_zoekt(
                    self.http.clone(),
                    format!("{}/admin/enqueueIndex", url.trim_end_matches('/')),
                    serde_json::json!({
                        "repo": row.did.as_str(),
                        "branches": [{ "name": row.default_branch.as_str(), "version": commit }],
                    }),
                )
                .in_current_span(),
            );
        }

        // TODO: index user commit activity (skip when repo is fork)
        //    from previous index being `<previous>` and updated HEAD being `<head>`,
        //    1. discard activity indicies between <head>..<previous> (all commits reachable from
        //       previous and not from head)
        //    2. index user activity between <previous>..<head> (all commits reachable from head and
        //       not from previous)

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
        let sizes = knot_langs::analyze(&repo, commit, Some(started + timeout))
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

async fn request_zoekt(http: reqwest::Client, url: String, body: serde_json::Value) {
    match http.post(&url).json(&body).send().await {
        Ok(resp) if resp.status().is_success() => debug!("requested zoekt index"),
        Ok(resp) => warn!(status = %resp.status(), "zoekt index request rejected"),
        Err(e) => warn!(error = %e, "zoekt index request failed"),
    }
}
