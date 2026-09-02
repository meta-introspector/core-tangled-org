use std::future::Future;

use axum::extract::FromRequestParts;
use axum::http::header;
use axum::http::request::Parts;
use bobbin_runtime::UnixMicros;
use jacquard_axum::service_auth::{
    ReplayKey, ReplayStore, ServiceAuth, ServiceAuthConfig, ServiceAuthError,
};
use jacquard_common::IntoStatic as _;
use jacquard_common::SmolStr;
use jacquard_common::service_auth;
use jacquard_common::types::crypto::KeyCodec;
use jacquard_common::types::string::{Did, DidService};
use jacquard_identity::resolver::IdentityResolver;

pub trait AtprotoService: Send + Sync {
    type Resolver: IdentityResolver + Send + Sync;

    fn resolver(&self) -> &Self::Resolver;

    fn verify_claims(
        &self,
        claims: &service_auth::ServiceAuthClaims,
    ) -> impl Future<Output = Result<Verified, ServiceAuthError>> + Send;
}

/// Proof that claims passed a [`ClaimsPolicy`].
#[derive(Debug)]
pub struct Verified(());

pub struct ClaimsPolicy<'a> {
    audience: Option<Did<&'a str>>,
    allowed_services: &'a [SmolStr],
    require_lxm: bool,
    replay: Option<&'a dyn ReplayStore>,
}

impl<'a> ClaimsPolicy<'a> {
    pub fn skip_audience(mut self) -> Self {
        self.audience = None;
        self
    }

    pub fn require_lxm(mut self, require: bool) -> Self {
        self.require_lxm = require;
        self
    }

    pub async fn check(
        &self,
        claims: &service_auth::ServiceAuthClaims,
        now: UnixMicros,
    ) -> Result<Verified, ServiceAuthError> {
        if let Some(expected) = self.audience.as_ref() {
            if claims.aud.audience().as_str() != expected.as_str() {
                return Err(service_auth::ServiceAuthError::AudienceMismatch {
                    expected: expected.clone().into_static(),
                    actual: DidService::new_owned(claims.aud.as_str()).unwrap(),
                }
                .into());
            }

            if !self.allowed_services.is_empty()
                && let Some(service) = claims.aud.service()
                && !self
                    .allowed_services
                    .iter()
                    .any(|allowed| allowed.as_str() == service)
            {
                return Err(service_auth::ServiceAuthError::ServiceIdMismatch {
                    allowed: self.allowed_services.to_vec(),
                    actual: Some(SmolStr::new(service)),
                }
                .into());
            }
        }

        let now = i64::try_from(now.raw() / 1_000_000).unwrap_or(i64::MAX);
        if claims.exp <= now {
            return Err(service_auth::ServiceAuthError::Expired {
                exp: claims.exp,
                now,
            }
            .into());
        }

        if self.require_lxm && claims.lxm.is_none() {
            return Err(ServiceAuthError::MethodBindingRequired);
        }

        if let Some(store) = self.replay {
            let jti = claims.jti.as_ref().ok_or(ServiceAuthError::MissingJti)?;
            let key = ReplayKey::new(
                claims.iss.clone().into_static(),
                claims.aud.clone().into_static(),
                jti.clone(),
            );
            store.check_and_insert(key, claims.exp).await?;
        }

        Ok(Verified(()))
    }
}

impl<'a, R: IdentityResolver> From<&'a ServiceAuthConfig<R>> for ClaimsPolicy<'a> {
    fn from(config: &'a ServiceAuthConfig<R>) -> Self {
        Self {
            audience: Some(ServiceAuth::service_did(config)),
            allowed_services: ServiceAuth::allowed_services(config),
            require_lxm: ServiceAuth::require_lxm(config),
            replay: ServiceAuth::replay_protection_enabled(config)
                .then(|| ServiceAuth::replay_store(config)),
        }
    }
}

pub async fn resolve_signing_key<R>(
    resolver: &R,
    iss: &Did,
) -> Result<service_auth::PublicKey, ServiceAuthError>
where
    R: IdentityResolver + Sync,
{
    let doc = resolver.resolve_did_doc_owned(iss).await.map_err(|e| {
        ServiceAuthError::DidResolutionFailed {
            did: iss.clone().into_static(),
            source: Box::new(e),
        }
    })?;

    let signing_key = doc
        .atproto_public_key()
        .map_err(|e| ServiceAuthError::InvalidKey(e.to_string()))?
        .ok_or_else(|| ServiceAuthError::NoSigningKey(iss.clone().into_static()))
        .map(|key| match key.codec {
            KeyCodec::P256 => Ok(service_auth::PublicKey::from_p256_bytes(&key.bytes)),
            KeyCodec::Secp256k1 => Ok(service_auth::PublicKey::from_k256_bytes(&key.bytes)),
            codec => {
                Err(ServiceAuthError::InvalidKey(format!(
                    "{codec:?} does not sign service auth tokens"
                )))
            }
        })???;

    Ok(signing_key)
}

/// [`jacquard_axum::service_auth::ExtractServiceAuth`] with the claims policy delegated
/// to the state, plus the raw token.
pub struct ExtractAnyServiceAuth(pub service_auth::ServiceAuthClaims, pub String);

impl<S: AtprotoService> FromRequestParts<S> for ExtractAnyServiceAuth {
    type Rejection = ServiceAuthError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let token = bearer_token_from_parts(parts)?.ok_or(ServiceAuthError::MissingAuthHeader)?;
        let parsed = service_auth::parse_jwt(token)?;

        let signing_key = resolve_signing_key(state.resolver(), &parsed.claims().iss).await?;
        service_auth::verify_signature(&parsed, &signing_key)?;

        let Verified(()) = state.verify_claims(parsed.claims()).await?;

        Ok(Self(parsed.into_claims(), token.to_owned()))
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
