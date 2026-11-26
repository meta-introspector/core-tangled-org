use std::collections::{BTreeSet, HashMap};
use std::io::Write as _;

use anyhow::{Context as _, anyhow, bail};
use futures::StreamExt as _;
use futures::TryStreamExt as _;
use tangled::models::pipelines::{
    LogFrame, Pipeline, StepOutcome, StepStatus, Trigger, TriggerKind, WorkflowSource,
};

use crate::cli::{Global, PipelineListArgs, PipelineLogsArgs, PipelineViewArgs};
use crate::context::{Context, Target};
use crate::detect;
use crate::ui::{self, Hint as _};

const MAX_PAGE: usize = 250;

pub async fn list(
    context: &Context,
    global: &Global,
    args: PipelineListArgs,
) -> anyhow::Result<()> {
    let target = context.target().await?;
    let client = client(context, global)?;
    let commits = args
        .commit
        .iter()
        .map(|rev| commit(rev))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let per_page = u8::try_from(args.limit.clamp(1, MAX_PAGE)).unwrap_or(u8::MAX);
    let first = client
        .repo(&target.did)
        .pipelines()
        .list()
        .commits(commits)
        .triggers(args.trigger.iter().map(|trigger| trigger.kind()))
        .per_page(per_page)
        .send()
        .await
        .map_err(spindle_error)?;
    let items: Vec<Pipeline> = first
        .into_stream(&client)
        .take(args.limit)
        .try_collect()
        .await
        .map_err(spindle_error)?;

    let Some(renderer) = ui::renderer(global, args.format.as_deref(), &[])? else {
        let text = serde_json::to_string_pretty(&items)?;
        writeln!(context.ui.stdout(), "{text}")?;
        return Ok(());
    };
    if items.is_empty() {
        writeln!(context.ui.status(), "no pipelines found")?;
        return Ok(());
    }
    let item = renderer.required(tangled_render::Slot::PipelineList)?;
    let header = renderer.template(tangled_render::Slot::PipelineListHeader)?;
    let forks = fork_labels(context, &items).await;
    let fields: Vec<_> = items
        .iter()
        .map(|pipeline| fields(pipeline, &target, &context.web, &forks))
        .collect();
    let values = tangled_render::pipelines(&fields);
    let listing = tangled_render::listing("pipelines", values.len());
    let document = tangled_render::list(
        header.as_ref().map(|header| (header, &listing)),
        &item,
        &values,
    );
    context
        .ui
        .page(context.ui.render(&document, &renderer).as_bytes())
}

pub async fn view(
    context: &Context,
    global: &Global,
    args: PipelineViewArgs,
) -> anyhow::Result<()> {
    let client = client(context, global)?;
    let target = context.target().await?;
    let pipeline = client
        .repo(&target.did)
        .pipelines()
        .read(args.id.trim())
        .send()
        .await
        .map_err(spindle_error)?;
    let forks = fork_labels(context, std::slice::from_ref(&pipeline)).await;
    let fields = fields(&pipeline, &target, &context.web, &forks);

    if args.web {
        let url = &fields.url;
        return open::that(url).with_context(|| format!("opening {url} in the browser"));
    }

    let Some(renderer) = ui::renderer(global, args.format.as_deref(), &[])? else {
        let text = serde_json::to_string_pretty(&pipeline)?;
        writeln!(context.ui.stdout(), "{text}")?;
        return Ok(());
    };
    let template = renderer.required(tangled_render::Slot::PipelineView)?;
    let document = tangled_render::single(&template, &tangled_render::pipeline(&fields));
    context
        .ui
        .page(context.ui.render(&document, &renderer).as_bytes())
}

