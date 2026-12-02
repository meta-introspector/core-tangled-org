use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bobbin_runtime::visibility::{KEY as VISIBILITY, Scope as VisibilityScope, Visibility};
use jacquard_common::types::did::Did;
use metrics::{Histogram, gauge, histogram};
use tokio::{sync::oneshot, task::JoinHandle};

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
    pub(crate) fn on(self, key: BlockingKey) -> BlockingJob {
        BlockingJob { op: self, key }
    }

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

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum BlockingKey {
    Public(Did),
    Private(Did),
    Unkeyed,
}

pub(crate) struct BlockingJob {
    op: BlockingOp,
    key: BlockingKey,
}

#[derive(Clone)]
pub(crate) struct BlockingPool(Arc<Mutex<Admission>>);

struct Admission {
    slots: usize,
    long_slots: usize,
    active: usize,
    long_active: usize,
    by_key: HashMap<BlockingKey, usize>,
    waiting: VecDeque<(BlockingKey, Waiters)>,
    next_ticket: u64,
}

struct Waiter {
    ticket: u64,
    ready: oneshot::Sender<()>,
}

#[derive(Default)]
struct Waiters {
    plain: VecDeque<Waiter>,
    long: VecDeque<Waiter>,
}

impl Waiters {
    fn queue(&mut self, long: bool) -> &mut VecDeque<Waiter> {
        if long {
            &mut self.long
        } else {
            &mut self.plain
        }
    }

    fn is_empty(&self) -> bool {
        self.plain.is_empty() && self.long.is_empty()
    }

    fn next_class(&self, long_room: bool) -> Option<bool> {
        match (self.plain.front(), self.long.front().filter(|_| long_room)) {
            (Some(a), Some(b)) => Some(b.ticket < a.ticket),
            (Some(_), None) => Some(false),
            (None, Some(_)) => Some(true),
            (None, None) => None,
        }
    }
}

impl Admission {
    fn room(&self, long: bool) -> bool {
        self.active < self.slots && (!long || self.long_active < self.long_slots)
    }

    fn reserve(&mut self, key: &BlockingKey, long: bool) {
        self.active += 1;
        self.long_active += usize::from(long);
        *self.by_key.entry(key.clone()).or_default() += 1;
    }

    fn enqueue(&mut self, key: &BlockingKey, long: bool, ready: oneshot::Sender<()>) -> u64 {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        let waiter = Waiter { ticket, ready };
        if let Some((_, waiters)) = self.waiting.iter_mut().find(|(k, _)| k == key) {
            waiters.queue(long).push_back(waiter);
        } else {
            let mut waiters = Waiters::default();
            waiters.queue(long).push_back(waiter);
            self.waiting.push_back((key.clone(), waiters));
        }
        ticket
    }

    fn cancel(&mut self, key: &BlockingKey, long: bool, ticket: u64) -> bool {
        let Some(idx) = self.waiting.iter().position(|(k, _)| k == key) else {
            return false;
        };
        let (_, waiters) = &mut self.waiting[idx];
        let queue = waiters.queue(long);
        let Some(at) = queue.iter().position(|w| w.ticket == ticket) else {
            return false;
        };
        queue.remove(at);
        if waiters.is_empty() {
            self.waiting.remove(idx);
        }
        true
    }

    fn release(&mut self, key: &BlockingKey, long: bool) -> Option<oneshot::Sender<()>> {
        self.active -= 1;
        self.long_active -= usize::from(long);
        let count = self.by_key.get_mut(key).unwrap();
        *count -= 1;
        if *count == 0 {
            self.by_key.remove(key);
        }

        let long_room = self.long_active < self.long_slots;
        let (idx, long, _) = self
            .waiting
            .iter()
            .enumerate()
            .filter_map(|(idx, (key, waiters))| {
                Some((
                    idx,
                    waiters.next_class(long_room)?,
                    self.by_key.get(key).copied().unwrap_or(0),
                ))
            })
            .min_by_key(|&(_, _, active)| active)?;
        let (key, mut waiters) = self.waiting.remove(idx).unwrap();
        let next = waiters.queue(long).pop_front().unwrap();
        self.reserve(&key, long);
        if !waiters.is_empty() {
            self.waiting.push_back((key, waiters));
        }
        Some(next.ready)
    }
}

struct Permit {
    pool: BlockingPool,
    key: BlockingKey,
    long: bool,
    ticket: Option<u64>,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let ready = {
            let mut state = self.pool.0.lock().unwrap();
            // a ticket no longer in the queue already owns a slot, even if it wasn't polled
            if self
                .ticket
                .is_some_and(|ticket| state.cancel(&self.key, self.long, ticket))
            {
                return;
            }
            state.release(&self.key, self.long)
        };
        if let Some(ready) = ready {
            let _ = ready.send(());
        }
    }
}

const BLOCKING_WAIT: Duration = Duration::from_millis(50);

