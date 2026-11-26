//! The repository API.
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance();
//! let repo = tangled.repo(tangled.resolve_repo("tangled.org", "core").await?);
//!
//! let info = repo.get().send().await?;
//! println!("{} is on the knot {}", info.name, info.knot()?);
//!
//! let open = repo.issues().list().send().await?;
//! let labels = repo.labels().list().send().await?;
//! # Ok(())
//! # }
//! ```

use std::future::Future;

use crate::client::Tangled;
use crate::error::Result;
use crate::handler::{Handler, Request};
use crate::resolve::RepoDid;
use crate::write::{WritePolicy, Writer};

/// The scope of a [`RepoHandler`]: one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    did: RepoDid,
}

impl Repo {
    pub(crate) fn new(did: RepoDid) -> Self {
        Self { did }
    }
}

/// A handler for one repository.
///
/// Created with [`Tangled::repo`].
pub type RepoHandler = Handler<Repo>;

impl Handler<Repo> {
    /// Returns the DID of the repository.
    pub fn did(&self) -> &RepoDid {
        &self.scope.did
    }

    /// Gets the repository record.
    ///
    /// ```no_run
    /// # async fn run(repo: tangled::repos::RepoHandler) -> tangled::Result<()> {
    /// let info = repo.get().send().await?;
    /// println!("{}: {:?}", info.name, info.description);
    /// # Ok(())
    /// # }
    /// ```
    pub fn get(&self) -> GetRepoRequest {
        GetRepoRequest {
            handler: self.clone(),
        }
    }

    /// Creates an [`IssueHandler`](crate::issues::IssueHandler) for the issues
    /// of the repository.
    pub fn issues(&self) -> crate::issues::IssueHandler {
        self.with(crate::issues::Issues::new(self.scope.did.clone()))
    }

    /// Creates a [`PullHandler`](crate::pulls::PullHandler) for the pull
    /// requests of the repository.
    pub fn pulls(&self) -> crate::pulls::PullHandler {
        self.with(crate::pulls::Pulls::new(self.scope.did.clone()))
    }

    /// Creates a [`LabelHandler`](crate::labels::LabelHandler) for the label
    /// definitions of the repository.
    pub fn labels(&self) -> crate::labels::LabelHandler {
        self.with(crate::labels::Labels::new(self.scope.did.clone()))
    }

    /// Creates a [`PipelineHandler`](crate::pipelines::PipelineHandler) for
    /// the CI pipelines of the repository. The calls go to the spindle that
    /// the repository names.
    ///
    /// ```no_run
    /// # async fn run(repo: tangled::repos::RepoHandler) -> tangled::Result<()> {
    /// let newest = repo.pipelines().list().per_page(5).send().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn pipelines(&self) -> crate::pipelines::PipelineHandler {
        self.with(crate::pipelines::Pipelines::new(self.scope.did.clone()))
    }

    /// Makes an event builder for the repository. Needs the `events` feature.
    ///
    /// ```no_run
    /// use futures::TryStreamExt as _;
    /// # async fn run(repo: tangled::repos::RepoHandler) -> tangled::Result<()> {
    /// let mut stream = repo.events().subscribe().await?;
    /// while let Some(event) = stream.try_next().await? {
    ///     println!("{event:?}");
    /// }
    /// # Ok(())
    /// # }
    /// ```
    #[cfg(feature = "events")]
    pub fn events(&self) -> crate::events::Events {
        crate::events::Events::for_repo(&self.scope.did)
    }
}

/// A request that gets a repository record. Get it from
/// [`RepoHandler::get`](RepoHandler#method.get).
#[must_use]
#[derive(Clone, Debug)]
pub struct GetRepoRequest {
    handler: RepoHandler,
}

impl GetRepoRequest {
    /// Sends the request. The resolver of the client keeps the result.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`](crate::Error::NotFound) if the repository
    /// does not exist.
    pub async fn send(self) -> Result<crate::models::Repo> {
        let resolver = self.handler.client.resolver();
        resolver.purge_repo_record(&self.handler.scope.did).await;
        resolver.lookup_repo(&self.handler.scope.did).await
    }
}

impl Request for GetRepoRequest {
    type Output = crate::models::Repo;

    fn send(self) -> impl Future<Output = Result<crate::models::Repo>> + Send {
        GetRepoRequest::send(self)
    }
}

pub(crate) async fn writer<'c>(
    client: &'c Tangled,
    repo: &RepoDid,
    policy: Option<WritePolicy>,
) -> Result<Writer<'c>> {
    client.credentials()?;
    let record = client.resolver().lookup_repo(repo).await?;
    let writer = client.writer(record.knot()?)?;
    Ok(match policy {
        Some(policy) => writer.policy(policy),
        None => writer,
    })
}
