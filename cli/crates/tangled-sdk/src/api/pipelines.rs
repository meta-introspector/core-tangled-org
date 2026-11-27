//! The pipeline API: CI runs on the spindle of a repository.
//!
//! A **spindle** is the CI server of a repository. The manifest of the
//! repository names it in its `spindle` field, as a `did:web`. The appview has
//! no CI data, so all calls here go to the spindle. See
//! [`models::pipelines`](crate::models::pipelines) for the data.
//!
//! This page shows all the calls on the pipelines of a repository. Get a
//! [`PipelineHandler`] with
//! [`RepoHandler::pipelines`](crate::repos::RepoHandler#method.pipelines). The
//! calls that read need no account. The calls that change a pipeline need an
//! account with push access to the repository.
//!
//! # List
//!
//! List the pipelines of the repository. The newest pipelines come first.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let newest = repo
//!     .pipelines()
//!     .list()
//!     .per_page(10)
//!     .send()
//!     .await?;
//! for pipeline in &newest {
//!     println!("{} on {}: success {}", pipeline.id, pipeline.commit, pipeline.is_success());
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Read
//!
//! Read one pipeline by its id. A pipeline has one run for each workflow.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let pipeline = repo
//!     .pipelines()
//!     .read("3mabc2xyz")
//!     .send()
//!     .await?;
//! for run in &pipeline.workflows {
//!     println!("{}: {:?}", run.display_name(), run.status);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Workflow definitions
//!
//! Get the workflows that the repository defines at a ref.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let definitions = repo
//!     .pipelines()
//!     .definitions()
//!     .git_ref("main")
//!     .send()
//!     .await?;
//! for definition in &definitions {
//!     println!("{}", definition.id);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Trigger
//!
//! Start a pipeline by hand on a commit. Only the workflows with the manual
//! trigger can start by hand.
//!
//! ```no_run
//! use tangled::ObjectId;
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler, head: ObjectId) -> tangled::Result<()> {
//! let started = repo
//!     .pipelines()
//!     .trigger()
//!     .commit(head)
//!     .workflows(["deploy"])
//!     .send()
//!     .await?;
//! println!("started {:?}", started.pipelines);
//! # Ok(())
//! # }
//! ```
//!
//! # Cancel
//!
//! Stop a pipeline that is running.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! repo.pipelines()
//!     .cancel("3mabc2xyz")
//!     .send()
//!     .await?;
//! println!("cancelled 3mabc2xyz");
//! # Ok(())
//! # }
//! ```
//!
//! # Approve
//!
//! Let a pipeline run that waits for approval, for example a pipeline of a pull
//! request from a fork.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! repo.pipelines()
//!     .approve("3mabc2xyz")
//!     .send()
//!     .await?;
//! println!("approved 3mabc2xyz");
//! # Ok(())
//! # }
//! ```
//!
//! # Retry
//!
//! Run the workflows of a pipeline again. The spindle makes a new pipeline.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let rerun = repo
//!     .pipelines()
//!     .retry("3mabc2xyz")
//!     .workflows(["test"])
//!     .send()
//!     .await?;
//! println!("new pipeline {rerun}");
//! # Ok(())
//! # }
//! ```
//!
//! # Logs
//!
//! Follow the log of a workflow. This needs the `events` feature. The stream
//! gives one [`LogFrame`](crate::models::pipelines::LogFrame) for each step and
//! line.
//!
//! ```no_run
//! # #[cfg(feature = "events")]
//! use futures::StreamExt as _;
//! # #[cfg(feature = "events")]
//! use tangled::models::pipelines::LogFrame;
//! # #[cfg(feature = "events")]
//! use tangled::repos::RepoHandler;
//!
//! # #[cfg(feature = "events")]
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let mut log = repo
//!     .pipelines()
//!     .workflows("3mabc2xyz")
//!     .logs("build")
//!     .send()
//!     .await?;
//! while let Some(frame) = log.next().await {
//!     match frame? {
//!         LogFrame::Step(step) => println!("== {}", step.content),
//!         LogFrame::Line(line) => println!("{}", line.content),
//!         _ => {}
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Authentication
//!
//! The spindle takes two kinds of service-auth token for the calls that
//! change a pipeline. The SDK tries them in this order:
//!
//! 1. A **repo token**. The SDK asks the knot of the repository for a token
//!    with `org.tangled.repo.mintToken`. The knot checks that the account has
//!    push access. Then the spindle only checks that it runs CI for the
//!    repository.
//! 2. A **user token** from the PDS of the account (`getServiceAuth`), if the
//!    knot cannot mint a token. The spindle then checks push access in its own
//!    list of collaborators.

use std::future::Future;
use std::time::{SystemTime, UNIX_EPOCH};

use futures::future::BoxFuture;
use http::header::{AUTHORIZATION, CONTENT_TYPE};

use crate::client::Tangled;
use crate::error::{Error, Result};
use crate::handler::{Collection, Handler, Request, Sealed};
use crate::models::pipelines::{
    Input, MANUAL, Pipeline, PipelineId, TriggerKind, Triggered, WorkflowDefinition,
};
use crate::page::Page;
use crate::resolve::RepoDid;

const QUERY_PIPELINES: &str = "org.tangled.ci.queryPipelines";
const GET_PIPELINE: &str = "org.tangled.ci.getPipeline";
const LIST_DEFINITIONS: &str = "org.tangled.ci.listWorkflowDefinitions";
const CANCEL_PIPELINE: &str = "org.tangled.ci.cancelPipeline";
const APPROVE_PIPELINE: &str = "org.tangled.ci.approvePipeline";
const RETRY_PIPELINE: &str = "org.tangled.ci.retryPipeline";
const NOTIFY_EVENT: &str = "org.tangled.event.notifyEvent";
#[cfg(feature = "events")]
const SUBSCRIBE_LOGS: &str = "org.tangled.ci.subscribePipelineLogs";
const MINT_TOKEN: &str = "org.tangled.repo.mintToken";
const REPO_TOKEN_SECONDS: u64 = 55;
const MAX_PER_PAGE: u8 = 250;

/// The scope of a [`PipelineHandler`]: the pipelines of one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pipelines {
    repo: RepoDid,
}

