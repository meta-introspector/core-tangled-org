use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bobbin_knot_proxy::KnotHost;
use bobbin_runtime::{Clock, WsConn, WsMessage, WsTransport};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::client::authority;
use crate::firehose::{self, COLLABORATOR_INVITE_COLLECTION, Frame, MEMBER_INVITE_COLLECTION};

const SUBSCRIBE_REPOS_PATH: &str = "xrpc/com.atproto.sync.subscribeRepos";
const RECONNECT_INITIAL: Duration = Duration::from_secs(1);
const RECONNECT_MAX: Duration = Duration::from_secs(60);
const HEALTHY_SESSION_MIN: Duration = Duration::from_secs(15);
const LIVENESS_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Clone)]
pub struct StreamConfig {
    pub ws: Arc<dyn WsTransport>,
    pub clock: Arc<dyn Clock>,
    pub cancel: CancellationToken,
}

pub trait FeedHandler: Send + Sync + 'static {
    fn member_invite(&self, _subject: &Did<DefaultStr>) {}
    fn collaborator_invite(&self, _repo: &Did<DefaultStr>, _subject: &Did<DefaultStr>) {}
    fn outdated_cursor(&self) {}
}

enum SessionEnd {
    Cancelled,
    Closed { progressed: bool },
    ConnectFailed,
    Resync,
}

enum Outcome {
    Progressed,
    Idle,
    Resync,
}

pub async fn run_stream(
    cfg: &StreamConfig,
    host: &KnotHost,
    handler: &dyn FeedHandler,
    initial_cursor: i64,
) {
    let mut cursor = initial_cursor;
    let mut backoff = RECONNECT_INITIAL;
    loop {
        if cfg.cancel.is_cancelled() {
            return;
        }
        let started = cfg.clock.now_instant();
        let end = run_session(cfg, host, handler, &mut cursor).await;
        match end {
            SessionEnd::Cancelled => return,
            SessionEnd::Resync => {
                cursor = 0;
                backoff = RECONNECT_INITIAL;
            }
            SessionEnd::Closed { progressed: false } | SessionEnd::ConnectFailed => {}
            SessionEnd::Closed { progressed: true } => {
                let elapsed = cfg.clock.now_instant().saturating_duration_since(started);
                if session_was_healthy(&end, elapsed) {
                    backoff = RECONNECT_INITIAL;
                }
            }
        }
        let delay = jitter_delay(backoff, cfg.clock.now_unix_micros().raw());
        tokio::select! {
            _ = cfg.cancel.cancelled() => return,
            _ = cfg.clock.sleep(delay) => {}
        }
        backoff = (backoff * 2).min(RECONNECT_MAX);
    }
}

fn session_was_healthy(end: &SessionEnd, elapsed: Duration) -> bool {
    matches!(end, SessionEnd::Closed { progressed: true }) && elapsed >= HEALTHY_SESSION_MIN
}

fn jitter_delay(base: Duration, entropy: u64) -> Duration {
    let frac = (entropy % 1024) as f64 / 1024.0;
    base.mul_f64(0.5 + 0.5 * frac)
}

async fn run_session(
    cfg: &StreamConfig,
    host: &KnotHost,
    handler: &dyn FeedHandler,
    cursor: &mut i64,
) -> SessionEnd {
    let Some(url) = subscribe_url(host, *cursor) else {
        return SessionEnd::ConnectFailed;
    };
    let conn = tokio::select! {
        _ = cfg.cancel.cancelled() => return SessionEnd::Cancelled,
        res = cfg.ws.connect(url) => match res {
            Ok(conn) => conn,
            Err(err) => {
                tracing::warn!(host = %authority(host), error = %err, "firehose connect failed");
                return SessionEnd::ConnectFailed;
            }
        },
    };
    let WsConn {
        mut sink,
        mut stream,
    } = conn;
    let mut progressed = false;
    loop {
        let message = tokio::select! {
            _ = cfg.cancel.cancelled() => return SessionEnd::Cancelled,
            _ = cfg.clock.sleep(LIVENESS_TIMEOUT) => {
                tracing::warn!(host = %authority(host), "firehose went quiet, reconnecting");
                return SessionEnd::Closed { progressed };
            }
            message = stream.next() => message,
        };
        match message {
            None => return SessionEnd::Closed { progressed },
            Some(Ok(WsMessage::Binary(bytes))) => match dispatch(&bytes, handler, cursor) {
                Outcome::Resync => return SessionEnd::Resync,
                Outcome::Progressed => progressed = true,
                Outcome::Idle => {}
            },
            Some(Ok(WsMessage::Ping(payload))) => {
                let _ = sink.send(WsMessage::Pong(payload)).await;
            }
            Some(Ok(WsMessage::Close { .. })) => return SessionEnd::Closed { progressed },
            Some(Ok(_)) => {}
            Some(Err(err)) => {
                tracing::warn!(host = %authority(host), error = %err, "firehose read error");
                return SessionEnd::Closed { progressed };
            }
        }
    }
}

