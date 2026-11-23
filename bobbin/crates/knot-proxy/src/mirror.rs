use std::sync::Arc;
use std::time::Duration;

use bobbin_runtime::{Clock, RuntimeHasher};
use http::HeaderMap;
use jacquard_common::DefaultStr;
use jacquard_common::types::nsid::Nsid;
use thiserror::Error;
use url::Url;

use crate::host::{KnotHost, KnotHostError};
use crate::metrics::{MIRROR, Outcome};
use crate::{KnotHttpConfig, KnotProxy, KnotProxyConfig, KnotProxyError, ProxyResponse};

const MIRROR_HTTP: KnotHttpConfig = KnotHttpConfig {
    connect_timeout: Duration::from_secs(3),
    read_timeout: Duration::from_secs(5),
    http1_only: true,
};

// knotmirror lets getDiff and getInterdiff run for 10s and getBlame for 5s before it answers 504.
// these have to outwait the plain reads
const COMPUTE_HTTP: KnotHttpConfig = KnotHttpConfig {
    connect_timeout: Duration::from_secs(3),
    read_timeout: Duration::from_secs(15),
    http1_only: true,
};

const COMPUTE_NSIDS: [&str; 3] = [
    "sh.tangled.git.temp2.getBlame",
    "sh.tangled.git.temp2.getDiff",
    "sh.tangled.git.temp2.getInterdiff",
];

