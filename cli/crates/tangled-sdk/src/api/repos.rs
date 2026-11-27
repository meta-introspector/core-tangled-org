//! The repository API.
//!
//! This page shows all the calls on a repository. Get a [`RepoHandler`] with
//! [`Tangled::repo`]. It takes the DID of the repository. To find the DID from the
//! owner and the name, use [`Tangled::resolve_repo`].
//!
//! # Resolve
//!
//! Find the DID of a repository from its owner and its name, then get the
//! handler of that repository.
//!
//! ```no_run
//! use tangled::Tangled;
//!
//! # async fn run(tangled: Tangled) -> tangled::Result<()> {
//! let did = tangled
//!     .resolve_repo("tangled.org", "core")
//!     .await?;
//! let repo = tangled.repo(did);
//! println!("{repo:?}");
//! # Ok(())
//! # }
//! ```
//!
//! # Read
//!
//! Get the repository from the appview: its name, its knot, its spindle and its
//! manifest.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let info = repo
//!     .get()
//!     .send()
//!     .await?;
//! println!("{} on {}", info.name, info.knot()?);
//! # Ok(())
//! # }
//! ```
//!
//! # Update
//!
//! Change the manifest of the repository. It needs the account of the owner. An
//! empty value removes the field.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let written = repo
//!     .update()
//!     .description("A git forge")
//!     .website("https://tangled.org")
//!     .add_topics(["git", "atproto"])
//!     .send()
//!     .await?;
//! println!("changed {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Issues, pull requests, comments, labels and pipelines
//!
//! A repository handler makes the handlers for the parts of the repository.
//! Making a handler sends no request.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let issues = repo.issues();
//! let pulls = repo.pulls();
//! let open = issues.list().send().await?;
//! let merged = pulls
//!     .list()
//!     .states([tangled::models::TicketState::Completed])
//!     .send()
//!     .await?;
//! println!("{} open issues, {} merged pulls", open.items.len(), merged.items.len());
//! # Ok(())
//! # }
//! ```
//!
//! # Events
//!
//! Follow the changes to the repository as they happen. This needs the `events`
//! feature. See [`events`](crate::events).
//!
//! ```no_run
//! # #[cfg(feature = "events")]
//! use futures::StreamExt as _;
//! # #[cfg(feature = "events")]
//! use tangled::repos::RepoHandler;
//!
//! # #[cfg(feature = "events")]
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let mut stream = repo
//!     .events()
//!     .subscribe()
//!     .await?;
//! while let Some(event) = stream.next().await {
//!     println!("{:?}", event?);
//! }
//! # Ok(())
//! # }
//! ```

use std::future::Future;

use crate::client::Tangled;
use crate::error::{Error, Result};
use crate::handler::{Handler, Request};
use crate::models::repos::{MANIFEST_COLLECTION, ManifestRecord};
use crate::resolve::RepoDid;
use crate::write::{WritePolicy, Writer, Written};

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

    /// Changes the manifest of the repository: its description, website,
    /// spindle and topics. Only the owner can change it.
    ///
    /// The SDK reads the manifest from the knot, applies the changes, and
    /// writes it back. Then it removes the repository record from the cache
    /// of the resolver, so the next lookup gets the new manifest.
    ///
    /// ```no_run
    /// # async fn run(repo: tangled::repos::RepoHandler) -> tangled::Result<()> {
    /// repo.update()
    ///     .description("A git forge on atproto")
    ///     .add_topics(["git", "atproto"])
    ///     .send()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn update(&self) -> UpdateRepoBuilder {
        UpdateRepo::builder(self.client.clone(), self.scope.did.clone())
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

    /// Creates a [`CommentHandler`](crate::comments::CommentHandler) for the
    /// comments of the repository. To list the comments of a ticket, use
    /// `comments()` on [`issues`](Self::issues) or [`pulls`](Self::pulls).
    pub fn comments(&self) -> crate::comments::CommentHandler {
        self.with(crate::comments::Comments::new(self.scope.did.clone()))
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

/// A request that changes the manifest of a repository. Get it from
/// [`RepoHandler::update`](RepoHandler#method.update).
///
/// An empty string removes the description, the website or the spindle.
#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a change to the manifest of a repository. Set the
        /// changes, then call `send()`. This needs the account of the owner.
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
    on(String, into),
)]
pub(crate) struct UpdateRepo {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    /// Sets the description. An empty description removes it.
    description: Option<String>,
    /// Sets the website. An empty website removes it.
    website: Option<String>,
    /// Sets the spindle: the CI server of the repository. It is a `did:web`,
    /// the host name of the spindle or its URL. An empty spindle removes it.
    spindle: Option<String>,
    /// Sets the topics. This removes the topics that are not in the list.
    #[builder(with = |topics: impl IntoIterator<Item = impl Into<String>>| {
        topics.into_iter().map(Into::into).collect()
    })]
    topics: Option<Vec<String>>,
    /// Adds topics. A topic that the repository has already does not change.
    #[builder(with = |topics: impl IntoIterator<Item = impl Into<String>>| {
        topics.into_iter().map(Into::into).collect()
    })]
    add_topics: Option<Vec<String>>,
    /// Removes topics.
    #[builder(with = |topics: impl IntoIterator<Item = impl Into<String>>| {
        topics.into_iter().map(Into::into).collect()
    })]
    remove_topics: Option<Vec<String>>,
    /// Sets the write policy of this request. The default is the policy of
    /// the client.
    policy: Option<WritePolicy>,
}

