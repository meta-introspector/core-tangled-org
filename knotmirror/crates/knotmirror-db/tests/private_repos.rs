use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use jacquard_common::deps::bytes::Bytes;
use jacquard_common::types::did::Did;
use knotmirror_db::{Db, GitRefs, RefsUpsert};

const OWNER: &str = "did:plc:owner";
const KNOT: &str = "https://knot.example/";

async fn test_db() -> Option<Db> {
    let Ok(url) = std::env::var("KNOTMIRROR_TEST_DATABASE_URL") else {
        return None;
    };
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = format!(
        "private_repos_{}_{}",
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

fn owner() -> Did {
    Did::new_owned(OWNER).unwrap()
}

async fn held(db: &Db) -> Did {
    let did = owner();
    db.upsert_private_repo(&did, KNOT, None).await.unwrap();
    did
}

async fn only_pending(db: &Db) -> knotmirror_db::PrivateRepoRow {
    let mut rows = db.pending_private_repos(i64::MAX, 10).await.unwrap();
    assert_eq!(rows.len(), 1);
    rows.remove(0)
}

#[tokio::test]
async fn a_held_repo_is_pending_until_a_sync_of_its_version_lands() {
    let Some(db) = test_db().await else { return };
    let did = held(&db).await;

    let first = only_pending(&db).await;
    assert!(db.mark_private_synced(&first, "main").await.unwrap());
    assert!(
        db.pending_private_repos(i64::MAX, 10)
            .await
            .unwrap()
            .is_empty()
    );

    assert!(db.queue_private_repo(&did).await.unwrap());
    let queued = only_pending(&db).await;
    assert!(queued.version > first.version);
}

#[tokio::test]
async fn a_sync_that_started_before_a_notice_does_not_count() {
    let Some(db) = test_db().await else { return };
    let did = held(&db).await;
    let started = only_pending(&db).await;

    db.queue_private_repo(&did).await.unwrap();

    assert!(!db.mark_private_synced(&started, "main").await.unwrap());
    assert_eq!(only_pending(&db).await.did, did);
}

#[tokio::test]
async fn a_dropped_repo_stays_dropped_when_its_sync_finishes() {
    let Some(db) = test_db().await else { return };
    let did = held(&db).await;
    let started = only_pending(&db).await;

    assert!(db.drop_private_repo(&did).await.unwrap());
    assert!(!db.mark_private_synced(&started, "main").await.unwrap());

    assert!(!db.has_private_repo(&did).await.unwrap());
    assert!(db.private_repos().await.unwrap().is_empty());
    assert!(!db.drop_private_repo(&did).await.unwrap());
}

#[tokio::test]
async fn queueing_a_repo_that_is_not_held_holds_nothing() {
    let Some(db) = test_db().await else { return };
    assert!(!db.queue_private_repo(&owner()).await.unwrap());
    assert!(db.private_repos().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_failed_sync_waits_for_its_retry_time() {
    let Some(db) = test_db().await else { return };
    held(&db).await;
    let row = only_pending(&db).await;

    db.mark_private_failed(&row, "knot said no", 1_000)
        .await
        .unwrap();

    assert!(db.pending_private_repos(999, 10).await.unwrap().is_empty());
    let retry = db.pending_private_repos(1_000, 10).await.unwrap();
    assert_eq!(retry.len(), 1);
    assert_eq!(retry[0].retry_count, 1);
}

#[tokio::test]
async fn the_public_workers_never_see_a_private_repo() {
    let Some(db) = test_db().await else { return };
    let did = held(&db).await;
    let row = only_pending(&db).await;
    db.mark_private_synced(&row, "main").await.unwrap();

    assert!(db.pending_repos(i64::MAX, 10).await.unwrap().is_empty());
    assert!(db.active_repos().await.unwrap().is_empty());
    assert!(db.pending_index(i64::MAX, 10).await.unwrap().is_empty());
    assert!(db.pending_activity(i64::MAX, 10).await.unwrap().is_empty());
    assert!(db.repo_state_counts(i64::MAX, 12).await.unwrap().is_empty());
    assert!(db.has_private_repo(&did).await.unwrap());
}

#[tokio::test]
async fn a_repo_with_a_live_public_record_counts_as_published() {
    let Some(db) = test_db().await else { return };
    let did = held(&db).await;
    assert!(db.published_private_repos().await.unwrap().is_empty());

    db.upsert_refs(RefsUpsert {
        did: &did,
        refs_cid: "bafyrefs",
        refs: &GitRefs {
            default_branch: "main".into(),
            refs: Bytes::new(),
        },
    })
    .await
    .unwrap();
    assert_eq!(
        db.published_private_repos().await.unwrap(),
        vec![did.clone()]
    );

    db.mark_deleted(&did).await.unwrap();
    assert!(db.published_private_repos().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_knot_can_only_drop_or_renew_what_it_still_holds() {
    let Some(db) = test_db().await else { return };
    let did = held(&db).await;
    let elsewhere = "https://other.example/";
    let lease = chrono::DateTime::from_timestamp(chrono::Utc::now().timestamp() + 86_400, 0);

    assert!(!db.drop_private_repo_from(&did, elsewhere).await.unwrap());
    assert!(!db.renew_private_repo(&did, elsewhere, lease).await.unwrap());
    let row = db.private_repos().await.unwrap().remove(0);
    assert_eq!(row.lease_expires_at, None);

    assert!(db.renew_private_repo(&did, KNOT, lease).await.unwrap());
    let row = db.private_repos().await.unwrap().remove(0);
    assert_eq!(row.lease_expires_at, lease);
    assert!(db.drop_private_repo_from(&did, KNOT).await.unwrap());
    assert!(db.private_repos().await.unwrap().is_empty());
}
