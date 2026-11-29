use std::borrow::Cow;

use crate::Authenticated;
use knot_runtime::{Entropy, OsEntropy, PublicKeyBytes, SignatureScheme, Signer};
use knot_types::crypto::{KeyCodec, PublicKey as CryptoKey};
use knot_types::service_auth::{PublicKey as VerifyKey, ServiceAuthClaims};
use knot_types::{
    AccountDid, Did, DidService, KnotId, Nsid, RepoDid, ServiceDid, UnixSeconds, lowercase_hex,
};
use serde::Serialize;
use service_jwt::link;
use service_jwt::{Audience, CheckError, Checks, Malformed, MethodRule, Passed, Token};

pub(crate) const SERVICE_TOKEN_LIFETIME_SECS: i64 = 60;
const REPO_TOKEN_MAX_LIFETIME_SECS: i64 = 60;
const MAX_NONCE_BYTES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct JwtNonce(String);

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ServiceJwt(String);

impl std::fmt::Debug for ServiceJwt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ServiceJwt").finish_non_exhaustive()
    }
}

impl ServiceJwt {
    pub fn new(value: impl Into<String>) -> Result<Self, JwtError> {
        let value = value.into();
        let three_segments =
            value.split('.').count() == 3 && value.split('.').all(|segment| !segment.is_empty());
        match three_segments {
            true => Ok(Self(value)),
            false => Err(JwtError::NotAJwt),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ServiceJwt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl JwtNonce {
    pub fn from_entropy(bytes: [u8; 16]) -> Self {
        Self(lowercase_hex(&bytes))
    }

    pub fn new(value: impl Into<String>) -> Result<Self, JwtError> {
        let value = value.into();
        let len = value.len();
        (len <= MAX_NONCE_BYTES)
            .then_some(Self(value))
            .ok_or(JwtError::OversizedNonce { len })
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, thiserror::Error)]
pub enum JwtError {
    #[error("malformed token: {0}")]
    Parse(#[from] Malformed),
    #[error("token type {typ:?} isn't JWT")]
    UnexpectedType { typ: String },
    #[error("token isn't three dot-separated JWT segments")]
    NotAJwt,
    #[error("issuer {value:?} isn't valid account DID")]
    MalformedIssuer { value: String },
    #[error("Audience {value:?} isn't a repo DID.")]
    MalformedAudience { value: String },
    #[error("token has no jti, refusing write without replay protection")]
    MissingNonce,
    #[error("{len}-byte jti exceeds {MAX_NONCE_BYTES}-byte nonce limit")]
    OversizedNonce { len: usize },
    #[error("issuer key codec isn't a signing algorithm")]
    UnsupportedKeyCodec,
    #[error("issuer key isn't valid verifying key: {0}")]
    MalformedKey(String),
    #[error("signature doesn't verify against issuer key")]
    InvalidSignature,
    #[error("audience mismatch: token addressed {actual}, expected {expected}")]
    AudienceMismatch { expected: String, actual: String },
    #[error("token expired at {exp}, now {now}")]
    Expired { exp: UnixSeconds, now: UnixSeconds },
    #[error("token issued in future: iat {iat}, now {now}")]
    IssuedInFuture { iat: UnixSeconds, now: UnixSeconds },
    #[error("token lifetime is too long: iat {iat}, exp {exp}, limit {max}s")]
    LifetimeTooLong {
        exp: UnixSeconds,
        iat: UnixSeconds,
        max: i64,
    },
    #[error("token expires at {exp}, before its issue at {iat}")]
    ExpiresBeforeIssued { exp: UnixSeconds, iat: UnixSeconds },
    #[error("method binding mismatch: token bound to {actual:?}, expected {expected}")]
    MethodMismatch {
        expected: String,
        actual: Option<String>,
    },
}

struct SignerKey<'a>(&'a dyn Signer);

impl service_jwt::Sign for SignerKey<'_> {
    fn alg(&self) -> &'static str {
        match self.0.scheme() {
            SignatureScheme::Secp256k1 => "ES256K",
            SignatureScheme::P256 => "ES256",
        }
    }

    fn sign(&self, input: &[u8]) -> Vec<u8> {
        self.0.sign(input).as_bytes().to_vec()
    }
}

pub fn sign_jwt<T: Serialize>(signer: &dyn Signer, claims: &T) -> ServiceJwt {
    ServiceJwt(service_jwt::sign(&SignerKey(signer), "JWT", claims))
}

#[derive(Debug, Clone)]
pub struct LinkedRead {
    pub proof: Authenticated,
    pub repo: RepoDid,
    pub download: Option<String>,
}

pub fn mint_link(signer: &dyn Signer, link: &link::Link<'_>) -> String {
    link::mint(&SignerKey(signer), link)
}

pub fn verify_link(
    key: &PublicKeyBytes,
    scheme: SignatureScheme,
    pinned: &link::Pinned,
    knot: &KnotId,
    method: &Nsid,
    now: UnixSeconds,
) -> Option<LinkedRead> {
    let codec = match scheme {
        SignatureScheme::Secp256k1 => KeyCodec::Secp256k1,
        SignatureScheme::P256 => KeyCodec::P256,
    };
    let key = CryptoKey {
        codec,
        bytes: Cow::Owned(key.as_bytes().to_vec()),
    };
    let linked = link::verify(
        pinned,
        &verifying_key(&key).ok()?,
        knot.as_str(),
        method.as_str(),
        now.get(),
    )?;
    Some(LinkedRead {
        // `listens_as_indexer` is false because links have no did doc and only read one repo
        proof: Authenticated(AccountDid::new(&linked.sub).ok()?, now, false),
        repo: RepoDid::new(&linked.repo).ok()?,
        download: linked.download,
    })
}

pub fn mint_knot_token(
    signer: &dyn Signer,
    issuer: &KnotId,
    audience: &ServiceDid,
    method: &Nsid,
    nonce: JwtNonce,
    now_unix: UnixSeconds,
) -> ServiceJwt {
    let claims = ServiceAuthClaims {
        iss: Did::new_owned(issuer.as_str()).expect("knot DID parses as a DID"),
        aud: DidService::new_owned(audience.as_str()).expect("service DID parses as a DID"),
        exp: now_unix
            .saturating_add_secs(SERVICE_TOKEN_LIFETIME_SECS)
            .get(),
        iat: now_unix.get(),
        jti: Some(nonce.as_str().into()),
        lxm: Some(method.clone()),
    };
    sign_jwt(signer, &claims)
}
pub fn mint_service_jwt(
    signer: &dyn Signer,
    issuer: &KnotId,
    audience: &ServiceDid,
    method: &Nsid,
    now_unix: UnixSeconds,
) -> ServiceJwt {
    let mut entropy = [0u8; 16];
    OsEntropy.fill(&mut entropy);
    mint_knot_token(
        signer,
        issuer,
        audience,
        method,
        JwtNonce::from_entropy(entropy),
        now_unix,
    )
}

pub fn mint_repo_service_jwt(
    signer: &dyn Signer,
    repo: &RepoDid,
    audience: &ServiceDid,
    method: &Nsid,
    now_unix: UnixSeconds,
) -> ServiceJwt {
    let mut entropy = [0u8; 16];
    OsEntropy.fill(&mut entropy);
    let claims = ServiceAuthClaims {
        iss: Did::new_owned(repo.as_str()).expect("repo DID parses as a DID"),
        aud: DidService::new_owned(audience.as_str()).expect("service DID parses as a DID"),
        exp: now_unix
            .saturating_add_secs(SERVICE_TOKEN_LIFETIME_SECS)
            .get(),
        iat: now_unix.get(),
        jti: Some(JwtNonce::from_entropy(entropy).as_str().into()),
        lxm: Some(method.clone()),
    };
    sign_jwt(signer, &claims)
}

#[derive(Serialize)]
struct ControllerClaim<'a> {
    sub: &'a AccountDid,
}

