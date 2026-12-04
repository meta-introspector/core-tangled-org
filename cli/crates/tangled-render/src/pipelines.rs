use tangled_template::{CommitId, Object, Value};

use crate::objects::{account, timestamp};

#[derive(Debug, Clone, Default)]
pub struct WorkflowFields {
    pub name: String,
    pub status: String,
    pub duration_secs: Option<u64>,
    pub error: String,
    pub path: String,
    pub url: String,
}

#[derive(Debug, Clone, Default)]
pub struct PipelineFields {
    pub id: String,
    pub commit: String,
    pub trigger: String,
    pub git_ref: String,
    pub source: String,
    pub created: Option<String>,
    pub source_repo: String,
    pub url: String,
    pub repo: String,
    pub workflows: Vec<WorkflowFields>,
}

const ORDER: &[&str] = &[
    "running",
    "pending",
    "blocked",
    "failed",
    "timeout",
    "cancelled",
    "success",
];

pub(crate) fn overall_status<'a>(statuses: impl IntoIterator<Item = &'a str>) -> &'static str {
    let statuses: Vec<&str> = statuses.into_iter().collect();
    ORDER
        .iter()
        .find(|status| statuses.contains(status))
        .copied()
        .unwrap_or(if statuses.is_empty() {
            "pending"
        } else {
            "unknown"
        })
}

fn status(name: &str) -> Object {
    let symbol = match name {
        "success" => "✓",
        "failed" | "timeout" => "✗",
        "running" => "●",
        "cancelled" => "⊘",
        "pending" | "blocked" => "○",
        _ => "?",
    };
    let finished = matches!(name, "success" | "failed" | "timeout" | "cancelled");
    Object::new("Status", name)
        .with("name", name)
        .with("symbol", symbol)
        .with("is_success", name == "success")
        .with("is_failed", matches!(name, "failed" | "timeout"))
        .with("is_running", name == "running")
        .with("is_finished", finished)
}

pub(crate) fn duration_text(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
    }
}

fn workflow(fields: &WorkflowFields) -> Value {
    Value::from(
        Object::new("Workflow", fields.name.clone())
            .with("name", fields.name.clone())
            .with("status", status(&fields.status))
            .with(
                "duration",
                fields.duration_secs.map(duration_text).unwrap_or_default(),
            )
            .with(
                "duration_secs",
                fields
                    .duration_secs
                    .and_then(|secs| i64::try_from(secs).ok())
                    .unwrap_or_default(),
            )
            .with("error", fields.error.clone())
            .with("path", fields.path.clone())
            .with("url", fields.url.clone()),
    )
}

pub fn pipelines(all: &[PipelineFields]) -> Vec<Value> {
    let commits = CommitId::unique_among(all.iter().map(|fields| fields.commit.as_str()));
    all.iter()
        .zip(commits)
        .map(|(fields, commit)| pipeline_with(fields, commit))
        .collect()
}

pub fn pipeline(fields: &PipelineFields) -> Value {
    let commit = CommitId::unique_among([fields.commit.as_str()]).remove(0);
    pipeline_with(fields, commit)
}

fn pipeline_with(fields: &PipelineFields, commit: CommitId) -> Value {
    let overall = overall_status(fields.workflows.iter().map(|run| run.status.as_str()));
    let passed = fields
        .workflows
        .iter()
        .filter(|run| run.status == "success")
        .count();
    let count = |count: usize| i64::try_from(count).unwrap_or(i64::MAX);
    Value::from(
        Object::new("Pipeline", fields.id.clone())
            .with("id", fields.id.clone())
            .with("status", status(overall))
            .with("passed", count(passed))
            .with("total", count(fields.workflows.len()))
            .with("commit", commit)
            .with("trigger", fields.trigger.clone())
            .with("ref", fields.git_ref.clone())
            .with("source", fields.source.clone())
            .with(
                "created",
                timestamp(fields.created.as_deref().unwrap_or_default()),
            )
            .with("source_repo", fields.source_repo.clone())
            .with(
                "workflows",
                Value::list(fields.workflows.iter().map(workflow)),
            )
            .with("url", fields.url.clone())
            .with("repo", fields.repo.clone()),
    )
}

pub fn secret(key: &str, created: &str, by: &str, by_handle: Option<&str>) -> Value {
    Value::from(
        Object::new("Secret", key)
            .with("key", key)
            .with("created", timestamp(created))
            .with("created_by", account(by, by_handle)),
    )
}
