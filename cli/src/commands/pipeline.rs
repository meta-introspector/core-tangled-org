use std::collections::HashMap;
use std::io::Write as _;

use anyhow::{Context as _, anyhow, bail};
use futures::StreamExt as _;
use futures::TryStreamExt as _;
use tangled::models::pipelines::{
    LogFrame, Pipeline, StepOutcome, StepStatus, Trigger, TriggerKind, WorkflowSource,
};

use crate::cli::{
    Global, PipelineApproveArgs, PipelineCancelArgs, PipelineListArgs, PipelineLogsArgs,
    PipelineRetryArgs, PipelineStatusArgs, PipelineTriggerArgs, PipelineViewArgs,
};
use crate::context::{Context, Target};
use crate::detect;
use crate::session;
use crate::ui::{self, Hint as _};

pub async fn list(context: Context, global: &Global, args: PipelineListArgs) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let target = context.repo()?;
    let client = client(&context, global)?;
    let commits = args
        .commit
        .iter()
        .map(|rev| detect::commit(rev))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let first = client
        .repo(&target.did)
        .pipelines()
        .list()
        .commits(commits)
        .triggers(args.trigger.iter().map(|trigger| trigger.kind()))
        .per_page(args.limit)
        .send()
        .await
        .map_err(spindle_error)?;
    let items: Vec<Pipeline> = first
        .into_stream()
        .take(usize::from(args.limit))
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
    let forks = fork_labels(&context, &items).await;
    let fields: Vec<_> = items
        .iter()
        .map(|pipeline| fields(pipeline, target, &context.web, &forks))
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

pub async fn view(context: Context, global: &Global, args: PipelineViewArgs) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let client = client(&context, global)?;
    let target = context.repo()?;
    let pipeline = client
        .repo(&target.did)
        .pipelines()
        .read(args.id.trim())
        .send()
        .await
        .map_err(spindle_error)?;
    let forks = fork_labels(&context, std::slice::from_ref(&pipeline)).await;
    let fields = fields(&pipeline, target, &context.web, &forks);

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

pub async fn logs(context: Context, global: &Global, args: PipelineLogsArgs) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let client = client(&context, global)?;
    let target = context.repo()?;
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
            } else if let Some(line) = line(&context, &frame, prefixed.then_some(width)) {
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

pub async fn status(
    context: Context,
    global: &Global,
    args: PipelineStatusArgs,
) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let client = client(&context, global)?;
    let target = context.repo()?;
    let repo = client.repo(&target.did);
    let refs = repo
        .get()
        .send()
        .await?
        .refs
        .ok_or_else(|| anyhow!("{} has no branches yet", target.slug()))?;
    let branch = args.branch.unwrap_or_else(|| refs.default_branch.clone());
    let name = format!("refs/heads/{branch}");
    let head = refs
        .refs
        .iter()
        .find(|candidate| candidate.name == name)
        .ok_or_else(|| anyhow!("{} has no branch `{branch}`", target.slug()))?;
    let commit = tangled::ObjectId::from_hex(head.oid.as_bytes())
        .with_context(|| format!("reading the commit {}", head.oid))?;
    let page = repo
        .pipelines()
        .list()
        .commits([commit])
        .per_page(1)
        .send()
        .await
        .map_err(spindle_error)?;
    let Some(pipeline) = page.items.into_iter().next() else {
        let short = short(&head.oid);
        if args.exit_status {
            bail!("no pipeline ran on {branch} at {short}");
        }
        writeln!(
            context.ui.status(),
            "no pipeline ran on {branch} at {short}"
        )?;
        return Ok(());
    };
    let forks = fork_labels(&context, std::slice::from_ref(&pipeline)).await;
    let fields = fields(&pipeline, target, &context.web, &forks);

    match ui::renderer(global, args.format.as_deref(), &[])? {
        None => {
            let text = serde_json::to_string_pretty(&pipeline)?;
            writeln!(context.ui.stdout(), "{text}")?;
        }
        Some(renderer) => {
            let template = renderer.required(tangled_render::Slot::PipelineView)?;
            let document = tangled_render::single(&template, &tangled_render::pipeline(&fields));
            context
                .ui
                .page(context.ui.render(&document, &renderer).as_bytes())?;
        }
    }
    if args.exit_status && !pipeline.is_success() {
        bail!("pipeline {} on {branch} didn't succeed", pipeline.id);
    }
    Ok(())
}

