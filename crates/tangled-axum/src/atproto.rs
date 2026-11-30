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
    ) -> impl Future<Output = Result<Verified<'_>, ServiceAuthError>> + Send;
}

/// Proof that claims passed a [`ClaimsPolicy`]. the replay check waits for [`Verified::record`]
/// because a forged token mustn't fill the replay store
pub struct Verified<'a> {
    replay: Option<(&'a dyn ReplayStore, ReplayKey, i64)>,
}

impl Verified<'_> {
    /// call once the signature is good
    pub async fn record(self) -> Result<(), ServiceAuthError> {
        if let Some((store, key, exp)) = self.replay {
            store.check_and_insert(key, exp).await?;
        }
        Ok(())
    }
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
        claims: &service_auth::ServiceAuthClaims,
        now: UnixMicros,
    ) -> Result<Verified<'a>, ServiceAuthError> {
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

        let replay = match self.replay {
            Some(store) => {
                let jti = claims.jti.as_ref().ok_or(ServiceAuthError::MissingJti)?;
                let key = ReplayKey::new(
                    claims.iss.clone().into_static(),
                    claims.aud.clone().into_static(),
                    jti.clone(),
                );
                Some((store, key, claims.exp))
            }
            None => None,
        };

        Ok(Verified { replay })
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

/// jacquard panics building a url for a percent-encoded did:web host
pub fn check_issuer(iss: &Did) -> Result<(), ServiceAuthError> {
    if iss.as_str().starts_with("did:web:") && iss.as_str().contains('%') {
        return Err(ServiceAuthError::DidResolutionFailed {
            did: iss.clone().into_static(),
            source: "a percent-encoded did:web has no host to fetch".into(),
        });
    }
    Ok(())
}

