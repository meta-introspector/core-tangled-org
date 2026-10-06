//! tails a labeler's `com.atproto.label.subscribeLabels`. every boot replays
//! from cursor 0

mod frame;

use std::sync::Arc;
use std::time::Duration;

use bobbin_edge_index::{IncomingLabel, LabelIndex, LabelTarget, ParsedCid};
use bobbin_runtime::{Clock, Entropy, UnixMicros, WsConn, WsMessage, WsTransport};
use bobbin_types::com_atproto::label::Label;
use bobbin_types::com_atproto::label::subscribe_labels::SubscribeLabelsError;
use bytes::Bytes;
use jacquard_common::types::did::Did;
use thiserror::Error;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};
use url::Url;

use crate::{
    CONNECT_TIMEOUT, IngestError, NORMAL_CLOSE, PING_INTERVAL, PONG_TIMEOUT,
    RECONNECT_INITIAL_DELAY, RECONNECT_MAX_DELAY, jittered, timed_send, wait_until, websocket_url,
};
use frame::LabelEvent;

pub use frame::FrameError;

const SUBSCRIBE_LABELS_PATH: &str = "/xrpc/com.atproto.label.subscribeLabels";

#[derive(Clone, Debug)]
pub struct ModerationConfig {
    /// the labeler's did (only one for now)
    pub labeler: Did,
    /// origin of the labeler service (ozone)
    pub service: Url,
}

pub struct ModerationRuntime {
    pub labels: Arc<LabelIndex>,
    pub ws: Arc<dyn WsTransport>,
    pub clock: Arc<dyn Clock>,
    pub entropy: Arc<dyn Entropy>,
    pub cancel: CancellationToken,
}