fn dispatch(data: &[u8], handler: &dyn FeedHandler, cursor: &mut i64) -> Outcome {
    let frame = match firehose::decode_frame(data) {
        Ok(frame) => frame,
        Err(err) => {
            log_undecodable(&err);
            return Outcome::Idle;
        }
    };
    match frame {
        Frame::Commit(commit) => {
            *cursor = (*cursor).max(commit.seq);
            dispatch_commit(&commit, handler);
            Outcome::Progressed
        }
        _ if firehose::is_outdated_cursor(&frame) => {
            handler.outdated_cursor();
            Outcome::Resync
        }
        _ if firehose::is_future_cursor(&frame) => {
            tracing::warn!("firehose cursor is ahead of the knot, resuming live");
            Outcome::Resync
        }
        Frame::Error { name, message } => {
            tracing::warn!(%name, %message, "firehose error frame");
            Outcome::Idle
        }
        _ => Outcome::Idle,
    }
}

fn log_undecodable(err: &firehose::FirehoseError) {
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if LOGGED.swap(true, Ordering::Relaxed) {
        tracing::debug!(error = %err, "undecodable firehose frame");
    } else {
        tracing::warn!(error = %err, "undecodable firehose frame, further failures log at debug");
    }
}

fn dispatch_commit(commit: &firehose::Commit, handler: &dyn FeedHandler) {
    for op in &commit.records {
        match op.collection.as_str() {
            MEMBER_INVITE_COLLECTION => {
                if let Ok(subject) = Did::new_owned(op.rkey.as_str()) {
                    handler.member_invite(&subject);
                }
            }
            COLLABORATOR_INVITE_COLLECTION => {
                if let Ok(subject) = Did::new_owned(op.rkey.as_str()) {
                    handler.collaborator_invite(&commit.repo, &subject);
                }
            }
            _ => {}
        }
    }
}