pub async fn logs(
    context: &Context,
    global: &Global,
    args: PipelineLogsArgs,
) -> anyhow::Result<()> {
    let client = client(context, global)?;
    let target = context.target().await?;
    let pipelines = client.repo(&target.did).pipelines();
    let pipeline = pipelines
        .read(args.id.trim())
        .send()
        .await
        .map_err(spindle_error)?;
    let wanted = args.workflow;
    if let Some(missing) = wanted.iter().find(|name| pipeline.workflow(name).is_none()) {
        let names: Vec<&str> = pipeline
            .workflows
            .iter()
            .map(|run| run.id.as_str())
            .collect();
        return Err(
            anyhow!("pipeline {} has no workflow `{missing}`", pipeline.id)
                .hint(format!("its workflows are {}", names.join(", "))),
        );
    }
    let shown: Vec<&str> = if wanted.is_empty() {
        pipeline
            .workflows
            .iter()
            .map(|run| run.id.as_str())
            .collect()
    } else {
        wanted.iter().map(String::as_str).collect()
    };
    let width = shown
        .iter()
        .map(|name| name.chars().count())
        .max()
        .unwrap_or(0);
    let prefixed = shown.len() > 1;

    let mut stream = pipelines
        .workflows(&pipeline)
        .logs_for(wanted.clone())
        .send()
        .await
        .map_err(spindle_error)?;
    let following = async {
        while let Some(frame) = stream.try_next().await.map_err(spindle_error)? {
            let mut stdout = context.ui.stdout();
            if args.json {
                writeln!(stdout, "{}", serde_json::to_string(&frame)?)?;
            } else if let Some(line) = line(context, &frame, prefixed.then_some(width)) {
                writeln!(stdout, "{line}")?;
            }
            stdout.flush()?;
        }
        anyhow::Ok(())
    };
    tokio::select! {
        result = following => result?,
        result = tokio::signal::ctrl_c() => return result.context("listening for Ctrl-C"),
    }

    let done = pipelines
        .read(&pipeline)
        .send()
        .await
        .map_err(spindle_error)?;
    let runs: Vec<_> = done
        .workflows
        .iter()
        .filter(|run| shown.contains(&run.id.as_str()))
        .collect();
    let summary = runs
        .iter()
        .map(|run| format!("{} {}", run.id, run.status))
        .collect::<Vec<_>>()
        .join(", ");
    writeln!(context.ui.status(), "pipeline {}: {summary}", done.id)?;
    if args.exit_status
        && let Some(failed) = runs
            .iter()
            .find(|run| run.status != tangled::models::WorkflowStatus::Success)
    {
        bail!(
            "workflow {} of pipeline {} ended with status {}",
            failed.id,
            done.id,
            failed.status
        );
    }
    Ok(())
}

fn line(context: &Context, frame: &LogFrame, width: Option<usize>) -> Option<String> {
    let prefix = width
        .map(|width| {
            let name = format!("{:width$} │ ", frame.workflow());
            context.ui.paint(&["punct"], &name)
        })
        .unwrap_or_default();
    let body = match frame {
        LogFrame::Step(step) => match (step.status, step.outcome) {
            (Some(StepStatus::Start), _) => context
                .ui
                .paint(&["heading"], &format!("▸ {}", step.content)),
            (_, Some(StepOutcome::Success)) => context
                .ui
                .paint(&["status", "success"], &format!("✓ {}", step.content)),
            (_, Some(StepOutcome::Failed)) => context
                .ui
                .paint(&["status", "failed"], &format!("✗ {} failed", step.content)),
            _ => return None,
        },
        LogFrame::Line(line) => line.content.trim_end_matches(['\n', '\r']).to_owned(),
        _ => return None,
    };
    Some(format!("{prefix}{body}"))
}

fn commit(rev: &str) -> anyhow::Result<tangled::ObjectId> {
    let rev = rev.trim();
    let full = matches!(rev.len(), 40 | 64) && rev.bytes().all(|byte| byte.is_ascii_hexdigit());
    let hex = if full {
        rev.to_ascii_lowercase()
    } else {
        detect::commit_of(rev).ok_or_else(|| {
            anyhow!("`{rev}` is not a commit in this checkout")
                .hint("pass a full commit sha to look up a commit that is not here")
        })?
    };
    tangled::ObjectId::from_hex(hex.as_bytes()).with_context(|| format!("reading the commit {hex}"))
}

fn client(context: &Context, global: &Global) -> anyhow::Result<tangled::Tangled> {
    Ok(match &global.spindle_url {
        Some(url) => context.client.with_spindle(url)?,
        None => context.client.clone(),
    })
}

fn spindle_error(error: tangled::Error) -> anyhow::Error {
    let hint = match &error {
        tangled::Error::NoSpindle { .. } => {
            Some("set a spindle in the repository settings on the web to run pipelines")
        }
        tangled::Error::Xrpc { nsid, error, .. }
            if error == "RepoNotFound" && nsid.starts_with("org.tangled.ci.") =>
        {
            Some("the spindle has not indexed this repository yet")
        }
        tangled::Error::Transport { nsid, .. } if nsid.starts_with("org.tangled.ci.") => {
            Some("the spindle of this repository could not be reached")
        }
        _ => None,
    };
    match hint {
        Some(hint) => anyhow::Error::new(error).hint(hint),
        None => error.into(),
    }
}

