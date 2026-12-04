use std::io::Write as _;
use std::time::Duration;

use anyhow::{Context as _, anyhow, bail};
use serde_json::json;

use crate::cli::{
    BackoffArg, CreateArgs, EditArgs, ExhaustedArg, FlushArgs, Global, MergeArgs, PullCreateArgs,
    RepoCreateArgs, RepoDeleteArgs, RepoEditArgs, StateArgs, WriteArgs,
};
use crate::context::Context;
use crate::session::{self, Opened};
use crate::store;
use crate::ui::{Hint as _, Ui};

const MAX_WAIT: Duration = Duration::from_secs(30);
const MAX_DELAY: Duration = Duration::from_secs(8);

pub fn policy_of(args: &WriteArgs, default_attempts: usize) -> tangled::write::WritePolicy {
    let attempts = args.retries.unwrap_or(default_attempts).max(1);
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

pub(super) fn writing(
    opened: &Opened,
    global: &Global,
    args: &WriteArgs,
) -> anyhow::Result<tangled::Tangled> {
    writing_with(opened, global, policy_of(args, 1))
}

fn writing_with(
    opened: &Opened,
    global: &Global,
    policy: tangled::write::WritePolicy,
) -> anyhow::Result<tangled::Tangled> {
    let mut client = opened.client.with_write_policy(policy);
    if let Some(knot) = &global.knot_url {
        client = client.with_knot(knot)?;
    }
    Ok(client)
}

fn attestation_of(
    opened: &Opened,
    attestation: &tangled::write::Attestation,
) -> anyhow::Result<serde_json::Value> {
    Ok(match attestation {
        tangled::write::Attestation::Attested { uri } => {
            json!({ "state": "attested", "uri": uri })
        }
        tangled::write::Attestation::Unattested { cause } => {
            json!({ "state": "missing", "error": cause.to_string() })
        }
        tangled::write::Attestation::Deferred(pending) => {
            store::update_pending(opened.did(), |all| all.push(pending.clone()))?;
            json!({ "state": "deferred", "rkey": pending.rkey })
        }
    })
}

pub(super) struct Draft {
    text: Option<String>,
    attachments: Vec<crate::attach::Attachment>,
}

pub(super) struct Composed {
    pub body: Option<tangled::markdown::Markdown>,
    pub attachments: serde_json::Value,
}

impl Draft {
    pub(super) fn new(
        ui: &Ui,
        body: Option<crate::stdin::Body>,
        attach: &crate::cli::AttachArgs,
    ) -> anyhow::Result<Self> {
        let text = body.map(|body| body.text(ui)).transpose()?;
        let attachments = crate::attach::load(&attach.files)?;
        if let Some(text) = &text
            && !attachments.is_empty()
        {
            let plan = crate::attach::plan(text, &attachments, &std::env::current_dir()?);
            crate::attach::hint(ui, &plan)?;
        }
        Ok(Self { text, attachments })
    }

    pub(super) fn is_blank(&self) -> bool {
        self.attachments.is_empty() && self.text.as_deref().is_none_or(crate::stdin::is_blank)
    }

    pub(super) fn needs_current(&self) -> bool {
        self.text.is_none() && !self.attachments.is_empty()
    }

    pub(super) async fn compose(
        self,
        ui: &Ui,
        client: &tangled::Tangled,
        repo: &tangled::RepoDid,
        current: Option<String>,
    ) -> anyhow::Result<Composed> {
        if self.attachments.is_empty() {
            return Ok(Composed {
                body: self.text.map(Into::into),
                attachments: serde_json::Value::Null,
            });
        }
        let text = self.text.or(current).unwrap_or_default();
        let plan = crate::attach::plan(&text, &self.attachments, &std::env::current_dir()?);
        let blobs = crate::attach::upload(ui, client, repo, &self.attachments).await?;
        Ok(Composed {
            body: Some(crate::attach::build(&plan, &self.attachments, &blobs)),
            attachments: crate::attach::summary(&self.attachments, &blobs),
        })
    }
}

pub(super) async fn current_body(
    client: &tangled::Tangled,
    context: &Context,
) -> anyhow::Result<String> {
    let knot = context.repo()?.repo.knot()?;
    let current = client.writer(knot)?.read(&context.uri()?).await?;
    Ok(current
        .value
        .pointer("/body/text")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned())
}

pub(super) fn finish(
    ui: &Ui,
    opened: &Opened,
    args: &WriteArgs,
    verb: &str,
    url: Option<String>,
    result: tangled::Result<tangled::write::Written>,
) -> anyhow::Result<()> {
    finish_with(ui, opened, args, verb, url, result, serde_json::Value::Null)
}

pub(super) fn finish_with(
    ui: &Ui,
    opened: &Opened,
    args: &WriteArgs,
    verb: &str,
    url: Option<String>,
    result: tangled::Result<tangled::write::Written>,
    attachments: serde_json::Value,
) -> anyhow::Result<()> {
    let written = result?;
    let attestation = attestation_of(opened, &written.attestation)?;
    if args.json {
        let mut out = json!({
            "uri": written.uri,
            "cid": written.cid,
            "change": written.change,
            "attestation": attestation,
            "url": url,
        });
        if !attachments.is_null() {
            out["attachments"] = attachments;
        }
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
            writeln!(
                ui.warning(),
                "the attestation {} is saved for later",
                pending.rkey
            )?;
            writeln!(ui.hint(), "run `tangled attestation flush` to write it")?;
            writeln!(out, "attestation: deferred")?;
        }
    }
    if let Some(url) = url {
        writeln!(out, "{url}")?;
    }
    Ok(())
}

