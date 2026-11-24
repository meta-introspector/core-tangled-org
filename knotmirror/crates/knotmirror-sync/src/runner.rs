use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bobbin_runtime::Clock;
use jacquard_common::types::did::Did;
use knotmirror_db::DbError;
use knotmirror_types::{backoff_us, now_us};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};
use tokio_util::task::TaskTracker;
use tracing::{Instrument as _, Span, error};

use crate::admission::BackfillAdmission;
use crate::{BATCH_SIZE, DEFER_HOLD_US};

pub(crate) enum Outcome<L> {
    Landed(L),
    /// unlike a failure, this doesn't bump the retry count
    Deferred,
    Dropped,
}

pub(crate) trait Queue: Send + Sync + 'static {
    type Row: Send + Sync + 'static;
    type Landed: Send + Sync;
    type Error: std::fmt::Display + Send;

    fn did(row: &Self::Row) -> &Did;
    fn retry_count(row: &Self::Row) -> i32;

    fn due(
        &self,
        now_us: i64,
        limit: i64,
    ) -> impl Future<Output = Result<Vec<Self::Row>, DbError>> + Send;

    /// dropping it early lets another repo start while this one still syncs
    fn sync(
        &self,
        row: &Self::Row,
        admission: &BackfillAdmission,
        permit: OwnedSemaphorePermit,
    ) -> impl Future<Output = Result<Outcome<Self::Landed>, Self::Error>> + Send;

    fn landed(
        &self,
        row: &Self::Row,
        landed: &Self::Landed,
    ) -> impl Future<Output = Result<(), DbError>> + Send;

    fn deferred(
        &self,
        row: &Self::Row,
        retry_after_us: i64,
    ) -> impl Future<Output = Result<(), DbError>> + Send;

    fn failed(
        &self,
        row: &Self::Row,
        error: &str,
        retry_after_us: i64,
    ) -> impl Future<Output = Result<(), DbError>> + Send;

    fn span(&self, _row: &Self::Row) -> Span {
        Span::none()
    }

    fn entered(&self) {}

    fn left(&self) {}

    fn finished(
        &self,
        _row: &Self::Row,
        _result: Result<&Outcome<Self::Landed>, &Self::Error>,
        _elapsed: Duration,
    ) {
    }
}

pub(crate) struct Runner<Q: Queue> {
    queue: Arc<Q>,
    clock: Arc<dyn Clock>,
    semaphore: Arc<Semaphore>,
    admission: BackfillAdmission,
    in_flight: Arc<scc::HashSet<Did>>,
    /// a finish during a busy scan isn't lost because notify_one keeps a permit
    drained: Arc<Notify>,
    tasks: TaskTracker,
}

struct InFlight<Q: Queue> {
    did: Did,
    set: Arc<scc::HashSet<Did>>,
    queue: Arc<Q>,
}

impl<Q: Queue> Drop for InFlight<Q> {
    fn drop(&mut self) {
        let _ = self.set.remove_sync(&self.did);
        self.queue.left();
    }
}

impl<Q: Queue> Runner<Q> {
    pub(crate) fn new(
        queue: Arc<Q>,
        clock: Arc<dyn Clock>,
        concurrency: usize,
        per_knot_concurrency: usize,
    ) -> Self {
        Self {
            queue,
            clock,
            semaphore: Arc::new(Semaphore::new(concurrency)),
            admission: BackfillAdmission::new(concurrency, per_knot_concurrency),
            in_flight: Arc::new(scc::HashSet::new()),
            drained: Arc::new(Notify::new()),
            tasks: TaskTracker::new(),
        }
    }

    pub(crate) fn drained(&self) -> &Notify {
        &self.drained
    }

    pub(crate) async fn spawn_due(&self) -> Result<usize, DbError> {
        let mut spawned = 0;
        for row in self.queue.due(now_us(&*self.clock), BATCH_SIZE).await? {
            let did = Q::did(&row);
            if self.in_flight.contains_sync(did) {
                continue;
            }
            let Ok(permit) = self.semaphore.clone().try_acquire_owned() else {
                break;
            };
            // get the permit first, or a full limit leaves the repo marked running forever
            if self.in_flight.insert_sync(did.clone()).is_err() {
                break;
            }
            self.queue.entered();
            let in_flight = InFlight {
                did: did.clone(),
                set: self.in_flight.clone(),
                queue: self.queue.clone(),
            };
            let span = self.queue.span(&row).or_current();
            self.tasks.spawn(
                run_task(
                    self.queue.clone(),
                    self.clock.clone(),
                    self.admission.clone(),
                    self.drained.clone(),
                    in_flight,
                    row,
                    permit,
                )
                .instrument(span),
            );
            spawned += 1;
        }
        Ok(spawned)
    }

