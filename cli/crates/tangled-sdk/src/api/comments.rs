//! The comment API.
//!
//! Issues and pull requests have the same comments. Get a
//! [`CommentHandler`] from `comments()` on an
//! [`IssueHandler`](crate::issues::IssueHandler) or a
//! [`PullHandler`](crate::pulls::PullHandler).
//!
//! ```no_run
//! # async fn run(issues: tangled::issues::IssueHandler) -> tangled::Result<()> {
//! let comments = issues.comments(42);
//!
//! comments.create().body("Fixed in 1.2.").send().await?;
//! for comment in comments.list().send().await? {
//!     println!("{comment:?}");
//! }
//! # Ok(())
//! # }
//! ```

use crate::client::Tangled;
use crate::error::Result;
use crate::handler::Handler;
use crate::models::comments::Comment;
use crate::page::Page;
use crate::params::{Direction, Rkey};
use crate::resolve::RepoDid;
use crate::write::{WritePolicy, Written};

/// The scope of a [`CommentHandler`]: the comments of one ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comments {
    repo: RepoDid,
    ticket: Rkey,
}

impl Comments {
    pub(crate) fn new(repo: RepoDid, ticket: Rkey) -> Self {
        Self { repo, ticket }
    }
}

/// A handler for the comments of an issue or a pull request.
///
/// Created with `comments()` on an
/// [`IssueHandler`](crate::issues::IssueHandler) or a
/// [`PullHandler`](crate::pulls::PullHandler).
pub type CommentHandler = Handler<Comments>;

impl Handler<Comments> {
    /// Lists the comments, oldest first.
    ///
    /// ```no_run
    /// # async fn run(comments: tangled::comments::CommentHandler) -> tangled::Result<()> {
    /// let page = comments
    ///     .list()
    ///     .direction(tangled::params::Direction::Descending)
    ///     .per_page(20)
    ///     .send()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn list(&self) -> ListCommentsBuilder {
        ListComments::builder(
            self.client.clone(),
            self.scope.repo.clone(),
            self.scope.ticket.clone(),
        )
    }

    /// Writes a comment. This needs an account.
    ///
    /// ```no_run
    /// # async fn run(comments: tangled::comments::CommentHandler) -> tangled::Result<()> {
    /// let written = comments.create().body("Thanks!").send().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn create(&self) -> CreateCommentBuilder {
        CreateComment::builder(
            self.client.clone(),
            self.scope.repo.clone(),
            self.scope.ticket.clone(),
        )
    }
}

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a comment list. Get it from
        /// [`CommentHandler::list`](CommentHandler#method.list).
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
)]
pub(crate) struct ListComments {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    #[builder(start_fn)]
    ticket: Rkey,
    /// The sort order, by the time of creation. The default is oldest first.
    #[builder(default = Direction::Ascending)]
    direction: Direction,
    /// The number of comments on each page.
    per_page: Option<u8>,
    /// The cursor of the page to get.
    #[builder(into)]
    cursor: Option<String>,
}

impl ListComments {
    async fn run(self) -> Result<Page<Comment>> {
        let subject = crate::models::tickets::ticket_uri(&self.repo, self.ticket.as_str())?;
        crate::api::tickets::comments_page(
            &self.client,
            subject,
            self.direction,
            self.per_page,
            self.cursor,
        )
        .await
    }
}

crate::handler::request!(ListCommentsBuilder, list_comments_builder, Page<Comment>);

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a new comment. Get it from
        /// [`CommentHandler::create`](CommentHandler#method.create). The body is required.
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
    on(String, into),
)]
pub(crate) struct CreateComment {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    #[builder(start_fn)]
    ticket: Rkey,
    /// Sets the body, in markdown. This is required.
    body: String,
    /// Makes the comment a reply to another comment.
    reply_to: Option<jacquard_common::types::string::AtUri>,
    /// Sets the write policy of this request. The default is the policy of
    /// the client.
    policy: Option<WritePolicy>,
}

impl CreateComment {
    async fn run(self) -> Result<Written> {
        crate::api::tickets::create_comment(
            &self.client,
            &self.repo,
            self.ticket.as_str(),
            &self.body,
            self.reply_to.as_ref(),
            self.policy,
        )
        .await
    }
}

crate::handler::request!(CreateCommentBuilder, create_comment_builder, Written);
