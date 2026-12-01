use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jacquard_common::service_auth::PublicKey;
use k256::ecdsa::SigningKey;
use k256::ecdsa::signature::Verifier as _;
use serde_json::{Map, Value};

pub const MAX_TOKEN_BYTES: usize = 8192;

const SECP256K1_PRIVATE: [u8; 2] = [0x81, 0x26];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Malformed {
    #[error("token is over {MAX_TOKEN_BYTES} bytes")]
    TooLong,
    #[error("token isn't three non-empty dot-separated segments")]
    Segments,
    #[error("token is given more than once")]
    Repeated,
    #[error("authorization isn't a bearer token")]
    Scheme,
    #[error("token segment isn't unpadded base64url")]
    Base64,
    #[error("token segment isn't a json object")]
    Json,
    #[error("token header has no string {0}")]
    Header(&'static str),
    #[error("token claim {0} is missing or the wrong type")]
    Claim(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("signature doesn't verify against the key")]
pub struct BadSignature;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error("isn't multibase base58btc")]
    NotMultibase,
    #[error("isn't a secp256k1 private key")]
    NotSecp256k1,
    #[error("isn't a valid key: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub alg: String,
    pub typ: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standard {
    pub iss: String,
    pub aud: String,
    pub sub: Option<String>,
    pub lxm: Option<String>,
    pub jti: Option<String>,
    pub iat: i64,
    pub exp: i64,
}

#[derive(Debug, Clone)]
pub struct Token {
    header: Header,
    claims: Standard,
    extra: Map<String, Value>,
    raw: String,
    signature: Vec<u8>,
}

impl Token {
    pub fn parse(raw: &str) -> Result<Self, Malformed> {
        if raw.len() > MAX_TOKEN_BYTES {
            return Err(Malformed::TooLong);
        }
        let (input, signature) = raw.rsplit_once('.').ok_or(Malformed::Segments)?;
        let (header, payload) = input.split_once('.').ok_or(Malformed::Segments)?;
        if [header, payload, signature]
            .iter()
            .any(|segment| segment.is_empty() || segment.contains('.'))
        {
            return Err(Malformed::Segments);
        }
        let header = object(header)?;
        let mut payload = object(payload)?;
        let signature = URL_SAFE_NO_PAD
            .decode(signature)
            .map_err(|_| Malformed::Base64)?;
        Ok(Self {
            header: Header {
                alg: text(&header, "alg").ok_or(Malformed::Header("alg"))?,
                typ: text(&header, "typ").ok_or(Malformed::Header("typ"))?,
            },
            claims: Standard {
                iss: take_text(&mut payload, "iss")?.ok_or(Malformed::Claim("iss"))?,
                aud: take_text(&mut payload, "aud")?.ok_or(Malformed::Claim("aud"))?,
                sub: take_text(&mut payload, "sub")?,
                lxm: take_text(&mut payload, "lxm")?,
                jti: take_text(&mut payload, "jti")?,
                iat: take_int(&mut payload, "iat")?,
                exp: take_int(&mut payload, "exp")?,
            },
            extra: payload,
            raw: raw.to_owned(),
            signature,
        })
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    fn signing_input(&self) -> &str {
        self.raw.rsplit_once('.').map_or("", |(input, _)| input)
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn unverified(&self) -> &Standard {
        &self.claims
    }

    pub fn bound(&self, name: &str) -> Option<&Value> {
        self.extra.get(name)
    }

    pub fn verify(&self, key: &PublicKey) -> Result<Verified<'_>, BadSignature> {
        let input = self.signing_input().as_bytes();
        let good = match (self.header.alg.as_str(), key) {
            ("ES256K", PublicKey::K256(key)) => {
                let signature = k256::ecdsa::Signature::from_slice(&self.signature);
                signature.is_ok_and(|signature| key.verify(input, &signature).is_ok())
            }
            ("ES256", PublicKey::P256(key)) => {
                let signature = p256::ecdsa::Signature::from_slice(&self.signature);
                signature.is_ok_and(|signature| key.verify(input, &signature).is_ok())
            }
            _ => false,
        };
        good.then_some(Verified(self)).ok_or(BadSignature)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Verified<'t>(&'t Token);

impl<'t> Verified<'t> {
    pub fn iss(&self) -> &'t str {
        &self.0.claims.iss
    }

    pub fn sub(&self) -> Option<&'t str> {
        self.0.claims.sub.as_deref()
    }

    pub fn bound(&self, name: &str) -> Option<&'t Value> {
        self.0.bound(name)
    }

    pub fn token(&self) -> &'t Token {
        self.0
    }
}

pub fn key_from_multibase(encoded: &str) -> Result<SigningKey, KeyError> {
    let bytes = encoded
        .strip_prefix('z')
        .and_then(|b58| bs58::decode(b58).into_vec().ok())
        .ok_or(KeyError::NotMultibase)?;
    let raw = bytes
        .strip_prefix(&SECP256K1_PRIVATE)
        .ok_or(KeyError::NotSecp256k1)?;
    SigningKey::from_slice(raw).map_err(|e| KeyError::Invalid(e.to_string()))
}

