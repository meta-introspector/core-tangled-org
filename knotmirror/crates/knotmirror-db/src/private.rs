use std::borrow::Cow;

use chrono::{DateTime, Utc};
use jacquard_common::types::did::Did;
use tracing::{debug, warn};

use crate::{Db, DbError, IndexRow};

/// separate from `repos` so the public workers never pick these up
#[derive(Debug, Clone)]
pub struct PrivateRepoRow {
    pub did: Did,
    pub knot: String,
    pub version: i64,
    pub retry_count: i32,
    pub lease_expires_at: Option<DateTime<Utc>>,
}

impl Db {
    /// a held repo is not re-queued here, use `queue_private_repo` for that
    pub async fn upsert_private_repo(
        &self,
        did: &Did,
        knot: &str,
        lease_expires_at: Option<DateTime<Utc>>,
    ) -> Result<(), DbError> {
        // versions start at the clock. a repo dropped and held again can't match an older sync
        sqlx::query!(
            "insert into private_repos (did, knot, lease_expires_at, version)
             values ($1, $2, $3, (extract(epoch from now()) * 1000000)::bigint)
             on conflict (did) do update set
                 knot = excluded.knot,
                 lease_expires_at = excluded.lease_expires_at,
                 updated_at = now()",
            did.as_str(),
            knot,
            lease_expires_at,
        )
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn queue_private_repo(&self, did: &Did) -> Result<bool, DbError> {
        let done = sqlx::query!(
            "update private_repos
             set version = version + 1, state = 'pending', error_msg = null,
                 retry_count = 0, retry_after_us = null, updated_at = now()
             where did = $1",
            did.as_str(),
        )
        .execute(&self.0)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn pending_private_repos(
        &self,
        now_us: i64,
        limit: i64,
    ) -> Result<Vec<PrivateRepoRow>, DbError> {
        let rows = sqlx::query!(
            "select did, knot, version, retry_count, lease_expires_at
             from private_repos
             where state <> 'active'
               and (retry_after_us is null or retry_after_us <= $1)
             order by retry_after_us nulls first, updated_at
             limit $2",
            now_us,
            limit,
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                private_row(r.did, r.knot, r.version, r.retry_count, r.lease_expires_at)
            })
            .collect())
    }

