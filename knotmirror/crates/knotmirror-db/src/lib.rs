use std::borrow::Cow;

use chrono::{DateTime, Datelike as _, Months, NaiveDate, Utc};
use jacquard_common::deps::bytes::Bytes;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::did::Did;
use sqlx::postgres::PgPoolOptions;
use std::time::Duration;
use thiserror::Error;
use tracing::{debug, warn};

mod notify;
mod private;
#[cfg(feature = "test-support")]
pub mod test_support;

pub use notify::{NotifyRegistration, NotifySave};
pub use private::PrivateRepoRow;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("query failed: {0}")]
    Query(String),
    #[error("row not found")]
    NotFound,
    #[error("constraint violation: {0}")]
    Constraint(String),
    #[error("connection failed: {0}")]
    Connection(String),
    #[error("migration failed: {0}")]
    Migrate(String),
    #[error("{0}")]
    Other(String),
}

impl From<sqlx::Error> for DbError {
    fn from(e: sqlx::Error) -> Self {
        match e {
            sqlx::Error::RowNotFound => Self::NotFound,
            sqlx::Error::Database(db_err) => {
                let msg = db_err.message().to_owned();
                if db_err.is_unique_violation() || db_err.is_foreign_key_violation() {
                    Self::Constraint(msg)
                } else {
                    Self::Query(msg)
                }
            }
            sqlx::Error::PoolTimedOut => Self::Connection("pool timed out".to_owned()),
            sqlx::Error::Io(e) => Self::Connection(e.to_string()),
            other => Self::Other(other.to_string()),
        }
    }
}

impl From<sqlx::migrate::MigrateError> for DbError {
    fn from(e: sqlx::migrate::MigrateError) -> Self {
        Self::Migrate(e.to_string())
    }
}

#[derive(Clone)]
pub struct Db(sqlx::PgPool);

/// The body of one `org.tangled.git.refs` record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRefs {
    pub default_branch: SmolStr,
    /// Git refs in `git show-ref` format.
    pub refs: Bytes,
}

#[derive(Debug)]
pub struct RefsUpsert<'a> {
    pub did: &'a Did,
    pub refs_cid: &'a str,
    pub refs: &'a GitRefs,
}

#[derive(Debug)]
pub struct IndexRow {
    pub did: Did,
    pub default_branch: SmolStr,
    pub default_branch_commit: Option<String>,
    pub index_retry_count: i32,
}

#[derive(Debug)]
pub struct IndexedLanguages {
    pub did: Did,
    pub commit: String,
    pub languages: Vec<(String, i64)>,
}

#[derive(Debug)]
pub struct IndexedLanguagesPage {
    pub repos: Vec<IndexedLanguages>,
    pub next: Option<String>,
}

/// also the most months `getCommitStats` accepts
pub const ACTIVITY_MONTHS: u32 = 24;

/// utc months, `before` excluded
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonthWindow {
    pub since: NaiveDate,
    pub before: NaiveDate,
}

impl MonthWindow {
    /// the last `months` months, counting the one `now_us` is in
    pub fn ending_at(now_us: i64, months: u32) -> Self {
        let current = month_start(
            DateTime::from_timestamp_micros(now_us)
                .unwrap_or_default()
                .date_naive(),
        );
        Self {
            since: current - Months::new(months.saturating_sub(1)),
            before: current + Months::new(1),
        }
    }

    pub fn month_of(&self, seconds: i64) -> Option<NaiveDate> {
        let date = DateTime::from_timestamp(seconds, 0)?.date_naive();
        (self.since..self.before)
            .contains(&date)
            .then(|| month_start(date))
    }
}

fn parse_repo_dids(dids: &[String]) -> Vec<Did> {
    dids.iter()
        .filter_map(|did| {
            Did::new_owned(did)
                .inspect_err(|e| warn!(%did, error = %e, "unparseable did in commit_repos"))
                .ok()
        })
        .collect()
}

fn month_start(date: NaiveDate) -> NaiveDate {
    date.with_day(1).expect("every month has a first day")
}

