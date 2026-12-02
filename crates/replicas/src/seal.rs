use std::sync::Arc;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use bobbin_runtime::{Clock, Entropy};

use crate::token::derive;
use crate::topic::{Subscription, Topic, TopicFuture};

const LABEL: &str = "replicas topic seal";
const NONCE_BYTES: usize = 12;
const STAMP_BYTES: usize = 8;
const SKEW: Duration = Duration::from_secs(60);
// pub/sub drops messages older than its 600s retention, so anything older is a replay
const MAX_AGE: Duration = Duration::from_secs(660);

/// a topic only replicas holding the secret can write to or read
#[derive(Clone)]
pub struct Sealed {
    topic: Arc<dyn Topic>,
    cipher: Aes256Gcm,
    clock: Arc<dyn Clock>,
    entropy: Arc<dyn Entropy>,
}

impl Sealed {
    pub fn new(
        topic: Arc<dyn Topic>,
        secret: &[u8],
        clock: Arc<dyn Clock>,
        entropy: Arc<dyn Entropy>,
    ) -> Self {
        let cipher =
            Aes256Gcm::new_from_slice(&derive(secret, LABEL)).expect("the key is 32 bytes");
        Self {
            topic,
            cipher,
            clock,
            entropy,
        }
    }

    pub fn publish(&self, data: &[u8]) -> TopicFuture<'_, ()> {
        self.topic.publish(self.seal(data))
    }

    pub(crate) fn subscribe(&self) -> TopicFuture<'_, Box<dyn Subscription>> {
        self.topic.subscribe()
    }

    /// nonce, then the sealed send time and data
    pub(crate) fn seal(&self, data: &[u8]) -> Vec<u8> {
        let mut random = [0; 16];
        random[..8].copy_from_slice(&self.entropy.next_u64().to_le_bytes());
        random[8..].copy_from_slice(&self.entropy.next_u64().to_le_bytes());
        let mut nonce = [0; NONCE_BYTES];
        nonce.copy_from_slice(&random[..NONCE_BYTES]);
        let mut plain = self.clock.now_unix_micros().raw().to_be_bytes().to_vec();
        plain.extend_from_slice(data);
        let sealed = self
            .cipher
            .encrypt(&Nonce::from(nonce), plain.as_slice())
            .expect("aes-gcm seals any message pub/sub carries");
        [nonce.as_slice(), sealed.as_slice()].concat()
    }

    /// the data and how long ago it was sealed, or None for anything forged, replayed or
    /// sealed under another key
    pub(crate) fn open(&self, sealed: &[u8]) -> Option<(Duration, Vec<u8>)> {
        let (nonce, sealed) = sealed.split_at_checked(NONCE_BYTES)?;
        let nonce = Nonce::from(<[u8; NONCE_BYTES]>::try_from(nonce).ok()?);
        let plain = self.cipher.decrypt(&nonce, sealed).ok()?;
        let (stamp, data) = plain.split_at_checked(STAMP_BYTES)?;
        let sent = u64::from_be_bytes(stamp.try_into().ok()?);
        let now = self.clock.now_unix_micros().raw();
        if sent > now.saturating_add(SKEW.as_micros() as u64) {
            return None;
        }
        let age = Duration::from_micros(now.saturating_sub(sent));
        (age <= MAX_AGE).then(|| (age, data.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use bobbin_runtime::{OsEntropy, SimClock, SystemClock, UnixMicros};

    use super::*;
    use crate::topic::MemoryTopic;

    fn sealed(secret: &[u8], clock: Arc<dyn Clock>) -> Sealed {
        Sealed::new(
            Arc::new(MemoryTopic::default()),
            secret,
            clock,
            Arc::new(OsEntropy),
        )
    }

    #[tokio::test]
    async fn only_the_same_secret_opens_a_message_and_only_while_its_fresh() {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let now = clock.now_unix_micros().raw();
        let ours = sealed(b"secret", clock.clone());
        let message = ours.seal(b"notice");
        let (age, data) = ours.open(&message).unwrap();
        assert_eq!(data, b"notice");
        assert!(age < Duration::from_secs(1));
        assert_ne!(
            message,
            ours.seal(b"notice"),
            "every seal has its own nonce"
        );

        assert!(sealed(b"other", clock.clone()).open(&message).is_none());
        assert!(ours.open(b"notice").is_none());
        let mut tampered = message.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(ours.open(&tampered).is_none());

        let at = |offset: Duration, later: bool| {
            let micros = offset.as_micros() as u64;
            let at = if later { now + micros } else { now - micros };
            sealed(b"secret", Arc::new(SimClock::at(UnixMicros::new(at)))).seal(b"notice")
        };
        assert!(
            ours.open(&at(MAX_AGE - Duration::from_secs(5), false))
                .is_some()
        );
        assert!(
            ours.open(&at(MAX_AGE + Duration::from_secs(5), false))
                .is_none()
        );
        assert!(ours.open(&at(SKEW * 2, true)).is_none());
    }
}
