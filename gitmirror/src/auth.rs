use axum::extract::FromRequestParts;
use axum::http::header;
use axum::http::request::Parts;
use bobbin_runtime::ReqwestHttp;
use jacquard_axum::service_auth::{
    ReplayKey, ReplayStore, ServiceAuth, ServiceAuthConfig, ServiceAuthError,
};
use jacquard_common::IntoStatic as _;
use jacquard_common::deps::fluent_uri::Uri;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::service_auth;
use jacquard_common::types::crypto::KeyCodec;
use jacquard_common::types::string::Did;
use jacquard_identity::JacquardResolver;
use jacquard_identity::resolver::{IdentityResolver as _, PlcSource};

use crate::xrpc::XrpcState;

/// jacquard's own `HttpClient` is implemented for reqwest 0.12; the workspace is on 0.13, and
/// `bobbin_runtime::ReqwestHttp` is the adapter that already bridges the two.
pub(crate) type Directory = JacquardResolver<ReqwestHttp>;

/// Service auth against `audience`, which is the knot the token will be forwarded to. `plc` is the
/// directory `did:plc:` documents are read from — the token's issuer, and the repo whose knot is
/// pushed to.
pub(crate) fn config(
    http: reqwest::Client,
    audience: Did,
    plc: &str,
) -> anyhow::Result<ServiceAuthConfig<Directory>> {
    Ok(ServiceAuthConfig::new(
        audience,
        JacquardResolver::new(ReqwestHttp::new(http), Default::default())
            .with_plc_source(plc_source(plc)?),
    )
    .disable_replay_protection())
}

/// `jacquard-identity`'s `DidStep::PlcHttp` joins the base and the DID by concatenation, so a base
/// missing its trailing slash would ask for `https://plc.exampledid:plc:...`.
fn plc_source(url: &str) -> anyhow::Result<PlcSource> {
    let base = format!("{}/", url.trim_end_matches('/'));
    Ok(PlcSource::PlcDirectory {
        base: Uri::parse(base.as_str())
            .map_err(|e| anyhow::anyhow!("{url:?} is not a usable PLC directory: {e}"))?
            .to_owned(),
    })
}

impl ServiceAuth for XrpcState {
    type Resolver = Directory;

    fn service_did(&self) -> Did<&str> {
        self.service_auth.service_did()
    }

    fn resolver(&self) -> &Self::Resolver {
        self.service_auth.resolver()
    }

    fn require_lxm(&self) -> bool {
        // Qualified: `ServiceAuthConfig`'s inherent `require_lxm` is the builder setter.
        ServiceAuth::require_lxm(&*self.service_auth)
    }

    fn allowed_services(&self) -> &[SmolStr] {
        self.service_auth.allowed_services()
    }

    fn replay_protection_enabled(&self) -> bool {
        self.service_auth.replay_protection_enabled()
    }

    fn replay_store(&self) -> &dyn ReplayStore {
        self.service_auth.replay_store()
    }
}

fn bearer_token_from_parts(parts: &Parts) -> Result<Option<&str>, ServiceAuthError> {
    let Some(auth_header) = parts.headers.get(header::AUTHORIZATION) else {
        return Ok(None);
    };

    let auth_str = auth_header
        .to_str()
        .map_err(|_| ServiceAuthError::InvalidAuthHeader)?;
    let token = auth_str
        .strip_prefix("Bearer ")
        .ok_or(ServiceAuthError::InvalidAuthHeader)?;
    Ok(Some(token))
}

/// [`jacquard_axum::service_auth::ExtractServiceAuth`] without the audience check, plus the raw
/// token
pub struct ExtractAnyServiceAuth(pub service_auth::ServiceAuthClaims, pub String);

