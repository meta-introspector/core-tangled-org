use std::sync::atomic::{AtomicU64, Ordering};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bobbin_runtime::Entropy;
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use k256::ecdsa::{Signature, SigningKey, signature::Signer as _};
use serde_json::{Value, json};
use url::Url;

const SECP256K1_PRIVATE: [u8; 2] = [0x81, 0x26];
const SECP256K1_PUBLIC: [u8; 2] = [0xe7, 0x01];
const TOKEN_TTL_SECS: u64 = 60;

pub struct ServiceSigner {
    did: Did,
    key: SigningKey,
    endpoint: Option<Url>,
    minted: AtomicU64,
}

impl ServiceSigner {
    pub fn new(
        did: Did,
        encoded: &str,
        endpoint: Option<Url>,
        entropy: &dyn Entropy,
    ) -> Result<Self, String> {
        let bytes = encoded
            .strip_prefix('z')
            .and_then(|b58| bs58::decode(b58).into_vec().ok())
            .ok_or("service priv key isn't multibase base58btc")?;
        let raw = bytes
            .strip_prefix(&SECP256K1_PRIVATE)
            .ok_or("service priv key isn't a secp256k1 key")?;
        let key = SigningKey::from_slice(raw).map_err(|e| format!("service private key: {e}"))?;
        Ok(Self {
            did,
            key,
            endpoint,
            minted: AtomicU64::new(entropy.next_u64()),
        })
    }

    pub fn did(&self) -> &Did {
        &self.did
    }

    pub fn token(&self, audience: &Did, lxm: &Nsid<DefaultStr>, now_secs: u64) -> String {
        self.bound_token(audience, lxm, now_secs, &[])
    }

    /// a name in `bound` replaces a standard claim like `aud` or `exp`
    pub fn bound_token(
        &self,
        audience: &Did,
        lxm: &Nsid<DefaultStr>,
        now_secs: u64,
        bound: &[(&str, &str)],
    ) -> String {
        let jti = format!("{:x}", self.minted.fetch_add(1, Ordering::Relaxed));
        let mut claims = json!({
            "iss": self.did.as_str(),
            "aud": audience,
            "lxm": lxm,
            "iat": now_secs,
            "exp": now_secs + TOKEN_TTL_SECS,
            "jti": jti,
        });
        for (name, value) in bound {
            claims[name] = json!(value);
        }
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256K","typ":"JWT"}"#),
            URL_SAFE_NO_PAD.encode(claims.to_string()),
        );
        let signature: Signature = self.key.sign(input.as_bytes());
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()))
    }

    pub fn did_document(&self) -> Value {
        let did = self.did.as_str();
        let mut key = SECP256K1_PUBLIC.to_vec();
        key.extend_from_slice(self.key.verifying_key().to_encoded_point(true).as_bytes());
        let mut doc = json!({
            "@context": ["https://www.w3.org/ns/did/v1"],
            "id": did,
            "verificationMethod": [{
                "id": format!("{did}#atproto"),
                "type": "Multikey",
                "controller": did,
                "publicKeyMultibase": format!("z{}", bs58::encode(key).into_string()),
            }],
        });
        if let Some(endpoint) = self.endpoint.as_ref() {
            doc["service"] = json!([{
                "id": format!("{did}#tangled_indexer"),
                "type": "TangledIndexer",
                "serviceEndpoint": endpoint.as_str(),
            }]);
        }
        doc
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_runtime::SeededEntropy;
    use bobbin_testkit::{did, nsid};

    fn signer(seed: u64) -> ServiceSigner {
        let key = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let mut bytes = vec![0x81, 0x26];
        bytes.extend_from_slice(&key.to_bytes());
        ServiceSigner::new(
            Did::new_owned("did:web:indexer").unwrap(),
            &format!("z{}", bs58::encode(bytes).into_string()),
            None,
            &SeededEntropy::new(seed),
        )
        .unwrap()
    }

    fn claims_of(token: &str) -> Value {
        let claims = token.split('.').nth(1).unwrap();
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap()
    }

    fn jti(token: &str) -> String {
        let claims = token.split('.').nth(1).unwrap();
        let claims = URL_SAFE_NO_PAD.decode(claims).unwrap();
        serde_json::from_slice::<Value>(&claims)
            .unwrap()
            .get("jti")
            .and_then(Value::as_str)
            .unwrap()
            .to_owned()
    }

    #[test]
    fn a_bound_token_carries_its_claims_next_to_the_standard_ones() {
        let minted = signer(1).bound_token(
            &did("did:web:mirror"),
            &nsid("org.tangled.temp.git.getArchive"),
            1_000,
            &[("repo", "did:plc:reef"), ("ref", "main")],
        );
        let claims = claims_of(&minted);
        assert_eq!(claims["repo"], "did:plc:reef");
        assert_eq!(claims["ref"], "main");
        assert_eq!(claims["aud"], "did:web:mirror");
        assert_eq!(claims["exp"], 1_060);
    }

    #[test]
    fn multi_instance_same_key_diff_jti() {
        let left = signer(1);
        let right = signer(2);
        let audience = did("did:web:knot");
        let lxm = nsid("org.tangled.space.listSpaces");
        let lefts: std::collections::HashSet<String> = (0..32)
            .map(|n| jti(&left.token(&audience, &lxm, 1_000 + n)))
            .collect();
        for n in 0..32 {
            let minted = jti(&right.token(&audience, &lxm, 1_000 + n));
            assert!(
                !lefts.contains(&minted),
                "jti {minted} exists on both instances"
            );
        }
    }
}
