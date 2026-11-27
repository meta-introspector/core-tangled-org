//! The pull request API.
//!
//! This page shows all the calls on the pull requests of a repository. Get a
//! [`PullHandler`] with
//! [`RepoHandler::pulls`](crate::repos::RepoHandler#method.pulls). The calls take
//! the number or the record key of the pull request (see
//! [`Rkey`](crate::params::Rkey)). The calls that write need an account (see
//! [`auth`](crate::auth)).
//!
//! # Pull requests are tickets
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
//! A pull request also has patches: one [`Patch`](crate::models::Patch) for each
//! version of its code. See [`patches`](crate::patches).
//!
//! # Create
//!
//! Open a pull request from two commits. The SDK writes the ticket and its first
//! patch. The result has both records.
//!
//! ```no_run
//! use tangled::ObjectId;
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler, base: ObjectId, head: ObjectId) -> tangled::Result<()> {
//! let created = repo
//!     .pulls()
//!     .create()
//!     .title("Fix the crash on push")
//!     .target_branch("main")
//!     .base(base)
//!     .head(head)
//!     .source_branch("fix-push")
//!     .send()
//!     .await?;
//! println!("opened #{} with patch {}", created.ticket.rkey(), created.patch.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Read
//!
//! Read one pull request by its number. The pull request has the fields of a
//! ticket and its target branch.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let pull = repo
//!     .pulls()
//!     .read(17)
//!     .send()
//!     .await?;
//! println!("{} into {}", pull.title(), pull.target_branch().unwrap_or("?"));
//! # Ok(())
//! # }
//! ```
//!
//! # List
//!
//! List the pull requests of the repository. The newest pull requests come
//! first. Only open pull requests come back if you do not set `states`. To get
//! the next page, use [`Tangled::get_page`](crate::Tangled::get_page).
//!
//! ```no_run
//! use tangled::models::TicketState;
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let page = repo
//!     .pulls()
//!     .list()
//!     .states([TicketState::Completed])
//!     .per_page(20)
//!     .send()
//!     .await?;
//! for pull in &page {
//!     println!("#{} {}", pull.rkey(), pull.title());
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Update
//!
//! Change the title, the body, the labels or the assignees of a pull request.
//! To change the code, push a new patch.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let written = repo
//!     .pulls()
//!     .update(17)
//!     .title("Fix the crash on push")
//!     .add_labels(["bug"])
//!     .send()
//!     .await?;
//! println!("changed {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Close and reopen
//!
//! Close a pull request that will not merge, and reopen it to work on it again.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let pulls = repo.pulls();
//! pulls.close(17).send().await?;
//! let written = pulls
//!     .reopen(17)
//!     .send()
//!     .await?;
//! println!("reopened {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Merge
//!
//! `merge` merges the newest patch on the knot, then marks the pull request as
//! merged. `mark_merged` only marks it, for code that is already on the target
//! branch.
//!
//! ```no_run
//! use tangled::models::MergeStyle;
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let merged = repo
//!     .pulls()
//!     .merge(17)
//!     .style(MergeStyle::Merge)
//!     .send()
//!     .await?;
//! println!("{} is now at {}", merged.branch, merged.target);
//! # Ok(())
//! # }
//! ```
//!
//! # Delete
//!
//! Remove a pull request from the knot. The SDK reads the pull request first,
//! so it deletes the version that it read.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! repo.pulls()
//!     .delete(17)
//!     .send()
//!     .await?;
//! println!("deleted pull request #17");
//! # Ok(())
//! # }
//! ```
//!
//! # Patches
//!
//! Read the versions of the code of a pull request, and the diff of one
//! version. See [`patches`](crate::patches).
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let patches = repo.pulls().patches(17);
//! let latest = patches.latest().send().await?;
//! let files = patches
//!     .diff(latest.version)
//!     .send()
//!     .await?;
//! println!("version {} changes {} files", latest.version, files.len());
//! # Ok(())
//! # }
//! ```
//!
//! # Comments
//!
//! Write a comment with the [`CommentHandler`](crate::comments::CommentHandler)
//! of the repository, and list the comments of the pull request. See
//! [`comments`](crate::comments).
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! repo.comments().create(17).body("Looks good.").send().await?;
//! let comments = repo
//!     .pulls()
//!     .comments(17)
//!     .list()
//!     .send()
//!     .await?;
//! println!("pull request #17 has {} comments", comments.items.len());
//! # Ok(())
//! # }
//! ```
//!
//! # Search
//!
//! Search the pull requests of all repositories. See [`search`](crate::search).
//!
//! ```no_run
//! use tangled::Tangled;
//!
//! # async fn run(tangled: Tangled) -> tangled::Result<()> {
//! let found = tangled
//!     .search()
//!     .pulls("crash is:open")
//!     .send()
//!     .await?;
//! for pull in &found {
//!     println!("{} {}", pull.uri, pull.title());
//! }
//! # Ok(())
//! # }
//! ```

use futures::future::BoxFuture;

use crate::api::tickets::{self, TicketScope, read_ticket};
use crate::client::Tangled;
use crate::error::{Error, Result};
use crate::handler::{Collection, Deletable, Handler, Sealed};
use crate::models::tickets::{TICKET_COLLECTION, TicketRecord, TicketState};
use crate::models::{MergeStyle, Pull};
use crate::params::Rkey;
use crate::resolve::RepoDid;
use crate::util::decode;
use crate::write::{SubmitPatchInput, WritePolicy, Written};

/// The write policy of [`PullHandler::merge`](PullHandler#method.merge) when
/// neither the request nor the client has one.
///
/// A failure after the merge leaves merged code with an open ticket, so this
/// policy tries each step four times.
pub const MERGE_POLICY: WritePolicy = WritePolicy::retrying(4);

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
/// | [`merge`](PullHandler#method.merge) | [`Merged`] |
/// | [`mark_merged`](PullHandler#method.mark_merged) | [`Written`] |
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

    /// Merges the newest patch of a pull request into its target branch, then
    /// marks the ticket as merged. This needs an account that can push to the
    /// repository.
    ///
    /// The server does the merge. Then the SDK writes the state
    /// [`Completed`](TicketState::Completed) to the ticket. The request uses its
    /// own policy, or the policy of the client. If neither has one, it uses
    /// [`MERGE_POLICY`].
    ///
    /// ```no_run
    /// # async fn run(pulls: tangled::pulls::PullHandler) -> tangled::Result<()> {
    /// let merged = pulls
    ///     .merge(17)
    ///     // Optional parameters
    ///     .style(tangled::models::MergeStyle::Merge)
    ///     .message("Merge the fix for the crash on push")
    ///     .author("Alice", "alice@example.com")
    ///     // Send the request
    ///     .send()
    ///     .await?;
    /// println!("merged {} into {}", merged.head, merged.branch);
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// - [`Error::WrongKind`] if the ticket is an issue.
    /// - [`Error::NotFound`] if the pull request or its patch does not exist.
    /// - [`Error::Xrpc`] from the server if the merge fails. For example,
    ///   `MergeConflict`, or `PushRejected` when the target branch changed.
    /// - [`Error::MaybeWritten`] if the server possibly merged before it
    ///   failed. The SDK does not send the merge again.
    /// - [`Error::MergedNotMarked`] if the merge is done but the SDK could not
    ///   mark the ticket as merged. Use
    ///   [`mark_merged`](PullHandler#method.mark_merged).
    pub fn merge(&self, rkey: impl Into<Rkey>) -> MergePullBuilder {
        MergePull::builder(self.client.clone(), self.scope.repo.clone(), rkey.into())
    }

    /// Marks a pull request as merged, with no merge. Use this when the code is
    /// already on the target branch, for example after
    /// [`Error::MergedNotMarked`].
    ///
    /// This is [`update`](PullHandler#method.update) with the state
    /// [`Completed`](TicketState::Completed).
    pub fn mark_merged(
        &self,
        rkey: impl Into<Rkey>,
    ) -> tickets::UpdateTicketBuilder<tickets::update_ticket_builder::SetState> {
        self.update(rkey).state(TicketState::Completed)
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
                tickets::record_value(&record)?,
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

/// The result of [`PullHandler::merge`](PullHandler#method.merge).
#[derive(Debug)]
#[non_exhaustive]
pub struct Merged {
    /// The style of the merge.
    pub style: MergeStyle,
    /// The branch that the pull request was merged into.
    pub branch: String,
    /// The commit at the top of the branch before the merge.
    pub target: gix_hash::ObjectId,
    /// The head commit of the patch that was merged.
    pub head: gix_hash::ObjectId,
    /// The version of the patch that was merged.
    pub version: usize,
    /// The write that marked the ticket as merged.
    pub ticket: Written,
}

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a merge of a pull request. Get it from
        /// [`PullHandler::merge`](PullHandler#method.merge).
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
    on(String, into),
)]
pub(crate) struct MergePull {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    #[builder(start_fn)]
    rkey: Rkey,
    /// Sets the style. The default is [`MergeStyle::Rebase`].
    #[builder(default)]
    style: MergeStyle,
    /// Sets the message of the merge commit. The default is `Merge pull request
    /// #<id>`, then the title.
    message: Option<String>,
    /// Sets the author of the merge commit. The default is the committer of the
    /// server.
    #[builder(with = |name: impl Into<String>, email: impl Into<String>| (name.into(), email.into()))]
    author: Option<(String, String)>,
    /// Sets the write policy of the ticket write and of the merge request. The
    /// default is the policy of the client, or [`MERGE_POLICY`].
    policy: Option<WritePolicy>,
}

