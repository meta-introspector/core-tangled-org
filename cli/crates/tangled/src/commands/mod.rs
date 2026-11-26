mod api;
mod auth;
mod config;
mod event;
mod generate;
mod pipelines;
mod repo;
mod ticket;
mod write;

use crate::cli::{
    AttestCommand, Cli, Command, EventCommand, IssueCommand, PipelinesCommand, PrCommand,
    RepoCommand,
};
use std::sync::Arc;

use crate::context::Context;
use crate::ui::Ui;

pub async fn run(cli: Cli, ui: Arc<Ui>) -> anyhow::Result<()> {
    let Cli { global, command } = cli;
    if let Command::Generate(args) = &command {
        return generate::run(args);
    }
    let command = match command {
        Command::Config(args) => return config::run(&global, &ui, args),
        other => other,
    };
    let context = Context::new(&global, ui)?;
    match command {
        Command::Issue(args) => match args.command {
            IssueCommand::List(list) => ticket::list_issues(&context, &global, list).await,
            IssueCommand::View(view) => {
                ticket::view(&context, &global, tangled_render::Kind::Issue, view).await
            }
            IssueCommand::Create(args) => write::create(&context, &global, args).await,
            IssueCommand::Comment(args) => {
                write::comment(&context, &global, tangled_render::Kind::Issue, args).await
            }
            IssueCommand::Edit(args) => {
                write::edit(&context, &global, tangled_render::Kind::Issue, args).await
            }
            IssueCommand::Close(args) => {
                write::set_state(
                    &context,
                    &global,
                    tangled_render::Kind::Issue,
                    "closed",
                    args,
                )
                .await
            }
            IssueCommand::Reopen(args) => {
                write::set_state(&context, &global, tangled_render::Kind::Issue, "open", args).await
            }
            IssueCommand::Delete(args) => write::delete(&context, &global, args).await,
        },
        Command::Pr(args) => match args.command {
            PrCommand::List(list) => ticket::list_pulls(&context, &global, list).await,
            PrCommand::View(view) => {
                ticket::view(&context, &global, tangled_render::Kind::Pull, view).await
            }
            PrCommand::Comment(args) => {
                write::comment(&context, &global, tangled_render::Kind::Pull, args).await
            }
            PrCommand::Edit(args) => {
                write::edit(&context, &global, tangled_render::Kind::Pull, args).await
            }
            PrCommand::Close(args) => {
                write::set_state(
                    &context,
                    &global,
                    tangled_render::Kind::Pull,
                    "closed",
                    args,
                )
                .await
            }
            PrCommand::Reopen(args) => {
                write::set_state(&context, &global, tangled_render::Kind::Pull, "open", args).await
            }
        },
        Command::Auth(args) => auth::run(&context, &global, args.command).await,
        Command::Attest(args) => match args.command {
            AttestCommand::Pending => write::pending(&context),
            AttestCommand::Flush(args) => write::flush(&context, &global, args).await,
        },
        Command::Repo(args) => match args.command {
            RepoCommand::View(view) => repo::view(&context, &global, view).await,
            RepoCommand::SetDefault(set) => repo::set_default(&context, set),
        },
        Command::Pipelines(args) => match args.command {
            PipelinesCommand::List(args) => pipelines::list(&context, &global, args).await,
            PipelinesCommand::View(args) => pipelines::view(&context, &global, args).await,
            PipelinesCommand::Logs(args) => pipelines::logs(&context, &global, args).await,
        },
        Command::Api(args) => api::run(&context, &global, args).await,
        Command::Event(args) => match args.command {
            EventCommand::Listen(args) => event::run(&context, args).await,
        },
        Command::Generate(_) | Command::Config(_) => Ok(()),
    }
}
