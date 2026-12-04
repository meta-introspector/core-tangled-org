use std::collections::HashMap;
use std::io::Write as _;

use anyhow::{Context as _, anyhow, bail};
use futures::StreamExt as _;
use futures::TryStreamExt as _;
use serde_json::json;

use super::write::{finish, writing};
use crate::cli::{
    ArtifactCommand, ArtifactDeleteArgs, ArtifactListArgs, ArtifactUploadArgs, Global,
};
use crate::context::{Context, Target};
use crate::session;
use crate::ui::{self, Hint as _};

const TAGS_PER_PAGE: i64 = 100;

pub async fn run(
    context: Context,
    global: &Global,
    command: ArtifactCommand,
) -> anyhow::Result<()> {
    match command {
        ArtifactCommand::List(args) => list(context, global, args).await,
        ArtifactCommand::Upload(args) => upload(context, global, args).await,
        ArtifactCommand::Delete(args) => delete(context, global, args).await,
    }
}

struct Item {
    uri: String,
    cid: String,
    name: String,
    commit: String,
    blob: String,
    bytes: u64,
    mime: String,
    created: String,
    editor: String,
}

impl Item {
    fn from_json(item: &serde_json::Value) -> Self {
        Self {
            uri: text(item, "/uri"),
            cid: text(item, "/cid"),
            name: text(item, "/value/name"),
            commit: text(item, "/value/subject/oid"),
            blob: text(item, "/value/artifact/ref/$link"),
            bytes: item
                .pointer("/value/artifact/size")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or_default(),
            mime: text(item, "/value/artifact/mimeType"),
            created: text(item, "/value/createdAt"),
            editor: text(item, "/value/x-tngl-editor"),
        }
    }

    fn json(&self) -> serde_json::Value {
        json!({
            "uri": self.uri,
            "cid": self.cid,
            "value": {
                "$type": tangled::models::artifacts::ARTIFACT_COLLECTION,
                "name": self.name,
                "subject": { "oid": self.commit },
                "artifact": {
                    "$type": "blob",
                    "ref": { "$link": self.blob },
                    "mimeType": self.mime,
                    "size": self.bytes,
                },
                "createdAt": self.created,
                "x-tngl-editor": self.editor,
            },
        })
    }
}

impl From<tangled::models::Artifact> for Item {
    fn from(artifact: tangled::models::Artifact) -> Self {
        Self {
            uri: artifact.uri.to_string(),
            cid: artifact.cid.to_string(),
            name: artifact.name,
            commit: artifact.commit.to_string(),
            blob: artifact.blob.cid().to_owned(),
            bytes: u64::try_from(artifact.blob.size()).unwrap_or(u64::MAX),
            mime: artifact.blob.mime_type().to_owned(),
            created: artifact.created_at.as_str().to_owned(),
            editor: artifact
                .editor
                .map(|editor| editor.as_str().to_owned())
                .unwrap_or_default(),
        }
    }
}

struct Tag {
    name: String,
    commit: String,
    artifacts: Vec<Item>,
}

async fn tags(context: &Context) -> anyhow::Result<Vec<Tag>> {
    let did = context.repo()?.did.as_did().clone();
    let mut all = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let request = tangled::lexicons::org_tangled::temp::git::list_tags::ListTags {
            cursor: cursor.take().map(Into::into),
            limit: Some(TAGS_PER_PAGE),
            repo: did.clone(),
        };
        let page = serde_json::to_value(context.client.xrpc(&request).await?)?;
        let found = page["tags"].as_array().cloned().unwrap_or_default();
        all.extend(found.iter().map(|tag| {
            Tag {
                name: text(tag, "/name"),
                commit: text(tag, "/oid"),
                artifacts: tag["artifacts"]
                    .as_array()
                    .map(|artifacts| artifacts.iter().map(Item::from_json).collect())
                    .unwrap_or_default(),
            }
        }));
        cursor = page["cursor"].as_str().map(str::to_owned);
        if cursor.is_none() || found.is_empty() {
            return Ok(all);
        }
    }
}

