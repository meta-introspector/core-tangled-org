// service-auth jwts, checked the way knot-xrpc's authenticate does

use knot_atproto::{AtprotoError, PlcDirectory, ServiceJwt};
use knot_runtime::Clock;
use knot_types::{AccountDid, KnotId, Nsid};
use knot_wire::WireError;

use crate::clock::JsClock;
use crate::error::KnotError;
use crate::knot::Knot;
use crate::transport::WorkerHttp;

fn strip_bearer(value: &str) -> Option<&str> {
    let (scheme, rest) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("Bearer").then_some(rest)
}

pub fn bearer(authorization: Option<&str>) -> Result<ServiceJwt, KnotError> {
    authorization
        .and_then(strip_bearer)
        .map(str::trim)
        .and_then(|token| ServiceJwt::new(token).ok())
        .ok_or_else(|| {
            KnotError::Wire(WireError::auth_required(
                "Missing or malformed Bearer authorization header",
            ))
        })
}

fn map_verify(error: AtprotoError) -> KnotError {
    match error.is_transient() {
        true => KnotError::Wire(WireError::upstream_unavailable(error.to_string())),
        false => KnotError::Wire(WireError::auth_required(error.to_string())),
    }
}

pub fn plc_directory(knot: &Knot) -> Result<PlcDirectory, KnotError> {
    let url = url::Url::parse(&knot.config.plc_url)
        .map_err(|error| KnotError::internal(format!("KNOT_PLC_URL: {error}")))?;
    PlcDirectory::new(url).map_err(|error| KnotError::internal(error.to_string()))
}

pub async fn authenticate(knot: &Knot, authorization: Option<&str>, nsid: &str) -> Result<AccountDid, KnotError> {
    let token = bearer(authorization)?;
    let knot_did = KnotId::new(knot.config.knot_did())
        .map_err(|error| KnotError::internal(error.to_string()))?;
    let method = Nsid::new_owned(nsid).map_err(|error| KnotError::internal(error.to_string()))?;
    let checked = knot_atproto::check_service_jwt(&token, &knot_did, &method, JsClock.now_unix_micros())
        .map_err(map_verify)?;
    let identity = knot_atproto::fetch_identity(&WorkerHttp, &plc_directory(knot)?, &checked.issuer)
        .await
        .map_err(|error| map_verify(AtprotoError::from(error)))?;
    checked.verify(&identity).map_err(map_verify)?;
    let expires = knot_atproto::jti_horizon(checked.exp).get() as i64;
    if !knot
        .admit_jti(checked.issuer.as_str(), checked.jti.as_str(), expires)
        .await?
    {
        return Err(map_verify(AtprotoError::Replay {
            jti: checked.jti.clone(),
        }));
    }
    Ok(checked.issuer)
}