#[derive(Debug, Error)]
pub enum MirrorProxyError {
    #[error("mirror url: {0}")]
    Host(#[from] KnotHostError),
    #[error("mirror http client: {0}")]
    Http(#[from] reqwest::Error),
    #[error("mirror url must be a bare origin, got {0}")]
    NotAnOrigin(String),
}

pub struct MirrorProxy {
    reads: KnotProxy,
    compute: KnotProxy,
    host: KnotHost,
    public_host: Option<KnotHost>,
    clock: Arc<dyn Clock>,
}

impl MirrorProxy {
    pub fn new(
        url: &Url,
        clock: Arc<dyn Clock>,
        hasher: RuntimeHasher,
    ) -> Result<Self, MirrorProxyError> {
        Self::with_timeouts(url, clock, hasher, (MIRROR_HTTP, COMPUTE_HTTP))
    }

    fn with_timeouts(
        url: &Url,
        clock: Arc<dyn Clock>,
        hasher: RuntimeHasher,
        (reads, compute): (KnotHttpConfig, KnotHttpConfig),
    ) -> Result<Self, MirrorProxyError> {
        let host = KnotHost::parse(url.as_str())?;
        if let Some(extra) = beyond_origin(url) {
            return Err(MirrorProxyError::NotAnOrigin(extra));
        }
        let proxy = |http| {
            KnotProxy::new(
                KnotProxyConfig {
                    allow_private_hosts: true,
                    require_https: false,
                    ..KnotProxyConfig::default()
                },
                http,
                Arc::clone(&clock),
                hasher.clone(),
            )
        };
        Ok(Self {
            reads: proxy(reads)?.without_breaker(),
            compute: proxy(compute)?
                .without_breaker()
                .answering_gateway_timeouts(),
            clock,
            host,
            public_host: None,
        })
    }

    pub fn with_public_hsot_url(mut self, url: &Url) -> Result<Self, MirrorProxyError> {
        if let Some(extra) = beyond_origin(url) {
            return Err(MirrorProxyError::NotAnOrigin(extra));
        }
        self.public_host = Some(KnotHost::parse(url.as_str())?);
        Ok(self)
    }

    pub fn host(&self) -> &KnotHost {
        &self.host
    }

    pub fn public_host(&self) -> &KnotHost {
        self.public_host.as_ref().unwrap_or(&self.host)
    }

    pub async fn forward_raw(
        &self,
        nsid: &Nsid<DefaultStr>,
        query: &[(&str, &str)],
        headers: HeaderMap,
    ) -> Result<ProxyResponse, KnotProxyError> {
        let call = MIRROR.start(nsid.as_str(), &*self.clock);
        let proxy = if COMPUTE_NSIDS.contains(&nsid.as_str()) {
            &self.compute
        } else {
            &self.reads
        };
        let result = proxy.forward(&self.host, nsid, query, headers).await;
        let outcome = Outcome::of(&result);
        if let Err(err) = &result {
            self.log_failure(nsid, outcome, err);
        }
        call.finish(outcome);
        result
    }

    fn log_failure(&self, nsid: &Nsid<DefaultStr>, outcome: Outcome, err: &KnotProxyError) {
        let host = self.host.url().authority();
        let (status, cf_ray) = match err {
            KnotProxyError::Upstream { status, cf_ray } => {
                (Some(status.as_u16()), cf_ray.as_deref())
            }
            _ => (None, None),
        };
        tracing::warn!(
            host,
            nsid = nsid.as_str(),
            outcome = outcome.label(),
            status,
            cf_ray,
            error = %err,
            "mirror call failed",
        );
    }
}

fn beyond_origin(url: &Url) -> Option<String> {
    [
        (!matches!(url.path(), "" | "/")).then(|| format!("the path {}", url.path())),
        url.query().map(|query| format!("the query {query}")),
        url.fragment()
            .map(|fragment| format!("the fragment {fragment}")),
        (!url.username().is_empty()).then(|| format!("the username {}", url.username())),
        url.password().map(|_| "a password".to_owned()),
    ]
    .into_iter()
    .flatten()
    .next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{OFFERS_HTTP1_ONLY, client_hello};
    use bobbin_runtime::SystemClock;
    use bobbin_testkit::nsid;
    use tokio::net::TcpListener;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TREE: &str = "org.tangled.temp.git.getTree";
    const DIFF: &str = "sh.tangled.git.temp2.getDiff";
    const BLAME: &str = "sh.tangled.git.temp2.getBlame";
    const SLOW_TREE: &str = "org.tangled.temp.git.getLog";
    const SLOW_DIFF: &str = "sh.tangled.git.temp2.getInterdiff";

    async fn mirror_with(server: &MockServer, reads_ms: u64, compute_ms: u64) -> MirrorProxy {
        let http = |ms| KnotHttpConfig {
            connect_timeout: Duration::from_millis(500),
            read_timeout: Duration::from_millis(ms),
            http1_only: true,
        };
        MirrorProxy::with_timeouts(
            &Url::parse(&server.uri()).unwrap(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
            (http(reads_ms), http(compute_ms)),
        )
        .unwrap()
    }

    async fn get(mirror: &MirrorProxy, endpoint: &str) -> Result<ProxyResponse, KnotProxyError> {
        tokio::time::sleep(KnotProxyConfig::default().burst_window).await;
        mirror
            .forward_raw(&nsid(endpoint), &[], HeaderMap::new())
            .await
    }

    fn mirror_at(raw: &str) -> Result<MirrorProxy, MirrorProxyError> {
        MirrorProxy::new(
            &Url::parse(raw).unwrap(),
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
        )
    }

    #[test]
    fn a_mirror_url_with_more_than_an_origin_is_refused_without_echoing_a_password() {
        [
            "https://nel.pet/api",
            "https://nel.pet/?a=1",
            "https://nel.pet/#x",
            "https://nel@nel.pet/",
            "https://nel:hunter2@nel.pet/",
            "https://:hunter2@nel.pet/",
        ]
        .iter()
        .for_each(|raw| {
            let Err(err) = mirror_at(raw) else {
                panic!("{raw} must error out, since KnotHost::parse would truncate it");
            };
            assert!(
                matches!(err, MirrorProxyError::NotAnOrigin(_)),
                "{raw} gave {err}",
            );
            assert!(
                !err.to_string().contains("hunter2"),
                "an operator's password must stay out of the log, got {err}",
            );
        });
        assert!(
            mirror_at("https://nel.pet/").is_ok(),
            "a bare origin is what an operator will configure",
        );
    }

    #[test]
    fn a_mirror_dials_where_the_knot_policy_refuses() {
        let mirror = mirror_at("http://127.0.0.1:9/").expect("an operator picks the mirror");
        assert!(
            mirror.reads.allows_private_hosts() && !mirror.reads.requires_https(),
            "the knot policy doesn't bind an operator-configured mirror",
        );
    }

    #[tokio::test]
    async fn a_diff_gets_longer_than_a_tree_to_answer() {
        let server = MockServer::start().await;
        Mock::given(path(format!("/xrpc/{TREE}")))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(400)))
            .mount(&server)
            .await;
        Mock::given(path(format!("/xrpc/{DIFF}")))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(400)))
            .mount(&server)
            .await;
        let mirror = mirror_with(&server, 200, 2_000).await;

