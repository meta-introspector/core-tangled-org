use jacquard_common::BosStr;
use jacquard_common::types::nsid::Nsid;
use thiserror::Error;
use url::{Host, Url};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    Http,
    Https,
}

impl std::fmt::Display for Scheme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Scheme::Http => "http",
            Scheme::Https => "https",
        })
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct KnotHost(Url);

#[derive(Clone, Debug, Error)]
pub enum KnotHostError {
    #[error("empty host")]
    Empty,
    #[error("parse: {0}")]
    Parse(url::ParseError),
    #[error("scheme must be http or https, got {0}")]
    BadScheme(String),
    #[error("host has no authority")]
    NoAuthority,
}

impl KnotHost {
    pub fn parse(raw: &str) -> Result<Self, KnotHostError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(KnotHostError::Empty);
        }
        let candidate = if trimmed.contains("://") {
            trimmed.to_owned()
        } else {
            format!("https://{trimmed}")
        };
        let mut url = Url::parse(&candidate).map_err(KnotHostError::Parse)?;
        match url.scheme() {
            "http" | "https" => {}
            other => return Err(KnotHostError::BadScheme(other.to_owned())),
        }
        if url.host().is_none() {
            return Err(KnotHostError::NoAuthority);
        }
        url.set_path("/");
        url.set_query(None);
        url.set_fragment(None);
        let _ = url.set_username("");
        let _ = url.set_password(None);
        Ok(Self(url))
    }

    pub fn from_parts(scheme: Scheme, host: &str) -> Result<Self, KnotHostError> {
        Self::parse(&format!("{scheme}://{host}/"))
    }

    pub fn url(&self) -> &Url {
        &self.0
    }

    pub fn xrpc_url<S: BosStr + AsRef<str>>(&self, nsid: &Nsid<S>) -> Url {
        let mut url = self.0.clone();
        url.set_path(&format!("/xrpc/{}", nsid.as_ref()));
        url
    }

    pub(crate) fn is_blocked(&self) -> bool {
        netguard::blocked_literal(&self.0).is_some()
            || matches!(self.0.host(), Some(Host::Domain(name)) if is_loopback_domain(name))
    }
}

fn is_loopback_domain(name: &str) -> bool {
    name.eq_ignore_ascii_case("localhost")
        || name
            .rsplit_once('.')
            .is_some_and(|(_, label)| label.eq_ignore_ascii_case("localhost"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::nsid;

    #[test]
    fn parses_bare_host_as_https() {
        let host = KnotHost::parse("oyster.cafe").unwrap();
        assert_eq!(host.url().as_str(), "https://oyster.cafe/");
    }

    #[test]
    fn parses_explicit_scheme() {
        let host = KnotHost::parse("http://127.0.0.1:5555").unwrap();
        assert_eq!(host.url().as_str(), "http://127.0.0.1:5555/");
    }

    #[test]
    fn strips_path_query_fragment() {
        let host = KnotHost::parse("https://nel.pet/some/path?x=1#y").unwrap();
        assert_eq!(host.url().as_str(), "https://nel.pet/");
    }

    #[test]
    fn strips_userinfo() {
        let host = KnotHost::parse("https://attacker:secret@oyster.cafe/").unwrap();
        assert_eq!(host.url().as_str(), "https://oyster.cafe/");
        assert!(host.url().username().is_empty());
        assert!(host.url().password().is_none());
    }

    #[test]
    fn strips_userinfo_only_username() {
        let host = KnotHost::parse("https://nel@nel.pet").unwrap();
        assert_eq!(host.url().as_str(), "https://nel.pet/");
        assert!(host.url().username().is_empty());
    }

    #[test]
    fn rejects_bad_scheme() {
        let err = KnotHost::parse("ftp://oyster.cafe").unwrap_err();
        assert!(matches!(err, KnotHostError::BadScheme(s) if s == "ftp"));
    }

    #[test]
    fn rejects_empty() {
        assert!(matches!(
            KnotHost::parse("   ").unwrap_err(),
            KnotHostError::Empty,
        ));
    }

    #[test]
    fn xrpc_url_appends_nsid() {
        let host = KnotHost::parse("oyster.cafe").unwrap();
        let url = host.xrpc_url(&nsid("sh.tangled.repo.blob"));
        assert_eq!(
            url.as_str(),
            "https://oyster.cafe/xrpc/sh.tangled.repo.blob",
        );
    }

    #[test]
    fn dns_names_are_not_classified() {
        let host = KnotHost::parse("https://oyster.cafe").unwrap();
        assert!(!host.is_blocked());
    }

    #[test]
    fn flags_localhost_domain() {
        let host = KnotHost::parse("http://localhost").unwrap();
        assert!(host.is_blocked());
    }

    #[test]
    fn flags_localhost_subdomain() {
        let host = KnotHost::parse("http://internal.localhost").unwrap();
        assert!(host.is_blocked());
    }

    #[test]
    fn flags_localhost_case_insensitive() {
        let host = KnotHost::parse("http://LOCALHOST").unwrap();
        assert!(host.is_blocked());
    }

    #[test]
    fn does_not_flag_domain_merely_containing_localhost() {
        let host = KnotHost::parse("https://localhost.attacker.example").unwrap();
        assert!(!host.is_blocked());
    }
}