    pub async fn private_repos(&self) -> Result<Vec<PrivateRepoRow>, DbError> {
        let rows = sqlx::query!(
            "select did, knot, version, retry_count, lease_expires_at
             from private_repos order by did"
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                private_row(r.did, r.knot, r.version, r.retry_count, r.lease_expires_at)
            })
            .collect())
    }

    pub async fn leased_private_repos_after(
        &self,
        cursor: Option<&str>,
        limit: i64,
        now: DateTime<Utc>,
    ) -> Result<Vec<PrivateRepoRow>, DbError> {
        let rows = sqlx::query!(
            "select did, knot, version, retry_count, lease_expires_at
             from private_repos
             where did > coalesce($1, '') and lease_expires_at > $3
             order by did
             limit $2",
            cursor,
            limit,
            now,
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                private_row(r.did, r.knot, r.version, r.retry_count, r.lease_expires_at)
            })
            .collect())
    }

    pub async fn has_private_repo_from(&self, did: &Did, knot: &str) -> Result<bool, DbError> {
        let held = sqlx::query_scalar!(
            "select 1 from private_repos where did = $1 and knot = $2",
            did.as_str(),
            knot,
        )
        .fetch_optional(&self.0)
        .await?;
        Ok(held.is_some())
    }

    pub async fn drop_private_repo(&self, did: &Did) -> Result<bool, DbError> {
        let done = sqlx::query!("delete from private_repos where did = $1", did.as_str())
            .execute(&self.0)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn drop_private_repo_from(&self, did: &Did, knot: &str) -> Result<bool, DbError> {
        let done = sqlx::query!(
            "delete from private_repos where did = $1 and knot = $2",
            did.as_str(),
            knot,
        )
        .execute(&self.0)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn renew_private_repo(
        &self,
        did: &Did,
        knot: &str,
        lease_expires_at: Option<DateTime<Utc>>,
    ) -> Result<bool, DbError> {
        let done = sqlx::query!(
            "update private_repos set lease_expires_at = $3, updated_at = now()
             where did = $1 and knot = $2",
            did.as_str(),
            knot,
            lease_expires_at,
        )
        .execute(&self.0)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn overdue_private_repo_dids(
        &self,
        knot: &str,
        cutoff: DateTime<Utc>,
    ) -> Result<Vec<Did>, DbError> {
        let dids = sqlx::query_scalar!(
            "select did from private_repos
             where knot = $1 and lease_expires_at <= $2",
            knot,
            cutoff,
        )
        .fetch_all(&self.0)
        .await?;
        Ok(dids.into_iter().filter_map(private_did).collect())
    }

    pub async fn published_private_repos(&self) -> Result<Vec<Did>, DbError> {
        let rows = sqlx::query!(
            "select p.did from private_repos p
             join repos r on r.did = p.did and r.deleted_at is null
             order by p.did"
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                Did::new_owned(&r.did)
                    .inspect_err(
                        |e| warn!(did = %r.did, error = %e, "unparseable did in private_repos"),
                    )
                    .ok()
            })
            .collect())
    }

    /// a sync that raced a queue or drop is thrown out by the version check
    pub async fn mark_private_synced(
        &self,
        row: &PrivateRepoRow,
        default_branch: &str,
        head_commit: Option<&str>,
    ) -> Result<bool, DbError> {
        let done = sqlx::query!(
            "update private_repos
             set state = 'active', error_msg = null, retry_count = 0, retry_after_us = null,
                 default_branch = $3, head_commit = $4, updated_at = now()
             where did = $1 and version = $2",
            row.did.as_str(),
            row.version,
            default_branch,
            head_commit,
        )
        .execute(&self.0)
        .await?;
        let recorded = done.rows_affected() > 0;
        if recorded {
            debug!(did = %row.did, "private repo synced");
        } else {
            debug!(did = %row.did, "private repo changed or dropped mid-sync, dropped the stale success");
        }
        Ok(recorded)
    }

    /// held repos whose head moved since the last index, longest-waiting first
    pub async fn pending_private_index(
        &self,
        now_us: i64,
        limit: i64,
    ) -> Result<Vec<IndexRow>, DbError> {
        let rows = sqlx::query!(
            r#"select did, default_branch as "default_branch!", head_commit, index_retry_count
             from private_repos
             where state = 'active'
               and default_branch is not null
               and head_commit is distinct from indexed_commit
               and (index_retry_after_us is null or index_retry_after_us <= $1)
             order by index_retry_after_us nulls first, updated_at
             limit $2"#,
            now_us,
            limit,
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                Some(IndexRow {
                    did: private_did(r.did)?,
                    default_branch: r.default_branch.into(),
                    default_branch_commit: r.head_commit,
                    index_retry_count: r.index_retry_count,
                })
            })
            .collect())
    }

    /// dropped when the head moved or the repo went away mid-index
    pub async fn set_private_languages(
        &self,
        did: &Did,
        commit: Option<&str>,
        langs: &[(String, i64)],
    ) -> Result<(), DbError> {
        let mut tx = self.0.begin().await?;
        let done = sqlx::query!(
            "update private_repos
             set indexed_commit = $2, index_error = null, index_retry_count = 0,
                 index_retry_after_us = null
             where did = $1 and head_commit is not distinct from $2",
            did.as_str(),
            commit,
        )
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            debug!(%did, ?commit, "private repo moved or dropped mid-index, dropped the stale languages");
            return Ok(());
        }
        sqlx::query!(
            "delete from private_repo_languages where did = $1",
            did.as_str()
        )
        .execute(&mut *tx)
        .await?;
        let (names, sizes): (Vec<&str>, Vec<i64>) =
            langs.iter().map(|(n, s)| (n.as_str(), *s)).unzip();
        sqlx::query!(
            "insert into private_repo_languages (did, language, size)
             select $1, * from unnest($2::text[], $3::bigint[])",
            did.as_str(),
            &names as &[&str],
            &sizes,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        debug!(%did, ?commit, langs = langs.len(), "indexed private languages");
        Ok(())
    }

    pub async fn mark_private_index_failed(
        &self,
        did: &Did,
        commit: Option<&str>,
        error: &str,
        retry_after_us: i64,
    ) -> Result<(), DbError> {
        let error = if error.contains('\0') {
            Cow::Owned(error.replace('\0', ""))
        } else {
            Cow::Borrowed(error)
        };
        let done = sqlx::query!(
            "update private_repos
             set index_error = $3, index_retry_count = index_retry_count + 1,
                 index_retry_after_us = $4
             where did = $1 and head_commit is not distinct from $2",
            did.as_str(),
            commit,
            &*error,
            retry_after_us,
        )
        .execute(&self.0)
        .await?;
        if done.rows_affected() > 0 {
            warn!(%did, ?commit, retry_after_us, error = %error, "private index failed, backing off");
        }
        Ok(())
    }

    /// only the gate reads these, for a reader it let into the repo
    pub async fn private_indexed_languages(
        &self,
        did: &Did,
        commit: &str,
    ) -> Result<Option<Vec<(String, i64)>>, DbError> {
        let rows = sqlx::query!(
            r#"select l.language as "language?", l.size as "size?"
               from private_repos p
               left join private_repo_languages l on l.did = p.did
               where p.did = $1 and p.indexed_commit = $2"#,
            did.as_str(),
            commit,
        )
        .fetch_all(&self.0)
        .await?;
        if rows.is_empty() {
            return Ok(None);
        }
        Ok(Some(
            rows.into_iter()
                .filter_map(|r| Some((r.language?, r.size?)))
                .collect(),
        ))
    }

    pub async fn defer_private_repo(
        &self,
        row: &PrivateRepoRow,
        retry_after_us: i64,
    ) -> Result<(), DbError> {
        sqlx::query!(
            "update private_repos set retry_after_us = $3, updated_at = now()
             where did = $1 and version = $2",
            row.did.as_str(),
            row.version,
            retry_after_us,
        )
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn mark_private_failed(
        &self,
        row: &PrivateRepoRow,
        error: &str,
        retry_after_us: i64,
    ) -> Result<(), DbError> {
        // postgres text rejects nul, and an error message can carry one
        let error = if error.contains('\0') {
            Cow::Owned(error.replace('\0', ""))
        } else {
            Cow::Borrowed(error)
        };
        let done = sqlx::query!(
            "update private_repos
             set state = 'error', error_msg = $3, retry_count = retry_count + 1,
                 retry_after_us = $4, updated_at = now()
             where did = $1 and version = $2",
            row.did.as_str(),
            row.version,
            &*error,
            retry_after_us,
        )
        .execute(&self.0)
        .await?;
        if done.rows_affected() > 0 {
            warn!(did = %row.did, retry_after_us, error = %error, "private sync failed, backing off");
        }
        Ok(())
    }
}

fn private_row(
    did: String,
    knot: String,
    version: i64,
    retry_count: i32,
    lease_expires_at: Option<DateTime<Utc>>,
) -> Option<PrivateRepoRow> {
    Some(PrivateRepoRow {
        did: private_did(did)?,
        knot,
        version,
        retry_count,
        lease_expires_at,
    })
}

fn private_did(did: String) -> Option<Did> {
    Did::new_owned(&did)
        .inspect_err(|e| warn!(did = %did, error = %e, "unparseable did in private_repos"))
        .ok()
}