#[derive(Debug)]
pub struct ActivityRow {
    pub did: Did,
    pub synced_at: DateTime<Utc>,
    /// branch tips already counted
    pub tips: Vec<String>,
    pub retry_count: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitActivity {
    pub oid: Vec<u8>,
    pub repo: Did,
    pub author: String,
    pub authored_at: DateTime<Utc>,
    pub month: NaiveDate,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitGroup {
    pub month: NaiveDate,
    pub repos: Vec<Did>,
    pub commits: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentCommit {
    pub month: NaiveDate,
    pub repos: Vec<Did>,
    pub oid: Vec<u8>,
    pub subject: String,
    pub authored_at: DateTime<Utc>,
}

#[derive(Debug)]
pub struct RepoTombstone {
    pub did: Did,
    pub refs_deleted: bool,
    pub account_inactive: bool,
}

#[derive(Debug, Clone)]
pub struct RepoRow {
    pub did: Did,
    pub refs_cid: String,
    pub refs: GitRefs,
    pub atproto_rev: Option<String>,
    pub retry_count: i32,
}

impl Db {
    pub async fn connect(url: &str, max_connections: u32) -> Result<Self, DbError> {
        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(Duration::from_secs(10))
            .idle_timeout(Duration::from_secs(300))
            .max_lifetime(Duration::from_secs(1800))
            .connect(url)
            .await?;
        Ok(Self(pool))
    }

    pub fn from_pool(pool: sqlx::PgPool) -> Self {
        Self(pool)
    }

    pub fn pool(&self) -> &sqlx::PgPool {
        &self.0
    }

    pub async fn migrate(&self) -> Result<(), DbError> {
        sqlx::migrate!("./migrations")
            .set_ignore_missing(true)
            .run(&self.0)
            .await?;
        Ok(())
    }

    pub async fn cursor(&self) -> Result<Option<u64>, DbError> {
        let row = sqlx::query!("select last_event_id from hydrant_cursor where id = 0")
            .fetch_optional(&self.0)
            .await?;
        Ok(row.map(|r| r.last_event_id as u64))
    }

    /// Checkpoint on its own, for stretches of events that touched no row.
    pub async fn set_cursor(&self, cursor: u64) -> Result<(), DbError> {
        sqlx::query!(
            "insert into hydrant_cursor (id, last_event_id)
             values (0, $1)
             on conflict (id) do update set last_event_id = excluded.last_event_id",
            i64::try_from(cursor).unwrap_or(i64::MAX),
        )
        .execute(&self.0)
        .await?;
        Ok(())
    }

    /// Stores the record, returning whether the row actually changed.
    pub async fn upsert_refs(&self, r: RefsUpsert<'_>) -> Result<bool, DbError> {
        let done = sqlx::query!(
            "insert into repos (did, refs_cid, default_branch, refs, deleted_at)
             values ($1, $2, $3, $4, null)
             on conflict (did) do update set
                 refs_cid       = excluded.refs_cid,
                 default_branch = excluded.default_branch,
                 refs           = excluded.refs,
                 deleted_at     = case when repos.account_inactive then repos.deleted_at end,
                 refs_deleted   = false,
                 state          = 'pending',
                 error_msg      = null,
                 retry_count    = 0,
                 retry_after_us = null,
                 updated_at     = now()
             where repos.refs_cid is distinct from excluded.refs_cid
                 or repos.refs_deleted
                 or (repos.deleted_at is not null and not repos.account_inactive)",
            r.did.as_str(),
            r.refs_cid,
            r.refs.default_branch.as_str(),
            &r.refs.refs[..],
        )
        .execute(&self.0)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Records a newer atproto commit rev for the account, queueing a resync. Returns whether
    /// the rev moved forward; repos with no refs record yet are left alone.
    pub async fn bump_rev(&self, did: &Did, rev: &str) -> Result<bool, DbError> {
        let done = sqlx::query!(
            "update repos
             set atproto_rev = $2, state = 'pending', error_msg = null,
                 retry_count = 0, retry_after_us = null, updated_at = now()
             where did = $1 and deleted_at is null
               and (atproto_rev is null or atproto_rev < $2)",
            did.as_str(),
            rev,
        )
        .execute(&self.0)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn mark_deleted(&self, did: &Did) -> Result<bool, DbError> {
        let done = sqlx::query!(
            "update repos set deleted_at = coalesce(deleted_at, now()), refs_deleted = true
             where did = $1",
            did.as_str(),
        )
        .execute(&self.0)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn set_account_active(&self, did: &Did, active: bool) -> Result<bool, DbError> {
        let done = sqlx::query!(
            "update repos
             set account_inactive = not $2,
                 deleted_at = case
                     when $2 and not refs_deleted then null
                     else coalesce(deleted_at, now())
                 end
             where did = $1 and account_inactive is distinct from not $2
               and (account_inactive or refs_deleted or deleted_at is null)",
            did.as_str(),
            active,
        )
        .execute(&self.0)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn repo_tombstones(&self) -> Result<Vec<RepoTombstone>, DbError> {
        let rows = sqlx::query!(
            "select did, refs_deleted, account_inactive from repos where deleted_at is not null"
        )
        .fetch_all(&self.0)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(RepoTombstone {
                    did: Did::new_owned(&row.did).map_err(|e| DbError::Other(e.to_string()))?,
                    refs_deleted: row.refs_deleted,
                    account_inactive: row.account_inactive,
                })
            })
            .collect()
    }

    /// Repos due for a git resync, longest-waiting first.
    pub async fn pending_repos(&self, now_us: i64, limit: i64) -> Result<Vec<RepoRow>, DbError> {
        let rows = sqlx::query!(
            "select did, refs_cid, default_branch, refs, atproto_rev, retry_count
             from repos
             where deleted_at is null
               and state <> 'active'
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
                let did = Did::new_owned(&r.did)
                    .inspect_err(|e| warn!(did = %r.did, error = %e, "unparseable did in repos"))
                    .ok()?;
                Some(RepoRow {
                    did,
                    refs_cid: r.refs_cid,
                    refs: GitRefs {
                        default_branch: r.default_branch.into(),
                        refs: Bytes::from(r.refs),
                    },
                    atproto_rev: r.atproto_rev,
                    retry_count: r.retry_count,
                })
            })
            .collect())
    }

    /// Live repo counts by `(state, due)`, with `error` split into `backoff` / `error` at
    /// `max_retry`.
    pub async fn repo_state_counts(
        &self,
        now_us: i64,
        max_retry: i32,
    ) -> Result<Vec<(String, bool, i64)>, DbError> {
        let rows = sqlx::query!(
            r#"select case when state = 'error' and retry_count >= $2 then 'error'
                           when state = 'error' then 'backoff'
                           else state end as "state!",
                      (state <> 'active' and (retry_after_us is null or retry_after_us <= $1)) as "due!",
                      count(*) as "count!"
               from repos
               where deleted_at is null
               group by 1, 2"#,
            now_us,
            max_retry,
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (r.state, r.due, r.count))
            .collect())
    }

    pub async fn active_repos(&self) -> Result<Vec<Did>, DbError> {
        let rows = sqlx::query!(
            "select did from repos where deleted_at is null and state = 'active' order by did"
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                Did::new_owned(&r.did)
                    .inspect_err(|e| warn!(did = %r.did, error = %e, "unparseable did in repos"))
                    .ok()
            })
            .collect())
    }

