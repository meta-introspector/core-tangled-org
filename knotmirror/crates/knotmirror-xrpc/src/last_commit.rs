use std::collections::hash_map::Entry;
use std::collections::{BinaryHeap, HashMap};
use std::time::{Duration, Instant};

use fixedbitset::FixedBitSet;
use gix::ObjectId;
use gix::bstr::{BStr, BString, ByteSlice as _};
use gix::commitgraph::bloom::BloomKey;
use gix::commitgraph::file::Commit as GraphCommit;
use gix::commitgraph::{BloomFilterSettings, Graph};
use gix::objs::tree::EntryRef;
use itertools::Itertools as _;
use metrics::{counter, gauge, histogram};
use tracing::warn;

pub(crate) const BUDGET: Duration = Duration::from_secs(1);

pub(crate) fn join(dir: impl AsRef<BStr>, name: impl AsRef<BStr>) -> BString {
    let (dir, name) = (dir.as_ref(), name.as_ref());
    let mut out = dir.to_owned();
    if !dir.is_empty() && !name.is_empty() {
        out.push(b'/');
    }
    out.extend_from_slice(name);
    out
}

fn is_dir_prefix(path: &BStr, prefix: &BStr) -> bool {
    path.strip_prefix(prefix.as_bytes())
        .is_some_and(|rest| rest.is_empty() || rest.starts_with_str("/"))
}

fn within_depth(name: &BStr, depth: usize, max_depth: usize) -> bool {
    depth + name.find_iter("/").count() <= max_depth
}

struct Node {
    id: ObjectId,
    generation: u32,
    time: i64,
    tree: ObjectId,
    parents: Vec<ObjectId>,
}

impl Node {
    /// Newest generation first, then newest commit time.
    fn queue_key(&self) -> (u32, i64, ObjectId) {
        (self.generation, self.time, self.id)
    }
}

fn node(repo: &gix::Repository, graph: Option<&Graph>, id: ObjectId) -> Option<Node> {
    if let Some(graph) = graph
        && let Some(commit) = graph.commit_by_id(id)
    {
        return Some(Node {
            id,
            generation: commit.generation(),
            time: commit.committer_timestamp() as i64,
            tree: commit.root_tree_id().to_owned(),
            parents: commit
                .iter_parents()
                .map(|parent| parent.map(|pos| graph.id_at(pos).to_owned()))
                .collect::<Result<_, _>>()
                .ok()?,
        });
    }
    let commit = repo.find_commit(id).ok()?;
    Some(Node {
        id,
        generation: u32::MAX,
        time: commit.time().ok()?.seconds,
        tree: commit.tree_id().ok()?.detach(),
        parents: commit.parent_ids().map(|id| id.detach()).collect(),
    })
}

/// A queued commit and the paths it may still be credited with.
struct Active {
    node: Node,
    pending: FixedBitSet,
}

struct TreeDiff<'a> {
    repo: &'a gix::Repository,
    pathspec: Option<&'a BStr>,
    /// `None` recurses without limit.
    max_depth: Option<usize>,
    /// Also emit the trees that are recursed into.
    show_trees: bool,
}

impl TreeDiff<'_> {
    /// `path` is inside the pathspec, or a directory leading to it.
    fn interesting(&self, path: &BStr, is_dir: bool) -> bool {
        self.pathspec
            .is_none_or(|ps| is_dir_prefix(path, ps) || (is_dir && is_dir_prefix(ps, path)))
    }

    fn should_recurse(&self, path: &BStr) -> bool {
        let Some(max_depth) = self.max_depth else {
            return true;
        };
        match self.pathspec {
            None => within_depth(path, 1, max_depth),
            Some(ps) if path.len() >= ps.len() => {
                is_dir_prefix(path, ps) && within_depth(path[ps.len()..].as_bstr(), 1, max_depth)
            }
            Some(ps) => is_dir_prefix(ps, path),
        }
    }

    /// The paths that differ between the trees `old` and `new`; `None` is the empty tree.
    fn changed_paths(&self, old: Option<ObjectId>, new: Option<ObjectId>) -> Option<Vec<BString>> {
        let mut out = Vec::new();
        let mut stack = vec![(BString::default(), old, new)];
        while let Some((base, old, new)) = stack.pop() {
            let tree = |id: Option<ObjectId>| id.map(|id| self.repo.find_tree(id)).transpose().ok();
            let (old, new) = (tree(old)?, tree(new)?);
            // Entries are sorted by `EntryRef`'s order, where a tree and a blob of the same
            // name differ.
            let (old, new) = (entries(old.as_ref())?, entries(new.as_ref())?);
            for pair in old.into_iter().merge_join_by(new, Ord::cmp) {
                let entry = pair.clone().reduce(|_, new| new);
                let (old, new) = pair.left_and_right();
                let path = join(&base, entry.filename);
                if old == new || !self.interesting(path.as_bstr(), entry.mode.is_tree()) {
                    continue;
                }
                if entry.mode.is_tree() && self.should_recurse(path.as_bstr()) {
                    if self.show_trees {
                        out.push(path.clone());
                    }
                    let id = |side: Option<EntryRef>| side.map(|e| e.oid.to_owned());
                    stack.push((path, id(old), id(new)));
                } else {
                    out.push(path);
                }
            }
        }
        Some(out)
    }
}

