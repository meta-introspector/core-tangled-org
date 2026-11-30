use std::io::Write as _;

use anyhow::{Context as _, anyhow, bail};

use super::write::{Draft, current_body, finish_with, rkey, ticket_target, writing};
use crate::cli::{
    CommentCommand, CommentCreateArgs, CommentDeleteArgs, CommentEditArgs, CommentReplyArgs,
    CommentViewArgs, Global,
};
use crate::context::{CommentTarget, Context};
use crate::detect;
use crate::session;
use crate::ui::Hint as _;

const COMMENT_COLLECTION: &str = tangled::models::comments::COMMENT_COLLECTION;

pub async fn run(
    context: &Context,
    global: &Global,
    command: CommentCommand,
) -> anyhow::Result<()> {
    match command {
        CommentCommand::Create(args) => create(context, global, args).await,
        CommentCommand::Reply(args) => reply(context, global, args).await,
        CommentCommand::Edit(args) => edit(context, global, args).await,
        CommentCommand::Delete(args) => delete(context, global, args).await,
        CommentCommand::View(args) => view(context, global, args).await,
    }
}

fn draft_of(
    context: &Context,
    body: Option<crate::stdin::Body>,
    attach: &crate::cli::AttachArgs,
) -> anyhow::Result<Draft> {
    let given = body.is_some();
    let draft = Draft::new(&context.ui, body, attach)?;
    if given && draft.is_blank() {
        bail!("comment body is empty");
    }
    Ok(draft)
}

fn body_in(composed: super::write::Composed) -> anyhow::Result<tangled::markdown::Markdown> {
    composed
        .body
        .ok_or_else(|| anyhow!("comment body is empty"))
}

fn link(id: &str, written: &tangled::write::Written) -> Option<String> {
    if !id.contains("://") || id.starts_with("at://") {
        return None;
    }
    let mut url = url::Url::parse(id).ok()?;
    url.set_fragment(Some(&format!("comment-{}", written.rkey())));
    Some(url.to_string())
}

const PULL_THREAD: &str =
    "to continue a thread on a pull request, pin the comment to the same commit";

async fn refuse_pull_reply(
    context: &Context,
    current: &tangled::models::Comment,
    rkey: &str,
) -> anyhow::Result<()> {
    let pull = match current.embed {
        Some(_) => true,
        None => matches!(
            ticket_of(context, &current.subject.uri).await?,
            Some((tangled_render::Kind::Pull, _))
        ),
    };
    if pull {
        return Err(anyhow!(
            "{rkey} is on a pull request, and comments on a pull request take no replies"
        )
        .hint(PULL_THREAD));
    }
    Ok(())
}

fn explain(error: tangled::Error, comment: &str) -> anyhow::Error {
    let tangled::Error::Invalid { item, input } = &error else {
        if error.is_not_found() {
            return anyhow!(error).hint(format!(
                "check that `{comment}` is a comment in this repository"
            ));
        }
        return error.into();
    };
    if item.ends_with("because it is an issue") {
        return anyhow!("{input} is an issue; --commit only works on a pull request");
    }
    if item.ends_with("because it is a pull request") {
        return anyhow!("comments on pull request {input} take no replies").hint(PULL_THREAD);
    }
    if item.ends_with("because it is a reply") || item.ends_with("because it has replies") {
        return anyhow!(error).hint("replies are one level deep");
    }
    error.into()
}

async fn create(context: &Context, global: &Global, args: CommentCreateArgs) -> anyhow::Result<()> {
    let draft = draft_of(context, args.body, &args.attach)?;
    let commit = args.commit.as_deref().map(detect::commit).transpose()?;
    let opened = session::open(context, global).await?;
    let (uri, target) = ticket_target(context, &args.ticket).await?;
    let ticket = rkey(&uri)?;
    let client = writing(&opened, global, &args.write)?;
    let composed = draft
        .compose(&context.ui, &client, &target.did, None)
        .await?;
    let attachments = composed.attachments.clone();
    let body = body_in(composed)?;
    let written = client
        .repo(&target.did)
        .comments()
        .create()
        .on(ticket.as_str())
        .body(body)
        .maybe_commit(commit)
        .send()
        .await
        .map_err(|error| {
            if error.is_not_found() {
                anyhow!(error).hint(format!(
                    "check that `{}` is an issue or a pull request; to reply to a comment, use `tangled comment reply`",
                    args.ticket
                ))
            } else {
                explain(error, &args.ticket)
            }
        })?;
    let url = link(&args.ticket, &written);
    finish_with(
        &context.ui,
        &opened,
        &args.write,
        "commented",
        url,
        Ok(written),
        attachments,
    )
}