impl Pipelines {
    pub(crate) fn new(repo: RepoDid) -> Self {
        Self { repo }
    }
}

impl Sealed for Pipelines {}

impl Collection for Pipelines {
    type Key = PipelineId;
    type Item = Pipeline;

    fn read<'a>(
        handler: &'a Handler<Self>,
        key: &'a PipelineId,
    ) -> BoxFuture<'a, Result<Pipeline>> {
        Box::pin(async move {
            let spindle = Spindle::of(&handler.client, &handler.scope.repo).await?;
            get_pipeline(&handler.client, &spindle, &handler.scope.repo, key).await
        })
    }
}

/// A handler for the pipelines of a repository.
///
/// Created with [`RepoHandler::pipelines`](crate::repos::RepoHandler#method.pipelines).
///
/// | Call | Returns | Account |
/// | --- | --- | --- |
/// | [`list`](PipelineHandler#method.list) | a [`Page`] of [`Pipeline`]s, newest first | no |
/// | [`read`](PipelineHandler#method.read) | one [`Pipeline`], with all its workflows | no |
/// | [`workflows`](PipelineHandler#method.workflows) | a [`WorkflowHandler`] for the logs | no |
/// | [`definitions`](PipelineHandler#method.definitions) | the [`WorkflowDefinition`]s on a ref | no |
/// | [`cancel`](PipelineHandler#method.cancel) | `()` | push access |
/// | [`approve`](PipelineHandler#method.approve) | `()` | push access |
/// | [`retry`](PipelineHandler#method.retry) | the [`PipelineId`] of the new run | push access |
/// | [`trigger`](PipelineHandler#method.trigger) | [`Triggered`] | push access |
///
/// All calls return [`Error::NoSpindle`] if the repository has no spindle.
pub type PipelineHandler = Handler<Pipelines>;

impl Handler<Pipelines> {
    /// Lists the pipelines of the repository, newest first.
    ///
    /// The call returns one [`Page`]. Get the next page with
    /// [`Tangled::get_page`].
    ///
    /// ```no_run
    /// # async fn run(pipelines: tangled::pipelines::PipelineHandler, head: tangled::ObjectId) -> tangled::Result<()> {
    /// use tangled::models::pipelines::TriggerKind;
    ///
    /// let page = pipelines
    ///     .list()
    ///     // Optional parameters
    ///     .commits([head])
    ///     .triggers([TriggerKind::Push, TriggerKind::Manual])
    ///     .per_page(20)
    ///     // Send the request
    ///     .send()
    ///     .await?;
    /// println!("{:?} pipelines in total", page.total);
    /// # Ok(())
    /// # }
    /// ```
    pub fn list(&self) -> ListPipelinesBuilder {
        ListPipelines::builder(self.client.clone(), self.scope.repo.clone())
    }

    /// Creates a [`WorkflowHandler`] for the workflows of one pipeline.
    ///
    /// To get the status of the workflows, [`read`](PipelineHandler#method.read)
    /// the pipeline: it has all its workflows. Use the workflow handler to
    /// stream their logs.
    pub fn workflows(&self, pipeline: impl Into<PipelineId>) -> WorkflowHandler {
        self.with(Workflows {
            repo: self.scope.repo.clone(),
            pipeline: pipeline.into(),
        })
    }

