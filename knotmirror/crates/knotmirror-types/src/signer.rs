use bobbin_runtime::Entropy;
use jacquard_common::types::did::Did;
use k256::ecdsa::SigningKey;
use serde_json::{Value, json};
use service_jwt::{Bound, Claims, Jti, key_from_multibase, mint};

const SECP256K1_PUBLIC: [u8; 2] = [0xe7, 0x01];
const TOKEN_TTL_SECS: u64 = 60;

pub struct ServiceSigner {
    did: Did,
    key: SigningKey,
    jti: Jti,
}

impl ServiceSigner {
    /// `encoded` is `z` plus base58 of 0x8126 and the 32 key bytes, the atproto multibase form
    pub fn new(did: Did, encoded: &str, entropy: &dyn Entropy) -> Result<Self, String> {
        let key = key_from_multibase(encoded).map_err(|e| format!("service private key {e}"))?;
        Ok(Self {
            did,
            key,
            // the knot refuses an id it saw before, even from a restarted or second mirror
            jti: Jti::seeded(entropy.next_u64()),
        })
    }

    pub fn token(&self, audience: &str, lxm: &str, now_secs: u64) -> String {
        let jti = self.jti.next();
        let claims = Claims {
            iss: self.did.as_str(),
            aud: audience,
            sub: None,
            lxm: Some(lxm),
            iat: now_secs,
            exp: now_secs + TOKEN_TTL_SECS,
            jti: Some(&jti),
        };
        mint(&self.key, &claims, &Bound::default())
    }

    pub fn did_document(&self) -> Value {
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