        assert!(matches!(
            get(&mirror, TREE).await,
            Err(KnotProxyError::Timeout(_)),
        ));
        assert_eq!(get(&mirror, DIFF).await.unwrap().status(), 200);
    }

    #[tokio::test]
    async fn a_diff_that_times_out_in_knotmirror_does_not_stop_cheap_reads() {
        let server = MockServer::start().await;
        Mock::given(path(format!("/xrpc/{DIFF}")))
            .respond_with(ResponseTemplate::new(504))
            .mount(&server)
            .await;
        Mock::given(path(format!("/xrpc/{TREE}")))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let mirror = mirror_with(&server, 1_000, 1_000).await;

        for _ in 0..3 {
            assert_eq!(get(&mirror, DIFF).await.unwrap().status(), 504);
        }
        assert_eq!(get(&mirror, TREE).await.unwrap().status(), 200);
    }

    #[tokio::test]
    async fn repeated_failures_never_stop_a_mirror_call() {
        let server = MockServer::start().await;
        for (endpoint, status) in [(TREE, 500), (DIFF, 500), (BLAME, 502)] {
            Mock::given(path(format!("/xrpc/{endpoint}")))
                .respond_with(ResponseTemplate::new(status))
                .mount(&server)
                .await;
        }
        for endpoint in [SLOW_TREE, SLOW_DIFF] {
            Mock::given(path(format!("/xrpc/{endpoint}")))
                .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(400)))
                .mount(&server)
                .await;
        }
        let mirror = mirror_with(&server, 200, 200).await;

        for endpoint in [TREE, DIFF, BLAME, SLOW_TREE, SLOW_DIFF] {
            for _ in 0..10 {
                let err = get(&mirror, endpoint)
                    .await
                    .expect_err("the mirror is down");
                assert!(
                    matches!(
                        err,
                        KnotProxyError::Upstream { .. } | KnotProxyError::Timeout(_),
                    ),
                    "{endpoint} was refused instead of tried: {err}",
                );
            }
        }
    }

    #[tokio::test]
    async fn an_unreachable_mirror_is_dialed_on_every_call() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mirror = mirror_at(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        drop(listener);

        for endpoint in [TREE, DIFF].into_iter().cycle().take(16) {
            let err = get(&mirror, endpoint).await.expect_err("nothing listens");
            assert!(
                matches!(
                    err,
                    KnotProxyError::Connect(_) | KnotProxyError::Transport(_)
                ),
                "{endpoint} was refused instead of tried: {err}",
            );
        }
    }

    #[tokio::test]
    async fn a_mirror_speaks_http1_so_one_reset_takes_one_call() {
        for endpoint in [TREE, DIFF] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mirror = mirror_at(&format!("https://{}", listener.local_addr().unwrap())).unwrap();
            let hello = client_hello(listener, get(&mirror, endpoint)).await;
            assert!(
                hello
                    .windows(OFFERS_HTTP1_ONLY.len())
                    .any(|w| w == OFFERS_HTTP1_ONLY),
                "{endpoint} must go out over a client that only offers http/1.1",
            );
        }
    }
}
