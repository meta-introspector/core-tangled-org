//! The repository model.

use crate::error::{Error, Result};

pub(crate) use lexicons::org_tangled::repo::manifest::Manifest as ManifestRecord;

pub(crate) const MANIFEST_COLLECTION: &str =
    <ManifestRecord as jacquard_common::types::collection::Collection>::NSID;

const MANIFEST_RKEY: &str = "self";

pub(crate) fn manifest_uri(
    repo: &jacquard_common::types::string::Did,
) -> Result<jacquard_common::types::string::AtUri> {
    jacquard_common::types::string::AtUri::from_parts_owned(
        repo.as_str(),
        MANIFEST_COLLECTION,
        MANIFEST_RKEY,
    )
    .map_err(|_| Error::invalid("repository did", repo.as_str()))
}

pub(crate) fn without_default_branch(record: &mut ManifestRecord) {
    if let Some(extra) = &mut record.extra_data {
        extra.remove("defaultBranch");
        if extra.is_empty() {
            record.extra_data = None;
        }
    }
}

/// A Tangled repository.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Repo {
    /// The DID of the repository.
    pub did: jacquard_common::types::string::Did,
    /// The DID of the owner, if the manifest has one.
    pub owner: Option<jacquard_common::types::string::Did>,
    /// The name of the repository.
    pub name: String,
    /// The AT URI of the manifest record.
    pub uri: jacquard_common::types::string::AtUri,
    /// The CID of the manifest record.
    pub cid: Option<jacquard_common::types::cid::Cid>,
    /// The host name of the knot.
    pub knot: Option<String>,
    /// The DID of the spindle: the CI server of the repository. It is a
    /// `did:web`. See [`spindle_url`](Repo::spindle_url).
    pub spindle: Option<String>,
    /// The description of the repository.
    pub description: Option<String>,
    /// The full manifest record, as JSON.
    pub manifest: serde_json::Value,
}

impl Repo {
    /// Returns the host name of the knot.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NoKnot`] if the repository has no knot.
    pub fn knot(&self) -> Result<&str> {
        self.knot.as_deref().ok_or_else(|| Error::NoKnot {
            repo: self.did.to_string(),
        })
    }

    /// Returns the URL of the spindle, with no `/` at the end.
    ///
    /// The SDK makes the URL from the `did:web` of the spindle. It does not
    /// read the DID document: the spindle makes its own DID document, and its
    /// endpoint is always the host of the DID. A host `localhost` gets
    /// `http://`. All other hosts get `https://`.
    ///
    /// # Errors
    ///
    /// - [`Error::NoSpindle`] if the repository has no spindle.
    /// - [`Error::Invalid`] if the spindle is not a `did:web` with a host and
    ///   no path.
    pub fn spindle_url(&self) -> Result<String> {
        let did = self.spindle_did().ok_or_else(|| Error::NoSpindle {
            repo: self.did.to_string(),
        })?;
        spindle_url(did)
    }

    /// Returns the DID of the spindle, or `None` if the repository has no
    /// spindle.
    pub fn spindle_did(&self) -> Option<&str> {
        self.spindle.as_deref().map(str::trim)
    }

    pub(crate) fn from_parts(
        uri: jacquard_common::types::string::AtUri,
        cid: Option<jacquard_common::types::cid::Cid>,
        knot: Option<&str>,
        manifest: serde_json::Value,
        fallback_name: Option<&str>,
    ) -> Result<Self> {
        let did = crate::util::did_of(&uri)?;
        let declaration = manifest.get("declaration");
        let text = |value: Option<&serde_json::Value>, key: &str| {
            value
                .and_then(|value| value.get(key))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        let owner = text(declaration, "owner")
            .and_then(|owner| jacquard_common::types::string::Did::new_owned(owner).ok());
        let name = text(declaration, "name")
            .or_else(|| fallback_name.map(str::to_owned))
            .unwrap_or_else(|| did.to_string());
        Ok(Self {
            did,
            owner,
            name,
            uri,
            cid,
            knot: knot.filter(|knot| !knot.is_empty()).map(str::to_owned),
            spindle: text(Some(&manifest), "spindle").filter(|spindle| !spindle.trim().is_empty()),
            description: text(Some(&manifest), "description"),
            manifest,
        })
    }
}

pub(crate) fn spindle_url(did: &str) -> Result<String> {
    let invalid = || Error::invalid("spindle did:web", did);
    let encoded = did.trim().strip_prefix("did:web:").ok_or_else(invalid)?;
    if encoded.is_empty() || encoded.contains([':', '/', '@', '?', '#']) {
        return Err(invalid());
    }
    let host = encoded.replace("%3A", ":").replace("%3a", ":");
    if host.contains('%') {
        return Err(invalid());
    }
    let local = host == "localhost" || host.starts_with("localhost:");
    let scheme = if local { "http" } else { "https" };
    crate::client::base_url(&format!("{scheme}://{host}")).map_err(|_| invalid())
}

pub(crate) fn did_for_url(url: &str) -> Result<String> {
    let parsed = url::Url::parse(url).map_err(|_| Error::invalid("spindle url", url))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| Error::invalid("spindle url", url))?;
    Ok(match parsed.port() {
        Some(port) => format!("did:web:{host}%3A{port}"),
        None => format!("did:web:{host}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spindle_dids_become_urls() {
        assert_eq!(
            spindle_url("did:web:spindle.tangled.sh").unwrap(),
            "https://spindle.tangled.sh"
        );
        assert_eq!(
            spindle_url("did:web:localhost%3A6555").unwrap(),
            "http://localhost:6555"
        );
        assert_eq!(
            spindle_url("did:web:spindle.test%3A8443").unwrap(),
            "https://spindle.test:8443"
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
            assert!(spindle_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn spindle_urls_become_dids() {
        assert_eq!(
            did_for_url("https://spindle.tangled.sh").unwrap(),
            "did:web:spindle.tangled.sh"
        );
        assert_eq!(
            did_for_url("http://localhost:6555").unwrap(),
            "did:web:localhost%3A6555"
        );
    }
}
