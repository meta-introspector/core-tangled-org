//! Phase 2's queue, in memory: SQLite can only find the oldest unblocked row with a scan.
//! Readiness is checked on pop; a row that is not ready leaves the heap until a target settles.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use crate::{facts, now};
use crate::store::{Op, State, Store};

struct Row {
    seq: i64,
    created_at: String,
    retry_after: i64,
    /// false only while a worker holds a row phase 1 has since deleted or found malformed
    pending: bool,
    in_flight: bool,
    blocked: bool,
}

/// Read off a phase 1 batch before `Store::write` consumes it, applied once that commits.
pub struct Changes(Vec<Change>);

enum Change {
    Put {
        sh_uri: String,
        seq: i64,
        created_at: String,
        pending: bool,
        deps: Vec<String>,
    },
    Delete(String),
}

impl Changes {
    pub fn of(batch: &[Op]) -> Self {
        Self(
            batch
                .iter()
                .filter_map(|op| match op {
                    Op::Put(ingested) => Some(Change::Put {
                        sh_uri: ingested.record.sh_uri().to_string(),
                        seq: ingested.record.seq,
                        created_at: ingested.record.created_at.as_str().to_owned(),
                        pending: ingested.state == State::Pending,
                        deps: ingested
                            .depends_on
                            .iter()
                            .map(|uri| uri.to_string())
                            .collect(),
                    }),
                    Op::Delete { sh_uri } => Some(Change::Delete(sh_uri.to_string())),
                    Op::Cursor(_) => None,
                })
                .collect(),
        )
    }

    pub fn apply(self, scheduler: &mut Scheduler) {
        for change in self.0 {
            match change {
                Change::Put {
                    sh_uri,
                    seq,
                    created_at,
                    pending,
                    deps,
                } => scheduler.put(sh_uri, seq, created_at, pending, deps),
                Change::Delete(sh_uri) => scheduler.delete(&sh_uri),
            }
        }
    }
}

pub enum Outcome {
    Finished,
    Deferred(i64),
    Failed,
    Blocked,
    /// the seq guard missed: phase 1 re-ingested it
    Stale,
}

#[derive(Debug, Default)]
pub struct Stats {
    pub ready: usize,
    pub waiting: usize,
    pub in_flight: usize,
    pub retrying: usize,
    pub blocked: usize,
}

#[derive(Default)]
pub struct Scheduler {
    rows: HashMap<String, Row>,
    /// not pending, blocked or failed
    terminal: HashSet<String>,
    deps: HashMap<String, Vec<String>>,
    dependents: HashMap<String, HashSet<String>>,
    ready: BinaryHeap<Reverse<(String, String, i64)>>,
    /// pulls and issues appview has no number for, handed out one at a time so ticket numbers
    /// follow `created_at`
    tickets: BinaryHeap<Reverse<(String, String, i64)>>,
    ticket_in_flight: Option<String>,
    retry: BinaryHeap<Reverse<(i64, String, i64)>>,
}

impl Scheduler {
    pub fn load(store: &Store) -> anyhow::Result<Self> {
        let mut scheduler = Self::default();
        let now = now();
        for (sh_uri, seq, created_at, retry_after) in store.pending()? {
            scheduler.queue(&sh_uri, seq, &created_at, retry_after, now);
            scheduler.rows.insert(
                sh_uri,
                Row {
                    seq,
                    created_at,
                    retry_after,
                    pending: true,
                    in_flight: false,
                    blocked: false,
                },
            );
        }
        scheduler.terminal = store.terminal()?.into_iter().collect();
        for (source, target) in store.edges()? {
            scheduler
                .dependents
                .entry(target.clone())
                .or_default()
                .insert(source.clone());
            scheduler.deps.entry(source).or_default().push(target);
        }
        Ok(scheduler)
    }

