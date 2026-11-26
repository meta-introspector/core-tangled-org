//! Lists, shows, follows, starts, cancels, approves and retries the CI
//! pipelines of a repository.
//!
//! ```sh
//! cargo run -p tangled-sdk --features events --example pipelines -- OWNER NAME list [PER_PAGE]
//! cargo run -p tangled-sdk --features events --example pipelines -- OWNER NAME show PIPELINE
//! cargo run -p tangled-sdk --features events --example pipelines -- OWNER NAME logs PIPELINE [WORKFLOW]
//! cargo run -p tangled-sdk --features events --example pipelines -- OWNER NAME definitions [REF]
//! ```
//!
//! These commands need an account with push access. Set `TANGLED_HANDLE` and
//! `TANGLED_PASSWORD`:
//!
//! ```sh
//! cargo run -p tangled-sdk --features events --example pipelines -- OWNER NAME trigger COMMIT [REF [WORKFLOW]]
//! cargo run -p tangled-sdk --features events --example pipelines -- OWNER NAME cancel PIPELINE
//! cargo run -p tangled-sdk --features events --example pipelines -- OWNER NAME approve PIPELINE
//! cargo run -p tangled-sdk --features events --example pipelines -- OWNER NAME retry PIPELINE
//! ```
//!
//! Set `TANGLED_SPINDLE` to a URL to use that spindle, and not the spindle
//! that the repository names.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod common;

use futures::TryStreamExt as _;
use tangled::models::pipelines::{LogFrame, OutputStream, StepStatus};

#[tokio::main]
async fn main() -> tangled::Result<()> {
    let command = common::arg(3, "a command");
    let tangled = match command.as_str() {
        "trigger" | "cancel" | "approve" | "retry" => {
            common::client()?
                .login(
                    common::var("TANGLED_HANDLE"),
                    common::var("TANGLED_PASSWORD"),
                )
                .send()
                .await?
        }
        _ => common::client()?.as_ref().clone(),
    };
    let tangled = match std::env::var("TANGLED_SPINDLE") {
        Ok(spindle) => tangled.with_spindle(&spindle)?,
        Err(_) => tangled,
    };
    let repo = tangled
        .resolve_repo(&common::arg(1, "OWNER"), &common::arg(2, "NAME"))
        .await?;
    let pipelines = tangled.repo(repo).pipelines();
    let arg = |index: usize| std::env::args().nth(index);

    match command.as_str() {
        "list" => {
            let per_page = arg(4)
                .map_or(Ok(10), |text| text.parse())
                .expect("PER_PAGE is a number");
            let page = pipelines.list().per_page(per_page).send().await?;
            println!(
                "{} pipelines in total, newest first:",
                page.total.unwrap_or(0)
            );
            for pipeline in &page {
                print_pipeline(pipeline);
            }
            if page.has_next() {
                println!("there are more pages");
            }
        }
        "show" => {
            let pipeline = pipelines.read(common::arg(4, "PIPELINE")).send().await?;
            print_pipeline(&pipeline);
            for run in &pipeline.workflows {
                if let Some(error) = &run.error {
                    println!("  {} failed: {error}", run.id);
                }
                if let tangled::models::pipelines::WorkflowSource::File(file) =
                    &run.definition.source
                {
                    println!("  {} is {}", run.id, file.path);
                }
            }
        }
        "logs" => {
            let workflows = pipelines.workflows(common::arg(4, "PIPELINE"));
            let request = match arg(5) {
                Some(workflow) => workflows.logs(workflow),
                None => workflows.all_logs(),
            };
            let mut log = request.send().await?;
            while let Some(frame) = log.try_next().await? {
                print_frame(&frame);
            }
            println!("the log ended");
        }
        "definitions" => {
            let definitions = pipelines.definitions().maybe_git_ref(arg(4)).send().await?;
            for definition in definitions {
                let manual = if definition.is_manual() {
                    ", can start by hand"
                } else {
                    ""
                };
                println!("{}: {:?}{manual}", definition.id, definition.triggers);
            }
        }
        "trigger" => {
            let commit = tangled::ObjectId::from_hex(common::arg(4, "COMMIT").as_bytes())
                .expect("COMMIT is a hex object id");
            let started = pipelines
                .trigger()
                .commit(commit)
                .maybe_git_ref(arg(5))
                .workflows(arg(6))
                .send()
                .await?;
            println!("started {:?}", started.pipelines);
            if let Some(message) = started.message {
                println!("  {message}");
            }
        }
        "cancel" => {
            pipelines.cancel(common::arg(4, "PIPELINE")).send().await?;
            println!("cancelled");
        }
        "approve" => {
            pipelines.approve(common::arg(4, "PIPELINE")).send().await?;
            println!("approved");
        }
        "retry" => {
            let rerun = pipelines.retry(common::arg(4, "PIPELINE")).send().await?;
            println!("the new pipeline is {rerun}");
        }
        other => panic!("unknown command {other}"),
    }
    Ok(())
}

fn print_pipeline(pipeline: &tangled::models::Pipeline) {
    let trigger = pipeline
        .trigger
        .kind()
        .map_or("an unknown event", |kind| match kind {
            tangled::models::pipelines::TriggerKind::Push => "a push",
            tangled::models::pipelines::TriggerKind::PullRequest => "a pull request",
            tangled::models::pipelines::TriggerKind::Manual => "a manual start",
            tangled::models::pipelines::TriggerKind::Schedule => "a schedule",
        });
    println!(
        "{} on {} by {trigger} {}",
        pipeline.id,
        &pipeline.commit[..pipeline.commit.len().min(8)],
        pipeline.trigger.git_ref().unwrap_or(""),
    );
    for run in &pipeline.workflows {
        let took = run
            .duration()
            .map(|duration| format!(" in {}s", duration.as_secs()))
            .unwrap_or_default();
        println!("  {}: {}{took}", run.display_name(), run.status);
    }
}

fn print_frame(frame: &LogFrame) {
    match frame {
        LogFrame::Step(step) => {
            let what = match step.status {
                Some(StepStatus::Start) => "started",
                Some(StepStatus::End) => "ended",
                _ => "changed",
            };
            println!(
                "[{}] step {} {what}: {}",
                step.workflow, step.step, step.content
            );
            if let Some(outcome) = step.outcome {
                println!(
                    "[{}] step {} outcome: {outcome:?}",
                    step.workflow, step.step
                );
            }
        }
        LogFrame::Line(line) if line.stream == OutputStream::Stderr => {
            eprintln!(
                "[{}] {}",
                line.workflow,
                line.content.trim_end_matches('\n')
            );
        }
        LogFrame::Line(line) => {
            println!(
                "[{}] {}",
                line.workflow,
                line.content.trim_end_matches('\n')
            );
        }
        other => println!("{other:?}"),
    }
}
