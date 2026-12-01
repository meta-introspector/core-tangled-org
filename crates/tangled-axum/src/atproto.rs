use std::future::Future;

use axum::extract::{FromRequestParts, MatchedPath};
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

    /// `route` is the matched xrpc method, for binding the token's lxm before the issuer resolves
    fn verify_claims(
        &self,
        token: &Token,
        route: Option<&str>,
    ) -> impl Future<Output = Result<Verified<'_>, AuthError>> + Send;

    /// resolves the issuer's key for every token unless the service keeps its keys
    fn verify_signature(
        &self,
        token: &Token,
        iss: &Did,
    ) -> impl Future<Output = Result<(), AuthError>> + Send {
        async move {
            let key = resolve_signing_key(self.resolver(), iss).await?;
            token
                .verify(&key)
                .map(drop)
                .map_err(|_| AuthError::InvalidSignature)
        }
    }
}

/// Proof that claims passed a [`ClaimsPolicy`]. the replay check waits for [`Verified::record`]
/// because a forged token mustn't fill the replay store
#[must_use = "the jti is only remembered once `record` runs"]
pub struct Verified<'a> {
    replay: Option<(&'a dyn ReplayStore, ReplayKey, i64)>,
}

impl Verified<'_> {
    /// call once the signature is good
    pub async fn record(self) -> Result<(), AuthError> {
        if let Some((store, key, retain_until)) = self.replay {
            store.check_and_insert(key, retain_until).await?;
        }
        Ok(())
    }
}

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
    ) -> Result<Verified<'a>, AuthError> {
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

        let replay = match (self.replay, passed.jti) {
            (Some(store), Some(jti)) => {
                let claims = token.unverified();
                let key = ReplayKey::new(
                    Did::new_owned(&claims.iss).map_err(|_| Malformed::Claim("iss"))?,
                    DidService::new_owned(&claims.aud).map_err(|_| Malformed::Claim("aud"))?,
                    jti,
                );
                Some((store, key, passed.retain_until))
            }
            _ => None,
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

pub fn transient_identity_error(error: &IdentityError) -> bool {
    match error.kind() {
        IdentityErrorKind::Timeout | IdentityErrorKind::Transport(_) => true,
        IdentityErrorKind::HttpStatus(status) => {
            *status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
        }
        _ => false,
    }
}

// jacquard panics building the request for a did:web host with an encoded port, so any
// percent-encoded host is refused, even where the uri would parse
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
    if rest.contains('%') {
        return false;
    }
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

/// [`jacquard_axum::service_auth::ExtractServiceAuth`] with the claims policy and the
/// issuer's key delegated to the state, plus the raw token.
pub struct ExtractAnyServiceAuth(pub Token);

impl<S: AtprotoService> FromRequestParts<S> for ExtractAnyServiceAuth {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let (token, iss, route) = bearer(parts)?;
        let verified = state.verify_claims(&token, route).await?;
        state.verify_signature(&token, &iss).await?;
        verified.record().await?;
        Ok(Self(token))
    }
}

pub struct ExtractServiceAuthDocument(pub Token, pub DidDocument);

impl<S: AtprotoService> FromRequestParts<S> for ExtractServiceAuthDocument {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let (token, iss, route) = bearer(parts)?;
        let verified = state.verify_claims(&token, route).await?;

        let document = resolve_issuer_document(state.resolver(), &iss).await?;
        let signing_key = signing_key_of(&document, &iss)?;
        token
            .verify(&signing_key)
            .map_err(|_| AuthError::InvalidSignature)?;
        verified.record().await?;

        Ok(Self(token, document))
    }
}

