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
//! lists and reads them. Version 0 is the first patch.
//!
//! If the head is in a fork, the `source` of the record has the DID of the
//! fork.

use std::fmt;
use std::ops::Deref;
use std::str::FromStr;

use crate::error::{Error, Result};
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
    /// The version of the patch in its pull request. Version 0 is the first
    /// patch.
    #[serde(default)]
    pub version: usize,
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

/// How [`PullHandler::merge`](crate::pulls::PullHandler#method.merge) puts the
/// commits of a pull request on the target branch.
///
/// ```
/// use tangled::models::MergeStyle;
///
/// assert_eq!(MergeStyle::default(), MergeStyle::Rebase);
/// assert_eq!("merge".parse::<MergeStyle>().unwrap(), MergeStyle::Merge);
/// assert_eq!(MergeStyle::Rebase.as_str(), "rebase");
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MergeStyle {
    /// Puts the commits of the pull request on top of the target branch, one by
    /// one.
    #[default]
    Rebase,
    /// Makes a merge commit that has the target branch and the head of the pull
    /// request as its parents.
    Merge,
    #[doc(hidden)]
    RebaseMerge,
    #[doc(hidden)]
    SquashRebase,
    #[doc(hidden)]
    SquashRebaseMerge,
    #[doc(hidden)]
    FastForwardOnly,
}

impl MergeStyle {
    /// The styles that the server can do now.
    pub const ALL: [Self; 2] = [Self::Rebase, Self::Merge];

    /// Returns the value of the style in the `sh.tangled.git.mergeCommit`
    /// request, for example `rebase`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rebase => "rebase",
            Self::Merge => "merge",
            Self::RebaseMerge => "rebase-merge",
            Self::SquashRebase => "squash-rebase",
            Self::SquashRebaseMerge => "squash-rebase-merge",
            Self::FastForwardOnly => "fast-forward-only",
        }
    }
}

impl fmt::Display for MergeStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MergeStyle {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        match value.to_ascii_lowercase().as_str() {
            "rebase" => Ok(Self::Rebase),
            "merge" => Ok(Self::Merge),
            "rebase-merge" => Ok(Self::RebaseMerge),
            "squash-rebase" => Ok(Self::SquashRebase),
            "squash-rebase-merge" => Ok(Self::SquashRebaseMerge),
            "fast-forward-only" => Ok(Self::FastForwardOnly),
            _ => Err(Error::invalid("merge style", value)),
        }
    }
}

impl serde::Serialize for MergeStyle {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for MergeStyle {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}
