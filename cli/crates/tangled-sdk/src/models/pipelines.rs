//! The pipeline models.
//!
//! A **spindle** is the CI server of a repository. Each push, pull request,
//! schedule or manual start can make a [`Pipeline`] on the spindle. A pipeline
//! runs one or more workflows on one commit. Each [`WorkflowRun`] has a
//! [`WorkflowStatus`]. While a workflow runs, the spindle streams its log as
//! [`LogFrame`]s.
//!
//! The spindle keeps these models, not a PDS or a knot. They are not records,
//! so they have no AT URI and no CID.

use std::fmt;
use std::time::Duration;

use crate::error::Result;

/// The ID of a pipeline. The spindle assigns it.
///
/// The calls of [`PipelineHandler`](crate::pipelines::PipelineHandler) take
/// anything that converts to a `PipelineId`: a `&str`, a `String`, a
/// [`Pipeline`] or another `PipelineId`.
///
/// ```
/// let id = tangled::models::PipelineId::from("3mabc2xyz");
/// assert_eq!(id.as_str(), "3mabc2xyz");
/// ```
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct PipelineId(String);

impl PipelineId {
    /// Returns the ID as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PipelineId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for PipelineId {
    fn from(id: &str) -> Self {
        Self(id.trim().to_owned())
    }
}

impl From<String> for PipelineId {
    fn from(id: String) -> Self {
        Self::from(id.as_str())
    }
}

impl From<&String> for PipelineId {
    fn from(id: &String) -> Self {
        Self::from(id.as_str())
    }
}

impl From<&PipelineId> for PipelineId {
    fn from(id: &PipelineId) -> Self {
        id.clone()
    }
}

impl From<&Pipeline> for PipelineId {
    fn from(pipeline: &Pipeline) -> Self {
        pipeline.id.clone()
    }
}

/// A CI pipeline: the workflows that one event started on one commit.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pipeline {
    /// The ID of the pipeline.
    pub id: PipelineId,
    /// The DID of the repository.
    pub repo: jacquard_common::types::string::Did,
    /// The commit that the pipeline runs on, as hex. See
    /// [`commit_id`](Pipeline::commit_id).
    pub commit: String,
    /// The repository that the spindle got the commit from, if it is not
    /// [`repo`](Pipeline::repo). For example, the fork of a pull request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_repo: Option<jacquard_common::types::string::Did>,
    /// The time that the spindle made the pipeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<jacquard_common::types::datetime::Datetime>,
    /// The event that started the pipeline.
    pub trigger: Trigger,
    /// The workflows of the pipeline, each with its status.
    #[serde(default, deserialize_with = "null_is_empty")]
    pub workflows: Vec<WorkflowRun>,
}

impl Pipeline {
    /// Returns the commit as an object ID.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`](crate::Error::Invalid) if the commit is not a hex object ID.
    pub fn commit_id(&self) -> Result<gix_hash::ObjectId> {
        crate::util::object_id("commit id", &self.commit)
    }

    /// Returns the workflow with this name, or `None`. This sends no
    /// request.
    pub fn workflow(&self, name: &str) -> Option<&WorkflowRun> {
        self.workflows.iter().find(|run| run.id == name)
    }

    /// Returns `true` if all workflows are finished. See
    /// [`WorkflowStatus::is_finished`].
    pub fn is_finished(&self) -> bool {
        self.workflows.iter().all(|run| run.status.is_finished())
    }

    /// Returns `true` if all workflows finished with
    /// [`WorkflowStatus::Success`].
    pub fn is_success(&self) -> bool {
        self.workflows
            .iter()
            .all(|run| run.status == WorkflowStatus::Success)
    }
}

/// One workflow of a [`Pipeline`], and its status.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowRun {
    /// The name of the workflow in the pipeline. The log calls take this
    /// name.
    pub id: String,
    /// The name to show, if it is not the same as [`id`](WorkflowRun::id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The status now. The spindle does not keep the old statuses.
    pub status: WorkflowStatus,
    /// The time that the workflow started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<jacquard_common::types::datetime::Datetime>,
    /// The time that the workflow finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<jacquard_common::types::datetime::Datetime>,
    /// Why the workflow failed, if the spindle knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The definition that the spindle ran.
    pub definition: WorkflowDefinition,
}

