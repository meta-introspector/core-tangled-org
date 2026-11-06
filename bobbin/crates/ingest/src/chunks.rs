use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use bobbin_edge_index::HydrantCursor;
use bobbin_resolver::{HydrantClient, StreamChunk};
use bobbin_runtime::Clock;
use bobbin_types::search::SearchSink;
use bytes::Bytes;
use jacquard_common::types::cid::{Cid, IpldCid};
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::tid::Tid;
use jacquard_common::{DefaultStr, RawData};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use tracing::{info, warn};

use crate::{
    FrameKind, HydrantFrame, IngestConfig, IngestRuntime, RecordAction, RecordFrame,
    promote_at_head, spawn_pipeline,
};

const IN_FLIGHT: usize = 6;
/// the first chunk goes in even past the window
const WINDOW_BYTES: u64 = 64 << 20;
const ATTEMPTS: u32 = 3;
const RETRY_DELAY: Duration = Duration::from_millis(500);

/// stopping partway is fine because /stream resumes from what got applied
pub(crate) async fn load<S: SearchSink + 'static>(
    config: &IngestConfig,
    runtime: &IngestRuntime<S>,
    replay_head: Option<HydrantCursor>,
) -> Option<String> {
    let client = runtime.hydrant.as_ref()?;
    let manifest = match client.stream_manifest().await {
        Ok(Some(manifest)) if !manifest.chunks.is_empty() => manifest,
        Ok(_) => {
            info!("hydrant has no stream chunks, replaying /stream");
            return None;
        }
        Err(err) => {
            warn!(
                ?err,
                "couldn't read hydrant's stream chunks, replaying /stream"
            );
            return None;
        }
    };
    let through = manifest.through?;
    info!(
        chunks = manifest.chunks.len(),
        bytes = manifest.chunks.iter().map(|c| c.bytes).sum::<u64>(),
        through,
        "loading hydrant's stream chunks"
    );
    let (frame_tx, processor) = spawn_pipeline(config, runtime, replay_head);
    let mut queue = manifest.chunks.iter().cloned().peekable();
    let mut downloads = VecDeque::new();
    let mut window = 0;
    let mut complete = true;
    loop {
        while downloads.len() < IN_FLIGHT
            && let Some(chunk) =
                queue.next_if(|chunk| downloads.is_empty() || window + chunk.bytes <= WINDOW_BYTES)
        {
            window += chunk.bytes;
            let download =
                tokio::spawn(fetch(client.clone(), runtime.clock.clone(), chunk.clone()));
            downloads.push_back((chunk, download));
        }
        let Some((chunk, download)) = downloads.front_mut() else {
            break;
        };
        let body = tokio::select! {
            biased;
            _ = runtime.cancel.cancelled() => break,
            body = download => body.map_err(|e| e.to_string()).and_then(|body| body),
        };
        let applied = match body {
            Ok(body) => apply(body, &manifest.stream, chunk, frame_tx.clone()).await,
            Err(err) => Err(err),
        };
        if let Err(err) = applied {
            warn!(first = chunk.first, last = chunk.last, %err, "stopped loading stream chunks, replaying the rest from /stream");
            complete = false;
            break;
        }
        window -= chunk.bytes;
        downloads.pop_front();
    }
    for (_, download) in &downloads {
        download.abort();
    }
    drop(frame_tx);
    if let Err(join) = processor.await {
        warn!(?join, "frame processor task panicked");
    }
    if complete && !runtime.cancel.is_cancelled() {
        // through, not the last event id, because the range can end on ids with no event
        runtime
            .coverage
            .update(|c| c.advance(HydrantCursor::new(through)));
        if let Some(head) = replay_head {
            promote_at_head(runtime, head);
        }
    }
    let loaded = runtime.coverage.snapshot();
    info!(
        events = loaded.events_processed(),
        last_cursor = loaded.last_cursor().raw(),
        complete,
        "loaded hydrant's stream chunks"
    );
    (loaded.events_processed() > 0).then_some(manifest.stream)
}

async fn fetch(
    client: HydrantClient,
    clock: Arc<dyn Clock>,
    chunk: StreamChunk,
) -> Result<Bytes, String> {
    let mut attempt = 1;
    loop {
        match client.stream_chunk(&chunk).await {
            Ok(body) => return Ok(body),
            Err(err) if attempt < ATTEMPTS => {
                warn!(first = chunk.first, attempt, %err, "retrying a stream chunk");
                clock.sleep(RETRY_DELAY * attempt).await;
                attempt += 1;
            }
            Err(err) => return Err(err.to_string()),
        }
    }
}

