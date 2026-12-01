use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bobbin_runtime::Clock;
use jacquard_common::types::did::Did;
use knotmirror_db::{Db, IndexRow};
use knotmirror_git::layout::{Layout, PrivateLayout};
use knotmirror_types::{backoff_us, now_us};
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
    /// set when the mirror holds private repos
    pub private: Option<PrivateLayout>,
    pub notify: Arc<Notify>,
}

/// where a repo's languages are kept. a private repo's never go in the public table
#[derive(Clone, Copy, Debug)]
enum Store {
    Public,
    Private,
}

struct Job {
    db: Db,
    clock: Arc<dyn Clock>,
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
        langs_timeout: config.langs_timeout,
    });
    let semaphore = Arc::new(Semaphore::new(config.concurrency));
    let in_flight: Arc<scc::HashSet<Did>> = Arc::new(scc::HashSet::new());
    let drained = Arc::new(Notify::new());

    loop {
        if rt.cancel.is_cancelled() {
            break;
        }

        let mut spawned = 0;
        for (store, path, row) in due(&rt).await {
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
            let span = tracing::info_span!("index", did = %row.did, ?store);
            tokio::spawn(
                async move {
                    let _guard = guard;
                    let _permit = permit;
                    job.run(store, path, row).await;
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

async fn due(rt: &IndexRuntime) -> Vec<(Store, PathBuf, IndexRow)> {
    let now = now_us(&*rt.clock);
    let listed = |rows: Result<Vec<IndexRow>, _>| {
        rows.unwrap_or_else(|error| {
            warn!(%error, "listing repos due for indexing failed");
            Vec::new()
        })
    };
    let public = listed(rt.db.pending_index(now, BATCH_SIZE).await);
    let mut due: Vec<_> = public
        .into_iter()
        .map(|row| (Store::Public, rt.layout.repo_path(&row.did), row))
        .collect();
    if let Some(private) = &rt.private {
        let held = listed(rt.db.pending_private_index(now, BATCH_SIZE).await);
        due.extend(
            held.into_iter()
                .map(|row| (Store::Private, private.repo_path(&row.did), row)),
        );
    }
    due
}

impl Job {
    async fn run(&self, store: Store, path: PathBuf, row: IndexRow) {
        let commit = row.default_branch_commit.as_deref();

        let langs = match commit {
            Some(commit) => index_languages(path, commit, self.langs_timeout).await,
            None => Ok(Vec::new()),
        };
        let retry_after_us = now_us(&*self.clock) + backoff_us(row.index_retry_count);
        let write = match (store, langs) {
            (Store::Public, Ok(langs)) => self.db.set_languages(&row.did, commit, &langs).await,
            (Store::Private, Ok(langs)) => {
                self.db
                    .set_private_languages(&row.did, commit, &langs)
                    .await
            }
            (Store::Public, Err(e)) => {
                self.db
                    .mark_index_failed(&row.did, commit, &e, retry_after_us)
                    .await
            }
            (Store::Private, Err(e)) => {
                self.db
                    .mark_private_index_failed(&row.did, commit, &e, retry_after_us)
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
    use std::path::Path;
    use std::process::Command;

    use bobbin_runtime::SystemClock;
    use jacquard_common::deps::bytes::Bytes;
    use knotmirror_db::test_support::test_db;
    use knotmirror_db::{GitRefs, RefsUpsert};

    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .expect("run git");
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[tokio::test]
    async fn a_landed_private_repo_is_indexed_apart_from_the_public_index() {
        let Some(db) = test_db().await else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("lib.rs"), "pub fn quince() -> u32 {\n    1\n}\n").unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", "quince"]);
        let head = git(&work, &["rev-parse", "HEAD"]);
        let private = PrivateLayout::new(dir.path().join("private"));
        let did = Did::new_owned("did:plc:bbbbbbbbbbbbbbbbbbbbbbbb").unwrap();
        let bare = private.repo_path(&did);
        git(
            dir.path(),
            &[
                "clone",
                "-q",
                "--bare",
                work.to_str().unwrap(),
                bare.to_str().unwrap(),
            ],
        );
        db.upsert_private_repo(&did, "https://knot.test/", None)
            .await
            .unwrap();
        let row = db
            .pending_private_repos(i64::MAX, 1)
            .await
            .unwrap()
            .remove(0);
        db.mark_private_synced(&row, "main", Some(&head))
            .await
            .unwrap();

        let cancel = CancellationToken::new();
        let config = IndexConfig {
            concurrency: 1,
            poll_interval: Duration::from_millis(10),
            langs_timeout: Duration::from_secs(10),
        };
        let runtime = IndexRuntime {
            db: db.clone(),
            clock: Arc::new(SystemClock::new()),
            cancel: cancel.clone(),
            layout: Layout::new(dir.path().join("public")),
            private: Some(private),
            notify: Arc::default(),
        };
        let task = tokio::spawn(run(config, runtime));
        let indexed = async {
            loop {
                if let Some(langs) = db.private_indexed_languages(&did, &head).await.unwrap() {
                    break langs;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let langs = tokio::time::timeout(Duration::from_secs(10), indexed)
            .await
            .expect("the private repo was never indexed");
        cancel.cancel();
        task.await.unwrap();

        let names: Vec<&str> = langs.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["Rust"]);
        let public: i64 = sqlx::query_scalar("select count(*) from repo_languages")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(public, 0);
        assert!(db.indexed_languages(&did, &head).await.unwrap().is_none());
        let listed = db.indexed_languages_page(None, 100).await.unwrap();
        assert!(listed.repos.is_empty());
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
            private: None,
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
