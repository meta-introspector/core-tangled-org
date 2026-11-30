//! Extended [`gix::Repository`].

use std::collections::{HashMap, HashSet};

#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    /// Not a failure so much as an answer: these paths couldn't be reconciled, and nothing
    /// reachable was written.
    #[error("the merge conflicted in {}", .0.join(", "))]
    Conflicts(Vec<String>),
    #[error("could not walk the commits to replay")]
    Walk(gix_error::Error),
    #[error("could not read a commit to replay")]
    ReadCommit(gix_error::Error),
    #[error("could not set up the blob merge")]
    BlobMerge(gix_error::Error),
    #[error("could not set up the tree diff")]
    TreeDiff(gix_error::Error),
    #[error("could not replay the commits")]
    Replay(#[from] gix_rebase::replay::Error),
    #[error("could not merge the commits")]
    MergeCommits(gix_error::Error),
    #[error("could not write the merged tree")]
    WriteTree(gix_error::Error),
    #[error("could not write the merge commit")]
    WriteCommit(gix_error::Error),
    #[error("could not sign the merge commit")]
    Sign(#[source] gix_rebase::replay::SignError),
}

pub fn sign_commit(
    commit: &mut gix::objs::Commit,
    key: &ssh_key::PrivateKey,
) -> Result<(), gix_rebase::replay::SignError> {
    let header = match commit.tree.kind() {
        gix::hash::Kind::Sha1 => "gpgsig",
        gix::hash::Kind::Sha256 => "gpgsig-sha256",
        kind => return Err(format!("no signature header for {kind} commits").into()),
    };
    let mut payload = Vec::new();
    gix::objs::WriteTo::write_to(&*commit, &mut payload)?;
    let signature = key
        .sign("git", ssh_key::HashAlg::Sha512, &payload)?
        .to_pem(ssh_key::LineEnding::LF)?;
    commit
        .extra_headers
        .push((header.into(), signature.trim_end().into()));
    Ok(())
}

pub struct CommitTemplate {
    pub author: gix::actor::Signature,
    pub committer: gix::actor::Signature,
    pub message: gix::bstr::BString,
}

pub trait RepositoryExt {
    fn merge(
        &self,
        source: gix::ObjectId,
        target: gix::ObjectId,
        template: CommitTemplate,
        signing_key: Option<&ssh_key::PrivateKey>,
    ) -> Result<gix::ObjectId, MergeError>;

    /// Replay `source` and the ancestors of it that `onto` doesn't already have on top of `onto`.
    fn rebase(
        &self,
        source: gix::ObjectId,
        onto: gix::ObjectId,
        committer: gix::actor::Signature,
        signing_key: Option<&ssh_key::PrivateKey>,
    ) -> Result<gix::ObjectId, MergeError>;

    fn squash(
        &self,
        source: gix::ObjectId,
        target: gix::ObjectId,
        template: CommitTemplate,
        signing_key: Option<&ssh_key::PrivateKey>,
    ) -> Result<gix::ObjectId, MergeError>;
}

impl RepositoryExt for gix::Repository {
    fn merge(
        &self,
        source: gix::ObjectId,
        target: gix::ObjectId,
        template: CommitTemplate,
        signing_key: Option<&ssh_key::PrivateKey>,
    ) -> Result<gix::ObjectId, MergeError> {
        let tree = merge_tree(self, source, target)?;
        let CommitTemplate {
            author,
            committer,
            message,
        } = template;
        let mut commit = gix::objs::Commit {
            tree,
            parents: [target, source][..].into(),
            author,
            committer,
            encoding: None,
            message,
            extra_headers: Vec::new(),
        };
        if let Some(key) = signing_key {
            sign_commit(&mut commit, key).map_err(MergeError::Sign)?;
        }
        Ok(self
            .write_object(&commit)
            .map_err(MergeError::WriteCommit)?
            .detach())
    }

    fn rebase(
        &self,
        source: gix::ObjectId,
        onto: gix::ObjectId,
        committer: gix::actor::Signature,
        signing_key: Option<&ssh_key::PrivateKey>,
    ) -> Result<gix::ObjectId, MergeError> {
        let picks = replay_list(self, source, onto)?;

        let options: gix_rebase::replay::Options = Default::default();
        let treat_as_unresolved = options.treat_as_unresolved;

        let mut blob_merge = self
            .merge_resource_cache(Default::default())
            .map_err(MergeError::BlobMerge)?;
        let mut diff_cache = self
            .diff_resource_cache_for_tree_diff()
            .map_err(MergeError::TreeDiff)?;
        let mut diff_state = gix::diff::tree::State::default();

        let outcome = gix_rebase::replay(
            &onto,
            &picks,
            &committer,
            Default::default(),
            self,
            &mut diff_state,
            &mut diff_cache,
            &mut blob_merge,
            options,
            signing_key
                .map(|key| move |commit: &mut gix::objs::Commit| sign_commit(commit, key))
                .as_ref()
                .map(|sign| sign as _),
        )?;

        match outcome {
            gix_rebase::replay::Outcome::Complete(done) => Ok(done.tip),
            gix_rebase::replay::Outcome::Conflict(conflict) => Err(MergeError::Conflicts(
                conflict
                    .unresolved_paths(treat_as_unresolved)
                    .map(|path| path.to_string())
                    .collect(),
            )),
        }
    }

    fn squash(
        &self,
        source: gix::ObjectId,
        target: gix::ObjectId,
        template: CommitTemplate,
        signing_key: Option<&ssh_key::PrivateKey>,
    ) -> Result<gix::ObjectId, MergeError> {
        let tree = merge_tree(self, source, target)?;
        let CommitTemplate {
            author,
            committer,
            message,
        } = template;
        let mut commit = gix::objs::Commit {
            tree,
            parents: [target][..].into(),
            author,
            committer,
            encoding: None,
            message,
            extra_headers: Vec::new(),
        };
        if let Some(key) = signing_key {
            sign_commit(&mut commit, key).map_err(MergeError::Sign)?;
        }
        Ok(self
            .write_object(&commit)
            .map_err(MergeError::WriteCommit)?
            .detach())
    }
}

fn merge_tree(
    repo: &gix::Repository,
    source: gix::ObjectId,
    target: gix::ObjectId,
) -> Result<gix::ObjectId, MergeError> {
    let treat_as_unresolved = gix::merge::tree::TreatAsUnresolved::git();
    let options: gix::merge::commit::Options = gix::merge::tree::Options::default()
        .with_fail_on_conflict(Some(treat_as_unresolved))
        .into();
    let mut outcome = repo
        .merge_commits(target, source, Default::default(), options)
        .map_err(MergeError::MergeCommits)?;
    let unresolved: Vec<_> = outcome
        .tree_merge
        .conflicts
        .iter()
        .filter(|conflict| conflict.is_unresolved(treat_as_unresolved))
        .map(|conflict| conflict.changes_in_resolution().1.location().to_string())
        .collect();
    if !unresolved.is_empty() {
        return Err(MergeError::Conflicts(unresolved));
    }
    Ok(outcome
        .tree_merge
        .tree
        .write()
        .map_err(MergeError::WriteTree)?
        .detach())
}

/// The commits [`RepositoryExt::rebase`] replays, oldest first: everything reachable from `source`
/// that `onto` doesn't have, without the merge commits — the set `git rebase` puts on its todo list.
fn replay_list(
    repo: &gix::Repository,
    source: gix::ObjectId,
    onto: gix::ObjectId,
) -> Result<Vec<gix::ObjectId>, MergeError> {
    let mut parents_of = HashMap::new();
    for info in repo
        .rev_walk([source])
        .with_hidden([onto])
        .all()
        .map_err(MergeError::Walk)?
    {
        let info = info.map_err(MergeError::ReadCommit)?;
        parents_of.insert(info.id, info.parent_ids);
    }

    // `rev_walk` offers no topological sorting through the gix façade, and replaying a commit
    // before its own parent would rebase it onto the wrong tree, so lay the picks out with an
    // explicit post-order walk. Iterative, because a branch can be far deeper than the stack.
    let mut order = Vec::with_capacity(parents_of.len());
    let mut seen = HashSet::new();
    let mut stack = vec![(source, false)];
    while let Some((id, parents_done)) = stack.pop() {
        let Some(parents) = parents_of.get(&id) else {
            continue;
        };
        if parents_done {
            // Merge commits are left out, exactly as `git rebase` does without
            // `--rebase-merges`; the commits they brought in are replayed on their own.
            if parents.len() < 2 {
                order.push(id);
            }
            continue;
        }
        if !seen.insert(id) {
            continue;
        }
        stack.push((id, true));
        stack.extend(parents.iter().map(|parent| (*parent, false)));
    }
    Ok(order)
}
