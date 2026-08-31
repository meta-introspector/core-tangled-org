//! One `Store` per thread, each with its own connection.

mod accounts;
mod records;

use std::path::Path;

use jacquard_common::types::blob::Blob;
use jacquard_common::types::collection::Collection;
use jacquard_common::types::string::{AtUri, Cid, Datetime, Did, Nsid, Rkey};
use lexicons::com_atproto::repo::strong_ref::StrongRef;
use lexicons::org_tangled;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use crate::now;

/// seconds, doubling per attempt
const RETRY_BASE: i64 = 10;
const MAX_RETRIES: i64 = 5;

pub struct Store {
    conn: Connection,
}

#[derive(Debug)]
pub struct Record {
    pub seq: i64,
    pub sh_did: Did,
    pub sh_nsid: Nsid,
    pub sh_rkey: Rkey,
    pub sh_cid: Option<Cid>,
    /// byte for byte as hydrant sent it
    pub sh_record: String,
    pub created_at: Datetime,
    pub note: Option<String>,
    /// kept across re-ingests, so a record migrated twice lands on its first org record
    pub org_uri: Option<AtUri>,
}

impl Record {
    pub fn sh_uri(&self) -> AtUri {
        AtUri::raw(format!("at://{}/{}/{}", self.sh_did, self.sh_nsid, self.sh_rkey).into())
    }
}

#[derive(Debug)]
pub struct RepoAlias {
    pub sh_did: Did,
    pub sh_rkey: Rkey,
    pub repo_did: Did,
}

#[derive(Debug)]
pub struct Migrated {
    pub org_uri: AtUri,
    pub org_cid: Cid,
    pub org_record: String,
}

#[derive(Debug)]
pub enum MigrateState {
    Ready(Migrated),
    /// deleted, malformed or skipped
    Deleted,
    /// noop, blocklisted or unauthorized
    Ignored,
    /// pending or failed
    Pending,
    Missing,
}

impl Migrated {
    pub fn strong_ref(&self) -> StrongRef {
        StrongRef {
            uri: self.org_uri.clone(),
            cid: self.org_cid.clone(),
            extra_data: None,
        }
    }
}

#[derive(Debug, Default)]
pub struct Migration {
    pub org_uri: Option<AtUri>,
    pub org_records: Vec<Migrated>,
    pub blobs: Vec<BlobCopy>,
    /// why it migrated to nothing
    pub noop: Option<String>,
}

impl Migration {
    pub fn noop(why: impl Into<String>) -> Self {
        Self {
            noop: Some(why.into()),
            ..Self::default()
        }
    }
}

impl From<Migrated> for Migration {
    fn from(migrated: Migrated) -> Self {
        Self {
            org_uri: Some(migrated.org_uri.clone()),
            org_records: vec![migrated],
            ..Self::default()
        }
    }
}

#[derive(Debug)]
pub struct BlobCopy {
    pub did: Did,
    pub blob: Blob,
    pub source: Option<Did>,
    pub bytes: Option<Vec<u8>>,
}

#[derive(Debug)]
pub struct Ingested {
    pub record: Record,
    pub state: State,
    pub depends_on: Vec<AtUri>,
    pub repo_dids: Vec<Did>,
    pub repo: Option<RepoAlias>,
}

/// `records.state`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// waiting for a migrate worker
    Pending,
    /// produced org records
    Migrated,
    /// migrated to nothing on purpose; `note` says why
    Noop,
    /// on blocklist.csv
    Blocklisted,
    /// its author may not act on its target
    Unauthorized,
    Deleted,
    /// the body cannot be read
    Malformed,
    /// a target it needs is gone
    Skipped,
    /// retries spent
    Failed,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Migrated => "migrated",
            Self::Noop => "noop",
            Self::Blocklisted => "blocklisted",
            Self::Unauthorized => "unauthorized",
            Self::Deleted => "deleted",
            Self::Malformed => "malformed",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }
}

#[allow(clippy::large_enum_variant)]
pub enum Op {
    Put(Ingested),
    Delete { sh_uri: AtUri },
    Cursor(u64),
}

