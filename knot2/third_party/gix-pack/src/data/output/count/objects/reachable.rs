use std::sync::atomic::{AtomicBool, Ordering};

use gix_hash::{ObjectId, oid};
use gix_hashtable::HashSet;
use gix_object::{CommitRefIter, Kind, TagRefIter, TreeRefIter, bstr::BStr, tree::EntryRef};
use gix_traverse::tree::{Visit, breadthfirst, visit::Action};

use crate::{
    FindExt,
    data::output::{self, count::PackLocation},
};

/// The error returned by [`reachable()`].
#[derive(Debug, thiserror::Error)]
#[allow(missing_docs)]
pub enum Error {
    #[error(transparent)]
    FindExisting(#[from] gix_error::Error),
    #[error("want {id} could not be peeled to a commit")]
    UnpeelableWant { id: ObjectId },
    #[error(transparent)]
    Walk(gix_error::Error),
    #[error(transparent)]
    TreeTraverse(gix_error::Error),
    #[error("Operation interrupted")]
    Interrupted,
}

/// Statistics of a [`reachable()`] run.
#[derive(Default, PartialEq, Eq, Debug, Hash, Ord, PartialOrd, Clone, Copy)]
pub struct Outcome {
    /// Commits reachable from the wants but not the haves.
    pub commits: usize,
    /// Commits the receiver has that the new ones have as parents.
    pub boundary: usize,
    /// The amount of counts returned.
    pub objects: usize,
    /// Haves that are missing from `db` or don't peel to a commit, and were ignored.
    pub ignored_haves: usize,
}

/// Count the objects reachable from `wants` that a receiver holding `haves` lacks.
pub fn reachable<Find>(
    db: Find,
    wants: impl IntoIterator<Item = ObjectId>,
    haves: impl IntoIterator<Item = ObjectId>,
    progress: &dyn gix_utils::progress::Count,
    should_interrupt: &AtomicBool,
) -> Result<(Vec<output::Count>, Outcome), Error>
where
    Find: crate::Find + gix_object::Find,
{
    let progress = progress.counter();
    let mut outcome = Outcome::default();
    let mut buf = Vec::new();
    let mut out = Vec::new();

    let mut want_commits = Vec::new();
    for id in wants {
        want_commits.push(
            peel_to_commit(&db, id, &mut buf, Some(&mut out))
                .ok_or(Error::UnpeelableWant { id })?,
        );
    }
    let mut have_commits = Vec::new();
    for id in haves {
        match peel_to_commit(&db, id, &mut buf, None) {
            Some(id) => have_commits.push(id),
            None => outcome.ignored_haves += 1,
        }
    }

    let mut commits = Vec::new();
    let mut parents = Vec::new();
    let walker = gix_traverse::commit::Simple::new(want_commits, &db)
        .hide(have_commits)
        .map_err(Error::Walk)?;
    for info in walker {
        let info = info.map_err(Error::Walk)?;
        parents.extend(info.parent_ids);
        commits.push(info.id);
    }
    outcome.commits = commits.len();

    let mut seen: HashSet<ObjectId> = commits.iter().copied().collect();
    seen.extend(out.iter().copied());
    let mut state = breadthfirst::State::default();
    for parent in parents {
        if seen.insert(parent) {
            outcome.boundary += 1;
            add_tree(
                &db,
                &parent,
                &mut state,
                &mut buf,
                &mut Collect {
                    seen: &mut seen,
                    out: None,
                },
            )?;
        }
    }
    for commit in commits {
        if should_interrupt.load(Ordering::Relaxed) {
            return Err(Error::Interrupted);
        }
        out.push(commit);
        let before = out.len();
        add_tree(
            &db,
            &commit,
            &mut state,
            &mut buf,
            &mut Collect {
                seen: &mut seen,
                out: Some(&mut out),
            },
        )?;
        progress.fetch_add(1 + out.len() - before, Ordering::Relaxed);
    }

    outcome.objects = out.len();
    let counts = out
        .into_iter()
        .map(|id| output::Count {
            id,
            entry_pack_location: PackLocation::NotLookedUp,
        })
        .collect();
    Ok((counts, outcome))
}

fn peel_to_commit(
    db: &impl crate::Find,
    mut id: ObjectId,
    buf: &mut Vec<u8>,
    mut tags: Option<&mut Vec<ObjectId>>,
) -> Option<ObjectId> {
    loop {
        let (obj, _) = db.try_find(&id, buf).ok()??;
        match obj.kind {
            Kind::Commit => return Some(id),
            Kind::Tag => {
                if let Some(tags) = tags.as_deref_mut() {
                    tags.push(id);
                }
                id = TagRefIter::from_bytes(obj.data, obj.object_hash)
                    .target_id()
                    .expect("every tag has a target");
            }
            _ => return None,
        }
    }
}

fn add_tree<Find>(
    db: &Find,
    commit: &oid,
    state: &mut breadthfirst::State,
    buf: &mut Vec<u8>,
    collect: &mut Collect<'_>,
) -> Result<(), Error>
where
    Find: crate::Find + gix_object::Find,
{
    let (obj, _) = db.find(commit, buf)?;
    let tree = CommitRefIter::from_bytes(obj.data, obj.object_hash)
        .tree_id()
        .expect("every commit has a tree");
    if !collect.add(&tree) {
        return Ok(());
    }
    let (obj, _) = db.find(&tree, buf)?;
    breadthfirst(
        TreeRefIter::from_bytes(obj.data, obj.object_hash),
        state,
        db,
        collect,
    )
    .map_err(Error::TreeTraverse)?;
    Ok(())
}

struct Collect<'a> {
    seen: &'a mut HashSet<ObjectId>,
    out: Option<&'a mut Vec<ObjectId>>,
}

impl Collect<'_> {
    fn add(&mut self, id: &oid) -> bool {
        let new = self.seen.insert(id.to_owned());
        if let (true, Some(out)) = (new, self.out.as_deref_mut()) {
            out.push(id.to_owned());
        }
        new
    }
}

impl Visit for Collect<'_> {
    fn pop_back_tracked_path_and_set_current(&mut self) {}

    fn pop_front_tracked_path_and_set_current(&mut self) {}

    fn push_back_tracked_path_component(&mut self, _component: &BStr) {}

    fn push_path_component(&mut self, _component: &BStr) {}

    fn pop_path_component(&mut self) {}

    fn visit_tree(&mut self, entry: &EntryRef<'_>) -> Action {
        std::ops::ControlFlow::Continue(self.add(entry.oid))
    }

    fn visit_nontree(&mut self, entry: &EntryRef<'_>) -> Action {
        if !entry.mode.is_commit() {
            self.add(entry.oid);
        }
        std::ops::ControlFlow::Continue(true)
    }
}
