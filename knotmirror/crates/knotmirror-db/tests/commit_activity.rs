use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Months, NaiveDate};
use jacquard_common::deps::bytes::Bytes;
use jacquard_common::types::did::Did;
use knotmirror_db::{CommitActivity, Db, GitRefs, MonthWindow, RefsUpsert};

const ACTOR: &str = "did:plc:actor";

async fn test_db() -> Option<Db> {
    let Ok(url) = std::env::var("KNOTMIRROR_TEST_DATABASE_URL") else {
        return None;
    };
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = format!(
        "commit_activity_{}_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_micros(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let admin = Db::connect(&url, 1).await.unwrap();
    sqlx::query(sqlx::AssertSqlSafe(format!("create database {name}")))
        .execute(admin.pool())
        .await
        .unwrap();
    let mut url = url::Url::parse(&url).unwrap();
    url.set_path(&name);
    let db = Db::connect(url.as_str(), 4).await.unwrap();
    db.migrate().await.unwrap();
    Some(db)
}

fn commit(oid: u8, committer: &str, month: NaiveDate) -> CommitActivity {
    CommitActivity {
        oid: vec![oid; 20],
        repo: Did::new_static("did:plc:repo").unwrap(),
        committer: committer.to_owned(),
        committed_at: month.and_hms_opt(0, 0, 0).unwrap().and_utc()
            + chrono::TimeDelta::seconds(oid.into()),
        month,
        subject: format!("commit {oid:02x}"),
    }
}

async fn synced_repo(db: &Db, did: &Did) {
    db.upsert_refs(RefsUpsert {
        did,
        refs_cid: "bafyrefs",
        refs: &GitRefs {
            default_branch: "main".into(),
            refs: Bytes::new(),
        },
    })
    .await
    .unwrap();
    sync_pending(db, did).await;
}

async fn sync_pending(db: &Db, did: &Did) {
    let row = db
        .pending_repos(i64::MAX, 10)
        .await
        .unwrap()
        .into_iter()
        .find(|row| &row.did == did)
        .unwrap();
    db.mark_synced(&row, None).await.unwrap();
}

#[tokio::test]
async fn a_commit_counts_once_however_often_it_is_seen() {
    let Some(db) = test_db().await else { return };
    let month = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
    let commits = [
        commit(0xaa, ACTOR, month),
        commit(0xbb, "person@example.com", month),
        commit(0xcc, "person@example.com", month),
    ];
    assert_eq!(db.save_commit_activity(&commits).await.unwrap(), 3);
    assert_eq!(db.save_commit_activity(&commits).await.unwrap(), 0);

    let committers = [ACTOR.to_owned(), "person@example.com".to_owned()];
    let counts = db
        .commit_counts(&committers, month, month + Months::new(1), 24)
        .await
        .unwrap();
    assert_eq!(counts, [(month, 3)]);
    let counts = db
        .commit_counts(&committers[1..], month, month + Months::new(1), 24)
        .await
        .unwrap();
    assert_eq!(counts, [(month, 2)]);
}

#[tokio::test]
async fn details_fill_in_without_counting_again() {
    let Some(db) = test_db().await else { return };
    let month = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
    sqlx::query("insert into seen_commits (oid, month) values ($1, $2)")
        .bind(vec![0xaa_u8; 20])
        .bind(month)
        .execute(db.pool())
        .await
        .unwrap();
    let commits = [commit(0xaa, ACTOR, month), commit(0xbb, ACTOR, month)];
    assert_eq!(db.save_commit_activity(&commits).await.unwrap(), 1);

    let committers = [ACTOR.to_owned()];
    let before = month + Months::new(1);
    assert_eq!(
        db.commit_counts(&committers, month, before, 24)
            .await
            .unwrap(),
        [(month, 1)]
    );
    let recent = db
        .recent_commits(&committers, month, before, 50)
        .await
        .unwrap();
    assert_eq!(
        recent.iter().map(|c| c.oid[0]).collect::<Vec<_>>(),
        [0xbb, 0xaa]
    );
    assert_eq!(recent[0].subject, "commit bb");
}

#[tokio::test]
async fn commits_group_by_repo_and_keep_the_newest_per_repo() {
    let Some(db) = test_db().await else { return };
    let month = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
    let in_repo = |oid, repo: &'static str| CommitActivity {
        repo: Did::new_static(repo).unwrap(),
        ..commit(oid, ACTOR, month)
    };
    db.save_commit_activity(&[
        in_repo(1, "did:plc:core"),
        in_repo(2, "did:plc:core"),
        in_repo(3, "did:plc:hop"),
        commit(4, "someone@else.example", month),
    ])
    .await
    .unwrap();

    let committers = [ACTOR.to_owned()];
    let before = month + Months::new(1);
    let counts = db
        .repo_commit_counts(&committers, month, before, 10)
        .await
        .unwrap();
    assert_eq!(
        counts
            .iter()
            .map(|c| (c.repo.as_str(), c.commits, c.month_repos))
            .collect::<Vec<_>>(),
        [("did:plc:core", 2, 2), ("did:plc:hop", 1, 2)]
    );
    let busiest = db
        .repo_commit_counts(&committers, month, before, 1)
        .await
        .unwrap();
    assert_eq!(
        busiest
            .iter()
            .map(|c| (c.repo.as_str(), c.commits, c.month_repos))
            .collect::<Vec<_>>(),
        [("did:plc:core", 2, 2)]
    );
    let recent = db
        .recent_commits(&committers, month, before, 1)
        .await
        .unwrap();
    assert_eq!(
        recent
            .iter()
            .map(|c| (c.repo.as_str(), c.oid[0]))
            .collect::<Vec<_>>(),
        [("did:plc:hop", 3), ("did:plc:core", 2)]
    );
}

