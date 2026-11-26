use anyhow::{Context as _, bail};
use futures::StreamExt as _;
use futures::TryStreamExt as _;
use std::io::Write as _;

use crate::cli::{Global, ListArgs, TicketListArgs, ViewArgs};
use crate::context::Context;
use crate::ui;

const MAX_PAGE: usize = 100;

fn page_size(list: &ListArgs) -> u8 {
    u8::try_from(list.limit.clamp(1, MAX_PAGE)).unwrap_or(100)
}

fn to_values<T: serde::Serialize>(items: &[T]) -> anyhow::Result<Vec<serde_json::Value>> {
    items
        .iter()
        .map(|item| serde_json::to_value(item).context("encoding appview response"))
        .collect()
}

pub async fn list_issues(
    context: &Context,
    global: &Global,
    args: TicketListArgs,
) -> anyhow::Result<()> {
    let target = context.target().await?;
    let client = &context.client;
    let page = client
        .repo(&target.did)
        .issues()
        .list()
        .states(args.state.states().iter().copied())
        .direction(args.list.order)
        .per_page(page_size(&args.list))
        .send()
        .await?;
    let items: Vec<_> = page
        .into_stream(client)
        .take(args.list.limit)
        .try_collect()
        .await?;
    emit_rows(
        context,
        &target,
        global,
        tangled_render::Kind::Issue,
        to_values(&items)?,
        &args.list,
    )
    .await
}

pub async fn list_pulls(
    context: &Context,
    global: &Global,
    args: TicketListArgs,
) -> anyhow::Result<()> {
    let target = context.target().await?;
    let client = &context.client;
    let page = client
        .repo(&target.did)
        .pulls()
        .list()
        .states(args.state.states().iter().copied())
        .direction(args.list.order)
        .per_page(page_size(&args.list))
        .send()
        .await?;
    let items: Vec<_> = page
        .into_stream(client)
        .take(args.list.limit)
        .try_collect()
        .await?;
    emit_rows(
        context,
        &target,
        global,
        tangled_render::Kind::Pull,
        to_values(&items)?,
        &args.list,
    )
    .await
}

async fn emit_rows(
    context: &Context,
    target: &crate::context::Target,
    global: &Global,
    kind: tangled_render::Kind,
    raw: Vec<serde_json::Value>,
    list: &ListArgs,
) -> anyhow::Result<()> {
    let show = [("show_comments", tangled_template::Value::Boolean(false))];
    let Some(renderer) = ui::renderer(global, list.format.as_deref(), &show)? else {
        let text = serde_json::to_string_pretty(&serde_json::Value::Array(raw))?;
        writeln!(context.ui.stdout(), "{text}")?;
        return Ok(());
    };
    let item = renderer.required(tangled_render::Slot::TicketList)?;
    let header = renderer.template(tangled_render::Slot::TicketListHeader)?;
    let tickets = raw
        .iter()
        .map(tangled_render::Ticket::from_value)
        .collect::<anyhow::Result<Vec<_>, _>>()
        .context("reading list items")?;
    if tickets.is_empty() {
        let _ = writeln!(std::io::stderr().lock(), "no {}s match", kind.noun());
        return Ok(());
    }
    let uses = |field: &str, ty: &str| {
        item.uses(ty, field) || header.as_ref().is_some_and(|header| header.uses(ty, field))
    };
    let labels = if (uses("name", "Label") || uses("color", "Label"))
        && tickets
            .iter()
            .any(|ticket| !ticket.tangled_labels.is_empty())
    {
        all_labels(context, target.did.clone()).await
    } else {
        Vec::new()
    };
    let handles = if uses("assignees", "Ticket") {
        Some(
            context
                .handles(tickets.iter().flat_map(|ticket| ticket.assignees.clone()))
                .await,
        )
    } else {
        None
    };
    let repo = target.slug();
    let values: Vec<_> = tickets
        .iter()
        .map(|ticket| {
            let url = context.ticket_url(Some(target), kind, &ticket.uri);
            tangled_render::ticket(
                kind,
                ticket,
                tangled_render::Extras {
                    url: url.as_deref(),
                    repo: &repo,
                    labels: &labels,
                    comments: None,
                    handles: handles.as_ref(),
                    source_branch: "",
                },
            )
        })
        .collect();
    let listing = tangled_render::listing(&format!("{}s", kind.noun()), values.len());
    let document = tangled_render::list(
        header.as_ref().map(|header| (header, &listing)),
        &item,
        &values,
    );
    context
        .ui
        .page(context.ui.render(&document, &renderer).as_bytes())
}