fn fork_of(pipeline: &Pipeline) -> Option<&tangled::Did> {
    let from_trigger = match &pipeline.trigger {
        Trigger::PullRequest(pull) => pull.source_repo.as_ref(),
        _ => None,
    };
    from_trigger
        .or(pipeline.source_repo.as_ref())
        .filter(|source| source.as_str() != pipeline.repo.as_str())
}

async fn fork_labels(context: &Context, pipelines: &[Pipeline]) -> HashMap<String, String> {
    let forks: BTreeSet<String> = pipelines
        .iter()
        .filter_map(fork_of)
        .map(ToString::to_string)
        .collect();
    let lookups = forks.iter().map(|did| async move {
        let repo = context
            .client
            .resolver()
            .lookup_repo(&did.parse().ok()?)
            .await
            .ok()?;
        Some((did.clone(), repo))
    });
    let repos: Vec<_> = futures::future::join_all(lookups)
        .await
        .into_iter()
        .flatten()
        .collect();
    let handles = context
        .handles(
            repos
                .iter()
                .filter_map(|(_, repo)| repo.owner.as_ref().map(ToString::to_string)),
        )
        .await;
    repos
        .into_iter()
        .map(|(did, repo)| {
            let owner = repo
                .owner
                .as_ref()
                .map(|owner| {
                    handles
                        .get(owner.as_str())
                        .cloned()
                        .unwrap_or_else(|| owner.to_string())
                })
                .unwrap_or_else(|| repo.did.to_string());
            (did, format!("{owner}/{}", repo.name))
        })
        .collect()
}

fn source_of(pipeline: &Pipeline, forks: &HashMap<String, String>) -> String {
    let Trigger::PullRequest(pull) = &pipeline.trigger else {
        return String::new();
    };
    let Some(branch) = pull
        .source_branch
        .as_deref()
        .filter(|branch| !branch.is_empty())
    else {
        return String::new();
    };
    match fork_of(pipeline).and_then(|fork| forks.get(fork.as_str())) {
        Some(label) => format!("{label}:{branch}"),
        None => branch.to_owned(),
    }
}

fn fields(
    pipeline: &Pipeline,
    target: &Target,
    web: &str,
    forks: &HashMap<String, String>,
) -> tangled_render::PipelineFields {
    let trigger = match pipeline.trigger.kind() {
        Some(TriggerKind::Push) => "push",
        Some(TriggerKind::PullRequest) => "pull request",
        Some(TriggerKind::Manual) => "manual",
        Some(TriggerKind::Schedule) => "schedule",
        None => "unknown",
    };
    let git_ref = pipeline
        .trigger
        .git_ref()
        .map(|git_ref| {
            git_ref
                .trim_start_matches("refs/heads/")
                .trim_start_matches("refs/tags/")
                .to_owned()
        })
        .unwrap_or_default();
    let workflows: Vec<_> = pipeline
        .workflows
        .iter()
        .map(|run| tangled_render::WorkflowFields {
            name: run.id.clone(),
            status: run.status.as_str().to_owned(),
            duration_secs: run.duration().map(|duration| duration.as_secs()),
            error: run.error.clone().unwrap_or_default(),
            path: match &run.definition.source {
                WorkflowSource::File(file) => file.path.clone(),
                _ => String::new(),
            },
            url: workflow_url(target, web, pipeline.id.as_str(), &run.id),
        })
        .collect();
    let url = workflows
        .first()
        .map(|run| run.url.clone())
        .unwrap_or_else(|| format!("{}/pipelines", target.url(web)));
    tangled_render::PipelineFields {
        id: pipeline.id.to_string(),
        commit: pipeline.commit.clone(),
        trigger: trigger.to_owned(),
        git_ref,
        created: pipeline
            .created_at
            .as_ref()
            .map(|created| created.as_str().to_owned()),
        source: source_of(pipeline, forks),
        source_repo: fork_of(pipeline)
            .map(ToString::to_string)
            .unwrap_or_default(),
        url,
        repo: target.slug(),
        workflows,
    }
}

fn workflow_url(target: &Target, web: &str, pipeline: &str, workflow: &str) -> String {
    let base = target.url(web);
    match url::Url::parse(&base) {
        Ok(mut url) => {
            if let Ok(mut segments) = url.path_segments_mut() {
                segments.extend(["pipelines", pipeline, "workflow", workflow]);
            }
            url.to_string()
        }
        Err(_) => format!("{base}/pipelines/{pipeline}/workflow/{workflow}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_commits_need_no_checkout() {
        let sha = "AE47ABD582BB137CFBD234AB33332E4064EFC98D";
        assert_eq!(commit(sha).unwrap().to_string(), sha.to_ascii_lowercase());
    }
}
