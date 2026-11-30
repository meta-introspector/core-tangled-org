use std::io::Write as _;

use anyhow::bail;
use serde_json::json;

use crate::cli::{Global, RepoViewArgs, SetDefaultArgs};
use crate::context::Context;
use crate::detect;
use crate::ui;

pub async fn view(context: Context, global: &Global, args: RepoViewArgs) -> anyhow::Result<()> {
    let context = context.with_repo().await?;
    let target = context.repo()?;
    let repo = &context.client.repo(&target.did).get().send().await?;
    let manifest = |field: &str| repo.manifest.get(field).and_then(serde_json::Value::as_str);
    let topics: Vec<String> = repo
        .manifest
        .get("topics")
        .and_then(serde_json::Value::as_array)
        .map(|topics| {
            topics
                .iter()
                .filter_map(|topic| topic.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let url = target.url(&context.web);
    let Some(renderer) = ui::renderer(global, args.format.as_deref(), &[])? else {
        let document = json!({
            "did": repo.did.as_str(),
            "owner": repo.owner.as_ref().map(|owner| owner.as_str()),
            "ownerHandle": target.owner,
            "name": repo.name,
            "knot": repo.knot,
            "description": repo.description,
            "website": manifest("website"),
            "spindle": repo.spindle,
            "topics": topics,
            "url": url,
            "uri": repo.uri,
            "manifest": repo.manifest,
        });
        let text = serde_json::to_string_pretty(&document)?;
        writeln!(context.ui.stdout(), "{text}")?;
        return Ok(());
    };
    let template = renderer.required(tangled_render::Slot::RepoView)?;
    let value = tangled_render::repo(tangled_render::RepoFields {
        slug: target.slug(),
        name: repo.name.clone(),
        owner_did: repo
            .owner
            .as_ref()
            .map(|owner| owner.as_str().to_owned())
            .unwrap_or_default(),
        owner_handle: Some(target.owner.clone()),
        did: repo.did.as_str().to_owned(),
        knot: repo.knot.clone().unwrap_or_default(),
        description: repo.description.clone().unwrap_or_default(),
        website: manifest("website").unwrap_or_default().to_owned(),
        spindle: repo.spindle.clone().unwrap_or_default(),
        topics,
        url,
        uri: repo.uri.to_string(),
    });
    let document = tangled_render::single(&template, &value);
    context
        .ui
        .page(context.ui.render(&document, &renderer).as_bytes())
}

pub fn set_default(context: &Context, args: SetDefaultArgs) -> anyhow::Result<()> {
    if args.unset {
        return detect::clear_default();
    }
    let found = detect::find_candidates(&context.web);
    let Some(remote) = args.remote else {
        let mut stdout = context.ui.stdout();
        if found.is_empty() {
            writeln!(stdout, "no remotes point at a tangled repository")?;
        }
        for candidate in &found {
            let marker = if candidate.resolved.is_some() {
                "*"
            } else {
                " "
            };
            let path = match &candidate.url.path {
                tangled_remote::RepoPath::Named { owner, name } => format!("{owner}/{name}"),
                tangled_remote::RepoPath::Did(did) => did.clone(),
            };
            writeln!(
                stdout,
                "{marker} {}\t{path}\t{}",
                candidate.remote, candidate.url.host
            )?;
        }
        return Ok(());
    };
    if !found.iter().any(|candidate| candidate.remote == remote) {
        bail!("`{remote}` is not a remote that points at a tangled repository");
    }
    detect::set_default(&remote)
}
