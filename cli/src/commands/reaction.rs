use std::io::Write as _;

use anyhow::anyhow;

use super::write::{finish, rkey, ticket_target, writing};
use crate::cli::{Global, ReactionCommand, ReactionCreateArgs, ReactionDeleteArgs};
use crate::context::Context;
use crate::session;
use crate::ui::Hint as _;

const REACTION_COLLECTION: &str = tangled::models::reactions::REACTION_COLLECTION;

pub async fn run(
    context: &Context,
    global: &Global,
    command: ReactionCommand,
) -> anyhow::Result<()> {
    match command {
        ReactionCommand::Create(args) => create(context, global, args).await,
        ReactionCommand::Delete(args) => delete(context, global, args).await,
    }
}

async fn create(
    context: &Context,
    global: &Global,
    args: ReactionCreateArgs,
) -> anyhow::Result<()> {
    let opened = session::open(context, global).await?;
    let client = writing(&opened, global, &args.write)?;
    let result = match (&args.on, &args.on_comment) {
        (Some(ticket), _) => {
            let (uri, target) = ticket_target(context, ticket).await?;
            client
                .repo(&target.did)
                .reactions()
                .create(args.reaction)
                .on(rkey(&uri)?)
                .send()
                .await
                .map_err(|error| {
                    missing(error, ticket, "an issue or a pull request", "--on-comment")
                })
        }
        (None, Some(comment)) => {
            let comment_target = context.comment(comment).await?;
            client
                .repo(&comment_target.target.did)
                .reactions()
                .create(args.reaction)
                .on_comment(comment_target.rkey.as_str())
                .send()
                .await
                .map_err(|error| missing(error, comment, "a comment", "--on"))
        }
        (None, None) => unreachable!("clap requires --on or --on-comment"),
    };
    finish(
        &context.ui,
        &opened,
        &args.write,
        "reacted",
        None,
        Ok(result?),
    )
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

async fn delete(
    context: &Context,
    global: &Global,
    args: ReactionDeleteArgs,
) -> anyhow::Result<()> {
    let opened = session::open(context, global).await?;
    let reaction = context.reaction(&args.reaction).await?;
    let client = writing(&opened, global, &args.write)?;
    client
        .repo(&reaction.target.did)
        .reactions()
        .delete(reaction.rkey.as_str())
        .send()
        .await?;
    let uri = format!(
        "at://{}/{REACTION_COLLECTION}/{}",
        reaction.target.did.as_str(),
        reaction.rkey
    );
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
