use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, anyhow, bail};
use serde_json::json;

use crate::cli::{
    BackoffArg, CommentArgs, CreateArgs, EditArgs, ExhaustedArg, FlushArgs, Global, StateArgs,
    WriteArgs,
};
use crate::context::{Context, Target, rkey_of};
use crate::session::{self, Opened};
use crate::store;
use crate::ui::Ui;

const MAX_WAIT: Duration = Duration::from_secs(30);
const MAX_DELAY: Duration = Duration::from_secs(8);

pub fn policy_of(args: &WriteArgs) -> tangled::write::WritePolicy {
    let attempts = args.retries.max(1);
    let delay = Duration::from_millis(args.retry_delay);
    let backoff = match args.backoff {
        BackoffArg::None => tangled::write::Backoff::None,
        BackoffArg::Constant => tangled::write::Backoff::Constant(
            tangled::write::ConstantBuilder::new().with_delay(delay),
        ),
        BackoffArg::Exponential => tangled::write::Backoff::Exponential(
            tangled::write::ExponentialBuilder::new()
                .with_min_delay(delay)
                .with_max_delay(MAX_DELAY.max(delay))
                .with_jitter(),
        ),
    };
    let retry = |max_attempts: usize| tangled::write::Retry {
        max_attempts,
        backoff: if max_attempts > 1 {
            backoff
        } else {
            tangled::write::Backoff::None
        },
        retry_on: if max_attempts > 1 {
            tangled::write::RetryOn::Transient
        } else {
            tangled::write::RetryOn::Never
        },
        max_wait: MAX_WAIT,
    };
    tangled::write::WritePolicy {
        knot: retry(attempts),
        attest: retry(attempts),
        undo: retry(attempts.max(2)),
        on_exhausted: match args.on_attest_failure {
            ExhaustedArg::Rollback => tangled::write::OnExhausted::Rollback,
            ExhaustedArg::Keep => tangled::write::OnExhausted::Keep,
            ExhaustedArg::Defer => tangled::write::OnExhausted::Defer,
        },
    }
}

pub struct Reporter {
    ui: Arc<Ui>,
    verbose: bool,
}

impl tangled::write::Observe for Reporter {
    fn event(&self, event: tangled::write::Event<'_>) {
        if !self.verbose {
            return;
        }
        let line = match event {
            tangled::write::Event::Attempt { step, attempt } => {
                format!("{}: attempt {attempt}", step.name())
            }
            tangled::write::Event::Failed {
                step,
                attempt,
                error,
            } => format!("{}: attempt {attempt} failed: {error}", step.name()),
            tangled::write::Event::Retrying { step, delay } => {
                format!("{}: retrying in {}ms", step.name(), delay.as_millis())
            }
            tangled::write::Event::Done { step, attempt } => {
                format!("{}: done on attempt {attempt}", step.name())
            }
        };
        let _ = writeln!(self.ui.status(), "{line}");
    }
}

fn writing(
    context: &Context,
    opened: &Opened,
    global: &Global,
    args: &WriteArgs,
) -> anyhow::Result<tangled::Tangled> {
    let mut client = opened
        .client
        .with_write_policy(policy_of(args))
        .with_observer(Reporter {
            ui: Arc::clone(&context.ui),
            verbose: args.verbose,
        });
    if let Some(knot) = &global.knot_url {
        client = client.with_knot(knot)?;
    }
    Ok(client)
}

fn finish(
    ui: &Ui,
    opened: &Opened,
    args: &WriteArgs,
    verb: &str,
    url: Option<String>,
    result: tangled::Result<tangled::write::Written>,
) -> anyhow::Result<()> {
    let written = result?;
    let (attestation, pending) = match &written.attestation {
        tangled::write::Attestation::Attested { uri } => {
            (json!({ "state": "attested", "uri": uri }), None)
        }
        tangled::write::Attestation::Unattested { cause } => (
            json!({ "state": "missing", "error": cause.to_string() }),
            None,
        ),
        tangled::write::Attestation::Deferred(pending) => (
            json!({ "state": "deferred", "rkey": pending.rkey }),
            Some(pending.clone()),
        ),
    };
    if let Some(pending) = pending {
        store::update_pending(opened.did(), |all| all.push(pending))?;
    }
    if args.json {
        let out = json!({
            "uri": written.uri,
            "cid": written.cid,
            "change": written.change,
            "attestation": attestation,
            "url": url,
        });
        writeln!(ui.stdout(), "{}", serde_json::to_string_pretty(&out)?)?;
        return Ok(());
    }
    let mut out = ui.stdout();
    writeln!(out, "{verb} {}", written.uri)?;
    writeln!(out, "cid: {}", written.cid)?;
    match &written.attestation {
        tangled::write::Attestation::Attested { uri } => writeln!(out, "attestation: {uri}")?,
        tangled::write::Attestation::Unattested { cause } => {
            writeln!(ui.warning(), "kept without an attestation: {cause}")?;
            writeln!(out, "attestation: missing")?;
        }
        tangled::write::Attestation::Deferred(pending) => {
            writeln!(ui.warning(), "attestation {} deferred", pending.rkey)?;
            writeln!(ui.hint(), "run `tangled attest flush` to send it")?;
            writeln!(out, "attestation: deferred")?;
        }
    }
    if let Some(url) = url {
        writeln!(out, "{url}")?;
    }
    Ok(())
}

pub async fn create(context: &Context, global: &Global, args: CreateArgs) -> anyhow::Result<()> {
    let body = args.body.map(|body| body.text(&context.ui)).transpose()?;
    let opened = session::open(context, global).await?;
    let target = context.target().await?;
    let client = writing(context, &opened, global, &args.write)?;
    let result = client
        .repo(&target.did)
        .issues()
        .create()
        .title(&args.title)
        .maybe_body(body.filter(|body| !crate::stdin::is_blank(body)))
        .send()
        .await;
    let url = result.as_ref().ok().and_then(|written| {
        context.ticket_url(
            Some(&target),
            tangled_render::Kind::Issue,
            written.uri.as_str(),
        )
    });
    finish(&context.ui, &opened, &args.write, "created", url, result)
}

