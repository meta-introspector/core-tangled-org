use std::io::Write as _;

use anyhow::{anyhow, bail};
use futures::StreamExt as _;
use futures::TryStreamExt as _;
use serde_json::json;

use super::write::writing;
use crate::cli::{
    CollaboratorAddArgs, CollaboratorCommand, CollaboratorRemoveArgs, Global, ListArgs,
};
use crate::context::Context;
use crate::session;
use crate::ui::{self, Hint as _};

pub async fn run(
    context: Context,
    global: &Global,
    command: CollaboratorCommand,
) -> anyhow::Result<()> {
    match command {
        CollaboratorCommand::List(args) => list(context, global, args).await,
        CollaboratorCommand::Add(args) => add(context, global, args).await,
        CollaboratorCommand::Remove(args) => remove(context, global, args).await,
    }
}

async fn list(context: Context, global: &Global, args: ListArgs) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let target = context.repo()?;
    let page = context
        .client
        .repo(&target.did)
        .collaborators()
        .list()
        .direction(args.order)
        .per_page(args.limit)
        .send()
        .await?;
    let items: Vec<_> = page
        .into_stream()
        .take(usize::from(args.limit))
        .try_collect()
        .await?;

    let Some(renderer) = ui::renderer(global, args.format.as_deref(), &[])? else {
        let text = serde_json::to_string_pretty(&items)?;
        writeln!(context.ui.stdout(), "{text}")?;
        return Ok(());
    };
    if items.is_empty() {
        writeln!(
            context.ui.status(),
            "{} has no collaborators",
            target.slug()
        )?;
        return Ok(());
    }
    let item = renderer.required(tangled_render::Slot::CollaboratorList)?;
    let header = renderer.template(tangled_render::Slot::CollaboratorListHeader)?;
    let handles = context
        .handles(
            items
                .iter()
                .map(|collaborator| collaborator.subject.to_string()),
        )
        .await;
    let values: Vec<_> = items
        .iter()
        .map(|collaborator| {
            let user = collaborator.subject.as_str();
            tangled_render::collaborator(
                user,
                handles.get(user).map(String::as_str),
                collaborator.effective_since.as_str(),
            )
        })
        .collect();
    let listing = tangled_render::listing("collaborators", values.len());
    let document = tangled_render::list(
        header.as_ref().map(|header| (header, &listing)),
        &item,
        &values,
    );
    context
        .ui
        .page(context.ui.render(&document, &renderer).as_bytes())
}

async fn add(context: Context, global: &Global, args: CollaboratorAddArgs) -> anyhow::Result<()> {
    let opened = session::open(&context, global).await?;
    let context = context.with_repo().await?;
    let target = context.repo()?;
    let slug = target.slug();
    let user = context.client.resolve_user(&args.user).await?;
    if target.repo.owner.as_ref() == Some(&user) {
        bail!("{} owns {slug}, so it can push already", args.user);
    }
    let client = writing(&opened, global, &args.write)?;
    client
        .repo(&target.did)
        .collaborators()
        .add(user.clone())
        .send()
        .await
        .map_err(|error| explain(error, &args.user, &slug))?;
    if args.write.json {
        writeln!(
            context.ui.stdout(),
            "{}",
            json!({ "did": user.as_str(), "repo": slug, "added": true })
        )?;
    } else {
        writeln!(context.ui.stdout(), "added {} to {slug}", args.user)?;
    }
    Ok(())
}

async fn remove(
    context: Context,
    global: &Global,
    args: CollaboratorRemoveArgs,
) -> anyhow::Result<()> {
    let opened = session::open(&context, global).await?;
    let context = context.with_repo().await?;
    let target = context.repo()?;
    let slug = target.slug();
    let user = context.client.resolve_user(&args.user).await?;
    let client = writing(&opened, global, &args.write)?;
    client
        .repo(&target.did)
        .collaborators()
        .remove(user.clone())
        .send()
        .await
        .map_err(|error| explain(error, &args.user, &slug))?;
    if args.write.json {
        writeln!(
            context.ui.stdout(),
            "{}",
            json!({ "did": user.as_str(), "repo": slug, "removed": true })
        )?;
    } else {
        writeln!(context.ui.stdout(), "removed {} from {slug}", args.user)?;
    }
    Ok(())
}

fn explain(error: tangled::Error, user: &str, slug: &str) -> anyhow::Error {
    if matches!(error, tangled::Error::NotFound { .. }) {
        return anyhow!("{user} is not a collaborator of {slug}").hint(format!(
            "`tangled repo collaborator list -R {slug}` shows the collaborators"
        ));
    }
    if error.status() == Some(http::StatusCode::FORBIDDEN) {
        return anyhow!(error).hint(format!(
            "only the owner of {slug} can add and remove collaborators"
        ));
    }
    anyhow!(error)
}