    /// An issue or pull goes first when none is in flight.
    pub fn pop(&mut self) -> Option<(String, i64)> {
        let now = now();
        while let Some(Reverse((retry_after, _, _))) = self.retry.peek()
            && *retry_after <= now
        {
            let Reverse((_, sh_uri, seq)) = self.retry.pop().expect("peeked");
            if let Some(row) = self.rows.get(&sh_uri) {
                let created_at = row.created_at.clone();
                self.push_ready(created_at, sh_uri, seq);
            }
        }
        if self.ticket_in_flight.is_none()
            && let Some((sh_uri, seq)) = self.take(true, now)
        {
            self.ticket_in_flight = Some(sh_uri.clone());
            return Some((sh_uri, seq));
        }
        self.take(false, now)
    }

    fn take(&mut self, tickets: bool, now: i64) -> Option<(String, i64)> {
        loop {
            let heap = if tickets { &mut self.tickets } else { &mut self.ready };
            let Reverse((_, sh_uri, seq)) = heap.pop()?;
            let Some(row) = self.rows.get(&sh_uri) else {
                continue;
            };
            if row.seq != seq
                || !row.pending
                || row.in_flight
                || row.retry_after > now
                || !self.is_ready(&sh_uri)
            {
                continue;
            }
            self.rows.get_mut(&sh_uri).expect("checked").in_flight = true;
            return Some((sh_uri, seq));
        }
    }

    fn push_ready(&mut self, created_at: String, sh_uri: String, seq: i64) {
        let heap = if is_counted(&sh_uri) { &mut self.tickets } else { &mut self.ready };
        heap.push(Reverse((created_at, sh_uri, seq)));
    }

    pub fn put(
        &mut self,
        sh_uri: String,
        seq: i64,
        created_at: String,
        pending: bool,
        deps: Vec<String>,
    ) {
        for target in self.deps.remove(&sh_uri).unwrap_or_default() {
            if let Some(sources) = self.dependents.get_mut(&target) {
                sources.remove(&sh_uri);
            }
        }
        for target in &deps {
            self.dependents
                .entry(target.clone())
                .or_default()
                .insert(sh_uri.clone());
        }
        if !deps.is_empty() {
            self.deps.insert(sh_uri.clone(), deps);
        }

        let in_flight = self.rows.get(&sh_uri).is_some_and(|row| row.in_flight);
        if pending || in_flight {
            if !in_flight {
                self.push_ready(created_at.clone(), sh_uri.clone(), seq);
            }
            self.rows.insert(
                sh_uri.clone(),
                Row {
                    seq,
                    created_at,
                    retry_after: 0,
                    pending,
                    in_flight,
                    blocked: false,
                },
            );
        } else {
            self.rows.remove(&sh_uri);
        }
        if pending {
            self.terminal.remove(&sh_uri);
        } else {
            self.terminal.insert(sh_uri.clone());
        }
        self.wake(&sh_uri);
        self.wake_next_action(&sh_uri);
    }

    pub fn delete(&mut self, sh_uri: &str) {
        match self.rows.get_mut(sh_uri) {
            Some(row) if row.in_flight => row.pending = false,
            Some(_) => {
                self.rows.remove(sh_uri);
            }
            None => {}
        }
        self.terminal.insert(sh_uri.to_owned());
        self.wake(sh_uri);
        self.wake_next_action(sh_uri);
    }

    pub fn done(&mut self, sh_uri: &str, seq: i64, outcome: Outcome) {
        if self.ticket_in_flight.as_deref() == Some(sh_uri) {
            self.ticket_in_flight = None;
        }
        let Some(row) = self.rows.get_mut(sh_uri) else {
            return;
        };
        row.in_flight = false;
        if row.seq != seq || matches!(outcome, Outcome::Stale) {
            // re-ingested under the worker; whatever phase 1 left is what counts
            if row.pending {
                let (created_at, seq) = (row.created_at.clone(), row.seq);
                self.push_ready(created_at, sh_uri.to_owned(), seq);
            } else {
                self.rows.remove(sh_uri);
            }
            return;
        }
        match outcome {
            Outcome::Finished => {
                self.terminal.insert(sh_uri.to_owned());
                self.rows.remove(sh_uri);
                self.wake(sh_uri);
                self.wake_next_action(sh_uri);
            }
            Outcome::Deferred(retry_after) => {
                row.retry_after = retry_after;
                self.retry
                    .push(Reverse((retry_after, sh_uri.to_owned(), seq)));
            }
            Outcome::Failed => {
                self.terminal.remove(sh_uri);
                self.rows.remove(sh_uri);
                self.wake_next_action(sh_uri);
            }
            Outcome::Blocked => row.blocked = true,
            Outcome::Stale => unreachable!(),
        }
    }