    /// Lists the workflow definitions on a ref: the workflow files that the
    /// spindle finds there.
    ///
    /// Use it before [`trigger`](PipelineHandler#method.trigger) to find the
    /// workflows that can start by hand
    /// ([`WorkflowDefinition::is_manual`]).
    ///
    /// ```no_run
    /// # async fn run(pipelines: tangled::pipelines::PipelineHandler) -> tangled::Result<()> {
    /// let definitions = pipelines
    ///     .definitions()
    ///     // Optional. The default is HEAD, the default branch.
    ///     .git_ref("main")
    ///     .send()
    ///     .await?;
    /// for definition in definitions.iter().filter(|definition| definition.is_manual()) {
    ///     println!("{} can start by hand", definition.id);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn definitions(&self) -> ListDefinitionsBuilder {
        ListDefinitions::builder(self.client.clone(), self.scope.repo.clone())
    }

    /// Cancels a pipeline, or some of its workflows. This needs an account
    /// with push access.
    ///
    /// ```no_run
    /// # async fn run(pipelines: tangled::pipelines::PipelineHandler) -> tangled::Result<()> {
    /// // All workflows of the pipeline.
    /// pipelines.cancel("3mabc2xyz").send().await?;
    /// // Only some workflows.
    /// pipelines.cancel("3mabc2xyz").workflows(["build"]).send().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn cancel(&self, pipeline: impl Into<PipelineId>) -> CancelPipelineBuilder {
        CancelPipeline::builder(
            self.client.clone(),
            self.scope.repo.clone(),
            pipeline.into(),
        )
    }

    /// Approves a pipeline whose workflows wait for approval
    /// ([`WorkflowStatus::Blocked`](crate::models::WorkflowStatus::Blocked)).
    /// This needs an account with push access.
    ///
    /// The spindle blocks a pipeline, for example, when a pull request comes
    /// from a fork.
    pub fn approve(&self, pipeline: impl Into<PipelineId>) -> ApprovePipelineRequest {
        ApprovePipelineRequest {
            handler: self.clone(),
            pipeline: pipeline.into(),
        }
    }

    /// Runs a pipeline again, or some of its workflows. This needs an
    /// account with push access.
    ///
    /// The spindle makes a new pipeline. The old pipeline does not change.
    /// The request returns the ID of the new pipeline.
    ///
    /// ```no_run
    /// # async fn run(pipelines: tangled::pipelines::PipelineHandler) -> tangled::Result<()> {
    /// let rerun = pipelines.retry("3mabc2xyz").workflows(["test"]).send().await?;
    /// println!("follow {rerun}");
    /// # Ok(())
    /// # }
    /// ```
    pub fn retry(&self, pipeline: impl Into<PipelineId>) -> RetryPipelineBuilder {
        RetryPipeline::builder(
            self.client.clone(),
            self.scope.repo.clone(),
            pipeline.into(),
        )
    }

    /// Starts workflows by hand on a commit. This needs an account with push
    /// access.
    ///
    /// Only the workflows that have the manual trigger can start. See
    /// [`definitions`](PipelineHandler#method.definitions). The workflow gets
    /// each input as the environment variable `TANGLED_INPUT_<KEY>`.
    ///
    /// ```no_run
    /// # async fn run(pipelines: tangled::pipelines::PipelineHandler, head: tangled::ObjectId) -> tangled::Result<()> {
    /// let started = pipelines
    ///     .trigger()
    ///     .commit(head)
    ///     // Optional parameters
    ///     .git_ref("refs/heads/main")
    ///     .workflows(["deploy"])
    ///     .inputs([("ENVIRONMENT", "staging")])
    ///     // Send the request
    ///     .send()
    ///     .await?;
    /// println!("started {:?}", started.pipelines);
    /// # Ok(())
    /// # }
    /// ```
    pub fn trigger(&self) -> TriggerPipelineBuilder {
        TriggerPipeline::builder(self.client.clone(), self.scope.repo.clone())
    }
}

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder that lists pipelines. Get it from
        /// [`PipelineHandler::list`](PipelineHandler#method.list).
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
)]
pub(crate) struct ListPipelines {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    /// Only lists the pipelines that run on these commits.
    #[builder(default, with = |commits: impl IntoIterator<Item = gix_hash::ObjectId>| {
        commits.into_iter().collect()
    })]
    commits: Vec<gix_hash::ObjectId>,
    /// Only lists the pipelines that these kinds of event started. The
    /// default is all kinds.
    #[builder(default, with = |triggers: impl IntoIterator<Item = TriggerKind>| {
        triggers.into_iter().collect()
    })]
    triggers: Vec<TriggerKind>,
    /// Sets the number of pipelines on each page, from 1 to 250. The default
    /// of the spindle is 50.
    per_page: Option<u8>,
}

impl ListPipelines {
    async fn run(self) -> Result<Page<Pipeline>> {
        if let Some(per_page) = self.per_page
            && !(1..=MAX_PER_PAGE).contains(&per_page)
        {
            return Err(Error::invalid(
                "number of pipelines on a page (1 to 250)",
                per_page.to_string(),
            ));
        }
        let spindle = Spindle::of(&self.client, &self.repo).await?;
        let query = PipelineQuery {
            spindle,
            repo: self.repo,
            commits: self.commits.iter().map(ToString::to_string).collect(),
            triggers: self.triggers.iter().map(|kind| kind.nsid()).collect(),
            per_page: self.per_page,
        };
        pipelines_page(&self.client, query, None).await
    }
}

crate::handler::request!(ListPipelinesBuilder, list_pipelines_builder, Page<Pipeline>);

#[derive(Clone)]
struct PipelineQuery {
    spindle: Spindle,
    repo: RepoDid,
    commits: Vec<String>,
    triggers: Vec<&'static str>,
    per_page: Option<u8>,
}

#[derive(serde::Serialize)]
struct QueryParams<'a> {
    repo: &'a str,
    commits: &'a [String],
    triggers: &'a [&'static str],
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
}

#[derive(serde::Deserialize)]
struct QueryOutput {
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    total: Option<u64>,
    #[serde(default, deserialize_with = "crate::models::pipelines::null_is_empty")]
    pipelines: Vec<Pipeline>,
}

