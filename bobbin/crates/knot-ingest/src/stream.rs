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
use crate::firehose::{self, Frame, InviteOp};
use crate::legacy;

const SUBSCRIBE_REPOS_PATH: &str = "xrpc/com.atproto.sync.subscribeRepos";
const EVENTS_PATH: &str = "events";
const RECONNECT_INITIAL: Duration = Duration::from_secs(1);
const RECONNECT_MAX: Duration = Duration::from_secs(60);
const HEALTHY_SESSION_MIN: Duration = Duration::from_secs(15);
const LIVENESS_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Feed {
    Atproto,
    Legacy,
}

impl Feed {
    fn spec(self) -> (Self, &'static str, &'static str) {
        match self {
            Self::Atproto => (Self::Legacy, SUBSCRIBE_REPOS_PATH, "atproto firehose"),
            Self::Legacy => (Self::Atproto, EVENTS_PATH, "knot event stream"),
        }
    }

    fn other(self) -> Self {
        self.spec().0
    }

    fn label(self) -> &'static str {
        self.spec().2
    }

    pub fn live(self, clock: &dyn Clock) -> Cursor {
        match self {
            Self::Atproto => Cursor::start(self),
            Self::Legacy => Cursor::at(
                self,
                i64::try_from(clock.now_unix_micros().raw().saturating_mul(1_000))
                    .unwrap_or(i64::MAX),
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cursor {
    feed: Feed,
    seq: i64,
}

impl Cursor {
    pub const fn start(feed: Feed) -> Self {
        Self { feed, seq: 0 }
    }

    pub(crate) const fn at(feed: Feed, seq: i64) -> Self {
        Self { feed, seq }
    }

    pub const fn feed(self) -> Feed {
        self.feed
    }

    pub const fn seq(self) -> i64 {
        self.seq
    }

    pub fn advance(&mut self, seq: i64) {
        self.seq = self.seq.max(seq);
    }

    fn switched(self) -> Self {
        Self::start(self.feed.other())
    }

    fn read(&mut self, message: &WsMessage, handler: &dyn FeedHandler) -> Outcome {
        match (self.feed, message) {
            (Feed::Atproto, WsMessage::Binary(bytes)) => dispatch(bytes, handler, self),
            (Feed::Legacy, WsMessage::Text(text)) => legacy::dispatch(text, handler, self),
            (_, WsMessage::Text(_) | WsMessage::Binary(_)) => Outcome::Mismatch,
            _ => Outcome::Idle,
        }
    }
}

#[derive(Clone)]
pub struct StreamConfig {
    pub ws: Arc<dyn WsTransport>,
    pub clock: Arc<dyn Clock>,
    pub cancel: CancellationToken,
}

pub trait FeedHandler: Send + Sync + 'static {
    fn roster_changed(&self);
    fn repo_roster_changed(&self, repo: &Did<DefaultStr>);
    fn invite_op(&self, op: InviteOp);
}

#[derive(Debug)]
enum SessionEnd {
    Cancelled,
    Closed { progressed: bool },
    ConnectFailed,
    Mismatch,
    Resync,
    Unroutable,
}

pub(crate) enum Outcome {
    Progressed,
    Idle,
    Mismatch,
    Resync,
}

pub async fn run_stream(
    cfg: &StreamConfig,
    host: &KnotHost,
    mut cursor: Cursor,
    handler: &dyn FeedHandler,
) {
    let mut proven = false;
    let mut backoff = RECONNECT_INITIAL;
    loop {
        if cfg.cancel.is_cancelled() {
            return;
        }
        let started = cfg.clock.now_instant();
        let mut position = session_cursor(cursor, cfg.clock.as_ref());
        let end = run_session(cfg, host, handler, &mut position).await;
        cursor = position;
        proven |= feed_confirmed(&end);
        if wrong_feed(&end, proven) {
            let feed = cursor.feed();
            let (knot, tried, next) = (authority(host), feed.label(), feed.other().label());
            match &end {
                SessionEnd::Mismatch => {
                    tracing::warn!(host = %knot, tried, next, "switching feeds, since this knot sent the other one's frames")
                }
                _ => {
                    tracing::info!(host = %knot, tried, next, "this knot won't serve the feed we asked for, so we try the other")
                }
            }
            (cursor, proven) = (cursor.switched(), false);
        }
        match end {
            SessionEnd::Cancelled | SessionEnd::Unroutable => return,
            SessionEnd::Resync => {
                cursor = Cursor::start(cursor.feed());
                backoff = RECONNECT_INITIAL;
            }
            SessionEnd::ConnectFailed
            | SessionEnd::Mismatch
            | SessionEnd::Closed { progressed: false } => {}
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

fn feed_confirmed(end: &SessionEnd) -> bool {
    matches!(end, SessionEnd::Resync | SessionEnd::Closed { .. })
}

fn wrong_feed(end: &SessionEnd, proven: bool) -> bool {
    matches!(end, SessionEnd::Mismatch) || matches!(end, SessionEnd::ConnectFailed if !proven)
}

fn session_cursor(cursor: Cursor, clock: &dyn Clock) -> Cursor {
    match (cursor.feed(), cursor.seq()) {
        (feed @ Feed::Legacy, 0) => feed.live(clock),
        _ => cursor,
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
    cursor: &mut Cursor,
) -> SessionEnd {
    let feed = cursor.feed();
    let Some(url) = feed_url(host, *cursor) else {
        tracing::warn!(host = %authority(host), feed = feed.label(), cursor = cursor.seq(), "knot's own hostname won't form a websocket url");
        return SessionEnd::Unroutable;
    };
    let conn = tokio::select! {
        _ = cfg.cancel.cancelled() => return SessionEnd::Cancelled,
        res = cfg.ws.connect(url) => match res {
            Ok(conn) => conn,
            Err(err) => {
                tracing::warn!(host = %authority(host), feed = feed.label(), error = %err, "couldn't open knot stream");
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
                tracing::warn!(host = %authority(host), feed = feed.label(), "nothing came down the stream, reconnecting");
                return SessionEnd::Closed { progressed };
            }
            message = stream.next() => message,
        };
        match message {
            None => return SessionEnd::Closed { progressed },
            Some(Ok(WsMessage::Ping(payload))) => {
                let _ = sink.send(WsMessage::Pong(payload)).await;
            }
            Some(Ok(WsMessage::Close { .. })) => return SessionEnd::Closed { progressed },
            Some(Ok(message)) => match cursor.read(&message, handler) {
                Outcome::Resync => return SessionEnd::Resync,
                Outcome::Mismatch => return SessionEnd::Mismatch,
                Outcome::Progressed => progressed = true,
                Outcome::Idle => {}
            },
            Some(Err(err)) => {
                tracing::warn!(host = %authority(host), feed = feed.label(), error = %err, "read failed mid-stream");
                return SessionEnd::Closed { progressed };
            }
        }
    }
}

fn dispatch(data: &[u8], handler: &dyn FeedHandler, cursor: &mut Cursor) -> Outcome {
    let frame = match firehose::decode_frame(data) {
        Ok(frame) => frame,
        Err(err) => {
            log_undecodable(&err);
            return Outcome::Idle;
        }
    };
    match frame {
        Frame::Commit(commit) => {
            cursor.advance(commit.seq);
            dispatch_commit(&commit, handler);
            Outcome::Progressed
        }
        _ if firehose::is_outdated_cursor(&frame) => {
            handler.roster_changed();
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
    commit
        .records
        .iter()
        .filter(|op| firehose::is_collaborator_invite(&op.collection))
        .for_each(|op| {
            handler.repo_roster_changed(&commit.repo);
            match firehose::invite_op_of(op, &commit.repo) {
                Some(invite) => handler.invite_op(invite),
                None => tracing::warn!(
                    repo = %commit.repo.as_ref(),
                    rkey = %op.rkey,
                    "invite record didn't decode, periodic reconcile will cover it"
                ),
            }
        });
}

fn feed_url(host: &KnotHost, cursor: Cursor) -> Option<Url> {
    let scheme = if host.url().scheme() == "https" {
        "wss"
    } else {
        "ws"
    };
    let (_, path, _) = cursor.feed().spec();
    let base = format!("{scheme}://{}/{path}", authority(host));
    let full = match cursor.seq() {
        0 => base,
        seq => format!("{base}?cursor={seq}"),
    };
    Url::parse(&full).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bobbin_edge_index::Offer;
    use bobbin_runtime::{
        NetworkError, SimClock, SystemClock, UnixMicros, WsConnectFuture, WsMessageFuture,
        WsSendFuture, WsSink, WsStream,
    };
    use bytes::Bytes;
    use jacquard_common::types::nsid::Nsid;
    use jacquard_common::types::recordkey::Rkey;
    use parking_lot::Mutex;

    use super::*;
    use crate::firehose::testcbor::*;
    use crate::firehose::OpAction;

    #[derive(Clone, Debug, PartialEq)]
    enum Entry {
        Full,
        Repo(Did<DefaultStr>),
        Offer(InviteOp),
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
        fn roster_changed(&self) {
            self.push(Entry::Full);
        }

        fn repo_roster_changed(&self, repo: &Did<DefaultStr>) {
            self.push(Entry::Repo(repo.clone()));
        }

        fn invite_op(&self, op: InviteOp) {
            self.push(Entry::Offer(op));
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
        urls: Mutex<Vec<String>>,
        connects: AtomicUsize,
        fail: bool,
        fail_first: usize,
    }

    impl ScriptWs {
        fn new(sessions: Vec<VecDeque<WsMessage>>) -> Self {
            Self {
                sessions: Mutex::new(sessions),
                sent: Arc::new(Mutex::new(Vec::new())),
                urls: Mutex::new(Vec::new()),
                connects: AtomicUsize::new(0),
                fail: false,
                fail_first: 0,
            }
        }

        fn connect_count(&self) -> usize {
            self.connects.load(Ordering::SeqCst)
        }
    }

    impl WsTransport for ScriptWs {
        fn connect(&self, url: Url) -> WsConnectFuture {
            let attempt = self.connects.fetch_add(1, Ordering::SeqCst);
            self.urls.lock().push(url.to_string());
            if self.fail || attempt < self.fail_first {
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

    type Script = Vec<VecDeque<WsMessage>>;

    const FIREHOSE_PATH: &str = "xrpc/com.atproto.sync.subscribeRepos";
    const EVENTS_URL: &str = "ws://oyster.cafe/events";
    const COLLABORATOR_UPDATE: &str = r#"{"rkey":"3mug","nsid":"sh.tangled.repo.collaboratorUpdate",
        "event":{"op":"add","subject":"did:plc:limpet","repo":"did:plc:scallop"},"created":11}"#;
    const STRAY_REF: &str = r#"{"nsid":"sh.tangled.git.refUpdate","created":9}"#;

    fn text(json: &str) -> WsMessage {
        WsMessage::Text(json.to_owned())
    }

    async fn drive(refusals: usize, sessions: Script) -> (Vec<Entry>, Vec<String>) {
        let ws = Arc::new(ScriptWs {
            fail_first: refusals,
            ..ScriptWs::new(sessions)
        });
        let handler = RecordingHandler::default();
        let config = cfg(ws.clone(), CancellationToken::new());
        let host = KnotHost::parse("http://oyster.cafe").unwrap();
        let stream = run_stream(&config, &host, Cursor::start(Feed::Atproto), &handler);
        let _ = tokio::time::timeout(Duration::from_secs(30), stream).await;
        (handler.entries(), ws.urls.lock().clone())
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
                firehose::COLLABORATOR_INVITE_COLLECTION,
                "did:plc:boltless",
            ),
            invite_commit(
                repo,
                200,
                firehose::COLLABORATOR_INVITE_COLLECTION,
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
        let mut cursor = Cursor::start(Feed::Atproto);

        let end = run_session(&config, &host, &handler, &mut cursor).await;

        assert!(matches!(end, SessionEnd::Closed { progressed: true }));
        assert_eq!(cursor.seq(), 400);
        assert_eq!(
            handler.entries(),
            vec![Entry::Repo(did("did:plc:limpet")), Entry::Repo(did(repo))]
        );
        let sent = sent.lock();
        assert_eq!(sent.len(), 1);
        assert!(matches!(&sent[0], WsMessage::Pong(p) if p.as_ref() == b"ka"));
    }

    fn invite_record_commit(
        repo: &str,
        action: OpAction,
        collection: &str,
        rkey: &str,
        record: Option<Vec<u8>>,
    ) -> firehose::Commit {
        firehose::Commit {
            repo: did(repo),
            seq: 12,
            rev: "3zzzzzzzzzzzz".to_owned(),
            records: vec![firehose::RecordOp {
                action,
                collection: Nsid::<DefaultStr>::new_owned(collection).unwrap(),
                rkey: Rkey::<DefaultStr>::new_owned(rkey).unwrap(),
                record: record.map(Bytes::from),
            }],
        }
    }

    #[test]
    fn invite_create_both_nudges_roster_and_delivers_offer() {
        let handler = RecordingHandler::default();
        let collection = firehose::COLLABORATOR_INVITE_COLLECTION;
        let commit = invite_record_commit(
            "did:plc:scallop",
            OpAction::Create,
            collection,
            "did:plc:limpet",
            Some(invite_record(
                collection,
                "2026-06-01T00:00:00Z",
                "did:plc:akshay",
            )),
        );

        dispatch_commit(&commit, &handler);

        assert_eq!(
            handler.entries(),
            vec![
                Entry::Repo(did("did:plc:scallop")),
                Entry::Offer(InviteOp {
                    repo: did("did:plc:scallop"),
                    invitee: did("did:plc:limpet"),
                    offer: Some(Offer {
                        invited_by: did("did:plc:akshay"),
                        offered_at: UnixMicros::new(1_780_272_000_000_000),
                    }),
                }),
            ],
            "one record is both roster signal and standing offer"
        );
    }

    #[test]
    fn invite_delete_delivers_op_without_offer() {
        let handler = RecordingHandler::default();
        let commit = invite_record_commit(
            "did:plc:scallop",
            OpAction::Delete,
            firehose::COLLABORATOR_INVITE_COLLECTION,
            "did:plc:olaren",
            None,
        );

        dispatch_commit(&commit, &handler);

        assert_eq!(
            handler.entries(),
            vec![
                Entry::Repo(did("did:plc:scallop")),
                Entry::Offer(InviteOp {
                    repo: did("did:plc:scallop"),
                    invitee: did("did:plc:olaren"),
                    offer: None,
                }),
            ]
        );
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
        let mut cursor = Cursor::at(Feed::Atproto, 42);

        let end = run_session(&config, &host, &handler, &mut cursor).await;

        assert!(matches!(end, SessionEnd::Resync));
        assert_eq!(handler.entries(), vec![Entry::Full]);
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
        let mut cursor = Cursor::at(Feed::Atproto, 42);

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
                firehose::COLLABORATOR_INVITE_COLLECTION,
                "did:plc:boltless",
            ),
            WsMessage::Close {
                code: 1000,
                reason: String::new(),
            },
        ])]));
        let config = cfg(ws, CancellationToken::new());
        let host = KnotHost::parse("http://oyster.cafe").unwrap();
        let mut cursor = Cursor::start(Feed::Atproto);

        let end = run_session(&config, &host, &handler, &mut cursor).await;

        assert!(matches!(end, SessionEnd::Closed { progressed: true }));
        assert_eq!(cursor.seq(), 500);
        assert_eq!(handler.entries(), vec![Entry::Repo(did("did:plc:limpet"))]);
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
                firehose::COLLABORATOR_INVITE_COLLECTION,
                "did:plc:boltless",
            )]),
            session(vec![]),
        ]));
        let cancel = CancellationToken::new();
        let config = cfg(ws.clone(), cancel.clone());
        let host = KnotHost::parse("http://oyster.cafe").unwrap();
        let task_handler = handler.clone();
        let task = tokio::spawn(async move {
            run_stream(
                &config,
                &host,
                Cursor::at(Feed::Atproto, 900),
                task_handler.as_ref(),
            )
            .await;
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
            vec![Entry::Full, Entry::Repo(did("did:plc:limpet"))],
            "an outdated cursor resyncs to live and keeps delivering after the reconnect"
        );
        assert!(
            ws.connect_count() >= 2,
            "the stream must dial again after a resync"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn refused_firehose_falls_back_to_knot_event_stream() {
        let sessions = vec![session(vec![text(COLLABORATOR_UPDATE)]), session(vec![])];

        let (entries, urls) = drive(1, sessions).await;

        assert_eq!(
            entries,
            vec![Entry::Repo(did("did:plc:scallop"))],
            "legacy frame arrives after the refusal"
        );
        assert!(urls[0].ends_with(FIREHOSE_PATH), "firehose is tried first");
        let live = urls[1].strip_prefix(&format!("{EVENTS_URL}?cursor="));
        let started_live = live.is_some_and(|at| at.parse::<i64>().is_ok_and(|nanos| nanos > 0));
        assert!(
            started_live,
            "fresh legacy subscription starts at the present"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn text_frame_on_firehose_switches_to_legacy_feed() {
        let stray = session(vec![text(STRAY_REF)]);
        let collaborator = session(vec![text(COLLABORATOR_UPDATE)]);

        let (entries, urls) = drive(0, vec![stray, collaborator]).await;

        assert_eq!(
            entries,
            vec![Entry::Repo(did("did:plc:scallop"))],
            "legacy frame shows up once we switch"
        );
        assert!(
            urls[1].starts_with(EVENTS_URL),
            "legacy path follows, got {}",
            urls[1]
        );
    }

    #[test]
    fn wrong_kind_frame_reads_as_mismatch() {
        let handler = RecordingHandler::default();

        [
            (Cursor::start(Feed::Atproto), text("{}")),
            (Cursor::start(Feed::Legacy), WsMessage::Binary(Bytes::new())),
        ]
        .into_iter()
        .for_each(|(mut cursor, frame)| {
            assert!(matches!(cursor.read(&frame, &handler), Outcome::Mismatch));
            assert_eq!(cursor.seq(), 0, "mismatched frame leaves the cursor alone");
        });
    }

    #[test]
    fn only_fresh_legacy_subscription_starts_at_present() {
        let clock = SystemClock::new();
        let live = session_cursor(Cursor::start(Feed::Legacy), &clock);
        assert_eq!(live.feed(), Feed::Legacy);
        assert!(live.seq() > 0, "fresh legacy feed resumes from now");

        [
            Cursor::at(Feed::Legacy, 1788245839553422000),
            Cursor::start(Feed::Atproto),
            Cursor::at(Feed::Atproto, 42),
        ]
        .into_iter()
        .for_each(|at| {
            assert_eq!(session_cursor(at, &clock), at, "resumed as it stands");
        });
    }

    #[test]
    fn switching_feeds_never_reuses_the_other_clocks_number() {
        let legacy_nanos = 1788245839553422000;
        let clock = SimClock::at(UnixMicros::new(1_788_245_839_553_422));

        let from_legacy = Cursor::at(Feed::Legacy, legacy_nanos).switched();
        assert_eq!(from_legacy.feed(), Feed::Atproto);
        assert_eq!(
            from_legacy.seq(),
            0,
            "a wall clock reading is not a firehose sequence number"
        );

        let from_atproto = Cursor::at(Feed::Atproto, 42).switched();
        assert_eq!(from_atproto.feed(), Feed::Legacy);
        assert_eq!(
            from_atproto.seq(),
            0,
            "a firehose sequence number is not a wall clock reading"
        );
        assert!(
            session_cursor(from_atproto, &clock).seq() >= legacy_nanos,
            "the legacy feed opens at the present instead"
        );
    }

    #[test]
    fn session_end_says_whether_feed_is_proven_or_wrong() {
        [
            (SessionEnd::Resync, true, false),
            (SessionEnd::Closed { progressed: true }, true, false),
            (SessionEnd::Closed { progressed: false }, true, false),
            (SessionEnd::ConnectFailed, false, true),
            (SessionEnd::Mismatch, false, true),
            (SessionEnd::Unroutable, false, false),
        ]
        .into_iter()
        .for_each(|(end, proves, wrong)| {
            assert_eq!(
                feed_confirmed(&end),
                proves,
                "{end:?} proves the feed: {proves}"
            );
            assert_eq!(
                wrong_feed(&end, false),
                wrong,
                "{end:?} is the wrong feed: {wrong}"
            );
        });

        assert!(
            !wrong_feed(&SessionEnd::ConnectFailed, true),
            "proven feed is kept"
        );
    }

    #[tokio::test]
    async fn pre_cancelled_stream_returns_without_connecting() {
        let handler = RecordingHandler::default();
        let ws: Arc<dyn WsTransport> = Arc::new(ScriptWs {
            fail: true,
            ..ScriptWs::new(Vec::new())
        });
        let cancel = CancellationToken::new();
        cancel.cancel();
        let config = cfg(ws, cancel);
        let host = KnotHost::parse("http://oyster.cafe").unwrap();

        run_stream(&config, &host, Cursor::start(Feed::Atproto), &handler).await;
    }

    #[test]
    fn each_feed_url_has_scheme_path_and_cursor() {
        let plain = KnotHost::parse("http://oyster.cafe").unwrap();
        let secure = KnotHost::parse("https://nel.pet").unwrap();

        [
            (
                &plain,
                Cursor::start(Feed::Atproto),
                format!("ws://oyster.cafe/{FIREHOSE_PATH}"),
            ),
            (
                &plain,
                Cursor::at(Feed::Atproto, 42),
                format!("ws://oyster.cafe/{FIREHOSE_PATH}?cursor=42"),
            ),
            (&plain, Cursor::start(Feed::Legacy), EVENTS_URL.to_owned()),
            (
                &secure,
                Cursor::at(Feed::Atproto, 7),
                format!("wss://nel.pet/{FIREHOSE_PATH}?cursor=7"),
            ),
            (
                &secure,
                Cursor::at(Feed::Legacy, 7),
                "wss://nel.pet/events?cursor=7".to_owned(),
            ),
        ]
        .into_iter()
        .for_each(|(host, cursor, wanted)| {
            assert_eq!(feed_url(host, cursor).unwrap().as_str(), wanted);
        });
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
