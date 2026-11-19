//! The pull request API.
//!
//! A pull request is a [`Ticket`](crate::models::Ticket) with a target branch,
//! plus its [`Patch`](crate::models::Patch)es. See
//! [`models::pulls`](crate::models::pulls). The calls to list, change, close
//! and reopen pull requests are in [`tickets`](crate::tickets).
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance();
//! let pulls = tangled.repo(tangled.resolve_repo("tangled.org", "core").await?).pulls();
//!
//! let pull = pulls.read(17).send().await?;
//! let patches = pulls.patches(17).list().send().await?;
//! println!("{}: {} versions", pull.title(), patches.len());
//! # Ok(())
//! # }
//! ```

use futures::future::BoxFuture;

use crate::api::tickets::{self, TicketScope, read_ticket};
use crate::client::Tangled;
use crate::error::{Error, Result};
use crate::handler::{Collection, Deletable, Handler, Sealed};
use crate::models::Pull;
use crate::models::tickets::TICKET_COLLECTION;
use crate::params::Rkey;
use crate::resolve::RepoDid;
use crate::write::{SubmitPatchInput, WritePolicy, Written};

/// The scope of a [`PullHandler`]: the pull requests of one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pulls {
    repo: RepoDid,
}

impl Pulls {
    pub(crate) fn new(repo: RepoDid) -> Self {
        Self { repo }
    }
}

impl Sealed for Pulls {}

impl Collection for Pulls {
    type Key = Rkey;
    type Item = Pull;

    fn read<'a>(handler: &'a Handler<Self>, key: &'a Rkey) -> BoxFuture<'a, Result<Pull>> {
        read_ticket(&handler.client, &handler.scope.repo, key)
    }
}

impl Deletable for Pulls {
    fn delete<'a>(handler: &'a Handler<Self>, key: &'a Rkey) -> BoxFuture<'a, Result<()>> {
        tickets::delete_ticket(&handler.client, &handler.scope.repo, key)
    }
}

impl TicketScope for Pulls {
    fn repo(&self) -> &RepoDid {
        &self.repo
    }
}

/// A handler for the pull requests of a repository.
///
/// Created with [`RepoHandler::pulls`](crate::repos::RepoHandler#method.pulls).
///
/// | Call | Returns |
/// | --- | --- |
/// | [`create`](PullHandler#method.create) | [`CreatedPull`] |
/// | [`read`](PullHandler#method.read) | [`Pull`] |
/// | [`list`](PullHandler#method.list) | a [`Page`](crate::Page) of [`Pull`]s |
/// | [`update`](PullHandler#method.update), [`close`](PullHandler#method.close), [`reopen`](PullHandler#method.reopen) | [`Written`] |
/// | [`delete`](PullHandler#method.delete) | `()` |
/// | [`comments`](PullHandler#method.comments) | a [`CommentHandler`](crate::comments::CommentHandler) |
/// | [`patches`](PullHandler#method.patches) | a [`PatchHandler`](crate::patches::PatchHandler) |
///
/// [`read`](PullHandler#method.read) returns [`Error::WrongKind`] if the ticket is an
/// issue.
pub type PullHandler = Handler<Pulls>;

/// The two records that a new pull request writes.
#[derive(Debug)]
pub struct CreatedPull {
    /// The ticket of the pull request.
    pub ticket: Written,
    /// The first patch.
    pub patch: Written,
}