fn pipelines_page(
    client: &Tangled,
    query: PipelineQuery,
    cursor: Option<String>,
) -> BoxFuture<'_, Result<Page<Pipeline>>> {
    Box::pin(async move {
        let output: QueryOutput = get(
            client,
            &query.spindle,
            QUERY_PIPELINES,
            &QueryParams {
                repo: query.repo.as_str(),
                commits: &query.commits,
                triggers: &query.triggers,
                limit: query.per_page,
                cursor,
            },
        )
        .await?;
        for pipeline in &output.pipelines {
            check_repo(QUERY_PIPELINES, pipeline, &query.repo)?;
        }
        Ok(Page::with_next(
            output.pipelines,
            output.cursor,
            output.total,
            move |client: &Tangled, cursor: String| {
                pipelines_page(client, query.clone(), Some(cursor))
            },
        ))
    })
}

fn check_repo(nsid: &'static str, pipeline: &Pipeline, repo: &RepoDid) -> Result<()> {
    if pipeline.repo.as_str() == repo.as_str() {
        Ok(())
    } else {
        Err(Error::decode(
            nsid,
            format!(
                "the spindle sent pipeline {} of {}, not of {repo}",
                pipeline.id, pipeline.repo
            ),
        ))
    }
}

async fn get_pipeline(
    client: &Tangled,
    spindle: &Spindle,
    repo: &RepoDid,
    id: &PipelineId,
) -> Result<Pipeline> {
    let pipeline: Pipeline = get(
        client,
        spindle,
        GET_PIPELINE,
        &[("repo", repo.as_str()), ("pipeline", id.as_str())],
    )
    .await?;
    check_repo(GET_PIPELINE, &pipeline, repo)?;
    Ok(pipeline)
}

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder that lists workflow definitions. Get it from
        /// [`PipelineHandler::definitions`](PipelineHandler#method.definitions).
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
    on(String, into),
)]
pub(crate) struct ListDefinitions {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    /// Sets the branch, the tag or the commit to read the workflow files
    /// from. The default is `HEAD`, the default branch.
    git_ref: Option<String>,
}

#[derive(serde::Deserialize)]
struct DefinitionsOutput {
    #[serde(default, deserialize_with = "crate::models::pipelines::null_is_empty")]
    workflows: Vec<WorkflowDefinition>,
}

impl ListDefinitions {
    async fn run(self) -> Result<Vec<WorkflowDefinition>> {
        let spindle = Spindle::of(&self.client, &self.repo).await?;
        let mut params = vec![("repo", self.repo.as_str())];
        if let Some(git_ref) = &self.git_ref {
            params.push(("ref", git_ref.as_str()));
        }
        let output: DefinitionsOutput =
            get(&self.client, &spindle, LIST_DEFINITIONS, &params).await?;
        Ok(output.workflows)
    }
}

crate::handler::request!(
    ListDefinitionsBuilder,
    list_definitions_builder,
    Vec<WorkflowDefinition>
);

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder that cancels a pipeline. Get it from
        /// [`PipelineHandler::cancel`](PipelineHandler#method.cancel).
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
)]
pub(crate) struct CancelPipeline {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    #[builder(start_fn)]
    pipeline: PipelineId,
    /// Only cancels the workflows with these names. The default is all
    /// workflows of the pipeline.
    #[builder(default, with = |workflows: impl IntoIterator<Item = impl Into<String>>| {
        workflows.into_iter().map(Into::into).collect()
    })]
    workflows: Vec<String>,
}

impl CancelPipeline {
    async fn run(self) -> Result<()> {
        let body = serde_json::json!({
            "repo": self.repo.as_str(),
            "pipeline": self.pipeline.as_str(),
            "workflows": (!self.workflows.is_empty()).then_some(&self.workflows),
        });
        procedure(
            &self.client,
            &self.repo,
            CANCEL_PIPELINE,
            &without_nulls(body),
        )
        .await
        .map(drop)
    }
}

crate::handler::request!(CancelPipelineBuilder, cancel_pipeline_builder, ());

/// A request that approves a pipeline. Get it from
/// [`PipelineHandler::approve`](PipelineHandler#method.approve).
#[must_use]
#[derive(Clone, Debug)]
pub struct ApprovePipelineRequest {
    handler: PipelineHandler,
    pipeline: PipelineId,
}

impl ApprovePipelineRequest {
    /// Sends the request.
    ///
    /// # Errors
    ///
    /// - [`Error::Unauthenticated`] if the client has no account.
    /// - [`Error::Xrpc`] with the code `PipelineNotBlocked` if no workflow
    ///   waits for approval, `PipelineNotFound` if the pipeline does not
    ///   exist, or `AccessControl` if the account has no push access.
    pub async fn send(self) -> Result<()> {
        let repo = &self.handler.scope.repo;
        let body = serde_json::json!({
            "repo": repo.as_str(),
            "pipeline": self.pipeline.as_str(),
        });
        procedure(&self.handler.client, repo, APPROVE_PIPELINE, &body)
            .await
            .map(drop)
    }
}

impl Request for ApprovePipelineRequest {
    type Output = ();