    #[cfg(test)]
    pub(crate) async fn idle(&self) {
        self.tasks.close();
        self.tasks.wait().await;
        self.tasks.reopen();
    }
}

async fn run_task<Q: Queue>(
    queue: Arc<Q>,
    clock: Arc<dyn Clock>,
    admission: BackfillAdmission,
    drained: Arc<Notify>,
    in_flight: InFlight<Q>,
    row: Q::Row,
    permit: OwnedSemaphorePermit,
) {
    let started = Instant::now();
    let result = queue.sync(&row, &admission, permit).await;
    queue.finished(&row, result.as_ref(), started.elapsed());

    let write = match &result {
        Ok(Outcome::Landed(landed)) => queue.landed(&row, landed).await,
        Ok(Outcome::Deferred) => queue.deferred(&row, now_us(&*clock) + DEFER_HOLD_US).await,
        Ok(Outcome::Dropped) => Ok(()),
        Err(e) => {
            let retry_after = now_us(&*clock) + backoff_us(Q::retry_count(&row));
            queue.failed(&row, &e.to_string(), retry_after).await
        }
    };
    if let Err(e) = write {
        error!(error = %e, "recording sync outcome failed");
    }

    // drop before notifying, or the scan it wakes still sees the repo as running
    drop(in_flight);
    drained.notify_one();
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bobbin_runtime::SystemClock;
    use tokio::sync::watch;

    use super::*;

    #[derive(Clone, Copy)]
    enum Answer {
        Land(u32),
        Defer,
        Drop,
        Fail,
    }

    struct Row {
        did: Did,
        retries: i32,
    }

    struct Fake {
        rows: Vec<(Row, Answer)>,
        gate: watch::Sender<bool>,
        started: watch::Sender<usize>,
        finished: Mutex<HashSet<Did>>,
        writes: Mutex<Vec<String>>,
        /// the fake never marks a row done, and when this is set finished rows come back as due
        repeats: bool,
        /// tests raise this to make rows due one at a time
        shown: AtomicUsize,
    }

    impl Fake {
        fn new(answers: &[(&str, Answer)], open: bool, repeats: bool) -> Arc<Self> {
            let rows = answers
                .iter()
                .map(|(name, answer)| {
                    let did = Did::new_owned(format!("did:plc:{name}")).unwrap();
                    (Row { did, retries: 2 }, *answer)
                })
                .collect();
            Arc::new(Self {
                rows,
                gate: watch::channel(open).0,
                started: watch::channel(0).0,
                finished: Mutex::default(),
                writes: Mutex::default(),
                repeats,
                shown: AtomicUsize::new(usize::MAX),
            })
        }

        fn writes(&self) -> Vec<String> {
            let mut writes = self.writes.lock().unwrap().clone();
            writes.sort();
            writes
        }

        async fn started(&self, count: usize) {
            let mut started = self.started.subscribe();
            tokio::time::timeout(Duration::from_secs(5), started.wait_for(|n| *n >= count))
                .await
                .expect("the syncs didn't start")
                .unwrap();
        }
    }

    impl Queue for Fake {
        type Row = Row;
        type Landed = u32;
        type Error = String;

        fn did(row: &Row) -> &Did {
            &row.did
        }

        fn retry_count(row: &Row) -> i32 {
            row.retries
        }

        async fn due(&self, _now_us: i64, _limit: i64) -> Result<Vec<Row>, DbError> {
            let finished = self.finished.lock().unwrap();
            Ok(self
                .rows
                .iter()
                .take(self.shown.load(Ordering::SeqCst))
                .filter(|(row, _)| self.repeats || !finished.contains(&row.did))
                .map(|(row, _)| Row {
                    did: row.did.clone(),
                    retries: row.retries,
                })
                .collect())
        }

        async fn sync(
            &self,
            row: &Row,
            _admission: &BackfillAdmission,
            _permit: OwnedSemaphorePermit,
        ) -> Result<Outcome<u32>, String> {
            self.started.send_modify(|n| *n += 1);
            let _ = self.gate.subscribe().wait_for(|open| *open).await;
            let (_, answer) = self.rows.iter().find(|(r, _)| r.did == row.did).unwrap();
            match answer {
                Answer::Land(payload) => Ok(Outcome::Landed(*payload)),
                Answer::Defer => Ok(Outcome::Deferred),
                Answer::Drop => Ok(Outcome::Dropped),
                Answer::Fail => Err("boom".to_owned()),
            }
        }

        async fn landed(&self, row: &Row, landed: &u32) -> Result<(), DbError> {
            self.writes
                .lock()
                .unwrap()
                .push(format!("landed {} {landed}", row.did));
            Ok(())
        }

        async fn deferred(&self, row: &Row, retry_after_us: i64) -> Result<(), DbError> {
            self.writes
                .lock()
                .unwrap()
                .push(format!("deferred {} {retry_after_us}", row.did));
            Ok(())
        }

        async fn failed(&self, row: &Row, error: &str, retry_after_us: i64) -> Result<(), DbError> {
            self.writes
                .lock()
                .unwrap()
                .push(format!("failed {} {error} {retry_after_us}", row.did));
            Ok(())
        }

        fn finished(&self, row: &Row, _: Result<&Outcome<u32>, &String>, _: Duration) {
            self.finished.lock().unwrap().insert(row.did.clone());
        }
    }

    fn runner(fake: &Arc<Fake>, concurrency: usize) -> Runner<Fake> {
        Runner::new(fake.clone(), Arc::new(SystemClock::new()), concurrency, 4)
    }

    #[tokio::test]
    async fn a_running_repo_is_not_started_twice() {
        let fake = Fake::new(
            &[("a", Answer::Land(1)), ("b", Answer::Land(2))],
            false,
            true,
        );
        let runner = runner(&fake, 8);
        fake.shown.store(1, Ordering::SeqCst);

        assert_eq!(runner.spawn_due().await.unwrap(), 1);
        fake.started(1).await;
        assert_eq!(runner.spawn_due().await.unwrap(), 0);
        assert_eq!(*fake.started.borrow(), 1);
        fake.shown.store(2, Ordering::SeqCst);
        assert_eq!(runner.spawn_due().await.unwrap(), 1);
        fake.started(2).await;
        assert_eq!(*fake.started.borrow(), 2);
    }

    #[tokio::test]
    async fn the_limit_holds_and_a_finished_task_wakes_the_scan_for_the_next_repo() {
        let answers = [
            ("a", Answer::Land(1)),
            ("b", Answer::Land(2)),
            ("c", Answer::Land(3)),
        ];
        let fake = Fake::new(&answers, false, false);
        let runner = runner(&fake, 2);

        assert_eq!(runner.spawn_due().await.unwrap(), 2);
        assert_eq!(runner.spawn_due().await.unwrap(), 0);
        fake.started(2).await;
        assert_eq!(*fake.started.borrow(), 2);

        fake.gate.send_replace(true);
        let all = async {
            while fake.finished.lock().unwrap().len() < 3 {
                runner.drained().notified().await;
                runner.spawn_due().await.unwrap();
            }
        };
        tokio::time::timeout(Duration::from_secs(5), all)
            .await
            .expect("the scan wasn't woken for the last repo");
        runner.idle().await;
        assert_eq!(fake.writes().len(), 3);
    }

    #[tokio::test]
    async fn each_outcome_is_recorded_once() {
        let answers = [
            ("a", Answer::Land(7)),
            ("b", Answer::Defer),
            ("c", Answer::Drop),
            ("d", Answer::Fail),
        ];
        let fake = Fake::new(&answers, true, false);
        let runner = runner(&fake, 8);
        let before = now_us(&SystemClock::new());

        assert_eq!(runner.spawn_due().await.unwrap(), 4);
        runner.idle().await;

        let writes = fake.writes();
        assert_eq!(writes.len(), 3, "{writes:?}");
        assert_eq!(writes[2], "landed did:plc:a 7");
        let at = |write: &str| -> i64 { write.rsplit(' ').next().unwrap().parse().unwrap() };
        assert!(at(&writes[0]) >= before + DEFER_HOLD_US, "{writes:?}");
        assert!(writes[0].starts_with("deferred did:plc:b "));
        assert!(writes[1].starts_with("failed did:plc:d boom "));
        assert!(at(&writes[1]) >= before + backoff_us(2), "{writes:?}");
        assert_eq!(fake.finished.lock().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn a_repo_is_free_to_run_again_when_the_scan_is_woken() {
        let fake = Fake::new(&[("a", Answer::Land(1))], true, true);
        let runner = runner(&fake, 8);

        assert_eq!(runner.spawn_due().await.unwrap(), 1);
        tokio::time::timeout(Duration::from_secs(5), runner.drained().notified())
            .await
            .expect("a finished task didn't wake the scan");
        assert_eq!(runner.spawn_due().await.unwrap(), 1);
    }
}