impl UpdateRepo {
    fn is_empty(&self) -> bool {
        self.description.is_none()
            && self.website.is_none()
            && self.spindle.is_none()
            && self.topics.is_none()
            && self.add_topics.is_none()
            && self.remove_topics.is_none()
    }

    async fn run(self) -> Result<Written> {
        if self.is_empty() {
            return Err(Error::request(MANIFEST_COLLECTION, "no changes requested"));
        }
        let writer = writer(&self.client, &self.repo, self.policy).await?;
        let uri = crate::models::repos::manifest_uri(self.repo.as_did())?;
        let current = writer.read(&uri).await?;
        let mut record: ManifestRecord = crate::util::decode(MANIFEST_COLLECTION, &current.value)?;
        crate::models::repos::without_default_branch(&mut record);
        let before = record.clone();
        self.apply(&mut record)?;
        if record == before {
            return Err(Error::Unchanged {
                uri: uri.to_string(),
            });
        }
        let next = crate::tickets::record_value(&record)?;
        let written = writer.edit_from(current, &next).await;
        self.client.resolver().purge_repo_record(&self.repo).await;
        written
    }

    fn apply(&self, record: &mut ManifestRecord) -> Result<()> {
        if let Some(description) = &self.description {
            record.description = present(description).map(jacquard_common::SmolStr::from);
        }
        if let Some(website) = &self.website {
            record.website = present(website).map(website_uri).transpose()?;
        }
        if let Some(spindle) = &self.spindle {
            record.spindle = present(spindle).map(spindle_did).transpose()?;
        }
        let trimmed = |topic: &String| topic.trim().to_owned();
        let mut topics: Vec<String> = match &self.topics {
            Some(next) => next.iter().map(trimmed).collect(),
            None => record
                .topics
                .take()
                .into_iter()
                .flatten()
                .map(String::from)
                .collect(),
        };
        topics.extend(self.add_topics.iter().flatten().map(trimmed));
        if let Some(gone) = &self.remove_topics {
            let gone: Vec<String> = gone.iter().map(trimmed).collect();
            topics.retain(|topic| !gone.contains(&trimmed(topic)));
        }
        let mut seen = std::collections::HashSet::new();
        topics.retain(|topic| !topic.trim().is_empty() && seen.insert(trimmed(topic)));
        record.topics = (!topics.is_empty()).then(|| {
            topics
                .into_iter()
                .map(jacquard_common::SmolStr::from)
                .collect()
        });
        Ok(())
    }
}

crate::handler::request!(UpdateRepoBuilder, update_repo_builder, Written);

fn present(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn website_uri(website: String) -> Result<jacquard_common::types::uri::UriValue> {
    let website = url::Url::parse(&website).map_or(website, String::from);
    jacquard_common::types::uri::UriValue::new_owned(&website)
        .map_err(|_| Error::invalid("website", website))
}

fn spindle_did(spindle: String) -> Result<jacquard_common::types::string::Did> {
    match spindle.starts_with("did:") {
        true => jacquard_common::types::string::Did::new_owned(&spindle)
            .map_err(|_| Error::invalid("spindle did", spindle)),
        false => crate::did_web::from_host(&spindle),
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
