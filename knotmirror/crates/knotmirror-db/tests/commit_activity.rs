use chrono::{Months, NaiveDate};
use jacquard_common::deps::bytes::Bytes;
use jacquard_common::types::did::Did;
use knotmirror_db::test_support::test_db;
use knotmirror_db::{CommitActivity, Db, GitRefs, MonthWindow, RefsUpsert};

const ACTOR: &str = "did:plc:actor";

fn commit(oid: u8, author: &str, month: NaiveDate) -> CommitActivity {
    CommitActivity {
        oid: vec![oid; 20],
        repo: Did::new_static("did:plc:repo").unwrap(),
        author: author.to_owned(),
        authored_at: month.and_hms_opt(0, 0, 0).unwrap().and_utc()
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
    synced_repo(&db, &commits[0].repo).await;
    assert_eq!(db.save_commit_activity(&commits).await.unwrap(), 3);
    assert_eq!(db.save_commit_activity(&commits).await.unwrap(), 0);

    let authors = [ACTOR.to_owned(), "person@example.com".to_owned()];
    let counts = db
        .commit_counts(&authors, month, month + Months::new(1), 24)
        .await
        .unwrap();
    assert_eq!(counts, [(month, 3)]);
    let counts = db
        .commit_counts(&authors[1..], month, month + Months::new(1), 24)
        .await
        .unwrap();
    assert_eq!(counts, [(month, 2)]);
}

#[tokio::test]
async fn commits_group_by_the_repos_they_were_found_in() {
    let Some(db) = test_db().await else { return };
    let month = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
    let in_repo = |oid, repo: &'static str| CommitActivity {
        repo: Did::new_static(repo).unwrap(),
        ..commit(oid, ACTOR, month)
    };
    for repo in ["did:plc:core", "did:plc:fork", "did:plc:repo"] {
        synced_repo(&db, &Did::new_static(repo).unwrap()).await;
    }
    let saved = db
        .save_commit_activity(&[
            in_repo(1, "did:plc:core"),
            in_repo(2, "did:plc:core"),
            in_repo(5, "did:plc:core"),
            commit(4, "someone@else.example", month),
        ])
        .await
        .unwrap();
    assert_eq!(saved, 4);
    let saved = db
        .save_commit_activity(&[in_repo(2, "did:plc:fork"), in_repo(3, "did:plc:fork")])
        .await
        .unwrap();
    assert_eq!(saved, 1, "a commit already seen in another repo is not new");

    let authors = [ACTOR.to_owned()];
    let before = month + Months::new(1);
    assert_eq!(
        db.commit_counts(&authors, month, before, 24).await.unwrap(),
        [(month, 4)]
    );
    let repos = |dids: &[Did]| dids.iter().map(Did::as_str).collect::<Vec<_>>().join(",");
    let groups = db.commit_groups(&authors, month, before, 10).await.unwrap();
    assert_eq!(
        groups
            .iter()
            .map(|g| (repos(&g.repos), g.commits))
            .collect::<Vec<_>>(),
        [
            ("did:plc:core".to_owned(), 2),
            ("did:plc:core,did:plc:fork".to_owned(), 1),
            ("did:plc:fork".to_owned(), 1),
        ]
    );
    let busiest = db.commit_groups(&authors, month, before, 1).await.unwrap();
    assert_eq!(busiest.len(), 1);
    assert_eq!(repos(&busiest[0].repos), "did:plc:core");
    let recent = db.recent_commits(&authors, month, before, 1).await.unwrap();
    assert_eq!(
        recent
            .iter()
            .map(|c| (repos(&c.repos), c.oid[0]))
            .collect::<Vec<_>>(),
        [
            ("did:plc:core".to_owned(), 5),
            ("did:plc:fork".to_owned(), 3),
            ("did:plc:core,did:plc:fork".to_owned(), 2),
        ]
    );
}

#[tokio::test]
async fn activity_only_counts_commits_in_existing_repos() {
    let Some(db) = test_db().await else { return };
    let month = NaiveDate::from_ymd_opt(2026, 9, 1).unwrap();
    let before = month + Months::new(1);
    let authors = [ACTOR.to_owned()];
    let deleted = commit(1, ACTOR, month);
    let shared = commit(2, ACTOR, month);
    let fork = Did::new_static("did:plc:fork").unwrap();
    synced_repo(&db, &deleted.repo).await;
    synced_repo(&db, &fork).await;
    let deleted_repo = deleted.repo.clone();
    db.save_commit_activity(&[
        deleted,
        shared.clone(),
        CommitActivity {
            repo: fork.clone(),
            ..shared
        },
    ])
    .await
    .unwrap();
    assert_eq!(
        db.commit_counts(&authors, month, before, 24).await.unwrap(),
        [(month, 2)]
    );

    db.mark_deleted(&deleted_repo).await.unwrap();
    assert_eq!(
        db.commit_counts(&authors, month, before, 24).await.unwrap(),
        [(month, 1)]
    );
    let groups = db.commit_groups(&authors, month, before, 10).await.unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(
        (groups[0].repos.as_slice(), groups[0].commits),
        (std::slice::from_ref(&fork), 1)
    );
    let recent = db
        .recent_commits(&authors, month, before, 10)
        .await
        .unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].repos, [fork]);
    assert_eq!(recent[0].oid, vec![2; 20]);
    assert_eq!(recent[0].subject, "commit 02");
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
async fn a_rev_seen_while_inactive_is_pending_when_the_account_returns() {
    let Some(db) = test_db().await else { return };
    let inactive = Did::new_owned("did:plc:inactive").unwrap();
    let active = Did::new_owned("did:plc:active").unwrap();
    synced_repo(&db, &inactive).await;
    synced_repo(&db, &active).await;

    assert!(db.set_account_active(&inactive, false).await.unwrap());
    assert!(db.bump_rev(&inactive, "3lrev").await.unwrap());
    assert!(db.bump_rev(&active, "3lrev").await.unwrap());

    let pending = db.pending_repos(i64::MAX, 10).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].did, active);
    assert_eq!(pending[0].atproto_rev.as_deref(), Some("3lrev"));

    assert!(db.set_account_active(&inactive, true).await.unwrap());
    let pending = db.pending_repos(i64::MAX, 10).await.unwrap();
    let restored = pending.iter().find(|row| row.did == inactive).unwrap();
    assert_eq!(restored.atproto_rev.as_deref(), Some("3lrev"));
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

    for query in ["select count(*) from seen_commits"] {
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
