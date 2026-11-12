use std::sync::atomic::{AtomicU64, Ordering};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bobbin_runtime::Entropy;
use jacquard_common::types::did::Did;
use k256::ecdsa::{Signature, SigningKey, signature::Signer as _};
use serde_json::{Value, json};

const SECP256K1_PRIVATE: [u8; 2] = [0x81, 0x26];
const SECP256K1_PUBLIC: [u8; 2] = [0xe7, 0x01];
const TOKEN_TTL_SECS: u64 = 60;

pub struct ServiceSigner {
    did: Did,
    key: SigningKey,
    issued: AtomicU64,
}

impl ServiceSigner {
    /// `encoded` is `z` plus base58 of 0x8126 and the 32 key bytes, the atproto multibase form
    pub fn new(did: Did, encoded: &str, entropy: &dyn Entropy) -> Result<Self, String> {
        let bytes = encoded
            .strip_prefix('z')
            .and_then(|b58| bs58::decode(b58).into_vec().ok())
            .ok_or("service private key is not multibase base58btc")?;
        let raw = bytes
            .strip_prefix(&SECP256K1_PRIVATE)
            .ok_or("service private key is not a secp256k1 key")?;
        let key = SigningKey::from_slice(raw).map_err(|e| format!("service private key: {e}"))?;
        Ok(Self {
            did,
            key,
            // the knot refuses an id it saw before, even from a restarted or second mirror
            issued: AtomicU64::new(entropy.next_u64()),
        })
    }

    pub(crate) fn token(&self, audience: &str, lxm: &str, now_secs: u64) -> String {
        let jti = format!("{:x}", self.issued.fetch_add(1, Ordering::Relaxed));
        let claims = json!({
            "iss": self.did.as_str(),
            "aud": audience,
            "lxm": lxm,
            "iat": now_secs,
            "exp": now_secs + TOKEN_TTL_SECS,
            "jti": jti,
        });
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256K","typ":"JWT"}"#),
            URL_SAFE_NO_PAD.encode(claims.to_string()),
        );
        let signature: Signature = self.key.sign(input.as_bytes());
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()))
    }

    pub(crate) fn did_document(&self) -> Value {
        let did = self.did.as_str();
        let mut key = SECP256K1_PUBLIC.to_vec();
        key.extend_from_slice(self.key.verifying_key().to_encoded_point(true).as_bytes());
        json!({
            "@context": ["https://www.w3.org/ns/did/v1"],
            "id": did,
            "verificationMethod": [{
                "id": format!("{did}#atproto"),
                "type": "Multikey",
                "controller": did,
                "publicKeyMultibase": format!("z{}", bs58::encode(key).into_string()),
            }],
        })
    }
}