#[derive(Serialize)]
struct RepoTokenClaims<'a> {
    iss: &'a RepoDid,
    aud: &'a DidService,
    exp: UnixSeconds,
    iat: UnixSeconds,
    jti: &'a str,
    lxm: &'a Nsid,
    act: ControllerClaim<'a>,
}

#[derive(Debug, thiserror::Error)]
pub enum MintExpiryError {
    #[error("Exp must be in the future.")]
    NotAfterMint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepoTokenExpiry(UnixSeconds);

impl RepoTokenExpiry {
    pub fn mint(exp: i64, now: UnixSeconds) -> Result<Self, MintExpiryError> {
        if exp <= now.get() {
            return Err(MintExpiryError::NotAfterMint);
        }
        let ceiling = now.saturating_add_secs(REPO_TOKEN_MAX_LIFETIME_SECS);
        Ok(Self(UnixSeconds::new(exp).min(ceiling)))
    }

    pub fn get(self) -> UnixSeconds {
        self.0
    }
}

pub struct RepoTokenRequest<'a> {
    pub repo: &'a RepoDid,
    pub audience: &'a DidService,
    pub method: &'a Nsid,
    pub nonce: &'a JwtNonce,
    pub controller: &'a AccountDid,
    pub now: UnixSeconds,
    pub expires_at: RepoTokenExpiry,
}