#[derive(Debug)]
pub struct Requeued {
    pub unauthorized: usize,
    pub patchless: usize,
    pub accounts: usize,
}

#[derive(Default)]
pub struct Written {
    pub puts: u64,
    pub deletes: u64,
    pub cursor: Option<u64>,
}

#[derive(Debug)]
pub struct Counts {
    pub pending: i64,
    pub retrying: i64,
    pub migrated: i64,
    pub malformed: i64,
    pub skipped: i64,
    pub failed: i64,
    pub deleted: i64,
    pub org_records: i64,
    pub seeded: i64,
    pub accounts_pending: i64,
    pub accounts_seeding: i64,
    pub accounts_done: i64,
    pub accounts_failed: i64,
}

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA busy_timeout=30000;  -- four migration workers and the ingest writer
             PRAGMA foreign_keys=ON;  -- depends_on's ON DELETE CASCADE is inert without it",
        )?;
        conn.execute_batch(include_str!("../schema.sql"))?;
        Ok(Self { conn })
    }

    /// What a restart re-does: unauthorized records, pulls with a new patch in
    /// merge-base.csv, and accounts a dead run held or that spent their retries.
    pub fn requeue(&mut self, patch_tips: &[(&str, &str)]) -> anyhow::Result<Requeued> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut requeued = Requeued {
            unauthorized: tx.execute(
                "UPDATE records SET state = 'pending', note = NULL WHERE state = 'unauthorized'",
                (),
            )?,
            patchless: 0,
            accounts: tx.execute(
                "UPDATE accounts SET state = 'pending', retry_count = 0, retry_after = 0
                 WHERE state IN ('seeding', 'failed')",
                (),
            )?,
        };
        for (sh_uri, tip) in patch_tips {
            requeued.patchless += tx
                .prepare_cached(
                    "UPDATE records SET state = 'pending'
                     WHERE sh_uri = ?1 AND state = 'migrated' AND NOT EXISTS(
                       SELECT 1 FROM migrated
                       WHERE sh_uri = ?1 AND org_uri LIKE '%/org.tangled.review.patch/%'
                         AND json_extract(org_record, '$.head.oid') = ?2)",
                )?
                .execute((sh_uri, tip))?;
        }
        tx.commit()?;
        Ok(requeued)
    }

    pub fn cursor(&self) -> Option<u64> {
        self.conn
            .query_one("SELECT value FROM meta WHERE key = 'cursor'", [], |row| {
                row.get::<_, String>(0)
            })
            .ok()?
            .parse()
            .ok()
    }

    pub fn counts(&self) -> anyhow::Result<Counts> {
        Ok(self.conn.query_one(
            "SELECT count(*) FILTER (WHERE state = 'pending' AND retry_after <= ?1),
                    count(*) FILTER (WHERE state = 'pending' AND retry_after >  ?1),
                    count(*) FILTER (WHERE state = 'migrated'),
                    count(*) FILTER (WHERE state = 'failed'),
                    count(*) FILTER (WHERE state = 'malformed'),
                    count(*) FILTER (WHERE state = 'deleted'),
                    count(*) FILTER (WHERE state = 'skipped'),
                    (SELECT count(*) FROM migrated),
                    (SELECT count(*) FROM migrated WHERE seeded = 1),
                    (SELECT count(*) FROM accounts WHERE state = 'pending'),
                    (SELECT count(*) FROM accounts WHERE state = 'seeding'),
                    (SELECT count(*) FROM accounts WHERE state = 'done'),
                    (SELECT count(*) FROM accounts WHERE state = 'failed')
             FROM records",
            (now(),),
            |row| {
                Ok(Counts {
                    pending: row.get(0)?,
                    retrying: row.get(1)?,
                    migrated: row.get(2)?,
                    failed: row.get(3)?,
                    malformed: row.get(4)?,
                    deleted: row.get(5)?,
                    skipped: row.get(6)?,
                    org_records: row.get(7)?,
                    seeded: row.get(8)?,
                    accounts_pending: row.get(9)?,
                    accounts_seeding: row.get(10)?,
                    accounts_done: row.get(11)?,
                    accounts_failed: row.get(12)?,
                })
            },
        )?)
    }
}
