//! periodic repository maintenance (repack, prune, commit-graph, midx)

use std::sync::Arc;
use std::time::{Duration, Instant};

use bobbin_runtime::Clock;
use jacquard_common::types::did::Did;
use knot_maintenance::{RepackStatus, Report};
use knot_types::UnixSeconds;
use knotmirror_db::Db;
use knotmirror_git::layout::Layout;
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

pub struct MaintenanceConfig {
    pub interval: Duration,
    pub options: knot_maintenance::Options,
}

pub struct MaintenanceRuntime {
    pub db: Db,
    pub clock: Arc<dyn Clock>,
    pub cancel: CancellationToken,
    pub layout: Layout,
}

pub struct MaintenanceWorker {
    rt: MaintenanceRuntime,
    config: MaintenanceConfig,
}

impl MaintenanceWorker {
    pub fn new(rt: MaintenanceRuntime, config: MaintenanceConfig) -> Self {
        Self { rt, config }
    }

    pub async fn run(self) {
        info!("maintenance worker started");
        loop {
            tokio::select! {
                () = self.rt.cancel.cancelled() => break,
                () = self.rt.clock.sleep(self.config.interval) => {}
            }
            let repos = match self.rt.db.active_repos().await {
                Ok(repos) => repos,
                Err(e) => {
                    error!(error = %e, "listing repos for maintenance failed");
                    continue;
                }
            };
            let started = Instant::now();
            let count = repos.len();
            info!(repos = count, "maintenance pass started");
            for did in repos {
                if self.rt.cancel.is_cancelled() {
                    break;
                }
                self.maintain_one(did).await;
            }
            info!(
                repos = count,
                duration_ms = started.elapsed().as_millis() as u64,
                "maintenance pass finished"
            );
        }
        info!("maintenance worker stopped");
    }

    async fn maintain_one(&self, did: Did) {
        maintain(&self.rt.layout, &*self.rt.clock, did, self.config.options).await;
    }
}

pub async fn maintain(
    layout: &Layout,
    clock: &dyn Clock,
    did: Did,
    options: knot_maintenance::Options,
) -> Option<Report> {
    let now = UnixSeconds::new((clock.now_unix_micros().raw() / 1_000_000) as i64);
    let layout = layout.clone();
    let repo = did.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        layout.while_writable(&repo, || {
            knot_git::Repo::open(layout.repo_path(&repo))
                .map_err(knot_maintenance::MaintError::from)
                .and_then(|repo| knot_maintenance::run_repo(&repo, now, &options))
        })
    })
    .await;
    match outcome {
        Ok(None) => None,
        Ok(Some(Ok(report))) => {
            report_skips(&did, &report);
            Some(report)
        }
        Ok(Some(Err(error))) => {
            error!(repo = %did, %error, "maintenance run failed");
            None
        }
        Err(join) => {
            error!(repo = %did, %join, "maintenance task panicked");
            None
        }
    }
}

fn report_skips(did: &Did, report: &Report) {
    match report.repack.status {
        RepackStatus::SkippedTooLarge => warn!(
            repo = %did,
            reason = "reachable set exceeds repack_max_objects",
            "skipped repack"
        ),
        RepackStatus::ClosureFailed => warn!(
            repo = %did,
            reason = "couldn't compute reachable set",
            "skipped repack and prune"
        ),
        _ => {}
    }
}
