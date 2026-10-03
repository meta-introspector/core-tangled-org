// repo dids on plc: the genesis op queued at create, then the update that names
// the knot's key and pds, the same convergence knot-xrpc's sweeper drives

use knot_atproto::{AtprotoError, RepoTarget};
use knot_runtime::{HttpRequest, HttpTransport, K256Signer, Signer};
use knot_types::{KnotServiceUrl, RepoDid};
use serde_json::Value;

use crate::clock::now_millis;
use crate::error::KnotError;
use crate::knot::Knot;
use crate::state::PendingPlc;
use crate::transport::WorkerHttp;

const PLC_TOMBSTONE_TYPE: &str = "plc_tombstone";
const SETTLE_RECHECK_MS: i64 = 5_000;
const BACKOFF_START_MS: i64 = 30_000;
const BACKOFF_CAP_MS: i64 = 3_600_000;
const MAX_FAILURES: i64 = 12;

enum Outcome {
    Settled,
    Submitted,
    Retriable(#[allow(dead_code)] String),
    GivenUp(#[allow(dead_code)] String),
}

pub fn signer(knot: &Knot) -> Result<K256Signer, KnotError> {
    let hex = knot
        .env
        .secret("KNOT_SIGNING_KEY")
        .map_err(|_| KnotError::internal("KNOT_SIGNING_KEY secret is missing"))?
        .to_string();
    let bytes = (0..hex.trim().len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex.trim()[at..at + 2], 16))
        .collect::<Result<Vec<u8>, _>>()
        .map_err(|_| KnotError::internal("KNOT_SIGNING_KEY isn't hex"))?;
    K256Signer::from_slice(&bytes).map_err(|_| KnotError::internal("KNOT_SIGNING_KEY isn't a secp256k1 key"))
}

pub fn service_url(knot: &Knot) -> Result<KnotServiceUrl, KnotError> {
    KnotServiceUrl::new(knot.config.service_url.clone())
        .map_err(|error| KnotError::internal(format!("KNOT_SERVICE_URL: {error}")))
}

async fn last_operation(knot: &Knot, did: &RepoDid) -> Result<Option<Value>, KnotError> {
    let mut url = url::Url::parse(&format!(
        "{}/{}",
        knot.config.plc_url.trim_end_matches('/'),
        did.as_str()
    ))
    .map_err(|error| KnotError::internal(error.to_string()))?;
    url.set_path(&format!("{}/log/last", url.path().trim_end_matches('/')));
    let response = WorkerHttp
        .execute(HttpRequest::get(url))
        .await
        .map_err(|error| KnotError::upstream(error.to_string()))?;
    if response.status.as_u16() == 404 {
        return Ok(None);
    }
    if !response.status.is_success() {
        return Err(KnotError::upstream(format!(
            "plc log for {did} returned HTTP {}",
            response.status.as_u16()
        )));
    }
    serde_json::from_slice(&response.body)
        .map(Some)
        .map_err(|error| KnotError::upstream(error.to_string()))
}

async fn post(knot: &Knot, did: &RepoDid, operation: &Value) -> Outcome {
    let plc = match crate::auth::plc_directory(knot) {
        Ok(plc) => plc,
        Err(error) => return Outcome::GivenUp(error.to_string()),
    };
    match knot_atproto::submit_plc_operation(&WorkerHttp, &plc, did, operation).await {
        Ok(()) => Outcome::Submitted,
        Err(AtprotoError::PlcSubmit { status, .. }) if !status.is_transient() => Outcome::GivenUp(
            format!("the directory rejected this operation with HTTP {status}"),
        ),
        Err(error) => Outcome::Retriable(error.to_string()),
    }
}

async fn reconcile(knot: &Knot, target: &RepoTarget, pending: &PendingPlc) -> Outcome {
    let Ok(did) = RepoDid::new(pending.did.clone()) else {
        return Outcome::GivenUp(format!("{} isn't a repo did", pending.did));
    };
    let last_op = match last_operation(knot, &did).await {
        Ok(Some(op)) => op,
        Ok(None) => return post(knot, &did, &pending.operation).await,
        Err(error) => return Outcome::Retriable(error.to_string()),
    };
    if last_op.get("type").and_then(Value::as_str) == Some(PLC_TOMBSTONE_TYPE) {
        return Outcome::GivenUp(format!("{did} was tombstoned in the directory"));
    }
    match target.satisfied_by(&last_op) {
        Ok(true) => Outcome::Settled,
        Ok(false) => {
            let signer = match signer(knot) {
                Ok(signer) => signer,
                Err(error) => return Outcome::GivenUp(error.to_string()),
            };
            match knot_atproto::update_operation(&signer, &last_op, target) {
                Ok(update) => post(knot, &did, &update).await,
                Err(error) => Outcome::GivenUp(error.to_string()),
            }
        }
        Err(error) => Outcome::GivenUp(error.to_string()),
    }
}

pub async fn sweep(knot: &Knot) -> Result<(), KnotError> {
    let signer = signer(knot)?;
    let target = RepoTarget::new(&signer.public_key(), &service_url(knot)?);
    for pending in knot.due_plc().await? {
        // a submit is followed by a recheck, which settles or sends the update
        let mut rounds = 0;
        let outcome = loop {
            rounds += 1;
            match reconcile(knot, &target, &pending).await {
                Outcome::Submitted if rounds < 3 => continue,
                other => break other,
            }
        };
        let now = now_millis() as i64;
        match outcome {
            Outcome::Settled | Outcome::GivenUp(_) => knot.plc_done(&pending.did).await?,
            Outcome::Submitted => {
                knot.queue_plc(&PendingPlc {
                    next_at_millis: now + SETTLE_RECHECK_MS,
                    ..pending
                })
                .await?
            }
            Outcome::Retriable(_) if pending.attempts + 1 >= MAX_FAILURES => {
                knot.plc_done(&pending.did).await?
            }
            Outcome::Retriable(_) => {
                let backoff = (BACKOFF_START_MS << pending.attempts.min(16)).min(BACKOFF_CAP_MS);
                knot.queue_plc(&PendingPlc {
                    attempts: pending.attempts + 1,
                    next_at_millis: now + backoff,
                    ..pending
                })
                .await?
            }
        }
    }
    Ok(())
}