async fn ticket_target(context: &Context, id: &str) -> anyhow::Result<(String, Target)> {
    let (uri, target) = context.ticket(id).await?;
    let target =
        target.ok_or_else(|| anyhow!("could not find the repository of {}", uri.as_str()))?;
    Ok((uri.to_string(), target))
}

fn rkey(uri: &str) -> anyhow::Result<String> {
    rkey_of(uri).ok_or_else(|| anyhow!("`{uri}` has no record key"))
}

pub async fn comment(
    context: &Context,
    global: &Global,
    kind: tangled_render::Kind,
    args: CommentArgs,
) -> anyhow::Result<()> {
    let body = args.body.text(&context.ui)?;
    if crate::stdin::is_blank(&body) {
        bail!("comment body is empty");
    }
    let opened = session::open(context, global).await?;
    let (uri, target) = ticket_target(context, &args.id).await?;
    let client = writing(context, &opened, global, &args.write)?;
    let result = client
        .repo(&target.did)
        .issues()
        .comments(rkey(&uri)?)
        .create()
        .body(body)
        .send()
        .await;
    let url = context.ticket_url(Some(&target), kind, &uri);
    finish(&context.ui, &opened, &args.write, "commented", url, result)
}

pub async fn edit(
    context: &Context,
    global: &Global,
    kind: tangled_render::Kind,
    args: EditArgs,
) -> anyhow::Result<()> {
    let body = args.body.map(|body| body.text(&context.ui)).transpose()?;
    let opened = session::open(context, global).await?;
    let (uri, target) = ticket_target(context, &args.id).await?;
    let client = writing(context, &opened, global, &args.write)?;
    let result = client
        .repo(&target.did)
        .issues()
        .update(rkey(&uri)?)
        .maybe_title(args.title)
        .maybe_body(body)
        .send()
        .await;
    let url = context.ticket_url(Some(&target), kind, &uri);
    finish(&context.ui, &opened, &args.write, "edited", url, result)
}

pub async fn set_state(
    context: &Context,
    global: &Global,
    kind: tangled_render::Kind,
    state: &'static str,
    args: StateArgs,
) -> anyhow::Result<()> {
    let opened = session::open(context, global).await?;
    let (uri, target) = ticket_target(context, &args.id).await?;
    let client = writing(context, &opened, global, &args.write)?;
    let at = tangled::AtUri::new_owned(&uri)?;
    let current = client
        .writer(target.repo.knot().unwrap_or_default())?
        .read(&at)
        .await?;
    let now = current
        .value
        .get("state")
        .and_then(serde_json::Value::as_str)
        .map(tangled_render::state_label);
    if now == Some(state) {
        bail!(
            "{} is already {state}",
            rkey_of(&uri).unwrap_or_else(|| uri.clone())
        );
    }
    let next: tangled::models::TicketState = state.parse()?;
    let result = client
        .repo(&target.did)
        .issues()
        .update(rkey(&uri)?)
        .state(next)
        .send()
        .await;
    let url = context.ticket_url(Some(&target), kind, &uri);
    finish(&context.ui, &opened, &args.write, state, url, result)
}

pub async fn delete(context: &Context, global: &Global, args: StateArgs) -> anyhow::Result<()> {
    let opened = session::open(context, global).await?;
    let (uri, target) = ticket_target(context, &args.id).await?;
    let client = writing(context, &opened, global, &args.write)?;
    client
        .repo(&target.did)
        .issues()
        .delete(rkey(&uri)?)
        .send()
        .await?;
    if args.write.json {
        writeln!(
            context.ui.stdout(),
            "{}",
            json!({ "uri": uri, "deleted": true })
        )?;
    } else {
        writeln!(context.ui.stdout(), "deleted {uri}")?;
    }
    Ok(())
}

pub fn pending(context: &Context) -> anyhow::Result<()> {
    let all = store::load_pending(&session::stored(&context.ui)?.did)?;
    let mut out = context.ui.stdout();
    if all.is_empty() {
        writeln!(out, "no attestations are waiting")?;
        return Ok(());
    }
    for entry in all {
        writeln!(
            out,
            "{}  {}  {}",
            entry.rkey, entry.subject.uri, entry.subject.cid
        )?;
    }
    Ok(())
}

pub async fn flush(context: &Context, global: &Global, args: FlushArgs) -> anyhow::Result<()> {
    let opened = session::open(context, global).await?;
    let did = opened.did().to_owned();
    let all = store::load_pending(&did)?;
    let ui = &context.ui;
    if all.is_empty() {
        writeln!(ui.stdout(), "no attestations are waiting")?;
        return Ok(());
    }
    let client = writing(context, &opened, global, &args.write)?;
    let writer = client.writer("unused.invalid")?;
    let mut sent = Vec::new();
    let mut failures = 0;
    for entry in all {
        match writer.attest(&entry).await {
            Ok(uri) => {
                writeln!(ui.stdout(), "attested {} as {uri}", entry.subject.uri)?;
                sent.push(entry.rkey);
            }
            Err(error) => {
                failures += 1;
                writeln!(ui.warning(), "{}: {error}", entry.subject.uri)?;
            }
        }
    }
    store::update_pending(&did, |all| all.retain(|entry| !sent.contains(&entry.rkey)))
        .context("updating the attestation queue")?;
    if failures > 0 {
        bail!("{failures} attestation(s) are still waiting");
    }
    Ok(())
}
