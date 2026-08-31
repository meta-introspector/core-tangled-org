use std::path::PathBuf;
use std::time::{Duration, Instant};

use divan::Bencher;
use divan::counter::{BytesCount, ItemsCount};
use knot_git::{
    BlameHunk, EntryKind, GitError, Identity, NewCommit, Repo, StagedAction, StagedChange,
};
use knot_types::{AuthorName, Email, Oid, RepoPath, UnixSeconds};
use tempfile::TempDir;

#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

const FLAT_BYTES: &[usize] = &[64 * 1024, 256 * 1024, 1024 * 1024, 2 * 1024 * 1024];
const FLAT_LINES: &[usize] = &[10_000, 50_000, 100_000, 150_000];
const SHORT_LINES: &[usize] = &[100_000, 500_000, 1_000_000];
const FRAGMENTED_RUNS: &[usize] = &[10_000, 50_000, 100_000];
const HISTORY_DEPTHS: &[usize] = &[64, 256, 1024, 4096, 16_384];
const HISTORY_RUNS: &[usize] = &[64, 256, 1024, 4096];
const PACKED_HISTORY_RUNS: &[usize] = &[1024, 4096];
const BLAME_DEADLINE: Duration = Duration::from_millis(10);
const CONCURRENT_WORKERS: &[usize] = &[1, 2, 4, 8, 12];
const LARGE_ANCESTOR_BYTES: &[usize] = &[1024 * 1024, 4 * 1024 * 1024, 16 * 1024 * 1024];
const BLAME_OBJECT_BYTES: u64 = 1024 * 1024;
const INDEXED_LINE_BYTES: usize = 7;
const PATH: &str = "bench.txt";

fn main() {
    divan::main();
}

struct Fixture {
    _dir: TempDir,
    repo_path: PathBuf,
    tip: Oid,
    path: RepoPath,
}

impl Fixture {
    fn blame(&self) -> Vec<BlameHunk> {
        Repo::open(&self.repo_path)
            .expect("reopen fixture")
            .blame_file(self.tip, &self.path)
            .expect("blame fixture")
    }

    fn blame_bounded(
        &self,
        max_object_bytes: u64,
        duration: Duration,
    ) -> Result<Vec<BlameHunk>, GitError> {
        Repo::open(&self.repo_path)
            .expect("reopen fixture")
            .blame_file_bounded(
                self.tip,
                &self.path,
                max_object_bytes,
                Instant::now() + duration,
            )
    }

    fn blame_limited(&self, max_object_bytes: u64) -> Result<Vec<BlameHunk>, GitError> {
        self.blame_bounded(max_object_bytes, Duration::from_secs(60))
    }

    fn measure(&self, bencher: Bencher) {
        bencher.bench(|| self.blame());
    }

    fn assert_runs(&self, expected: usize) {
        assert_eq!(self.blame().len(), expected);
    }

    fn pack(&self) {
        let status = std::process::Command::new("git")
            .args([
                "-C",
                self.repo_path.to_str().expect("fixture path"),
                "gc",
                "--quiet",
            ])
            .status()
            .expect("run git gc");
        assert!(status.success(), "pack fixture");
    }
}

fn identity(revision: usize) -> Identity {
    Identity {
        name: AuthorName::new("nel"),
        email: Email::new("nel@oyster.cafe"),
        time: UnixSeconds::new(1_700_000_000 + revision as i64),
        offset_seconds: 0,
    }
}

fn append(
    repo: &Repo,
    tree: Oid,
    parent: Option<Oid>,
    revision: usize,
    content: Vec<u8>,
) -> (Oid, Oid) {
    let path = RepoPath::new(PATH).expect("fixture path");
    let tree = repo
        .write_staged_tree(
            tree,
            &[StagedChange {
                path,
                action: StagedAction::Put {
                    content,
                    kind: EntryKind::Blob,
                },
            }],
        )
        .expect("write fixture tree");
    let commit = repo
        .write_commit(&NewCommit {
            tree,
            parents: parent.into_iter().collect(),
            author: identity(revision),
            committer: identity(revision),
            message: format!("revision {revision}"),
            extra_headers: Vec::new(),
        })
        .expect("write fixture commit");
    (tree, commit)
}

fn fixture_from(contents: impl IntoIterator<Item = Vec<u8>>) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo_path = dir.path().join("repo.git");
    let repo = Repo::create(&repo_path).expect("create fixture");
    let initial = Oid::from(repo.git().empty_tree().id().detach());
    let (_, tip, _) = contents.into_iter().fold(
        (initial, None, 0_usize),
        |(tree, parent, revision), content| {
            let (tree, commit) = append(&repo, tree, parent, revision, content);
            (tree, Some(commit), revision + 1)
        },
    );
    Fixture {
        _dir: dir,
        repo_path,
        tip: tip.expect("at least one fixture revision"),
        path: RepoPath::new(PATH).expect("fixture path"),
    }
}

fn indexed_lines(lines: usize, changed: impl Fn(usize) -> bool) -> Vec<u8> {
    (0..lines)
        .flat_map(|index| {
            let marker = if changed(index) { 'b' } else { 'a' };
            format!("{marker}{index:05x}\n").into_bytes()
        })
        .collect()
}