pub fn mint_repo_token(signer: &dyn Signer, request: RepoTokenRequest<'_>) -> ServiceJwt {
    let claims = RepoTokenClaims {
        iss: request.repo,
        aud: request.audience,
        exp: request.expires_at.get(),
        iat: request.now,
        jti: request.nonce.as_str(),
        lxm: request.method,
        act: ControllerClaim {
            sub: request.controller,
        },
    };
    sign_jwt(signer, &claims)
}

pub fn parse(token: &ServiceJwt) -> Result<Token, JwtError> {
    let parsed = Token::parse(token.as_str())?;
    let typ = parsed.header().typ.as_str();
    if !typ.eq_ignore_ascii_case("JWT") {
        return Err(JwtError::UnexpectedType {
            typ: typ.to_string(),
        });
    }
    Ok(parsed)
}

pub fn issuer(parsed: &Token) -> Result<AccountDid, JwtError> {
    let iss = parsed.unverified().iss.as_str();
    AccountDid::new(iss).map_err(|_| JwtError::MalformedIssuer {
        value: iss.to_string(),
    })
}

fn repo_audience(parsed: &Token) -> Result<RepoDid, JwtError> {
    let aud = parsed.unverified().aud.as_str();
    let did = aud.split_once('#').map_or(aud, |(did, _)| did).to_owned();
    RepoDid::new(&did).map_err(|_| JwtError::MalformedAudience { value: did })
}

pub fn token_audience(token: &ServiceJwt) -> Result<RepoDid, JwtError> {
    repo_audience(&parse(token)?)
}

pub fn token_method(token: &ServiceJwt) -> Result<Option<String>, JwtError> {
    Ok(parse(token)?.unverified().lxm.clone())
}

fn verifying_key(key: &CryptoKey<'_>) -> Result<VerifyKey, JwtError> {
    match key.codec {
        KeyCodec::Secp256k1 => VerifyKey::from_k256_bytes(&key.bytes)
            .map_err(|e| JwtError::MalformedKey(e.to_string())),
        KeyCodec::P256 => VerifyKey::from_p256_bytes(&key.bytes)
            .map_err(|e| JwtError::MalformedKey(e.to_string())),
        KeyCodec::Ed25519 | KeyCodec::Unknown(_) => Err(JwtError::UnsupportedKeyCodec),
    }
}

pub trait TokenAudience: Sync {
    fn as_str(&self) -> &str;
    fn canonicalizes(&self, claimed: &str) -> bool;
}

macro_rules! token_audience {
    ($($id:ty),+ $(,)?) => {
        $(impl TokenAudience for $id {
            fn as_str(&self) -> &str {
                <$id>::as_str(self)
            }

            fn canonicalizes(&self, claimed: &str) -> bool {
                <$id>::new(claimed).is_ok_and(|aud| <$id>::as_str(&aud) == <$id>::as_str(self))
            }
        })+
    };
}

token_audience!(KnotId, ServiceDid, RepoDid);

