pub mod jacquard_ext;
mod notify;
mod signer;

pub use bobbin_knot_proxy::KnotHost;
pub use notify::{CONFIRM_NOTIFY, NotifyClient, REGISTER_NOTIFY, random_notify_value};
pub use signer::ServiceSigner;

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use bobbin_runtime::Clock;

/// Ceiling on the exponential retry backoff.
const MAX_BACKOFF_SECS: i64 = 60 * 60;

/// The clock reading `retry_after_us` is written from and compared against.
pub fn now_us(clock: &dyn Clock) -> i64 {
    i64::try_from(clock.now_unix_micros().raw()).unwrap_or(i64::MAX)
}

/// 2^n seconds in micros, capped.
pub fn backoff_us(retry_count: i32) -> i64 {
    let shift = retry_count.clamp(0, 62) as u32;
    // cap before scaling; the shift alone would overflow the multiply
    (1i64 << shift).min(MAX_BACKOFF_SECS) * 1_000_000
}

/// gone means the mirror drops its copy, which a lapsed lease does too
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivateNotice {
    Changed(Vec<jacquard_common::types::did::Did>),
    Gone(Vec<jacquard_common::types::did::Did>),
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct ProxiedService {
    pub did: jacquard_common::types::did::Did,
    pub lxm: Vec<jacquard_common::types::nsid::Nsid>,
}

#[derive(Debug, Clone, Copy)]
pub struct KnotPolicy {
    pub allow_private: bool,
    pub require_https: bool,
}

impl KnotPolicy {
    pub fn safe_knot_host(&self, endpoint: &str) -> Result<KnotHost, &'static str> {
        let host = KnotHost::parse(endpoint).map_err(|_| "is not a usable base URL")?;
        if self.require_https && host.url().scheme() != "https" {
            return Err("is not https");
        }
        if !self.allow_private && host.is_blocked() {
            return Err("is a private address");
        }
        Ok(host)
    }
}

#[derive(Default)]
pub struct HostHints(Mutex<HashSet<KnotHost>>);

impl HostHints {
    pub fn note(&self, host: KnotHost) {
        let mut hosts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if hosts.len() < 1024 {
            hosts.insert(host);
        }
    }

    pub fn take(&self) -> HashSet<KnotHost> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

pub trait KnotRepoUrl {
    fn repo_url(&self, did: &str) -> String;
}

impl KnotRepoUrl for KnotHost {
    fn repo_url(&self, did: &str) -> String {
        format!("{}{}", self.url(), did)
    }
}

#[derive(Debug, Clone)]
pub struct OpsEndpoint {
    url: url::Url,
}

impl OpsEndpoint {
    pub fn parse(input: &str) -> Result<Self, String> {
        let url =
            url::Url::parse(input).map_err(|e| format!("{input:?} isn't a valid base URL: {e}"))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(format!("{input:?} must use http/https"));
        }
        if url.host_str().is_none() {
            return Err(format!("{input:?} hasn't got a host"));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(format!("{input:?} mustn't embed userinfo"));
        }
        if url.query().is_some() || url.fragment().is_some() {
            return Err(format!("{input:?} must be bareback base URL"));
        }
        let mut url = url;
        let path = url.path().trim_end_matches('/').to_owned();
        url.set_path(&path);
        Ok(Self { url })
    }

    fn joined(&self, suffix: &str) -> String {
        let mut url = self.url.clone();
        url.set_path(&format!(
            "{}/{}",
            self.url.path().trim_end_matches('/'),
            suffix
        ));
        url.to_string()
    }

    pub fn as_str(&self) -> &str {
        self.url.as_str()
    }

    pub fn xrpc(&self, nsid: &str) -> String {
        self.joined(&format!("xrpc/{nsid}"))
    }
}

impl<'de> serde::Deserialize<'de> for OpsEndpoint {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw: String = serde::Deserialize::deserialize(deserializer)?;
        OpsEndpoint::parse(&raw).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod ops_endpoint_tests {
    use super::{KnotPolicy, OpsEndpoint};

    #[test]
    fn guarded_endpoints_refuse_ip_literals_that_dns_filtering_cannot_see() {
        let policy = KnotPolicy {
            allow_private: false,
            require_https: true,
        };
        for endpoint in [
            "https://0.1.2.3",
            "https://[64:ff9b::7f00:1]",
            "https://sub.localhost",
        ] {
            assert_eq!(
                policy.safe_knot_host(endpoint).unwrap_err(),
                "is a private address"
            );
        }
    }

    #[test]
    fn a_required_https_policy_refuses_a_plain_http_knot_host() {
        let policy = KnotPolicy {
            allow_private: true,
            require_https: true,
        };
        assert_eq!(
            policy.safe_knot_host("http://knot.example").unwrap_err(),
            "is not https"
        );
        assert!(policy.safe_knot_host("https://knot.example").is_ok());
        // the dev rig runs its knots over plain http
        assert!(
            KnotPolicy {
                allow_private: true,
                require_https: false,
            }
            .safe_knot_host("http://knot.example")
            .is_ok()
        );
    }

    #[test]
    fn ops_endpoint_joins_paths_onto_good_base() {
        assert_eq!(
            OpsEndpoint::parse("https://ops.example")
                .unwrap()
                .xrpc("a.b.c"),
            "https://ops.example/xrpc/a.b.c"
        );
        assert_eq!(
            OpsEndpoint::parse("http://ops.example/")
                .unwrap()
                .xrpc("a.b.c"),
            "http://ops.example/xrpc/a.b.c"
        );
    }

    #[test]
    fn anything_else_isnt_classed_as_ops_endpoints() {
        for raw in [
            "ops.example",
            "ftp://ops.example",
            "https://user:pw@ops.example",
            "https://ops.example/?q=1",
        ] {
            assert!(OpsEndpoint::parse(raw).is_err(), "{raw} parsed");
        }
    }
}