async fn all_labels(context: &Context, repo: tangled::RepoDid) -> Vec<tangled_render::LabelDef> {
    let labels = context.client.repo(repo).labels();
    let found = match labels.list().per_page(1000).send().await {
        Ok(first) => {
            first
                .into_stream(&context.client)
                .try_collect::<Vec<_>>()
                .await
        }
        Err(error) => Err(error),
    };
    match found {
        Ok(labels) => labels.into_iter().map(label_def).collect(),
        Err(error) => {
            let _ = writeln!(
                context.ui.warning(),
                "could not get the label definitions ({error}); showing label keys"
            );
            Vec::new()
        }
    }
}

fn split(uri: &tangled::AtUri) -> anyhow::Result<(tangled::RepoDid, String), tangled::Error> {
    let repo = uri.authority().as_str().parse()?;
    let rkey = crate::context::rkey_of(uri.as_str()).ok_or_else(|| tangled::Error::Invalid {
        item: "ticket AT-URI",
        input: uri.to_string(),
    })?;
    Ok((repo, rkey))
}

fn label_def(label: tangled::models::LabelDefinition) -> tangled_render::LabelDef {
    tangled_render::LabelDef {
        color: label.rgb(),
        key: label.key,
        name: label.name,
    }
}

async fn comments_of(
    context: &Context,
    uri: &tangled::AtUri,
) -> anyhow::Result<Vec<tangled::models::Comment>> {
    let (repo, rkey) = split(uri)?;
    let page = context
        .client
        .repo(repo)
        .issues()
        .comments(rkey)
        .list()
        .send()
        .await?;
    Ok(page.into_stream(&context.client).try_collect().await?)
}

async fn fetch(
    context: &Context,
    uri: &tangled::AtUri,
    kind: tangled_render::Kind,
) -> anyhow::Result<serde_json::Value, tangled::Error> {
    let (repo, rkey) = split(uri)?;
    let repo = context.client.repo(repo);
    let value = match kind {
        tangled_render::Kind::Issue => serde_json::to_value(repo.issues().read(rkey).send().await?),
        tangled_render::Kind::Pull => serde_json::to_value(repo.pulls().read(rkey).send().await?),
    };
    value.map_err(|error| tangled::Error::Decode {
        nsid: "org.tangled.track.ticket".into(),
        message: error.to_string(),
    })
}

