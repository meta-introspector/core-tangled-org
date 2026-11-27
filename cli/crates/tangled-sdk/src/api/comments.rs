//! The comment API.
//!
//! Issues and pull requests have the same comments. A comment has a record key
//! in its repository, so you write, change and delete comments with the
//! [`CommentHandler`] of the repository. Get it from
//! [`RepoHandler::comments`](crate::repos::RepoHandler::comments).
//!
//! To list the comments of one ticket, get a [`TicketCommentHandler`] from
//! `comments()` on an [`IssueHandler`](crate::issues::IssueHandler) or a
//! [`PullHandler`](crate::pulls::PullHandler).
//!
//! # Create
//!
//! Write a comment on an issue or a pull request. Give the number of the
//! ticket. The body is markdown.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let written = repo
//!     .comments()
//!     .create(42)
//!     .body("Fixed in 1.2.")
//!     .send()
//!     .await?;
//! println!("commented {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Reply
//!
//! Reply to a comment. The reply is on the same ticket as the comment.
//!
//! ```no_run
//! use tangled::AtUri;
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler, comment: AtUri) -> tangled::Result<()> {
//! let written = repo
//!     .comments()
//!     .create(42)
//!     .body("Thanks!")
//!     .reply_to(comment)
//!     .send()
//!     .await?;
//! println!("replied {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # List
//!
//! List the comments of one ticket. The oldest comments come first.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let comments = repo
//!     .pulls()
//!     .comments(17)
//!     .list()
//!     .per_page(50)
//!     .send()
//!     .await?;
//! for comment in &comments {
//!     println!("{} at {}", comment.uri, comment.created_at);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Update
//!
//! Change the body of a comment. Give its record key, or a comment from a list.
//! The SDK keeps the images that the new body still refers to.
//!
//! ```no_run
//! use tangled::models::Comment;
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler, comment: Comment) -> tangled::Result<()> {
//! let written = repo
//!     .comments()
//!     .update(&comment)
//!     .body("Fixed in 1.3.")
//!     .send()
//!     .await?;
//! println!("changed {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Delete
//!
//! Remove a comment from the knot. The SDK reads the comment first, so it
//! deletes the version that it read.
//!
//! ```no_run
//! use tangled::models::Comment;
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler, comment: Comment) -> tangled::Result<()> {
//! repo.comments()
//!     .delete(&comment)
//!     .send()
//!     .await?;
//! println!("deleted {}", comment.uri);
//! # Ok(())
//! # }
//! ```

use crate::client::Tangled;
use crate::error::{Error, Result};
use crate::handler::Handler;
use crate::models::comments::{COMMENT_COLLECTION, Comment};
use crate::page::Page;
use crate::params::{Direction, Rkey};
use crate::resolve::RepoDid;
use crate::write::{WritePolicy, Written};

/// The scope of a [`CommentHandler`]: the comments of one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comments {
    repo: RepoDid,
}

impl Comments {
    pub(crate) fn new(repo: RepoDid) -> Self {
        Self { repo }
    }
}

/// A handler for the comments of a repository.
///
/// Created with [`RepoHandler::comments`](crate::repos::RepoHandler::comments).
pub type CommentHandler = Handler<Comments>;

impl Handler<Comments> {
    /// Writes a comment on the issue or the pull request `ticket`. This needs
    /// an account.
    ///
    /// ```no_run
    /// # async fn run(comments: tangled::comments::CommentHandler) -> tangled::Result<()> {
    /// let written = comments.create(42).body("Thanks!").send().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn create(&self, ticket: impl Into<Rkey>) -> CreateCommentBuilder {
        CreateComment::builder(self.client.clone(), self.scope.repo.clone(), ticket.into())
    }

    /// Changes the body of a comment. This needs an account.
    ///
    /// The SDK keeps the images and videos that the new body still refers to.
    ///
    /// ```no_run
    /// # async fn run(comments: tangled::comments::CommentHandler, comment: tangled::models::Comment) -> tangled::Result<()> {
    /// let written = comments.update(&comment).body("Thanks, fixed.").send().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn update(&self, comment: impl Into<Rkey>) -> UpdateCommentBuilder {
        UpdateComment::builder(self.client.clone(), self.scope.repo.clone(), comment.into())
    }

    /// Deletes a comment. This needs an account.
    ///
    /// The SDK reads the comment from the knot first, so that it deletes the
    /// comment that it read.
    ///
    /// ```no_run
    /// # async fn run(comments: tangled::comments::CommentHandler, comment: tangled::models::Comment) -> tangled::Result<()> {
    /// comments.delete(&comment).send().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn delete(&self, comment: impl Into<Rkey>) -> DeleteCommentBuilder {
        DeleteComment::builder(self.client.clone(), self.scope.repo.clone(), comment.into())
    }
}

/// The scope of a [`TicketCommentHandler`]: the comments of one ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketComments {
    repo: RepoDid,
    ticket: Rkey,
}

impl TicketComments {
    pub(crate) fn new(repo: RepoDid, ticket: Rkey) -> Self {
        Self { repo, ticket }
    }
}