async fn apply(
    body: Bytes,
    stream: &str,
    chunk: &StreamChunk,
    frame_tx: tokio::sync::mpsc::Sender<HydrantFrame>,
) -> Result<(), String> {
    let (stream, first, last) = (stream.to_owned(), chunk.first, chunk.last);
    tokio::task::spawn_blocking(move || {
        for frame in chunk_frames(body, &stream, first, last)? {
            if frame_tx.blocking_send(frame?).is_err() {
                return Err("the frame processor stopped".to_owned());
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

const STAR_TYPE: &str = "systems.gaze.hydrant.streamChunk";

#[derive(Deserialize)]
struct Header<'a> {
    #[serde(rename = "$type")]
    kind: &'a str,
    stream: &'a str,
    first: u64,
    last: u64,
}

#[derive(Deserialize)]
struct ChunkEvent<'a> {
    #[serde(default)]
    cid: Option<IpldCid>,
    did: Did<DefaultStr>,
    rev: Tid,
    live: bool,
    rkey: Rkey<DefaultStr>,
    action: RecordAction,
    #[serde(default, borrow)]
    record: Option<&'a [u8]>,
    collection: Nsid<DefaultStr>,
}

pub fn chunk_frames(
    body: Bytes,
    stream: &str,
    first: u64,
    last: u64,
) -> Result<impl Iterator<Item = Result<HydrantFrame, String>>, String> {
    let decoder =
        zstd::stream::read::Decoder::new(std::io::Cursor::new(body)).map_err(|e| e.to_string())?;
    let mut star =
        dasl_star::Reader::new(std::io::BufReader::new(decoder)).map_err(|e| e.to_string())?;
    let header: Header = serde_ipld_dagcbor::from_slice(star.meta()).map_err(|e| e.to_string())?;
    if (header.kind, header.stream, header.first, header.last) != (STAR_TYPE, stream, first, last) {
        return Err(format!(
            "a chunk of {} {} {}..={}, not the one listed",
            header.kind, header.stream, header.first, header.last
        ));
    }
    let mut next = first;
    Ok(std::iter::from_fn(move || {
        let pair = (|| {
            let Some((key, value)) = star.next_pair().map_err(|e| e.to_string())? else {
                return Ok(None);
            };
            let id = <[u8; 8]>::try_from(key)
                .map(u64::from_be_bytes)
                .map_err(|_| "a key that isn't an id")?;
            if !(next..=last).contains(&id) {
                return Err(format!("id {id} out of order"));
            }
            next = id + 1;
            let event = serde_ipld_dagcbor::from_slice(value).map_err(|e| e.to_string())?;
            Ok(Some(stream_frame(id, event)))
        })();
        pair.transpose()
    }))
}

fn stream_frame(id: u64, frame: ChunkEvent<'_>) -> HydrantFrame {
    let cid = frame.cid.or_else(|| frame.record.map(body_cid));
    let record = frame.record.and_then(|body| {
        let value = serde_ipld_dagcbor::from_slice::<RawData>(body).ok()?;
        serde_json::value::to_raw_value(&value).ok()
    });
    HydrantFrame {
        id,
        kind: FrameKind::Record,
        record: Some(RecordFrame {
            live: frame.live,
            did: frame.did,
            rev: frame.rev,
            collection: frame.collection,
            rkey: frame.rkey,
            action: frame.action,
            record,
            cid: cid.map(|cid| Cid::from(cid.to_string())),
        }),
        identity: None,
        account: None,
    }
}

/// cidv1 of the record body, dag-cbor (0x71) and sha2-256 (0x12)
fn body_cid(body: &[u8]) -> IpldCid {
    let mut bytes = vec![0x01, 0x71, 0x12, 0x20];
    bytes.extend_from_slice(&Sha256::digest(body));
    IpldCid::try_from(bytes.as_slice()).expect("a sha2-256 cidv1 is a cid")
}

#[cfg(test)]
pub(crate) fn star_chunk(stream: &str, first: u64, last: u64, events: &[(u64, Vec<u8>)]) -> Bytes {
    let meta = ipld_core::ipld::Ipld::Map(
        [
            ("$type", ipld_core::ipld::Ipld::String(STAR_TYPE.to_owned())),
            ("stream", ipld_core::ipld::Ipld::String(stream.to_owned())),
            ("first", ipld_core::ipld::Ipld::Integer(first.into())),
            ("last", ipld_core::ipld::Ipld::Integer(last.into())),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect(),
    );
    let mut star = Vec::new();
    dasl_star::write_header(&mut star, &meta).unwrap();
    for (id, value) in events {
        dasl_star::write_pair(&mut star, &id.to_be_bytes(), value).unwrap();
    }
    dasl_star::write_end(&mut star).unwrap();
    Bytes::from(zstd::encode_all(star.as_slice(), 3).unwrap())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use ipld_core::ipld::Ipld;

    use super::*;

    fn event(body: &[u8], cid: Option<IpldCid>) -> Vec<u8> {
        let text = |s: &str| Ipld::String(s.to_owned());
        let mut map = BTreeMap::from([
            ("did".to_owned(), text("did:plc:abalone")),
            ("rev".to_owned(), text("3mabcdefghijk")),
            ("live".to_owned(), Ipld::Bool(true)),
            ("rkey".to_owned(), text("3mabcdefghijk")),
            ("action".to_owned(), text("create")),
            ("record".to_owned(), Ipld::Bytes(body.to_vec())),
            ("collection".to_owned(), text("org.tangled.graph.follow")),
        ]);
        if let Some(cid) = cid {
            map.insert("cid".to_owned(), Ipld::Link(cid));
        }
        serde_ipld_dagcbor::to_vec(&Ipld::Map(map)).unwrap()
    }

    fn frames(body: Bytes, first: u64, last: u64) -> Result<Vec<HydrantFrame>, String> {
        chunk_frames(body, "s1", first, last)?.collect()
    }

    #[test]
    fn a_chunk_event_is_the_frame_stream_sends() {
        let body = serde_ipld_dagcbor::to_vec(&Ipld::Map(BTreeMap::from([
            (
                "$type".to_owned(),
                Ipld::String("org.tangled.graph.follow".to_owned()),
            ),
            ("subject".to_owned(), Ipld::String("did:plc:uni".to_owned())),
            (
                "createdAt".to_owned(),
                Ipld::String("2026-05-01T00:00:00Z".to_owned()),
            ),
        ])))
        .unwrap();
        let mut other = vec![0x01, 0x71, 0x12, 0x20];
        other.extend([7; 32]);
        let other = IpldCid::try_from(other.as_slice()).unwrap();
        let chunk = star_chunk(
            "s1",
            0,
            3,
            &[(1, event(&body, None)), (2, event(&body, Some(other)))],
        );
        let [derived, kept] = <[_; 2]>::try_from(frames(chunk, 0, 3).unwrap()).unwrap();
        assert_eq!((derived.id, kept.id), (1, 2));
        let record = derived.record.unwrap();
        let json: serde_json::Value = serde_json::from_str(record.record.unwrap().get()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "$type": "org.tangled.graph.follow",
                "subject": "did:plc:uni",
                "createdAt": "2026-05-01T00:00:00Z",
            })
        );
        assert_eq!(
            record.cid.unwrap().as_str(),
            Cid::from(body_cid(&body).to_string()).as_str()
        );
        assert_eq!(
            kept.record.unwrap().cid.unwrap().as_str(),
            other.to_string()
        );
    }

    #[test]
    fn a_chunk_that_isnt_the_one_listed_is_refused() {
        let body = serde_ipld_dagcbor::to_vec(&Ipld::Map(BTreeMap::new())).unwrap();
        let chunk = |events: &[(u64, Vec<u8>)]| star_chunk("s1", 0, 3, events);
        assert!(frames(chunk(&[]), 0, 3).unwrap().is_empty());
        assert!(chunk_frames(chunk(&[]), "s2", 0, 3).is_err());
        assert!(frames(chunk(&[]), 0, 7).is_err());
        let two = [(2, event(&body, None)), (1, event(&body, None))];
        assert!(frames(chunk(&two), 0, 3).is_err());
        assert!(frames(chunk(&[(4, event(&body, None))]), 0, 3).is_err());
    }

    #[test]
    fn a_chunk_cut_short_of_its_end_is_refused() {
        let body = serde_ipld_dagcbor::to_vec(&Ipld::Map(BTreeMap::new())).unwrap();
        let whole = star_chunk("s1", 0, 3, &[(1, event(&body, None))]);
        assert_eq!(frames(whole.clone(), 0, 3).unwrap().len(), 1);
        let mut star = zstd::decode_all(whole.as_ref()).unwrap();
        assert_eq!(star.pop(), Some(0x00));
        let cut = Bytes::from(zstd::encode_all(star.as_slice(), 3).unwrap());
        assert!(frames(cut, 0, 3).is_err());
    }
}