    pub async fn mark_synced(
        &self,
        row: &RepoRow,
        default_branch_commit: Option<&str>,
    ) -> Result<(), DbError> {
        let (did, refs_cid) = (&row.did, &row.refs_cid);
        let done = sqlx::query!(
            "update repos
             set state = 'active', error_msg = null, retry_count = 0, retry_after_us = null,
                 default_branch_commit = $3, updated_at = now()
             where did = $1 and refs_cid = $2 and atproto_rev is not distinct from $4
               and deleted_at is null",
            did.as_str(),
            refs_cid,
            default_branch_commit,
            row.atproto_rev,
        )
        .execute(&self.0)
        .await?;
        if done.rows_affected() > 0 {
            debug!(%did, refs_cid, "synced");
        } else {
            debug!(%did, refs_cid, "refs or rev changed mid-sync, dropped the stale success");
        }
        Ok(())
    }

    pub async fn mark_deferred(&self, row: &RepoRow, retry_after_us: i64) -> Result<(), DbError> {
        let (did, refs_cid) = (&row.did, &row.refs_cid);
        let done = sqlx::query!(
            "update repos set retry_after_us = $3, updated_at = now()
             where did = $1 and refs_cid = $2 and atproto_rev is not distinct from $4
               and deleted_at is null",
            did.as_str(),
            refs_cid,
            retry_after_us,
            row.atproto_rev,
        )
        .execute(&self.0)
        .await?;
        if done.rows_affected() > 0 {
            debug!(%did, refs_cid, retry_after_us, "knot busy, deferred");
        } else {
            debug!(%did, refs_cid, "refs or rev changed mid-sync, dropped the stale defer");
        }
        Ok(())
    }

