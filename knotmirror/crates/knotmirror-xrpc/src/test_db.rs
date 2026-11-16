//! without the env var, every db test returns early and passes without checking anything

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use knotmirror_db::{Db, DbError};

pub(crate) async fn test_db() -> Option<Db> {
    let Ok(url) = std::env::var("KNOTMIRROR_TEST_DATABASE_URL") else {
        return None;
    };
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = format!(
        "knotmirror_xrpc_{}_{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_micros(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let admin = connect_with_retry(&url, 1).await;
    sqlx::query(sqlx::AssertSqlSafe(format!("create database {name}")))
        .execute(admin.pool())
        .await
        .unwrap();
    let mut url = reqwest::Url::parse(&url).unwrap();
    url.set_path(&name);
    let db = connect_with_retry(url.as_str(), 4).await;
    db.migrate().await.unwrap();
    Some(db)
}

async fn connect_with_retry(url: &str, max_connections: u32) -> Db {
    let mut backoff = Duration::from_millis(250);
    for _ in 0..5 {
        match Db::connect(url, max_connections).await {
            Ok(db) => return db,
            Err(DbError::Connection(err)) => {
                tracing::warn!("connect to {url} timed out ({err}), retrying");
                tokio::time::sleep(backoff).await;
            }
            Err(err) => panic!("connect to {url}: {err}"),
        }
        backoff *= 2;
    }
    Db::connect(url, max_connections).await.unwrap()
}