    pub fn stats(&self) -> Stats {
        let now = now();
        let mut stats = Stats::default();
        for (sh_uri, row) in &self.rows {
            if row.in_flight {
                stats.in_flight += 1;
            } else if row.retry_after > now {
                stats.retrying += 1;
            } else if row.blocked {
                stats.blocked += 1;
            } else if self.is_ready(sh_uri) {
                stats.ready += 1;
            } else {
                stats.waiting += 1;
            }
        }
        stats
    }

    fn queue(&mut self, sh_uri: &str, seq: i64, created_at: &str, retry_after: i64, now: i64) {
        if let Some(row) = self.rows.get_mut(sh_uri) {
            row.blocked = false;
        }
        if retry_after > now {
            self.retry
                .push(Reverse((retry_after, sh_uri.to_owned(), seq)));
        } else {
            self.push_ready(created_at.to_owned(), sh_uri.to_owned(), seq);
        }
    }

    /// whatever it came to; `migrate()` decides what that means for each dependent
    fn settled(&self, target: &str) -> bool {
        self.terminal.contains(target) && !self.rows.get(target).is_some_and(|row| row.pending)
    }

    fn is_ready(&self, sh_uri: &str) -> bool {
        self.deps
            .get(sh_uri)
            .is_none_or(|targets| targets.iter().all(|target| self.settled(target)))
            && !self.older_action_pending(sh_uri)
    }

    /// Actions on one ticket run one at a time, oldest first: each builds on the version the
    /// one before it left.
    fn older_action_pending(&self, sh_uri: &str) -> bool {
        let Some(row) = self.rows.get(sh_uri) else {
            return false;
        };
        if !is_action(sh_uri) {
            return false;
        }
        let key = (&row.created_at, sh_uri);
        self.deps
            .get(sh_uri)
            .into_iter()
            .flatten()
            .filter(|target| is_ticket(target))
            .filter_map(|target| self.dependents.get(target))
            .flatten()
            .any(|sibling| {
                is_action(sibling)
                    && self.rows.get(sibling).is_some_and(|other| {
                        other.pending && (&other.created_at, sibling.as_str()) < key
                    })
            })
    }

    fn wake_next_action(&mut self, sh_uri: &str) {
        if !is_action(sh_uri) {
            return;
        }
        for target in self.deps.get(sh_uri).cloned().unwrap_or_default() {
            self.wake(&target);
        }
    }

    fn wake(&mut self, target: &str) {
        if !self.settled(target) {
            return;
        }
        let Some(sources) = self.dependents.get(target) else {
            return;
        };
        let now = now();
        let woken: Vec<_> = sources
            .iter()
            .filter_map(|source| {
                let row = self.rows.get(source)?;
                (row.pending && !row.in_flight && self.is_ready(source)).then(|| {
                    (
                        source.clone(),
                        row.seq,
                        row.created_at.clone(),
                        row.retry_after,
                    )
                })
            })
            .collect();
        for (source, seq, created_at, retry_after) in woken {
            self.queue(&source, seq, &created_at, retry_after, now);
        }
    }
}

fn nsid(sh_uri: &str) -> Option<&str> {
    sh_uri.rsplitn(3, '/').nth(1)
}

/// a record that makes a new version of a ticket
fn is_action(sh_uri: &str) -> bool {
    matches!(
        nsid(sh_uri),
        Some("sh.tangled.repo.issue.state" | "sh.tangled.repo.pull.status" | "sh.tangled.label.op")
    )
}

/// a record that becomes a ticket
fn is_ticket(sh_uri: &str) -> bool {
    matches!(
        nsid(sh_uri),
        Some("sh.tangled.repo.issue" | "sh.tangled.repo.pull")
    )
}

/// a ticket that takes its number off the repo's counter
fn is_counted(sh_uri: &str) -> bool {
    is_ticket(sh_uri) && facts::issue_id(sh_uri, None).is_none()
}
