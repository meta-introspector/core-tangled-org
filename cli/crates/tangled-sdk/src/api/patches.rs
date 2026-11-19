//! The patch API.
//!
//! A pull request gets a new patch each time the author pushes a new version.
//! The patches never change, so this API only lists and reads them. Version 1
//! is the first patch.
//!
//! ```no_run
//! # async fn run(pulls: tangled::pulls::PullHandler) -> tangled::Result<()> {
//! let patches = pulls.patches(17);
//!
//! let latest = patches.read(tangled::patches::Version::Latest).send().await?;
//! println!(
//!     "{} -> {:?}: {}..{}",
//!     latest.source_branch().unwrap_or("?"),
//!     latest.target_branch(),
//!     latest.base()?,
//!     latest.head()?,
//! );
//! for file in patches.diff(latest.version).send().await? {
//!     println!("{file:?}");
//! }
//! # Ok(())
//! # }
//! ```

use std::fmt;
use std::future::Future;

use futures::TryStreamExt as _;
use futures::future::BoxFuture;

use crate::client::Tangled;
use crate::error::{Error, Result};
use crate::handler::{Collection, Handler, Request, Sealed};
use crate::models::pulls::{FileDiff, PATCH_COLLECTION, Patch};
use crate::models::tickets::TicketKind;
use crate::page::Page;
use crate::params::{Direction, Rkey};
use crate::resolve::RepoDid;
use crate::util::decode;

/// A version of a pull request: the number of a patch.
///
/// ```no_run
/// # async fn run(patches: tangled::patches::PatchHandler) -> tangled::Result<()> {
/// use tangled::patches::Version;
///
/// let first = patches.read(1).send().await?;
/// let latest = patches.read(Version::Latest).send().await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Version {
    /// The patch with this number. 1 is the first patch.
    Number(usize),
    /// The newest patch.
    Latest,
}

impl From<usize> for Version {
    fn from(number: usize) -> Self {
        Self::Number(number)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(number) => write!(f, "{number}"),
            Self::Latest => f.write_str("latest"),
        }
    }
}

/// The scope of a [`PatchHandler`]: the patches of one pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patches {
    repo: RepoDid,
    pull: Rkey,
}

impl Patches {
    pub(crate) fn new(repo: RepoDid, pull: Rkey) -> Self {
        Self { repo, pull }
    }
}

impl Sealed for Patches {}

impl Collection for Patches {
    type Key = Version;
    type Item = Patch;

    fn read<'a>(handler: &'a Handler<Self>, key: &'a Version) -> BoxFuture<'a, Result<Patch>> {
        Box::pin(async move {
            let mut all = list(&handler.client, &handler.scope).await?;
            let index = match *key {
                Version::Latest => all.len().checked_sub(1),
                Version::Number(number) => number.checked_sub(1).filter(|index| *index < all.len()),
            };
            match index {
                Some(index) => Ok(all.swap_remove(index)),
                None => Err(Error::NotFound {
                    what: format!(
                        "version {key} of pull request {} in {}",
                        handler.scope.pull, handler.scope.repo
                    ),
                }),
            }
        })
    }
}

/// A handler for the patches of a pull request.
///
/// Created with [`PullHandler::patches`](crate::pulls::PullHandler#method.patches).
///
/// | Call | Returns |
/// | --- | --- |
/// | [`list`](PatchHandler#method.list) | all [`Patch`]es, oldest first |
/// | [`read`](PatchHandler#method.read) | one [`Patch`] |
/// | [`diff`](PatchHandler#method.diff) | the [`FileDiff`]s of one patch |
pub type PatchHandler = Handler<Patches>;

impl Handler<Patches> {
    /// Lists all patches of the pull request, oldest first.
    pub fn list(&self) -> ListPatchesRequest {
        ListPatchesRequest {
            handler: self.clone(),
        }
    }

    /// Gets the diff of one patch: the change from its base to its head.
    pub fn diff(&self, version: impl Into<Version>) -> DiffRequest {
        DiffRequest {
            handler: self.clone(),
            version: version.into(),
        }
    }
}