pub fn check_claims<'t>(
    parsed: &'t Token,
    audience: &impl TokenAudience,
    method: &Nsid,
    now_unix: UnixSeconds,
) -> Result<Passed<'t>, JwtError> {
    let addressed = |claimed: &str| {
        DidService::<String>::new_owned(claimed)
            .is_ok_and(|aud| audience.canonicalizes(aud.audience().as_str()))
    };
    Checks::new(
        Audience::Matches(&addressed),
        MethodRule::Is(method.as_str()),
    )
    .check(parsed, now_unix.get())
    .map_err(|error| match error {
        CheckError::UnexpectedType { typ } => JwtError::UnexpectedType { typ },
        CheckError::AudienceMismatch { actual, .. } => JwtError::AudienceMismatch {
            expected: audience.as_str().to_string(),
            actual,
        },
        CheckError::Expired { exp, now } => JwtError::Expired {
            exp: UnixSeconds::new(exp),
            now: UnixSeconds::new(now),
        },
        CheckError::IssuedInFuture { iat, now } => JwtError::IssuedInFuture {
            iat: UnixSeconds::new(iat),
            now: UnixSeconds::new(now),
        },
        CheckError::ExpiresBeforeIssued { exp, iat } => JwtError::ExpiresBeforeIssued {
            exp: UnixSeconds::new(exp),
            iat: UnixSeconds::new(iat),
        },
        CheckError::LifetimeTooLong { exp, iat, max } => JwtError::LifetimeTooLong {
            exp: UnixSeconds::new(exp),
            iat: UnixSeconds::new(iat),
            max: i64::try_from(max).unwrap_or(i64::MAX),
        },
        CheckError::MethodMismatch { actual, .. } => JwtError::MethodMismatch {
            expected: method.as_str().to_string(),
            actual,
        },
        CheckError::ServiceMismatch { actual, .. } => JwtError::AudienceMismatch {
            expected: audience.as_str().to_string(),
            actual,
        },
        CheckError::MissingJti => JwtError::MissingNonce,
        CheckError::Bound { .. } => JwtError::Parse(Malformed::Claim("bound")),
    })
}

pub(crate) fn nonce(parsed: &Token) -> Result<JwtNonce, JwtError> {
    let jti = parsed
        .unverified()
        .jti
        .as_deref()
        .ok_or(JwtError::MissingNonce)?;
    JwtNonce::new(jti)
}