fn update(
    client: &tangled::Tangled,
    context: &Context,
) -> anyhow::Result<tangled::tickets::UpdateTicketBuilder> {
    let repo = client.repo(&context.repo()?.did);
    let rkey = context.rkey()?;
    Ok(match context.kind()? {
        tangled_render::Kind::Issue => repo.issues().update(rkey),
        tangled_render::Kind::Pull => repo.pulls().update(rkey),
    })
}

fn of_kind<T>(
    result: tangled::Result<T>,
    kind: tangled_render::Kind,
    command: &str,
    id: &str,
) -> anyhow::Result<T> {
    match result {
        Err(tangled::Error::WrongKind { .. }) => {
            let (other, wanted, group) = match kind {
                tangled_render::Kind::Issue => ("a pull request", "an issue", "pull"),
                tangled_render::Kind::Pull => ("an issue", "a pull request", "issue"),
            };
            Err(anyhow!("{id} is {other}, not {wanted}")
                .hint(format!("run `tangled {group} {command} {id}`")))
        }
        result => Ok(result?),
    }
}

pub async fn create_pull(
    context: Context,
    global: &Global,
    args: PullCreateArgs,
) -> anyhow::Result<()> {
    let draft = Draft::new(&context.ui, args.body, &args.attach)?;
    let base = crate::detect::commit(&args.base)?;
    let head = crate::detect::commit(&args.head)?;
    let opened = session::open(&context, global).await?;
    let context = context.with_repo().await?;
    let target = context.repo()?;
    let client = writing(&opened, global, &args.write)?;
    let composed = draft
        .compose(&context.ui, &client, &target.did, None)
        .await?;
    let created = client
        .repo(&target.did)
        .pulls()
        .create()
        .title(&args.title)
        .maybe_body(
            composed
                .body
                .filter(|body| !crate::stdin::is_blank(body.text())),
        )
        .target_branch(&args.target)
        .base(base)
        .head(head)
        .maybe_source_branch(args.source_branch)
        .labels(args.labels)
        .send()
        .await?;
    let url = Some(target.ticket_url(
        &context.web,
        tangled_render::Kind::Pull,
        &created.ticket.rkey(),
    ));
    finish_with(
        &context.ui,
        &opened,
        &args.write,
        "opened",
        url,
        Ok(created.ticket),
        composed.attachments,
    )
}

