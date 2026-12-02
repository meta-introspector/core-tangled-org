use std::sync::Arc;
use std::time::{Duration, Instant};

use bobbin_runtime::visibility::{KEY as VISIBILITY, Scope as VisibilityScope, Visibility};
use metrics::{Histogram, gauge, histogram};
use tokio::{sync::Semaphore, task::JoinHandle};

use crate::{error::XrpcError, metrics::GaugeGuard};

#[derive(Clone, Copy)]
pub(crate) enum BlockingOp {
    DeleteBranchPrepare,
    DeleteBranchPush,
    EntryLastCommit,
    FormatPatch,
    GetArchive,
    GetBlame,
    GetBlob,
    GetDiff,
    GetEntry,
    GetInterdiff,
    GetMergeBase,
    GetRef,
    GetTree,
    ListBranches,
    ListCobVersions,
    ListCommits,
    ListCommitsByRef,
    ListLanguagesResolve,
    ListLanguagesScan,
    ListRecordOrigins,
    ListTags,
    MergeCheck,
    MergeCommitPrepare,
    MergeCommitPush,
    SyncForkPrepare,
    SyncForkPush,
    TreeLastCommit,
}

impl BlockingOp {
    fn labels(self) -> (&'static str, BlockingKind) {
        use BlockingKind::{Git, LongGit, Transport};

        match self {
            Self::DeleteBranchPrepare => ("delete_branch_prepare", Git),
            Self::DeleteBranchPush => ("delete_branch_push", Transport),
            Self::EntryLastCommit => ("entry_last_commit", LongGit),
            Self::FormatPatch => ("format_patch", LongGit),
            Self::GetArchive => ("get_archive", LongGit),
            Self::GetBlame => ("get_blame", LongGit),
            Self::GetBlob => ("get_blob", Git),
            Self::GetDiff => ("get_diff", LongGit),
            Self::GetEntry => ("get_entry", Git),
            Self::GetInterdiff => ("get_interdiff", LongGit),
            Self::GetMergeBase => ("get_merge_base", LongGit),
            Self::GetRef => ("get_ref", LongGit),
            Self::GetTree => ("get_tree", Git),
            Self::ListBranches => ("list_branches", LongGit),
            Self::ListCobVersions => ("list_cob_versions", Git),
            Self::ListCommits => ("list_commits", LongGit),
            Self::ListCommitsByRef => ("list_commits_by_ref", LongGit),
            Self::ListLanguagesResolve => ("list_languages_resolve", Git),
            Self::ListLanguagesScan => ("list_languages_scan", LongGit),
            Self::ListRecordOrigins => ("list_record_origins", Git),
            Self::ListTags => ("list_tags", LongGit),
            Self::MergeCheck => ("merge_check", LongGit),
            Self::MergeCommitPrepare => ("merge_commit_prepare", Git),
            Self::MergeCommitPush => ("merge_commit_push", Transport),
            Self::SyncForkPrepare => ("sync_fork_prepare", Git),
            Self::SyncForkPush => ("sync_fork_push", Transport),
            Self::TreeLastCommit => ("tree_last_commit", LongGit),
        }
    }
}

enum BlockingKind {
    Git,
    LongGit,
    Transport,
}

impl BlockingKind {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Git | Self::LongGit => "git",
            Self::Transport => "transport",
        }
    }

    fn class(&self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::LongGit => "long_git",
            Self::Transport => "transport",
        }
    }
}

struct SlotTimer(Instant, Histogram);

impl Drop for SlotTimer {
    fn drop(&mut self) {
        self.1.record(self.0.elapsed().as_secs_f64());
    }
}

#[derive(Clone)]
pub(crate) struct BlockingPool {
    slots: Arc<Semaphore>,
    long_jobs: Arc<Semaphore>,
}

const BLOCKING_WAIT: Duration = Duration::from_millis(50);

impl BlockingPool {
    pub(crate) fn new(slots: usize) -> Self {
        Self {
            slots: Arc::new(Semaphore::new(slots)),
            long_jobs: Arc::new(Semaphore::new((slots / 2).max(1))),
        }
    }

    pub(crate) async fn spawn<T: Send + 'static>(
        &self,
        op: BlockingOp,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> Result<JoinHandle<T>, XrpcError> {
        let (op, kind) = op.labels();
        let long = match kind {
            BlockingKind::Git => None,
            BlockingKind::LongGit | BlockingKind::Transport => Some(
                self.long_jobs
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| XrpcError::Busy("long"))?,
            ),
        };
        let queued_at = Instant::now();
        let visibility = Visibility::current().as_str();
        let queued = GaugeGuard::enter(
            gauge!("gitmirror_blocking_queued", "kind" => kind.as_str(), VISIBILITY => visibility),
        );
        let permit = tokio::time::timeout(BLOCKING_WAIT, self.slots.clone().acquire_owned())
            .await
            .map_err(|_| XrpcError::Busy("blocking"))?
            .expect("blocking pool is never closed");
        let hold = SlotTimer(
            Instant::now(),
            histogram!("gitmirror_blocking_hold_seconds", "class" => kind.class(), "op" => op, VISIBILITY => visibility),
        );