impl WorkflowRun {
    /// Returns the name to show: [`name`](WorkflowRun::name), or else
    /// [`id`](WorkflowRun::id).
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    /// Returns the time from the start to the end. Returns `None` if the
    /// workflow did not start or did not finish.
    pub fn duration(&self) -> Option<Duration> {
        let started = self.started_at.as_ref()?.timestamp_millis();
        let finished = self.finished_at.as_ref()?.timestamp_millis();
        u64::try_from(finished - started)
            .ok()
            .map(Duration::from_millis)
    }
}

/// The status of a [`WorkflowRun`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum WorkflowStatus {
    /// The workflow waits for a runner.
    Pending,
    /// The workflow waits for a person with push access to approve it. See
    /// [`approve`](crate::pipelines::PipelineHandler#method.approve).
    Blocked,
    /// The workflow runs.
    Running,
    /// A step failed.
    Failed,
    /// The workflow ran for too long, and the spindle stopped it.
    Timeout,
    /// A person cancelled the workflow.
    Cancelled,
    /// All steps finished with no error.
    Success,
    /// A status that this version of the SDK does not know.
    #[serde(other)]
    Unknown,
}

impl WorkflowStatus {
    /// Returns `true` if the workflow will not change again: `Failed`,
    /// `Timeout`, `Cancelled` or `Success`.
    pub fn is_finished(self) -> bool {
        matches!(
            self,
            Self::Failed | Self::Timeout | Self::Cancelled | Self::Success
        )
    }

    /// Returns the status as the spindle writes it, for example `running`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Blocked => "blocked",
            Self::Running => "running",
            Self::Failed => "failed",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::Success => "success",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for WorkflowStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The kind of event that starts a pipeline. Use it to filter
/// [`list`](crate::pipelines::PipelineHandler#method.list).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TriggerKind {
    /// A push to a branch or a tag.
    Push,
    /// A new pull request, or a new version of one.
    PullRequest,
    /// A person started the pipeline. See
    /// [`trigger`](crate::pipelines::PipelineHandler#method.trigger).
    Manual,
    /// The cron schedule of a workflow.
    Schedule,
}

impl TriggerKind {
    /// Returns the NSID of the trigger, for example `org.tangled.event.push`.
    pub fn nsid(self) -> &'static str {
        match self {
            Self::Push => PUSH,
            Self::PullRequest => PULL_REQUEST,
            Self::Manual => MANUAL,
            Self::Schedule => SCHEDULE,
        }
    }
}

const PUSH: &str = "org.tangled.event.push";
const PULL_REQUEST: &str = "org.tangled.event.pullRequest";
pub(crate) const MANUAL: &str = "org.tangled.ci.trigger.manual";
const SCHEDULE: &str = "org.tangled.ci.trigger.schedule";

/// The event that started a [`Pipeline`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Trigger {
    /// A push.
    Push(PushTrigger),
    /// A pull request.
    PullRequest(PullRequestTrigger),
    /// A person started the pipeline.
    Manual(ManualTrigger),
    /// The cron schedule of a workflow.
    Schedule(ScheduleTrigger),
    /// A trigger that this version of the SDK does not know, as JSON.
    Unknown(serde_json::Value),
}

impl Trigger {
    /// Returns the kind of the trigger, or `None` for
    /// [`Trigger::Unknown`].
    pub fn kind(&self) -> Option<TriggerKind> {
        match self {
            Self::Push(_) => Some(TriggerKind::Push),
            Self::PullRequest(_) => Some(TriggerKind::PullRequest),
            Self::Manual(_) => Some(TriggerKind::Manual),
            Self::Schedule(_) => Some(TriggerKind::Schedule),
            Self::Unknown(_) => None,
        }
    }

    /// Returns the ref that the trigger is for, if it has one. For a pull
    /// request, this is the target branch.
    pub fn git_ref(&self) -> Option<&str> {
        match self {
            Self::Push(push) => Some(&push.git_ref),
            Self::PullRequest(pull) => pull.target_branch.as_deref(),
            Self::Manual(manual) => manual.git_ref.as_deref(),
            Self::Schedule(schedule) => Some(&schedule.git_ref),
            Self::Unknown(_) => None,
        }
    }
}

