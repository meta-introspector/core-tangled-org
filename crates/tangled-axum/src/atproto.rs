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
use jacquard_common::types::did_doc::DidDocument;
use jacquard_common::types::string::{Did, DidService};
use jacquard_identity::resolver::{IdentityError, IdentityErrorKind, IdentityResolver};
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
        let (status, code) = match &self {
            Self::MissingHeader | Self::InvalidHeader => (StatusCode::UNAUTHORIZED, "AuthMissing"),
            Self::Key(ServiceAuthError::DidResolutionFailed { source, .. })
                if source
                    .downcast_ref::<IdentityError>()
                    .is_some_and(transient_identity_error) =>
            {
                (StatusCode::SERVICE_UNAVAILABLE, "Unavailable")
            }
            _ => (StatusCode::UNAUTHORIZED, "AuthenticationRequired"),
        };
        let message = self.to_string();
        tracing::warn!("Service auth failed: {message}");
        (
            status,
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

pub fn transient_identity_error(error: &IdentityError) -> bool {
    match error.kind() {
        IdentityErrorKind::Timeout | IdentityErrorKind::Transport(_) => true,
        IdentityErrorKind::HttpStatus(status) => {
            *status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
        }
        _ => false,
    }
}

// jacquard unwraps `http::Request::get` on the raw did:web host and panics on %3A ports
pub async fn resolve_did_doc<R>(resolver: &R, did: &Did) -> Result<DidDocument, Box<IdentityError>>
where
    R: IdentityResolver + Sync,
{
    if !fetchable(did) {
        return Err(Box::new(IdentityError::unsupported_did_method(
            did.as_str(),
        )));
    }
    resolver.resolve_did_doc_owned(did).await.map_err(Box::new)
}

fn fetchable(did: &Did) -> bool {
    let Some(rest) = did.as_str().strip_prefix("did:web:") else {
        return true;
    };
    let mut parts = rest.split(':');
    let host = parts.next().unwrap_or_default();
    let path: String = parts.map(|segment| format!("{segment}/")).collect();
    format!("https://{host}/{path}did.json")
        .parse::<axum::http::Uri>()
        .is_ok()
}

pub async fn resolve_signing_key<R>(
    resolver: &R,
    iss: &Did,
) -> Result<service_auth::PublicKey, ServiceAuthError>
where
    R: IdentityResolver + Sync,
{
    let doc = resolve_issuer_document(resolver, iss).await?;
    signing_key_of(&doc, iss)
}

async fn resolve_issuer_document<R>(
    resolver: &R,
    iss: &Did,
) -> Result<DidDocument, ServiceAuthError>
where
    R: IdentityResolver + Sync,
{
    resolve_did_doc(resolver, iss)
        .await
        .map_err(|e| ServiceAuthError::DidResolutionFailed {
            did: iss.clone().into_static(),
            source: e,
        })
}

fn signing_key_of(
    doc: &DidDocument,
    iss: &Did,
) -> Result<service_auth::PublicKey, ServiceAuthError> {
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
        let ExtractServiceAuthDocument(token, _) =
            ExtractServiceAuthDocument::from_request_parts(parts, state).await?;
        Ok(Self(token))
    }
}

pub struct ExtractServiceAuthDocument(pub Token, pub DidDocument);

impl<S: AtprotoService> FromRequestParts<S> for ExtractServiceAuthDocument {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let token = service_jwt::bearer_of(&parts.headers)
            .ok_or(AuthError::MissingHeader)?
            .map_err(|malformed| match malformed {
                Malformed::Scheme => AuthError::InvalidHeader,
                malformed => malformed.into(),
            })?;
        let iss = Did::new_owned(&token.unverified().iss).map_err(|_| Malformed::Claim("iss"))?;

        let document = resolve_issuer_document(state.resolver(), &iss).await?;
        let signing_key = signing_key_of(&document, &iss)?;
        token
            .verify(&signing_key)
            .map_err(|_| AuthError::InvalidSignature)?;

        let Verified(()) = state.verify_claims(&token).await?;

        Ok(Self(token, document))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jacquard_axum::service_auth::InMemoryReplayStore;
    use k256::ecdsa::SigningKey;
    use service_jwt::{Bound, Claims, mint};

