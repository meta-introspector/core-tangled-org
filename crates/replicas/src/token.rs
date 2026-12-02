use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

/// the same on every replica with `key`, and unguessable without it
pub fn shared_token(key: &[u8], label: &str) -> String {
    URL_SAFE_NO_PAD.encode(derive(key, label))
}

pub(crate) fn derive(key: &[u8], label: &str) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("hmac takes keys of any length");
    mac.update(label.as_bytes());
    let mut derived = [0; 32];
    derived.copy_from_slice(&mac.finalize().into_bytes());
    derived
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