    fn send(self) -> impl Future<Output = Result<()>> + Send {
        ApprovePipelineRequest::send(self)
    }
}

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder that runs a pipeline again. Get it from
        /// [`PipelineHandler::retry`](PipelineHandler#method.retry).
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
)]
pub(crate) struct RetryPipeline {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    #[builder(start_fn)]
    pipeline: PipelineId,
    /// Only runs the workflows with these names again. The default is all
    /// workflows of the pipeline.
    #[builder(default, with = |workflows: impl IntoIterator<Item = impl Into<String>>| {
        workflows.into_iter().map(Into::into).collect()
    })]
    workflows: Vec<String>,
}

#[derive(serde::Deserialize)]
struct RetryOutput {
    pipeline: PipelineId,
}

impl RetryPipeline {
    async fn run(self) -> Result<PipelineId> {
        let body = serde_json::json!({
            "repo": self.repo.as_str(),
            "pipeline": self.pipeline.as_str(),
            "workflows": (!self.workflows.is_empty()).then_some(&self.workflows),
        });
        let output = procedure(
            &self.client,
            &self.repo,
            RETRY_PIPELINE,
            &without_nulls(body),
        )
        .await?;
        crate::client::read_json::<RetryOutput>(RETRY_PIPELINE, output)
            .map(|output| output.pipeline)
    }
}

crate::handler::request!(RetryPipelineBuilder, retry_pipeline_builder, PipelineId);

#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder that starts workflows by hand. Get it from
        /// [`PipelineHandler::trigger`](PipelineHandler#method.trigger). The
        /// commit is required.
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
    on(String, into),
)]
pub(crate) struct TriggerPipeline {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    /// Sets the commit to run on. This is required. The commit must be on a
    /// branch or a tag of the repository.
    commit: gix_hash::ObjectId,
    /// Sets the ref that the commit came from, for example
    /// `refs/heads/main`. The workflow can read it.
    git_ref: Option<String>,
    /// Only starts the workflows with these names. The default is all
    /// workflows that can start by hand.
    #[builder(default, with = |workflows: impl IntoIterator<Item = impl Into<String>>| {
        workflows.into_iter().map(Into::into).collect()
    })]
    workflows: Vec<String>,
    /// Sets the inputs, as pairs of a name and a value. A name has letters,
    /// digits and `_`, and does not start with a digit.
    #[builder(default, with = |inputs: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>| {
        inputs
            .into_iter()
            .map(|(key, value)| Input { key: key.into(), value: value.into() })
            .collect()
    })]
    inputs: Vec<Input>,
}

#[derive(serde::Deserialize)]
struct NotifyOutput {
    #[serde(default)]
    ci: Option<NotifyCi>,
}

#[derive(serde::Deserialize)]
struct NotifyCi {
    #[serde(default, deserialize_with = "crate::models::pipelines::null_is_empty")]
    pipelines: Vec<PipelineId>,
    #[serde(default)]
    message: Option<String>,
}

impl TriggerPipeline {
    async fn run(self) -> Result<Triggered> {
        for input in &self.inputs {
            check_input(&input.key)?;
        }
        let event = serde_json::json!({
            "$type": MANUAL,
            "repo": self.repo.as_str(),
            "commit": self.commit.to_string(),
            "ref": self.git_ref,
            "workflows": (!self.workflows.is_empty()).then_some(&self.workflows),
            "inputs": (!self.inputs.is_empty()).then_some(&self.inputs),
        });
        let body = serde_json::json!({
            "repo": self.repo.as_str(),
            "event": without_nulls(event),
        });
        let response = procedure(&self.client, &self.repo, NOTIFY_EVENT, &body).await?;
        let ci = crate::client::read_json::<NotifyOutput>(NOTIFY_EVENT, response)?.ci;
        Ok(match ci {
            Some(ci) => Triggered {
                pipelines: ci.pipelines,
                message: ci.message,
            },
            None => Triggered {
                pipelines: Vec::new(),
                message: None,
            },
        })
    }
}

crate::handler::request!(TriggerPipelineBuilder, trigger_pipeline_builder, Triggered);

fn check_input(key: &str) -> Result<()> {
    let mut chars = key.chars();
    let usable = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|next| next.is_ascii_alphanumeric() || next == '_')
        && key.len() <= 64;
    if usable {
        Ok(())
    } else {
        Err(Error::invalid("workflow input name", key))
    }
}

/// The scope of a [`WorkflowHandler`]: the workflows of one pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workflows {
    repo: RepoDid,
    pipeline: PipelineId,
}

/// A handler for the workflows of one pipeline.
///
/// Created with [`PipelineHandler::workflows`](PipelineHandler#method.workflows).
/// The handler streams logs, so its calls need the `events` feature. To get
/// the status of the workflows,
/// [`read`](PipelineHandler#method.read) the pipeline.
///
/// | Call | Returns |
/// | --- | --- |
/// | [`logs`](WorkflowHandler#method.logs) | a [`LogStream`] of one workflow |
/// | [`all_logs`](WorkflowHandler#method.all_logs) | a [`LogStream`] of all workflows |
/// | [`logs_for`](WorkflowHandler#method.logs_for) | a [`LogStream`] of some workflows |
pub type WorkflowHandler = Handler<Workflows>;