fn subscribe_url(host: &KnotHost, cursor: i64) -> Option<Url> {
    let scheme = if host.url().scheme() == "https" {
        "wss"
    } else {
        "ws"
    };
    let base = format!("{scheme}://{}/{SUBSCRIBE_REPOS_PATH}", authority(host));
    let full = if cursor != 0 {
        format!("{base}?cursor={cursor}")
    } else {
        base
    };
    Url::parse(&full).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bobbin_runtime::{
        NetworkError, SystemClock, WsConnectFuture, WsMessageFuture, WsSendFuture, WsSink, WsStream,
    };
    use bytes::Bytes;
    use parking_lot::Mutex;

    use super::*;
    use crate::firehose::testcbor::*;

    #[derive(Clone, Debug, PartialEq)]
    enum Entry {
        Member(Did<DefaultStr>),
        Collaborator(Did<DefaultStr>, Did<DefaultStr>),
        Outdated,
    }

    #[derive(Default)]
    struct RecordingHandler {
        entries: Mutex<Vec<Entry>>,
    }

    impl RecordingHandler {
        fn push(&self, entry: Entry) {
            self.entries.lock().push(entry);
        }

        fn entries(&self) -> Vec<Entry> {
            self.entries.lock().clone()
        }
    }

    impl FeedHandler for RecordingHandler {
        fn member_invite(&self, subject: &Did<DefaultStr>) {
            self.push(Entry::Member(subject.clone()));
        }

        fn collaborator_invite(&self, repo: &Did<DefaultStr>, subject: &Did<DefaultStr>) {
            self.push(Entry::Collaborator(repo.clone(), subject.clone()));
        }

        fn outdated_cursor(&self) {
            self.push(Entry::Outdated);
        }
    }

    struct ScriptStream {
        msgs: VecDeque<WsMessage>,
    }
    impl WsStream for ScriptStream {
        fn next<'a>(&'a mut self) -> WsMessageFuture<'a> {
            Box::pin(async move { self.msgs.pop_front().map(Ok) })
        }
    }

    struct RecordSink {
        sent: Arc<Mutex<Vec<WsMessage>>>,
    }
    impl WsSink for RecordSink {
        fn send<'a>(&'a mut self, message: WsMessage) -> WsSendFuture<'a> {
            let sent = self.sent.clone();
            Box::pin(async move {
                sent.lock().push(message);
                Ok(())
            })
        }
    }

    struct ScriptWs {
        sessions: Mutex<Vec<VecDeque<WsMessage>>>,
        sent: Arc<Mutex<Vec<WsMessage>>>,
        connects: AtomicUsize,
        fail: bool,
    }

    impl ScriptWs {
        fn new(sessions: Vec<VecDeque<WsMessage>>) -> Self {
            Self {
                sessions: Mutex::new(sessions),
                sent: Arc::new(Mutex::new(Vec::new())),
                connects: AtomicUsize::new(0),
                fail: false,
            }
        }

        fn connect_count(&self) -> usize {
            self.connects.load(Ordering::SeqCst)
        }
    }

    impl WsTransport for ScriptWs {
        fn connect(&self, _url: Url) -> WsConnectFuture {
            self.connects.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                return Box::pin(async {
                    Err(NetworkError::Connect("scripted failure".to_owned()))
                });
            }
            let mut sessions = self.sessions.lock();
            let msgs = if sessions.is_empty() {
                VecDeque::new()
            } else {
                sessions.remove(0)
            };
            drop(sessions);
            let sent = self.sent.clone();
            Box::pin(async move {
                Ok(WsConn {
                    sink: Box::new(RecordSink { sent }),
                    stream: Box::new(ScriptStream { msgs }),
                })
            })
        }
    }

    fn cfg(ws: Arc<dyn WsTransport>, cancel: CancellationToken) -> StreamConfig {
        StreamConfig {
            ws,
            clock: Arc::new(SystemClock::new()),
            cancel,
        }
    }

    fn session(frames: Vec<WsMessage>) -> VecDeque<WsMessage> {
        VecDeque::from(frames)
    }

    fn invite_commit(repo: &str, seq: i64, collection: &str, rkey: &str) -> WsMessage {
        let record = unhex(FROZEN_BARE_REF);
        WsMessage::Binary(
            commit_frame(
                repo,
                seq,
                vec![invite_op(collection, rkey, Some(TEST_CID.to_vec()))],
                car(&[&record]),
            )
            .into(),
        )
    }

    fn did(s: &str) -> Did<DefaultStr> {
        Did::new_owned(s).unwrap()
    }

    #[tokio::test]
    async fn session_dispatches_invites_refs_pongs_and_advances_cursor() {
        let handler = RecordingHandler::default();
        let repo = "did:plc:scallop";
        let ref_record = unhex(FROZEN_PUSHED_REF);
        let frames = session(vec![
            invite_commit(
                "did:plc:limpet",
                100,
                crate::firehose::MEMBER_INVITE_COLLECTION,
                "did:plc:boltless",
            ),
            invite_commit(
                repo,
                200,
                crate::firehose::COLLABORATOR_INVITE_COLLECTION,
                "did:plc:olaren",
            ),
            WsMessage::Ping(Bytes::from_static(b"ka")),
            WsMessage::Binary(
                commit_frame(
                    repo,
                    300,
                    vec![git_ref_op(
                        "create",
                        "refs~2fheads~2fmain",
                        Some(TEST_CID.to_vec()),
                    )],
                    car(&[&ref_record]),
                )
                .into(),
            ),
            WsMessage::Binary(
                commit_frame(
                    repo,
                    400,
                    vec![git_ref_op("delete", "refs~2ftags~2fv1", None)],
                    car(&[]),
                )
                .into(),
            ),
            WsMessage::Close {
                code: 1000,
                reason: String::new(),
            },
        ]);
        let script = ScriptWs::new(vec![frames]);
        let sent = script.sent.clone();
        let ws: Arc<dyn WsTransport> = Arc::new(script);
        let config = cfg(ws, CancellationToken::new());
        let host = KnotHost::parse("http://oyster.cafe").unwrap();
        let mut cursor = 0i64;

        let end = run_session(&config, &host, &handler, &mut cursor).await;

        assert!(matches!(end, SessionEnd::Closed { progressed: true }));
        assert_eq!(cursor, 400);
        assert_eq!(
            handler.entries(),
            vec![
                Entry::Member(did("did:plc:boltless")),
                Entry::Collaborator(did(repo), did("did:plc:olaren")),
            ],
        );
        let sent = sent.lock();
        assert_eq!(sent.len(), 1);
        assert!(matches!(&sent[0], WsMessage::Pong(p) if p.as_ref() == b"ka"));
    }

    #[tokio::test]
    async fn outdated_cursor_info_ends_the_session_in_resync() {
        let handler = RecordingHandler::default();
        let mut frames = encode_one(&Val::Map(vec![(t("t"), t("#info"))]));
        frames.extend(encode_one(&Val::Map(vec![(
            t("name"),
            t("OutdatedCursor"),
        )])));
        let ws: Arc<dyn WsTransport> = Arc::new(ScriptWs::new(vec![session(vec![
            WsMessage::Binary(frames.into()),
            WsMessage::Close {
                code: 1000,
                reason: String::new(),
            },
        ])]));
        let config = cfg(ws, CancellationToken::new());
        let host = KnotHost::parse("http://oyster.cafe").unwrap();
        let mut cursor = 42i64;

        let end = run_session(&config, &host, &handler, &mut cursor).await;

        assert!(matches!(end, SessionEnd::Resync));
        assert_eq!(handler.entries(), vec![Entry::Outdated]);
    }

    #[tokio::test]
    async fn future_cursor_error_frame_resumes_live() {
        let handler = RecordingHandler::default();
        let mut error = encode_one(&Val::Map(vec![(t("op"), Val::Nint(0))]));
        error.extend(encode_one(&Val::Map(vec![
            (t("error"), t("FutureCursor")),
            (t("message"), t("the cursor is ahead of this stream")),
        ])));
        let ws: Arc<dyn WsTransport> = Arc::new(ScriptWs::new(vec![session(vec![
            WsMessage::Binary(error.into()),
            WsMessage::Close {
                code: 1000,
                reason: String::new(),
            },
        ])]));
        let config = cfg(ws, CancellationToken::new());
        let host = KnotHost::parse("http://oyster.cafe").unwrap();
        let mut cursor = 42i64;

        let end = run_session(&config, &host, &handler, &mut cursor).await;

        assert!(matches!(end, SessionEnd::Resync));
        assert!(handler.entries().is_empty());
    }

    #[tokio::test]
    async fn undecodable_frames_are_skipped_and_stream_keeps_delivering() {
        let handler = RecordingHandler::default();
        let ws: Arc<dyn WsTransport> = Arc::new(ScriptWs::new(vec![session(vec![
            WsMessage::Binary(Bytes::from_static(b"\xff\xffnot cbor")),
            invite_commit(
                "did:plc:limpet",
                500,
                crate::firehose::MEMBER_INVITE_COLLECTION,
                "did:plc:boltless",
            ),
            WsMessage::Close {
                code: 1000,
                reason: String::new(),
            },
        ])]));
        let config = cfg(ws, CancellationToken::new());
        let host = KnotHost::parse("http://oyster.cafe").unwrap();
        let mut cursor = 0i64;

        let end = run_session(&config, &host, &handler, &mut cursor).await;

        assert!(matches!(end, SessionEnd::Closed { progressed: true }));
        assert_eq!(cursor, 500);
        assert_eq!(
            handler.entries(),
            vec![Entry::Member(did("did:plc:boltless"))]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn run_stream_resets_cursor_and_reconnects_on_outdated_cursor() {
        let handler = Arc::new(RecordingHandler::default());
        let mut frames = encode_one(&Val::Map(vec![(t("t"), t("#info"))]));
        frames.extend(encode_one(&Val::Map(vec![(
            t("name"),
            t("OutdatedCursor"),
        )])));
        let ws = Arc::new(ScriptWs::new(vec![
            session(vec![WsMessage::Binary(frames.into())]),
            session(vec![invite_commit(
                "did:plc:limpet",
                700,
                crate::firehose::MEMBER_INVITE_COLLECTION,
                "did:plc:boltless",
            )]),
            session(vec![]),
        ]));
        let cancel = CancellationToken::new();
        let config = cfg(ws.clone(), cancel.clone());
        let host = KnotHost::parse("http://oyster.cafe").unwrap();
        let task_handler = handler.clone();
        let task = tokio::spawn(async move {
            run_stream(&config, &host, task_handler.as_ref(), 900).await;
        });
        for _ in 0..30 {
            tokio::time::advance(Duration::from_secs(1)).await;
            if handler.entries().len() >= 2 {
                break;
            }
        }
        cancel.cancel();
        task.await.unwrap();

        assert_eq!(
            handler.entries(),
            vec![Entry::Outdated, Entry::Member(did("did:plc:boltless"))],
            "an outdated cursor resyncs to live and keeps delivering after the reconnect"
        );
        assert!(
            ws.connect_count() >= 2,
            "the stream must dial again after a resync"
        );
    }

    #[tokio::test]
    async fn pre_cancelled_stream_returns_without_connecting() {
        let handler = RecordingHandler::default();
        let ws: Arc<dyn WsTransport> = Arc::new(ScriptWs {
            sessions: Mutex::new(Vec::new()),
            sent: Arc::new(Mutex::new(Vec::new())),
            connects: AtomicUsize::new(0),
            fail: true,
        });
        let cancel = CancellationToken::new();
        cancel.cancel();
        let config = cfg(ws, cancel);
        let host = KnotHost::parse("http://oyster.cafe").unwrap();

        run_stream(&config, &host, &handler, 0).await;
    }

    #[test]
    fn subscribe_url_carries_scheme_path_and_cursor() {
        let host = KnotHost::parse("http://oyster.cafe").unwrap();
        assert_eq!(
            subscribe_url(&host, 0).unwrap().as_str(),
            "ws://oyster.cafe/xrpc/com.atproto.sync.subscribeRepos"
        );
        assert_eq!(
            subscribe_url(&host, 42).unwrap().as_str(),
            "ws://oyster.cafe/xrpc/com.atproto.sync.subscribeRepos?cursor=42"
        );
        let secure = KnotHost::parse("https://nel.pet").unwrap();
        assert_eq!(
            subscribe_url(&secure, 7).unwrap().as_str(),
            "wss://nel.pet/xrpc/com.atproto.sync.subscribeRepos?cursor=7"
        );
    }

    #[test]
    fn only_a_long_lived_session_resets_backoff() {
        assert!(session_was_healthy(
            &SessionEnd::Closed { progressed: true },
            HEALTHY_SESSION_MIN
        ));
        assert!(
            !session_was_healthy(
                &SessionEnd::Closed { progressed: true },
                HEALTHY_SESSION_MIN - Duration::from_millis(1)
            ),
            "a knot that flaps faster than the healthy floor must keep backing off"
        );
        assert!(!session_was_healthy(
            &SessionEnd::Closed { progressed: false },
            Duration::from_secs(3600)
        ));
        assert!(!session_was_healthy(
            &SessionEnd::ConnectFailed,
            Duration::from_secs(3600)
        ));
        assert!(!session_was_healthy(
            &SessionEnd::Resync,
            Duration::from_secs(3600)
        ));
    }

    #[test]
    fn jitter_delay_stays_within_half_to_full_window() {
        let base = Duration::from_secs(8);
        [0u64, 1, 511, 512, 1023, 1024, u64::MAX]
            .into_iter()
            .for_each(|entropy| {
                let delay = jitter_delay(base, entropy);
                assert!(delay >= base / 2, "delay {delay:?} below half of {base:?}");
                assert!(delay <= base, "delay {delay:?} above {base:?}");
            });
    }
}