async fn reply(context: &Context, global: &Global, args: CommentReplyArgs) -> anyhow::Result<()> {
    let draft = draft_of(context, args.body, &args.attach)?;
    let opened = session::open(context, global).await?;
    let comment = context.comment(&args.comment).await?;
    let parent = read_comment(context, global, &comment).await?;
    refuse_pull_reply(context, &parent, &comment.rkey).await?;
    let client = writing(&opened, global, &args.write)?;
    let composed = draft
        .compose(&context.ui, &client, &comment.target.did, None)
        .await?;
    let attachments = composed.attachments.clone();
    let body = body_in(composed)?;
    let written = client
        .repo(&comment.target.did)
        .comments()
        .reply(comment.rkey.as_str())
        .body(body)
        .send()
        .await
        .map_err(|error| explain(error, &comment.rkey))?;
    let url = link(&args.comment, &written);
    finish_with(
        &context.ui,
        &opened,
        &args.write,
        "replied",
        url,
        Ok(written),
        attachments,
    )
}

enum Pin {
    Commit(tangled::ObjectId),
    Unpin,
}

enum Parent {
    Reply(String),
    Detach,
}

async fn edit(context: &Context, global: &Global, args: CommentEditArgs) -> anyhow::Result<()> {
    let draft = draft_of(context, args.body, &args.attach)?;
    let pin = match (&args.commit, args.unpin) {
        (Some(rev), _) => Some(Pin::Commit(detect::commit(rev)?)),
        (None, true) => Some(Pin::Unpin),
        (None, false) => None,
    };
    let opened = session::open(context, global).await?;
    let comment = context.comment(&args.comment).await?;
    let parent = match &args.reply_to {
        Some(id) => {
            let parent = context.comment(id).await?;
            if parent.target.did != comment.target.did {
                bail!(
                    "{} is in {}, and {} is in {}; a reply must be on the same ticket",
                    parent.rkey,
                    parent.target.slug(),
                    comment.rkey,
                    comment.target.slug()
                );
            }
            Some(Parent::Reply(parent.rkey))
        }
        None if args.detach => Some(Parent::Detach),
        None => None,
    };
    if matches!(parent, Some(Parent::Reply(_))) {
        let current = read_comment(context, global, &comment).await?;
        refuse_pull_reply(context, &current, &comment.rkey).await?;
    }

    let client = writing(&opened, global, &args.write)?;
    let current = match draft.needs_current() {
        true => {
            let uri = format!(
                "at://{}/{COMMENT_COLLECTION}/{}",
                comment.target.did.as_str(),
                comment.rkey
            );
            Some(current_body(&client, &comment.target, &uri).await?)
        }
        false => None,
    };
    let composed = draft
        .compose(&context.ui, &client, &comment.target.did, current)
        .await?;
    let attachments = composed.attachments.clone();
    let update = client
        .repo(&comment.target.did)
        .comments()
        .update(comment.rkey.as_str())
        .maybe_body(composed.body);
    macro_rules! send_with_parent {
        ($builder:expr) => {
            match &parent {
                Some(Parent::Reply(rkey)) => $builder.reply_to(rkey.as_str()).send().await,
                Some(Parent::Detach) => $builder.detach().send().await,
                None => $builder.send().await,
            }
        };
    }
    let result = match pin {
        Some(Pin::Commit(commit)) => send_with_parent!(update.commit(commit)),
        Some(Pin::Unpin) => send_with_parent!(update.unpin()),
        None => send_with_parent!(update),
    };
    let written = result.map_err(|error| match error {
        tangled::Error::Unchanged { .. } => {
            let state = match (args.unpin, args.detach) {
                (true, false) => "is not pinned",
                (false, true) => "is not a reply",
                _ => "did not change",
            };
            anyhow!("{} {state}", comment.rkey)
        }
        error => explain(error, &comment.rkey),
    })?;
    let url = link(&args.comment, &written);
    finish_with(
        &context.ui,
        &opened,
        &args.write,
        "edited",
        url,
        Ok(written),
        attachments,
    )
}

