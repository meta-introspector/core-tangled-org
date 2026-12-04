mod api;
mod artifact;
mod auth;
mod collaborator;
mod comment;
mod config;
mod event;
mod generate;
mod git;
mod pipeline;
mod reaction;
mod repo;
mod secret;
mod ticket;
mod write;

use crate::cli::{
    AttestationCommand, Cli, Command, EventCommand, GitCommand, Global, IssueCommand,
    PipelineCommand, PullCommand, RepoCommand,
};
use std::sync::Arc;

use crate::context::{Collection, Context};
use crate::ui::Ui;

pub async fn run(cli: Cli, ui: Arc<Ui>) -> anyhow::Result<()> {
    let Cli { global, command } = cli;
    match command {
        Command::Generate(args) => generate::run(&args),
        Command::Config(args) => config::run(&global, &ui, args),
        command => {
            let context = Context::new(&global, ui)?;
            run_with(context, &global, command).await
        }
    }
}

async fn run_with(context: Context, global: &Global, command: Command) -> anyhow::Result<()> {
    match command {
        Command::Issue(args) => {
            run_issue(
                context.with_collection(Collection::Issues),
                global,
                args.command,
            )
            .await
        }
        Command::Pull(args) => {
            run_pull(
                context.with_collection(Collection::Pulls),
                global,
                args.command,
            )
            .await
        }
        Command::Comment(args) => {
            let context = context.with_collection(Collection::Comments);
            comment::run(context, global, args.command).await
        }
        Command::Reaction(args) => {
            let context = context.with_collection(Collection::Reactions);
            reaction::run(context, global, args.command).await
        }
        Command::Auth(args) => auth::run(context, global, args.command).await,
        Command::Git(args) => match args.command {
            GitCommand::Credential(args) => git::credential(&context, global, args).await,
        },
        Command::Attestation(args) => run_attestation(&context, global, args.command).await,
        Command::Repo(args) => run_repo(context, global, args.command).await,
        Command::Pipeline(args) => run_pipeline(context, global, args.command).await,
        Command::Secret(args) => secret::run(context, global, args.command).await,
        Command::Artifact(args) => {
            let context = context.with_collection(Collection::Artifacts);
            artifact::run(context, global, args.command).await
        }
        Command::Api(args) => api::run(&context, global, args).await,
        Command::Event(args) => run_event(context, args.command).await,
        Command::Generate(_) | Command::Config(_) => Ok(()),
    }
}

async fn run_issue(context: Context, global: &Global, command: IssueCommand) -> anyhow::Result<()> {
    match command {
        IssueCommand::List(args) => ticket::list(context, global, args).await,
        IssueCommand::View(args) => ticket::view(context, global, args).await,
        IssueCommand::Create(args) => write::create(context, global, args).await,
        IssueCommand::Edit(args) => write::edit(context, global, args).await,
        IssueCommand::Close(args) => write::set_state(context, global, "closed", args).await,
        IssueCommand::Reopen(args) => write::set_state(context, global, "open", args).await,
        IssueCommand::Delete(args) => write::delete(context, global, args).await,
    }
}

async fn run_pull(context: Context, global: &Global, command: PullCommand) -> anyhow::Result<()> {
    match command {
        PullCommand::List(args) => ticket::list(context, global, args).await,
        PullCommand::View(args) => ticket::view(context, global, args).await,
        PullCommand::Edit(args) => write::edit(context, global, args).await,
        PullCommand::Close(args) => write::set_state(context, global, "closed", args).await,
        PullCommand::Reopen(args) => write::set_state(context, global, "open", args).await,
        PullCommand::Merge(args) => write::merge(context, global, args).await,
        PullCommand::Create(args) => write::create_pull(context, global, args).await,
        PullCommand::Delete(args) => write::delete(context, global, args).await,
    }
}

async fn run_attestation(
    context: &Context,
    global: &Global,
    command: AttestationCommand,
) -> anyhow::Result<()> {
    match command {
        AttestationCommand::Pending => write::pending(context),
        AttestationCommand::Flush(args) => write::flush(context, global, args).await,
    }
}

async fn run_repo(context: Context, global: &Global, command: RepoCommand) -> anyhow::Result<()> {
    match command {
        RepoCommand::View(args) => repo::view(context, global, args).await,
        RepoCommand::SetDefault(args) => repo::set_default(&context, args),
        RepoCommand::Edit(args) => write::edit_repo(context, global, args).await,
        RepoCommand::Create(args) => write::create_repo(context, global, args).await,
        RepoCommand::Delete(args) => write::delete_repo(context, global, args).await,
        RepoCommand::Collaborator(args) => collaborator::run(context, global, args.command).await,
    }
}

async fn run_pipeline(
    context: Context,
    global: &Global,
    command: PipelineCommand,
) -> anyhow::Result<()> {
    match command {
        PipelineCommand::List(args) => pipeline::list(context, global, args).await,
        PipelineCommand::View(args) => pipeline::view(context, global, args).await,
        PipelineCommand::Logs(args) => pipeline::logs(context, global, args).await,
        PipelineCommand::Status(args) => pipeline::status(context, global, args).await,
        PipelineCommand::Trigger(args) => pipeline::trigger(context, global, args).await,
        PipelineCommand::Cancel(args) => pipeline::cancel(context, global, args).await,
        PipelineCommand::Approve(args) => pipeline::approve(context, global, args).await,
        PipelineCommand::Retry(args) => pipeline::retry(context, global, args).await,
    }
}

async fn run_event(context: Context, command: EventCommand) -> anyhow::Result<()> {
    match command {
        EventCommand::Listen(args) => event::run(context, args).await,
    }
}
