// sh.tangled.git.refUpdate on the legacy /events stream, in the go knot's json
// shape (tangled.GitRefUpdate), which knotfeed's legacy decoder reads

use std::collections::BTreeMap;

use knot_gitcore::{CommitRange, LogLimit};
use knot_types::Oid;
use serde::Serialize;

use crate::error::KnotError;
use crate::knot::Knot;
use crate::state::Hosted;

pub const REF_UPDATE_NSID: &str = "sh.tangled.git.refUpdate";
const MAX_COUNTED_COMMITS: usize = 1000;

#[derive(Serialize)]
struct EmailCount {
    count: i64,
    email: String,
}

#[derive(Serialize)]
struct CommitCount {
    #[serde(rename = "byEmail")]
    by_email: Vec<EmailCount>,
}

#[derive(Serialize)]
struct LangBreakdown {
    inputs: Vec<serde_json::Value>,
}

#[derive(Serialize)]
struct Meta {
    #[serde(rename = "commitCount")]
    commit_count: CommitCount,
    #[serde(rename = "isDefaultRef")]
    is_default_ref: bool,
    #[serde(rename = "langBreakdown")]
    lang_breakdown: LangBreakdown,
}

#[derive(Serialize)]
struct RefUpdate {
    #[serde(rename = "$type")]
    record_type: &'static str,
    #[serde(rename = "committerDid")]
    committer_did: String,
    meta: Option<Meta>,
    #[serde(rename = "newSha")]
    new_sha: String,
    #[serde(rename = "oldSha")]
    old_sha: String,
    #[serde(rename = "ownerDid")]
    owner_did: String,
    #[serde(rename = "pushOptions", skip_serializing_if = "Vec::is_empty")]
    push_options: Vec<String>,
    #[serde(rename = "ref")]
    ref_name: String,
    repo: String,
}

#[derive(Debug, Clone)]
pub struct RefChange {
    pub name: String,
    pub old: String,
    pub new: String,
}

fn is_zero(sha: &str) -> bool {
    sha.bytes().all(|byte| byte == b'0')
}

async fn meta_of(knot: &Knot, hosted: &Hosted, change: &RefChange) -> Option<Meta> {
    if is_zero(&change.new) {
        return None;
    }
    let repo = knot.open_hosted(hosted).await.ok()?;
    let new = Oid::from_hex(&change.new).ok()?;
    let commits = match Oid::from_hex(&change.old).ok().filter(|_| !is_zero(&change.old)) {
        Some(old) => repo
            .commits_between(CommitRange { base: old, head: new }, LogLimit::new(MAX_COUNTED_COMMITS))
            .await
            .ok()?,
        None => repo
            .log_window(new, knot_gitcore::LogSkip::new(0), LogLimit::new(MAX_COUNTED_COMMITS))
            .await
            .ok()?
            .0
            .into_iter()
            .map(|commit| commit.id)
            .collect(),
    };
    let mut by_email: BTreeMap<String, i64> = BTreeMap::new();
    for oid in commits {
        if let Ok(commit) = repo.find_commit(oid).await {
            *by_email.entry(commit.committer.email.to_string()).or_default() += 1;
        }
    }
    Some(Meta {
        commit_count: CommitCount {
            by_email: by_email
                .into_iter()
                .map(|(email, count)| EmailCount { count, email })
                .collect(),
        },
        is_default_ref: repo
            .default_branch()
            .is_some_and(|name| name.as_str() == change.name),
        lang_breakdown: LangBreakdown { inputs: Vec::new() },
    })
}

pub async fn emit_ref_updates(
    knot: &Knot,
    hosted: &Hosted,
    committer: Option<&str>,
    changes: &[RefChange],
) -> Result<(), KnotError> {
    for change in changes {
        let update = RefUpdate {
            record_type: "",
            committer_did: committer.unwrap_or(&hosted.owner).to_string(),
            meta: meta_of(knot, hosted, change).await,
            new_sha: change.new.clone(),
            old_sha: change.old.clone(),
            owner_did: hosted.owner.clone(),
            push_options: Vec::new(),
            ref_name: change.name.clone(),
            repo: hosted.did.clone(),
        };
        let event = serde_json::to_value(&update).map_err(|error| KnotError::internal(error.to_string()))?;
        let dedup = format!("{}|{}|{}|{}", hosted.did, change.name, change.old, change.new);
        knot.append_event(REF_UPDATE_NSID, event, Some(dedup)).await?;
    }
    Ok(())
}