    pub async fn mark_sync_failed(
        &self,
        row: &RepoRow,
        error: &str,
        retry_after_us: i64,
    ) -> Result<(), DbError> {
        let (did, refs_cid) = (&row.did, &row.refs_cid);
        // postgres `text` rejects NUL
        let error = if error.contains('\0') {
            Cow::Owned(error.replace('\0', ""))
        } else {
            Cow::Borrowed(error)
        };
        let done = sqlx::query!(
            "update repos
             set state = 'error', error_msg = $3, retry_count = retry_count + 1,
                 retry_after_us = $4, updated_at = now()
             where did = $1 and refs_cid = $2 and atproto_rev is not distinct from $5
               and deleted_at is null",
            did.as_str(),
            refs_cid,
            &*error,
            retry_after_us,
            row.atproto_rev,
        )
        .execute(&self.0)
        .await?;
        if done.rows_affected() > 0 {
            warn!(%did, refs_cid, retry_after_us, error = %error, "sync failed, backing off");
        } else {
            debug!(%did, refs_cid, "refs or rev changed mid-sync, dropped the stale failure");
        }
        Ok(())
    }

    /// Repos whose default branch commit moved since the last index, longest-waiting first.
    pub async fn pending_index(&self, now_us: i64, limit: i64) -> Result<Vec<IndexRow>, DbError> {
        let rows = sqlx::query!(
            "select did, default_branch, default_branch_commit, index_retry_count
             from repos
             where deleted_at is null
               and state = 'active'
               and default_branch_commit is distinct from indexed_commit
               and (index_retry_after_us is null or index_retry_after_us <= $1)
             order by index_retry_after_us nulls first, updated_at
             limit $2",
            now_us,
            limit,
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let did = Did::new_owned(&r.did)
                    .inspect_err(|e| warn!(did = %r.did, error = %e, "unparseable did in repos"))
                    .ok()?;
                Some(IndexRow {
                    did,
                    default_branch: r.default_branch.into(),
                    default_branch_commit: r.default_branch_commit,
                    index_retry_count: r.index_retry_count,
                })
            })
            .collect())
    }

    pub async fn set_languages(
        &self,
        did: &Did,
        commit: Option<&str>,
        langs: &[(String, i64)],
    ) -> Result<(), DbError> {
        let mut tx = self.0.begin().await?;
        let done = sqlx::query!(
            "update repos
             set indexed_commit = $2, index_error = null, index_retry_count = 0,
                 index_retry_after_us = null
             where did = $1 and default_branch_commit is not distinct from $2",
            did.as_str(),
            commit,
        )
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            debug!(%did, ?commit, "default branch moved mid-index, dropped the stale languages");
            return Ok(());
        }
        sqlx::query!("delete from repo_languages where did = $1", did.as_str())
            .execute(&mut *tx)
            .await?;
        let (names, sizes): (Vec<&str>, Vec<i64>) =
            langs.iter().map(|(n, s)| (n.as_str(), *s)).unzip();
        sqlx::query!(
            "insert into repo_languages (did, language, size)
             select $1, * from unnest($2::text[], $3::bigint[])",
            did.as_str(),
            &names as &[&str],
            &sizes,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        debug!(%did, ?commit, langs = langs.len(), "indexed languages");
        Ok(())
    }

    pub async fn mark_index_failed(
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
            "update repos
             set index_error = $3, index_retry_count = index_retry_count + 1,
                 index_retry_after_us = $4
             where did = $1 and default_branch_commit is not distinct from $2",
            did.as_str(),
            commit,
            &*error,
            retry_after_us,
        )
        .execute(&self.0)
        .await?;
        if done.rows_affected() > 0 {
            warn!(%did, ?commit, retry_after_us, error = %error, "index failed, backing off");
        }
        Ok(())
    }

    pub async fn indexed_languages_page(
        &self,
        after: Option<&str>,
        limit: i64,
    ) -> Result<IndexedLanguagesPage, DbError> {
        let rows = sqlx::query!(
            r#"select r.did,
                      r.indexed_commit as "commit!",
                      coalesce(array_agg(l.language order by l.size desc, l.language)
                               filter (where l.language is not null), '{}') as "names!",
                      coalesce(array_agg(l.size order by l.size desc, l.language)
                               filter (where l.language is not null), '{}') as "sizes!"
               from repos r
               left join repo_languages l on l.did = r.did
               where r.deleted_at is null
                 and r.indexed_commit is not null
                 and ($1::text is null or r.did > $1)
               group by r.did
               order by r.did
               limit $2"#,
            after,
            limit,
        )
        .fetch_all(&self.0)
        .await?;
        let next = (rows.len() as i64 == limit)
            .then(|| rows.last().map(|r| r.did.clone()))
            .flatten();
        let repos = rows
            .into_iter()
            .filter_map(|r| {
                let did = Did::new_owned(&r.did)
                    .inspect_err(|e| warn!(did = %r.did, error = %e, "unparseable did in repos"))
                    .ok()?;
                Some(IndexedLanguages {
                    did,
                    commit: r.commit,
                    languages: r.names.into_iter().zip(r.sizes).collect(),
                })
            })
            .collect();
        Ok(IndexedLanguagesPage { repos, next })
    }

    /// Stored languages, only when `commit` is the one they were indexed from.
    pub async fn indexed_languages(
        &self,
        did: &Did,
        commit: &str,
    ) -> Result<Option<Vec<(String, i64)>>, DbError> {
        let indexed = sqlx::query_scalar!(
            "select 1 from repos where did = $1 and indexed_commit = $2",
            did.as_str(),
            commit,
        )
        .fetch_optional(&self.0)
        .await?;
        if indexed.is_none() {
            return Ok(None);
        }
        let rows = sqlx::query!(
            "select language, size from repo_languages where did = $1",
            did.as_str(),
        )
        .fetch_all(&self.0)
        .await?;
        Ok(Some(
            rows.into_iter().map(|r| (r.language, r.size)).collect(),
        ))
    }

    pub async fn pending_activity(
        &self,
        now_us: i64,
        limit: i64,
    ) -> Result<Vec<ActivityRow>, DbError> {
        let rows = sqlx::query!(
            "select did, updated_at, activity_tips, activity_retry_count
             from repos
             where deleted_at is null
               and state = 'active'
               and activity_synced_at is distinct from updated_at
               and (activity_retry_after_us is null or activity_retry_after_us <= $1)
             order by activity_retry_after_us nulls first, updated_at
             limit $2",
            now_us,
            limit,
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let did = Did::new_owned(&r.did)
                    .inspect_err(|e| warn!(did = %r.did, error = %e, "unparseable did in repos"))
                    .ok()?;
                Some(ActivityRow {
                    did,
                    synced_at: r.updated_at,
                    tips: r.activity_tips,
                    retry_count: r.activity_retry_count,
                })
            })
            .collect())
    }

    /// returns how many commits no repo had shown before
    pub async fn save_commit_activity(&self, commits: &[CommitActivity]) -> Result<u64, DbError> {
        let mut oids = Vec::with_capacity(commits.len());
        let mut repos = Vec::with_capacity(commits.len());
        let mut authors = Vec::with_capacity(commits.len());
        let mut authored = Vec::with_capacity(commits.len());
        let mut months = Vec::with_capacity(commits.len());
        let mut subjects = Vec::with_capacity(commits.len());
        for c in commits {
            oids.push(c.oid.as_slice());
            repos.push(c.repo.as_str());
            authors.push(c.author.as_str());
            authored.push(c.authored_at);
            months.push(c.month);
            subjects.push(c.subject.as_str());
        }
        let inserted = sqlx::query_scalar!(
            r#"with input as (
                   select oid, repo_did, author, authored_at, month, subject
                   from unnest($1::bytea[], $2::text[], $3::text[], $4::timestamptz[], $5::date[], $6::text[])
                       as t(oid, repo_did, author, authored_at, month, subject)
               ), inserted as (
                   insert into seen_commits (oid, month, author, authored_at, subject)
                   select distinct on (oid) oid, month, author, authored_at, subject from input
                   on conflict (oid) do nothing
                   returning oid, author, month
               ), linked as (
                   insert into commit_repos (oid, repo_did)
                   select distinct oid, repo_did from input
                   on conflict do nothing
               ), counted as (
                   insert into commit_counts (author, month, commits)
                   select author, month, count(*)
                   from inserted
                   group by author, month
                   on conflict (author, month) do update
                       set commits = commit_counts.commits + excluded.commits
               )
               select count(*) as "count!" from inserted"#,
            &oids as &[&[u8]],
            &repos as &[&str],
            &authors as &[&str],
            &authored,
            &months,
            &subjects as &[&str],
        )
        .fetch_one(&self.0)
        .await?;
        Ok(inserted as u64)
    }

    pub async fn finish_activity(
        &self,
        did: &Did,
        synced_at: DateTime<Utc>,
        tips: &[String],
    ) -> Result<(), DbError> {
        sqlx::query!(
            "update repos
             set activity_synced_at = $2, activity_tips = $3, activity_error = null,
                 activity_retry_count = 0, activity_retry_after_us = null
             where did = $1",
            did.as_str(),
            synced_at,
            tips,
        )
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn mark_activity_failed(
        &self,
        did: &Did,
        error: &str,
        retry_after_us: i64,
    ) -> Result<(), DbError> {
        let error = if error.contains('\0') {
            Cow::Owned(error.replace('\0', ""))
        } else {
            Cow::Borrowed(error)
        };
        sqlx::query!(
            "update repos
             set activity_error = $2, activity_retry_count = activity_retry_count + 1,
                 activity_retry_after_us = $3
             where did = $1",
            did.as_str(),
            &*error,
            retry_after_us,
        )
        .execute(&self.0)
        .await?;
        warn!(%did, retry_after_us, error = %error, "counting commits failed, backing off");
        Ok(())
    }

    pub async fn prune_commit_activity(&self, before: NaiveDate) -> Result<(), DbError> {
        let mut tx = self.0.begin().await?;
        sqlx::query!("delete from seen_commits where month < $1", before)
            .execute(&mut *tx)
            .await?;
        sqlx::query!("delete from commit_counts where month < $1", before)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn commit_counts(
        &self,
        authors: &[String],
        since: NaiveDate,
        before: NaiveDate,
        limit: i64,
    ) -> Result<Vec<(NaiveDate, i64)>, DbError> {
        let rows = sqlx::query!(
            r#"select seen_commits.month, count(*) as "commits!"
               from seen_commits
               where author = any($1) and month >= $2 and month < $3
                 and exists (
                     select 1 from commit_repos join repos on repos.did = commit_repos.repo_did
                     where commit_repos.oid = seen_commits.oid and repos.deleted_at is null
                 )
               group by seen_commits.month
               order by seen_commits.month desc
               limit $4"#,
            authors,
            since,
            before,
            limit,
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows.into_iter().map(|r| (r.month, r.commits)).collect())
    }

    pub async fn commit_groups(
        &self,
        authors: &[String],
        since: NaiveDate,
        before: NaiveDate,
        per_month: i64,
    ) -> Result<Vec<CommitGroup>, DbError> {
        let rows = sqlx::query!(
            r#"select month as "month!", repos as "repos!", commits as "commits!"
               from (
                   select month, repos, count(*) as commits,
                          row_number() over (partition by month order by count(*) desc, repos) as rank
                   from (
                       select seen_commits.month,
                              array_agg(commit_repos.repo_did order by commit_repos.repo_did) as repos
                       from seen_commits join commit_repos using (oid)
                        join repos on repos.did = commit_repos.repo_did
                       where repos.deleted_at is null and seen_commits.author = any($1)
                         and seen_commits.month >= $2 and seen_commits.month < $3
                       group by seen_commits.oid
                   ) commits
                   group by month, repos
               ) ranked
               where rank <= $4
               order by month desc, commits desc, repos"#,
            authors,
            since,
            before,
            per_month,
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| CommitGroup {
                month: r.month,
                repos: parse_repo_dids(&r.repos),
                commits: r.commits,
            })
            .collect())
    }

    pub async fn recent_commits(
        &self,
        authors: &[String],
        since: NaiveDate,
        before: NaiveDate,
        per_group: i64,
    ) -> Result<Vec<RecentCommit>, DbError> {
        let rows = sqlx::query!(
            r#"select month as "month!", repos as "repos!", oid as "oid!", subject as "subject!",
                      authored_at as "authored_at!"
               from (
                   select month, repos, oid, subject, authored_at,
                          row_number() over (partition by month, repos order by authored_at desc, oid) as rank
                   from (
                       select seen_commits.oid, seen_commits.month, seen_commits.subject,
                              seen_commits.authored_at,
                              array_agg(commit_repos.repo_did order by commit_repos.repo_did) as repos
                       from seen_commits join commit_repos using (oid)
                        join repos on repos.did = commit_repos.repo_did
                       where repos.deleted_at is null and seen_commits.author = any($1)
                         and seen_commits.month >= $2 and seen_commits.month < $3
                       group by seen_commits.oid
                   ) commits
               ) ranked
               where rank <= $4
               order by month desc, authored_at desc, oid"#,
            authors,
            since,
            before,
            per_group,
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| RecentCommit {
                month: r.month,
                repos: parse_repo_dids(&r.repos),
                oid: r.oid,
                subject: r.subject,
                authored_at: r.authored_at,
            })
            .collect())
    }
}