pub async fn trigger(
    context: Context,
    global: &Global,
    args: PipelineTriggerArgs,
) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let client = authed(&context, global).await?;
    let target = context.repo()?;
    let repo = client.repo(&target.did);
    let refs = repo.get().send().await?.refs;
    let rev = args.rev.trim();
    let named = refs.as_ref().and_then(|refs| {
        [format!("refs/heads/{rev}"), format!("refs/tags/{rev}")]
            .into_iter()
            .find_map(|name| refs.refs.iter().find(|candidate| candidate.name == name))
    });
    let commit = match detect::commit(rev) {
        Ok(commit) => commit,
        Err(error) => match named {
            Some(named) => tangled::ObjectId::from_hex(named.oid.as_bytes())
                .with_context(|| format!("reading the commit {}", named.oid))?,
            None => return Err(error),
        },
    };
    let hex = commit.to_string();
    let git_ref = match args.git_ref {
        Some(git_ref) => Some(full_ref(&git_ref, refs.as_ref())),
        None => match named {
            Some(named) => Some(named.name.clone()),
            None => refs
                .as_ref()
                .map(|refs| ref_at(refs, &hex))
                .transpose()?
                .flatten(),
        },
    };

    let triggered = repo
        .pipelines()
        .trigger()
        .commit(commit)
        .maybe_git_ref(git_ref.clone())
        .workflows(args.workflow)
        .inputs(args.input)
        .send()
        .await
        .map_err(spindle_error)?;
    if let Some(message) = triggered
        .message
        .as_deref()
        .filter(|message| !message.is_empty())
    {
        writeln!(context.ui.status(), "{message}")?;
    }
    if triggered.pipelines.is_empty() {
        return Err(
            anyhow!("the spindle started no pipeline on {}", short(&hex))
                .hint("only workflows with the manual trigger can be started"),
        );
    }
    let on = git_ref
        .as_deref()
        .map(|git_ref| format!("{} at ", short_ref(git_ref)))
        .unwrap_or_default();
    for id in &triggered.pipelines {
        writeln!(context.ui.stdout(), "{id}")?;
        writeln!(
            context.ui.status(),
            "started pipeline {id} on {on}{}",
            short(&hex)
        )?;
    }
    Ok(())
}

pub async fn cancel(
    context: Context,
    global: &Global,
    args: PipelineCancelArgs,
) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let client = authed(&context, global).await?;
    let target = context.repo()?;
    let id = args.id.trim();
    client
        .repo(&target.did)
        .pipelines()
        .cancel(id)
        .workflows(args.workflow.iter().map(String::as_str))
        .send()
        .await
        .map_err(spindle_error)?;
    let what = if args.workflow.is_empty() {
        String::new()
    } else {
        format!(" {} of", args.workflow.join(", "))
    };
    writeln!(context.ui.status(), "cancelled{what} pipeline {id}")?;
    Ok(())
}

pub async fn approve(
    context: Context,
    global: &Global,
    args: PipelineApproveArgs,
) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let client = authed(&context, global).await?;
    let target = context.repo()?;
    let id = args.id.trim();
    client
        .repo(&target.did)
        .pipelines()
        .approve(id)
        .send()
        .await
        .map_err(|error| match &error {
            tangled::Error::Xrpc { error: code, .. } if code == "PipelineNotBlocked" => {
                anyhow!("no workflow of pipeline {id} is waiting for approval")
            }
            _ => spindle_error(error),
        })?;
    writeln!(context.ui.status(), "approved pipeline {id}")?;
    Ok(())
}

