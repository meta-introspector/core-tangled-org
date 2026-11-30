use std::io::Write as _;

use anyhow::anyhow;

use super::write::{finish, writing};
use crate::cli::{Global, ReactionCommand, ReactionCreateArgs, ReactionDeleteArgs};
use crate::context::{Collection, Context};
use crate::session;
use crate::ui::Hint as _;

pub async fn run(
    context: Context,
    global: &Global,
    command: ReactionCommand,
) -> anyhow::Result<()> {
    match command {
        ReactionCommand::Create(args) => create(context, global, args).await,
        ReactionCommand::Delete(args) => delete(context, global, args).await,
    }
}

async fn create(context: Context, global: &Global, args: ReactionCreateArgs) -> anyhow::Result<()> {
    let opened = session::open(&context, global).await?;
    let client = writing(&opened, global, &args.write)?;
    let ui = std::sync::Arc::clone(&context.ui);
    let result = match (&args.on, &args.on_comment) {
        (Some(ticket), _) => {
            let subject = context
                .with_collection(Collection::Tickets)
                .at(ticket)
                .await?;
            client
                .repo(&subject.repo()?.did)
                .reactions()
                .create(args.reaction)
                .on(subject.rkey()?)
                .send()
                .await
                .map_err(|error| {
                    missing(error, ticket, "an issue or a pull request", "--on-comment")
                })
        }
        (None, Some(comment)) => {
            let subject = context
                .with_collection(Collection::Comments)
                .at(comment)
                .await?;
            client
                .repo(&subject.repo()?.did)
                .reactions()
                .create(args.reaction)
                .on_comment(subject.rkey()?)
                .send()
                .await
                .map_err(|error| missing(error, comment, "a comment", "--on"))
        }
        (None, None) => unreachable!("clap requires --on or --on-comment"),
    };
    finish(&ui, &opened, &args.write, "reacted", None, Ok(result?))
}

fn missing(error: tangled::Error, id: &str, what: &str, other: &str) -> anyhow::Error {
    if error.is_not_found() {
        anyhow!(error).hint(format!(
            "check that `{id}` is {what}; to react to the other kind, use {other}"
        ))
    } else {
        error.into()
    }
}

async fn delete(context: Context, global: &Global, args: ReactionDeleteArgs) -> anyhow::Result<()> {
    let opened = session::open(&context, global).await?;
    let context = context.at(&args.reaction).await?;
    let client = writing(&opened, global, &args.write)?;
    client
        .repo(&context.repo()?.did)
        .reactions()
        .delete(context.rkey()?)
        .send()
        .await?;
    let uri = context.uri()?;
    if args.write.json {
        writeln!(
            context.ui.stdout(),
            "{}",
            serde_json::json!({ "uri": uri, "deleted": true })
        )?;
    } else {
        writeln!(context.ui.stdout(), "deleted {uri}")?;
    }
    Ok(())
}
