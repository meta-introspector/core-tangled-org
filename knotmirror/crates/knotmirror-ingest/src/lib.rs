//! Mirror `org.tangled.git.refs` records into postgres.

use std::collections::HashSet;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bobbin_runtime::{Clock, WsConn, WsMessage, WsTransport};
use jacquard_common::types::collection::Collection as _;
use jacquard_common::types::did::Did;
use jacquard_common::types::tid::Tid;
use knotmirror_db::{Db, DbError, GitRefs, RefsUpsert};
use knotmirror_git::layout::{Layout, Tombstone};
use lexicons::org_tangled::git::refs::{Refs, RefsRecord};
use serde::Deserialize;
use serde_json::value::RawValue;
use thiserror::Error;
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};
use url::Url;

const REFS_COLLECTION: &str = RefsRecord::NSID;
const REFS_RKEY: &str = "self";
const TANGLED_PREFIX: &str = "org.tangled.";

pub const DEFAULT_CHECKPOINT_INTERVAL: Duration = Duration::from_secs(10);

const RECONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const RECONNECT_DELAY: Duration = Duration::from_secs(1);
const IDLE_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Error)]
pub enum IngestError {
    #[error("database: {0}")]
    Db(#[from] DbError),
    #[error("repo visibility task: {0}")]
    VisibilityTask(#[from] tokio::task::JoinError),
    #[error("invalid hydrant url: {0}")]
    Url(String),
}

pub struct IngestConfig {
    /// Base URL of hydrant; `http(s)://` is rewritten to `ws(s)://`.
    pub hydrant_url: Url,
    /// How often a stretch of events that touched no row still advances the stored cursor.
    pub checkpoint_interval: Duration,
}

impl IngestConfig {
    pub fn new(hydrant_url: Url) -> Self {
        Self {
            hydrant_url,
            checkpoint_interval: DEFAULT_CHECKPOINT_INTERVAL,
        }
    }
}

pub struct IngestRuntime {
    pub db: Db,
    pub layout: Layout,
    pub clock: Arc<dyn Clock>,
    pub ws: Arc<dyn WsTransport>,
    pub cancel: CancellationToken,
    pub sync_notify: Arc<Notify>,
    pub cleanup: Cleanup,
}

#[derive(Clone)]
pub struct Cleanup {
    queued: Arc<Mutex<HashSet<Did>>>,
    tx: mpsc::UnboundedSender<Did>,
}

impl Cleanup {
    pub fn enqueue(&self, did: Did) {
        let mut queued = self.queued.lock().unwrap_or_else(|e| e.into_inner());
        if queued.insert(did.clone()) {
            let _ = self.tx.send(did);
        }
    }
}

pub fn cleanup_worker(
    layout: Layout,
    cancel: CancellationToken,
) -> (Cleanup, impl Future<Output = ()>) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let cleanup = Cleanup {
        queued: Arc::default(),
        tx,
    };
    let worker_cleanup = cleanup.clone();
    let worker = async move {
        loop {
            let did = tokio::select! {
                () = cancel.cancelled() => break,
                did = rx.recv() => match did {
                    Some(did) => did,
                    None => break,
                },
            };
            worker_cleanup
                .queued
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&did);
            let worker_layout = layout.clone();
            let worker_did = did.clone();
            let result =
                tokio::task::spawn_blocking(move || worker_layout.cleanup_tombstoned(&worker_did))
                    .await;
            match result {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    warn!(%did, %error, "public repo cleanup failed, retrying");
                    tokio::select! {
                        () = cancel.cancelled() => break,
                        () = tokio::time::sleep(RECONNECT_DELAY) => worker_cleanup.enqueue(did),
                    }
                }
                Err(error) => {
                    warn!(%did, %error, "public repo cleanup task failed, retrying");
                    tokio::select! {
                        () = cancel.cancelled() => break,
                        () = tokio::time::sleep(RECONNECT_DELAY) => worker_cleanup.enqueue(did),
                    }
                }
            }
        }
    };
    (cleanup, worker)
}