pub fn verify_signature(parsed: &Token, issuer_key: &CryptoKey<'_>) -> Result<(), JwtError> {
    let key = verifying_key(issuer_key)?;
    parsed
        .verify(&key)
        .map(drop)
        .map_err(|_| JwtError::InvalidSignature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::mint as mint_claims;
    use crate::test_support::*;
    use std::borrow::Cow;

    fn claims(iss: &str, aud: &str, exp: UnixSeconds, lxm: &str) -> serde_json::Value {
        serde_json::json!({
            "iss": iss,
            "aud": aud,
            "exp": exp.get(),
            "iat": exp.saturating_sub_secs(60).get(),
            "lxm": lxm,
        })
    }

    #[test]
    fn a_well_formed_token_authenticates_its_issuer() {
        let signing = signer(1);
        let public = k256_public(&signing);
        let token = mint_claims(
            &signing,
            &claims(SQUID, KNOT, UnixSeconds::new(1_000), METHOD),
        );
        let parsed = parse(&token).unwrap();
        check_claims(
            &parsed,
            &knot_did(KNOT),
            &member_method(),
            UnixSeconds::new(900),
        )
        .unwrap();
        verify_signature(&parsed, &public).unwrap();
        assert_eq!(issuer(&parsed).unwrap(), AccountDid::new(SQUID).unwrap());
    }

    #[test]
    fn a_repository_audience_takes_the_same_service_reference_as_the_knot() {
        let signing = signer(1);
        let repo = RepoDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap();
        let checked = |aud: &str| {
            let token = mint_claims(
                &signing,
                &claims(SQUID, aud, UnixSeconds::new(1_000), METHOD),
            );
            check_claims(
                &parse(&token).unwrap(),
                &repo,
                &member_method(),
                UnixSeconds::new(900),
            )
            .map(drop)
        };

        checked(repo.as_str()).unwrap();
        checked(&format!("{}#tangled_knot", repo.as_str())).unwrap();
        assert!(
            matches!(
                checked("did:plc:qxx2hmw5gv6ghjvcxl63q5d3#tangled_knot"),
                Err(JwtError::AudienceMismatch { .. })
            ),
            "a fragment let another DID pass as this repository"
        );
    }

    struct ClaimsCase {
        name: &'static str,
        claims: fn() -> serde_json::Value,
        now: i64,
        expect: fn(&Result<(), JwtError>) -> bool,
    }

    const CLAIMS_CASES: &[ClaimsCase] = &[
        ClaimsCase {
            name: "expired past the skew window",
            claims: || serde_json::json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 1_100,
            expect: |r| {
                matches!(r, Err(JwtError::Expired { exp, now })
                if *exp == UnixSeconds::new(1_000) && *now == UnixSeconds::new(1_100))
            },
        },
        ClaimsCase {
            name: "within the skew window past exp",
            claims: || serde_json::json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 1_030,
            expect: |r| r.is_ok(),
        },
        ClaimsCase {
            name: "at the last second of the skew window",
            claims: || serde_json::json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 1_059,
            expect: |r| r.is_ok(),
        },
        ClaimsCase {
            name: "dead the second its skew runs out",
            claims: || serde_json::json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 1_060,
            expect: |r| matches!(r, Err(JwtError::Expired { .. })),
        },
        ClaimsCase {
            name: "addressed to another knot",
            claims: || serde_json::json!({ "iss": SQUID, "aud": "did:web:oyster.cafe", "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 900,
            expect: |r| matches!(r, Err(JwtError::AudienceMismatch { .. })),
        },
        ClaimsCase {
            name: "bound to another method",
            claims: || serde_json::json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940, "lxm": "org.tangled.repo.deleteRepo" }),
            now: 900,
            expect: |r| matches!(r, Err(JwtError::MethodMismatch { .. })),
        },
        ClaimsCase {
            name: "has no method binding",
            claims: || serde_json::json!({ "iss": SQUID, "aud": KNOT, "exp": 1_000, "iat": 940 }),
            now: 900,
            expect: |r| matches!(r, Err(JwtError::MethodMismatch { actual: None, .. })),
        },
        ClaimsCase {
            name: "issued in the future",
            claims: || serde_json::json!({ "iss": SQUID, "aud": KNOT, "exp": 2_001, "iat": 2_000, "lxm": METHOD }),
            now: 900,
            expect: |r| {
                matches!(r, Err(JwtError::IssuedInFuture { iat, now })
                if *iat == UnixSeconds::new(2_000) && *now == UnixSeconds::new(900))
            },
        },
        ClaimsCase {
            name: "lifetime exceeds the limit",
            claims: || serde_json::json!({ "iss": SQUID, "aud": KNOT, "exp": 1_400, "iat": 1_000, "lxm": METHOD }),
            now: 1_000,
            expect: |r| {
                matches!(r, Err(JwtError::LifetimeTooLong { exp, iat, max })
                if *exp == UnixSeconds::new(1_400) && *iat == UnixSeconds::new(1_000) && *max == 300)
            },
        },
        ClaimsCase {
            name: "expires before it was issued",
            claims: || serde_json::json!({ "iss": SQUID, "aud": KNOT, "exp": 1_040, "iat": 1_050, "lxm": METHOD }),
            now: 1_000,
            expect: |r| {
                matches!(r, Err(JwtError::ExpiresBeforeIssued { exp, iat })
                if *exp == UnixSeconds::new(1_040) && *iat == UnixSeconds::new(1_050))
            },
        },
        ClaimsCase {
            name: "audience in a different case still matches",
            claims: || serde_json::json!({ "iss": SQUID, "aud": "did:web:NEL.PET", "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 900,
            expect: |r| r.is_ok(),
        },
        ClaimsCase {
            name: "a service reference matches on the DID alone",
            claims: || serde_json::json!({ "iss": SQUID, "aud": "did:web:nel.pet#tangled_knot", "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 900,
            expect: |r| r.is_ok(),
        },
        ClaimsCase {
            name: "a fragment on another knot's DID",
            claims: || serde_json::json!({ "iss": SQUID, "aud": "did:web:oyster.cafe#tangled_knot", "exp": 1_000, "iat": 940, "lxm": METHOD }),
            now: 900,
            expect: |r| matches!(r, Err(JwtError::AudienceMismatch { .. })),
        },
    ];

    #[test]
    fn check_claims_enforces_the_audience_window_and_method_binding() {
        let signing = signer(1);
        CLAIMS_CASES.iter().for_each(|case| {
            let token = mint_claims(&signing, &(case.claims)());
            let parsed = parse(&token).unwrap();
            let result = check_claims(
                &parsed,
                &knot_did(KNOT),
                &member_method(),
                UnixSeconds::new(case.now),
            )
            .map(drop);
            assert!(
                (case.expect)(&result),
                "case {:?} got {result:?}",
                case.name
            );
        });
    }

    #[test]
    fn nonce_extraction_enforces_presence_and_limit() {
        let signing = signer(1);
        let with = |jti: Option<String>| {
            let mut body = claims(SQUID, KNOT, UnixSeconds::new(1_000), METHOD);
            if let Some(jti) = jti {
                body["jti"] = serde_json::json!(jti);
            }
            parse(&mint_claims(&signing, &body)).unwrap()
        };

        assert!(matches!(nonce(&with(None)), Err(JwtError::MissingNonce)));
        assert_eq!(
            nonce(&with(Some("nonce-1".to_string()))).unwrap().as_str(),
            "nonce-1"
        );
        assert!(matches!(
            nonce(&with(Some("n".repeat(MAX_NONCE_BYTES + 1)))),
            Err(JwtError::OversizedNonce { len }) if len == MAX_NONCE_BYTES + 1
        ));
        assert!(nonce(&with(Some("n".repeat(MAX_NONCE_BYTES)))).is_ok());
    }

    #[test]
    fn a_minted_token_round_trips_through_the_verify_half_and_honors_its_lifetime() {
        let key = runtime_signer(8);
        let knot_issuer = knot_did(KNOT);
        let audience = ServiceDid::new("did:web:pds.oyster.cafe").unwrap();
        let bound = Nsid::new_owned("com.atproto.repo.putRecord").unwrap();
        let token = super::mint_knot_token(
            &key,
            &knot_issuer,
            &audience,
            &bound,
            JwtNonce::new("nonce-minted").unwrap(),
            UnixSeconds::new(1_000),
        );
        let parsed = parse(&token).unwrap();

        assert_eq!(parsed.unverified().iat, 1_000);
        assert_eq!(parsed.unverified().exp, 1_000 + SERVICE_TOKEN_LIFETIME_SECS);
        assert_eq!(
            parsed.unverified().aud.as_str(),
            audience.as_str(),
            "the reference PDS compares its configured DID byte for byte, so a fragment would 401"
        );
        check_claims(&parsed, &audience, &bound, UnixSeconds::new(1_005)).unwrap();
        assert_eq!(nonce(&parsed).unwrap().as_str(), "nonce-minted");
        assert_eq!(issuer(&parsed).unwrap(), AccountDid::new(KNOT).unwrap());

        let public = CryptoKey {
            codec: KeyCodec::Secp256k1,
            bytes: Cow::Owned(knot_runtime::Signer::public_key(&key).as_bytes().to_vec()),
        };
        verify_signature(&parsed, &public).unwrap();

        let stranger = k256_public(&signer(4));
        assert!(matches!(
            verify_signature(&parsed, &stranger).unwrap_err(),
            JwtError::InvalidSignature
        ));
    }

    #[test]
    fn a_jwt_nonce_preserves_its_string_and_compares_by_value() {
        let nonce = JwtNonce::new("nonce-value").unwrap();
        assert_eq!(nonce.as_str(), "nonce-value");
        assert_eq!(nonce, JwtNonce::new("nonce-value".to_string()).unwrap());
        assert_ne!(nonce, JwtNonce::new("other").unwrap());
    }

    #[test]
    fn repo_token_expiry_should_be_bounded_to_given_mint() {
        let now = UnixSeconds::new(1_000);
        assert_eq!(
            RepoTokenExpiry::mint(1_060, now).unwrap().get(),
            UnixSeconds::new(1_060)
        );
        assert_eq!(
            RepoTokenExpiry::mint(1_001, now).unwrap().get(),
            UnixSeconds::new(1_001)
        );
        assert!(matches!(
            RepoTokenExpiry::mint(1_000, now),
            Err(MintExpiryError::NotAfterMint)
        ));
        assert!(matches!(
            RepoTokenExpiry::mint(999, now),
            Err(MintExpiryError::NotAfterMint)
        ));
        assert_eq!(
            RepoTokenExpiry::mint(1_061, now).unwrap().get(),
            UnixSeconds::new(1_060)
        );
    }

    #[test]
    fn entropy_ought_to_mint_hex_nonce_without_revalidating() {
        let mut bytes = [0u8; 16];
        bytes[0] = 0xde;
        bytes[15] = 0xff;
        assert_eq!(
            JwtNonce::from_entropy(bytes).as_str(),
            "de0000000000000000000000000000ff"
        );
    }

    #[test]
    fn an_ed25519_issuer_key_is_unsupported() {
        let signing = signer(1);
        let token = mint_claims(
            &signing,
            &claims(SQUID, KNOT, UnixSeconds::new(1_000), METHOD),
        );
        let parsed = parse(&token).unwrap();
        let ed = CryptoKey {
            codec: KeyCodec::Ed25519,
            bytes: Cow::Owned(vec![0u8; 32]),
        };
        let error = verify_signature(&parsed, &ed).unwrap_err();
        assert!(matches!(error, JwtError::UnsupportedKeyCodec));
    }
}
