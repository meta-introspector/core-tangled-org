mod common;

use common::*;

#[tokio::test]
async fn trigger_runs_on_the_default_branch_at_its_tip() {
    let env = Env::new().await;

    let output = env
        .spindle(&[
            "pipeline",
            "trigger",
            COMMIT,
            "-w",
            "deploy.yml",
            "-i",
            "ENVIRONMENT=staging",
        ])
        .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "3mzstarted222\n");
    let stderr = text(&output.stderr);
    assert!(stderr.contains("queued"), "{stderr}");
    assert!(
        stderr.contains("started pipeline 3mzstarted222 on main at ae47abd5"),
        "{stderr}"
    );
    let event = &env.bodies("org.tangled.event.notifyEvent").await[0]["event"];
    assert_eq!(event["commit"], COMMIT);
    assert_eq!(event["ref"], "refs/heads/main");
    assert_eq!(event["workflows"], serde_json::json!(["deploy.yml"]));
    assert_eq!(
        event["inputs"],
        serde_json::json!([{ "key": "ENVIRONMENT", "value": "staging" }])
    );
}

#[tokio::test]
async fn trigger_takes_a_branch_that_is_not_in_the_checkout() {
    let env = Env::new().await;

    let output = env.spindle(&["pipeline", "trigger", "staging-zz"]).await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let event = &env.bodies("org.tangled.event.notifyEvent").await[0]["event"];
    assert_eq!(event["commit"], OTHER);
    assert_eq!(event["ref"], "refs/heads/staging-zz");
    assert!(event.get("workflows").is_none(), "{event}");
}

#[tokio::test]
async fn trigger_asks_for_a_ref_when_the_commit_is_the_tip_of_many() {
    let env = Env::new().await;

    let output = env.spindle(&["pipeline", "trigger", OTHER]).await;

    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("the commit ae99abd5 is the tip of staging-zz, v2"),
        "{stderr}"
    );
    assert!(stderr.contains("hint: choose one with --ref"), "{stderr}");
    assert_eq!(env.calls("org.tangled.event.notifyEvent").await, 0);
}

#[tokio::test]
async fn trigger_finds_a_tag_given_by_its_short_name() {
    let env = Env::new().await;

    let output = env
        .spindle(&["pipeline", "trigger", OTHER, "--ref", "v2"])
        .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let event = &env.bodies("org.tangled.event.notifyEvent").await[0]["event"];
    assert_eq!(event["ref"], "refs/tags/v2");
}

#[tokio::test]
async fn trigger_rejects_an_input_without_a_value() {
    let env = Env::new().await;

    let output = env
        .spindle(&["pipeline", "trigger", COMMIT, "-i", "ENVIRONMENT"])
        .await;

    assert_eq!(output.status.code(), Some(2));
    assert!(
        text(&output.stderr).contains("`ENVIRONMENT` is not KEY=VALUE"),
        "{}",
        text(&output.stderr)
    );
}

#[tokio::test]
async fn cancel_names_the_workflows() {
    let env = Env::new().await;

    let output = env
        .spindle(&["pipeline", "cancel", "3mzpipeline22", "-w", "lint.yml"])
        .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(
        text(&output.stderr).contains("cancelled lint.yml of pipeline 3mzpipeline22"),
        "{}",
        text(&output.stderr)
    );
    let body = &env.bodies("org.tangled.ci.cancelPipeline").await[0];
    assert_eq!(body["pipeline"], "3mzpipeline22");
    assert_eq!(body["workflows"], serde_json::json!(["lint.yml"]));
}

#[tokio::test]
async fn approve_explains_a_pipeline_that_is_not_blocked() {
    let env = Env::new().await;

    let approved = env.spindle(&["pipeline", "approve", "blocked"]).await;
    assert!(approved.status.success(), "{}", text(&approved.stderr));
    assert!(text(&approved.stderr).contains("approved pipeline blocked"));

    let refused = env.spindle(&["pipeline", "approve", "3mzpipeline22"]).await;
    assert_eq!(refused.status.code(), Some(1));
    let stderr = text(&refused.stderr);
    assert!(
        stderr.contains("no workflow of pipeline 3mzpipeline22 is waiting for approval"),
        "{stderr}"
    );
}

#[tokio::test]
async fn retry_failed_reruns_the_workflows_that_did_not_succeed() {
    let env = Env::new().await;

    let output = env
        .spindle(&["pipeline", "retry", "3mzpipeline22", "--failed"])
        .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "3mzrerun22222\n");
    let body = &env.bodies("org.tangled.ci.retryPipeline").await[0];
    assert_eq!(
        body["workflows"],
        serde_json::json!(["lint.yml", "deploy.yml"])
    );
}

#[tokio::test]
async fn retry_without_workflows_reruns_all_of_them() {
    let env = Env::new().await;

    let output = env.spindle(&["pipeline", "rerun", "3mzpipeline22"]).await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let body = &env.bodies("org.tangled.ci.retryPipeline").await[0];
    assert!(body.get("workflows").is_none(), "{body}");
    assert_eq!(env.calls("org.tangled.ci.getPipeline").await, 0);
}

#[tokio::test]
async fn retry_failed_and_workflow_conflict() {
    let env = Env::new().await;

    let output = env
        .spindle(&["pipeline", "retry", "3mzpipeline22", "--failed", "-w", "a"])
        .await;

    assert_eq!(output.status.code(), Some(2));
}

#[tokio::test]
async fn status_shows_the_tip_of_the_default_branch() {
    let env = Env::new().await;

    let output = env.spindle(&["pipeline", "status", "--exit-status"]).await;

    assert_eq!(output.status.code(), Some(1));
    let stdout = text(&output.stdout);
    assert!(stdout.starts_with("pipeline 3mzpipeline22 "), "{stdout}");
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("pipeline 3mzpipeline22 on main didn't succeed"),
        "{stderr}"
    );
    let queries = env.queries("org.tangled.ci.queryPipelines").await;
    assert!(
        queries[0].contains(&format!("commits={COMMIT}")),
        "{queries:?}"
    );
    assert!(queries[0].contains("limit=1"), "{queries:?}");
}

#[tokio::test]
async fn status_of_another_branch() {
    let env = Env::new().await;

    let output = env
        .spindle(&["pipeline", "status", "-b", "staging-zz", "-F", "json"])
        .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let pipeline: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(pipeline["id"], "3mzpipeline22");
    let queries = env.queries("org.tangled.ci.queryPipelines").await;
    assert!(
        queries[0].contains(&format!("commits={OTHER}")),
        "{queries:?}"
    );
}

#[tokio::test]
async fn status_of_a_missing_branch() {
    let env = Env::new().await;

    let output = env.spindle(&["pipeline", "status", "-b", "nope"]).await;

    assert_eq!(output.status.code(), Some(1));
    assert!(
        text(&output.stderr).contains("has no branch `nope`"),
        "{}",
        text(&output.stderr)
    );
}