/// A push that started a pipeline.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushTrigger {
    /// The ref that changed, for example `refs/heads/main`.
    #[serde(rename = "ref")]
    pub git_ref: String,
    /// The commit before the push, as hex.
    pub old_sha: String,
    /// The commit after the push, as hex.
    pub new_sha: String,
    /// The account that pushed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<jacquard_common::types::string::Did>,
}

/// A pull request that started a pipeline.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestTrigger {
    /// The AT URI of the pull request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<jacquard_common::types::string::AtUri>,
    /// What happened to the pull request, for example `opened`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// The branch that the pull request comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_branch: Option<String>,
    /// The repository that the pull request comes from, if it is a fork.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_repo: Option<jacquard_common::types::string::Did>,
    /// The head commit of the pull request, as hex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha: Option<String>,
    /// The branch that the pull request merges into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_branch: Option<String>,
}

/// A manual start of a pipeline.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualTrigger {
    /// The commit, as hex.
    pub commit: String,
    /// The ref that the commit came from, if the person gave one.
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    /// The workflows that the person asked for. Empty means all workflows
    /// that can start by hand.
    #[serde(default, deserialize_with = "null_is_empty")]
    pub workflows: Vec<String>,
    /// The inputs that the person gave.
    #[serde(default, deserialize_with = "null_is_empty")]
    pub inputs: Vec<Input>,
}

/// An input of a manual start: a name and a value. The workflow gets it as
/// the environment variable `TANGLED_INPUT_<KEY>`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Input {
    /// The name.
    pub key: String,
    /// The value.
    pub value: String,
}

/// A schedule that started a pipeline.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleTrigger {
    /// The branch, which is the default branch of the repository.
    #[serde(rename = "ref")]
    pub git_ref: String,
    /// The commit, as hex: the head of the branch at the start.
    pub commit: String,
    /// The tick of the schedule that this run is for, to the minute.
    pub scheduled_at: jacquard_common::types::datetime::Datetime,
}

impl serde::Serialize for Trigger {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let tagged = |nsid: &str, value: serde_json::Result<serde_json::Value>| {
            let mut value = value.map_err(serde::ser::Error::custom)?;
            if let Some(object) = value.as_object_mut() {
                object.insert("$type".to_owned(), nsid.into());
            }
            Ok(value)
        };
        let value = match self {
            Self::Push(push) => tagged(PUSH, serde_json::to_value(push))?,
            Self::PullRequest(pull) => tagged(PULL_REQUEST, serde_json::to_value(pull))?,
            Self::Manual(manual) => tagged(MANUAL, serde_json::to_value(manual))?,
            Self::Schedule(schedule) => tagged(SCHEDULE, serde_json::to_value(schedule))?,
            Self::Unknown(value) => value.clone(),
        };
        value.serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Trigger {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let nsid = value
            .get("$type")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let parse = |value: serde_json::Value| match nsid.as_deref() {
            Some(PUSH) => serde_json::from_value(value).map(Self::Push),
            Some(PULL_REQUEST) => serde_json::from_value(value).map(Self::PullRequest),
            Some(MANUAL) => serde_json::from_value(value).map(Self::Manual),
            Some(SCHEDULE) => serde_json::from_value(value).map(Self::Schedule),
            _ => Ok(Self::Unknown(value)),
        };
        parse(value).map_err(serde::de::Error::custom)
    }
}

/// A workflow definition: a workflow file, as the spindle reads it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDefinition {
    /// The name of the workflow.
    pub id: String,
    /// The name to show, if the file has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A hash of the definition. Two runs with the same hash ran the same
    /// definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// Where the definition is.
    pub source: WorkflowSource,
    /// The NSIDs of the events that start the workflow. See
    /// [`TriggerKind::nsid`].
    #[serde(default, deserialize_with = "null_is_empty")]
    pub triggers: Vec<String>,
}

impl WorkflowDefinition {
    /// Returns `true` if the event starts this workflow.
    pub fn runs_on(&self, kind: TriggerKind) -> bool {
        self.triggers.iter().any(|nsid| nsid == kind.nsid())
    }

    /// Returns `true` if a person can start this workflow with
    /// [`trigger`](crate::pipelines::PipelineHandler#method.trigger).
    pub fn is_manual(&self) -> bool {
        self.runs_on(TriggerKind::Manual)
    }
}