async fn delete(context: &Context, global: &Global, args: CommentDeleteArgs) -> anyhow::Result<()> {
    let opened = session::open(context, global).await?;
    let comment = context.comment(&args.comment).await?;
    let client = writing(&opened, global, &args.write)?;
    client
        .repo(&comment.target.did)
        .comments()
        .delete(comment.rkey.as_str())
        .send()
        .await
        .map_err(|error| explain(error, &comment.rkey))?;
    let uri = format!(
        "at://{}/{COMMENT_COLLECTION}/{}",
        comment.target.did.as_str(),
        comment.rkey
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

async fn read_comment(
    context: &Context,
    global: &Global,
    comment: &CommentTarget,
) -> anyhow::Result<tangled::models::Comment> {
    let client = match &global.knot_url {
        Some(knot) => context.client.with_knot(knot)?,
        None => context.client.clone(),
    };
    client
        .repo(&comment.target.did)
        .comments()
        .read(comment.rkey.as_str())
        .send()
        .await
        .map_err(|error| {
            if error.is_not_found() {
                anyhow!("no comment {} in {}", comment.rkey, comment.target.slug()).hint(format!(
                    "check that `{}` is a comment in this repository",
                    comment.rkey
                ))
            } else {
                error.into()
            }
        })
}

async fn ticket_of(
    context: &Context,
    subject: &tangled::AtUri,
) -> anyhow::Result<Option<(tangled_render::Kind, tangled_render::Ticket)>> {
    let mut result = super::ticket::fetch(context, subject, tangled_render::Kind::Issue)
        .await
        .map(|raw| (tangled_render::Kind::Issue, raw));
    if let Err(tangled::Error::WrongKind { .. }) = result {
        result = super::ticket::fetch(context, subject, tangled_render::Kind::Pull)
            .await
            .map(|raw| (tangled_render::Kind::Pull, raw));
    }
    match result {
        Ok((kind, raw)) => Ok(Some((
            kind,
            tangled_render::Ticket::from_value(&raw).context("reading ticket")?,
        ))),
        Err(error) if error.is_not_found() => Ok(None),
        Err(error) => Err(error.into()),
    }
}

async fn view(context: &Context, global: &Global, args: CommentViewArgs) -> anyhow::Result<()> {
    let comment = context.comment(&args.comment).await?;
    let read = read_comment(context, global, &comment).await?;
    let renderer = crate::ui::renderer(global, args.format.as_deref(), &[])?;
    let template = match &renderer {
        Some(renderer) => Some(renderer.required(tangled_render::Slot::CommentView)?),
        None => None,
    };
    let raw = serde_json::to_value(&read)?;
    if template.is_none() && !args.web {
        writeln!(
            context.ui.stdout(),
            "{}",
            serde_json::to_string_pretty(&raw)?
        )?;
        return Ok(());
    }

    let needs_ticket = args.web
        || template.as_ref().is_some_and(|template| {
            ["url", "ticket_title", "kind"]
                .iter()
                .any(|field| template.uses("Comment", field))
        });
    let ticket = match needs_ticket {
        true => ticket_of(context, &read.subject.uri).await?,
        false => None,
    };
    let url = ticket.as_ref().and_then(|(kind, _)| {
        let url = context.ticket_url(Some(&comment.target), *kind, read.subject.uri.as_str())?;
        Some(format!("{url}#comment-{}", comment.rkey))
    });
    if args.web {
        let Some(url) = url else {
            bail!("could not work out a web link for {}", read.uri.as_str());
        };
        return super::ticket::open(&url);
    }
    let (Some(renderer), Some(template)) = (renderer, template) else {
        return Ok(());
    };

    let mut shown = tangled_render::Comment::from_value(&raw).context("reading comment")?;
    let handles = context.handles([shown.author.did.clone()]).await;
    shown.author.handle = handles.get(&shown.author.did).cloned();
    let value = tangled_render::comment_view(
        &shown,
        tangled_render::CommentExtras {
            kind: ticket.as_ref().map(|(kind, _)| *kind),
            ticket_title: ticket
                .as_ref()
                .map(|(_, ticket)| ticket.title.text.as_str())
                .unwrap_or_default(),
            url: url.as_deref(),
        },
    );
    let document = tangled_render::single(&template, &value);
    context
        .ui
        .page(context.ui.render(&document, &renderer).as_bytes())
}
