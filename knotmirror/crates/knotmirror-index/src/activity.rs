use std::sync::Arc;
use std::time::Duration;

use bobbin_runtime::Clock;
use chrono::DateTime;
use gix::ObjectId;
use jacquard_common::types::did::Did;
use knotmirror_db::{ACTIVITY_MONTHS, ActivityRow, CommitActivity, Db, DbError, MonthWindow};
use knotmirror_git::layout::Layout;
use knotmirror_types::{backoff_us, now_us};
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};

const BATCH_SIZE: i64 = 64;
const SAVE_CHUNK: usize = 1_000;
const MAX_AUTHOR_LEN: usize = 2_048;
const MAX_SUBJECT_CHARS: usize = 200;
const PRUNE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

pub struct ActivityRuntime {
    pub db: Db,
    pub clock: Arc<dyn Clock>,
    pub cancel: CancellationToken,
    pub layout: Layout,
}

pub async fn run(poll_interval: Duration, rt: ActivityRuntime) {
    info!("commit activity worker started");
    let mut next_prune = rt.clock.now_instant();

    while !rt.cancel.is_cancelled() {
        if rt.clock.now_instant() >= next_prune {
            let window = MonthWindow::ending_at(now_us(&*rt.clock), ACTIVITY_MONTHS);
            match rt.db.prune_commit_activity(window.since).await {
                Ok(()) => next_prune = rt.clock.now_instant() + PRUNE_INTERVAL,
                Err(error) => warn!(%error, "pruning old commit activity failed"),
            }
        }

        let rows = rt
            .db
            .pending_activity(now_us(&*rt.clock), BATCH_SIZE)
            .await
            .unwrap_or_else(|error| {
                warn!(%error, "listing repos due for commit counting failed");
                Vec::new()
            });
        if rows.is_empty() {
            tokio::select! {
                () = rt.cancel.cancelled() => break,
                () = rt.clock.sleep(poll_interval) => {}
            }
        }
        for row in rows {
            if rt.cancel.is_cancelled() {
                break;
            }
            count_repo(&rt, row).await;
        }
    }

    info!("commit activity worker stopped");
}

async fn count_repo(rt: &ActivityRuntime, row: ActivityRow) {
    let path = rt.layout.repo_path(&row.did);
    let window = MonthWindow::ending_at(now_us(&*rt.clock), ACTIVITY_MONTHS);
    let counted = row.tips.clone();
    let did = row.did.clone();
    let scanned = tokio::task::spawn_blocking(move || {
        let repo = gix::open(path).map_err(|e| e.to_string())?;
        scan(&repo, &did, &counted, window)
    })
    .await
    .unwrap_or_else(|_| Err("commit scan panicked".to_owned()));

    let write = match scanned {
        Ok(scan) => save(&rt.db, &row, scan).await,
        Err(e) => {
            rt.db
                .mark_activity_failed(
                    &row.did,
                    &e,
                    now_us(&*rt.clock) + backoff_us(row.retry_count),
                )
                .await
        }
    };
    if let Err(e) = write {
        error!(did = %row.did, error = %e, "recording commit activity failed");
    }
}

async fn save(db: &Db, row: &ActivityRow, scan: Scan) -> Result<(), DbError> {
    let mut new = 0;
    for chunk in scan.commits.chunks(SAVE_CHUNK) {
        new += db.save_commit_activity(chunk).await?;
    }
    db.finish_activity(&row.did, row.synced_at, &scan.tips)
        .await?;
    debug!(did = %row.did, commits = scan.commits.len(), new, "counted commits");
    Ok(())
}

#[derive(Debug)]
pub struct Scan {
    pub tips: Vec<String>,
    pub commits: Vec<CommitActivity>,
}