fn entries<'a>(tree: Option<&'a gix::Tree<'_>>) -> Option<Vec<EntryRef<'a>>> {
    Some(match tree {
        Some(tree) => tree.decode().ok()?.entries,
        None => Vec::new(),
    })
}

/// The paths to resolve; a path's index is its bit in every bitset.
struct Paths {
    paths: Vec<BString>,
    index: HashMap<BString, usize>,
    /// `None` without Bloom filters.
    keys: Option<Vec<BloomKey>>,
}

impl Paths {
    fn new(
        diff: &TreeDiff,
        head_tree: ObjectId,
        bloom: Option<BloomFilterSettings>,
    ) -> Option<Self> {
        let paths = diff.changed_paths(None, Some(head_tree))?;
        Some(Self {
            index: paths.iter().cloned().zip(0..).collect(),
            keys: bloom.map(|settings| {
                paths
                    .iter()
                    .map(|path| BloomKey::from_path(path.as_bstr(), settings))
                    .collect()
            }),
            paths,
        })
    }

    /// `false` only if the Bloom filter rules out every active path.
    fn maybe_changed(&self, commit: Option<GraphCommit<'_>>, active: &FixedBitSet) -> bool {
        let Some(keys) = &self.keys else {
            return true;
        };
        maybe_changed(commit, active.ones().map(|k| &keys[k]))
    }
}

/// the bloom key of `path`, or `None` when the graph has no filters
pub(crate) fn bloom_key(graph: &Graph, path: &BStr) -> Option<BloomKey> {
    graph
        .bloom_filter_settings()
        .map(|settings| BloomKey::from_path(path, settings))
}

/// `false` only if the commit's bloom filter rules out every key
pub(crate) fn maybe_changed<'a>(
    commit: Option<GraphCommit<'_>>,
    keys: impl IntoIterator<Item = &'a BloomKey>,
) -> bool {
    let Some(commit) = commit else {
        return true;
    };
    // `maybe_contains_all_keys` treats an empty filter as a miss.
    if commit.maybe_contains_path(BStr::new("")).is_none() {
        return true;
    }
    keys.into_iter()
        .any(|key| commit.maybe_contains_all_keys(std::slice::from_ref(key)) != Some(false))
}

/// Moves the paths unchanged from `parent_tree` out of `pending` and returns them.
fn process_parent(
    diff: &TreeDiff,
    paths: &Paths,
    graph: Option<&Graph>,
    commit: &Node,
    pending: &mut FixedBitSet,
    parent_i: usize,
    parent_tree: ObjectId,
) -> Option<FixedBitSet> {
    let mut changed = FixedBitSet::with_capacity(paths.paths.len());
    let graph_commit = || graph.and_then(|graph| graph.commit_by_id(commit.id));
    if parent_i > 0 || paths.maybe_changed(graph_commit(), pending) {
        changed.extend(
            diff.changed_paths(Some(parent_tree), Some(commit.tree))?
                .iter()
                .filter_map(|path| paths.index.get(path).copied()),
        );
    }
    let mut same = pending.clone();
    same.difference_with(&changed);
    pending.difference_with(&same);
    Some(same)
}

struct WalkGuard {
    outcome: &'static str,
    commits: usize,
}

impl WalkGuard {
    fn new() -> Self {
        gauge!("gitmirror_last_commit_walks_running").increment(1);
        Self {
            outcome: "error",
            commits: 0,
        }
    }
}

impl Drop for WalkGuard {
    fn drop(&mut self) {
        gauge!("gitmirror_last_commit_walks_running").decrement(1);
        counter!("gitmirror_last_commit_walks_total", "outcome" => self.outcome).increment(1);
        histogram!("gitmirror_last_commit_commits_walked", "outcome" => self.outcome)
            .record(self.commits as f64);
    }
}

