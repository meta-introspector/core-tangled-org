//! Asks hydrant about edge targets that never came down the stream: a gone one gets a
//! `deleted` tombstone, a found one goes through `ingest()` like a stream frame.

use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Duration;

use jacquard_common::types::string::{AtUri, Cid, Did, Nsid, Rkey, Tid};
use serde::Deserialize;
use serde_json::value::RawValue;
use tracing::{info, warn};

use crate::ingest::{self, RecordAction, RecordFrame};
use crate::schedule::{Changes, Scheduler};
use crate::store::{Op, Store};

const CAP: usize = 4096;
const IDLE: Duration = Duration::from_secs(60);
const TIMEOUT: Duration = Duration::from_secs(10);
const NOTE: &str = "hydrant has no such record";

static BASE: OnceLock<String> = OnceLock::new();
static HTTP: LazyLock<reqwest::blocking::Client> = LazyLock::new(|| {
    reqwest::blocking::Client::builder()
        .timeout(TIMEOUT)
        .build()
        .expect("http client")
});

pub fn init(base: &str) {
    let _ = BASE.set(base.to_owned());
}

/// `None` if hydrant has no such record
pub fn get_record(did: &Did, nsid: &Nsid, rkey: &Rkey) -> anyhow::Result<Option<Box<RawValue>>> {
    let base = BASE.get().ok_or_else(|| anyhow::anyhow!("ping::init was never called"))?;
    Ok(match verdict(&HTTP, base, did, nsid, rkey)? {
        Verdict::Gone => None,
        Verdict::Found { value, .. } => Some(value),
    })
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    cid: Option<Cid>,
    #[serde(default)]
    value: Option<Box<RawValue>>,
    #[serde(default)]
    error: Option<String>,
}

enum Pinged {
    Found,
    Gone,
    Failed,
}

#[derive(Default)]
struct Pass {
    asked: u64,
    found: u64,
    gone: u64,
    failed: u64,
    skipped: u64,
}

enum Verdict {
    Gone,
    Found {
        cid: Option<Cid>,
        value: Box<RawValue>,
    },
}

pub fn worker(mut store: Store, base: &str, scheduler: Arc<Mutex<Scheduler>>) {
    let http = &*HTTP;
    info!(%base, "pinging the records our edges point at");

    let mut asked: HashSet<AtUri> = HashSet::new();
    loop {
        let missing = match store.missing(CAP) {
            Ok(missing) => missing,
            Err(error) => {
                warn!(%error, "scanning for missing records failed");
                std::thread::sleep(IDLE);
                continue;
            }
        };

        let mut pass = Pass::default();
        for uri in missing {
            if !asked.insert(uri.clone()) {
                pass.skipped += 1;
                continue;
            }
            pass.asked += 1;
            match ping_record(&mut store, &scheduler, http, base, &uri) {
                Pinged::Found => pass.found += 1,
                Pinged::Gone => pass.gone += 1,
                Pinged::Failed => pass.failed += 1,
            }
        }
        info!(
            asked = pass.asked,
            found = pass.found,
            gone = pass.gone,
            failed = pass.failed,
            skipped = pass.skipped,
            "ping pass"
        );
        if pass.asked == 0 {
            std::thread::sleep(IDLE);
        }
    }
}

fn ping_record(
    store: &mut Store,
    scheduler: &Mutex<Scheduler>,
    http: &reqwest::blocking::Client,
    base: &str,
    uri: &AtUri,
) -> Pinged {
    let Some((did, nsid, rkey)) = parts(uri) else {
        warn!(%uri, "not a record uri, skipping it");
        return Pinged::Failed;
    };

    // `getRecord` returns no commit revision
    let rev = Tid::new(rkey.as_str()).unwrap_or_else(|_| Tid::now_0());
    let (pinged, result) = match verdict(http, base, &did, &nsid, &rkey) {
        Ok(Verdict::Gone) => {
            let created_at =
                ingest::datetime(rev.timestamp() as i64).expect("a tid is always a datetime");
            let result = store
                .tombstone(&did, &nsid, &rkey, &created_at, NOTE)
                .map(|written| {
                    if written {
                        scheduler.lock().expect("scheduler").delete(uri.as_str());
                    } else {
                        warn!(%uri, "record is gone, but a row for it already exists");
                    }
                });
            (Pinged::Gone, result)
        }
        Ok(Verdict::Found { cid, value }) => {
            let cid_text = cid.as_ref().map(|cid| cid.as_str().to_owned());
            let frame = RecordFrame {
                did,
                collection: nsid,
                rkey,
                action: RecordAction::Create,
                rev,
                cid,
                record: Some(value),
            };
            let result = match ingest::ingest(&frame, 0) {
                Some(op) => {
                    let state = match &op {
                        Op::Put(ingested) => ingested.state.as_str(),
                        _ => "-",
                    };
                    let batch = vec![op];
                    let changes = Changes::of(&batch);
                    store.write(batch).map(|_| {
                        changes.apply(&mut scheduler.lock().expect("scheduler"));
                        info!(%uri, nsid = %frame.collection, cid = ?cid_text, state, "record recovered");
                    })
                }
                None => {
                    info!(%uri, cid = ?cid_text, "record found, but ingest made nothing of it");
                    Ok(())
                }
            };
            (Pinged::Found, result)
        }
        Err(error) => {
            warn!(%uri, %error, "no verdict on this record");
            return Pinged::Failed;
        }
    };
    if let Err(error) = result {
        warn!(%uri, %error, "recording the verdict failed");
        return Pinged::Failed;
    }
    pinged
}

fn verdict(
    http: &reqwest::blocking::Client,
    base: &str,
    did: &Did,
    nsid: &Nsid,
    rkey: &Rkey,
) -> anyhow::Result<Verdict> {
    let response = http
        .get(format!(
            "{base}/xrpc/com.atproto.repo.getRecord?repo={did}&collection={nsid}&rkey={rkey}"
        ))
        .send()?;
    let status = response.status();
    let answer: Answer = response.json()?;

    // the name, not the status: hydrant says 404, a PDS 400
    if answer.error.as_deref() == Some("RecordNotFound") {
        return Ok(Verdict::Gone);
    }
    match answer.value {
        Some(value) if status.is_success() => Ok(Verdict::Found {
            cid: answer.cid,
            value,
        }),
        _ => anyhow::bail!("{status} {}", answer.error.unwrap_or_default()),
    }
}

/// `None` for a uri that names no record, such as a bare `at://did`
fn parts(uri: &AtUri) -> Option<(Did, Nsid, Rkey)> {
    Some((
        Did::new_owned(uri.authority().as_str()).ok()?,
        Nsid::new_owned(uri.collection()?.as_str()).ok()?,
        Rkey::new_owned(uri.rkey()?.as_str()).ok()?,
    ))
}
