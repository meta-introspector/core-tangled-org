//! The repository model.

use crate::error::{Error, Result};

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
            description: text(Some(&manifest), "description"),
            manifest,
        })
    }
}