pub async fn create(context: Context, global: &Global, args: CreateArgs) -> anyhow::Result<()> {
    let draft = Draft::new(&context.ui, args.body, &args.attach)?;
    let opened = session::open(&context, global).await?;
    let context = context.with_repo().await?;
    let target = context.repo()?;
    let client = writing(&opened, global, &args.write)?;
    let composed = draft
        .compose(&context.ui, &client, &target.did, None)
        .await?;
    let result = client
        .repo(&target.did)
        .issues()
        .create()
        .title(&args.title)
        .maybe_body(
            composed
                .body
                .filter(|body| !crate::stdin::is_blank(body.text())),
        )
        .send()
        .await;
    let url = result.as_ref().ok().map(|written| {
        target.ticket_url(&context.web, tangled_render::Kind::Issue, &written.rkey())
    });
    finish_with(
        &context.ui,
        &opened,
        &args.write,
        "created",
        url,
        result,
        composed.attachments,
    )
}

pub async fn edit(context: Context, global: &Global, args: EditArgs) -> anyhow::Result<()> {
    let draft = Draft::new(&context.ui, args.body, &args.attach)?;
    let opened = session::open(&context, global).await?;
    let kind = context.kind()?;
    let context = context.at(&args.id).await?;
    let client = writing(&opened, global, &args.write)?;
    let current = match draft.needs_current() {
        true => Some(current_body(&client, &context).await?),
        false => None,
    };
    let composed = draft
        .compose(&context.ui, &client, &context.repo()?.did, current)
        .await?;
    let result = update(&client, &context)?
        .maybe_title(args.title)
        .maybe_body(composed.body)
        .send()
        .await;
    let result = of_kind(result, kind, "edit", &args.id)?;
    let url = Some(context.web_url(kind)?);
    finish_with(
        &context.ui,
        &opened,
        &args.write,
        "edited",
        url,
        Ok(result),
        composed.attachments,
    )
}

pub async fn set_state(
    context: Context,
    global: &Global,
    state: &'static str,
    args: StateArgs,
) -> anyhow::Result<()> {
    let opened = session::open(&context, global).await?;
    let kind = context.kind()?;
    let context = context.at(&args.id).await?;
    let client = writing(&opened, global, &args.write)?;
    let next: tangled::models::TicketState = state.parse()?;
    let result = update(&client, &context)?.state(next).send().await;
    if let Err(tangled::Error::Unchanged { .. }) = result {
        bail!("{} is already {state}", context.rkey()?);
    }
    let (command, verb) = match state {
        "open" => ("reopen", "reopened"),
        _ => ("close", "closed"),
    };
    let result = of_kind(result, kind, command, &args.id)?;
    let url = Some(context.web_url(kind)?);
    finish(&context.ui, &opened, &args.write, verb, url, Ok(result))
}