impl Handler<Pulls> {
    /// Creates a pull request and its first patch. This needs an account.
    ///
    /// If the SDK cannot write the patch, it removes the ticket again.
    ///
    /// ```no_run
    /// # async fn run(pulls: tangled::pulls::PullHandler, base: tangled::ObjectId, head: tangled::ObjectId) -> tangled::Result<()> {
    /// let created = pulls
    ///     .create()
    ///     .title("Fix the crash on push")
    ///     .target_branch("main")
    ///     .base(base)
    ///     .head(head)
    ///     // Optional parameters
    ///     .body("This fixes #42.")
    ///     .source_branch("fix-crash")
    ///     // Send the request
    ///     .send()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn create(&self) -> CreatePullBuilder {
        CreatePull::builder(self.client.clone(), self.scope.repo.clone())
    }

    /// Creates a [`PatchHandler`](crate::patches::PatchHandler) for the
    /// patches of a pull request.
    pub fn patches(&self, rkey: impl Into<Rkey>) -> crate::patches::PatchHandler {
        self.with(crate::patches::Patches::new(
            self.scope.repo.clone(),
            rkey.into(),
        ))
    }
}

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a new pull request. Get it from
        /// [`PullHandler::create`](PullHandler#method.create). The title, the target
        /// branch, the base and the head are required.
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
    on(String, into),
)]
pub(crate) struct CreatePull {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    /// Sets the title. This is required.
    title: String,
    /// Sets the branch to merge into. This is required.
    target_branch: String,
    /// Sets the base commit. This is required.
    base: gix_hash::ObjectId,
    /// Sets the head commit. This is required.
    head: gix_hash::ObjectId,
    /// Sets the body, in markdown.
    body: Option<String>,
    /// Sets the labels. Use label names or label keys.
    #[builder(default, with = |labels: impl IntoIterator<Item = impl Into<String>>| {
        labels.into_iter().map(Into::into).collect()
    })]
    labels: Vec<String>,
    /// Sets the repository of the head commit, if it is a fork. The default
    /// is the repository of the pull request.
    source_repo: Option<jacquard_common::types::string::Did>,
    /// Sets the branch of the head commit.
    source_branch: Option<String>,
    /// Sets the write policy of this request. The default is the policy of
    /// the client.
    policy: Option<WritePolicy>,
}

impl CreatePull {
    async fn run(self) -> Result<CreatedPull> {
        let writer = crate::repos::writer(&self.client, &self.repo, self.policy).await?;
        let record = tickets::NewTicket {
            title: &self.title,
            body: self.body.as_deref(),
            assignees: Vec::new(),
            labels: &self.labels,
            target_branch: Some(&self.target_branch),
        }
        .record(&self.client, &self.repo)
        .await?;
        let ticket = writer
            .create(
                &self.repo,
                TICKET_COLLECTION,
                tickets::record_value(TICKET_COLLECTION, &record)?,
            )
            .await?;
        let patch = patch_input(
            &ticket.rkey(),
            &self.base,
            &self.head,
            &self.repo,
            self.source_repo,
            self.source_branch,
        )?;
        match writer.submit_patch(&self.repo, patch).await {
            Ok(patch) => Ok(CreatedPull { ticket, patch }),
            Err(error) => {
                let _ = writer.erase(&ticket.uri, &ticket.cid).await;
                Err(error)
            }
        }
    }
}

crate::handler::request!(CreatePullBuilder, create_pull_builder, CreatedPull);

fn patch_input(
    rkey: &str,
    base: &gix_hash::ObjectId,
    head: &gix_hash::ObjectId,
    repo: &RepoDid,
    source_repo: Option<jacquard_common::types::string::Did>,
    source_branch: Option<String>,
) -> Result<SubmitPatchInput> {
    let ticket = jacquard_common::types::recordkey::Rkey::new_owned(rkey)
        .map_err(|_| Error::invalid("ticket id", rkey))?;
    let oid = |id: &gix_hash::ObjectId| lexicons::org_tangled::git::oid::Oid {
        oid: jacquard_common::SmolStr::new(id.to_string()),
        extra_data: None,
    };
    Ok(SubmitPatchInput {
        base: oid(base),
        head: oid(head),
        source_branch: source_branch.map(jacquard_common::SmolStr::new),
        source_repo: source_repo.unwrap_or_else(|| repo.as_did().clone()),
        ticket: jacquard_common::types::recordkey::RecordKey(ticket),
        extra_data: None,
    })
}
