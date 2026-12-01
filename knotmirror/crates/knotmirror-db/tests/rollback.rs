mod common;

use common::test_db;
use jacquard_common::deps::bytes::Bytes;
use jacquard_common::types::did::Did;
use knotmirror_db::{GitRefs, RefsUpsert};

#[tokio::test]
async fn rollback_ignores_private_migrations_without_changing_private_rows() {
    let Some(db) = test_db().await else { return };
    let public = Did::new_static("did:plc:public").unwrap();
    db.set_cursor(99).await.unwrap();
    db.upsert_refs(RefsUpsert {
        did: &public,
        refs_cid: "bafyfixture",
        refs: &GitRefs {
            default_branch: "main".into(),
            refs: Bytes::from_static(b"refs"),
        },
    })
    .await
    .unwrap();

    // sqlx needs the exact migration bytes to check their stored hashes.
    let mut private = sqlx::migrate!("./tests/private_migrations");
    private
        .set_ignore_missing(true)
        .run(db.pool())
        .await
        .unwrap();
    sqlx::query(
        "insert into private_repos (did, knot) values ('did:plc:hidden', 'did:web:knot.test')",
    )
    .execute(db.pool())
    .await
    .unwrap();
    sqlx::query("insert into private_repo_languages (did, language, size) values ('did:plc:hidden', 'Rust', 10)")
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query("insert into notify_registrations (did, endpoint, token_hash) values ('did:plc:viewer', 'https://viewer.test/notify', 'hash')")
        .execute(db.pool())
        .await
        .unwrap();

    db.migrate().await.unwrap();
    assert_eq!(db.cursor().await.unwrap(), Some(99));
    let pending = db.pending_repos(i64::MAX, 10).await.unwrap();
    let [row] = pending.as_slice() else {
        panic!("expected one public repo")
    };
    assert_eq!(row.did, public);
    assert_eq!(row.refs_cid, "bafyfixture");
    assert_eq!(row.refs.default_branch, "main");
    assert_eq!(&row.refs.refs[..], b"refs");
    db.set_cursor(100).await.unwrap();

    private.run(db.pool()).await.unwrap();
    assert_eq!(db.cursor().await.unwrap(), Some(100));
    let repo: String = sqlx::query_scalar("select did from private_repos")
        .fetch_one(db.pool())
        .await
        .unwrap();
    let viewer: String = sqlx::query_scalar("select did from notify_registrations")
        .fetch_one(db.pool())
        .await
        .unwrap();
    let language: String = sqlx::query_scalar("select language from private_repo_languages")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(repo, "did:plc:hidden");
    assert_eq!(language, "Rust");
    assert_eq!(viewer, "did:plc:viewer");
}
