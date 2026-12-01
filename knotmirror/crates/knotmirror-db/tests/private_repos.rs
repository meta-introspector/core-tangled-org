use jacquard_common::deps::bytes::Bytes;
use jacquard_common::types::did::Did;
use knotmirror_db::test_support::test_db;
use knotmirror_db::{Db, GitRefs, RefsUpsert};

const OWNER: &str = "did:plc:owner";
const KNOT: &str = "https://knot.example/";
const HEAD: &str = "1111111111111111111111111111111111111111";
const NEXT: &str = "2222222222222222222222222222222222222222";

fn owner() -> Did {
    Did::new_owned(OWNER).unwrap()
}

async fn held(db: &Db) -> Did {
    let did = owner();
    db.upsert_private_repo(&did, KNOT, None).await.unwrap();
    did
}

async fn landed(db: &Db, head: &str) -> Did {
    let did = held(db).await;
    let row = only_pending(db).await;
    assert!(
        db.mark_private_synced(&row, "main", Some(head))
            .await
            .unwrap()
    );
    did
}

async fn language_rows(db: &Db) -> i64 {
    sqlx::query_scalar("select count(*) from private_repo_languages")
        .fetch_one(db.pool())
        .await
        .unwrap()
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
    assert!(db.mark_private_synced(&first, "main", None).await.unwrap());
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

    assert!(
        !db.mark_private_synced(&started, "main", None)
            .await
            .unwrap()
    );
    assert_eq!(only_pending(&db).await.did, did);
}

#[tokio::test]
async fn a_dropped_repo_stays_dropped_when_its_sync_finishes() {
    let Some(db) = test_db().await else { return };
    let did = held(&db).await;
    let started = only_pending(&db).await;

    assert!(db.drop_private_repo(&did).await.unwrap());
    assert!(
        !db.mark_private_synced(&started, "main", None)
            .await
            .unwrap()
    );

    assert!(!db.has_private_repo_from(&did, KNOT).await.unwrap());
    assert!(db.private_repos().await.unwrap().is_empty());
    assert!(!db.drop_private_repo(&did).await.unwrap());
}

