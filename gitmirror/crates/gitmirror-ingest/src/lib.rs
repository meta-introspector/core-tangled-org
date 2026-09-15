//! Mirror `org.tangled.git.refs` records into postgres.
//!
//! Runs hydrant in-process rather than talking to one over a websocket the way `bobbin-ingest`
//! does, so there is no session/reconnect machinery here: hydrant owns the firehose, and this
//! crate only drains the ordered event stream it hands back.
//!
//! Fetching the git objects those refs point at is `gitmirror-sync`'s job; this crate never
//! touches the `state` / `error_msg` / `retry_*` columns.

use std::sync::Arc;
use std::time::Duration;

use bobbin_runtime::Clock;
use gitmirror_db::{Db, DbError, GitRefs, RefsUpsert};
use hydrant::FilterMode;
use hydrant::control::{EventStream, Hydrant};
use hydrant::deps::futures::StreamExt as _;
use jacquard_common::types::collection::Collection as _;
use lexicons::org_tangled::git::refs::{Refs, RefsRecord};
use thiserror::Error;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

const REFS_COLLECTION: &str = RefsRecord::NSID;
const REFS_RKEY: &str = "self";

pub const DEFAULT_CHECKPOINT_INTERVAL: Duration = Duration::from_secs(10);

const RESUBSCRIBE_DELAY: Duration = Duration::from_secs(1);

#[derive(Debug, Error)]
pub enum IngestError {
    #[error("database: {0}")]
    Db(#[from] DbError),
    #[error("hydrant: {0}")]
    Hydrant(String),
}

pub struct IngestConfig {
    pub hydrant: hydrant::config::Config,
    /// How often a stretch of events that touched no row still advances the stored cursor.
    pub checkpoint_interval: Duration,
}

impl IngestConfig {
    pub fn new(hydrant: hydrant::config::Config) -> Self {
        Self {
            hydrant,
            checkpoint_interval: DEFAULT_CHECKPOINT_INTERVAL,
        }
    }
}

pub struct IngestRuntime {
    pub db: Db,
    pub clock: Arc<dyn Clock>,
    pub cancel: CancellationToken,
}

pub async fn run(config: IngestConfig, rt: IngestRuntime) -> Result<(), IngestError> {
    let IngestConfig {
        hydrant: hydrant_config,
        checkpoint_interval,
    } = config;

    let hydrant = Hydrant::new(hydrant_config)
        .await
        .map_err(|e| IngestError::Hydrant(format!("open hydrant: {e}")))?;

    hydrant
        .filter
        .set_mode(FilterMode::Filter)
        .set_signals([REFS_COLLECTION])
        .set_collections([REFS_COLLECTION])
        .apply()
        .await
        .map_err(|e| IngestError::Hydrant(format!("apply filter: {e}")))?;

    let driver = hydrant
        .run()
        .map_err(|e| IngestError::Hydrant(format!("start hydrant: {e}")))?;

    tokio::select! {
        r = driver => r.map_err(|e| IngestError::Hydrant(e.to_string())),
        r = consume_forever(&hydrant, &rt, checkpoint_interval) => r,
        () = rt.cancel.cancelled() => {
            info!("gitmirror-ingest stopped after shutdown signal");
            Ok(())
        }
    }
}

async fn consume_forever(
    hydrant: &Hydrant,
    rt: &IngestRuntime,
    checkpoint_interval: Duration,
) -> Result<(), IngestError> {
    loop {
        let last = rt.db.cursor().await?;
        let resume = last.map_or(0, |c| c + 1);
        info!(resume, last, "subscribing to hydrant event stream");

        consume(hydrant.subscribe(Some(resume)), rt, checkpoint_interval).await?;

        if rt.cancel.is_cancelled() {
            return Ok(());
        }
        rt.clock.sleep(RESUBSCRIBE_DELAY).await;
    }
}

async fn consume(
    mut stream: EventStream,
    rt: &IngestRuntime,
    checkpoint_interval: Duration,
) -> Result<(), IngestError> {
    let mut unflushed: Option<u64> = None;
    let mut next_flush = rt.clock.now_instant() + checkpoint_interval;

    loop {
        tokio::select! {
            biased;
            () = rt.cancel.cancelled() => {
                flush(rt, &mut unflushed).await?;
                return Ok(());
            }
            () = rt.clock.sleep_until(next_flush) => {
                flush(rt, &mut unflushed).await?;
                next_flush = rt.clock.now_instant() + checkpoint_interval;
            }
            item = stream.next() => {
                let Some(item) = item else {
                    flush(rt, &mut unflushed).await?;
                    warn!("hydrant event stream ended");
                    return Ok(());
                };
                let event = match item {
                    Ok(event) => event,
                    Err(e) => {
                        flush(rt, &mut unflushed).await?;
                        warn!(error = %e, "hydrant event stream closed");
                        return Ok(());
                    }
                };
                let cursor = event.id;
                handle(event, rt).await?;
                unflushed = Some(cursor);
            }
        }
    }
}

async fn flush(rt: &IngestRuntime, unflushed: &mut Option<u64>) -> Result<(), IngestError> {
    if let Some(cursor) = unflushed.take() {
        rt.db.set_cursor(cursor).await?;
        debug!(cursor, "checkpointed hydrant cursor");
    }
    Ok(())
}

async fn handle(event: hydrant::control::Event, rt: &IngestRuntime) -> Result<(), IngestError> {
    let cursor = event.id;

    if let Some(record) = event.record {
        if record.collection.as_ref() != REFS_COLLECTION || record.rkey.as_ref() != REFS_RKEY {
            return Ok(());
        }
        let did = &record.did;
        match record.action.as_ref() {
            "create" | "update" => {
                let Some(raw) = record.record.as_ref() else {
                    warn!(%did, cursor, "refs create/update with no body, skipping");
                    return Ok(());
                };
                let Some(cid) = record.cid.as_ref() else {
                    warn!(%did, cursor, "refs create/update with no cid, skipping");
                    return Ok(());
                };
                let refs: Refs = match serde_json::from_str(raw.get()) {
                    Ok(refs) => refs,
                    Err(e) => {
                        warn!(%did, cursor, error = %e, "undecodable refs record, skipping");
                        return Ok(());
                    }
                };
                let git_refs = GitRefs {
                    default_branch: (&*refs.default_branch).into(),
                    refs: refs.refs,
                };
                let changed = rt
                    .db
                    .upsert_refs(RefsUpsert {
                        did,
                        refs_cid: &cid.to_string(),
                        refs: &git_refs,
                    })
                    .await?;
                if changed {
                    debug!(%did, cursor, "stored refs");
                } else {
                    debug!(%did, cursor, "refs unchanged, skipped write");
                }
                Ok(())
            }
            "delete" => {
                rt.db.mark_deleted(did).await?;
                info!(%did, cursor, "refs record deleted, tombstoned row");
                Ok(())
            }
            other => {
                debug!(%did, cursor, action = other, "ignoring unknown record action");
                Ok(())
            }
        }
    } else if let Some(account) = event.account
        && !account.active
    {
        let did = &account.did;
        rt.db.mark_deleted(did).await?;
        info!(%did, cursor, "account inactive, tombstoned row");
        Ok(())
    } else {
        Ok(())
    }
}
