use gix_hash::ObjectId;

/// What to do with a commit that changes nothing once it has been replayed.
/// [conflict](Outcome::Conflict).
#[derive(Default, Debug, Copy, Clone, Eq, PartialEq)]
pub enum EmptyBehavior {
    /// Keep every commit, even one that changes nothing once replayed.
    ///
    /// `git rebase --keep-empty --empty=keep`.
    Keep,
    /// Drop commits that were already empty relative to their own parent, but keep ones that only
    /// became empty by being replayed.
    ///
    /// `git rebase --no-keep-empty --empty=keep`. This is the one case jj cannot express.
    AbandonWasEmpty,
    /// Drop commits that had changes of their own but lost them by being replayed, and keep ones that
    /// were empty to begin with — making one of those took `git commit --allow-empty`, so it was
    /// deliberate.
    ///
    /// `git rebase --keep-empty --empty=drop`, which is `git rebase`'s default, and ours.
    #[default]
    AbandonNewlyEmpty,
    /// Drop every commit that changes nothing once replayed, however it came to be that way.
    ///
    /// `git rebase --no-keep-empty --empty=drop`.
    AbandonAllEmpty,
}

/// Options for use in [`replay()`](crate::replay()).
#[derive(Debug, Clone)]
pub struct Options {
    /// The options to use for each individual tree-merge.
    ///
    /// Note that [`fail_on_conflict`](gix_merge::tree::Options::fail_on_conflict) is always
    /// overridden with [`Self::treat_as_unresolved`], as there is no point in merging the rest of a
    /// tree that is about to be thrown away.
    ///
    /// Keep [`rewrites`](gix_merge::tree::Options::rewrites) enabled to match `git rebase`, whose
    /// merge backend performs rename and directory-rename detection.
    pub tree_merge: gix_merge::tree::Options,
    /// Which conflicts are bad enough to stop the replay.
    ///
    /// [`TreatAsUnresolved::git()`](gix_merge::tree::TreatAsUnresolved::git()) matches what `git`
    /// itself would refuse to commit.
    pub treat_as_unresolved: gix_merge::tree::TreatAsUnresolved,
    /// What to do with a commit whose replay changes nothing.
    pub empty: EmptyBehavior,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            tree_merge: gix_merge::tree::Options::default(),
            treat_as_unresolved: gix_merge::tree::TreatAsUnresolved::git(),
            empty: EmptyBehavior::default(),
        }
    }
}

/// What happened to a single commit that was handed to [`replay()`](crate::replay()).
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Pick {
    /// The commit was replayed as a new commit with the given id.
    Rewritten(ObjectId),
    /// The commit was dropped, as replaying it wouldn't have changed anything.
    Dropped,
}

/// The result of replaying every commit without hitting a conflict.
#[derive(Debug, Clone)]
pub struct Complete {
    /// The id of the last commit that was written, or the `onto` commit if every commit was dropped.
    pub tip: ObjectId,
    /// One entry per input commit, in input order.
    pub picks: Vec<Pick>,
}

impl Complete {
    /// Return the ids of all commits that were actually written, oldest first.
    pub fn rewritten(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.picks.iter().filter_map(|pick| match pick {
            Pick::Rewritten(id) => Some(*id),
            Pick::Dropped => None,
        })
    }

    /// Return the amount of commits that were dropped.
    pub fn dropped(&self) -> usize {
        self.picks
            .iter()
            .filter(|pick| **pick == Pick::Dropped)
            .count()
    }
}

/// The conflict that made a replay stop.
#[derive(Debug, Clone)]
pub struct Conflict {
    /// The commit that couldn't be replayed.
    pub at: ObjectId,
    /// The tip it was being replayed onto.
    pub onto: ObjectId,
    /// The commits that were written before the conflict was hit, oldest first.
    pub picks: Vec<Pick>,
    /// The conflicts that were encountered, including those that could be resolved automatically.
    pub conflicts: Vec<gix_merge::tree::Conflict>,
}

impl Conflict {
    /// Return the paths of all conflicts that `how` considers unresolved, in the order they were
    /// encountered.
    pub fn unresolved_paths(
        &self,
        how: gix_merge::tree::TreatAsUnresolved,
    ) -> impl Iterator<Item = &gix_object::bstr::BStr> + '_ {
        self.conflicts
            .iter()
            .filter(move |conflict| conflict.is_unresolved(how))
            .map(|conflict| conflict.changes_in_resolution().1.location())
    }
}

/// The outcome of [`replay()`](crate::replay()).
#[derive(Debug, Clone)]
pub enum Outcome {
    Complete(Complete),
    Conflict(Conflict),
}

/// The error returned by [`replay()`](crate::replay()).
#[derive(Debug, thiserror::Error)]
#[allow(missing_docs)]
pub enum Error {
    #[error("Could not find a commit to replay, the commit it is based on, or the tip")]
    FindCommit(#[from] gix_object::find::existing_object::Error),
    #[error("Could not decode a commit that is to be replayed")]
    DecodeCommit(#[from] gix_object::decode::Error),
    #[error(
        "Commit {id} has {parents} parents, but only commits with a single parent can be replayed"
    )]
    MergeCommit { id: ObjectId, parents: usize },
    #[error(transparent)]
    TreeMerge(#[from] Box<gix_merge::tree::Error>),
    #[error("Could not write the merged tree of a replayed commit into the object database: {0}")]
    WriteTree(gix_object::write::Error),
    #[error("Could not write a replayed commit into the object database: {0}")]
    WriteCommit(gix_object::write::Error),
    #[error("Could not sign a replayed commit: {0}")]
    Sign(SignError),
}

/// The error a signing callback handed to [`replay()`](crate::replay()) may return.
pub type SignError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Adds a signature header to a rewritten commit right before [`replay()`](crate::replay()) writes it.
pub type Sign<'a> = dyn Fn(&mut gix_object::Commit) -> Result<(), SignError> + 'a;

pub(super) mod function;