/// A request that lists the patches of a pull request. Get it from
/// [`PatchHandler::list`](PatchHandler#method.list).
#[must_use]
#[derive(Clone, Debug)]
pub struct ListPatchesRequest {
    handler: PatchHandler,
}

impl ListPatchesRequest {
    /// Sends the request.
    ///
    /// # Errors
    ///
    /// - [`Error::NotFound`] if the pull request does not exist.
    /// - [`Error::WrongKind`] if the ticket is an issue.
    pub async fn send(self) -> Result<Vec<Patch>> {
        list(&self.handler.client, &self.handler.scope).await
    }
}

impl Request for ListPatchesRequest {
    type Output = Vec<Patch>;

    fn send(self) -> impl Future<Output = Result<Vec<Patch>>> + Send {
        ListPatchesRequest::send(self)
    }
}

/// A request that gets the diff of a patch. Get it from
/// [`PatchHandler::diff`](PatchHandler#method.diff).
#[must_use]
#[derive(Clone, Debug)]
pub struct DiffRequest {
    handler: PatchHandler,
    version: Version,
}

impl DiffRequest {
    /// Sends the request.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`] if the patch does not exist.
    pub async fn send(self) -> Result<Vec<FileDiff>> {
        let patch = self.handler.read(self.version).send().await?;
        diff(&self.handler.client, &patch).await
    }
}

impl Request for DiffRequest {
    type Output = Vec<FileDiff>;

    fn send(self) -> impl Future<Output = Result<Vec<FileDiff>>> + Send {
        DiffRequest::send(self)
    }
}

async fn list(client: &Tangled, scope: &Patches) -> Result<Vec<Patch>> {
    let ticket = crate::models::tickets::ticket_uri(&scope.repo, scope.pull.as_str())?;
    let pull = crate::api::tickets::get(
        client,
        &scope.repo,
        scope.pull.as_str(),
        Some(TicketKind::Pull),
    );
    let patches = async {
        let first = patches_page(client, ticket, None).await?;
        first.into_stream(client).try_collect::<Vec<Patch>>().await
    };
    let (pull, mut patches) = futures::try_join!(pull, patches)?;
    let target = pull.target_branch().map(str::to_owned);
    for (index, patch) in patches.iter_mut().enumerate() {
        patch.version = index + 1;
        patch.target_branch.clone_from(&target);
    }
    Ok(patches)
}

async fn diff(client: &Tangled, patch: &Patch) -> Result<Vec<FileDiff>> {
    let output = client
        .xrpc(&lexicons::sh_tangled::git::temp2::get_diff::GetDiff {
            base_repo: patch.repo()?,
            base_commit: jacquard_common::SmolStr::new(patch.base()?.to_string()),
            head_repo: patch.head_repo()?,
            head_commit: jacquard_common::SmolStr::new(patch.head()?.to_string()),
        })
        .await?;
    Ok(output.diffs)
}

fn patches_page(
    client: &Tangled,
    ticket: jacquard_common::types::string::AtUri,
    cursor: Option<String>,
) -> BoxFuture<'_, Result<Page<Patch>>> {
    Box::pin(async move {
        let output = client
            .xrpc(
                &lexicons::org_tangled::temp::review::list_patches::ListPatches {
                    ticket: ticket.clone(),
                    cursor: cursor.map(jacquard_common::SmolStr::new),
                    offset: None,
                    limit: None,
                    order: Some(jacquard_common::SmolStr::new_static(
                        Direction::Ascending.as_str(),
                    )),
                },
            )
            .await?;
        let items = output
            .items
            .into_iter()
            .map(|item| {
                Ok(Patch {
                    uri: item.uri,
                    cid: item.cid,
                    record: decode(PATCH_COLLECTION, &item.value)?,
                    version: 0,
                    target_branch: None,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let cursor = output.cursor.map(|cursor| cursor.to_string());
        Ok(Page::with_next(
            items,
            cursor,
            None,
            move |client: &Tangled, cursor: String| {
                let ticket = ticket.clone();
                patches_page(client, ticket, Some(cursor))
            },
        ))
    })
}
