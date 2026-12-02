use std::collections::HashMap;
use std::time::Duration;

use backon::{BackoffBuilder as _, ExponentialBackoff, ExponentialBuilder};
use futures::StreamExt as _;
use futures::stream;
use gix_hash::ObjectId;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::did::Did;
use tokio::time::{Instant, sleep_until};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::heads::RepoHeads;
use crate::index::LanguageIndex;
use crate::source::{Fetched, LanguageSource};

const RETRY_MIN: Duration = Duration::from_secs(2);
const RETRY_MAX: Duration = Duration::from_secs(120);
const GIVE_UP_AFTER: Duration = Duration::from_secs(30 * 60);
const CONCURRENCY: usize = 8;

const BACKOFF: ExponentialBuilder = ExponentialBuilder::new()
    .with_min_delay(RETRY_MIN)
    .with_max_delay(RETRY_MAX)
    .without_max_times()
    .with_total_delay(Some(GIVE_UP_AFTER));

#[derive(Debug)]
struct Job {
    head: ObjectId,
    attempt: usize,
    due: Instant,
    backoff: ExponentialBackoff,
}

impl Job {
    fn new(head: ObjectId, now: Instant) -> Self {
        Self {
            head,
            attempt: 0,
            due: now,
            backoff: BACKOFF.build(),
        }
    }

    fn retry(&mut self, now: Instant) -> bool {
        let Some(delay) = self.backoff.next() else {
            return false;
        };
        self.attempt += 1;
        self.due = now + delay;
        true
    }
}

pub trait LiveIndex: Sync {
    fn refresh(&self, repo: &Did, head: Option<ObjectId>) -> bool;
    fn apply(&self, repo: &Did, head: ObjectId, sizes: Vec<(SmolStr, i64)>);
}

impl LiveIndex for LanguageIndex {
    fn refresh(&self, repo: &Did, head: Option<ObjectId>) -> bool {
        match head {
            None => {
                if self.remove(repo) {
                    debug!(%repo, "default branch is gone, dropped its languages");
                }
                false
            }
            Some(head) => self.commit(repo) != Some(head),
        }
    }

    fn apply(&self, repo: &Did, head: ObjectId, sizes: Vec<(SmolStr, i64)>) {
        let entry = self.apply(
            repo,
            head,
            sizes.iter().map(|(name, size)| (name.as_str(), *size)),
        );
        let primary = entry.primary().map(|id| self.language(id).name);
        debug!(
            %repo,
            commit = %head,
            primary = primary.as_deref().unwrap_or("none"),
            languages = entry.sizes.len(),
            "updated repo languages",
        );
    }
}

pub async fn run_live(
    source: &dyn LanguageSource,
    index: &dyn LiveIndex,
    heads: &RepoHeads,
    cancel: &CancellationToken,
) {
    let mut jobs: HashMap<Did, Job> = HashMap::new();
    loop {
        schedule(index, heads, &mut jobs, Instant::now());
        tokio::select! {
            () = cancel.cancelled() => return,
            () = refresh_due(source, index, &mut jobs, Instant::now()) => {}
        }

        let next_due = jobs.values().map(|job| job.due).min();
        tokio::select! {
            () = cancel.cancelled() => return,
            () = heads.changed() => {}
            () = sleep_until(next_due.unwrap_or_else(Instant::now)), if next_due.is_some() => {}
        }
    }
}

fn schedule(index: &dyn LiveIndex, heads: &RepoHeads, jobs: &mut HashMap<Did, Job>, now: Instant) {
    for (repo, head) in heads.drain() {
        if index.refresh(&repo, head)
            && let Some(head) = head
        {
            debug!(%repo, %head, "default branch moved, refreshing languages");
            jobs.insert(repo, Job::new(head, now));
        } else {
            jobs.remove(&repo);
        }
    }
}