#[derive(Debug, Error)]
pub enum ModerationError {
    #[error(transparent)]
    Link(#[from] IngestError),
    #[error("labeler signaled stream error: {0}")]
    Stream(SubscribeLabelsError),
    #[error("labeler did not finish the websocket handshake within {0:?}")]
    ConnectTimeout(Duration),
    #[error("labeler did not respond to ping within {0:?}")]
    PongTimeout(Duration),
}

pub async fn run(config: ModerationConfig, runtime: ModerationRuntime) {
    let mut cursor: i64 = 0;
    let mut backoff = RECONNECT_INITIAL_DELAY;
    loop {
        let mut progressed = false;
        let result = run_session(&config, &runtime, &mut cursor, &mut progressed).await;
        if runtime.cancel.is_cancelled() {
            info!(cursor, "labeler stream stopped after shutdown signal");
            return;
        }
        match result {
            Ok(()) => info!(cursor, "labeler stream closed, reconnecting"),
            Err(ModerationError::Stream(SubscribeLabelsError::FutureCursor(message))) => {
                warn!(
                    cursor,
                    ?message,
                    "labeler doesn't know our cursor, its label store was likely reset, replaying from 0"
                );
                runtime.labels.reset();
                cursor = 0;
            }
            Err(err) => warn!(%err, cursor, "labeler stream errored"),
        }
        if progressed {
            backoff = RECONNECT_INITIAL_DELAY;
        } else {
            tokio::select! {
                biased;
                _ = runtime.cancel.cancelled() => return,
                _ = runtime.clock.sleep(jittered(backoff, &*runtime.entropy)) => {}
            }
            backoff = (backoff * 2).min(RECONNECT_MAX_DELAY);
        }
    }
}

async fn run_session(
    config: &ModerationConfig,
    runtime: &ModerationRuntime,
    cursor: &mut i64,
    progressed: &mut bool,
) -> Result<(), ModerationError> {
    let url = subscribe_url(&config.service, *cursor)?;
    info!(%url, "connecting to labeler");
    let WsConn {
        sink: mut ws_sink,
        stream: mut ws_stream,
    } = tokio::select! {
        biased;
        _ = runtime.cancel.cancelled() => return Ok(()),
        res = runtime.ws.connect(url) => res.map_err(IngestError::Network)?,
        _ = runtime.clock.sleep(CONNECT_TIMEOUT) => {
            return Err(ModerationError::ConnectTimeout(CONNECT_TIMEOUT));
        }
    };

    let mut next_ping = runtime.clock.now_instant() + PING_INTERVAL;
    let mut pong_deadline: Option<Instant> = None;
    loop {
        tokio::select! {
            biased;
            _ = runtime.cancel.cancelled() => {
                let _ = timed_send(
                    &mut ws_sink,
                    WsMessage::Close { code: NORMAL_CLOSE, reason: "bobbin shutdown".to_owned() },
                ).await;
                return Ok(());
            }
            _ = runtime.clock.sleep_until(next_ping) => {
                next_ping = runtime.clock.now_instant() + PING_INTERVAL;
                if pong_deadline.is_none() {
                    timed_send(&mut ws_sink, WsMessage::Ping(Bytes::new())).await?;
                    pong_deadline = Some(runtime.clock.now_instant() + PONG_TIMEOUT);
                }
            }
            _ = wait_until(pong_deadline, runtime.clock.as_ref()) => {
                return Err(ModerationError::PongTimeout(PONG_TIMEOUT));
            }
            msg = ws_stream.next() => {
                let Some(msg) = msg else { return Ok(()) };
                match msg.map_err(IngestError::Network)? {
                    WsMessage::Binary(bytes) => match frame::decode(&bytes) {
                        Ok(LabelEvent::Labels { seq, labels }) => {
                            ingest(
                                config,
                                &runtime.labels,
                                seq,
                                labels,
                                runtime.clock.now_unix_micros(),
                            );
                            *cursor = seq;
                            *progressed = true;
                        }
                        Ok(LabelEvent::Info(info)) => {
                            info!(name = %info.name, message = ?info.message, "labeler sent info frame");
                        }
                        Ok(LabelEvent::Error(err)) => return Err(ModerationError::Stream(err)),
                        Ok(LabelEvent::Unknown(t)) => {
                            debug!(%t, "labeler sent unknown frame type, skipping");
                        }
                        // the same bytes come back on a reconnect, so skip rather than wedge on them
                        Err(err) => warn!(%err, cursor = *cursor, "couldn't decode labeler frame, skipping"),
                    },
                    WsMessage::Text(_) => debug!("labeler sent unexpected text frame, ignoring"),
                    WsMessage::Ping(payload) => {
                        timed_send(&mut ws_sink, WsMessage::Pong(payload)).await?;
                    }
                    WsMessage::Pong(_) => pong_deadline = None,
                    WsMessage::Close { code, reason } => {
                        debug!(code, %reason, "labeler closed stream");
                        return Ok(());
                    }
                }
            }
        }
    }
}

fn ingest(
    config: &ModerationConfig,
    index: &LabelIndex,
    seq: i64,
    labels: Vec<Label>,
    now: UnixMicros,
) {
    for label in labels {
        if label.src.as_str() != config.labeler.as_str() {
            warn!(seq, src = %label.src.as_str(), "dropping label from a source other than the labeler");
            continue;
        }
        let uri = label.uri.as_str();
        let target = match LabelTarget::try_from(&label.uri) {
            Ok(target) => target,
            Err(err) => {
                debug!(seq, %err, "skipping label");
                continue;
            }
        };
        let cid = match label
            .cid
            .as_deref()
            .map(str::parse::<ParsedCid>)
            .transpose()
        {
            Ok(cid) => cid,
            Err(err) => {
                warn!(seq, %err, uri, "dropping label with a malformed cid");
                continue;
            }
        };
        let neg = label.neg.unwrap_or(false);
        index.apply(IncomingLabel {
            target,
            cid,
            val: &label.val,
            neg,
            cts: (&label.cts).into(),
            exp: label.exp.as_ref().map(UnixMicros::from),
            seq: u64::try_from(seq).unwrap_or_default(),
        });
        let subject_labels: Vec<String> = index
            .labels(target, now)
            .iter()
            .map(|entry| match entry.cid {
                Some(cid) => format!("{}@{cid}", index.val_str(entry.val)),
                None => index.val_str(entry.val).to_owned(),
            })
            .collect();
        debug!(
            seq,
            uri,
            val = %label.val,
            neg,
            ?subject_labels,
            labeled_subjects = index.len(),
            "applied label",
        );
    }
}

fn subscribe_url(service: &Url, cursor: i64) -> Result<Url, IngestError> {
    let mut url = websocket_url(service)?;
    url.set_path(SUBSCRIBE_LABELS_PATH);
    url.query_pairs_mut()
        .clear()
        .append_pair("cursor", &cursor.to_string());
    Ok(url)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use ipld_core::ipld::Ipld;

    use super::*;

    const LABELER: &str = "did:plc:3t4yxvxwjrl55odxe2rwwhfr";

    fn map(entries: impl IntoIterator<Item = (&'static str, Ipld)>) -> Ipld {
        Ipld::Map(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect::<BTreeMap<_, _>>(),
        )
    }

    fn text(s: &str) -> Ipld {
        Ipld::String(s.to_owned())
    }

    fn label(val: &str) -> Ipld {
        map([
            ("ver", Ipld::Integer(1)),
            ("src", text(LABELER)),
            ("uri", text("at://did:plc:abc/sh.tangled.repo/3kabc")),
            // record labels carry the cid as a plain string, not a cid-link
            (
                "cid",
                text("bafyreidig2uqdayjcxqzmygs5wd2zmw4a4zgkhxoz3nsgqcbdahi5sww5m"),
            ),
            ("val", text(val)),
            ("cts", text("2026-10-07T12:00:00.000Z")),
        ])
    }

    fn frame(header: Ipld, body: Ipld) -> Vec<u8> {
        let mut bytes = serde_ipld_dagcbor::to_vec(&header).unwrap();
        bytes.extend(serde_ipld_dagcbor::to_vec(&body).unwrap());
        bytes
    }

    fn labels_frame(seq: i128, labels: Vec<Ipld>) -> Vec<u8> {
        frame(
            map([("op", Ipld::Integer(1)), ("t", text("#labels"))]),
            map([("seq", Ipld::Integer(seq)), ("labels", Ipld::List(labels))]),
        )
    }

    fn decode_labels(bytes: &[u8]) -> (i64, Vec<Label>) {
        match frame::decode(bytes).unwrap() {
            LabelEvent::Labels { seq, labels } => (seq, labels),
            other => panic!("expected #labels, got {other:?}"),
        }
    }

    #[test]
    fn a_labels_frame_decodes() {
        let (seq, labels) = decode_labels(&labels_frame(42, vec![label("!takedown")]));
        assert_eq!(seq, 42);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].val.as_str(), "!takedown");
        assert_eq!(labels[0].src.as_str(), LABELER);
        assert!(labels[0].cid.is_some());
    }

    #[test]
    fn an_error_frame_decodes_to_future_cursor() {
        let bytes = frame(
            map([("op", Ipld::Integer(-1))]),
            map([
                ("error", text("FutureCursor")),
                ("message", text("Cursor in the future.")),
            ]),
        );
        match frame::decode(&bytes).unwrap() {
            LabelEvent::Error(SubscribeLabelsError::FutureCursor(_)) => {}
            other => panic!("expected FutureCursor, got {other:?}"),
        }
    }

    #[test]
    fn an_unknown_frame_type_is_skippable() {
        let bytes = frame(
            map([("op", Ipld::Integer(1)), ("t", text("#somethingNew"))]),
            map([("seq", Ipld::Integer(1))]),
        );
        assert!(matches!(
            frame::decode(&bytes).unwrap(),
            LabelEvent::Unknown(t) if t == "#somethingNew"
        ));
    }

    #[test]
    fn subscribe_url_switches_to_websocket_scheme() {
        let url = subscribe_url(&Url::parse("https://ozone.tangled.org").unwrap(), 7).unwrap();
        assert_eq!(
            url.as_str(),
            "wss://ozone.tangled.org/xrpc/com.atproto.label.subscribeLabels?cursor=7"
        );
    }
}