#[divan::bench(args = FLAT_BYTES)]
fn flat_bytes(bencher: Bencher, bytes: usize) {
    let mut content = vec![b'x'; bytes];
    content[bytes - 1] = b'\n';
    let fixture = fixture_from([content]);
    fixture.assert_runs(1);
    fixture.measure(bencher.counter(BytesCount::new(bytes)));
}

#[divan::bench(args = FLAT_LINES)]
fn flat_lines(bencher: Bencher, lines: usize) {
    let fixture = fixture_from([indexed_lines(lines, |_| false)]);
    fixture.assert_runs(1);
    fixture.measure(bencher.counter(ItemsCount::new(lines)));
}

#[divan::bench(args = SHORT_LINES)]
fn short_lines(bencher: Bencher, lines: usize) {
    let fixture = fixture_from([vec![b'\n'; lines]]);
    fixture.assert_runs(1);
    fixture.measure(bencher.counter(ItemsCount::new(lines)));
}

#[divan::bench(args = FRAGMENTED_RUNS)]
fn fragmented_runs(bencher: Bencher, lines: usize) {
    let fixture = fixture_from([
        indexed_lines(lines, |_| false),
        indexed_lines(lines, |index| index % 2 == 0),
    ]);
    fixture.assert_runs(lines);
    fixture.measure(bencher.counter(ItemsCount::new(lines)));
}

fn large_ancestor_fixture(bytes: usize) -> Fixture {
    fixture_from([
        "x\n".repeat(bytes / 2).into_bytes(),
        b"x\nsentinel\n".to_vec(),
    ])
}

#[divan::bench(args = LARGE_ANCESTOR_BYTES)]
fn large_ancestor(bencher: Bencher, bytes: usize) {
    let fixture = large_ancestor_fixture(bytes);
    fixture.assert_runs(2);
    fixture.measure(bencher.counter(BytesCount::new(bytes)));
}

#[divan::bench(args = LARGE_ANCESTOR_BYTES)]
fn limited_large_ancestor(bencher: Bencher, bytes: usize) {
    let fixture = large_ancestor_fixture(bytes);
    let expect_error = bytes as u64 > BLAME_OBJECT_BYTES;
    assert_eq!(
        fixture.blame_limited(BLAME_OBJECT_BYTES).is_err(),
        expect_error
    );
    bencher
        .counter(BytesCount::new(bytes))
        .bench(|| fixture.blame_limited(BLAME_OBJECT_BYTES));
}

#[divan::bench(args = HISTORY_DEPTHS)]
fn history_depth(bencher: Bencher, commits: usize) {
    let revisions = (0..commits).map(|revision| format!("{revision:07x}\nsentinel\n").into_bytes());
    let fixture = fixture_from(revisions);
    fixture.assert_runs(2);
    fixture.measure(bencher.counter(ItemsCount::new(commits)));
}

fn history_and_runs_fixture(commits: usize) -> Fixture {
    let lines = commits * 2 + 1;
    let revisions = std::iter::successors(
        Some((0_usize, indexed_lines(lines, |_| false))),
        move |(revision, content)| {
            if *revision == commits {
                return None;
            }
            let mut next = content.clone();
            next[*revision * 2 * INDEXED_LINE_BYTES] = b'b';
            Some((revision + 1, next))
        },
    )
    .map(|(_, content)| content);
    fixture_from(revisions)
}

#[divan::bench(args = HISTORY_RUNS)]
fn history_and_runs(bencher: Bencher, commits: usize) {
    let fixture = history_and_runs_fixture(commits);
    fixture.assert_runs(commits * 2);
    fixture.measure(bencher.counter(ItemsCount::new(commits)));
}

#[divan::bench(args = PACKED_HISTORY_RUNS)]
fn packed_history_and_runs(bencher: Bencher, commits: usize) {
    let fixture = history_and_runs_fixture(commits);
    fixture.pack();
    fixture.assert_runs(commits * 2);
    fixture.measure(bencher.counter(ItemsCount::new(commits)));
}

#[divan::bench(args = PACKED_HISTORY_RUNS)]
fn deadline_packed_history_and_runs(bencher: Bencher, commits: usize) {
    let fixture = history_and_runs_fixture(commits);
    fixture.pack();
    assert!(matches!(
        fixture.blame_bounded(BLAME_OBJECT_BYTES, BLAME_DEADLINE),
        Err(GitError::BlameTimedOut)
    ));
    bencher
        .counter(ItemsCount::new(commits))
        .bench(|| fixture.blame_bounded(BLAME_OBJECT_BYTES, BLAME_DEADLINE));
}

#[divan::bench(args = CONCURRENT_WORKERS)]
fn concurrent_history_and_runs(bencher: Bencher, workers: usize) {
    let commits = 1024;
    let fixture = history_and_runs_fixture(commits);
    fixture.assert_runs(commits * 2);
    bencher.counter(ItemsCount::new(workers)).bench_local(|| {
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers)
                .map(|_| scope.spawn(|| fixture.blame()))
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("blame worker").len())
                .sum::<usize>()
        })
    });
}
