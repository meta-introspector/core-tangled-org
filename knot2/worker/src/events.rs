// sh.tangled.git.refUpdate on /events, built with knot-events' own types and
// the meta knot-postreceive computes after a push

use std::collections::BTreeMap;

use knot_events::{CommitCount, EmailCommitCount, GitRefUpdate, LanguageSize, Publish, RefUpdateMeta};
use knot_gitcore::PatchRange;
use knot_types::{
    AccountDid, BranchName, ChangedFiles, Email, Oid, OwnerDid, PushOptions, RefName,
    RefTransition, RepoDid,
};

use crate::clock::Deadline;
use crate::error::KnotError;
use crate::knot::{Knot, KnotRepo};
use crate::state::Hosted;

const LANGUAGES_BUDGET_MS: u64 = 10_000;

#[derive(Debug, Clone)]
pub struct RefChange {
    pub name: String,
    pub old: String,
    pub new: String,
}

fn oid_of(hex: &str) -> Option<Oid> {
    match hex.bytes().all(|byte| byte == b'0') {
        true => None,
        false => Oid::from_hex(hex).ok(),
    }
}

fn transition_of(old: Option<Oid>, new: Option<Oid>) -> Option<RefTransition> {
    match (old, new) {
        (None, Some(new)) => Some(RefTransition::Create { new }),
        (Some(old), Some(new)) => Some(RefTransition::Advance { old, new }),
        (Some(old), None) => Some(RefTransition::Delete { old }),
        (None, None) => None,
    }
}

fn branch_short(name: &RefName) -> Option<BranchName> {
    name.as_str()
        .strip_prefix("refs/heads/")
        .and_then(|short| BranchName::new(short).ok())
}

fn is_default_branch(repo: &KnotRepo, name: &RefName) -> bool {
    match (branch_short(name), repo.default_branch()) {
        (Some(short), Some(default)) => branch_short(&default) == Some(short),
        _ => false,
    }
}

async fn commit_counts(repo: &KnotRepo, name: &RefName, old: Option<Oid>, new: Oid) -> Vec<EmailCommitCount> {
    let Ok(tip) = repo.peel_to_commit(new).await else {
        return Vec::new();
    };
    let haves = match old {
        Some(old) => match repo.peel_to_commit(old).await {
            Ok(base) => vec![base],
            Err(_) => return Vec::new(),
        },
        None => {
            let mut tips = Vec::new();
            for (other, target) in repo.references() {
                if other.as_str() != name.as_str() && other.as_str().starts_with("refs/heads/")
                    && let Ok(peeled) = repo.peel_to_commit(*target).await
                {
                    tips.push(peeled);
                }
            }
            tips
        }
    };
    let Ok(walked) = repo.walk_hiding(tip, &haves).await else {
        return Vec::new();
    };
    let mut tallies = BTreeMap::<Email, CommitCount>::new();
    for oid in walked {
        if let Ok(commit) = repo.find_commit(oid).await {
            let slot = tallies.entry(commit.author.email).or_default();
            *slot = slot.succ();
        }
    }
    tallies
        .into_iter()
        .map(|(email, count)| EmailCommitCount::new(email, count))
        .collect()
}

async fn ref_update_meta(repo: &KnotRepo, name: &RefName, old: Option<Oid>, new: Oid) -> RefUpdateMeta {
    let is_default_ref = is_default_branch(repo, name);
    let by_email = commit_counts(repo, name, old, new).await;
    let languages = match is_default_ref {
        true => match repo
            .languages(new, Deadline::after_millis(LANGUAGES_BUDGET_MS))
            .await
        {
            Ok(sizes) => sizes
                .into_iter()
                .filter(|(_, size)| size.get() > 0)
                .map(|(name, size)| LanguageSize::new(name, size))
                .collect(),
            Err(_) => Vec::new(),
        },
        false => Vec::new(),
    };
    RefUpdateMeta::new(is_default_ref, by_email, languages)
}

pub async fn emit_ref_updates(
    knot: &Knot,
    hosted: &Hosted,
    committer: Option<&str>,
    changes: &[RefChange],
) -> Result<(), KnotError> {
    let repo = knot.open_hosted(hosted).await?;
    let repo_did = RepoDid::new(hosted.did.clone()).map_err(|error| KnotError::internal(error.to_string()))?;
    let owner = OwnerDid::new(hosted.owner.clone()).ok();
    let committer = AccountDid::new(committer.unwrap_or(&hosted.owner).to_string())
        .map_err(|error| KnotError::internal(error.to_string()))?;
    for change in changes {
        let Ok(name) = RefName::new(change.name.clone()) else {
            continue;
        };
        let (old, new) = (oid_of(&change.old), oid_of(&change.new));
        let Some(transition) = transition_of(old, new) else {
            continue;
        };
        let changed = match new {
            Some(new) => repo
                .changed_paths(PatchRange { base: old, head: new })
                .await
                .unwrap_or_else(|_| ChangedFiles::unknown()),
            None => ChangedFiles::none(),
        };
        let event = GitRefUpdate::new(repo_did.clone(), owner.clone(), committer.clone())
            .on_ref(name.clone(), transition, repo.object_format())
            .with_push_options(&PushOptions::default())
            .with_changed_files(changed);
        let event = match new {
            Some(new) => event.with_meta(ref_update_meta(&repo, &name, old, new).await),
            None => event,
        };
        let payload = serde_json::to_value(&event).map_err(|error| KnotError::internal(error.to_string()))?;
        let dedup = format!("{}|{}|{}|{}", hosted.did, change.name, change.old, change.new);
        knot.append_event(GitRefUpdate::NSID, payload, Some(dedup)).await?;
    }
    Ok(())
}