impl Handler<Workflows> {
    /// Returns the ID of the pipeline.
    pub fn pipeline(&self) -> &PipelineId {
        &self.scope.pipeline
    }
}

#[cfg(feature = "events")]
pub use logs::{LogStream, LogsRequest};

#[cfg(feature = "events")]
mod logs {
    use std::time::Duration;

    use futures::StreamExt as _;

    use super::{Spindle, WorkflowHandler, Workflows, get_pipeline};
    use crate::error::{Error, Result};
    use crate::handler::{Handler, Request};
    use crate::models::pipelines::LogFrame;

    /// A stream of the log of one or more workflows. Get it from
    /// [`LogsRequest::send`].
    ///
    /// The stream starts at the first line, also for a workflow that
    /// finished. It ends when all its workflows are finished. If the
    /// connection drops, the stream returns an [`Error::Transport`] and ends.
    /// It does not connect again, because the spindle would send all lines
    /// again.
    pub type LogStream = futures::stream::BoxStream<'static, Result<LogFrame>>;

    impl Handler<Workflows> {
        /// Streams the log of one workflow.
        ///
        /// ```no_run
        /// # async fn run(pipelines: tangled::pipelines::PipelineHandler) -> tangled::Result<()> {
        /// use futures::TryStreamExt as _;
        ///
        /// let mut log = pipelines.workflows("3mabc2xyz").logs("build").send().await?;
        /// while let Some(frame) = log.try_next().await? {
        ///     println!("{frame:?}");
        /// }
        /// # Ok(())
        /// # }
        /// ```
        pub fn logs(&self, workflow: impl Into<String>) -> LogsRequest {
            LogsRequest {
                handler: self.clone(),
                workflows: vec![workflow.into()],
            }
        }

        /// Streams the logs of all workflows of the pipeline, on one
        /// connection. Use [`LogFrame::workflow`] to tell them apart.
        pub fn all_logs(&self) -> LogsRequest {
            LogsRequest {
                handler: self.clone(),
                workflows: Vec::new(),
            }
        }

        /// Streams the logs of some workflows of the pipeline, on one
        /// connection. Use [`LogFrame::workflow`] to tell them apart. With no
        /// names, this is the same as
        /// [`all_logs`](WorkflowHandler#method.all_logs).
        ///
        /// ```no_run
        /// # async fn run(pipelines: tangled::pipelines::PipelineHandler) -> tangled::Result<()> {
        /// let log = pipelines
        ///     .workflows("3mabc2xyz")
        ///     .logs_for(["build", "test"])
        ///     .send()
        ///     .await?;
        /// # Ok(())
        /// # }
        /// ```
        pub fn logs_for(
            &self,
            workflows: impl IntoIterator<Item = impl Into<String>>,
        ) -> LogsRequest {
            LogsRequest {
                handler: self.clone(),
                workflows: workflows.into_iter().map(Into::into).collect(),
            }
        }
    }

    /// A request that streams logs. Get it from
    /// [`WorkflowHandler::logs`](WorkflowHandler#method.logs) or
    /// [`WorkflowHandler::all_logs`](WorkflowHandler#method.all_logs).
    #[must_use]
    #[derive(Clone, Debug)]
    pub struct LogsRequest {
        handler: WorkflowHandler,
        workflows: Vec<String>,
    }

    impl LogsRequest {
        /// Reads the pipeline, then connects to the spindle and returns the
        /// stream.
        ///
        /// # Errors
        ///
        /// - [`Error::NotFound`] if the pipeline does not exist, or it has no
        ///   workflow with the name.
        /// - [`Error::Transport`] if the connection fails.
        pub async fn send(self) -> Result<LogStream> {
            let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
            self.send_with(jacquard_common::websocket::tungstenite_client::TungsteniteClient::new())
                .await
        }

        /// Connects with a WebSocket client that you supply, and returns the
        /// stream. See [`send`](LogsRequest::send).
        pub async fn send_with<W>(self, client: W) -> Result<LogStream>
        where
            W: jacquard_common::websocket::WebSocketClient + Send + 'static,
        {
            let scope = &self.handler.scope;
            let tangled = &self.handler.client;
            let spindle = Spindle::of(tangled, &scope.repo).await?;
            let pipeline = get_pipeline(tangled, &spindle, &scope.repo, &scope.pipeline).await?;
            if let Some(missing) = self
                .workflows
                .iter()
                .find(|name| pipeline.workflow(name).is_none())
            {
                return Err(Error::NotFound {
                    item: format!("workflow {missing} of pipeline {}", scope.pipeline),
                });
            }
            let mut url =
                url::Url::parse(&format!("{}/xrpc/{}", spindle.url, super::SUBSCRIBE_LOGS))
                    .map_err(|_| Error::invalid("spindle url", &spindle.url))?;
            let scheme = if url.scheme() == "http" { "ws" } else { "wss" };
            url.set_scheme(scheme)
                .map_err(|()| Error::invalid("spindle url", &spindle.url))?;
            {
                let mut query = url.query_pairs_mut();
                query.append_pair("repo", scope.repo.as_str());
                query.append_pair("pipeline", scope.pipeline.as_str());
                for workflow in &self.workflows {
                    query.append_pair("workflows", workflow);
                }
            }
            let connection = connect(&client, &url).await?;
            let (sender, receiver) = connection.split();
            let mut messages = receiver.into_inner();
            Ok(async_stream::try_stream! {
                let _sender = sender;
                while let Some(message) = messages.next().await {
                    match message {
                        Ok(jacquard_common::websocket::WsMessage::Binary(bytes)) => {
                            if let Some(frame) = decode_frame(&bytes)? {
                                yield frame;
                            }
                        }
                        Ok(jacquard_common::websocket::WsMessage::Close(_)) => break,
                        Ok(jacquard_common::websocket::WsMessage::Text(_)) => {}
                        Err(error) if *error.kind() == jacquard_common::stream::StreamErrorKind::Closed => break,
                        Err(error) => Err(transport(error))?,
                    }
                }
            }
            .boxed())
        }
    }

