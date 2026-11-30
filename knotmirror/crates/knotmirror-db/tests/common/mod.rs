use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use knotmirror_db::Db;

pub async fn test_db() -> Option<Db> {
    let Ok(url) = std::env::var("KNOTMIRROR_TEST_DATABASE_URL") else {
        return None;
    };
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = format!(
        "knotmirror_db_{}_{}",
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