async fn tag(context: &Context, name: &str) -> anyhow::Result<Tag> {
    let name = name.trim().trim_start_matches("refs/tags/");
    let slug = context.repo()?.slug();
    tags(context)
        .await?
        .into_iter()
        .find(|tag| tag.name == name)
        .ok_or_else(|| anyhow!("`{name}` is not a tag of {slug}"))
}

async fn list(context: Context, global: &Global, args: ArtifactListArgs) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let target = context.repo()?;
    let renderer = ui::renderer(global, args.list.format.as_deref(), &[])?;
    let limit = usize::from(args.list.limit);
    let (items, tagged) = match &args.tag {
        Some(name) => {
            let tag = tag(&context, name).await?;
            let mut items = tag.artifacts;
            if args.list.order == tangled::params::Direction::Ascending {
                items.reverse();
            }
            items.truncate(limit);
            let tagged = items
                .iter()
                .map(|item| (item.uri.clone(), vec![tag.name.clone()]))
                .collect();
            (items, tagged)
        }
        None => {
            let page = context
                .client
                .repo(&target.did)
                .artifacts()
                .list()
                .direction(args.list.order)
                .per_page(args.list.limit)
                .send()
                .await?;
            let items: Vec<Item> = page
                .into_stream()
                .take(limit)
                .map_ok(Item::from)
                .try_collect()
                .await?;
            let tagged = match &renderer {
                Some(_) if !items.is_empty() => tag_names(&context).await,
                _ => HashMap::new(),
            };
            (items, tagged)
        }
    };

    let Some(renderer) = renderer else {
        let items: Vec<_> = items.iter().map(Item::json).collect();
        let text = serde_json::to_string_pretty(&items)?;
        writeln!(context.ui.stdout(), "{text}")?;
        return Ok(());
    };
    if items.is_empty() {
        let owner = args.tag.unwrap_or_else(|| target.slug());
        writeln!(context.ui.status(), "{owner} has no artifacts")?;
        return Ok(());
    }
    let item = renderer.required(tangled_render::Slot::ArtifactList)?;
    let header = renderer.template(tangled_render::Slot::ArtifactListHeader)?;
    let handles = context
        .handles(items.iter().map(|item| item.editor.clone()))
        .await;
    let fields: Vec<_> = items
        .into_iter()
        .map(|item| {
            let tags = tagged.get(&item.uri).cloned().unwrap_or_default();
            fields(&context, target, item, tags, &handles)
        })
        .collect::<anyhow::Result<_>>()?;
    let values = tangled_render::artifacts(&fields);
    let listing = tangled_render::listing("artifacts", values.len());
    let document = tangled_render::list(
        header.as_ref().map(|header| (header, &listing)),
        &item,
        &values,
    );
    context
        .ui
        .page(context.ui.render(&document, &renderer).as_bytes())
}

async fn tag_names(context: &Context) -> HashMap<String, Vec<String>> {
    let mut names: HashMap<String, Vec<String>> = HashMap::new();
    match tags(context).await {
        Ok(tags) => {
            for tag in tags {
                for artifact in tag.artifacts {
                    names
                        .entry(artifact.uri)
                        .or_default()
                        .push(tag.name.clone());
                }
            }
        }
        Err(error) => {
            let _ = writeln!(
                context.ui.warning(),
                "could not get the tags ({error}), so tangled shows the commits"
            );
        }
    }
    names
}

