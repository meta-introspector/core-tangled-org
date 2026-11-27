//! The patch API.
//!
//! A pull request gets a new patch each time the author pushes a new version.
//! The patches never change, so this API only reads them. Version 0 is the first
//! patch.
//!
//! This page shows all the calls on the patches of a pull request. Get a
//! [`PatchHandler`] with
//! [`PullHandler::patches`](crate::pulls::PullHandler#method.patches).
//!
//! # Read
//!
//! Read one version of the code, or the newest version with `latest`. A patch
//! names its base and head commits.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let latest = repo
//!     .pulls()
//!     .patches(17)
//!     .latest()
//!     .send()
//!     .await?;
//! println!("version {}: {}..{}", latest.version, latest.base()?, latest.head()?);
//! # Ok(())
//! # }
//! ```
//!
//! # List
//!
//! List all the versions of a pull request, oldest first.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let versions = repo
//!     .pulls()
//!     .patches(17)
//!     .list()
//!     .send()
//!     .await?;
//! for patch in &versions {
//!     println!("version {} from {:?}", patch.version, patch.source_branch());
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Diff
//!
//! Get the changed files of one version from the knot.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let files = repo
//!     .pulls()
//!     .patches(17)
//!     .diff(1)
//!     .send()
//!     .await?;
//! for file in &files {
//!     println!("{} -> {}", file.lhs_src.path, file.rhs_src.path);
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
/// let first = patches.read(0).send().await?;
/// let latest = patches.read(Version::Latest).send().await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Version {
    /// The patch with this number. 0 is the first patch.
    Number(usize),
    /// The newest patch. Reading it gets only the newest patch from the
    /// server, not all patches.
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
            let found = match *key {
                Version::Latest => latest(&handler.client, &handler.scope).await?,
                Version::Number(number) => {
                    numbered(&handler.client, &handler.scope, number).await?
                }
            };
            match found {
                Some(patch) => Ok(patch),
                None => Err(Error::NotFound {
                    item: format!(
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
/// | [`latest`](PatchHandler#method.latest) | the newest [`Patch`] |
/// | [`diff`](PatchHandler#method.diff) | the [`FileDiff`]s of one patch |
pub type PatchHandler = Handler<Patches>;

impl Handler<Patches> {
    /// Lists all patches of the pull request, oldest first.
    pub fn list(&self) -> ListPatchesRequest {
        ListPatchesRequest {
            handler: self.clone(),
        }
    }

    /// Reads the newest patch. This is the same as
    /// [`read(Version::Latest)`](Handler::read).
    pub fn latest(&self) -> crate::handler::ReadRequest<Patches> {
        self.read(Version::Latest)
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
    /// Sends the request. The list is empty if the pull request does not
    /// exist, or if the ticket is an issue.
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
    let first = patches_page(client, ticket, None).await?;
    let mut patches = first
        .into_stream(client)
        .try_collect::<Vec<Patch>>()
        .await?;
    for (index, patch) in patches.iter_mut().enumerate() {
        patch.version = index;
    }
    Ok(patches)
}

async fn one(
    client: &Tangled,
    scope: &Patches,
    order: Direction,
    offset: Option<i64>,
) -> Result<(Option<Patch>, Option<i64>)> {
    let request = lexicons::org_tangled::temp::review::list_patches::ListPatches {
        ticket: crate::models::tickets::ticket_uri(&scope.repo, scope.pull.as_str())?,
        cursor: None,
        offset,
        limit: Some(1),
        order: Some(jacquard_common::SmolStr::new_static(order.as_str())),
    };
    let output = client.xrpc(&request).await?;
    let patch = output.items.into_iter().next().map(patch_of).transpose()?;
    Ok((patch, output.total))
}

async fn latest(client: &Tangled, scope: &Patches) -> Result<Option<Patch>> {
    let (Some(mut patch), total) = one(client, scope, Direction::Descending, None).await? else {
        return Ok(None);
    };
    match total.and_then(|total| usize::try_from(total).ok()) {
        Some(count) => {
            patch.version = count.saturating_sub(1);
            Ok(Some(patch))
        }
        None => Ok(list(client, scope).await?.pop()),
    }
}

async fn numbered(client: &Tangled, scope: &Patches, number: usize) -> Result<Option<Patch>> {
    let Ok(offset) = i64::try_from(number) else {
        return Ok(None);
    };
    let (patch, _) = one(client, scope, Direction::Ascending, Some(offset)).await?;
    Ok(patch.map(|patch| Patch {
        version: number,
        ..patch
    }))
}

fn patch_of(item: lexicons::org_tangled::temp::review::list_patches::ListItem) -> Result<Patch> {
    Ok(Patch {
        uri: item.uri,
        cid: item.cid,
        record: decode(PATCH_COLLECTION, &item.value)?,
        version: 0,
    })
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
            .map(patch_of)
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