impl MergePull {
    async fn run(self) -> Result<Merged> {
        let policy = self
            .policy
            .or(self.client.writes.policy)
            .unwrap_or(MERGE_POLICY);
        let writer = crate::repos::writer(&self.client, &self.repo, Some(policy)).await?;
        let knot = knot_did(&self.client, &self.repo).await?;
        let uri = crate::models::tickets::ticket_uri(&self.repo, self.rkey.as_str())?;
        let patches = self
            .client
            .repo(self.repo.clone())
            .pulls()
            .patches(self.rkey.clone());
        let (ticket, patch) =
            futures::future::join(writer.read(&uri), patches.latest().send()).await;
        let ticket = ticket?;
        let record: TicketRecord = decode(TICKET_COLLECTION, &ticket.value)?;
        let Some(branch) = record.target_branch.as_ref().map(ToString::to_string) else {
            return Err(Error::WrongKind {
                uri: uri.to_string(),
                expected: "a pull request",
            });
        };
        let patch = patch?;
        let head = patch.head()?;
        let target = target_tip(&self.client, &self.repo, &branch).await?;
        let message = match self.style {
            MergeStyle::Rebase => self.message,
            _ => Some(self.message.unwrap_or_else(|| {
                format!(
                    "Merge pull request #{}\n\n{}",
                    self.rkey,
                    crate::models::tickets::title_of(&record)
                )
            })),
        };
        let request = lexicons::sh_tangled::git::merge_commit::MergeCommit {
            target: lexicons::sh_tangled::git::merge_commit::Target {
                repo: self.repo.as_did().clone(),
                branch: jacquard_common::SmolStr::new(&branch),
                commit: jacquard_common::SmolStr::new(target.to_string()),
                extra_data: None,
            },
            source: lexicons::sh_tangled::git::merge_commit::Source {
                repo: self.repo.as_did().clone(),
                commit: jacquard_common::SmolStr::new(head.to_string()),
                extra_data: None,
            },
            style: jacquard_common::SmolStr::new_static(self.style.as_str()),
            merge_commit: (message.is_some() || self.author.is_some()).then(|| {
                lexicons::sh_tangled::git::merge_commit::MergeCommitContent {
                    author: self
                        .author
                        .map(|(name, email)| lexicons::sh_tangled::git::Signature {
                            name: jacquard_common::SmolStr::new(name),
                            email: jacquard_common::SmolStr::new(email),
                            when: jacquard_common::types::datetime::Datetime::now(),
                            extra_data: None,
                        }),
                    message: message.map(jacquard_common::SmolStr::new),
                    extra_data: None,
                }
            }),
            extra_data: None,
        };
        writer
            .merge_commit(&knot, &crate::xrpc::MergeCommit(request))
            .await?;
        let mut done = record;
        done.state = jacquard_common::SmolStr::new_static(TicketState::Completed.as_str());
        let marked = match tickets::record_value(&done) {
            Ok(next) => writer.edit_from(ticket, &next).await,
            Err(error) => Err(error),
        };
        let ticket = marked.map_err(|cause| Error::MergedNotMarked {
            uri: uri.to_string(),
            branch: branch.clone(),
            cause: Box::new(cause),
        })?;
        Ok(Merged {
            style: self.style,
            branch,
            target,
            head,
            version: patch.version,
            ticket,
        })
    }
}

crate::handler::request!(MergePullBuilder, merge_pull_builder, Merged);

async fn knot_did(client: &Tangled, repo: &RepoDid) -> Result<jacquard_common::types::string::Did> {
    let record = client.resolver().lookup_repo(repo).await?;
    crate::did_web::from_host(record.knot()?)
}

async fn target_tip(client: &Tangled, repo: &RepoDid, branch: &str) -> Result<gix_hash::ObjectId> {
    let output = client
        .xrpc(&lexicons::org_tangled::temp::git::get_ref::GetRef {
            repo: repo.as_did().clone(),
            r#ref: jacquard_common::SmolStr::new(format!("refs/heads/{branch}")),
        })
        .await?;
    crate::util::object_id("target branch object id", &output.oid)
}