    const SERVICE: &str = "did:web:service.example";

    const READ: &str = "com.example.read";

    fn token(aud: &str, lxm: Option<&str>, exp: u64) -> Token {
        issued(aud, lxm, exp.saturating_sub(60), exp)
    }

    fn issued(aud: &str, lxm: Option<&str>, iat: u64, exp: u64) -> Token {
        let key = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let claims = Claims {
            iss: "did:web:caller.example",
            aud,
            sub: None,
            lxm,
            iat,
            exp,
            jti: Some("n1"),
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
    async fn a_did_web_the_http_client_cant_address_is_refused() {
        let resolver = jacquard_identity::JacquardResolver::new(
            bobbin_runtime::ReqwestHttp::new(reqwest::Client::new()),
            Default::default(),
        );
        let iss = Did::new_owned("did:web:127.0.0.1%3A52583").unwrap();
        assert!(resolve_signing_key(&resolver, &iss).await.is_err());
    }

    #[tokio::test]
    async fn a_token_is_only_good_for_the_method_it_names() {
        let read = token(SERVICE, Some("com.example.read"), 1_100);
        let policy = policy();
        let check = |method| policy.check(&read, method, now(1_000));
        assert!(check(Method::Is("com.example.read")).await.is_ok());
        assert!(check(Method::Is("com.example.write")).await.is_err());
        assert!(check(Method::Any).await.is_ok());
    }

    #[tokio::test]
    async fn a_token_without_a_method_is_refused_when_one_is_required() {
        let bare = token(SERVICE, None, 1_100);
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
    async fn a_token_is_dead_once_its_skew_has_run_out() {
        let read = token(SERVICE, Some("com.example.read"), 1_000);
        let policy = policy();
        let check = |secs| policy.check(&read, Method::Any, now(secs));
        assert!(check(1_059).await.is_ok());
        assert!(matches!(check(1_060).await, Err(AuthError::Claims(_))));
    }

    #[tokio::test]
    async fn a_token_is_refused_for_the_time_it_claims() {
        let policy = policy();
        let check = |iat, exp| {
            let token = issued(SERVICE, Some(READ), iat, exp);
            let policy = &policy;
            async move { policy.check(&token, Method::Any, now(1_000)).await.is_ok() }
        };
        assert!(!check(5_000, 5_100).await, "issued in the future");
        assert!(check(1_050, 1_100).await, "issued within the skew");
        assert!(!check(1_000, 1_301).await, "lives over 300 seconds");
        assert!(check(1_000, 1_300).await);
        assert!(
            check(900, 970).await,
            "dead 30 seconds ago, within the skew"
        );
        assert!(!check(900, 940).await, "dead 60 seconds ago");
    }

    #[tokio::test]
    async fn a_token_is_remembered_until_its_skew_has_run_out() {
        let store = InMemoryReplayStore::default();
        let policy = ClaimsPolicy {
            replay: Some(&store),
            ..policy()
        };
        let now = UnixMicros::new(u64::try_from(chrono::Utc::now().timestamp_micros()).unwrap());
        let exp = u64::try_from(chrono::Utc::now().timestamp()).unwrap() - 30;
        let token = issued(SERVICE, Some(READ), exp - 60, exp);
        assert!(policy.check(&token, Method::Any, now).await.is_ok());
        assert!(matches!(
            policy.check(&token, Method::Any, now).await,
            Err(AuthError::Replay(ReplayStoreError::Replayed))
        ));
    }

    #[tokio::test]
    async fn a_token_of_another_type_is_refused() {
        let key = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let claims = serde_json::json!({
            "iss": "did:web:caller.example", "aud": SERVICE, "lxm": READ, "iat": 940, "exp": 1_000,
        });
        let link = Token::parse(&service_jwt::sign(&key, "tangled-link+jwt", &claims)).unwrap();
        let result = policy().check(&link, Method::Any, now(900)).await;
        assert!(matches!(result, Err(AuthError::Claims(_))));
    }

    #[tokio::test]
    async fn the_audience_is_checked_unless_skipped() {
        let other = token("did:web:other.example", Some("com.example.read"), 1_100);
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