/// a counted tip that no longer exists is ignored, which walks its history again
pub fn scan(
    repo: &gix::Repository,
    did: &Did,
    counted: &[String],
    window: MonthWindow,
) -> Result<Scan, String> {
    let mut tips = Vec::new();
    for reference in repo
        .references()
        .map_err(|e| e.to_string())?
        .prefixed("refs/heads/")
        .map_err(|e| e.to_string())?
    {
        tips.push(
            reference
                .map_err(|e| e.to_string())?
                .into_fully_peeled_id()
                .map_err(|e| e.to_string())?
                .detach(),
        );
    }
    tips.sort_unstable();
    tips.dedup();

    let hidden = counted
        .iter()
        .filter_map(|tip| ObjectId::from_hex(tip.as_bytes()).ok())
        .filter(|tip| repo.has_object(tip));
    let mut commits = Vec::new();
    if !tips.is_empty() {
        let walk = repo
            .rev_walk(tips.iter().copied())
            .with_hidden(hidden)
            .all()
            .map_err(|e| e.to_string())?;
        for info in walk {
            let info = info.map_err(|e| e.to_string())?;
            let commit = info.object().map_err(|e| e.to_string())?;
            let author = commit.author().map_err(|e| e.to_string())?;
            let Some((seconds, month)) = author
                .time()
                .ok()
                .and_then(|time| Some((time.seconds, window.month_of(time.seconds)?)))
            else {
                continue;
            };
            let Some(authored_at) = DateTime::from_timestamp(seconds, 0) else {
                continue;
            };
            let Some(author) = normalize_author(&author.email.to_string()) else {
                continue;
            };
            let subject = commit
                .message()
                .map(|message| subject_of(&message.summary().to_string()))
                .unwrap_or_default();
            commits.push(CommitActivity {
                oid: info.id.as_bytes().to_vec(),
                repo: did.clone(),
                author,
                authored_at,
                month,
                subject,
            });
        }
    }

    Ok(Scan {
        tips: tips.iter().map(ToString::to_string).collect(),
        commits,
    })
}

fn subject_of(summary: &str) -> String {
    summary
        .trim()
        .replace('\0', "")
        .chars()
        .take(MAX_SUBJECT_CHARS)
        .collect()
}