    impl Request for LogsRequest {
        type Output = LogStream;

        async fn send(self) -> Result<LogStream> {
            LogsRequest::send(self).await
        }
    }

    async fn connect<W: jacquard_common::websocket::WebSocketClient>(
        client: &W,
        url: &url::Url,
    ) -> Result<jacquard_common::websocket::WebSocketConnection> {
        let uri = jacquard_common::deps::fluent_uri::Uri::parse(url.as_str())
            .map_err(|_| Error::invalid("log stream URL", url.as_str()))?;
        let connecting = std::pin::pin!(client.connect(uri));
        let deadline = futures_timer::Delay::new(Duration::from_secs(10));
        match futures::future::select(connecting, deadline).await {
            futures::future::Either::Left((connected, _)) => connected.map_err(transport),
            futures::future::Either::Right(((), _)) => Err(transport(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the log stream connection timed out",
            ))),
        }
    }

    fn transport(error: impl std::error::Error + Send + Sync + 'static) -> Error {
        Error::Transport {
            nsid: super::SUBSCRIBE_LOGS.into(),
            sent: true,
            source: Box::new(error),
        }
    }

    #[derive(serde::Deserialize)]
    struct Header {
        op: i64,
        #[serde(default)]
        t: Option<String>,
    }

    #[derive(serde::Deserialize)]
    struct ErrorBody {
        error: String,
        #[serde(default)]
        message: Option<String>,
    }

    pub(super) fn decode_frame(bytes: &[u8]) -> Result<Option<LogFrame>> {
        let decode =
            |error: &dyn std::fmt::Display| Error::decode(super::SUBSCRIBE_LOGS, error.to_string());
        let mut body = bytes;
        let header: Header =
            serde_ipld_dagcbor::de::from_reader_once(&mut body).map_err(|error| decode(&error))?;
        match (header.op, header.t.as_deref()) {
            (1, Some("#control")) => serde_ipld_dagcbor::from_slice(body)
                .map(|step| Some(LogFrame::Step(step)))
                .map_err(|error| decode(&error)),
            (1, Some("#data")) => serde_ipld_dagcbor::from_slice(body)
                .map(|line| Some(LogFrame::Line(line)))
                .map_err(|error| decode(&error)),
            (-1, _) => {
                let body: ErrorBody =
                    serde_ipld_dagcbor::from_slice(body).map_err(|error| decode(&error))?;
                let status = if body.error.ends_with("NotFound") {
                    http::StatusCode::NOT_FOUND
                } else {
                    http::StatusCode::INTERNAL_SERVER_ERROR
                };
                Err(Error::Xrpc {
                    nsid: super::SUBSCRIBE_LOGS.into(),
                    status,
                    error: body.error,
                    message: body.message,
                    retry_after: None,
                })
            }
            _ => Ok(None),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Spindle {
    url: String,
    did: String,
}

impl Spindle {
    async fn of(client: &Tangled, repo: &RepoDid) -> Result<Self> {
        if let Some(url) = &client.writes.spindle {
            return Ok(Self {
                did: crate::did_web::from_host(url)?.to_string(),
                url: url.clone(),
            });
        }
        let record = client.resolver().lookup_repo(repo).await?;
        let url = record.spindle_url()?;
        let did = record.spindle_did().unwrap_or_default().to_owned();
        Ok(Self { url, did })
    }
}

async fn get<T, P>(client: &Tangled, spindle: &Spindle, nsid: &'static str, params: &P) -> Result<T>
where
    T: serde::de::DeserializeOwned,
    P: serde::Serialize + ?Sized,
{
    let url = crate::client::with_query(&format!("{}/xrpc/{nsid}", spindle.url), Some(params))?;
    let request = http::Request::builder()
        .method(http::Method::GET)
        .uri(&url)
        .header(http::header::ACCEPT, "application/json")
        .body(Vec::new())
        .map_err(|error| Error::request(nsid, error.to_string()))?;
    let response = send(client, nsid, request).await?;
    crate::client::read_json(nsid, response)
}

async fn procedure(
    client: &Tangled,
    repo: &RepoDid,
    nsid: &'static str,
    body: &serde_json::Value,
) -> Result<http::Response<Vec<u8>>> {
    let credentials = client.credentials()?;
    let spindle = Spindle::of(client, repo).await?;
    let token = match repo_token(client, repo, &spindle, nsid).await {
        Ok(token) => token,
        Err(_) => {
            credentials
                .service_token(client, &spindle.did, nsid)
                .await?
        }
    };
    let request = http::Request::builder()
        .method(http::Method::POST)
        .uri(format!("{}/xrpc/{nsid}", spindle.url))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .body(serde_json::to_vec(body).map_err(|error| Error::request(nsid, error.to_string()))?)
        .map_err(|error| Error::request(nsid, error.to_string()))?;
    let response = send(client, nsid, request).await?;
    let status = response.status();
    if status.is_success() {
        Ok(response)
    } else {
        Err(Error::from_body(nsid, status, response.body())
            .with_retry_after(crate::client::retry_after(response.headers())))
    }
}

#[derive(serde::Deserialize)]
struct MintOutput {
    token: String,
}

async fn repo_token(
    client: &Tangled,
    repo: &RepoDid,
    spindle: &Spindle,
    lxm: &'static str,
) -> Result<String> {
    let credentials = client.credentials()?;
    let knot = match &client.writes.knot {
        Some(knot) => knot.clone(),
        None => crate::write::knot_base(client.resolver().lookup_repo(repo).await?.knot()?)?,
    };
    let auth = credentials
        .service_token(client, repo.as_str(), MINT_TOKEN)
        .await?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let body = serde_json::json!({
        "repo": repo.as_str(),
        "aud": spindle.did,
        "lxm": lxm,
        "exp": now + REPO_TOKEN_SECONDS,
    });
    let request = http::Request::builder()
        .method(http::Method::POST)
        .uri(format!("{knot}/xrpc/{MINT_TOKEN}"))
        .header(CONTENT_TYPE, "application/json")
        .header(AUTHORIZATION, format!("Bearer {auth}"))
        .body(
            serde_json::to_vec(&body)
                .map_err(|error| Error::request(MINT_TOKEN, error.to_string()))?,
        )
        .map_err(|error| Error::request(MINT_TOKEN, error.to_string()))?;
    let response = send(client, MINT_TOKEN, request).await?;
    crate::client::read_json::<MintOutput>(MINT_TOKEN, response).map(|output| output.token)
}

async fn send(
    client: &Tangled,
    nsid: &'static str,
    request: http::Request<Vec<u8>>,
) -> Result<http::Response<Vec<u8>>> {
    client
        .http()
        .send(request)
        .await
        .map_err(|error| Error::Transport {
            nsid: nsid.into(),
            sent: error.sent,
            source: error.source,
        })
}

fn without_nulls(mut value: serde_json::Value) -> serde_json::Value {
    if let Some(object) = value.as_object_mut() {
        object.retain(|_, field| !field.is_null());
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_names_are_checked() {
        for good in ["ENV", "_x", "a1_b2"] {
            assert!(check_input(good).is_ok(), "{good}");
        }
        for bad in ["", "1abc", "has space", "dash-ed", &"x".repeat(65)] {
            assert!(check_input(bad).is_err(), "{bad}");
        }
    }

    #[cfg(feature = "events")]
    #[test]
    fn log_frames_decode() {
        use crate::models::pipelines::{LogFrame, OutputStream, StepStatus};

        #[derive(serde::Serialize)]
        struct Header<'a> {
            op: i64,
            #[serde(skip_serializing_if = "Option::is_none")]
            t: Option<&'a str>,
        }
        let frame = |header: Header<'_>, body: serde_json::Value| {
            let mut bytes = serde_ipld_dagcbor::to_vec(&header).unwrap();
            bytes.extend(serde_ipld_dagcbor::to_vec(&body).unwrap());
            bytes
        };

        let line = frame(
            Header {
                op: 1,
                t: Some("#data"),
            },
            serde_json::json!({
                "workflow": "build", "step": 2, "content": "ok", "stream": "stderr",
                "time": "2026-11-25T10:00:00Z"
            }),
        );
        match logs::decode_frame(&line).unwrap() {
            Some(LogFrame::Line(line)) => {
                assert_eq!(line.workflow, "build");
                assert_eq!(line.step, 2);
                assert_eq!(line.stream, OutputStream::Stderr);
            }
            other => panic!("{other:?}"),
        }

        let step = frame(
            Header {
                op: 1,
                t: Some("#control"),
            },
            serde_json::json!({
                "workflow": "build", "step": 1, "content": "clone", "status": "start",
                "kind": "system", "time": "2026-11-25T10:00:00Z"
            }),
        );
        match logs::decode_frame(&step).unwrap() {
            Some(LogFrame::Step(step)) => assert_eq!(step.status, Some(StepStatus::Start)),
            other => panic!("{other:?}"),
        }

        let unknown = frame(
            Header {
                op: 1,
                t: Some("#future"),
            },
            serde_json::json!({}),
        );
        assert!(logs::decode_frame(&unknown).unwrap().is_none());

        let error = frame(
            Header { op: -1, t: None },
            serde_json::json!({ "error": "PipelineNotFound", "message": "gone" }),
        );
        let error = logs::decode_frame(&error).unwrap_err();
        assert!(error.is_not_found());
        assert_eq!(error.code(), Some("PipelineNotFound"));
    }
}