/// Where a [`WorkflowDefinition`] is.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "$type")]
#[non_exhaustive]
pub enum WorkflowSource {
    /// A file in a repository.
    #[serde(rename = "org.tangled.ci.defs#fileSource")]
    File(FileSource),
    /// A definition outside Tangled.
    #[serde(rename = "org.tangled.ci.defs#externalSource")]
    External(ExternalSource),
    /// A source that this version of the SDK does not know.
    #[serde(other)]
    Unknown,
}

/// A workflow file in a repository.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileSource {
    /// The DID of the repository.
    pub repo: jacquard_common::types::string::Did,
    /// The commit that the file is from, as hex.
    pub commit: String,
    /// The path of the file, for example `.tangled/workflows/build.yml`.
    pub path: String,
    /// The lines of the file that are the workflow, if it is not all of the
    /// file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<LineRange>,
}

/// A range of lines. The first line is 1, and `end` is in the range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LineRange {
    /// The first line.
    pub start: u64,
    /// The last line.
    pub end: u64,
}

/// A workflow definition outside Tangled.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExternalSource {
    /// The URL of the definition.
    pub link: String,
    /// The name of the source to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// One frame of a workflow log.
///
/// The spindle sends a [`LogFrame::Step`] when a step starts and when it
/// ends, and a [`LogFrame::Line`] for each line that a step writes.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "$type")]
#[non_exhaustive]
pub enum LogFrame {
    /// A step started or ended.
    #[serde(rename = "#control")]
    Step(StepEvent),
    /// A step wrote a line.
    #[serde(rename = "#data")]
    Line(LogLine),
}

impl LogFrame {
    /// Returns the name of the workflow that the frame is for.
    pub fn workflow(&self) -> &str {
        match self {
            Self::Step(step) => &step.workflow,
            Self::Line(line) => &line.workflow,
        }
    }

    /// Returns the number of the step that the frame is for.
    pub fn step(&self) -> i64 {
        match self {
            Self::Step(step) => step.step,
            Self::Line(line) => line.step,
        }
    }
}

/// A step of a workflow started or ended.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StepEvent {
    /// The name of the workflow.
    pub workflow: String,
    /// The number of the step.
    pub step: i64,
    /// The name of the step.
    pub content: String,
    /// The command of the step, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// `Start` or `End`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<StepStatus>,
    /// Whether the spindle or the workflow file added the step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<StepKind>,
    /// How the step ended. Only an end frame of a step that can fail has
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<StepOutcome>,
    /// The time of the event.
    pub time: jacquard_common::types::datetime::Datetime,
}

/// The status in a [`StepEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum StepStatus {
    /// The step started.
    Start,
    /// The step ended.
    End,
    /// A status that this version of the SDK does not know.
    #[serde(other)]
    Unknown,
}

/// The kind of a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum StepKind {
    /// The spindle added the step, for example the clone.
    System,
    /// The step is in the workflow file.
    User,
    /// A kind that this version of the SDK does not know.
    #[serde(other)]
    Unknown,
}

/// How a step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum StepOutcome {
    /// The step finished with no error.
    Success,
    /// The step failed.
    Failed,
    /// An outcome that this version of the SDK does not know.
    #[serde(other)]
    Unknown,
}

/// A line that a step wrote.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LogLine {
    /// The name of the workflow.
    pub workflow: String,
    /// The number of the step.
    pub step: i64,
    /// The text of the line. It usually ends with `\n`.
    pub content: String,
    /// `Stdout` or `Stderr`.
    pub stream: OutputStream,
    /// The time that the step wrote the line.
    pub time: jacquard_common::types::datetime::Datetime,
}

/// The output that a [`LogLine`] came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum OutputStream {
    /// Standard output.
    Stdout,
    /// Standard error.
    Stderr,
    /// An output that this version of the SDK does not know.
    #[serde(other)]
    Unknown,
}

/// The result of a manual start. See
/// [`trigger`](crate::pipelines::PipelineHandler#method.trigger).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Triggered {
    /// The IDs of the new pipelines. The spindle usually makes one.
    pub pipelines: Vec<PipelineId>,
    /// A message from the spindle, if it sent one.
    pub message: Option<String>,
}

