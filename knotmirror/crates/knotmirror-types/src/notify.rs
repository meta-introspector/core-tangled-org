use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bobbin_runtime::Entropy;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::{OpsEndpoint, ServiceSigner};

pub const REGISTER_NOTIFY: &str = "org.tangled.space.registerNotify";
pub const CONFIRM_NOTIFY: &str = "org.tangled.space.confirmNotify";

fn random_bytes(entropy: &dyn Entropy) -> [u8; 32] {
    let mut bytes = [0; 32];
    for part in bytes.as_chunks_mut::<8>().0 {
        *part = entropy.next_u64().to_le_bytes();
    }
    bytes
}

pub fn random_notify_value(entropy: &dyn Entropy) -> String {
    URL_SAFE_NO_PAD.encode(random_bytes(entropy))
}

pub struct NotifyClient {
    endpoint: OpsEndpoint,
    key: [u8; 32],
}

impl NotifyClient {
    pub fn new(endpoint: OpsEndpoint, signer: &ServiceSigner) -> Self {
        Self {
            endpoint,
            key: signer.notify_key(),
        }
    }

    pub fn endpoint(&self) -> &str {
        self.endpoint.as_str()
    }

    fn token_for(&self, knot: &str) -> Hmac<Sha256> {
        let mut mac = Hmac::new_from_slice(&self.key).expect("HMAC accepts keys of any length");
        mac.update(knot.as_bytes());
        mac
    }

    pub fn token(&self, knot: &str) -> String {
        URL_SAFE_NO_PAD.encode(self.token_for(knot).finalize().into_bytes())
    }

    pub fn confirms(&self, knot: &str, token: &[u8]) -> bool {
        self.token_for(knot).verify_slice(token).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use bobbin_runtime::SeededEntropy;

    use super::*;

    #[test]
    fn the_token_is_stable_for_one_knot_and_not_valid_for_another() {
        let client = |key, seed| {
            let did =
                jacquard_common::types::did::Did::new_owned("did:web:mirror.example").unwrap();
            let mut encoded = vec![0x81, 0x26];
            encoded.extend_from_slice(&[key; 32]);
            let encoded = format!("z{}", bs58::encode(encoded).into_string());
            let signer = ServiceSigner::new(did, &encoded, &SeededEntropy::new(seed)).unwrap();
            NotifyClient::new(
                OpsEndpoint::parse("https://mirror.example").unwrap(),
                &signer,
            )
        };
        let (original, restarted, rotated) = (client(1, 123), client(1, 456), client(2, 123));
        let token = original.token("did:web:a.example");
        let bytes = URL_SAFE_NO_PAD.decode(&token).unwrap();
        assert_eq!(bytes.len(), 32);
        assert!(restarted.confirms("did:web:a.example", &bytes));
        assert!(!restarted.confirms("did:web:b.example", &bytes));
        assert_eq!(restarted.token("did:web:a.example"), token);
        assert!(!rotated.confirms("did:web:a.example", &bytes));
    }
}
