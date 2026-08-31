//! Phase 1: syncs `records` with every `sh.tangled.*` record hydrant streams. The read loop
//! never waits on the database, since hydrant drops a consumer that stops answering keepalives.

mod meta;
mod stream;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jacquard_common::types::string::{AtUri, Cid, Datetime, Did, Nsid, Rkey, Tid};
use serde::Deserialize;
use serde_json::value::RawValue;
use tokio::sync::mpsc::UnboundedReceiver;
use tracing::{error, info, warn};

use crate::schedule::{Changes, Scheduler};
use crate::store::{Ingested, Op, Record, State, Store};

pub use stream::session;
use meta::parse_meta;

const PREFIX: &str = "sh.tangled.";
const STATS_INTERVAL: Duration = Duration::from_secs(10);
const BATCH_MAX: usize = 1024;
// hydrant pings every 30s; three missed pings means the link is dead
pub(super) const IDLE_TIMEOUT: Duration = Duration::from_secs(90);

// boxing Record would add an allocation to the common case
#[allow(clippy::large_enum_variant)]
pub enum Msg {
    Record(RecordFrame, u64),
    Appview(RecordFrame, &'static [&'static str]),
    Mark(u64),
}

#[derive(Deserialize)]
pub struct RecordFrame {
    pub did: Did,
    pub collection: Nsid,
    pub rkey: Rkey,
    pub action: RecordAction,
    pub rev: Tid,
    // absent on deletes
    #[serde(default)]
    pub cid: Option<Cid>,
    #[serde(default)]
    pub record: Option<Box<RawValue>>,
}

impl RecordFrame {
    pub fn uri(&self) -> AtUri {
        AtUri::raw(format!("at://{}/{}/{}", self.did, self.collection, self.rkey).into())
    }
}

#[derive(Debug)]
pub enum RecordAction {
    Create,
    Update,
    Delete,
    #[allow(dead_code)]
    Other(String),
}

impl<'de> Deserialize<'de> for RecordAction {
    fn deserialize<D>(d: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        Ok(match s.as_ref() {
            "create" => Self::Create,
            "update" => Self::Update,
            "delete" => Self::Delete,
            other => Self::Other(other.to_owned()),
        })
    }
}

pub fn writer(mut store: Store, mut rx: UnboundedReceiver<Msg>, scheduler: Arc<Mutex<Scheduler>>) {
    let mut logged = Instant::now();
    let (mut puts, mut deletes, mut cursor) = (0u64, 0u64, 0u64);

    while let Some(first) = rx.blocking_recv() {
        let mut queued = vec![first];
        while queued.len() < BATCH_MAX {
            match rx.try_recv() {
                Ok(msg) => queued.push(msg),
                Err(_) => break,
            }
        }

        let mut batch = Vec::with_capacity(queued.len());
        for msg in queued {
            match msg {
                Msg::Record(frame, seq) => batch.extend(ingest(&frame, seq)),
                Msg::Appview(frame, keys) => batch.extend(appview_op(&store, frame, keys)),
                Msg::Mark(cursor) => batch.push(Op::Cursor(cursor)),
            }
        }

        let changes = Changes::of(&batch);
        match store.write(batch) {
            Ok(written) => {
                changes.apply(&mut scheduler.lock().expect("scheduler"));
                puts += written.puts;
                deletes += written.deletes;
                cursor = written.cursor.unwrap_or(cursor);
            }
            Err(error) => {
                // the queue would otherwise drain into nothing while phase 2 ran on
                error!(%error, "database write failed, giving up");
                std::process::exit(1);
            }
        }

        if logged.elapsed() >= STATS_INTERVAL {
            // only reached on a commit, so on a quiet stream `secs` runs past STATS_INTERVAL
            info!(
                cursor,
                puts,
                deletes,
                chan = rx.len(),
                secs = logged.elapsed().as_secs(),
                "record store"
            );
            (puts, deletes) = (0, 0);
            logged = Instant::now();
        }
    }
}

/// what an appview record turns into: itself when the PDS gave us nothing or something
/// malformed, nothing when the PDS record agrees on `keys`, and otherwise the PDS record
/// with appview's `keys` laid over it, so fields appview does not know survive
fn appview_op(store: &Store, mut frame: RecordFrame, keys: &[&str]) -> Option<Op> {
    let op = ingest(&frame, 0)?;
    let Op::Put(ingested) = &op else { return Some(op) };
    let sh_uri = ingested.record.sh_uri();
    let (state, sh_record) = match store.record_body(&sh_uri) {
        Ok(Some(existing)) => existing,
        Ok(None) => return Some(op),
        Err(error) => {
            warn!(uri = %sh_uri, %error, "could not read stored record, appview wins");
            return Some(op);
        }
    };
    if ingested.state == State::Malformed {
        return None;
    }
    let parse = |body: &str| serde_json::from_str::<serde_json::Value>(body);
    if state != State::Malformed.as_str()
        && let (Ok(pds), Ok(appview)) = (parse(&sh_record), parse(&ingested.record.sh_record))
        && pds.is_object()
    {
        let mut merged = pds.clone();
        for key in keys {
            let Some(value) = appview.get(key) else { continue };
            match (merged.get_mut(key), value) {
                (Some(serde_json::Value::Object(into)), serde_json::Value::Object(from)) => {
                    into.extend(from.clone())
                }
                _ => merged[*key] = value.clone(),
            }
        }
        if merged == pds {
            return None;
        }
        warn!(uri = %sh_uri, "appview corrects PDS record");
        frame.record = Some(RawValue::from_string(merged.to_string()).ok()?);
        return ingest(&frame, 0);
    }
    warn!(uri = %sh_uri, %state, "appview overrides PDS record");
    Some(op)
}