/// the token, its issuer and the matched xrpc method
fn bearer(parts: &Parts) -> Result<(Token, Did, Option<&str>), AuthError> {
    let token = service_jwt::bearer_of(&parts.headers)
        .ok_or(AuthError::MissingHeader)?
        .map_err(|malformed| match malformed {
            Malformed::Scheme => AuthError::InvalidHeader,
            malformed => malformed.into(),
        })?;
    let iss = Did::new_owned(&token.unverified().iss).map_err(|_| Malformed::Claim("iss"))?;
    let route = parts.extensions.get::<MatchedPath>().map(|path| {
        path.as_str()
            .strip_prefix("/xrpc/")
            .unwrap_or(path.as_str())
    });
    Ok((token, iss, route))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::http::{Request, Response};
    use jacquard_axum::service_auth::InMemoryReplayStore;
    use jacquard_identity::JacquardResolver;
    use k256::ecdsa::SigningKey;
    use service_jwt::{Bound, Claims, mint};

    use super::*;

    const SERVICE: &str = "did:web:service.example";

    const READ: &str = "com.example.read";

    fn token(aud: &str, lxm: Option<&str>, exp: u64) -> Token {
        issued(aud, lxm, exp.saturating_sub(60), exp)
    }

    fn issued(aud: &str, lxm: Option<&str>, iat: u64, exp: u64) -> Token {
        issued_by("did:web:caller.example", aud, lxm, iat, exp)
    }

    fn issued_by(iss: &str, aud: &str, lxm: Option<&str>, iat: u64, exp: u64) -> Token {
        let key = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let claims = Claims {
            iss,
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
        let check = || async { policy.check(&token, Method::Any, now).await?.record().await };
        assert!(check().await.is_ok());
        assert!(matches!(
            check().await,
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
            token: &Token,
            _route: Option<&str>,
        ) -> Result<Verified<'_>, AuthError> {
            ClaimsPolicy::from(&self.auth)
                .check(token, Method::Is(READ), now(1_000))
                .await
        }
    }

    fn service(http: CountingHttp) -> Service {
        let resolver = JacquardResolver::new(http, Default::default());
        Service {
            auth: ServiceAuthConfig::new(Did::new_owned(SERVICE).unwrap(), resolver),
        }
    }

    async fn extract(service: &Service, token: &Token) -> Result<ExtractAnyServiceAuth, AuthError> {
        let (mut parts, ()) = Request::builder()
            .uri(format!("/xrpc/{READ}"))
            .header(header::AUTHORIZATION, format!("Bearer {}", token.raw()))
            .body(())
            .unwrap()
            .into_parts();
        ExtractAnyServiceAuth::from_request_parts(&mut parts, service).await
    }

    async fn fetches_for(token: &Token) -> usize {
        let http = CountingHttp::default();
        let extracted = extract(&service(http.clone()), token).await;
        assert!(extracted.is_err(), "the issuer has no document");
        http.0.load(Ordering::SeqCst)
    }

    #[tokio::test]
    async fn a_token_with_good_claims_resolves_its_issuer() {
        assert_eq!(fetches_for(&token(SERVICE, Some(READ), 1_100)).await, 1);
    }

    #[tokio::test]
    async fn a_token_for_another_audience_never_reaches_the_resolver() {
        let other = token("did:web:other.example", Some(READ), 1_100);
        assert_eq!(fetches_for(&other).await, 0);
    }

    #[tokio::test]
    async fn an_expired_token_never_reaches_the_resolver() {
        assert_eq!(fetches_for(&issued(SERVICE, Some(READ), 840, 900)).await, 0);
    }

    #[tokio::test]
    async fn a_token_for_another_method_never_reaches_the_resolver() {
        let write = token(SERVICE, Some("com.example.write"), 1_100);
        assert_eq!(fetches_for(&write).await, 0);
    }

    #[tokio::test]
    async fn a_percent_encoded_did_web_issuer_is_refused() {
        let encoded = issued_by(
            "did:web:127.0.0.1%3A6060",
            SERVICE,
            Some(READ),
            1_000,
            1_100,
        );
        assert_eq!(fetches_for(&encoded).await, 0);
    }

    #[derive(Clone, Default)]
    struct CountingReplays(Arc<AtomicUsize>);

    impl ReplayStore for CountingReplays {
        fn check_and_insert(
            &self,
            _key: ReplayKey,
            _expires_at: i64,
        ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), ReplayStoreError>> + Send + '_>>
        {
            self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
    }

    // the store is bounded and forged jtis would push out real ones
    #[tokio::test]
    async fn a_token_whose_issuer_never_resolves_leaves_no_replay_record() {
        let replays = CountingReplays::default();
        let mut service = service(CountingHttp::default());
        service.auth = service.auth.with_replay_store(replays.clone());
        let extracted = extract(&service, &token(SERVICE, Some(READ), 1_100)).await;
        assert!(extracted.is_err(), "the issuer has no document");
        assert_eq!(replays.0.load(Ordering::SeqCst), 0);
    }
}