impl<S> FromRequestParts<S> for ExtractAnyServiceAuth
where
    S: ServiceAuth + Send + Sync,
    S::Resolver: Send + Sync,
{
    type Rejection = ServiceAuthError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let token = bearer_token_from_parts(&parts)?.ok_or(ServiceAuthError::MissingAuthHeader)?;
        let claims = verify_service_auth(state, token).await?;

        Ok(Self(claims, token.to_owned()))
    }
}

async fn verify_service_auth<S>(
    state: &S,
    token: &str,
) -> Result<service_auth::ServiceAuthClaims, ServiceAuthError>
where
    S: ServiceAuth + Send + Sync,
    S::Resolver: Send + Sync,
{
    let parsed = service_auth::parse_jwt(token)?;
    let claims = parsed.claims();

    let doc = state
        .resolver()
        .resolve_did_doc_owned(&claims.iss)
        .await
        .map_err(|e| ServiceAuthError::DidResolutionFailed {
            did: claims.iss.clone().into_static(),
            source: Box::new(e),
        })?;

    let signing_key = doc
        .atproto_public_key()
        .map_err(|e| ServiceAuthError::InvalidKey(e.to_string()))?
        .ok_or_else(|| ServiceAuthError::NoSigningKey(claims.iss.clone().into_static()))
        .map(|key| match key.codec {
            KeyCodec::P256 => Ok(service_auth::PublicKey::from_p256_bytes(&key.bytes)),
            KeyCodec::Secp256k1 => Ok(service_auth::PublicKey::from_k256_bytes(&key.bytes)),
            codec => {
                Err(ServiceAuthError::InvalidKey(format!(
                    "{codec:?} does not sign service auth tokens"
                )))
            }
        })???;

    service_auth::verify_signature(&parsed, &signing_key)?;
    let now = chrono::Utc::now().timestamp();
    if claims.exp <= now {
        return Err(service_auth::ServiceAuthError::Expired { exp: claims.exp, now }.into());
    }

    if state.require_lxm() && claims.lxm.is_none() {
        return Err(ServiceAuthError::MethodBindingRequired);
    }

    if state.replay_protection_enabled() {
        let jti = claims.jti.as_ref().ok_or(ServiceAuthError::MissingJti)?;
        let key = ReplayKey::new(
            claims.iss.clone().into_static(),
            claims.aud.clone().into_static(),
            jti.clone(),
        );
        state
            .replay_store()
            .check_and_insert(key, claims.exp)
            .await?;
    }

    Ok(parsed.into_claims())
}

// // TODO(boltless): make more flexible AtprotoService to replace
// // `jacquard_axum::service_auth::ServiceAuth`.
// // It will only verify the parsed signature, `claim.exp` and replayed state.
// pub trait AtprotoService {
//     /// The identity resolver type
//     type Resolver: IdentityResolver;
//
//     /// Get the service DID (expected audience)
//     fn service_did(&self) -> Did<&str>;
//
//     /// Get a reference to the identity resolver
//     fn resolver(&self) -> &Self::Resolver;
//
//     /// Replay store used by replay protection.
//     fn replay_store(&self) -> Option<&dyn ReplayStore>;
// }
//
// #[derive(Debug, Clone)]
// pub struct VerifiedServiceAuth<'a> {
//     did: Did,
//     aud: DidService,
//     lxm: Option<Nsid>,
//     jti: Option<CowStr<'a>>,
//     raw: CowStr<'a>,
// }
//
// pub struct ExtractServiceAuth(pub VerifiedServiceAuth<'static>);
// pub struct ExtractOptionalServiceAuth(pub Option<VerifiedServiceAuth<'static>>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plc_base_carries_the_separator_the_resolver_leaves_out() {
        let base = |url| match plc_source(url).unwrap() {
            PlcSource::PlcDirectory { base } => base.to_string(),
            other => panic!("{other:?}"),
        };
        assert_eq!(base("https://plc.example"), "https://plc.example/");
        assert_eq!(base("https://plc.example/"), "https://plc.example/");
        assert!(plc_source("not a url").is_err());
    }
}
