use std::collections::VecDeque;
use std::io::{BufRead, Read as _};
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

/// the $type of the dag-cbor header after the STAR magic
const STAR_TYPE: &str = "systems.gaze.hydrant.streamChunk";
const STAR_MAGIC: [u8; 4] = [0x2a, 0x6c, 0x01, 0x00];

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
    let mut star = std::io::BufReader::new(decoder);
    let mut magic = [0; 4];
    star.read_exact(&mut magic).map_err(|e| e.to_string())?;
    if magic != STAR_MAGIC {
        return Err("not a STAR".to_owned());
    }
    let len = varint(&mut star)?.ok_or("a STAR without a header")?;
    let meta = read_len(&mut star, len)?;
    let header: Header = serde_ipld_dagcbor::from_slice(&meta).map_err(|e| e.to_string())?;
    if (header.kind, header.stream, header.first, header.last) != (STAR_TYPE, stream, first, last) {
        return Err(format!(
            "a chunk of {} {} {}..={}, not the one listed",
            header.kind, header.stream, header.first, header.last
        ));
    }
    let mut next = first;
    Ok(std::iter::from_fn(move || {
        let pair = (|| {
            let Some(len) = varint(&mut star)? else {
                return Ok(None);
            };
            let key = read_len(&mut star, len)?;
            let id = <[u8; 8]>::try_from(key.as_slice())
                .map(u64::from_be_bytes)
                .map_err(|_| "a key that isn't an id")?;
            if !(next..=last).contains(&id) {
                return Err(format!("id {id} out of order"));
            }
            next = id + 1;
            let len = varint(&mut star)?.ok_or("a key without a value")?;
            let value = read_len(&mut star, len)?;
            let event = serde_ipld_dagcbor::from_slice(&value).map_err(|e| e.to_string())?;
            Ok(Some(stream_frame(id, event)))
        })();
        pair.transpose()
    }))
}

fn varint(r: &mut impl BufRead) -> Result<Option<u64>, String> {
    if r.fill_buf().map_err(|e| e.to_string())?.is_empty() {
        return Ok(None);
    }
    let mut n = 0;
    for shift in (0..63).step_by(7) {
        let mut byte = [0];
        r.read_exact(&mut byte).map_err(|e| e.to_string())?;
        n |= u64::from(byte[0] & 0x7f) << shift;
        if byte[0] & 0x80 == 0 {
            if byte[0] == 0 && shift > 0 {
                return Err("a varint with a trailing zero byte".to_owned());
            }
            return Ok(Some(n));
        }
    }
    Err("a varint past 9 bytes".to_owned())
}

fn read_len(r: &mut impl BufRead, len: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    r.take(len)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    if out.len() as u64 != len {
        return Err("a STAR cut short".to_owned());
    }
    Ok(out)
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
    let varint = |out: &mut Vec<u8>, mut n: u64| {
        while n >= 0x80 {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    };
    let meta = serde_ipld_dagcbor::to_vec(&ipld_core::ipld::Ipld::Map(
        [
            ("$type", ipld_core::ipld::Ipld::String(STAR_TYPE.to_owned())),
            ("stream", ipld_core::ipld::Ipld::String(stream.to_owned())),
            ("first", ipld_core::ipld::Ipld::Integer(first.into())),
            ("last", ipld_core::ipld::Ipld::Integer(last.into())),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect(),
    ))
    .unwrap();
    let mut star = STAR_MAGIC.to_vec();
    varint(&mut star, meta.len() as u64);
    star.extend(meta);
    for (id, value) in events {
        varint(&mut star, 8);
        star.extend(id.to_be_bytes());
        varint(&mut star, value.len() as u64);
        star.extend(value);
    }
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
    fn varints_are_read_as_star_says() {
        let read = |bytes: &[u8]| varint(&mut std::io::Cursor::new(bytes));
        assert_eq!(read(&[]), Ok(None));
        assert_eq!(read(&[0x00]), Ok(Some(0)));
        assert_eq!(read(&[0xac, 0x02]), Ok(Some(300)));
        assert!(read(&[0x80, 0x00]).is_err());
        assert!(read(&[0x80]).is_err());
        assert!(read(&[0xff; 10]).is_err());
    }
}