pub async fn retry(
    context: Context,
    global: &Global,
    args: PipelineRetryArgs,
) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let client = authed(&context, global).await?;
    let target = context.repo()?;
    let pipelines = client.repo(&target.did).pipelines();
    let id = args.id.trim();
    let workflows = if args.failed {
        let pipeline = pipelines.read(id).send().await.map_err(spindle_error)?;
        let failed: Vec<String> = pipeline
            .workflows
            .iter()
            .filter(|run| {
                matches!(
                    run.status,
                    tangled::models::WorkflowStatus::Failed
                        | tangled::models::WorkflowStatus::Timeout
                        | tangled::models::WorkflowStatus::Cancelled
                )
            })
            .map(|run| run.id.clone())
            .collect();
        if failed.is_empty() {
            bail!("no workflow of pipeline {id} failed");
        }
        failed
    } else {
        args.workflow
    };
    let rerun = pipelines
        .retry(id)
        .workflows(workflows.iter().map(String::as_str))
        .send()
        .await
        .map_err(spindle_error)?;
    writeln!(context.ui.stdout(), "{rerun}")?;
    let what = if workflows.is_empty() {
        String::new()
    } else {
        format!(" {} of", workflows.join(", "))
    };
    writeln!(
        context.ui.status(),
        "started pipeline {rerun} to run{what} pipeline {id} again"
    )?;
    Ok(())
}

fn full_ref(git_ref: &str, refs: Option<&tangled::models::repos::Refs>) -> String {
    let git_ref = git_ref.trim();
    if git_ref.starts_with("refs/") {
        return git_ref.to_owned();
    }
    let tag = format!("refs/tags/{git_ref}");
    let is_tag = refs.is_some_and(|refs| refs.refs.iter().any(|candidate| candidate.name == tag));
    if is_tag {
        tag
    } else {
        format!("refs/heads/{git_ref}")
    }
}

fn ref_at(refs: &tangled::models::repos::Refs, oid: &str) -> anyhow::Result<Option<String>> {
    let default = format!("refs/heads/{}", refs.default_branch);
    let tips: Vec<&str> = refs
        .refs
        .iter()
        .filter(|candidate| candidate.oid.eq_ignore_ascii_case(oid))
        .map(|candidate| candidate.name.as_str())
        .filter(|name| name.starts_with("refs/heads/") || name.starts_with("refs/tags/"))
        .collect();
    if tips.contains(&default.as_str()) {
        return Ok(Some(default));
    }
    match tips.as_slice() {
        [] => Ok(None),
        [only] => Ok(Some((*only).to_owned())),
        many => {
            let names: Vec<&str> = many.iter().map(|name| short_ref(name)).collect();
            Err(anyhow!(
                "the commit {} is the tip of {}",
                short(oid),
                names.join(", ")
            )
            .hint("choose one with --ref"))
        }
    }
}

fn short_ref(git_ref: &str) -> &str {
    git_ref
        .strip_prefix("refs/heads/")
        .or_else(|| git_ref.strip_prefix("refs/tags/"))
        .unwrap_or(git_ref)
}

fn short(oid: &str) -> &str {
    oid.get(..8).unwrap_or(oid)
}

async fn authed(context: &Context, global: &Global) -> anyhow::Result<tangled::Tangled> {
    let mut client = session::open(context, global).await?.client;
    if let Some(url) = &global.spindle_url {
        client = client.with_spindle(url)?;
    }
    if let Some(knot) = &global.knot_url {
        client = client.with_knot(knot)?;
    }
    Ok(client)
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

fn client(context: &Context, global: &Global) -> anyhow::Result<tangled::Tangled> {
    let mut client = context.client.clone();
    if let Some(url) = &global.spindle_url {
        client = client.with_spindle(url)?;
    }
    if let Some(knot) = &global.knot_url {
        client = client.with_knot(knot)?;
    }
    Ok(client)
}

pub(super) fn spindle_error(error: tangled::Error) -> anyhow::Error {
    let hint = match &error {
        tangled::Error::NoSpindle { .. } => {
            Some("set a spindle in the repository settings on the web")
        }
        tangled::Error::Xrpc { nsid, error, .. } if error == "RepoNotFound" && on_spindle(nsid) => {
            Some("the spindle has not indexed this repository yet")
        }
        tangled::Error::Transport { nsid, .. } if on_spindle(nsid) => {
            Some("the spindle of this repository could not be reached")
        }
        _ => None,
    };
    match hint {
        Some(hint) => anyhow::Error::new(error).hint(hint),
        None => error.into(),
    }
}

fn on_spindle(nsid: &str) -> bool {
    nsid.starts_with("org.tangled.ci.") || nsid.starts_with("org.tangled.secret.")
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
    context
        .repo_labels(
            pipelines
                .iter()
                .filter_map(fork_of)
                .map(ToString::to_string),
        )
        .await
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