pub fn ingest(frame: &RecordFrame, seq: u64) -> Option<Op> {
    let sh_uri = frame.uri();
    if matches!(frame.action, RecordAction::Delete) {
        return Some(Op::Delete { sh_uri });
    }

    let body = frame.record.as_deref();
    let parsed = match (&frame.action, body) {
        (RecordAction::Create | RecordAction::Update, Some(body)) => parse_meta(frame, body),
        (RecordAction::Create | RecordAction::Update, None) => return None,
        (action, _) => Err(anyhow::anyhow!("unhandled action {action:?}")),
    };

    let mut record = Record {
        seq: seq as i64,
        sh_did: frame.did.clone(),
        sh_nsid: frame.collection.clone(),
        sh_rkey: frame.rkey.clone(),
        sh_cid: frame.cid.clone(),
        sh_record: body.map(RawValue::get).unwrap_or_default().to_owned(),
        created_at: created_at(frame, body),
        note: None,
        org_uri: None,
    };

    if let Some(note) = blocklisted(&sh_uri) {
        record.note = Some(note.to_owned());
        return Some(Op::Put(Ingested {
            record,
            state: State::Blocklisted,
            depends_on: Vec::new(),
            repo_dids: Vec::new(),
            repo: None,
        }));
    }

    Some(match parsed {
        Ok((depends_on, repo_dids, repo)) => Op::Put(Ingested {
            record,
            state: State::Pending,
            depends_on,
            repo_dids,
            repo,
        }),
        Err(error) => {
            let note = error.to_string();
            // we know these cases pretty well
            let hide = record.sh_nsid.as_str() == "sh.tangled.repo.issue.state"
                || (record.sh_nsid.as_str() == "sh.tangled.repo.pull"
                    && note == "pull target repo is missing");
            if !hide {
                warn!(uri = %record.sh_uri(), %error, "malformed record, storing it unmigrated");
            }
            record.note = Some(note);
            Op::Put(Ingested {
                record,
                state: State::Malformed,
                depends_on: Vec::new(),
                repo_dids: Vec::new(),
                repo: None,
            })
        }
    })
}

/// `createdAt`, else the rkey tid, else the commit rev, in canonical UTC so `ORDER BY created_at` orders by time.
fn created_at(frame: &RecordFrame, body: Option<&RawValue>) -> Datetime {
    #[derive(Deserialize)]
    struct Body {
        #[serde(rename = "createdAt", default)]
        created_at: Option<String>,
        #[serde(default)]
        created: Option<String>,
        // used by label.op
        #[serde(rename = "performedAt", default)]
        performed_at: Option<String>,
    }

    let field = body
        .and_then(|b| serde_json::from_str::<Body>(b.get()).ok())
        .and_then(|b| b.created_at.or(b.created).or(b.performed_at))
        .filter(|b| !b.is_empty());

    if let Some(stamp) = field {
        match parse_stamp(&stamp) {
            Some(created_at) => return created_at,
            None => warn!(uri = %frame.uri(), createdAt = %stamp,
                          "unparseable createdAt, falling back to the rkey or commit tid"),
        }
    }
    let tid = Tid::new(frame.rkey.as_str()).unwrap_or_else(|_| frame.rev.clone());
    datetime(tid.timestamp() as i64).expect("a tid is always a datetime")
}

/// Normalised like atproto's `normalizeDatetime`: `-00:00` and a missing timezone read as UTC.
/// Not `Datetime`'s parser, which rejects negative offsets such as `-10:00`.
fn parse_stamp(stamp: &str) -> Option<Datetime> {
    let micros = chrono::DateTime::parse_from_rfc3339(stamp)
        .ok()
        .map(|dt| dt.timestamp_micros())
        .or_else(|| {
            stamp
                .parse::<chrono::NaiveDateTime>()
                .ok()
                .map(|dt| dt.and_utc().timestamp_micros())
        })?;
    datetime(micros)
}

/// years 0001 to 9999, all `Datetime` accepts
const CLOCK_MIN: i64 = -62_135_596_800_000_000;
const CLOCK_MAX: i64 = 253_402_300_799_999_999;

/// not `Datetime::new`, which panics before 1677 or after 2262
pub fn datetime(micros: i64) -> Option<Datetime> {
    chrono::DateTime::from_timestamp_micros(micros.clamp(CLOCK_MIN, CLOCK_MAX))?
        .to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
        .parse()
        .ok()
}

fn blocklisted(sh_uri: &AtUri) -> Option<&'static str> {
    include_str!("../blocklist.csv")
        .lines()
        .skip(1)
        .find_map(|line| {
            line.split_once(',')
                .filter(|(uri, _)| *uri == sh_uri.as_str())
        })
        .map(|(_, note)| note)
}