#[derive(Default)]
pub(crate) struct Walk {
    pub(crate) commits: HashMap<BString, ObjectId>,
    pub(crate) complete: bool,
}

/// The last commit to change each path under `pathspec` ("" for the whole tree).
pub(crate) fn walk(
    repo: &gix::Repository,
    head: ObjectId,
    pathspec: &str,
    max_depth: Option<usize>,
    show_trees: bool,
    deadline: Instant,
) -> Walk {
    let mut out = Walk::default();
    let mut stats = WalkGuard::new();

    let graph = repo.commit_graph_if_enabled().ok().flatten();
    let graph = graph.as_ref();
    let Some(head_node) = node(repo, graph, head) else {
        warn!(%head, "last-commit walk could not start");
        return out;
    };

    let pathspec = pathspec.trim_matches('/');
    let diff = TreeDiff {
        repo,
        pathspec: (!pathspec.is_empty()).then(|| pathspec.into()),
        max_depth,
        show_trees,
    };
    let Some(paths) = Paths::new(
        &diff,
        head_node.tree,
        graph.and_then(Graph::bloom_filter_settings),
    ) else {
        return out;
    };

    let mut all = FixedBitSet::with_capacity(paths.paths.len());
    all.insert_range(..);
    let mut queue = BinaryHeap::from([head_node.queue_key()]);
    let mut active = HashMap::from([(
        head,
        Active {
            node: head_node,
            pending: all,
        },
    )]);

    while let Some((_, _, id)) = queue.pop() {
        if Instant::now() >= deadline {
            stats.outcome = "deadline";
            return out;
        }
        stats.commits += 1;
        let Active {
            node: commit,
            mut pending,
        } = active.remove(&id).expect("queued commits are active");

        for (i, &parent) in commit.parents.iter().enumerate() {
            if pending.is_clear() {
                break;
            }
            let Some(parent) = node(repo, graph, parent) else {
                warn!(%id, %parent, "last-commit parent unavailable");
                return out;
            };

            let Some(same) =
                process_parent(&diff, &paths, graph, &commit, &mut pending, i, parent.tree)
            else {
                return out;
            };
            if same.is_clear() {
                continue;
            }

            match active.entry(parent.id) {
                Entry::Occupied(mut entry) => entry.get_mut().pending.union_with(&same),
                Entry::Vacant(entry) => {
                    queue.push(parent.queue_key());
                    entry.insert(Active {
                        node: parent,
                        pending: same,
                    });
                }
            }
        }

        for k in pending.ones() {
            out.commits.insert(paths.paths[k].clone(), id);
        }
    }

    out.complete = out.commits.len() == paths.paths.len();
    if out.complete {
        stats.outcome = "resolved";
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gix::bstr::B;
    use std::path::Path;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .expect("run git");
        assert!(out.status.success(), "git {args:?} failed");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn commit(dir: &Path, file: &str, content: &str) -> ObjectId {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", file]);
        head(dir)
    }

    fn head(dir: &Path) -> ObjectId {
        ObjectId::from_hex(git(dir, &["rev-parse", "HEAD"]).as_bytes()).unwrap()
    }

    /// `(pathspec, max_depth, show_trees, expected)`
    type Case<'a, K> = (&'a str, Option<usize>, bool, Vec<(K, ObjectId)>);

    fn assert_walks<K: AsRef<[u8]>>(dir: &Path, cases: &[Case<K>]) {
        let head = head(dir);
        let deadline = Instant::now() + BUDGET;
        let check = |repo: &gix::Repository| {
            for (pathspec, max_depth, show_trees, expected) in cases {
                let expected: HashMap<BString, ObjectId> = expected
                    .iter()
                    .map(|(path, id)| (path.as_ref().into(), *id))
                    .collect();
                let walk = walk(repo, head, pathspec, *max_depth, *show_trees, deadline);
                assert!(walk.complete);
                assert_eq!(
                    walk.commits, expected,
                    "{pathspec:?} {max_depth:?} {show_trees}"
                );
            }
        };

        check(&gix::open(dir).unwrap());

        git(
            dir,
            &[
                "-c",
                "commitGraph.changedPathsVersion=2",
                "commit-graph",
                "write",
                "--reachable",
                "--changed-paths",
            ],
        );
        let repo = gix::open(dir).unwrap();
        assert!(
            repo.commit_graph()
                .unwrap()
                .bloom_filter_settings()
                .is_some()
        );
        check(&repo);
    }

    #[test]
    fn walk_linear_history() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "-q", "-b", "main"]);
        let a = commit(p, "src/a", "1");
        commit(p, "docs/x", "1");
        let b = commit(p, "src/lib/b", "1");
        let x2 = commit(p, "docs/x", "2");
        let c = commit(p, "src/c", "1");
        let head = commit(p, "docs/y", "1");

        let files: [(&str, _); 5] = [
            ("src/a", a),
            ("src/lib/b", b),
            ("src/c", c),
            ("docs/x", x2),
            ("docs/y", head),
        ];
        let trees = [("src", c), ("src/lib", b), ("docs", head)];
        assert_walks(
            p,
            &[
                (
                    "src",
                    Some(1),
                    true,
                    vec![("src", c), ("src/a", a), ("src/lib", b), ("src/c", c)],
                ),
                ("", Some(0), false, vec![("src", c), ("docs", head)]),
                ("src", Some(0), false, vec![("src", c)]),
                ("src/a", Some(0), false, vec![("src/a", a)]),
                (
                    "src/lib",
                    Some(1),
                    true,
                    vec![("src", c), ("src/lib", b), ("src/lib/b", b)],
                ),
                (
                    "",
                    Some(1),
                    false,
                    vec![
                        ("src/a", a),
                        ("src/lib", b),
                        ("src/c", c),
                        ("docs/x", x2),
                        ("docs/y", head),
                    ],
                ),
                ("", None, false, files.to_vec()),
                ("", None, true, [&files[..], &trees[..]].concat()),
                ("nope", None, true, vec![]),
            ],
        );
    }

    #[test]
    fn walk_credits_merges_only_when_they_differ_from_every_parent() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "-q", "-b", "main"]);
        let a = commit(p, "src/a", "1");
        git(p, &["switch", "-q", "-c", "side"]);
        let s = commit(p, "src/s", "1");
        let d = commit(p, "docs/x", "1");
        git(p, &["switch", "-q", "main"]);
        let m = commit(p, "src/m", "1");
        git(p, &["merge", "-q", "--no-ff", "-m", "merge", "side"]);
        let merge = head(p);

        assert_walks(
            p,
            &[
                (
                    "src",
                    Some(1),
                    true,
                    vec![("src", merge), ("src/a", a), ("src/s", s), ("src/m", m)],
                ),
                ("", Some(0), false, vec![("src", merge), ("docs", d)]),
            ],
        );
    }

    #[test]
    fn walk_non_utf8_filename() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "-q", "-b", "main"]);
        let first = commit(p, "a", "1");

        // Add a `\xff` entry with plumbing; the filesystem may reject the name.
        let blob = git(p, &["hash-object", "-w", "--stdin"]);
        let mut listing = git(p, &["ls-tree", "HEAD"]).into_bytes();
        listing.extend_from_slice(format!("\n100644 blob {blob}\t").as_bytes());
        listing.extend_from_slice(b"\xff\n");
        let mut mktree = Command::new("git")
            .arg("mktree")
            .current_dir(p)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut mktree.stdin.take().unwrap(), &listing).unwrap();
        let tree = String::from_utf8(mktree.wait_with_output().unwrap().stdout).unwrap();
        let tree = tree.trim();
        let added = git(
            p,
            &["commit-tree", tree, "-p", &first.to_string(), "-m", "ff"],
        );
        git(p, &["update-ref", "HEAD", &added]);
        git(p, &["reset", "-q"]);
        let added = ObjectId::from_hex(added.as_bytes()).unwrap();

        std::fs::write(p.join("a"), "2").unwrap();
        git(p, &["add", "a"]);
        git(p, &["commit", "-q", "-m", "a"]);
        let last = head(p);

        assert_walks(
            p,
            &[(
                "",
                Some(0),
                false,
                vec![(B("a"), last), (B(b"\xff"), added)],
            )],
        );
    }

    #[test]
    fn walk_merge_undoes_changes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "-q", "-b", "main"]);
        commit(p, "file", "A");
        let b2 = commit(p, "file", "B");
        commit(p, "file", "C");
        commit(p, "file", "D");
        git(p, &["switch", "-q", "-c", "side", &b2.to_string()]);
        let b5 = commit(p, "file2", "2");
        git(p, &["switch", "-q", "main"]);
        git(p, &["merge", "-q", "--no-commit", "--no-ff", "side"]);
        std::fs::write(p.join("file"), "B").unwrap();
        git(p, &["add", "file"]);
        git(p, &["commit", "-q", "-m", "merge"]);

        assert_walks(p, &[("", None, false, vec![("file2", b5), ("file", b2)])]);
    }
}