fn fields(
    context: &Context,
    target: &Target,
    item: Item,
    tags: Vec<String>,
    handles: &HashMap<String, String>,
) -> anyhow::Result<tangled_render::ArtifactFields> {
    let id = tangled::AtUri::new(item.uri.as_str())
        .ok()
        .and_then(|uri| uri.rkey().map(|rkey| rkey.as_str().to_owned()))
        .with_context(|| format!("`{}` is not the AT URI of an artifact", item.uri))?;
    let url = match tags.first() {
        Some(tag) => download_url(&context.web, target, tag, &item.name)?,
        None => blob_url(target, &item.blob)?,
    };
    Ok(tangled_render::ArtifactFields {
        id,
        commit: item.commit,
        bytes: item.bytes,
        mime: item.mime,
        created: item.created,
        author_handle: handles.get(&item.editor).cloned(),
        author: item.editor,
        name: item.name,
        tags,
        url,
        uri: item.uri,
    })
}

fn download_url(web: &str, target: &Target, tag: &str, name: &str) -> anyhow::Result<String> {
    let mut url = url::Url::parse(&target.url(web))?;
    url.path_segments_mut()
        .map_err(|()| anyhow!("`{web}` can't have a path"))?
        .extend(["tags", tag, "download", name]);
    Ok(url.into())
}

fn blob_url(target: &Target, cid: &str) -> anyhow::Result<String> {
    let knot = target.repo.knot()?;
    let mut url = url::Url::parse(&format!("https://{knot}/xrpc/com.atproto.sync.getBlob"))?;
    url.query_pairs_mut()
        .append_pair("did", target.did.as_str())
        .append_pair("cid", cid);
    Ok(url.into())
}

async fn upload(context: Context, global: &Global, args: ArtifactUploadArgs) -> anyhow::Result<()> {
    if args.name.is_some() && args.files.len() > 1 {
        bail!("--name works with one file only");
    }
    let files = args
        .files
        .iter()
        .map(|path| {
            let bytes =
                std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
            let name = match &args.name {
                Some(name) => name.clone(),
                None => path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .with_context(|| format!("{} has no file name", path.display()))?,
            };
            Ok((name, bytes))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let opened = session::open(&context, global).await?;
    let context = context.with_repo().await?;
    let target = context.repo()?;
    let tag = tag(&context, &args.tag).await?;
    let commit = tangled::ObjectId::from_hex(tag.commit.as_bytes())
        .with_context(|| format!("`{}` is not the commit of a tag", tag.commit))?;
    let client = writing(&opened, global, &args.write)?;
    let repo = client.repo(&target.did);
    for (name, bytes) in files {
        let blob = repo.blobs().upload(bytes).send().await?;
        let written = repo
            .artifacts()
            .create()
            .blob(blob)
            .name(&name)
            .commit(commit)
            .send()
            .await;
        let url = download_url(&context.web, target, &tag.name, &name)?;
        finish(
            &context.ui,
            &opened,
            &args.write,
            "uploaded",
            Some(url),
            written,
        )?;
    }
    Ok(())
}

async fn delete(context: Context, global: &Global, args: ArtifactDeleteArgs) -> anyhow::Result<()> {
    let opened = session::open(&context, global).await?;
    let id = match &args.tag {
        None => args.artifact.clone(),
        Some(name) => {
            let context = context.clone().with_repo().await?;
            let tag = tag(&context, name).await?;
            let named: Vec<String> = tag
                .artifacts
                .into_iter()
                .filter(|item| item.name == args.artifact)
                .map(|item| item.uri)
                .collect();
            match named.as_slice() {
                [] => bail!("{} has no artifact `{}`", tag.name, args.artifact),
                [uri] => uri.clone(),
                many => {
                    return Err(anyhow!(
                        "{} has {} artifacts named `{}`",
                        tag.name,
                        many.len(),
                        args.artifact
                    )
                    .hint(format!("pass one of these: {}", many.join(", "))));
                }
            }
        }
    };
    let context = context.at(&id).await?;
    let client = writing(&opened, global, &args.write)?;
    client
        .repo(&context.repo()?.did)
        .artifacts()
        .delete(context.rkey()?)
        .send()
        .await?;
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

fn text(value: &serde_json::Value, pointer: &str) -> String {
    value
        .pointer(pointer)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned()
}
