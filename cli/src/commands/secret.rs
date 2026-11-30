use std::io::{IsTerminal as _, Read as _, Write as _};

use anyhow::{Context as _, anyhow, bail};

use super::pipelines::spindle_error;
use crate::cli::{Global, SecretAddArgs, SecretDeleteArgs, SecretListArgs, SecretsCommand};
use crate::context::Context;
use crate::session;
use crate::ui::{self, Hint as _};

pub async fn run(context: Context, global: &Global, command: SecretsCommand) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    match command {
        SecretsCommand::List(args) => list(&context, global, args).await,
        SecretsCommand::Add(args) => add(&context, global, args).await,
        SecretsCommand::Delete(args) => delete(&context, global, args).await,
    }
}

async fn secrets(
    context: &Context,
    global: &Global,
) -> anyhow::Result<(
    tangled::pipelines::SecretHandler<tangled::Authenticated>,
    String,
)> {
    let opened = session::open(context, global).await?;
    let target = context.repo()?;
    let mut client = opened.client;
    if let Some(url) = &global.spindle_url {
        client = client.with_spindle(url)?;
    }
    if let Some(knot) = &global.knot_url {
        client = client.with_knot(knot)?;
    }
    let secrets = client.repo(&target.did).pipelines().secrets();
    Ok((secrets, target.slug()))
}

async fn list(context: &Context, global: &Global, args: SecretListArgs) -> anyhow::Result<()> {
    let (handler, slug) = secrets(context, global).await?;
    let items = handler.list().send().await.map_err(explain)?;

    let Some(renderer) = ui::renderer(global, args.format.as_deref(), &[])? else {
        let text = serde_json::to_string_pretty(&items)?;
        writeln!(context.ui.stdout(), "{text}")?;
        return Ok(());
    };
    if items.is_empty() {
        writeln!(context.ui.status(), "{slug} has no secrets")?;
        return Ok(());
    }
    let item = renderer.required(tangled_render::Slot::SecretList)?;
    let header = renderer.template(tangled_render::Slot::SecretListHeader)?;
    let handles = context
        .handles(items.iter().map(|secret| secret.created_by.to_string()))
        .await;
    let values: Vec<_> = items
        .iter()
        .map(|secret| {
            let by = secret.created_by.as_str();
            tangled_render::secret(
                &secret.key,
                secret.created_at.as_str(),
                by,
                handles.get(by).map(String::as_str),
            )
        })
        .collect();
    let listing = tangled_render::listing("secrets", values.len());
    let document = tangled_render::list(
        header.as_ref().map(|header| (header, &listing)),
        &item,
        &values,
    );
    context
        .ui
        .page(context.ui.render(&document, &renderer).as_bytes())
}

async fn add(context: &Context, global: &Global, args: SecretAddArgs) -> anyhow::Result<()> {
    let (handler, slug) = secrets(context, global).await?;
    let value = match args.value {
        Some(value) => value,
        None => read_value(&args.key)?,
    };
    if value.is_empty() {
        bail!("the value of {} is empty", args.key);
    }
    handler
        .add(args.key.as_str(), value)
        .send()
        .await
        .map_err(explain)?;
    writeln!(context.ui.status(), "added {} to {slug}", args.key)?;
    Ok(())
}

fn read_value(key: &str) -> anyhow::Result<String> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return rpassword::prompt_password(format!("value of {key}: "))
            .context("reading the value");
    }
    let mut value = String::new();
    stdin
        .lock()
        .read_to_string(&mut value)
        .context("reading the value from stdin")?;
    let end = value
        .strip_suffix("\r\n")
        .or_else(|| value.strip_suffix('\n'))
        .map_or(value.len(), str::len);
    value.truncate(end);
    Ok(value)
}

async fn delete(context: &Context, global: &Global, args: SecretDeleteArgs) -> anyhow::Result<()> {
    let (handler, slug) = secrets(context, global).await?;
    handler
        .delete(args.key.as_str())
        .send()
        .await
        .map_err(explain)?;
    writeln!(context.ui.status(), "deleted {} from {slug}", args.key)?;
    Ok(())
}

fn explain(error: tangled::Error) -> anyhow::Error {
    let hint = match error.code() {
        Some("SecretAlreadyExists") => {
            "a secret can not be changed; delete it, then add it again with the new value"
        }
        Some("SecretNotFound") => "`tangled secrets list` shows the secrets of this repository",
        Some("AccessControl") => {
            "only the owner and the collaborators of the repository can manage its secrets"
        }
        _ => return spindle_error(error),
    };
    anyhow!(error).hint(hint)
}