pub async fn resolve_signing_key<R>(
    resolver: &R,
    iss: &Did,
) -> Result<service_auth::PublicKey, ServiceAuthError>
where
    R: IdentityResolver + Sync,
{
    check_issuer(iss)?;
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
pub struct ExtractAnyServiceAuth(pub service_auth::ServiceAuthClaims, pub String);

impl<S: AtprotoService> FromRequestParts<S> for ExtractAnyServiceAuth {
    type Rejection = ServiceAuthError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let token = bearer_token_from_parts(parts)?.ok_or(ServiceAuthError::MissingAuthHeader)?;
        let parsed = service_auth::parse_jwt(token)?;
        let verified = state.verify_claims(parsed.claims()).await?;

        let signing_key = resolve_signing_key(state.resolver(), &parsed.claims().iss).await?;
        service_auth::verify_signature(&parsed, &signing_key)?;
        verified.record().await?;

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

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::http::{Request, Response, StatusCode};
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use jacquard_identity::JacquardResolver;

    use super::*;

    const SERVICE: &str = "did:web:service.test";
    const READ: &str = "com.example.read";

    /// answers every did document fetch with a 404 and counts them
    #[derive(Clone, Default)]
    struct CountingHttp(Arc<AtomicUsize>);

    impl jacquard_common::http_client::HttpClient for CountingHttp {
        type Error = std::convert::Infallible;

        async fn send_http(
            &self,
            _request: Request<Vec<u8>>,
        ) -> Result<Response<Vec<u8>>, Self::Error> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(Vec::new())
                .unwrap())
        }
    }

    struct Service {
        auth: ServiceAuthConfig<JacquardResolver<CountingHttp>>,
    }

    impl AtprotoService for Service {
        type Resolver = JacquardResolver<CountingHttp>;

        fn resolver(&self) -> &Self::Resolver {
            self.auth.resolver()
        }

        async fn verify_claims(
            &self,
            claims: &service_auth::ServiceAuthClaims,
        ) -> Result<Verified<'_>, ServiceAuthError> {
            if claims.lxm.as_ref().map(|lxm| lxm.as_str()) != Some(READ) {
                return Err(ServiceAuthError::MethodBindingRequired);
            }
            ClaimsPolicy::from(&self.auth)
                .check(claims, bobbin_runtime::UnixMicros::new(1_000 * 1_000_000))
                .await
        }
    }

    /// a token whose signature is never checked, from an issuer with no document
    fn token(aud: &str, lxm: &str, exp: i64) -> String {
        token_from("did:web:issuer.test", aud, lxm, exp)
    }

    fn token_from(iss: &str, aud: &str, lxm: &str, exp: i64) -> String {
        let claims = format!(
            r#"{{"iss":"{iss}","aud":"{aud}","lxm":"{lxm}","iat":900,"exp":{exp},"jti":"j"}}"#
        );
        format!(
            "{}.{}.AAAA",
            URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256K","typ":"JWT"}"#),
            URL_SAFE_NO_PAD.encode(claims),
        )
    }

    async fn fetches_for(token: &str) -> usize {
        let http = CountingHttp::default();
        let resolver = JacquardResolver::new(http.clone(), Default::default());
        let service = Service {
            auth: ServiceAuthConfig::new(Did::new_owned(SERVICE).unwrap(), resolver),
        };
        let (mut parts, ()) = Request::builder()
            .uri(format!("/xrpc/{READ}"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(())
            .unwrap()
            .into_parts();
        let extracted = ExtractAnyServiceAuth::from_request_parts(&mut parts, &service).await;
        assert!(extracted.is_err(), "the issuer has no document");
        http.0.load(Ordering::SeqCst)
    }

    #[tokio::test]
    async fn a_token_with_good_claims_resolves_its_issuer() {
        assert_eq!(fetches_for(&token(SERVICE, READ, 1_100)).await, 1);
    }

    #[tokio::test]
    async fn a_token_for_another_audience_never_reaches_the_resolver() {
        let other = token("did:web:other.test", READ, 1_100);
        assert_eq!(fetches_for(&other).await, 0);
    }

    #[tokio::test]
    async fn an_expired_token_never_reaches_the_resolver() {
        assert_eq!(fetches_for(&token(SERVICE, READ, 900)).await, 0);
    }

    // jacquard panics building a url for an encoded host
    #[tokio::test]
    async fn a_percent_encoded_did_web_issuer_is_refused() {
        let encoded = token_from("did:web:127.0.0.1%3A6060", SERVICE, READ, 1_100);
        assert_eq!(fetches_for(&encoded).await, 0);
    }

    #[tokio::test]
    async fn a_token_for_another_method_never_reaches_the_resolver() {
        let write = token(SERVICE, "com.example.write", 1_100);
        assert_eq!(fetches_for(&write).await, 0);
    }

    #[derive(Clone, Default)]
    struct CountingReplays(Arc<AtomicUsize>);

    impl ReplayStore for CountingReplays {
        fn check_and_insert(
            &self,
            _key: ReplayKey,
            _expires_at: i64,
        ) -> std::pin::Pin<
            Box<
                dyn Future<Output = Result<(), jacquard_axum::service_auth::ReplayStoreError>>
                    + Send
                    + '_,
            >,
        > {
            self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
    }

    // the store is bounded and forged jtis would push out real ones
    #[tokio::test]
    async fn a_token_whose_issuer_never_resolves_leaves_no_replay_record() {
        let replays = CountingReplays::default();
        let resolver = JacquardResolver::new(CountingHttp::default(), Default::default());
        let service = Service {
            auth: ServiceAuthConfig::new(Did::new_owned(SERVICE).unwrap(), resolver)
                .with_replay_store(replays.clone()),
        };
        let (mut parts, ()) = Request::builder()
            .uri(format!("/xrpc/{READ}"))
            .header(
                header::AUTHORIZATION,
                format!("Bearer {}", token(SERVICE, READ, 1_100)),
            )
            .body(())
            .unwrap()
            .into_parts();
        let extracted = ExtractAnyServiceAuth::from_request_parts(&mut parts, &service).await;
        assert!(extracted.is_err(), "the issuer has no document");
        assert_eq!(replays.0.load(Ordering::SeqCst), 0);
    }
}
