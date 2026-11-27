//! Conversions between a `did:web` and the host of its service.
//!
//! Knots and spindles have a `did:web` that names their host. A port is
//! encoded as `%3A`. The SDK does not read the DID document: the service is
//! always at the host of its DID.
//!
//! ```
//! use tangled::did_web;
//!
//! let did = did_web::from_host("localhost:6555")?;
//! assert_eq!(did.as_str(), "did:web:localhost%3A6555");
//! assert_eq!(did_web::to_host(did.as_str())?, "localhost:6555");
//! assert_eq!(did_web::to_url(did.as_str())?, "http://localhost:6555");
//!
//! let did = did_web::from_host("https://knot.example.com/")?;
//! assert_eq!(did.as_str(), "did:web:knot.example.com");
//! assert_eq!(did_web::to_url(did.as_str())?, "https://knot.example.com");
//! # Ok::<(), tangled::Error>(())
//! ```

use crate::error::{Error, Result};

const PREFIX: &str = "did:web:";

/// Returns the `did:web` of a host.
///
/// `host` is a host name, a host name and a port, or an `http` or `https`
/// URL with no path.
///
/// # Errors
///
/// Returns [`Error::Invalid`] if `host` is not one of these.
pub fn from_host(host: &str) -> Result<jacquard_common::types::string::Did> {
    let invalid = || Error::invalid("did:web host", host);
    let url = parse(host).ok_or_else(invalid)?;
    let name = url.host_str().ok_or_else(invalid)?;
    let did = match url.port() {
        Some(port) => format!("{PREFIX}{name}%3A{port}"),
        None => format!("{PREFIX}{name}"),
    };
    jacquard_common::types::string::Did::new_owned(&did).map_err(|_| invalid())
}

/// Returns the host of a `did:web`, with its port if it has one.
///
/// # Errors
///
/// Returns [`Error::Invalid`] if `did` is not a `did:web` with a host and no
/// path.
pub fn to_host(did: &str) -> Result<String> {
    let invalid = || Error::invalid("did:web", did);
    let encoded = did.trim().strip_prefix(PREFIX).ok_or_else(invalid)?;
    if encoded.contains([':', '/', '@', '?', '#']) {
        return Err(invalid());
    }
    let host = encoded.replace("%3A", ":").replace("%3a", ":");
    if host.contains('%') {
        return Err(invalid());
    }
    let url = parse(&host).ok_or_else(invalid)?;
    let name = url.host_str().ok_or_else(invalid)?;
    Ok(match url.port() {
        Some(port) => format!("{name}:{port}"),
        None => name.to_owned(),
    })
}

/// Returns the URL of the service of a `did:web`, with no `/` at the end.
///
/// A host `localhost` gets `http://`. All other hosts get `https://`.
///
/// # Errors
///
/// Returns [`Error::Invalid`] if `did` is not a `did:web` with a host and no
/// path.
pub fn to_url(did: &str) -> Result<String> {
    let host = to_host(did)?;
    let local = host == "localhost" || host.starts_with("localhost:");
    let scheme = if local { "http" } else { "https" };
    Ok(format!("{scheme}://{host}"))
}

fn parse(input: &str) -> Option<url::Url> {
    let input = input.trim();
    let url = if input.contains("://") {
        url::Url::parse(input)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https"))?
    } else {
        url::Url::parse(&format!("https://{input}")).ok()?
    };
    let bare = url.host_str().is_some_and(|host| !host.is_empty())
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    bare.then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_become_dids() {
        for (host, did) in [
            ("spindle.tangled.sh", "did:web:spindle.tangled.sh"),
            ("Knot.Example.com", "did:web:knot.example.com"),
            ("localhost:6555", "did:web:localhost%3A6555"),
            ("https://spindle.tangled.sh", "did:web:spindle.tangled.sh"),
            ("https://knot.test/", "did:web:knot.test"),
            ("http://localhost:6555", "did:web:localhost%3A6555"),
            ("https://knot.test:443", "did:web:knot.test"),
        ] {
            assert_eq!(from_host(host).unwrap().as_str(), did, "{host}");
        }
        for bad in [
            "",
            "knot test",
            "https://knot.test/path",
            "https://knot.test/?a=b",
            "https://user@knot.test",
            "ftp://knot.test",
        ] {
            assert!(from_host(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn dids_become_hosts_and_urls() {
        assert_eq!(
            to_url("did:web:spindle.tangled.sh").unwrap(),
            "https://spindle.tangled.sh"
        );
        assert_eq!(
            to_url("did:web:localhost%3A6555").unwrap(),
            "http://localhost:6555"
        );
        assert_eq!(
            to_url("did:web:spindle.test%3A8443").unwrap(),
            "https://spindle.test:8443"
        );
        assert_eq!(
            to_host(" did:web:knot.test%3a8443 ").unwrap(),
            "knot.test:8443"
        );
        for bad in [
            "",
            "did:plc:abc",
            "did:web:",
            "did:web:spindle.test:path",
            "did:web:spindle.test/x",
            "did:web:spindle%20test",
            "https://spindle.test",
        ] {
            assert!(to_host(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_did_comes_back_from_its_host() {
        for did in ["did:web:knot.test", "did:web:localhost%3A6555"] {
            assert_eq!(from_host(&to_host(did).unwrap()).unwrap().as_str(), did);
        }
    }
}