/// `Value::Object` keeps the last duplicate key, while jacquard's `parse_jwt` rejects duplicates
fn object(segment: &str) -> Result<Map<String, Value>, Malformed> {
    let bytes = URL_SAFE_NO_PAD
        .decode(segment)
        .map_err(|_| Malformed::Base64)?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(Malformed::Json),
    }
}

fn text(map: &Map<String, Value>, name: &str) -> Option<String> {
    map.get(name)?.as_str().map(str::to_owned)
}

fn take_text(
    map: &mut Map<String, Value>,
    name: &'static str,
) -> Result<Option<String>, Malformed> {
    match map.remove(name) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(Malformed::Claim(name)),
    }
}

fn take_int(map: &mut Map<String, Value>, name: &'static str) -> Result<i64, Malformed> {
    map.remove(name)
        .and_then(|value| value.as_i64())
        .ok_or(Malformed::Claim(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bound, Claims, mint, sign};
    use k256::ecdsa::SigningKey;
    use serde_json::json;

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_slice(&[seed; 32]).unwrap()
    }

    fn public(key: &SigningKey) -> PublicKey {
        PublicKey::from_k256_bytes(key.verifying_key().to_encoded_point(true).as_bytes()).unwrap()
    }

    fn claims() -> Claims<'static> {
        Claims {
            iss: "did:web:mirror",
            aud: "did:web:knot",
            sub: Some("did:plc:nel"),
            lxm: Some("org.tangled.git.getArchive"),
            iat: 1_000,
            exp: 1_060,
            jti: Some("abc"),
        }
    }

    fn minted() -> String {
        let bound =
            Bound::new([("repos", json!(["did:plc:reef"])), ("ref", json!("main"))]).unwrap();
        mint(&key(7), &claims(), &bound)
    }

    fn encode(value: &Value) -> String {
        URL_SAFE_NO_PAD.encode(value.to_string())
    }

    fn token_of(header: Value, payload: Value) -> String {
        format!(
            "{}.{}.{}",
            encode(&header),
            encode(&payload),
            URL_SAFE_NO_PAD.encode([1u8; 64])
        )
    }

    fn standard() -> Value {
        json!({ "iss": "did:web:mirror", "aud": "did:web:knot", "iat": 1, "exp": 2 })
    }

    fn jwt() -> Value {
        json!({ "alg": "ES256K", "typ": "JWT" })
    }

    #[test]
    fn a_parsed_token_gives_back_what_it_was_given() {
        let raw = minted();
        assert_eq!(Token::parse(&raw).unwrap().raw(), raw);
    }

    #[test]
    fn extra_claims_survive_a_parse() {
        let token = Token::parse(&minted()).unwrap();
        assert_eq!(token.header().alg, "ES256K");
        assert_eq!(token.header().typ, "JWT");
        let standard = token.unverified();
        assert_eq!(standard.iss, "did:web:mirror");
        assert_eq!(standard.aud, "did:web:knot");
        assert_eq!(standard.sub.as_deref(), Some("did:plc:nel"));
        assert_eq!(standard.lxm.as_deref(), Some("org.tangled.git.getArchive"));
        assert_eq!(standard.jti.as_deref(), Some("abc"));
        assert_eq!((standard.iat, standard.exp), (1_000, 1_060));
        assert_eq!(token.bound("repos"), Some(&json!(["did:plc:reef"])));
        assert_eq!(token.bound("ref"), Some(&json!("main")));
        assert_eq!(token.bound("nope"), None);
        assert_eq!(
            token.bound("iss"),
            None,
            "a standard claim isn't a bound one"
        );
    }

    #[test]
    fn the_right_key_verifies_and_hands_out_the_issuer() {
        let token = Token::parse(&minted()).unwrap();
        let verified = token.verify(&public(&key(7))).unwrap();
        assert_eq!(verified.iss(), "did:web:mirror");
        assert_eq!(verified.sub(), Some("did:plc:nel"));
        assert_eq!(verified.bound("ref"), Some(&json!("main")));
    }

    #[test]
    fn another_key_doesnt_verify() {
        let token = Token::parse(&minted()).unwrap();
        assert!(token.verify(&public(&key(8))).is_err());
    }

    #[test]
    fn a_changed_payload_doesnt_verify() {
        let raw = minted();
        let (header, rest) = raw.split_once('.').unwrap();
        let (payload, signature) = rest.split_once('.').unwrap();
        let mut payload: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap();
        payload["exp"] = json!(9_999_999_999u64);
        let forged = format!("{header}.{}.{signature}", encode(&payload));
        let token = Token::parse(&forged).unwrap();
        assert!(token.verify(&public(&key(7))).is_err());
    }

    #[test]
    fn a_flipped_signature_byte_doesnt_verify() {
        let raw = minted();
        let (input, signature) = raw.rsplit_once('.').unwrap();
        let mut bytes = URL_SAFE_NO_PAD.decode(signature).unwrap();
        bytes[10] ^= 1;
        let forged = format!("{input}.{}", URL_SAFE_NO_PAD.encode(bytes));
        assert!(
            Token::parse(&forged)
                .unwrap()
                .verify(&public(&key(7)))
                .is_err()
        );
    }

    #[test]
    fn an_algorithm_the_key_doesnt_sign_with_doesnt_verify() {
        let raw = sign(&key(7), "JWT", &standard());
        let (_, rest) = raw.split_once('.').unwrap();
        let relabelled = format!(
            "{}.{rest}",
            encode(&json!({ "alg": "ES256", "typ": "JWT" }))
        );
        assert!(
            Token::parse(&relabelled)
                .unwrap()
                .verify(&public(&key(7)))
                .is_err()
        );
    }

    #[test]
    fn what_isnt_a_token_is_malformed() {
        let good = minted();
        let (input, _) = good.rsplit_once('.').unwrap();
        let cases: Vec<(&str, String)> = vec![
            ("empty", String::new()),
            ("two segments", input.to_owned()),
            ("four segments", format!("{good}.x")),
            ("empty signature", format!("{input}.")),
            ("not base64", format!("{input}.!!")),
            ("padded", format!("{good}=")),
            ("array header", token_of(json!([]), standard())),
            ("no alg", token_of(json!({ "typ": "JWT" }), standard())),
            ("no typ", token_of(json!({ "alg": "ES256K" }), standard())),
            (
                "numeric typ",
                token_of(json!({ "alg": "ES256K", "typ": 1 }), standard()),
            ),
            ("array payload", token_of(jwt(), json!([]))),
            (
                "no iss",
                token_of(jwt(), json!({ "aud": "a", "iat": 1, "exp": 2 })),
            ),
            (
                "no aud",
                token_of(jwt(), json!({ "iss": "a", "iat": 1, "exp": 2 })),
            ),
            (
                "no exp",
                token_of(jwt(), json!({ "iss": "a", "aud": "a", "iat": 1 })),
            ),
            (
                "no iat",
                token_of(jwt(), json!({ "iss": "a", "aud": "a", "exp": 2 })),
            ),
            (
                "fractional exp",
                token_of(
                    jwt(),
                    json!({ "iss": "a", "aud": "a", "iat": 1, "exp": 2.5 }),
                ),
            ),
            (
                "string exp",
                token_of(
                    jwt(),
                    json!({ "iss": "a", "aud": "a", "iat": 1, "exp": "2" }),
                ),
            ),
            (
                "numeric sub",
                token_of(
                    jwt(),
                    json!({ "iss": "a", "aud": "a", "iat": 1, "exp": 2, "sub": 1 }),
                ),
            ),
            (
                "numeric lxm",
                token_of(
                    jwt(),
                    json!({ "iss": "a", "aud": "a", "iat": 1, "exp": 2, "lxm": 1 }),
                ),
            ),
            (
                "numeric jti",
                token_of(
                    jwt(),
                    json!({ "iss": "a", "aud": "a", "iat": 1, "exp": 2, "jti": 1 }),
                ),
            ),
            (
                "too long",
                format!("{}.{}.{}", "a".repeat(MAX_TOKEN_BYTES), "b", "c"),
            ),
        ];
        for (name, raw) in cases {
            assert!(Token::parse(&raw).is_err(), "{name} parsed");
        }
        assert!(Token::parse(&token_of(jwt(), standard())).is_ok());
    }

    #[test]
    fn a_null_standard_claim_is_malformed_not_absent() {
        let payload = json!({ "iss": "a", "aud": "a", "iat": 1, "exp": 2, "lxm": null });
        assert!(Token::parse(&token_of(jwt(), payload)).is_err());
    }

    #[test]
    fn a_key_in_the_atproto_multibase_form_signs_like_the_raw_one() {
        let encoded = "z3vLUUKjdAhodVaF89QsXdcJEmHphtygq6qbufvrBuf6CXzW";
        assert_eq!(
            key_from_multibase(encoded).unwrap().to_bytes(),
            key(7).to_bytes()
        );
    }

    #[test]
    fn a_key_that_isnt_a_multibase_secp256k1_private_key_is_refused() {
        let cases = [
            (
                "no multibase prefix",
                "3vLUUKjdAhodVaF89QsXdcJEmHphtygq6qbufvrBuf6CXzW",
            ),
            ("not base58", "z0OIl"),
            (
                "a public key",
                "z6DtNGBqBis528whyToep8ZwjBwEh8KqrfcsjeR3C3NHvUyc",
            ),
            ("empty", "z"),
        ];
        for (name, encoded) in cases {
            assert!(key_from_multibase(encoded).is_err(), "{name} was taken");
        }
    }
}
