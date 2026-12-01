use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use k256::ecdsa::{Signature, SigningKey};
use serde::Serialize;
use serde_json::{Map, Value, json};

const RESERVED: [&str; 8] = ["iss", "aud", "sub", "lxm", "iat", "exp", "nbf", "jti"];

pub trait Sign {
    fn alg(&self) -> &'static str;

    /// raw `r || s` bytes, not der
    fn sign(&self, input: &[u8]) -> Vec<u8>;
}

impl Sign for SigningKey {
    fn alg(&self) -> &'static str {
        "ES256K"
    }

    fn sign(&self, input: &[u8]) -> Vec<u8> {
        let signature: Signature = k256::ecdsa::signature::Signer::sign(self, input);
        signature.to_bytes().to_vec()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Claims<'a> {
    pub iss: &'a str,
    pub aud: &'a str,
    pub sub: Option<&'a str>,
    pub lxm: Option<&'a str>,
    pub iat: u64,
    pub exp: u64,
    pub jti: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0} is a standard claim, not a bound one")]
pub struct Reserved(pub String);

/// can't set a standard claim, so it never changes who a token is for or when it dies
#[derive(Debug, Clone, Default)]
pub struct Bound(Map<String, Value>);

impl Bound {
    pub fn new<'a>(claims: impl IntoIterator<Item = (&'a str, Value)>) -> Result<Self, Reserved> {
        let mut bound = Map::new();
        for (name, value) in claims {
            if RESERVED.contains(&name) {
                return Err(Reserved(name.to_owned()));
            }
            bound.insert(name.to_owned(), value);
        }
        Ok(Self(bound))
    }
}

pub fn mint(key: &dyn Sign, claims: &Claims, bound: &Bound) -> String {
    let mut payload = bound.0.clone();
    payload.insert("iss".into(), json!(claims.iss));
    payload.insert("aud".into(), json!(claims.aud));
    payload.insert("iat".into(), json!(claims.iat));
    payload.insert("exp".into(), json!(claims.exp));
    for (name, value) in [
        ("sub", claims.sub),
        ("lxm", claims.lxm),
        ("jti", claims.jti),
    ] {
        if let Some(value) = value {
            payload.insert(name.into(), json!(value));
        }
    }
    sign(key, "JWT", &payload)
}

pub fn sign<T: Serialize>(key: &dyn Sign, typ: &str, claims: &T) -> String {
    let header = json!({ "alg": key.alg(), "typ": typ });
    let input = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header.to_string()),
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).expect("claims serialize")),
    );
    let signature = key.sign(input.as_bytes());
    format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature))
}

#[derive(Debug)]
pub struct Jti(AtomicU64);

impl Jti {
    pub fn seeded(seed: u64) -> Self {
        Self(AtomicU64::new(seed))
    }

    pub fn next(&self) -> String {
        format!("{:x}", self.0.fetch_add(1, Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jacquard_common::service_auth::{PublicKey, parse_jwt, verify_signature};
    use k256::ecdsa::SigningKey;
    use serde_json::{Value, json};

    fn key() -> SigningKey {
        SigningKey::from_slice(&[7u8; 32]).unwrap()
    }

    fn claims() -> Claims<'static> {
        Claims {
            iss: "did:web:mirror",
            aud: "did:web:knot",
            sub: None,
            lxm: Some("org.tangled.git.getArchive"),
            iat: 1_000,
            exp: 1_060,
            jti: Some("abc"),
        }
    }

    fn payload(token: &str) -> Value {
        let payload = token.split('.').nth(1).unwrap();
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap()
    }

    #[test]
    fn a_bound_claim_cant_replace_aud_or_exp() {
        for name in ["iss", "aud", "sub", "lxm", "iat", "exp", "nbf", "jti"] {
            assert_eq!(
                Bound::new([(name, json!("x"))]).unwrap_err(),
                Reserved(name.to_owned()),
                "{name} was bound"
            );
        }
        let bound =
            Bound::new([("repos", json!(["did:plc:reef"])), ("ref", json!("main"))]).unwrap();
        let token = mint(&key(), &claims(), &bound);
        let payload = payload(&token);
        assert_eq!(payload["repos"], json!(["did:plc:reef"]));
        assert_eq!(payload["ref"], "main");
        assert_eq!(payload["aud"], "did:web:knot");
        assert_eq!(payload["exp"], 1_060);
    }

    #[test]
    fn a_minted_token_verifies_under_jacquard() {
        let key = key();
        let token = mint(&key, &claims(), &Bound::default());
        let parsed = parse_jwt(&token).unwrap();
        assert_eq!(parsed.header().typ.as_str(), "JWT");
        assert_eq!(parsed.header().alg.as_str(), "ES256K");
        assert_eq!(parsed.claims().iss.as_str(), "did:web:mirror");
        assert_eq!(parsed.claims().jti.as_deref(), Some("abc"));
        assert_eq!(
            parsed.claims().lxm.as_ref().map(|lxm| lxm.as_str()),
            Some("org.tangled.git.getArchive")
        );
        let public =
            PublicKey::from_k256_bytes(key.verifying_key().to_encoded_point(true).as_bytes())
                .unwrap();
        verify_signature(&parsed, &public).unwrap();
    }

    #[test]
    fn absent_claims_are_left_out() {
        let token = mint(
            &key(),
            &Claims {
                lxm: None,
                jti: None,
                ..claims()
            },
            &Bound::default(),
        );
        let payload = payload(&token);
        for name in ["sub", "lxm", "jti"] {
            assert!(payload.get(name).is_none(), "{name} came out as null");
        }
    }

    #[test]
    fn sign_puts_the_given_type_in_the_header() {
        let token = sign(
            &key(),
            "tangled-link+jwt",
            &json!({ "iss": "did:web:knot" }),
        );
        let header = token.split('.').next().unwrap();
        let header: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(header).unwrap()).unwrap();
        assert_eq!(
            header,
            json!({ "alg": "ES256K", "typ": "tangled-link+jwt" })
        );
    }

    #[test]
    fn jtis_from_far_apart_seeds_dont_meet() {
        let (left, right) = (Jti::seeded(1), Jti::seeded(1 << 32));
        let lefts: std::collections::HashSet<String> = (0..32).map(|_| left.next()).collect();
        assert_eq!(lefts.len(), 32);
        assert!((0..32).all(|_| !lefts.contains(&right.next())));
    }
}
