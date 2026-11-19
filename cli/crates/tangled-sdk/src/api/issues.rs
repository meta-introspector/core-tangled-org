//! The issue API.
//!
//! An issue is a [`Ticket`](crate::models::Ticket) with no target branch. See
//! [`models::tickets`](crate::models::tickets) for what a ticket is. The calls
//! to list, change, close and reopen issues are in [`tickets`](crate::tickets).
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance();
//! let issues = tangled.repo(tangled.resolve_repo("tangled.org", "core").await?).issues();
//!
//! let issue = issues.read(42).send().await?;
//! println!("{} by {}", issue.title(), issue.author.name());
//! # Ok(())
//! # }
//! ```

use futures::future::BoxFuture;

use crate::api::tickets::{self, TicketScope, read_ticket};
use crate::client::Tangled;
use crate::error::Result;
use crate::handler::{Collection, Deletable, Handler, Sealed};
use crate::models::Issue;
use crate::models::tickets::TICKET_COLLECTION;
use crate::params::Rkey;
use crate::resolve::RepoDid;
use crate::write::{WritePolicy, Written};

/// The scope of an [`IssueHandler`]: the issues of one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issues {
    repo: RepoDid,
}

impl Issues {
    pub(crate) fn new(repo: RepoDid) -> Self {
        Self { repo }
    }
}

impl Sealed for Issues {}

impl Collection for Issues {
    type Key = Rkey;
    type Item = Issue;

    fn read<'a>(handler: &'a Handler<Self>, key: &'a Rkey) -> BoxFuture<'a, Result<Issue>> {
        read_ticket(&handler.client, &handler.scope.repo, key)
    }
}

impl Deletable for Issues {
    fn delete<'a>(handler: &'a Handler<Self>, key: &'a Rkey) -> BoxFuture<'a, Result<()>> {
        tickets::delete_ticket(&handler.client, &handler.scope.repo, key)
    }
}

impl TicketScope for Issues {
    fn repo(&self) -> &RepoDid {
        &self.repo
    }
}

/// A handler for the issues of a repository.
///
/// Created with [`RepoHandler::issues`](crate::repos::RepoHandler#method.issues).
///
/// | Call | Returns |
/// | --- | --- |
/// | [`create`](IssueHandler#method.create) | [`Written`] |
/// | [`read`](IssueHandler#method.read) | [`Issue`] |
/// | [`list`](IssueHandler#method.list) | a [`Page`](crate::Page) of [`Issue`]s |
/// | [`update`](IssueHandler#method.update), [`close`](IssueHandler#method.close), [`reopen`](IssueHandler#method.reopen) | [`Written`] |
/// | [`delete`](IssueHandler#method.delete) | `()` |
/// | [`comments`](IssueHandler#method.comments) | a [`CommentHandler`](crate::comments::CommentHandler) |
///
/// [`read`](IssueHandler#method.read) returns [`Error::WrongKind`](crate::Error::WrongKind)
/// if the ticket is a pull request.
pub type IssueHandler = Handler<Issues>;

impl Handler<Issues> {
    /// Creates an issue. This needs an account.
    ///
    /// ```no_run
    /// # async fn run(issues: tangled::issues::IssueHandler) -> tangled::Result<()> {
    /// let written = issues
    ///     .create()
    ///     .title("It crashes on push")
    ///     // Optional parameters
    ///     .body("Steps:\n1. push")
    ///     .labels(["bug"])
    ///     // Send the request
    ///     .send()
    ///     .await?;
    /// println!("made {}", written.uri);
    /// # Ok(())
    /// # }
    /// ```
    pub fn create(&self) -> CreateIssueBuilder {
        CreateIssue::builder(self.client.clone(), self.scope.repo.clone())
    }
}

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a new issue. Get it from
        /// [`IssueHandler::create`](IssueHandler#method.create). The title is required.
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
    on(String, into),
)]
pub(crate) struct CreateIssue {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    /// Sets the title. This is required.
    title: String,
    /// Sets the body, in markdown.
    body: Option<String>,
    /// Sets the labels. Use label names or label keys.
    #[builder(default, with = |labels: impl IntoIterator<Item = impl Into<String>>| {
        labels.into_iter().map(Into::into).collect()
    })]
    labels: Vec<String>,
    /// Sets the accounts that work on the issue.
    #[builder(default, with = |assignees: impl IntoIterator<Item = jacquard_common::types::string::Did>| {
        assignees.into_iter().collect()
    })]
    assignees: Vec<jacquard_common::types::string::Did>,
    /// Sets the write policy of this request. The default is the policy of
    /// the client.
    policy: Option<WritePolicy>,
}

impl CreateIssue {
    async fn run(self) -> Result<Written> {
        let writer = crate::repos::writer(&self.client, &self.repo, self.policy).await?;
        let record = tickets::NewTicket {
            title: &self.title,
            body: self.body.as_deref(),
            assignees: self.assignees,
            labels: &self.labels,
            target_branch: None,
        }
        .record(&self.client, &self.repo)
        .await?;
        let value = tickets::record_value(TICKET_COLLECTION, &record)?;
        writer.create(&self.repo, TICKET_COLLECTION, value).await
    }
}

crate::handler::request!(CreateIssueBuilder, create_issue_builder, Written);