pub async fn view(
    context: &Context,
    global: &Global,
    asked: tangled_render::Kind,
    args: ViewArgs,
) -> anyhow::Result<()> {
    let (uri, target) = context.ticket(&args.id).await?;
    let (kind, raw) = match fetch(context, &uri, asked).await {
        Ok(raw) => (asked, raw),
        Err(tangled::Error::WrongKind { .. }) => {
            let other = match asked {
                tangled_render::Kind::Issue => tangled_render::Kind::Pull,
                tangled_render::Kind::Pull => tangled_render::Kind::Issue,
            };
            let raw = fetch(context, &uri, other).await?;
            writeln!(
                context.ui.warning(),
                "#{} is a {}, showing it anyway",
                crate::context::rkey_of(uri.as_str()).unwrap_or_default(),
                other.noun()
            )?;
            (other, raw)
        }
        Err(error) => return Err(error.into()),
    };
    let ticket = tangled_render::Ticket::from_value(&raw).context("reading ticket")?;
    let url = context.ticket_url(target.as_ref(), kind, uri.as_str());

    if args.web {
        let Some(url) = url else {
            bail!("could not work out a web link for {}", uri.as_str());
        };
        return open(&url);
    }

    let show = [(
        "show_comments",
        tangled_template::Value::Boolean(args.comments),
    )];
    let renderer = ui::renderer(global, args.format.as_deref(), &show)?;
    let template = match &renderer {
        Some(renderer) => Some(renderer.required(tangled_render::Slot::TicketView)?),
        None => None,
    };
    let wants_comments = template.as_ref().map_or(args.comments, |template| {
        template.uses("Ticket", "comments")
    });
    let (comments, raw_comments) = if wants_comments {
        let items = comments_of(context, &uri).await?;
        let raw_comments = to_values(&items)?;
        let mut comments = raw_comments
            .iter()
            .map(tangled_render::Comment::from_value)
            .collect::<anyhow::Result<Vec<_>, _>>()
            .context("reading comments")?;
        let handles = context
            .handles(comments.iter().map(|comment| comment.author.did.clone()))
            .await;
        for comment in &mut comments {
            comment.author.handle = handles.get(&comment.author.did).cloned();
        }
        (comments, raw_comments)
    } else {
        (Vec::new(), Vec::new())
    };

    let (Some(renderer), Some(template)) = (renderer, template) else {
        let mut document = raw.clone();
        if args.comments
            && let Some(map) = document.as_object_mut()
        {
            map.insert("comments".into(), serde_json::Value::Array(raw_comments));
        }
        let text = serde_json::to_string_pretty(&document)?;
        writeln!(context.ui.stdout(), "{text}")?;
        return Ok(());
    };
    let labels = if (template.uses("Label", "name") || template.uses("Label", "color"))
        && !ticket.tangled_labels.is_empty()
    {
        match uri.authority().as_str().parse() {
            Ok(did) => all_labels(context, did).await,
            Err(_) => Vec::new(),
        }
    } else {
        Vec::new()
    };
    let handles = if template.uses("Ticket", "assignees") {
        Some(context.handles(ticket.assignees.clone()).await)
    } else {
        None
    };
    let repo = target
        .as_ref()
        .map(|target| target.slug())
        .unwrap_or_default();
    let source_branch =
        if kind == tangled_render::Kind::Pull && template.uses("Ticket", "source_branch") {
            source_branch_of(context, &uri).await
        } else {
            String::new()
        };
    let value = tangled_render::ticket(
        kind,
        &ticket,
        tangled_render::Extras {
            url: url.as_deref(),
            repo: &repo,
            labels: &labels,
            comments: wants_comments.then_some(comments.as_slice()),
            handles: handles.as_ref(),
            source_branch: &source_branch,
        },
    );
    let document = tangled_render::single(&template, &value);
    context
        .ui
        .page(context.ui.render(&document, &renderer).as_bytes())
}

async fn source_branch_of(context: &Context, uri: &tangled::AtUri) -> String {
    let Ok((repo, rkey)) = split(uri) else {
        return String::new();
    };
    let Ok(patches) = context
        .client
        .repo(repo)
        .pulls()
        .patches(rkey)
        .list()
        .send()
        .await
    else {
        return String::new();
    };
    let Some(patch) = patches.last() else {
        return String::new();
    };
    let Some(branch) = patch.source_branch().filter(|branch| !branch.is_empty()) else {
        return String::new();
    };
    let fork = match (patch.head_repo(), patch.repo()) {
        (Ok(head), Ok(repo)) if head != repo => Some(head.to_string()),
        _ => None,
    };
    let Some(fork) = fork else {
        return branch.to_owned();
    };
    match context.repo_labels([fork.clone()]).await.remove(&fork) {
        Some(label) => format!("{label}:{branch}"),
        None => format!("{fork}:{branch}"),
    }
}

fn open(url: &str) -> anyhow::Result<()> {
    open::that(url).with_context(|| format!("opening {url} in the browser"))
}
