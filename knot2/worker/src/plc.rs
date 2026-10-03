// repo dids on plc: minted with the knot's key and submitted while the repo is
// created, as knot-xrpc's create does

use knot_atproto::PreparedRepoDid;
use knot_runtime::K256Signer;
use knot_types::KnotServiceUrl;

use crate::error::KnotError;
use crate::knot::Knot;
use crate::transport::WorkerHttp;

pub fn signer(knot: &Knot) -> Result<K256Signer, KnotError> {
    let hex = knot
        .env
        .secret("KNOT_SIGNING_KEY")
        .map_err(|_| KnotError::internal("KNOT_SIGNING_KEY secret is missing"))?
        .to_string();
    let hex = hex.trim();
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16))
        .collect::<Result<Vec<u8>, _>>()
        .map_err(|_| KnotError::internal("KNOT_SIGNING_KEY isn't hex"))?;
    K256Signer::from_slice(&bytes).map_err(|_| KnotError::internal("KNOT_SIGNING_KEY isn't a secp256k1 key"))
}

pub fn service_url(knot: &Knot) -> Result<KnotServiceUrl, KnotError> {
    KnotServiceUrl::new(knot.config.service_url.clone())
        .map_err(|error| KnotError::internal(format!("KNOT_SERVICE_URL: {error}")))
}

pub async fn submit(knot: &Knot, prepared: &PreparedRepoDid) -> Result<(), KnotError> {
    let plc = crate::auth::plc_directory(knot)?;
    knot_atproto::submit_plc_operation(&WorkerHttp, &plc, prepared)
        .await
        .map_err(KnotError::from)
}
