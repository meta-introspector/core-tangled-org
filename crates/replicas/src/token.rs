use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

/// the same on every replica holding `key`, and nothing without the key can make it
pub fn shared_token(key: &[u8], label: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("hmac takes keys of any length");
    mac.update(label.as_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replicas_with_one_key_agree_and_other_keys_or_labels_dont() {
        let token = shared_token(b"key", "notify");
        assert_eq!(token, shared_token(b"key", "notify"));
        assert_ne!(token, shared_token(b"other key", "notify"));
        assert_ne!(token, shared_token(b"key", "other"));
        assert_eq!(URL_SAFE_NO_PAD.decode(&token).unwrap().len(), 32);
    }
}
