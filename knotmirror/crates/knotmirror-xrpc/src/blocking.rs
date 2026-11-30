use std::sync::Arc;
use std::time::{Duration, Instant};

use bobbin_runtime::visibility::{KEY as VISIBILITY, Scope as VisibilityScope, Visibility};
use metrics::{gauge, histogram};
use tokio::{sync::Semaphore, task::JoinHandle};

use crate::{error::XrpcError, metrics::GaugeGuard};

#[derive(Clone, Copy)]
pub(crate) enum BlockingKind {
    Git,
    LongGit,
    Transport,
}

impl BlockingKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Git | Self::LongGit => "git",
            Self::Transport => "transport",
        }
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
        kind: BlockingKind,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> Result<JoinHandle<T>, XrpcError> {
        let long = match kind {
            BlockingKind::Git => None,
            BlockingKind::LongGit | BlockingKind::Transport => Some(
                self.long_jobs
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| XrpcError::Busy("long"))?,
            ),
        };
        let kind = kind.as_str();
        let queued_at = Instant::now();
        let visibility = Visibility::current().as_str();
        let queued = GaugeGuard::enter(
            gauge!("gitmirror_blocking_queued", "kind" => kind, VISIBILITY => visibility),
        );
        let permit = tokio::time::timeout(BLOCKING_WAIT, self.slots.clone().acquire_owned())
            .await
            .map_err(|_| XrpcError::Busy("blocking"))?
            .expect("blocking pool is never closed");

        #[allow(clippy::disallowed_methods)]
        Ok(tokio::task::spawn_blocking(
            VisibilityScope::carry_blocking(move || {
                let _permits = (long, permit);
                drop(queued);
                histogram!("gitmirror_blocking_queue_wait_seconds", "kind" => kind, VISIBILITY => visibility)
                .record(queued_at.elapsed().as_secs_f64());
                let _running = GaugeGuard::enter(
                    gauge!("gitmirror_blocking_running", "kind" => kind, VISIBILITY => visibility),
                );
                f()
            }),
        ))
    }
}

pub(crate) async fn blocking<T: Send + 'static>(
    pool: &BlockingPool,
    kind: BlockingKind,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, XrpcError> {
    pool.spawn(kind, f)
        .await?
        .await
        .map_err(|error| XrpcError::Internal(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{BlockingKind, BlockingPool, XrpcError, blocking};
    use futures_lite::future::poll_once;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn fifo_skips_cancelled_waiters() {
        let pool = BlockingPool::new(2);
        let _occupied = pool.slots.try_acquire().unwrap();
        let held = pool.slots.try_acquire().unwrap();
        let mut cancelled = Box::pin(pool.spawn(BlockingKind::Git, || panic!("cancelled")));
        let mut first = Box::pin(pool.spawn(BlockingKind::Git, || 1));
        let mut second = Box::pin(pool.spawn(BlockingKind::Git, || 2));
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
        let result = blocking(&pool, BlockingKind::LongGit, move || tx.send(())).await;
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
        let mut request = Box::pin(blocking(&pool, BlockingKind::LongGit, move || {
            started.send(()).unwrap();
            wait.blocking_recv().unwrap();
        }));
        assert!(poll_once(&mut request).await.is_none());
        running.await.unwrap();
        drop(request);

        assert_eq!(pool.slots.available_permits(), 1);
        let long = pool.spawn(BlockingKind::Transport, || ()).await;
        assert!(matches!(long, Err(XrpcError::Busy("long"))));
        assert_eq!(blocking(&pool, BlockingKind::Git, || 42).await.unwrap(), 42);
        finish.send(()).unwrap();
        let _released = pool.slots.acquire_many(2).await.unwrap();
        assert_eq!(pool.long_jobs.available_permits(), 1);
    }

    #[tokio::test]
    async fn a_panicking_worker_releases_its_slots() {
        let pool = BlockingPool::new(2);
        let result = blocking(&pool, BlockingKind::LongGit, || panic!("boom")).await;
        assert!(matches!(result, Err(XrpcError::Internal(_))));
        assert_eq!(pool.slots.available_permits(), 2);
        assert_eq!(pool.long_jobs.available_permits(), 1);
    }
}