#[tokio::test]
async fn a_sync_from_before_a_drop_does_not_count_once_the_repo_is_held_again() {
    let Some(db) = test_db().await else { return };
    let did = held(&db).await;
    db.queue_private_repo(&did).await.unwrap();
    let started = only_pending(&db).await;

    db.drop_private_repo(&did).await.unwrap();
    held(&db).await;
    db.queue_private_repo(&did).await.unwrap();

    assert!(
        !db.mark_private_synced(&started, "main", None)
            .await
            .unwrap()
    );
    assert_eq!(only_pending(&db).await.did, did);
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
    db.mark_private_synced(&row, "main", Some(HEAD))
        .await
        .unwrap();

    assert!(db.pending_repos(i64::MAX, 10).await.unwrap().is_empty());
    assert!(db.active_repos().await.unwrap().is_empty());
    assert!(db.pending_index(i64::MAX, 10).await.unwrap().is_empty());
    db.set_private_languages(&did, Some(HEAD), &[("Rust".to_owned(), 10)])
        .await
        .unwrap();
    assert_eq!(db.indexed_languages(&did, HEAD).await.unwrap(), None);
    let listed = db.indexed_languages_page(None, 100).await.unwrap();
    assert!(listed.repos.is_empty() && listed.next.is_none());
    assert!(db.pending_activity(i64::MAX, 10).await.unwrap().is_empty());
    assert!(db.repo_state_counts(i64::MAX, 12).await.unwrap().is_empty());
    assert!(db.has_private_repo_from(&did, KNOT).await.unwrap());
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

#[tokio::test]
async fn a_landed_head_waits_for_the_index_until_its_languages_are_stored() {
    let Some(db) = test_db().await else { return };
    let did = landed(&db, HEAD).await;

    let due = db.pending_private_index(i64::MAX, 10).await.unwrap();
    let [row] = due.as_slice() else {
        panic!("expected one repo to index: {due:?}")
    };
    assert_eq!(row.did, did);
    assert_eq!(row.default_branch_commit.as_deref(), Some(HEAD));
    assert_eq!(
        db.private_indexed_languages(&did, HEAD).await.unwrap(),
        None
    );

    let langs = vec![("Rust".to_owned(), 10), ("Nix".to_owned(), 3)];
    db.set_private_languages(&did, Some(HEAD), &langs)
        .await
        .unwrap();
    assert!(
        db.pending_private_index(i64::MAX, 10)
            .await
            .unwrap()
            .is_empty()
    );
    let mut stored = db
        .private_indexed_languages(&did, HEAD)
        .await
        .unwrap()
        .unwrap();
    stored.sort();
    assert_eq!(stored, vec![("Nix".to_owned(), 3), ("Rust".to_owned(), 10)]);
    assert_eq!(
        db.private_indexed_languages(&did, NEXT).await.unwrap(),
        None
    );
}

#[tokio::test]
async fn a_head_with_no_languages_still_counts_as_indexed() {
    let Some(db) = test_db().await else { return };
    let did = landed(&db, HEAD).await;
    db.set_private_languages(&did, Some(HEAD), &[])
        .await
        .unwrap();
    assert_eq!(
        db.private_indexed_languages(&did, HEAD).await.unwrap(),
        Some(Vec::new())
    );
}

#[tokio::test]
async fn languages_for_a_head_that_moved_mid_index_are_dropped() {
    let Some(db) = test_db().await else { return };
    let did = landed(&db, HEAD).await;
    db.queue_private_repo(&did).await.unwrap();
    let row = only_pending(&db).await;
    db.mark_private_synced(&row, "main", Some(NEXT))
        .await
        .unwrap();

    db.set_private_languages(&did, Some(HEAD), &[("Rust".to_owned(), 10)])
        .await
        .unwrap();
    db.mark_private_index_failed(&did, Some(HEAD), "stale", i64::MAX)
        .await
        .unwrap();

    assert_eq!(
        db.private_indexed_languages(&did, HEAD).await.unwrap(),
        None
    );
    assert_eq!(language_rows(&db).await, 0);
    let due = db.pending_private_index(i64::MAX, 10).await.unwrap();
    assert_eq!(due[0].default_branch_commit.as_deref(), Some(NEXT));
    assert_eq!(due[0].index_retry_count, 0);
}

#[tokio::test]
async fn a_failed_index_waits_for_its_retry_time() {
    let Some(db) = test_db().await else { return };
    let did = landed(&db, HEAD).await;

    db.mark_private_index_failed(&did, Some(HEAD), "too big", 1_000)
        .await
        .unwrap();

    assert!(db.pending_private_index(999, 10).await.unwrap().is_empty());
    let retry = db.pending_private_index(1_000, 10).await.unwrap();
    assert_eq!(retry[0].index_retry_count, 1);
}

#[tokio::test]
async fn a_dropped_repo_takes_its_languages_with_it() {
    let Some(db) = test_db().await else { return };
    let langs = [("Rust".to_owned(), 10)];

    let did = landed(&db, HEAD).await;
    db.set_private_languages(&did, Some(HEAD), &langs)
        .await
        .unwrap();
    assert_eq!(language_rows(&db).await, 1);
    assert!(db.drop_private_repo(&did).await.unwrap());
    assert_eq!(language_rows(&db).await, 0);
    db.set_private_languages(&did, Some(HEAD), &langs)
        .await
        .unwrap();
    assert_eq!(language_rows(&db).await, 0);

    let did = landed(&db, HEAD).await;
    assert_eq!(
        db.private_indexed_languages(&did, HEAD).await.unwrap(),
        None
    );
    db.set_private_languages(&did, Some(HEAD), &langs)
        .await
        .unwrap();
    assert!(db.drop_private_repo_from(&did, KNOT).await.unwrap());
    assert_eq!(language_rows(&db).await, 0);
    assert_eq!(
        db.private_indexed_languages(&did, HEAD).await.unwrap(),
        None
    );
}