/// dids keep their case and emails get lowercased
fn normalize_author(email: &str) -> Option<String> {
    let email = email.trim();
    if email.is_empty() || email.len() > MAX_AUTHOR_LEN {
        return None;
    }
    Some(match Did::new(email) {
        Ok(did) => did.as_str().to_owned(),
        Err(_) => email.to_lowercase(),
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use chrono::{Days, Months, NaiveDate, Utc};

    use super::*;

    fn git(dir: &Path, env: &[(&str, &str)], args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .envs(env.iter().copied())
            .output()
            .expect("run git");
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    fn commit(dir: &Path, file: &str, author: &str, at: NaiveDate) {
        std::fs::write(dir.join(file), file).unwrap();
        git(dir, &[], &["add", file]);
        let date = at.and_hms_opt(12, 0, 0).unwrap().and_utc().to_rfc3339();
        let committed = (at + Days::new(3))
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_utc()
            .to_rfc3339();
        git(
            dir,
            &[
                ("GIT_AUTHOR_NAME", "author"),
                ("GIT_AUTHOR_EMAIL", author),
                ("GIT_AUTHOR_DATE", &date),
                ("GIT_COMMITTER_NAME", "committer"),
                ("GIT_COMMITTER_EMAIL", "not-the-author@example.com"),
                ("GIT_COMMITTER_DATE", &committed),
            ],
            &["commit", "-q", "-m", file],
        );
    }

    struct Fixture {
        dir: tempfile::TempDir,
        current: NaiveDate,
        window: MonthWindow,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let now = Utc::now();
            let window = MonthWindow::ending_at(now.timestamp_micros(), ACTIVITY_MONTHS);
            let current = window.before - Months::new(1);
            let day = |months| current - Months::new(months) + Days::new(1);
            let path = dir.path();
            git(path, &[], &["init", "-q", "-b", "main"]);
            commit(path, "base", "did:plc:alice", day(2));
            git(path, &[], &["branch", "feature"]);
            commit(path, "main", "did:plc:alice", day(0));
            git(path, &[], &["checkout", "-q", "feature"]);
            commit(path, "feature", "did:plc:bob", day(1));
            git(path, &[], &["checkout", "-q", "main"]);
            Self {
                dir,
                current,
                window,
            }
        }

        fn scan(&self, counted: &[String]) -> Scan {
            scan(
                &gix::open(self.dir.path()).unwrap(),
                &Did::new_static("did:plc:repo").unwrap(),
                counted,
                self.window,
            )
            .unwrap()
        }

        fn commit(&self, file: &str, author: &str) {
            commit(self.dir.path(), file, author, self.current + Days::new(2));
        }
    }

    fn counted(scan: &Scan) -> Vec<(String, NaiveDate)> {
        let mut counted: Vec<_> = scan
            .commits
            .iter()
            .map(|c| (c.author.clone(), c.month))
            .collect();
        counted.sort();
        counted
    }

    #[test]
    fn every_branch_counts_under_its_author_and_utc_month() {
        let fixture = Fixture::new();
        let scan = fixture.scan(&[]);
        let month = |months| fixture.current - Months::new(months);
        assert_eq!(
            counted(&scan),
            [
                ("did:plc:alice".to_owned(), month(2)),
                ("did:plc:alice".to_owned(), month(0)),
                ("did:plc:bob".to_owned(), month(1)),
            ]
        );
        assert_eq!(scan.tips.len(), 2);
    }

    #[test]
    fn counted_tips_hide_their_history() {
        let fixture = Fixture::new();
        let before = fixture.scan(&[]);
        fixture.commit("new", "did:plc:carol");
        let scan = fixture.scan(&before.tips);
        assert_eq!(
            counted(&scan),
            [("did:plc:carol".to_owned(), fixture.current)]
        );
    }

    #[test]
    fn commits_carry_their_repo_subject_and_time() {
        let fixture = Fixture::new();
        let scan = fixture.scan(&[]);
        let main = scan
            .commits
            .iter()
            .find(|c| c.subject == "main")
            .expect("main commit scanned");
        assert_eq!(main.repo.as_str(), "did:plc:repo");
        assert_eq!(
            main.authored_at.date_naive(),
            fixture.current + Days::new(1)
        );
    }

    #[test]
    fn a_vanished_counted_tip_walks_everything_again() {
        let fixture = Fixture::new();
        let scan = fixture.scan(&["f".repeat(40), "not hex".to_owned()]);
        assert_eq!(scan.commits.len(), 3);
    }

    #[test]
    fn a_branch_sharing_a_tip_is_walked_once() {
        let fixture = Fixture::new();
        git(fixture.dir.path(), &[], &["branch", "same-as-main", "main"]);
        let scan = fixture.scan(&[]);
        assert_eq!(scan.commits.len(), 3);
        assert_eq!(scan.tips.len(), 2);
    }

    #[test]
    fn emails_are_lowercased_and_old_commits_skipped() {
        let fixture = Fixture::new();
        fixture.commit("upper", "Person@Example.COM");
        commit(
            fixture.dir.path(),
            "ancient",
            "person@example.com",
            fixture.window.since - Days::new(1),
        );
        let scan = fixture.scan(&[]);
        assert!(
            counted(&scan).contains(&("person@example.com".to_owned(), fixture.current)),
            "{scan:?}"
        );
        assert_eq!(scan.commits.len(), 4);
    }

    #[tokio::test]
    async fn a_database_error_in_a_pass_leaves_the_worker_running_for_the_next_pass() {
        use bobbin_runtime::SystemClock;
        use jacquard_common::deps::bytes::Bytes;
        use knotmirror_db::test_support::test_db;
        use knotmirror_db::{GitRefs, RefsUpsert};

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
        sqlx::query("update repos set state = 'active'")
            .execute(db.pool())
            .await
            .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let runtime = ActivityRuntime {
            db: db.clone(),
            clock: Arc::new(SystemClock::new()),
            cancel: cancel.clone(),
            layout: Layout::new(dir.path().to_path_buf()),
        };

        sqlx::query("alter table repos rename to repos_away")
            .execute(db.pool())
            .await
            .unwrap();
        let mut task = tokio::spawn(run(Duration::from_millis(10), runtime));
        let exited = tokio::time::timeout(Duration::from_millis(300), &mut task).await;
        assert!(exited.is_err(), "the worker exited with {exited:?}");

        sqlx::query("alter table repos_away rename to repos")
            .execute(db.pool())
            .await
            .unwrap();
        let retried = async {
            loop {
                let retries: i32 = sqlx::query_scalar("select activity_retry_count from repos")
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
            .expect("the next pass never counted the repo");
        cancel.cancel();
        task.await.unwrap();
    }
}
