use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;

use bobbin_runtime::Clock;
use bobbin_types::knot_acl::KnotHostKey;
use knot_capability::Capability;
use tokio::time::Instant;

use crate::client::{KnotClient, KnotClientError, knot_endpoint};
use crate::stream::Feed;

const NO_ACL_REPROBE_INTERVAL: Duration = Duration::from_secs(300);
const ERROR_REPROBE_INTERVAL: Duration = Duration::from_secs(60);

struct ProbeRecord {
    at: Instant,
    retry_after: Duration,
}

pub struct CapabilityGate {
    client: KnotClient,
    clock: Arc<dyn Clock>,
    dev: bool,
    allow_private: bool,
    admitted: Mutex<HashMap<KnotHostKey, Feed>>,
    last_probe: Mutex<HashMap<KnotHostKey, ProbeRecord>>,
}

impl CapabilityGate {
    pub fn new(client: KnotClient, clock: Arc<dyn Clock>, dev: bool, allow_private: bool) -> Self {
        Self {
            client,
            clock,
            dev,
            allow_private,
            admitted: Mutex::new(HashMap::new()),
            last_probe: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_native(&self, host: &KnotHostKey) -> bool {
        self.feed(host).is_some()
    }

    fn feed(&self, host: &KnotHostKey) -> Option<Feed> {
        self.admitted.lock().get(host).copied()
    }

    pub async fn admit(&self, host: &KnotHostKey) -> Option<Feed> {
        if let Some(feed) = self.feed(host) {
            return Some(feed);
        }
        let now = self.clock.now_instant();
        if self.throttled(host, now) {
            return None;
        }
        match self.probe(host).await {
            Ok(Some(feed)) => {
                self.admitted.lock().insert(host.clone(), feed);
                Some(feed)
            }
            Ok(None) => {
                self.mark(host, now, NO_ACL_REPROBE_INTERVAL);
                None
            }
            Err(err) => {
                tracing::warn!(host = %host, error = %err, "knot capability probe failed");
                self.mark(host, now, ERROR_REPROBE_INTERVAL);
                None
            }
        }
    }

    async fn probe(&self, host: &KnotHostKey) -> Result<Option<Feed>, KnotClientError> {
        let endpoint = knot_endpoint(host.as_str(), self.dev, self.allow_private)?;
        let caps = self.client.capabilities(&endpoint).await?;
        Ok(caps.contains(&Capability::KnotAcl).then(|| {
            if caps.contains(&Capability::AtprotoFirehose) {
                Feed::Atproto
            } else {
                Feed::Legacy
            }
        }))
    }

    fn throttled(&self, host: &KnotHostKey, now: Instant) -> bool {
        self.last_probe
            .lock()
            .get(host)
            .is_some_and(|rec| now.saturating_duration_since(rec.at) < rec.retry_after)
    }

    fn mark(&self, host: &KnotHostKey, now: Instant, retry_after: Duration) {
        self.last_probe.lock().insert(
            host.clone(),
            ProbeRecord {
                at: now,
                retry_after,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    use bobbin_runtime::{ReqwestHttp, SleepFuture, UnixMicros};
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    struct ManualClock {
        base: Instant,
        offset_micros: AtomicU64,
    }

    impl ManualClock {
        fn new() -> Self {
            Self {
                base: Instant::now(),
                offset_micros: AtomicU64::new(0),
            }
        }

        fn advance(&self, by: Duration) {
            self.offset_micros
                .fetch_add(by.as_micros() as u64, Ordering::SeqCst);
        }
    }

    impl Clock for ManualClock {
        fn now_unix_micros(&self) -> UnixMicros {
            UnixMicros::new(self.offset_micros.load(Ordering::SeqCst))
        }
        fn now_instant(&self) -> Instant {
            self.base + Duration::from_micros(self.offset_micros.load(Ordering::SeqCst))
        }
        fn sleep(&self, _: Duration) -> SleepFuture {
            Box::pin(async {})
        }
        fn sleep_until(&self, _: Instant) -> SleepFuture {
            Box::pin(async {})
        }
    }

    fn gate(server: &MockServer, clock: Arc<dyn Clock>) -> (CapabilityGate, KnotHostKey) {
        let client = KnotClient::new(ReqwestHttp::shared(reqwest::Client::new()));
        let url = url::Url::parse(&server.uri()).unwrap();
        let host = format!("{}:{}", url.host_str().unwrap(), url.port().unwrap());
        (
            CapabilityGate::new(client, clock, true, true),
            KnotHostKey::new(&host),
        )
    }

    async fn mount_version(server: &MockServer, caps: serde_json::Value, expect: u64) {
        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.knot.version"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "version": "1.0.0 (cafe)", "capabilities": caps })),
            )
            .expect(expect)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn mounted_capabilities_pick_which_feed() {
        for (caps, wanted) in [
            (json!(["knot-acl"]), Some(Feed::Legacy)),
            (json!(["knot-acl", "atproto-firehose"]), Some(Feed::Atproto)),
            (json!([]), None),
        ] {
            let mounted = caps.to_string();
            let server = MockServer::start().await;
            mount_version(&server, caps, 1).await;
            let (gate, host) = gate(&server, Arc::new(ManualClock::new()));

            assert_eq!(gate.admit(&host).await, wanted, "knot serving {mounted}");
            assert_eq!(
                gate.feed(&host),
                wanted,
                "{mounted} latched the admitted feed"
            );
            assert_eq!(
                gate.is_native(&host),
                wanted.is_some(),
                "{mounted} counts as native"
            );
        }
    }

    #[tokio::test]
    async fn admission_is_latched_and_survives_probe_error() {
        let server = MockServer::start().await;
        mount_version(&server, json!(["knot-acl"]), 1).await;
        let clock = Arc::new(ManualClock::new());
        let (gate, host) = gate(&server, clock.clone());
        assert_eq!(gate.admit(&host).await, Some(Feed::Legacy));

        server.reset().await;
        clock.advance(NO_ACL_REPROBE_INTERVAL + Duration::from_secs(1));
        assert_eq!(
            gate.admit(&host).await,
            Some(Feed::Legacy),
            "latch never re-probes"
        );
        assert!(gate.is_native(&host));
    }

    #[tokio::test]
    async fn unadmitted_throttled_then_reprobed_after_interval() {
        let server = MockServer::start().await;
        mount_version(&server, json!([]), 2).await;
        let clock = Arc::new(ManualClock::new());
        let (gate, host) = gate(&server, clock.clone());
        assert_eq!(gate.admit(&host).await, None);
        clock.advance(Duration::from_secs(60));
        assert_eq!(gate.admit(&host).await, None);
        clock.advance(NO_ACL_REPROBE_INTERVAL);
        assert_eq!(gate.admit(&host).await, None);
    }

    #[tokio::test]
    async fn acl_upgrade_is_detected_on_reprobe() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.knot.version"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "version": "1.0.0" })))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.knot.version"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "version": "1.1.0", "capabilities": ["knot-acl"] })),
            )
            .mount(&server)
            .await;
        let clock = Arc::new(ManualClock::new());
        let (gate, host) = gate(&server, clock.clone());
        assert_eq!(gate.admit(&host).await, None);
        clock.advance(NO_ACL_REPROBE_INTERVAL + Duration::from_secs(1));
        assert_eq!(gate.admit(&host).await, Some(Feed::Legacy));
        assert!(gate.is_native(&host));
    }

    #[tokio::test]
    async fn probe_error_throttled_briefly_then_reprobed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.knot.version"))
            .respond_with(ResponseTemplate::new(503))
            .expect(2)
            .mount(&server)
            .await;
        let clock = Arc::new(ManualClock::new());
        let (gate, host) = gate(&server, clock.clone());
        assert_eq!(gate.admit(&host).await, None);
        clock.advance(Duration::from_secs(1));
        assert_eq!(gate.admit(&host).await, None, "error reprobe is throttled");
        clock.advance(ERROR_REPROBE_INTERVAL);
        assert_eq!(gate.admit(&host).await, None);
    }
}
