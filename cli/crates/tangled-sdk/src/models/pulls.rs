//! The pull request and patch models.
//!
//! A pull request is a [`Ticket`] with a target branch, plus its [`Patch`]es.
//!
//! A patch is an `org.tangled.review.patch` record. It belongs to one ticket,
//! and lives in the same repository. It has a base commit and a head commit.
//! The code of the patch is the change from the base to the head.
//!
//! A pull request gets a new patch each time the author pushes a new version.
//! The patches never change. [`PatchHandler`](crate::patches::PatchHandler)
//! lists and reads them. Version 1 is the first patch.
//!
//! If the head is in a fork, the `source` of the record has the DID of the
//! fork.

use std::ops::Deref;

use crate::error::Result;
use crate::models::Ticket;

/// The `org.tangled.review.patch` record, as the lexicon generates it.
pub use lexicons::org_tangled::review::patch::Patch as PatchRecord;

/// The diff of one file.
/// [`PatchHandler::diff`](crate::patches::PatchHandler#method.diff) returns these.
pub use lexicons::sh_tangled::git::FileDiff;

/// The NSID of the patch collection.
pub const PATCH_COLLECTION: &str =
    <PatchRecord as jacquard_common::types::collection::Collection>::NSID;

/// A patch record and its address.
///
/// The serialized form has the record under `value`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Patch {
    /// The AT URI of the patch record.
    pub uri: jacquard_common::types::string::AtUri,
    /// The CID of the patch record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cid: Option<jacquard_common::types::cid::Cid>,
    /// The patch record.
    #[serde(rename = "value")]
    pub record: PatchRecord,
    /// The version of the patch in its pull request. Version 1 is the first
    /// patch.
    #[serde(default)]
    pub version: usize,
    /// The target branch of the pull request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_branch: Option<String>,
}

impl Patch {
    /// Returns the base commit.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`](crate::Error::Invalid) if the record does not have a valid SHA-1
    /// or SHA-256 object ID.
    pub fn base(&self) -> Result<gix_hash::ObjectId> {
        crate::util::object_id("base object id", &self.record.base.oid)
    }

    /// Returns the head commit.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`](crate::Error::Invalid) if the record does not have a valid SHA-1
    /// or SHA-256 object ID.
    pub fn head(&self) -> Result<gix_hash::ObjectId> {
        crate::util::object_id("head object id", &self.record.head.oid)
    }

    /// Returns the target branch of the pull request.
    pub fn target_branch(&self) -> Option<&str> {
        self.target_branch.as_deref()
    }

    /// Returns the branch of the head commit, if the record has one.
    pub fn source_branch(&self) -> Option<&str> {
        self.record
            .source
            .as_ref()
            .map(|source| source.branch.as_str())
    }

    /// Returns the DID of the repository of the pull request.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`](crate::Error::Invalid) if the authority of the AT URI is not a DID.
    pub fn repo(&self) -> Result<jacquard_common::types::string::Did> {
        crate::util::did_of(&self.uri)
    }

    /// Returns the DID of the repository that has the head commit.
    ///
    /// This is the fork if the patch has a `source`. If not, it is the
    /// repository of the pull request.
    pub fn head_repo(&self) -> Result<jacquard_common::types::string::Did> {
        match &self.record.source {
            Some(source) => Ok(source.repo.clone()),
            None => self.repo(),
        }
    }
}

/// A pull request: a [`Ticket`] with a target branch.
///
/// `Pull` dereferences to [`Ticket`]. It serializes the same as the ticket.
/// Get its versions with
/// [`PullHandler::patches`](crate::pulls::PullHandler#method.patches).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Pull {
    /// The ticket of the pull request.
    pub ticket: Ticket,
}

impl Deref for Pull {
    type Target = Ticket;

    fn deref(&self) -> &Ticket {
        &self.ticket
    }
}

impl From<Pull> for Ticket {
    fn from(pull: Pull) -> Self {
        pull.ticket
    }
}