        #[allow(clippy::disallowed_methods)]
        Ok(tokio::task::spawn_blocking(
            VisibilityScope::carry_blocking(move || {
                let _permits = (hold, long, permit);
                drop(queued);
                histogram!("gitmirror_blocking_queue_wait_seconds", "kind" => kind.as_str(), VISIBILITY => visibility)
                .record(queued_at.elapsed().as_secs_f64());
                let _running = GaugeGuard::enter(
                    gauge!("gitmirror_blocking_running", "kind" => kind.as_str(), VISIBILITY => visibility),
                );
                f()
            }),
        ))
    }
}

pub(crate) async fn blocking<T: Send + 'static>(
    pool: &BlockingPool,
    op: BlockingOp,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, XrpcError> {
    pool.spawn(op, f)
        .await?
        .await
        .map_err(|error| XrpcError::Internal(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{BlockingOp, BlockingPool, XrpcError, blocking};
    use futures_lite::future::poll_once;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn completed_worker_records_slot_time_by_operation() {
        let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
        let _recorder = metrics::set_default_local_recorder(&recorder);
        let pool = BlockingPool::new(2);
        assert_eq!(
            blocking(&pool, BlockingOp::GetBlob, || 42).await.unwrap(),
            42
        );
        let rendered = recorder.handle().render();
        assert!(
            rendered.lines().any(|line| {
                line.starts_with("gitmirror_blocking_hold_seconds_count{")
                    && line.contains("class=\"git\"")
                    && line.contains("op=\"get_blob\"")
                    && line.ends_with("} 1")
            }),
            "{rendered}"
        );
    }

    #[tokio::test]
    async fn fifo_skips_cancelled_waiters() {
        let pool = BlockingPool::new(2);
        let _occupied = pool.slots.try_acquire().unwrap();
        let held = pool.slots.try_acquire().unwrap();
        let mut cancelled = Box::pin(pool.spawn(BlockingOp::GetBlob, || panic!("cancelled")));
        let mut first = Box::pin(pool.spawn(BlockingOp::GetBlob, || 1));
        let mut second = Box::pin(pool.spawn(BlockingOp::GetBlob, || 2));
        assert!(poll_once(&mut cancelled).await.is_none());
        assert!(poll_once(&mut first).await.is_none());
        assert!(poll_once(&mut second).await.is_none());
        drop(cancelled);
        drop(held);
        assert!(poll_once(&mut second).await.is_none());
        assert_eq!(first.await.unwrap().await.unwrap(), 1);
        assert_eq!(second.await.unwrap().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn a_timed_out_waiter_never_starts() {
        let pool = BlockingPool::new(2);
        let held = pool.slots.try_acquire_many(2).unwrap();
        let (tx, rx) = oneshot::channel();
        let result = blocking(&pool, BlockingOp::GetDiff, move || tx.send(())).await;
        assert!(matches!(result, Err(XrpcError::Busy("blocking"))));
        drop(held);
        assert!(rx.await.is_err());
        assert_eq!(pool.long_jobs.available_permits(), 1);
    }

    #[tokio::test]
    async fn dropping_a_running_request_does_not_release_its_slots() {
        let pool = BlockingPool::new(2);
        let (started, running) = oneshot::channel();
        let (finish, wait) = oneshot::channel();
        let mut request = Box::pin(blocking(&pool, BlockingOp::GetDiff, move || {
            started.send(()).unwrap();
            wait.blocking_recv().unwrap();
        }));
        assert!(poll_once(&mut request).await.is_none());
        running.await.unwrap();
        drop(request);

        assert_eq!(pool.slots.available_permits(), 1);
        let long = pool.spawn(BlockingOp::MergeCommitPush, || ()).await;
        assert!(matches!(long, Err(XrpcError::Busy("long"))));
        assert_eq!(
            blocking(&pool, BlockingOp::GetBlob, || 42).await.unwrap(),
            42
        );
        finish.send(()).unwrap();
        let _released = pool.slots.acquire_many(2).await.unwrap();
        assert_eq!(pool.long_jobs.available_permits(), 1);
    }

    #[tokio::test]
    async fn a_panicking_worker_releases_its_slots() {
        let pool = BlockingPool::new(2);
        let result = blocking(&pool, BlockingOp::GetDiff, || panic!("boom")).await;
        assert!(matches!(result, Err(XrpcError::Internal(_))));
        assert_eq!(pool.slots.available_permits(), 2);
        assert_eq!(pool.long_jobs.available_permits(), 1);
    }
}
