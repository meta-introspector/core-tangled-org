//! What sh_org knows from outside the network: the appview DB, the knot CSVs, merge-base.csv
//! and bsky-avatars.csv. Each question goes through one fallback chain.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use anyhow::Context;
use jacquard_common::types::blob::BlobRef;
use jacquard_common::types::string::{AtUri, Did};
use tracing::{error, info, warn};

use crate::config::Config;
use crate::{appview, knot};

#[derive(Default)]
struct Facts {
    appview: appview::Repos,
    /// sh_uri -> (tip, merge base), `None` when merge-base.py failed on it
    merge_bases: HashMap<String, Option<(String, String)>>,
    /// did -> avatar, `None` when the did has no bsky avatar
    bsky_avatars: HashMap<String, Option<BlobRef>>,
}

static FACTS: OnceLock<Facts> = OnceLock::new();

fn facts() -> &'static Facts {
    FACTS.get().expect("facts::load runs first")
}

pub fn load(config: &Config) -> anyhow::Result<()> {
    let mut facts = Facts::default();
    match &config.appview_db {
        Some(path) => {
            facts.appview = appview::repos(path)
                .with_context(|| format!("could not load appview DB {}", path.display()))?;
            info!(loaded = facts.appview.len(), "loaded repo DIDs from appview DB");
        }
        None => warn!("APPVIEW_DB is unset, repos without repoDid get minted DIDs"),
    }
    if let Some(path) = &config.bsky_avatars {
        match load_bsky_avatars(path) {
            Ok(avatars) => {
                info!(loaded = avatars.len(), "loaded bsky avatars");
                facts.bsky_avatars = avatars;
            }
            Err(error) => error!(%error, "could not load bsky avatars"),
        }
    }
    if let Some(path) = &config.merge_bases {
        match load_merge_bases(path) {
            Ok(bases) => {
                info!(loaded = bases.len(), "loaded merge bases");
                facts.merge_bases = bases;
            }
            Err(error) => error!(%error, "could not load merge bases"),
        }
    }
    let _ = FACTS.set(facts);
    Ok(())
}

/// The repo DID a `sh.tangled.repo` record without `repoDid` stands for.
pub fn repo_did(sh_uri: &AtUri, knot: &str, name: Option<&str>) -> Option<Did> {
    facts()
        .appview
        .repo_did(sh_uri, name)
        .or_else(|| knot::repo_did(sh_uri, knot, name))
}

/// The `sh.tangled.repo` record that is `repo_did`'s repo now.
pub fn current_repo(repo_did: &Did) -> Option<AtUri> {
    facts()
        .appview
        .current_repo(repo_did)
        .or_else(|| knot::current_repo(repo_did))
}

pub fn owner(repo_did: &Did) -> Option<Did> {
    Did::new_owned(current_repo(repo_did)?.authority().as_str()).ok()
}

/// Which of `dids` keeps `(owner, lowercase_name)`.
pub fn name_holder(owner: &Did, lowercase_name: &str, dids: &[&Did]) -> Option<Did> {
    knot::name_holder(owner, lowercase_name)
        .or_else(|| facts().appview.name_holder(owner, lowercase_name, dids))
}

/// appview's number for the issue, when appview put it in `repo` too
pub fn issue_id(sh_uri: &str, repo: Option<&Did>) -> Option<i64> {
    facts().appview.issue_id(sh_uri, repo)
}

/// A collaborator appview has with no record behind it.
pub fn is_collaborator(repo_did: &Did, subject: &Did) -> bool {
    facts().appview.is_collaborator(repo_did, subject)
}

pub fn merge_base(sh_uri: &AtUri) -> Option<(&'static str, &'static str)> {
    let (tip, base) = facts().merge_bases.get(sh_uri.as_str())?.as_ref()?;
    Some((tip, base))
}

/// (sh_uri, tip) of every pull merge-base.csv has a patch for
pub fn patch_tips() -> Vec<(&'static str, &'static str)> {
    facts()
        .merge_bases
        .iter()
        .filter_map(|(uri, base)| Some((uri.as_str(), base.as_ref()?.0.as_str())))
        .collect()
}

/// `None` when bsky-avatars.csv has no row for `did`
pub fn bsky_avatar(did: &Did) -> Option<Option<BlobRef>> {
    facts().bsky_avatars.get(did.as_str()).cloned()
}

/// `sh_uri,tip_commit,target_branch,merge_base,error`
fn load_merge_bases(path: &Path) -> anyhow::Result<HashMap<String, Option<(String, String)>>> {
    let text = std::fs::read_to_string(path)?;
    let mut lines = text.lines();
    if !lines.next().is_some_and(|header| header.ends_with(",error")) {
        anyhow::bail!("{} has no error column, regenerate it", path.display());
    }
    let mut bases = HashMap::new();
    for line in lines {
        let (Some((uri, rest)), Some((rest_end, error))) = (line.split_once(','), line.rsplit_once(','))
        else {
            anyhow::bail!("bad row {line:?}");
        };
        let tip = rest.split(',').next().unwrap_or_default();
        let base = rest_end.rsplit_once(',').map(|(_, base)| base).unwrap_or_default();
        let entry = (error.is_empty() && !base.is_empty()).then(|| (tip.to_owned(), base.to_owned()));
        bases.insert(uri.to_owned(), entry);
    }
    Ok(bases)
}

/// `did,cid,mime_type,size`; an empty cid means the did has no bsky avatar
fn load_bsky_avatars(path: &Path) -> anyhow::Result<HashMap<String, Option<BlobRef>>> {
    let mut avatars = HashMap::new();
    for line in std::fs::read_to_string(path)?.lines().skip(1) {
        let mut fields = line.split(',');
        let (Some(did), Some(cid), Some(mime_type), Some(size)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            anyhow::bail!("bad row {line:?}");
        };
        let avatar = if cid.is_empty() {
            None
        } else {
            Some(serde_json::from_value(serde_json::json!({
                "$type": "blob",
                "ref": { "$link": cid },
                "mimeType": mime_type,
                "size": size.parse::<u64>()?,
            }))?)
        };
        avatars.insert(did.to_owned(), avatar);
    }
    Ok(avatars)
}
