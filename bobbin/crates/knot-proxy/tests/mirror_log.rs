use std::io::Write;
use std::sync::{Arc, Mutex};

use bobbin_knot_proxy::{KnotProxyConfig, KnotProxyError, MirrorProxy};
use bobbin_runtime::{RuntimeHasher, SystemClock};
use bobbin_testkit::nsid;
use http::HeaderMap;
use tracing_subscriber::fmt::MakeWriter;
use url::Url;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl MakeWriter<'_> for Captured {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        self.clone()
    }
}

// its own test binary, since a scoped subscriber races other tests' first hit of a callsite
#[tokio::test]
async fn a_failing_mirror_is_logged_with_where_it_went_and_what_came_back() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503).insert_header("cf-ray", "8f1a2b3c4d5e6f70-AMS"))
        .mount(&server)
        .await;
    let mirror = MirrorProxy::new(
        &Url::parse(&server.uri()).unwrap(),
        Arc::new(SystemClock::new()),
        RuntimeHasher::default(),
    )
    .unwrap();
    let logs = Captured::default();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_writer(logs.clone())
            .with_ansi(false)
            .finish(),
    );

    for _ in 0..3 {
        tokio::time::sleep(KnotProxyConfig::default().burst_window).await;
        let err = mirror
            .forward_raw(&nsid("org.tangled.temp.git.getTree"), &[], HeaderMap::new())
            .await
            .expect_err("503 is a failure");
        assert!(matches!(err, KnotProxyError::Upstream { .. }));
    }

    let logs = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    let host = mirror.host().url().authority();
    for expected in [
        "mirror call failed",
        host,
        "org.tangled.temp.git.getTree",
        "outcome=\"upstream\"",
        "status=503",
        "8f1a2b3c4d5e6f70-AMS",
    ] {
        assert!(logs.contains(expected), "{expected} missing from {logs}");
    }
    assert!(
        !logs.contains("breaker"),
        "the mirror has no breaker: {logs}"
    );
}