#[tokio::test]
async fn a_synced_repo_is_counted_until_its_next_sync() {
    let Some(db) = test_db().await else { return };
    let did = Did::new_owned("did:plc:repo").unwrap();
    synced_repo(&db, &did).await;

    let pending = db.pending_activity(i64::MAX, 10).await.unwrap();
    assert_eq!(pending.len(), 1, "an already mirrored repo is backfilled");
    assert!(pending[0].tips.is_empty());

    let tips = ["d".repeat(40)];
    db.finish_activity(&did, pending[0].synced_at, &tips)
        .await
        .unwrap();
    assert!(db.pending_activity(i64::MAX, 10).await.unwrap().is_empty());

    db.bump_rev(&did, "3lrev").await.unwrap();
    sync_pending(&db, &did).await;
    let pending = db.pending_activity(i64::MAX, 10).await.unwrap();
    assert_eq!(pending.len(), 1, "a new sync queues the repo again");
    assert_eq!(pending[0].tips, tips);
}

#[tokio::test]
async fn a_failed_count_waits_out_its_backoff() {
    let Some(db) = test_db().await else { return };
    let did = Did::new_owned("did:plc:repo").unwrap();
    synced_repo(&db, &did).await;
    db.mark_activity_failed(&did, "boom", 1_000).await.unwrap();
    assert!(db.pending_activity(999, 10).await.unwrap().is_empty());
    let pending = db.pending_activity(1_000, 10).await.unwrap();
    assert_eq!(pending[0].retry_count, 1);
}

#[tokio::test]
async fn pruning_drops_months_before_the_window() {
    let Some(db) = test_db().await else { return };
    let current = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
    let old = current - Months::new(24);
    db.save_commit_activity(&[commit(0xee, ACTOR, old), commit(0xff, ACTOR, current)])
        .await
        .unwrap();
    db.prune_commit_activity(current - Months::new(23))
        .await
        .unwrap();

    for query in [
        "select count(*) from seen_commits",
        "select count(*) from commit_counts",
    ] {
        let rows: i64 = sqlx::query_scalar(query)
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(rows, 1, "{query}");
    }
}

#[test]
fn the_window_ends_with_the_current_utc_month() {
    let at = |s: &str| {
        chrono::DateTime::parse_from_rfc3339(s)
            .unwrap()
            .timestamp_micros()
    };
    let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
    let window = MonthWindow::ending_at(at("2026-03-31T23:30:00-05:00"), 24);
    assert_eq!(window.since, day(2024, 5, 1));
    assert_eq!(window.before, day(2026, 5, 1));
    assert_eq!(
        MonthWindow::ending_at(at("2026-03-01T00:00:00Z"), 1),
        MonthWindow {
            since: day(2026, 3, 1),
            before: day(2026, 4, 1)
        }
    );

    let seconds = |s: &str| at(s) / 1_000_000;
    assert_eq!(
        window.month_of(seconds("2026-04-30T23:59:59Z")),
        Some(day(2026, 4, 1))
    );
    assert_eq!(window.month_of(seconds("2026-05-01T00:00:00Z")), None);
    assert_eq!(
        window.month_of(seconds("2024-05-01T00:00:00Z")),
        Some(day(2024, 5, 1))
    );
    assert_eq!(window.month_of(seconds("2024-04-30T23:59:59Z")), None);
}