/// A handler for the comments of an issue or a pull request.
///
/// Created with `comments()` on an
/// [`IssueHandler`](crate::issues::IssueHandler) or a
/// [`PullHandler`](crate::pulls::PullHandler).
pub type TicketCommentHandler = Handler<TicketComments>;

impl Handler<TicketComments> {
    /// Lists the comments, oldest first.
    ///
    /// ```no_run
    /// # async fn run(comments: tangled::comments::TicketCommentHandler) -> tangled::Result<()> {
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
}

fn comment_uri(repo: &RepoDid, rkey: &Rkey) -> Result<jacquard_common::types::string::AtUri> {
    jacquard_common::types::string::AtUri::from_parts_owned(
        repo.as_str(),
        COMMENT_COLLECTION,
        rkey.as_str(),
    )
    .map_err(|_| Error::invalid("comment id", rkey.as_str()))
}

fn blob_cid(item: &serde_json::Value) -> Option<&str> {
    let blob = item.get("image").or_else(|| item.get("video"))?;
    blob.pointer("/ref/$link")
        .or_else(|| blob.get("cid"))?
        .as_str()
}

fn with_body(mut record: serde_json::Value, text: &str) -> Result<serde_json::Value> {
    let body = &mut record["body"];
    if body.get("$type").and_then(serde_json::Value::as_str) != Some(crate::api::tickets::MARKDOWN)
    {
        *body = serde_json::to_value(crate::api::tickets::markdown(text))
            .map_err(|error| Error::request(COMMENT_COLLECTION, error.to_string()))?;
        return Ok(record);
    }
    body["text"] = text.into();
    if let Some(blobs) = body
        .get_mut("blobs")
        .and_then(serde_json::Value::as_array_mut)
    {
        blobs.retain(|item| blob_cid(item).is_some_and(|cid| text.contains(cid)));
        if blobs.is_empty() {
            body.as_object_mut().map(|body| body.remove("blobs"));
        }
    }
    Ok(record)
}

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a comment list. Get it from
        /// [`TicketCommentHandler::list`](TicketCommentHandler#method.list).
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

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a change to a comment. Get it from
        /// [`CommentHandler::update`](CommentHandler#method.update). The body is required.
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
    on(String, into),
)]
pub(crate) struct UpdateComment {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    #[builder(start_fn)]
    comment: Rkey,
    /// Sets the new body, in markdown. This is required.
    body: String,
    /// Sets the write policy of this request. The default is the policy of
    /// the client.
    policy: Option<WritePolicy>,
}

impl UpdateComment {
    async fn run(self) -> Result<Written> {
        let uri = comment_uri(&self.repo, &self.comment)?;
        let writer = crate::repos::writer(&self.client, &self.repo, self.policy).await?;
        let current = writer.read(&uri).await?;
        let next = with_body(current.value.clone(), &self.body)?;
        if next == current.value {
            return Err(Error::Unchanged {
                uri: uri.to_string(),
            });
        }
        writer.edit_from(current, &next).await
    }
}

crate::handler::request!(UpdateCommentBuilder, update_comment_builder, Written);

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for the delete of a comment. Get it from
        /// [`CommentHandler::delete`](CommentHandler#method.delete).
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
)]
pub(crate) struct DeleteComment {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    #[builder(start_fn)]
    comment: Rkey,
    /// Sets the write policy of this request. The default is the policy of
    /// the client.
    policy: Option<WritePolicy>,
}

impl DeleteComment {
    async fn run(self) -> Result<()> {
        let uri = comment_uri(&self.repo, &self.comment)?;
        let writer = crate::repos::writer(&self.client, &self.repo, self.policy).await?;
        let current = writer.read(&uri).await?;
        writer.erase(&uri, &current.cid).await
    }
}

crate::handler::request!(DeleteCommentBuilder, delete_comment_builder, ());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_body_keeps_only_the_blobs_it_names() {
        let record = serde_json::json!({
            "body": {
                "$type": "org.tangled.markup.markdown",
                "text": "![a](bafya) ![b](bafyb)",
                "blobs": [
                    { "$type": "org.tangled.markup.embed.image", "image": { "ref": { "$link": "bafya" } } },
                    { "$type": "org.tangled.markup.embed.video", "video": { "cid": "bafyb" } }
                ]
            },
            "createdAt": "2026-01-01T00:00:00.000Z"
        });

        let kept = with_body(record.clone(), "![b](bafyb)").unwrap();
        assert_eq!(kept["body"]["text"], "![b](bafyb)");
        assert_eq!(kept["body"]["blobs"].as_array().unwrap().len(), 1);
        assert_eq!(kept["createdAt"], record["createdAt"]);

        let none = with_body(record, "no images").unwrap();
        assert!(none["body"].get("blobs").is_none());
    }

    #[test]
    fn a_body_of_another_type_becomes_markdown() {
        let record = serde_json::json!({ "body": { "$type": "org.tangled.other", "x": 1 } });

        let next = with_body(record, "text").unwrap();

        assert_eq!(
            next["body"],
            serde_json::json!({ "$type": "org.tangled.markup.markdown", "text": "text" })
        );
    }
}
