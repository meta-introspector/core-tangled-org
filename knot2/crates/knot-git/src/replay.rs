use std::collections::{HashMap, VecDeque};

use knot_types::{Oid, RepoPath};

use crate::error::GitError;
use crate::objects::{CommitRange, FileChange, Identity};
use crate::patch_apply::{NewCommit, StagedAction, StagedChange};
use crate::repo::Repo;

#[derive(Debug, thiserror::Error)]
pub enum ReplayError {
    #[error("the commit history has a cycle the replay can't order")]
    Cycle,
    #[error("{path} changed on the target branch too")]
    Conflict { path: RepoPath },
    #[error("{path} went missing from its own commit between two reads")]
    Vanished { path: RepoPath },
    #[error(transparent)]
    Git(#[from] GitError),
}

pub fn onto(
    repo: &Repo,
    tip: Oid,
    range: CommitRange,
    committer: &Identity,
) -> Result<Oid, ReplayError> {
    let walked = repo.compare(range)?.commits;
    let ordered = order(repo, &walked)?;
    ordered
        .into_iter()
        .try_fold((tip, tip), |(parent, running), oid| {
            let commit = repo.find_commit(oid)?;
            let against = commit.parents.first().copied().unwrap_or(range.base);
            let staged = restage(repo, running, against, oid)?;
            if staged.is_empty() {
                return Ok((parent, running));
            }
            let tree = repo.find_commit(running)?.tree;
            let next_tree = repo.write_staged_tree(tree, &staged)?;
            let written = repo.write_commit(&NewCommit {
                tree: next_tree,
                parents: vec![parent],
                author: commit.author.clone(),
                committer: committer.clone(),
                message: commit.message.clone(),
                extra_headers: Vec::new(),
            })?;
            Ok((written, written))
        })
        .map(|(tip, _)| tip)
}

fn order(repo: &Repo, walked: &[Oid]) -> Result<Vec<Oid>, ReplayError> {
    let inside: HashMap<Oid, usize> = walked
        .iter()
        .enumerate()
        .map(|(at, oid)| (*oid, at))
        .collect();
    let parents: Vec<Vec<usize>> = walked
        .iter()
        .map(|oid| {
            repo.find_commit(*oid)
                .map(|commit| {
                    commit
                        .parents
                        .iter()
                        .filter_map(|parent| inside.get(parent).copied())
                        .collect()
                })
                .map_err(ReplayError::from)
        })
        .collect::<Result<Vec<_>, ReplayError>>()?;
    let mut waits: Vec<usize> = parents.iter().map(Vec::len).collect();
    let mut unlocks: Vec<Vec<usize>> = vec![Vec::new(); walked.len()];
    parents
        .iter()
        .enumerate()
        .for_each(|(at, of)| of.iter().for_each(|parent| unlocks[*parent].push(at)));
    let mut ready: VecDeque<usize> = waits
        .iter()
        .enumerate()
        .filter_map(|(at, waits)| (*waits == 0).then_some(at))
        .collect();
    let mut ordered = Vec::with_capacity(walked.len());
    while let Some(at) = ready.pop_front() {
        ordered.push(walked[at]);
        unlocks[at].iter().for_each(|child| {
            waits[*child] -= 1;
            if waits[*child] == 0 {
                ready.push_back(*child);
            }
        });
    }
    if ordered.len() == walked.len() {
        Ok(ordered)
    } else {
        Err(ReplayError::Cycle)
    }
}

fn restage(
    repo: &Repo,
    running: Oid,
    against: Oid,
    commit: Oid,
) -> Result<Vec<StagedChange>, ReplayError> {
    let changes = repo.compare(CommitRange {
        base: against,
        head: commit,
    })?;
    let intents = changes.changes.into_iter().flat_map(|change| match change {
        FileChange::Added { path, oid } => vec![(path, None, Some(oid))],
        FileChange::Deleted { path, oid } => vec![(path, Some(oid), None)],
        FileChange::Modified { path, old, new } => vec![(path, Some(old), Some(new))],
        FileChange::Renamed { from, to, old, new } => {
            vec![(from, Some(old), None), (to, None, Some(new))]
        }
    });
    intents
        .map(|(path, old, new)| {
            let current = repo
                .entry_at(running, &path)
                .map_err(ReplayError::from)?
                .map(|entry| entry.oid);
            let staged = match current {
                current if current == new => None,
                current if current == old => Some(match new {
                    Some(oid) => {
                        let kind = repo
                            .entry_at(commit, &path)?
                            .ok_or_else(|| ReplayError::Vanished { path: path.clone() })?
                            .kind;
                        StagedChange {
                            action: StagedAction::PutBlob { oid, kind },
                            path,
                        }
                    }
                    None => StagedChange {
                        path,
                        action: StagedAction::Remove,
                    },
                }),
                _ => {
                    return Err(ReplayError::Conflict { path });
                }
            };
            Ok(staged)
        })
        .collect::<Result<Vec<Option<StagedChange>>, ReplayError>>()
        .map(|staged| {
            // removals first, so a folder that became a file is emptied before the file lands on it
            let (mut removals, puts): (Vec<_>, Vec<_>) = staged
                .into_iter()
                .flatten()
                .partition(|change| matches!(change.action, StagedAction::Remove));
            removals.extend(puts);
            removals
        })
}
