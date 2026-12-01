use crate::{Db, DbError};

// stop asking a healthy knot to retry long before it gives up on the mirror
const FAILED_FOR_US: i64 = 60 * 60 * 1_000_000;
const PER_DID_CAP: usize = 16;

type StoredRegistration = (i64, String, Vec<u8>, Option<i64>);

pub struct NotifyRegistration {
    pub id: i64,
    pub did: String,
    pub endpoint: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NotifySave {
    Created,
    Unchanged,
    Full,
    Superseded,
}

impl Db {
    pub async fn retain_notify_services(&self, dids: &[String]) -> Result<(), DbError> {
        sqlx::query("delete from notify_registrations where not (did = any($1))")
            .bind(dids)
            .execute(&self.0)
            .await?;
        Ok(())
    }

    pub async fn notify_registration_version(
        &self,
        did: &str,
        endpoint: &str,
        token_hash: &[u8],
    ) -> Result<Option<(i64, bool)>, DbError> {
        Ok(sqlx::query_as(
            "select id, token_hash = $3 from notify_registrations where did = $1 and endpoint = $2",
        )
        .bind(did)
        .bind(endpoint)
        .bind(token_hash)
        .fetch_optional(&self.0)
        .await?)
    }

    pub async fn save_notify_registration(
        &self,
        did: &str,
        endpoint: &str,
        token_hash: &[u8],
        expected: Option<i64>,
    ) -> Result<NotifySave, DbError> {
        let mut tx = self.0.begin().await?;
        // lock even when this did has no rows yet
        sqlx::query("select pg_advisory_xact_lock(hashtextextended('notify:' || $1, 0))")
            .bind(did)
            .execute(&mut *tx)
            .await?;
        let rows = sqlx::query_as::<_, StoredRegistration>(
            "select id, endpoint, token_hash, failed_since_us
               from notify_registrations where did = $1 for update",
        )
        .bind(did)
        .fetch_all(&mut *tx)
        .await?;
        let current = rows.iter().find(|(_, url, _, _)| url == endpoint);
        if current.is_some_and(|(_, _, old_hash, _)| old_hash == token_hash) {
            return Ok(NotifySave::Unchanged);
        }
        if current.map(|(id, _, _, _)| *id) != expected {
            return Ok(NotifySave::Superseded);
        }
        if current.is_none() && rows.len() >= PER_DID_CAP {
            let oldest = rows
                .iter()
                .filter_map(|(id, _, _, failed)| failed.map(|at| (at, id)))
                .min();
            let Some((_, id)) = oldest else {
                return Ok(NotifySave::Full);
            };
            sqlx::query("delete from notify_registrations where id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query(
            "insert into notify_registrations (did, endpoint, token_hash) values ($1, $2, $3)
             on conflict (did, endpoint) do update
                set id = default, token_hash = excluded.token_hash, failed_since_us = null",
        )
        .bind(did)
        .bind(endpoint)
        .bind(token_hash)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(NotifySave::Created)
    }

    pub async fn notify_registrations(
        &self,
        dids: &[&str],
    ) -> Result<Vec<NotifyRegistration>, DbError> {
        if dids.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query_as::<_, (i64, String, String)>(
            "select id, did, endpoint from notify_registrations
              where did = any($1)",
        )
        .bind(dids)
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, did, endpoint)| NotifyRegistration { id, did, endpoint })
            .collect())
    }

    pub async fn record_notify_success(&self, id: i64) -> Result<(), DbError> {
        sqlx::query(
            "update notify_registrations set failed_since_us = null
              where id = $1 and failed_since_us is not null",
        )
        .bind(id)
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn record_notify_failure(&self, id: i64, now_us: i64) -> Result<bool, DbError> {
        let mut tx = self.0.begin().await?;
        let failed = sqlx::query(
            "update notify_registrations set failed_since_us = coalesce(failed_since_us, $2)
              where id = $1",
        )
        .bind(id)
        .bind(now_us)
        .execute(&mut *tx)
        .await?;
        let retired =
            sqlx::query("delete from notify_registrations where id = $1 and failed_since_us <= $2")
                .bind(id)
                .bind(now_us.saturating_sub(FAILED_FOR_US))
                .execute(&mut *tx)
                .await?;
        tx.commit().await?;
        Ok(failed.rows_affected() > retired.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_db;

    const BOBBIN: &str = "did:web:bobbin.example";

    async fn has(db: &Db, endpoint: &str, token: &[u8]) -> bool {
        db.notify_registration_version(BOBBIN, endpoint, token)
            .await
            .unwrap()
            .is_some_and(|(_, same)| same)
    }

    #[tokio::test]
    async fn a_full_registry_only_evicts_the_longest_failing_endpoint() {
        let Some(db) = test_db().await else { return };
        for i in 0..PER_DID_CAP {
            let endpoint = format!("https://bobbin{i}.example/");
            assert_eq!(
                db.save_notify_registration(BOBBIN, &endpoint, b"old", None)
                    .await
                    .unwrap(),
                NotifySave::Created
            );
        }
        let new = "https://new.example/";
        assert_eq!(
            db.save_notify_registration(BOBBIN, new, b"new", None)
                .await
                .unwrap(),
            NotifySave::Full
        );
        let rows = db.notify_registrations(&[BOBBIN]).await.unwrap();
        let first = rows
            .iter()
            .find(|row| row.endpoint == "https://bobbin0.example/")
            .unwrap();
        let second = rows
            .iter()
            .find(|row| row.endpoint == "https://bobbin1.example/")
            .unwrap();
        db.record_notify_failure(first.id, 0).await.unwrap();
        db.record_notify_failure(second.id, 1).await.unwrap();
        assert_eq!(
            db.save_notify_registration(BOBBIN, new, b"new", None)
                .await
                .unwrap(),
            NotifySave::Created
        );
        assert!(!has(&db, &first.endpoint, b"old").await);
        assert!(has(&db, &second.endpoint, b"old").await);
        assert_eq!(
            db.notify_registrations(&[BOBBIN]).await.unwrap().len(),
            PER_DID_CAP
        );
    }

    #[tokio::test]
    async fn failures_survive_reopening_and_cant_drop_a_replacement() {
        let Some(db) = test_db().await else { return };
        let endpoint = "https://bobbin.example/";
        db.save_notify_registration(BOBBIN, endpoint, b"old", None)
            .await
            .unwrap();
        let id = db.notify_registrations(&[BOBBIN]).await.unwrap()[0].id;
        db.record_notify_failure(id, 0).await.unwrap();
        let options = db.pool().connect_options();
        db.pool().close().await;
        let db = Db::from_pool(
            sqlx::PgPool::connect_with((*options).clone())
                .await
                .unwrap(),
        );
        db.record_notify_failure(id, FAILED_FOR_US - 1)
            .await
            .unwrap();
        assert!(has(&db, endpoint, b"old").await);
        assert!(!db.record_notify_failure(id, FAILED_FOR_US).await.unwrap());
        assert!(!has(&db, endpoint, b"old").await);

        db.save_notify_registration(BOBBIN, endpoint, b"old", None)
            .await
            .unwrap();
        let id = db.notify_registrations(&[BOBBIN]).await.unwrap()[0].id;
        db.record_notify_failure(id, 0).await.unwrap();
        assert_eq!(
            db.save_notify_registration(BOBBIN, endpoint, b"new", Some(id))
                .await
                .unwrap(),
            NotifySave::Created
        );
        assert!(!db.record_notify_failure(id, FAILED_FOR_US).await.unwrap());
        assert_eq!(
            db.save_notify_registration(BOBBIN, endpoint, b"delayed", Some(id))
                .await
                .unwrap(),
            NotifySave::Superseded,
        );
        assert_eq!(
            db.save_notify_registration(BOBBIN, endpoint, b"new", Some(id))
                .await
                .unwrap(),
            NotifySave::Unchanged,
        );
        assert!(has(&db, endpoint, b"new").await);
        assert!(!has(&db, endpoint, b"old").await);
        let replacement = db.notify_registrations(&[BOBBIN]).await.unwrap()[0].id;
        db.record_notify_failure(replacement, FAILED_FOR_US)
            .await
            .unwrap();
        db.record_notify_success(replacement).await.unwrap();
        db.record_notify_failure(replacement, FAILED_FOR_US * 2 + 1)
            .await
            .unwrap();
        assert!(has(&db, endpoint, b"new").await);
    }
}
