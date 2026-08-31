use std::sync::atomic::{AtomicI64, Ordering};

use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use tokio::sync::mpsc::UnboundedSender;
use tokio_tungstenite::tungstenite::Message;
use tracing::info;

use super::{IDLE_TIMEOUT, Msg, PREFIX, RecordFrame};
use crate::now;

#[derive(Deserialize)]
struct HydrantFrame {
    // absent on some error frames
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    record: Option<RecordFrame>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

/// One connection, until it ends. Returns how many frames it saw, so the caller only backs off
/// on a dead link. `live` is stamped on connect and on every frame.
pub async fn session(
    base: &str,
    cursor: &mut u64,
    ops: &UnboundedSender<Msg>,
    live: &AtomicI64,
) -> anyhow::Result<u64> {
    let url = format!("{base}/stream?cursor={cursor}");
    info!(%url, "connecting to hydrant");
    let (ws, _) = tokio_tungstenite::connect_async(url.as_str()).await?;
    let (mut sink, mut stream) = ws.split();
    live.store(now(), Ordering::Relaxed);

    let mut frames = 0u64;
    while let Some(message) = tokio::time::timeout(IDLE_TIMEOUT, stream.next())
        .await
        .map_err(|_| anyhow::anyhow!("hydrant went silent for {IDLE_TIMEOUT:?}"))?
    {
        match message? {
            Message::Text(text) => {
                let frame: HydrantFrame = serde_json::from_str(text.as_str())?;
                if let Some(error) = frame.error {
                    anyhow::bail!(
                        "hydrant stream error {error}: {}",
                        frame.message.unwrap_or_default()
                    );
                }
                let Some(seq) = frame.id else {
                    anyhow::bail!("hydrant frame carried neither an id nor an error");
                };
                if let Some(record) = frame.record
                    && record.collection.as_str().starts_with(PREFIX)
                {
                    // a closed channel means the writer already exited the process
                    let _ = ops.send(Msg::Record(record, seq));
                }
                // after its record op: a batch boundary between the two then replays an
                // idempotent upsert instead of losing the record
                *cursor = seq.saturating_add(1);
                let _ = ops.send(Msg::Mark(*cursor));
                live.store(now(), Ordering::Relaxed);
                frames += 1;
            }
            // hydrant drops a consumer that stops answering keepalives
            Message::Ping(payload) => sink.send(Message::Pong(payload)).await?,
            Message::Close(frame) => {
                info!(?frame, "hydrant closed the stream");
                break;
            }
            _ => {}
        }
    }
    Ok(frames)
}