#[derive(Debug, Deserialize)]
struct Frame {
    /// Absent on error frames.
    #[serde(default)]
    id: u64,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    record: Option<RecordFrame>,
    #[serde(default)]
    account: Option<AccountFrame>,
    /// Set on `type: "error"` frames, sent right before hydrant closes the stream.
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RecordFrame {
    did: Did,
    collection: String,
    rkey: String,
    action: String,
    #[serde(default)]
    record: Option<Box<RawValue>>,
    #[serde(default)]
    cid: Option<String>,
    /// The account's atproto commit rev. Kept as a string so a malformed one skips this
    /// record instead of failing the whole frame.
    #[serde(default)]
    rev: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AccountFrame {
    did: Did,
    active: bool,
    status: Option<String>,
}

fn stream_url(base: &Url, cursor: u64) -> Result<Url, IngestError> {
    let mut url = base.clone();
    let scheme = match url.scheme() {
        "http" => "ws",
        "https" => "wss",
        s @ ("ws" | "wss") => s,
        other => return Err(IngestError::Url(format!("unsupported scheme {other}"))),
    }
    .to_owned();
    url.set_scheme(&scheme)
        .map_err(|()| IngestError::Url(format!("cannot set scheme {scheme}")))?;
    url.set_path("/stream");
    url.query_pairs_mut()
        .clear()
        .append_pair("cursor", &cursor.to_string());
    Ok(url)
}

pub async fn run(config: IngestConfig, rt: IngestRuntime) -> Result<(), IngestError> {
    // fail fast on a bad url
    stream_url(&config.hydrant_url, 0)?;
    loop {
        if let Err(error) = session(&config, &rt).await {
            warn!(%error, "hydrant session failed, reconnecting");
        }
        if rt.cancel.is_cancelled() {
            break;
        }
        rt.clock.sleep(RECONNECT_DELAY).await;
    }
    info!("knotmirror-ingest stopped after shutdown signal");
    Ok(())
}

async fn session(config: &IngestConfig, rt: &IngestRuntime) -> Result<(), IngestError> {
    let last = rt.db.cursor().await?;
    let resume = last.map_or(0, |c| c + 1);
    let url = stream_url(&config.hydrant_url, resume)?;
    info!(%url, last, "connecting to hydrant /stream");

    let connect = tokio::select! {
        () = rt.cancel.cancelled() => return Ok(()),
        r = tokio::time::timeout(RECONNECT_TIMEOUT, rt.ws.connect(url)) => r,
    };
    match connect {
        Ok(Ok(conn)) => consume(conn, rt, config.checkpoint_interval).await?,
        Ok(Err(e)) => warn!(error = %e, "hydrant connect failed"),
        Err(_) => warn!(timeout = ?RECONNECT_TIMEOUT, "hydrant connect timed out"),
    }
    Ok(())
}

async fn consume(
    conn: WsConn,
    rt: &IngestRuntime,
    checkpoint_interval: Duration,
) -> Result<(), IngestError> {
    let WsConn {
        mut sink,
        mut stream,
    } = conn;
    let mut unflushed: Option<u64> = None;
    let mut next_flush = rt.clock.now_instant() + checkpoint_interval;
    let mut idle_deadline = rt.clock.now_instant() + IDLE_TIMEOUT;

    let result = loop {
        tokio::select! {
            biased;
            () = rt.cancel.cancelled() => {
                let _ = sink
                    .send(WsMessage::Close { code: 1000, reason: "knotmirror shutdown".to_owned() })
                    .await;
                break Ok(());
            }
            () = rt.clock.sleep_until(next_flush) => {
                flush(rt, &mut unflushed).await?;
                next_flush = rt.clock.now_instant() + checkpoint_interval;
            }
            () = rt.clock.sleep_until(idle_deadline) => {
                warn!(timeout = ?IDLE_TIMEOUT, "hydrant stream idle, reconnecting");
                break Ok(());
            }
            msg = stream.next() => {
                idle_deadline = rt.clock.now_instant() + IDLE_TIMEOUT;
                match msg {
                    None => {
                        warn!("hydrant stream ended");
                        break Ok(());
                    }
                    Some(Err(e)) => {
                        warn!(error = %e, "hydrant stream failed");
                        break Ok(());
                    }
                    Some(Ok(WsMessage::Text(text))) => {
                        let frame: Frame = match serde_json::from_str(&text) {
                            Ok(frame) => frame,
                            Err(e) => {
                                warn!(error = %e, "undecodable hydrant frame, reconnecting");
                                break Ok(());
                            }
                        };
                        if frame.kind == "error" {
                            warn!(
                                error = frame.error.as_deref().unwrap_or_default(),
                                message = frame.message.as_deref().unwrap_or_default(),
                                "hydrant closed stream with error"
                            );
                            break Ok(());
                        }
                        let cursor = frame.id;
                        if let Err(e) = handle(frame, rt).await {
                            break Err(e);
                        }
                        unflushed = Some(cursor);
                    }
                    Some(Ok(WsMessage::Ping(payload))) => {
                        if let Err(e) = sink.send(WsMessage::Pong(payload)).await {
                            warn!(error = %e, "hydrant pong failed");
                            break Ok(());
                        }
                    }
                    Some(Ok(WsMessage::Close { code, reason })) => {
                        debug!(code, %reason, "hydrant closed stream");
                        break Ok(());
                    }
                    Some(Ok(WsMessage::Pong(_) | WsMessage::Binary(_))) => {}
                }
            }
        }
    };
    flush(rt, &mut unflushed).await?;
    result
}

async fn flush(rt: &IngestRuntime, unflushed: &mut Option<u64>) -> Result<(), IngestError> {
    if let Some(cursor) = unflushed.take() {
        rt.db.set_cursor(cursor).await?;
        debug!(cursor, "checkpointed hydrant cursor");
    }
    Ok(())
}

async fn handle(frame: Frame, rt: &IngestRuntime) -> Result<(), IngestError> {
    let cursor = frame.id;

    if let Some(record) = frame.record {
        if !record.collection.starts_with(TANGLED_PREFIX) {
            return Ok(());
        }
        if record.collection == REFS_COLLECTION && record.rkey == REFS_RKEY {
            handle_refs(&record, cursor, rt).await?;
        }
        let did = &record.did;
        let Some(rev) = record.rev.as_deref() else {
            return Ok(());
        };
        if Tid::new(rev).is_err() {
            warn!(%did, cursor, rev, "malformed rev, skipping");
            return Ok(());
        }
        if rt.db.bump_rev(did, rev).await? {
            debug!(%did, cursor, rev, "atproto rev moved, queued resync");
            rt.sync_notify.notify_one();
        }
        Ok(())
    } else if let Some(account) = frame.account {
        let did = &account.did;
        if !account.active && account.status.as_deref() == Some("deleted") {
            remove_repo(rt, did).await?;
        } else if rt.db.set_account_active(did, account.active).await? {
            if account.active {
                rt.layout.restore(did, |t| t.account_inactive = false);
                rt.sync_notify.notify_one();
            } else {
                rt.layout.tombstone(did, |t| t.account_inactive = true);
            }
        }
        Ok(())
    } else {
        Ok(())
    }
}

pub async fn restore_visibility(
    db: &Db,
    layout: &Layout,
    cleanup: &Cleanup,
) -> Result<(), IngestError> {
    let tombstones = db.repo_tombstones().await?;
    let worker_layout = layout.clone();
    let (tombstones, quarantined) = tokio::task::spawn_blocking(move || {
        let quarantined = worker_layout.quarantined_repos().unwrap_or_else(|error| {
            warn!(%error, "public repo quarantine scan failed");
            Vec::new()
        });
        for row in &tombstones {
            worker_layout.tombstone(&row.did, |t| {
                *t = Tombstone {
                    refs_deleted: row.refs_deleted,
                    account_inactive: row.account_inactive,
                }
            });
        }
        (tombstones, quarantined)
    })
    .await?;
    for row in tombstones {
        if row.refs_deleted {
            cleanup.enqueue(row.did);
        }
    }
    for did in quarantined {
        cleanup.enqueue(did);
    }
    Ok(())
}

async fn remove_repo(rt: &IngestRuntime, did: &Did) -> Result<(), IngestError> {
    rt.db.mark_deleted(did).await?;
    rt.layout.tombstone(did, |t| t.refs_deleted = true);
    rt.cleanup.enqueue(did.clone());
    Ok(())
}

async fn handle_refs(
    record: &RecordFrame,
    cursor: u64,
    rt: &IngestRuntime,
) -> Result<(), IngestError> {
    let did = &record.did;
    match record.action.as_str() {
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
                    refs_cid: cid,
                    refs: &git_refs,
                })
                .await?;
            if changed {
                rt.layout.restore(did, |t| t.refs_deleted = false);
                debug!(%did, cursor, "stored refs");
                rt.sync_notify.notify_one();
            } else {
                debug!(%did, cursor, "refs unchanged, skipped write");
            }
            Ok(())
        }
        "delete" => {
            remove_repo(rt, did).await?;
            debug!(%did, cursor, "refs record deleted");
            Ok(())
        }
        other => {
            debug!(%did, cursor, action = other, "ignoring unknown record action");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bobbin_runtime::{MemWsResponder, MemWsServerFuture, MemWsTransport, SystemClock};
    use jacquard_common::deps::bytes::Bytes;
    use knotmirror_db::test_support::test_db;
    use tokio::sync::mpsc;
    use tokio::task::JoinHandle;

    use super::*;

    const DID: &str = "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa";

    struct Hydrant {
        frames: Vec<String>,
        connects: AtomicUsize,
    }

    impl MemWsResponder for Hydrant {
        fn spawn_server(
            &self,
            _url: Url,
            recv: mpsc::UnboundedReceiver<WsMessage>,
            send: mpsc::Sender<WsMessage>,
        ) -> MemWsServerFuture {
            self.connects.fetch_add(1, Ordering::SeqCst);
            let frames = self.frames.clone();
            Box::pin(async move {
                for frame in frames {
                    let _ = send.send(WsMessage::Text(frame)).await;
                }
                let _open = (recv, send);
                std::future::pending::<()>().await;
            })
        }
    }

    fn start(
        db: &Db,
        hydrant: &Arc<Hydrant>,
    ) -> (JoinHandle<Result<(), IngestError>>, CancellationToken) {
        let cancel = CancellationToken::new();
        let layout = knotmirror_git::layout::Layout::new(std::env::temp_dir());
        let (cleanup, worker) = cleanup_worker(layout.clone(), cancel.clone());
        tokio::spawn(worker);
        let runtime = IngestRuntime {
            db: db.clone(),
            layout,
            clock: Arc::new(SystemClock::new()),
            ws: MemWsTransport::shared(hydrant.clone()),
            cancel: cancel.clone(),
            sync_notify: Arc::default(),
            cleanup,
        };
        let config = IngestConfig::new(Url::parse("http://127.0.0.1:1").unwrap());
        (tokio::spawn(run(config, runtime)), cancel)
    }

    async fn rename(db: &Db, from: &str, to: &str) {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "alter table {from} rename to {to}"
        )))
        .execute(db.pool())
        .await
        .unwrap();
    }

    async fn eventually(done: impl AsyncFn() -> bool) {
        let wait = async {
            while !done().await {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), wait)
            .await
            .expect("the ingest never recovered");
    }

    #[tokio::test]
    async fn public_git_follows_account_and_refs_events() {
        let Some(db) = test_db().await else { return };
        let root = tempfile::tempdir().unwrap();
        let did = Did::new_owned(DID).unwrap();
        let sibling = Did::new_static("did:plc:sibling").unwrap();
        let layout = knotmirror_git::layout::Layout::new(root.path().to_owned());
        for repo in [&did, &sibling] {
            gix::init_bare(layout.repo_path(repo)).unwrap();
            db.upsert_refs(RefsUpsert {
                did: repo,
                refs_cid: "cid",
                refs: &GitRefs {
                    default_branch: "main".into(),
                    refs: Bytes::new(),
                },
            })
            .await
            .unwrap();
        }
        let cancel = CancellationToken::new();
        let (cleanup, worker) = cleanup_worker(layout.clone(), cancel.clone());
        tokio::spawn(worker);
        let rt = IngestRuntime {
            db,
            layout: layout.clone(),
            clock: Arc::new(SystemClock::new()),
            ws: MemWsTransport::shared(Arc::new(Hydrant {
                frames: Vec::new(),
                connects: AtomicUsize::new(0),
            })),
            cancel,
            sync_notify: Arc::default(),
            cleanup: cleanup.clone(),
        };
        let account = |active, status| {
            serde_json::from_value(serde_json::json!({
            "id": 7, "type": "account", "account": { "did": DID, "active": active, "status": status },
        })).unwrap()
        };
        assert!(layout.open(&did).is_ok());

        let refs = |action| {
            serde_json::from_value(serde_json::json!({
                "id": 8, "type": "record", "record": {
                    "did": DID, "collection": REFS_COLLECTION, "rkey": REFS_RKEY, "action": action,
                    "record": { "defaultBranch": "main", "refs": {"$bytes": ""} }, "cid": "next"
                },
            }))
            .unwrap()
        };
        handle(account(false, "suspended"), &rt).await.unwrap();
        handle(refs("update"), &rt).await.unwrap();
        assert!(layout.repo_path(&did).is_dir());
        assert!(layout.open(&did).is_err());
        assert!(layout.open_scratch(&[&sibling, &did]).is_err());
        assert!(layout.open(&sibling).is_ok());
        let restarted = Layout::new(root.path().to_owned());
        let (restart_cleanup, restart_worker) =
            cleanup_worker(restarted.clone(), rt.cancel.clone());
        tokio::spawn(restart_worker);
        restore_visibility(&rt.db, &restarted, &restart_cleanup)
            .await
            .unwrap();
        assert!(restarted.open(&did).is_err());
        assert!(restarted.repo_path(&did).is_dir());
        assert!(restarted.open(&sibling).is_ok());

        handle(account(true, ""), &rt).await.unwrap();
        assert!(layout.open(&did).is_ok());

        handle(refs("delete"), &rt).await.unwrap();
        eventually(async || !layout.repo_path(&did).exists()).await;
        assert!(layout.open(&did).is_err());
        handle(account(true, ""), &rt).await.unwrap();
        assert!(layout.open(&did).is_err());

        handle(refs("create"), &rt).await.unwrap();
        assert!(!layout.repo_path(&did).exists());
        gix::init_bare(layout.repo_path(&did)).unwrap();
        assert!(layout.open(&did).is_ok());

        handle(account(false, "deleted"), &rt).await.unwrap();
        eventually(async || !layout.repo_path(&did).exists()).await;
        assert!(layout.open(&sibling).is_ok());
    }

    #[tokio::test]
    async fn startup_sweeps_quarantines_left_by_an_earlier_process() {
        let Some(db) = test_db().await else { return };
        let root = tempfile::tempdir().unwrap();
        let did: Did = Did::new_owned(DID).unwrap();
        let leftover = root
            .path()
            .join(".knot-deleted")
            .join(did.as_str())
            .join("repo-leftover");
        std::fs::create_dir_all(leftover.join("repo")).unwrap();
        let layout = Layout::new(root.path().to_owned());
        let cancel = CancellationToken::new();
        let (cleanup, worker) = cleanup_worker(layout.clone(), cancel.clone());
        let task = tokio::spawn(worker);

        restore_visibility(&db, &layout, &cleanup).await.unwrap();
        eventually(async || !leftover.exists()).await;

        cancel.cancel();
        task.await.unwrap();
    }

    #[tokio::test]
    async fn a_cleanup_error_does_not_stop_the_next_repo_frame() {
        let Some(db) = test_db().await else { return };
        let root = tempfile::tempdir().unwrap();
        let deleted = Did::new_owned(DID).unwrap();
        let sibling = Did::new_static("did:plc:sibling").unwrap();
        let refs = GitRefs {
            default_branch: "main".into(),
            refs: Bytes::new(),
        };
        for did in [&deleted, &sibling] {
            db.upsert_refs(RefsUpsert {
                did,
                refs_cid: "cid",
                refs: &refs,
            })
            .await
            .unwrap();
        }
        let layout = Layout::new(root.path().to_owned());
        gix::init_bare(layout.repo_path(&deleted)).unwrap();
        std::fs::write(root.path().join(".knot-deleted"), b"not a directory").unwrap();
        let cancel = CancellationToken::new();
        let (cleanup, worker) = cleanup_worker(layout.clone(), cancel.clone());
        let cleanup_task = tokio::spawn(worker);
        let rt = IngestRuntime {
            db: db.clone(),
            layout: layout.clone(),
            clock: Arc::new(SystemClock::new()),
            ws: MemWsTransport::shared(Arc::new(Hydrant {
                frames: Vec::new(),
                connects: AtomicUsize::new(0),
            })),
            cancel: cancel.clone(),
            sync_notify: Arc::default(),
            cleanup,
        };
        let frame = |value| serde_json::from_value(value).unwrap();
        handle(
            frame(serde_json::json!({
                "id": 7, "type": "account",
                "account": { "did": DID, "active": false, "status": "deleted" },
            })),
            &rt,
        )
        .await
        .unwrap();
        handle(
            frame(serde_json::json!({
                "id": 8, "type": "record",
                "record": {
                    "did": sibling, "collection": "org.tangled.feed.comment",
                    "rkey": "one", "action": "create", "rev": "3jzfcijpj2z2a",
                },
            })),
            &rt,
        )
        .await
        .unwrap();

        assert!(
            db.pending_repos(i64::MAX, 10)
                .await
                .unwrap()
                .iter()
                .any(|r| r.did == sibling)
        );
        assert!(layout.repo_path(&deleted).exists());
        assert!(layout.open(&deleted).is_err());

        cancel.cancel();
        cleanup_task.await.unwrap();
    }

    #[tokio::test]
    async fn a_database_error_on_an_event_reconnects_and_replays_it() {
        let Some(db) = test_db().await else {
            return;
        };
        let did = Did::new_owned(DID).unwrap();
        let refs = GitRefs {
            default_branch: "main".into(),
            refs: Bytes::new(),
        };
        db.upsert_refs(RefsUpsert {
            did: &did,
            refs_cid: "cid",
            refs: &refs,
        })
        .await
        .unwrap();
        let hydrant = Arc::new(Hydrant {
            frames: vec![format!(
                r#"{{"id":7,"type":"account","account":{{"did":"{DID}","active":false}}}}"#
            )],
            connects: AtomicUsize::new(0),
        });

        rename(&db, "repos", "repos_away").await;
        let (mut task, cancel) = start(&db, &hydrant);
        let exited = tokio::time::timeout(Duration::from_millis(300), &mut task).await;
        assert!(exited.is_err(), "ingest exited with {exited:?}");

        rename(&db, "repos_away", "repos").await;
        eventually(async || {
            sqlx::query_scalar("select deleted_at is not null from repos")
                .fetch_one(db.pool())
                .await
                .unwrap()
        })
        .await;
        cancel.cancel();
        task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_database_error_reading_the_cursor_waits_for_the_next_connect() {
        let Some(db) = test_db().await else {
            return;
        };
        let hydrant = Arc::new(Hydrant {
            frames: Vec::new(),
            connects: AtomicUsize::new(0),
        });

        rename(&db, "hydrant_cursor", "hydrant_cursor_away").await;
        let (mut task, cancel) = start(&db, &hydrant);
        let exited = tokio::time::timeout(Duration::from_millis(300), &mut task).await;
        assert!(exited.is_err(), "ingest exited with {exited:?}");
        assert_eq!(hydrant.connects.load(Ordering::SeqCst), 0);

        rename(&db, "hydrant_cursor_away", "hydrant_cursor").await;
        eventually(async || hydrant.connects.load(Ordering::SeqCst) > 0).await;
        cancel.cancel();
        task.await.unwrap().unwrap();
    }
}
