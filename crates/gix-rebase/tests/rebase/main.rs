//! Everything here is held against the real `git` binary: `tests/fixtures/rebase-baseline.sh` builds
//! a repository per case and records what `git rebase` made of it, and the tests replay the same
//! input through [`gix_rebase::replay`] and compare.
use std::path::{Path, PathBuf};

use gix_hash::ObjectId;
use gix_rebase::replay::{self, Outcome};

mod baseline;

/// What every test returns, mirroring how the `gix` crates do it.
pub type Result = std::result::Result<(), Box<dyn std::error::Error>>;

/// The committer that `git rebase` was run with in the fixture. It has to match to the second, or
/// the replayed commits cannot be byte-identical to git's.
///
/// Keep in sync with `REBASE_DATE` in `tests/fixtures/rebase-baseline.sh`.
const REBASE_COMMITTER_SECONDS: i64 = 1_700_009_999;

pub fn rebase_committer() -> gix_actor::Signature {
    gix_actor::Signature {
        name: "committer".into(),
        email: "committer@example.com".into(),
        time: gix::date::Time {
            seconds: REBASE_COMMITTER_SECONDS,
            offset: 0,
        },
    }
}

/// Run the fixture script once per test binary and hand out the directory it produced.
pub fn fixture() -> &'static Path {
    static FIXTURE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    FIXTURE.get_or_init(|| {
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rebase-baseline.sh");
        // Not a tempdir: keeping it around makes a failure inspectable with plain `git`.
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("rebase-baseline");
        if root.exists() {
            std::fs::remove_dir_all(&root).expect("fixture directory can be removed");
        }
        std::fs::create_dir_all(&root).expect("fixture directory can be created");
        let status = std::process::Command::new("bash")
            .arg(&script)
            .current_dir(&root)
            .status()
            .expect("`bash` is available to run the fixture");
        assert!(status.success(), "fixture script failed: {script:?}");
        root
    })
}

pub struct Case {
    pub repo: gix::Repository,
    pub onto: ObjectId,
    pub source: ObjectId,
}

impl Case {
    pub fn open(name: &str) -> Self {
        let repo = gix::open(fixture().join(name)).expect("fixture repository opens");
        let onto = single_ref(&repo, "onto");
        let source = single_ref(&repo, "source");
        Case { repo, onto, source }
    }

    /// The commits `git rebase` would have put on its todo-list: everything in `onto..source` that
    /// isn't a merge, oldest first.
    pub fn picks(&self) -> Vec<ObjectId> {
        let mut picks: Vec<_> = self
            .repo
            .rev_walk([self.source])
            .with_hidden([self.onto])
            .all()
            .expect("revwalk starts")
            .map(|info| info.expect("commit is present"))
            .filter(|info| info.parent_ids.len() < 2)
            .map(|info| info.id)
            .collect();
        picks.reverse();
        picks
    }

    /// The commits `git rebase` actually produced, oldest first. Empty if the case conflicted.
    pub fn expected(&self) -> Vec<ObjectId> {
        let Ok(expected) = self.repo.rev_parse_single("expected") else {
            return Vec::new();
        };
        let mut ids: Vec<_> = self
            .repo
            .rev_walk([expected.detach()])
            .with_hidden([self.onto])
            .all()
            .expect("revwalk starts")
            .map(|info| info.expect("commit is present").id)
            .collect();
        ids.reverse();
        ids
    }

    pub fn replay(&self, options: replay::Options) -> std::result::Result<Outcome, replay::Error> {
        self.replay_onto(self.onto, &self.picks(), options)
    }

    pub fn replay_onto(
        &self,
        onto: ObjectId,
        picks: &[ObjectId],
        options: replay::Options,
    ) -> std::result::Result<Outcome, replay::Error> {
        let mut diff_state = gix_diff::tree::State::default();
        let mut diff_resource_cache = self
            .repo
            .diff_resource_cache_for_tree_diff()
            .expect("diff cache can be created");
        let mut blob_merge = self
            .repo
            .merge_resource_cache(Default::default())
            .expect("merge cache can be created");
        gix_rebase::replay(
            &onto,
            picks,
            &rebase_committer(),
            Default::default(),
            &self.repo,
            &mut diff_state,
            &mut diff_resource_cache,
            &mut blob_merge,
            options,
            None,
        )
    }

    /// The options to use to match `git rebase`'s defaults, taken from the repository's own config.
    pub fn git_default_options(&self) -> replay::Options {
        replay::Options {
            tree_merge: self
                .repo
                .tree_merge_options()
                .expect("merge options can be read from config")
                .into(),
            ..Default::default()
        }
    }

    pub fn commit(&self, id: ObjectId) -> gix_object::Commit {
        self.repo
            .find_object(id)
            .expect("object is present")
            .into_commit()
            .decode()
            .expect("commit decodes")
            .to_owned()
            .expect("commit can be owned")
    }

    pub fn header(&self, id: ObjectId, name: &str) -> Option<String> {
        self.commit(id)
            .extra_headers
            .into_iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.to_string())
    }
}

fn single_ref(repo: &gix::Repository, name: &str) -> ObjectId {
    repo.rev_parse_single(name)
        .unwrap_or_else(|err| panic!("fixture has a `{name}` ref: {err}"))
        .detach()
}

pub fn complete(outcome: Outcome) -> replay::Complete {
    match outcome {
        Outcome::Complete(complete) => complete,
        Outcome::Conflict(conflict) => {
            panic!(
                "expected the replay to complete, but it conflicted at {}",
                conflict.at
            )
        }
    }
}

pub fn conflict(outcome: Outcome) -> replay::Conflict {
    match outcome {
        Outcome::Conflict(conflict) => conflict,
        Outcome::Complete(complete) => {
            panic!(
                "expected a conflict, but the replay completed at {}",
                complete.tip
            )
        }
    }
}
