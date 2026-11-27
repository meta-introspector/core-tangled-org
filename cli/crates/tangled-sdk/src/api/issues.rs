//! The issue API.
//!
//! This page shows all the calls on the issues of a repository. Get an
//! [`IssueHandler`] with
//! [`RepoHandler::issues`](crate::repos::RepoHandler#method.issues). The calls take
//! the number or the record key of the issue (see
//! [`Rkey`](crate::params::Rkey)). The calls that write need an account (see
//! [`auth`](crate::auth)).
//!
//! # Issues are tickets
//!
//! Tangled keeps issues and pull requests in one record type: the ticket. A
//! ticket with no target branch is an issue. A ticket with a target branch is a
//! pull request. See [`models::tickets`](crate::models::tickets).
//!
//! Thus the [`IssueHandler`](crate::issues::IssueHandler) and the
//! [`PullHandler`](crate::pulls::PullHandler) have the same calls to read, list,
//! change, close, reopen, delete and comment. The builders of these calls are in
//! [`tickets`](crate::tickets).
//!
//! # Create
//!
//! Write a new issue on the knot of the repository. The title is required. The
//! result has the record key, which is also the number of the issue.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let written = repo
//!     .issues()
//!     .create()
//!     .title("It crashes on push")
//!     .body("Push a branch with a long name.")
//!     .labels(["bug"])
//!     .send()
//!     .await?;
//! println!("opened issue #{}", written.rkey());
//! # Ok(())
//! # }
//! ```
//!
//! # Read
//!
//! Read one issue by its number. The issue has the title, the body, the author
//! and the state.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let issue = repo
//!     .issues()
//!     .read(42)
//!     .send()
//!     .await?;
//! println!("{} by {} ({:?})", issue.title(), issue.author.name(), issue.state);
//! # Ok(())
//! # }
//! ```
//!
//! # List
//!
//! List the issues of the repository. The newest issues come first. Only open
//! issues come back if you do not set `states`. To get the next page, use
//! [`Tangled::get_page`](crate::Tangled::get_page).
//!
//! ```no_run
//! use tangled::models::TicketState;
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let page = repo
//!     .issues()
//!     .list()
//!     .states([TicketState::Open, TicketState::Closed])
//!     .labels(["bug"])
//!     .per_page(20)
//!     .send()
//!     .await?;
//! for issue in &page {
//!     println!("#{} {}", issue.rkey(), issue.title());
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Update
//!
//! Change the title, the body, the labels or the assignees of an issue. The
//! fields that you do not set stay the same.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let written = repo
//!     .issues()
//!     .update(42)
//!     .title("Crash on push")
//!     .add_labels(["bug"])
//!     .remove_labels(["needs triage"])
//!     .send()
//!     .await?;
//! println!("changed {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Close and reopen
//!
//! Close an issue when the work is done, and reopen it if the problem comes
//! back.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let issues = repo.issues();
//! issues.close(42).send().await?;
//! let written = issues
//!     .reopen(42)
//!     .send()
//!     .await?;
//! println!("reopened {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Delete
//!
//! Remove an issue from the knot. The SDK reads the issue first, so it deletes
//! the version that it read.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! repo.issues()
//!     .delete(42)
//!     .send()
//!     .await?;
//! println!("deleted issue #42");
//! # Ok(())
//! # }
//! ```
//!
//! # Comments
//!
//! Write a comment with the [`CommentHandler`](crate::comments::CommentHandler)
//! of the repository, and list the comments of the issue. See
//! [`comments`](crate::comments).
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! repo.comments().create(42).body("Fixed in 1.2.").send().await?;
//! let comments = repo
//!     .issues()
//!     .comments(42)
//!     .list()
//!     .send()
//!     .await?;
//! println!("issue #42 has {} comments", comments.items.len());
//! # Ok(())
//! # }
//! ```
//!
//! # Search
//!
//! Search the issues of all repositories. See [`search`](crate::search).
//!
//! ```no_run
//! use tangled::Tangled;
//!
//! # async fn run(tangled: Tangled) -> tangled::Result<()> {
//! let found = tangled
//!     .search()
//!     .issues("crash label:bug")
//!     .send()
//!     .await?;
//! for issue in &found {
//!     println!("{} {}", issue.uri, issue.title());
//! }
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
        let value = tickets::record_value(&record)?;
        writer.create(&self.repo, TICKET_COLLECTION, value).await
    }
}

crate::handler::request!(CreateIssueBuilder, create_issue_builder, Written);