pub async fn merge(context: Context, global: &Global, args: MergeArgs) -> anyhow::Result<()> {
    let message = args
        .message
        .map(|body| body.text(&context.ui))
        .transpose()?;
    let opened = session::open(&context, global).await?;
    let context = context.at(&args.id).await?;
    let attempts = tangled::pulls::MERGE_POLICY.knot.max_attempts;
    let client = writing_with(&opened, global, policy_of(&args.write, attempts))?;
    let pulls = client.repo(&context.repo()?.did).pulls();
    let id = context.rkey()?;
    let url = Some(context.web_url(tangled_render::Kind::Pull)?);
    if args.manual {
        let result = pulls.mark_merged(id).send().await;
        if let Err(tangled::Error::Unchanged { .. }) = result {
            bail!("{id} is already merged");
        }
        return finish(
            &context.ui,
            &opened,
            &args.write,
            "marked as merged",
            url,
            result,
        );
    }
    let result = pulls
        .merge(id)
        .style(args.style)
        .maybe_message(message.filter(|message| !crate::stdin::is_blank(message)))
        .maybe_author(args.author)
        .send()
        .await;
    let merged = match result {
        Ok(merged) => merged,
        Err(error @ tangled::Error::MergedNotMarked { .. }) => {
            writeln!(
                context.ui.hint(),
                "the code is on the target branch; to mark the pull request as merged, run `tangled pull merge {} --manual`",
                args.id
            )?;
            return Err(error.into());
        }
        Err(error @ tangled::Error::MaybeWritten { .. }) => {
            writeln!(
                context.ui.hint(),
                "the merge may have happened; look at the target branch before you run it again"
            )?;
            return Err(error.into());
        }
        Err(error) => return Err(error.into()),
    };
    if args.write.json {
        let written = &merged.ticket;
        let out = json!({
            "style": merged.style,
            "branch": merged.branch,
            "target": merged.target.to_string(),
            "head": merged.head.to_string(),
            "version": merged.version,
            "ticket": {
                "uri": written.uri,
                "cid": written.cid,
                "attestation": attestation_of(&opened, &written.attestation)?,
            },
            "url": url,
        });
        writeln!(
            context.ui.stdout(),
            "{}",
            serde_json::to_string_pretty(&out)?
        )?;
        return Ok(());
    }
    writeln!(
        context.ui.stdout(),
        "merged {} into {} with {}, on top of {}",
        merged.head,
        merged.branch,
        merged.style,
        merged.target
    )?;
    finish(
        &context.ui,
        &opened,
        &args.write,
        "marked as merged",
        url,
        Ok(merged.ticket),
    )
}

pub async fn edit_repo(
    context: Context,
    global: &Global,
    args: RepoEditArgs,
) -> anyhow::Result<()> {
    let description = args
        .description
        .map(|body| body.text(&context.ui))
        .transpose()?;
    let opened = session::open(&context, global).await?;
    let context = context.with_repo().await?;
    let target = context.repo()?;
    let client = writing(&opened, global, &args.write)?;
    let cleared = |value: Option<String>, clear: bool| value.or_else(|| clear.then(String::new));
    let listed = |topics: Vec<String>| (!topics.is_empty()).then_some(topics);
    let result = client
        .repo(&target.did)
        .update()
        .maybe_description(cleared(description, args.no_description))
        .maybe_website(cleared(args.website, args.no_website))
        .maybe_spindle(cleared(args.spindle, args.no_spindle))
        .maybe_topics(listed(args.topics).or_else(|| args.no_topics.then(Vec::new)))
        .maybe_add_topics(listed(args.add_topics))
        .maybe_remove_topics(listed(args.remove_topics))
        .send()
        .await;
    match &result {
        Err(tangled::Error::Unchanged { .. }) => {
            bail!("{} already has these settings", target.slug())
        }
        Err(error) if error.status() == Some(http::StatusCode::FORBIDDEN) => {
            writeln!(
                context.ui.hint(),
                "only the owner of {} can change its settings",
                target.slug()
            )?;
        }
        _ => {}
    }
    let url = Some(target.url(&context.web));
    finish(&context.ui, &opened, &args.write, "updated", url, result)
}