pub(crate) fn null_is_empty<'de, D, T>(deserializer: D) -> std::result::Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    Ok(<Option<Vec<T>> as serde::Deserialize>::deserialize(deserializer)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pipeline() -> serde_json::Value {
        serde_json::json!({
            "id": "3mabc",
            "repo": "did:plc:repo",
            "commit": "ae47abd582bb137cfbd234ab33332e4064efc98d",
            "createdAt": "2026-11-25T10:00:00Z",
            "trigger": {
                "$type": "org.tangled.event.push",
                "ref": "refs/heads/main",
                "oldSha": "0000000000000000000000000000000000000000",
                "newSha": "ae47abd582bb137cfbd234ab33332e4064efc98d",
                "repo": "did:plc:repo"
            },
            "workflows": [
                {
                    "id": "build",
                    "status": "success",
                    "startedAt": "2026-11-25T10:00:00Z",
                    "finishedAt": "2026-11-25T10:01:30Z",
                    "definition": {
                        "id": "build",
                        "source": {
                            "$type": "org.tangled.ci.defs#fileSource",
                            "repo": "did:plc:repo",
                            "commit": "ae47abd582bb137cfbd234ab33332e4064efc98d",
                            "path": ".tangled/workflows/build.yml"
                        },
                        "triggers": ["org.tangled.event.push", "org.tangled.ci.trigger.manual"]
                    }
                },
                {
                    "id": "lint",
                    "status": "queued-on-mars",
                    "definition": {
                        "id": "lint",
                        "source": { "$type": "org.tangled.ci.defs#somethingNew" },
                        "triggers": null
                    }
                }
            ]
        })
    }

    #[test]
    fn reads_a_pipeline() {
        let pipeline: Pipeline = serde_json::from_value(pipeline()).unwrap();
        assert_eq!(pipeline.id.as_str(), "3mabc");
        assert_eq!(pipeline.trigger.kind(), Some(TriggerKind::Push));
        assert_eq!(pipeline.trigger.git_ref(), Some("refs/heads/main"));
        assert!(pipeline.commit_id().is_ok());
        let build = pipeline.workflow("build").unwrap();
        assert_eq!(build.status, WorkflowStatus::Success);
        assert_eq!(build.duration(), Some(Duration::from_secs(90)));
        assert!(build.definition.is_manual());
        assert!(matches!(build.definition.source, WorkflowSource::File(_)));
        let lint = pipeline.workflow("lint").unwrap();
        assert_eq!(lint.status, WorkflowStatus::Unknown);
        assert_eq!(lint.duration(), None);
        assert!(matches!(lint.definition.source, WorkflowSource::Unknown));
        assert!(!pipeline.is_finished());
        assert!(pipeline.workflow("deploy").is_none());
    }

    #[test]
    fn unknown_triggers_and_null_workflows_are_kept() {
        let mut value = pipeline();
        value["trigger"] = serde_json::json!({ "$type": "org.example.future", "x": 1 });
        value["workflows"] = serde_json::Value::Null;
        let pipeline: Pipeline = serde_json::from_value(value).unwrap();
        assert_eq!(pipeline.trigger.kind(), None);
        assert!(pipeline.workflows.is_empty());
        let back = serde_json::to_value(&pipeline).unwrap();
        assert_eq!(back["trigger"]["$type"], "org.example.future");
    }

    #[test]
    fn triggers_serialize_with_their_type() {
        let pipeline: Pipeline = serde_json::from_value(pipeline()).unwrap();
        let back = serde_json::to_value(&pipeline).unwrap();
        assert_eq!(back["trigger"]["$type"], PUSH);
        assert_eq!(back["trigger"]["ref"], "refs/heads/main");
        let again: Pipeline = serde_json::from_value(back).unwrap();
        assert_eq!(again, pipeline);
    }

    #[test]
    fn statuses_know_when_they_are_finished() {
        for status in [
            WorkflowStatus::Failed,
            WorkflowStatus::Timeout,
            WorkflowStatus::Cancelled,
            WorkflowStatus::Success,
        ] {
            assert!(status.is_finished(), "{status}");
        }
        for status in [
            WorkflowStatus::Pending,
            WorkflowStatus::Blocked,
            WorkflowStatus::Running,
            WorkflowStatus::Unknown,
        ] {
            assert!(!status.is_finished(), "{status}");
        }
    }
}
