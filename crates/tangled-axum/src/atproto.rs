use std::future::Future;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bobbin_runtime::UnixMicros;
use jacquard_axum::service_auth::{
    ReplayKey, ReplayStore, ReplayStoreError, ServiceAuth, ServiceAuthConfig, ServiceAuthError,
};
use jacquard_common::IntoStatic as _;
use jacquard_common::SmolStr;
use jacquard_common::service_auth;
use jacquard_common::types::crypto::KeyCodec;
use jacquard_common::types::string::{Did, DidService};
use jacquard_identity::resolver::IdentityResolver;
use service_jwt::{Audience, CheckError, Checks, JtiRule, Malformed, MethodRule, Token};

pub trait AtprotoService: Send + Sync {
    type Resolver: IdentityResolver + Send + Sync;

    fn resolver(&self) -> &Self::Resolver;

    fn verify_claims(
        &self,
        token: &Token,
    ) -> impl Future<Output = Result<Verified, AuthError>> + Send;
}

/// Proof that claims passed a [`ClaimsPolicy`].
#[derive(Debug)]
pub struct Verified(());

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("missing Authorization header")]
    MissingHeader,
    #[error("invalid Authorization header format")]
    InvalidHeader,
    #[error("JWT verification failed: malformed JWT: {0}")]
    Malformed(#[from] Malformed),
    #[error("JWT verification failed: invalid signature")]
    InvalidSignature,
    #[error("JWT verification failed: {0}")]
    Claims(#[from] CheckError),
    #[error("{0}")]
    Key(#[from] ServiceAuthError),
    #[error("replay protection failed: {0}")]
    Replay(#[from] ReplayStoreError),
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let code = match self {
            Self::MissingHeader | Self::InvalidHeader => "AuthMissing",
            _ => "AuthenticationRequired",
        };
        let message = self.to_string();
        tracing::warn!("Service auth failed: {message}");
        (
            StatusCode::UNAUTHORIZED,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            axum::Json(serde_json::json!({ "error": code, "message": message })),
        )
            .into_response()
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Method<'a> {
    Is(&'a str),
    Any,
}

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
        token: &Token,
        method: Method<'_>,
        now: UnixMicros,
    ) -> Result<Verified, AuthError> {
        let services: Vec<&str> = self.allowed_services.iter().map(SmolStr::as_str).collect();
        let audience = match &self.audience {
            Some(did) => Audience::Exact {
                did: did.as_str(),
                services: &services,
            },
            None => Audience::Skip,
        };
        let method = match method {
            Method::Is(method) => MethodRule::Is(method),
            Method::Any if self.require_lxm => MethodRule::AnyPresent,
            Method::Any => MethodRule::Ignored,
        };
        let checks = Checks {
            typ: None,
            skew_secs: 0,
            iat_not_future: false,
            max_lifetime_secs: None,
            jti: match self.replay {
                Some(_) => JtiRule::Required,
                None => JtiRule::Ignored,
            },
            ..Checks::new(audience, method)
        };
        let now = i64::try_from(now.raw() / 1_000_000).unwrap_or(i64::MAX);
        let passed = checks.check(token, now)?;

        if let (Some(store), Some(jti)) = (self.replay, passed.jti) {
            let claims = token.unverified();
            let key = ReplayKey::new(
                Did::new_owned(&claims.iss).map_err(|_| Malformed::Claim("iss"))?,
                DidService::new_owned(&claims.aud).map_err(|_| Malformed::Claim("aud"))?,
                jti,
            );
            store.check_and_insert(key, passed.retain_until).await?;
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
            codec => Err(ServiceAuthError::InvalidKey(format!(
                "{codec:?} does not sign service auth tokens"
            ))),
        })???;

    Ok(signing_key)
}

/// [`jacquard_axum::service_auth::ExtractServiceAuth`] with the claims policy delegated
/// to the state, plus the raw token.
pub struct ExtractAnyServiceAuth(pub Token);

impl<S: AtprotoService> FromRequestParts<S> for ExtractAnyServiceAuth {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let token = service_jwt::bearer_of(&parts.headers)
            .ok_or(AuthError::MissingHeader)?
            .map_err(|malformed| match malformed {
                Malformed::Scheme => AuthError::InvalidHeader,
                malformed => malformed.into(),
            })?;
        let iss = Did::new_owned(&token.unverified().iss).map_err(|_| Malformed::Claim("iss"))?;

        let signing_key = resolve_signing_key(state.resolver(), &iss).await?;
        token
            .verify(&signing_key)
            .map_err(|_| AuthError::InvalidSignature)?;

        let Verified(()) = state.verify_claims(&token).await?;

        Ok(Self(token))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use k256::ecdsa::SigningKey;
    use service_jwt::{Bound, Claims, mint};

    const SERVICE: &str = "did:web:service.example";

    fn token(aud: &str, lxm: Option<&str>, exp: u64) -> Token {
        let key = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let claims = Claims {
            iss: "did:web:caller.example",
            aud,
            sub: None,
            lxm,
            iat: 0,
            exp,
            jti: None,
        };
        Token::parse(&mint(&key, &claims, &Bound::default())).unwrap()
    }

    fn policy() -> ClaimsPolicy<'static> {
        ClaimsPolicy {
            audience: Some(Did::new(SERVICE).unwrap()),
            allowed_services: &[],
            require_lxm: true,
            replay: None,
        }
    }

    fn now(secs: u64) -> UnixMicros {
        UnixMicros::new(secs * 1_000_000)
    }

    #[tokio::test]
    async fn a_token_is_only_good_for_the_method_it_names() {
        let read = token(SERVICE, Some("com.example.read"), 2_000);
        let policy = policy();
        let check = |method| policy.check(&read, method, now(1_000));
        assert!(check(Method::Is("com.example.read")).await.is_ok());
        assert!(check(Method::Is("com.example.write")).await.is_err());
        assert!(check(Method::Any).await.is_ok());
    }

    #[tokio::test]
    async fn a_token_without_a_method_is_refused_when_one_is_required() {
        let bare = token(SERVICE, None, 2_000);
        assert!(
            policy()
                .check(&bare, Method::Any, now(1_000))
                .await
                .is_err()
        );
        let lax = policy().require_lxm(false);
        assert!(lax.check(&bare, Method::Any, now(1_000)).await.is_ok());
    }

    #[tokio::test]
    async fn a_token_is_dead_the_second_it_expires() {
        let read = token(SERVICE, Some("com.example.read"), 1_000);
        let policy = policy();
        let check = |secs| policy.check(&read, Method::Any, now(secs));
        assert!(check(999).await.is_ok());
        assert!(matches!(check(1_000).await, Err(AuthError::Claims(_))));
    }

    #[tokio::test]
    async fn the_audience_is_checked_unless_skipped() {
        let other = token("did:web:other.example", Some("com.example.read"), 2_000);
        assert!(
            policy()
                .check(&other, Method::Any, now(1_000))
                .await
                .is_err()
        );
        let skipped = policy().skip_audience();
        assert!(skipped.check(&other, Method::Any, now(1_000)).await.is_ok());
    }
}