pub async fn create_repo(
    context: Context,
    global: &Global,
    args: RepoCreateArgs,
) -> anyhow::Result<()> {
    let description = args
        .description
        .map(|body| body.text(&context.ui))
        .transpose()?;
    let opened = session::open(&context, global).await?;
    let client = writing(&opened, global, &args.write)?;
    let created = client
        .repos()
        .create()
        .name(args.name)
        .knot(&args.knot)
        .maybe_description(description)
        .maybe_website(args.website)
        .maybe_spindle(args.spindle)
        .maybe_topics((!args.topics.is_empty()).then_some(args.topics))
        .maybe_default_branch(args.default_branch)
        .visibility(args.visibility.into())
        .policy(policy_of(&args.write, 1))
        .send()
        .await;
    let created = match created {
        Err(error) if error.status() == Some(http::StatusCode::FORBIDDEN) => {
            writeln!(
                context.ui.hint(),
                "only a member of {} can create repositories on it",
                args.knot
            )?;
            return Err(error.into());
        }
        result => result?,
    };
    let slug = format!("{}/{}", opened.account.handle, created.name);
    let url = format!("{}/{slug}", context.web);
    if args.write.json {
        let out = json!({
            "did": created.did.as_str(),
            "name": created.name,
            "slug": slug,
            "private": args.visibility == crate::cli::VisibilityArg::Private,
            "declaration": created.declaration,
            "url": url,
        });
        writeln!(
            context.ui.stdout(),
            "{}",
            serde_json::to_string_pretty(&out)?
        )?;
        return Ok(());
    }
    let mut out = context.ui.stdout();
    match args.visibility {
        crate::cli::VisibilityArg::Public => writeln!(out, "created {slug}")?,
        crate::cli::VisibilityArg::Private => writeln!(out, "created {slug}, private")?,
    }
    writeln!(out, "did: {}", created.did)?;
    writeln!(out, "{url}")?;
    Ok(())
}

pub async fn delete_repo(
    context: Context,
    global: &Global,
    args: RepoDeleteArgs,
) -> anyhow::Result<()> {
    let opened = session::open(&context, global).await?;
    let (did, repo) = context.repo_did().await?;
    if !args.yes {
        confirm(&repo)?;
    }
    let client = writing(&opened, global, &args.write)?;
    let result = client
        .repo(&did)
        .delete()
        .policy(policy_of(&args.write, 1))
        .send()
        .await;
    if let Err(tangled::Error::NotDeleted { .. }) = &result {
        writeln!(
            context.ui.hint(),
            "run `tangled repo delete -R {did}` to try again later."
        )?;
    }
    result?;
    if args.write.json {
        writeln!(
            context.ui.stdout(),
            "{}",
            json!({ "did": did.as_str(), "repo": repo, "deleted": true })
        )?;
    } else {
        writeln!(context.ui.stdout(), "deleted {repo}")?;
    }
    Ok(())
}

fn confirm(repo: &str) -> anyhow::Result<()> {
    use std::io::{BufRead as _, IsTerminal as _};
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        bail!("pass --yes to delete {repo}");
    }
    let mut stderr = std::io::stderr().lock();
    write!(stderr, "type {repo} to delete it: ")?;
    stderr.flush()?;
    let mut answer = String::new();
    stdin.lock().read_line(&mut answer)?;
    if answer.trim() != repo {
        bail!("the name doesn't match, so {repo} wasn't deleted");
    }
    Ok(())
}

pub async fn delete(context: Context, global: &Global, args: StateArgs) -> anyhow::Result<()> {
    let opened = session::open(&context, global).await?;
    let kind = context.kind()?;
    let context = context.at(&args.id).await?;
    let client = writing(&opened, global, &args.write)?;
    let target = context.repo()?;
    let repo = client.repo(&target.did);
    let rkey = context.rkey()?;
    let result = match kind {
        tangled_render::Kind::Issue => repo.issues().delete(rkey).send().await,
        tangled_render::Kind::Pull => repo.pulls().delete(rkey).send().await,
    };
    if let Err(error) = &result
        && error.status() == Some(http::StatusCode::FORBIDDEN)
    {
        writeln!(
            context.ui.hint(),
            "only a collaborator of {} can delete {}",
            target.slug(),
            match kind {
                tangled_render::Kind::Issue => "an issue",
                tangled_render::Kind::Pull => "a pull request",
            }
        )?;
    }
    of_kind(result, kind, "delete", &args.id)?;
    let uri = context.uri()?;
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
    let all = store::load_pending(&session::stored()?.did)?;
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
    let client = writing(&opened, global, &args.write)?;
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
