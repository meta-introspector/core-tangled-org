use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use bobbin_runtime::Entropy;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::OpsEndpoint;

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
    pub fn new(endpoint: OpsEndpoint, entropy: &dyn Entropy) -> Self {
        Self {
            endpoint,
            key: random_bytes(entropy),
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
        let endpoint = OpsEndpoint::parse("https://mirror.example").unwrap();
        let client = NotifyClient::new(endpoint, &SeededEntropy::new(123));
        let token = client.token("did:web:a.example");
        let bytes = URL_SAFE_NO_PAD.decode(&token).unwrap();
        assert_eq!(bytes.len(), 32);
        assert!(client.confirms("did:web:a.example", &bytes));
        assert!(!client.confirms("did:web:b.example", &bytes));
        assert_eq!(client.token("did:web:a.example"), token);
    }
}