impl BlockingPool {
    pub(crate) fn new(slots: usize) -> Self {
        Self(Arc::new(Mutex::new(Admission {
            slots,
            long_slots: (slots / 2).max(1),
            active: 0,
            long_active: 0,
            by_key: HashMap::new(),
            waiting: VecDeque::new(),
            next_ticket: 0,
        })))
    }

    async fn acquire(&self, key: BlockingKey, long: bool) -> Result<Permit, XrpcError> {
        let (ticket, ready) = {
            let mut state = self.0.lock().unwrap();
            // release hands off under the lock, so free room cannot have eligible waiters
            if state.room(long) {
                state.reserve(&key, long);
                (None, None)
            } else {
                let (tx, rx) = oneshot::channel();
                (Some(state.enqueue(&key, long, tx)), Some(rx))
            }
        };
        let mut permit = Permit {
            pool: self.clone(),
            key,
            long,
            ticket,
        };
        if let Some(ready) = ready {
            tokio::time::timeout(BLOCKING_WAIT, ready)
                .await
                .map_err(|_| XrpcError::Busy("blocking"))?
                .expect("admission keeps the sender until handoff");
            permit.ticket = None;
        }
        Ok(permit)
    }

    pub(crate) async fn spawn<T: Send + 'static>(
        &self,
        job: BlockingJob,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> Result<JoinHandle<T>, XrpcError> {
        let (op, kind) = job.op.labels();
        let queued_at = Instant::now();
        let visibility = Visibility::current().as_str();
        let queued = GaugeGuard::enter(
            gauge!("gitmirror_blocking_queued", "kind" => kind.as_str(), VISIBILITY => visibility),
        );
        let permit = self
            .acquire(job.key, !matches!(kind, BlockingKind::Git))
            .await?;
        let hold = SlotTimer(
            Instant::now(),
            histogram!("gitmirror_blocking_hold_seconds", "class" => kind.class(), "op" => op, VISIBILITY => visibility),
        );

        #[allow(clippy::disallowed_methods)]
        Ok(tokio::task::spawn_blocking(
            VisibilityScope::carry_blocking(move || {
                let _permit = (hold, permit);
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
    job: BlockingJob,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, XrpcError> {
    pool.spawn(job, f)
        .await?
        .await
        .map_err(|error| XrpcError::Internal(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{BlockingKey, BlockingOp, BlockingPool, XrpcError, blocking};
    use futures_lite::future::poll_once;
    use jacquard_common::types::did::Did;
    use tokio::sync::oneshot;

    fn repo(name: &str) -> BlockingKey {
        BlockingKey::Public(Did::new_owned(format!("did:web:{name}")).unwrap())
    }

    fn assert_drained(pool: &BlockingPool) {
        let state = pool.0.lock().unwrap();
        assert_eq!(state.active, 0);
        assert_eq!(state.long_active, 0);
        assert!(state.by_key.is_empty());
        assert!(state.waiting.is_empty());
    }

    #[tokio::test]
    async fn completed_worker_records_slot_time_by_operation() {
        let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
        let _recorder = metrics::set_default_local_recorder(&recorder);
        let pool = BlockingPool::new(2);
        assert_eq!(
            blocking(&pool, BlockingOp::GetBlob.on(repo("hot")), || 42)
                .await
                .unwrap(),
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
    async fn one_repo_can_use_all_slots() {
        let pool = BlockingPool::new(4);
        let hot = repo("hot");
        let mut permits = Vec::new();
        for _ in 0..4 {
            let mut waiter = Box::pin(pool.acquire(hot.clone(), false));
            permits.push(poll_once(&mut waiter).await.unwrap().unwrap());
        }
        let mut extra = Box::pin(pool.acquire(hot, false));
        assert!(poll_once(&mut extra).await.is_none());
        drop(extra);
        drop(permits);
        assert_drained(&pool);
    }

    #[tokio::test]
    async fn an_idle_repo_gets_a_slot_before_the_busy_repos_waiters() {
        let pool = BlockingPool::new(2);
        let hot = repo("hot");
        let _occupied = pool.acquire(hot.clone(), false).await.unwrap();
        let held = pool.acquire(hot.clone(), false).await.unwrap();
        let mut first = Box::pin(pool.acquire(hot.clone(), false));
        let mut second = Box::pin(pool.acquire(hot, false));
        let mut cold = Box::pin(pool.acquire(repo("cold"), false));
        assert!(poll_once(&mut first).await.is_none());
        assert!(poll_once(&mut second).await.is_none());
        assert!(poll_once(&mut cold).await.is_none());
        drop(held);
        let cold = poll_once(&mut cold).await.unwrap().unwrap();
        assert!(poll_once(&mut first).await.is_none());
        assert!(poll_once(&mut second).await.is_none());
        drop(cold);
        let first = poll_once(&mut first).await.unwrap().unwrap();
        assert!(poll_once(&mut second).await.is_none());
        drop(first);
        assert!(poll_once(&mut second).await.unwrap().is_ok());
    }

    #[tokio::test]
    async fn tied_keys_take_turns() {
        let pool = BlockingPool::new(1);
        let held = pool.acquire(BlockingKey::Unkeyed, false).await.unwrap();
        let did = Did::new_owned("did:web:both").unwrap();
        let public = BlockingKey::Public(did.clone());
        let private = BlockingKey::Private(did);
        let mut public_first = Box::pin(pool.acquire(public.clone(), false));
        let mut public_second = Box::pin(pool.acquire(public, false));
        let mut private_first = Box::pin(pool.acquire(private.clone(), false));
        let mut private_second = Box::pin(pool.acquire(private, false));
        assert!(poll_once(&mut public_first).await.is_none());
        assert!(poll_once(&mut public_second).await.is_none());
        assert!(poll_once(&mut private_first).await.is_none());
        assert!(poll_once(&mut private_second).await.is_none());
        drop(held);
        drop(poll_once(&mut public_first).await.unwrap().unwrap());
        assert!(poll_once(&mut public_second).await.is_none());
        drop(poll_once(&mut private_first).await.unwrap().unwrap());
        drop(poll_once(&mut public_second).await.unwrap().unwrap());
        drop(poll_once(&mut private_second).await.unwrap().unwrap());
        assert_drained(&pool);
    }

    #[tokio::test]
    async fn cancelled_waiters_do_not_lose_a_slot() {
        let pool = BlockingPool::new(1);
        let key = repo("hot");
        let held = pool.acquire(key.clone(), false).await.unwrap();
        let mut cancelled = Box::pin(pool.acquire(key.clone(), false));
        let mut handed_off = Box::pin(pool.acquire(key.clone(), false));
        let mut next = Box::pin(pool.acquire(key, false));
        assert!(poll_once(&mut cancelled).await.is_none());
        assert!(poll_once(&mut handed_off).await.is_none());
        assert!(poll_once(&mut next).await.is_none());
        drop(cancelled);
        drop(held);
        assert!(poll_once(&mut next).await.is_none());
        drop(handed_off);
        drop(poll_once(&mut next).await.unwrap().unwrap());
        assert_drained(&pool);
    }

    #[tokio::test]
    async fn a_timed_out_waiter_never_starts() {
        let pool = BlockingPool::new(1);
        let held = pool.acquire(repo("hot"), false).await.unwrap();
        let (tx, rx) = oneshot::channel();
        let result = blocking(&pool, BlockingOp::GetDiff.on(repo("cold")), move || {
            tx.send(())
        })
        .await;
        assert!(matches!(result, Err(XrpcError::Busy(_))));
        drop(held);
        assert!(rx.await.is_err());
        assert_drained(&pool);
    }

    #[tokio::test]
    async fn a_class_blocked_waiter_does_not_block_plain_git() {
        let pool = BlockingPool::new(2);
        let key = repo("hot");
        let long = pool.acquire(key.clone(), true).await.unwrap();
        let plain = pool.acquire(key.clone(), false).await.unwrap();
        let mut queued_long = Box::pin(pool.acquire(key.clone(), true));
        let mut queued_plain = Box::pin(pool.acquire(key, false));
        assert!(poll_once(&mut queued_long).await.is_none());
        assert!(poll_once(&mut queued_plain).await.is_none());
        drop(plain);
        assert!(poll_once(&mut queued_long).await.is_none());
        let plain = poll_once(&mut queued_plain).await.unwrap().unwrap();
        drop(long);
        drop(poll_once(&mut queued_long).await.unwrap().unwrap());
        drop(plain);
        assert_drained(&pool);
    }

    #[tokio::test]
    async fn dropping_a_running_request_does_not_release_its_slots() {
        let pool = BlockingPool::new(2);
        let key = repo("hot");
        let (started, running) = oneshot::channel();
        let (finish, wait) = oneshot::channel();
        let mut request = Box::pin(blocking(
            &pool,
            BlockingOp::GetDiff.on(key.clone()),
            move || {
                started.send(()).unwrap();
                wait.blocking_recv().unwrap();
            },
        ));
        assert!(poll_once(&mut request).await.is_none());
        running.await.unwrap();
        drop(request);
        let long = pool
            .spawn(BlockingOp::MergeCommitPush.on(key.clone()), || ())
            .await;
        assert!(matches!(long, Err(XrpcError::Busy(_))));
        assert_eq!(
            blocking(&pool, BlockingOp::GetBlob.on(key), || 42)
                .await
                .unwrap(),
            42
        );
        finish.send(()).unwrap();
        let released = pool.acquire(repo("hot"), true).await.unwrap();
        drop(released);
        assert_drained(&pool);
    }

    #[tokio::test]
    async fn a_panicking_worker_releases_its_slots() {
        let pool = BlockingPool::new(2);
        let result = blocking(&pool, BlockingOp::GetDiff.on(repo("hot")), || {
            panic!("boom")
        })
        .await;
        assert!(matches!(result, Err(XrpcError::Internal(_))));
        assert_drained(&pool);
    }
}