async fn refresh_due(
    source: &dyn LanguageSource,
    index: &dyn LiveIndex,
    jobs: &mut HashMap<Did, Job>,
    now: Instant,
) {
    let due: Vec<(Did, Job)> = jobs.extract_if(|_, job| job.due <= now).collect();
    if due.is_empty() {
        return;
    }
    let results: Vec<(Did, Job, Fetched)> = stream::iter(due)
        .map(|(repo, job)| async move {
            debug!(%repo, head = %job.head, attempt = job.attempt, "asking the mirror for languages");
            let fetched = source.languages(&repo, job.head).await;
            (repo, job, fetched)
        })
        .buffer_unordered(CONCURRENCY)
        .collect()
        .await;

    let now = Instant::now();
    for (repo, mut job, fetched) in results {
        let reason = match fetched {
            Fetched::Languages(sizes) => {
                index.apply(&repo, job.head, sizes);
                continue;
            }
            Fetched::NotReady(error) => {
                debug!(%repo, head = %job.head, %error, "mirror hasn't indexed the head yet");
                error
            }
            Fetched::Failed(error) => {
                warn!(%repo, head = %job.head, %error, "fetching languages failed");
                "failed".into()
            }
        };
        if job.retry(now) {
            debug!(%repo, head = %job.head, retry_in = ?(job.due - now), "retrying languages later");
            jobs.insert(repo, job);
        } else {
            info!(%repo, %reason, "gave up waiting on the mirror for languages");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Scripted, did, oid};

    fn rust() -> Fetched {
        Fetched::Languages(vec![("Rust".into(), 10), ("Nix".into(), 2)])
    }

    async fn tick(
        source: &Scripted,
        index: &LanguageIndex,
        heads: &RepoHeads,
        jobs: &mut HashMap<Did, Job>,
    ) {
        schedule(index, heads, jobs, Instant::now());
        refresh_due(source, index, jobs, Instant::now()).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_head_is_fetched_and_applied() {
        let (source, index, heads) = (
            Scripted::answering(vec![rust()]),
            LanguageIndex::new(),
            RepoHeads::new(),
        );
        let mut jobs = HashMap::new();
        heads.observe(did("repo"), Some(oid('a')));
        tick(&source, &index, &heads, &mut jobs).await;
        assert_eq!(source.asked(), [(did("repo"), oid('a'))]);
        assert_eq!(index.commit(&did("repo")), Some(oid('a')));
        assert_eq!(index.primary(&did("repo")).unwrap().name, "Rust");
        assert!(jobs.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_head_the_index_has_is_not_fetched() {
        let (source, index, heads) = (
            Scripted::answering(vec![]),
            LanguageIndex::new(),
            RepoHeads::new(),
        );
        let mut jobs = HashMap::new();
        index.apply(&did("repo"), oid('a'), [("Rust", 1)]);
        heads.observe(did("repo"), Some(oid('a')));
        tick(&source, &index, &heads, &mut jobs).await;
        assert!(source.asked().is_empty());
        assert!(jobs.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn an_unindexed_head_is_retried_until_the_mirror_has_it() {
        let source = Scripted::answering(vec![Fetched::NotReady("NotIndexed".into()), rust()]);
        let (index, heads) = (LanguageIndex::new(), RepoHeads::new());
        let mut jobs = HashMap::new();
        heads.observe(did("repo"), Some(oid('a')));
        tick(&source, &index, &heads, &mut jobs).await;
        assert!(index.get(&did("repo")).is_none());
        assert_eq!(jobs[&did("repo")].attempt, 1);

        tick(&source, &index, &heads, &mut jobs).await;
        assert_eq!(source.asked().len(), 1, "the retry waits for its delay");

        tokio::time::advance(RETRY_MIN).await;
        tick(&source, &index, &heads, &mut jobs).await;
        assert_eq!(source.asked().len(), 2);
        assert_eq!(index.commit(&did("repo")), Some(oid('a')));
    }

    #[tokio::test(start_paused = true)]
    async fn a_newer_head_replaces_a_pending_retry() {
        let source = Scripted::answering(vec![Fetched::NotReady("RefNotFound".into()), rust()]);
        let (index, heads) = (LanguageIndex::new(), RepoHeads::new());
        let mut jobs = HashMap::new();
        heads.observe(did("repo"), Some(oid('a')));
        tick(&source, &index, &heads, &mut jobs).await;
        heads.observe(did("repo"), Some(oid('d')));
        tick(&source, &index, &heads, &mut jobs).await;
        assert_eq!(source.asked()[1], (did("repo"), oid('d')));
        assert_eq!(index.commit(&did("repo")), Some(oid('d')));
        assert!(jobs.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_vanished_default_branch_drops_the_languages() {
        let (source, index, heads) = (
            Scripted::answering(vec![]),
            LanguageIndex::new(),
            RepoHeads::new(),
        );
        let mut jobs = HashMap::new();
        index.apply(&did("repo"), oid('a'), [("Rust", 1)]);
        heads.observe(did("repo"), None);
        tick(&source, &index, &heads, &mut jobs).await;
        assert!(index.get(&did("repo")).is_none());
    }

    #[test]
    fn retries_stop_after_the_give_up_window() {
        let now = Instant::now();
        let mut job = Job::new(oid('a'), now);
        while job.retry(job.due) {}
        let waited = job.due - now;
        assert!(waited <= GIVE_UP_AFTER);
        assert!(waited + RETRY_MAX > GIVE_UP_AFTER);
    }
}
