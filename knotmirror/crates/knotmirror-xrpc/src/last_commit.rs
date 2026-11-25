use std::collections::hash_map::Entry;
use std::collections::{BinaryHeap, HashMap};
use std::time::{Duration, Instant};

use fixedbitset::FixedBitSet;
use gix::ObjectId;
use gix::bstr::{BStr, BString, ByteSlice};
use gix::commitgraph::bloom::BloomKey;
use gix::commitgraph::{BloomFilterSettings, Graph};
use gix::objs::tree::{EntryMode, EntryRef};
use gix::objs::{Find as _, Kind, TreeRefIter};
use knot_git::limits::{Deadline, DeadlineExceeded};
use knot_reads::{ComparedEntry, TreeEntries};
use metrics::{counter, gauge, histogram};
use tracing::warn;

use crate::canonical_path::CanonicalPath;
use crate::history::{bloom_filter, bloom_settings, commit_graph};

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

struct Node<'g> {
    id: ObjectId,
    generation: u32,
    time: i64,
    tree: ObjectId,
    parents: Vec<ObjectId>,
    filter: Option<&'g [u8]>,
}

impl Node<'_> {
    /// Newest generation first, then newest commit time.
    fn queue_key(&self) -> (u32, i64, ObjectId) {
        (self.generation, self.time, self.id)
    }
}

fn node<'g>(repo: &gix::Repository, graph: Option<&'g Graph>, id: ObjectId) -> Option<Node<'g>> {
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
            filter: bloom_filter(commit),
        });
    }
    let commit = repo.find_commit(id).ok()?;
    Some(Node {
        id,
        generation: u32::MAX,
        time: commit.time().ok()?.seconds,
        tree: commit.tree_id().ok()?.detach(),
        parents: commit.parent_ids().map(|id| id.detach()).collect(),
        filter: None,
    })
}

/// A queued commit and the paths it may still be credited with.
struct Active<'g> {
    node: Node<'g>,
    pending: FixedBitSet,
}

enum Stopped {
    Deadline,
    Object,
}

type Step<T> = Result<T, Stopped>;

impl From<DeadlineExceeded> for Stopped {
    fn from(_: DeadlineExceeded) -> Self {
        Self::Deadline
    }
}

struct Paths<'a, 'names> {
    components: Vec<&'a BStr>,
    directory: bool,
    // child bits come first, then the directory and its leading trees (or just the single entry)
    children: HashMap<&'names BStr, usize>,
    paths: Vec<BString>,
    keys: Option<Vec<BloomKey>>,
}

impl<'a, 'names> Paths<'a, 'names> {
    fn new(
        path: &'a CanonicalPath,
        names: Option<impl Iterator<Item = &'names BStr>>,
        bloom: Option<BloomFilterSettings>,
        deadline: Deadline,
    ) -> Step<Self> {
        let path = path.as_str();
        let directory = names.is_some();
        let width = names.as_ref().map_or(0, |names| names.size_hint().0);
        let mut children = HashMap::with_capacity(width);
        let mut paths = Vec::with_capacity(width + 1);
        if let Some(names) = names {
            for (i, name) in names.enumerate() {
                deadline.checkpoint(i)?;
                children.insert(name, paths.len());
                paths.push(join(path, name));
            }
            for (i, (end, _)) in path.match_indices('/').enumerate() {
                deadline.checkpoint(i)?;
                paths.push(path[..end].into());
            }
        }
        if !path.is_empty() {
            paths.push(path.into());
        }
        let keys = bloom
            .map(|settings| {
                paths
                    .iter()
                    .enumerate()
                    .map(|(i, path)| {
                        deadline.checkpoint(i)?;
                        Ok(BloomKey::from_path(path.as_bstr(), settings))
                    })
                    .collect::<Step<Vec<_>>>()
            })
            .transpose()?;
        Ok(Self {
            components: if path.is_empty() {
                Vec::new()
            } else {
                path.as_bytes()
                    .split(|&b| b == b'/')
                    .map(ByteSlice::as_bstr)
                    .collect()
            },
            directory,
            children,
            paths,
            keys,
        })
    }

    fn maybe_changed(
        &self,
        filter: Option<&[u8]>,
        pending: &FixedBitSet,
        deadline: Deadline,
    ) -> Step<bool> {
        let Some((filter, keys)) = filter.zip(self.keys.as_ref()) else {
            return Ok(true);
        };
        let prefix_count = if self.directory {
            self.components.len()
        } else {
            0
        };
        let first_prefix = keys.len() - prefix_count;
        let mut prefix_maybe_changed = false;
        let mut descendants_ruled_out = false;
        // a bloom miss rules out deeper paths, but a sibling can still change a leading tree
        for (i, bit) in (first_prefix..keys.len()).rev().enumerate() {
            deadline.checkpoint(i)?;
            if keys[bit].contains(filter) == Some(false) {
                descendants_ruled_out = true;
                prefix_maybe_changed = false;
            } else if pending.contains(bit) {
                prefix_maybe_changed = true;
            }
        }
        if prefix_maybe_changed || descendants_ruled_out {
            return Ok(prefix_maybe_changed);
        }
        for (i, bit) in pending
            .ones()
            .take_while(|&bit| bit < first_prefix)
            .enumerate()
        {
            deadline.checkpoint(i)?;
            if keys[bit].contains(filter) != Some(false) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Identity {
    mode: EntryMode,
    oid: ObjectId,
}

struct Trees<'a> {
    repo: &'a gix::Repository,
    deadline: Deadline,
    scratch: Vec<u8>,
    here: Side,
    parent: Side,
}

#[derive(Clone, Copy)]
struct KeptParent {
    id: ObjectId,
    root: ObjectId,
    dir: Option<ObjectId>,
}

#[derive(Default)]
struct Side {
    kept: Option<KeptParent>,
    spine: Vec<Identity>,
    loaded: Option<ObjectId>,
    buf: Vec<u8>,
}

impl Side {
    fn is_for(&self, node: &Node<'_>) -> bool {
        self.kept
            .is_some_and(|kept| kept.id == node.id && kept.root == node.tree)
    }

    fn invalidate(&mut self) {
        self.kept = None;
        self.loaded = None;
    }

    fn locate(
        &mut self,
        repo: &gix::Repository,
        node: &Node<'_>,
        components: &[&BStr],
        scratch: &mut Vec<u8>,
        deadline: Deadline,
    ) -> Step<Option<ObjectId>> {
        if let Some(kept) = self.kept.filter(|_| self.is_for(node)) {
            return Ok(kept.dir);
        }
        self.invalidate();
        self.spine.clear();
        let mut dir = Some(node.tree);
        for (i, name) in components.iter().enumerate() {
            let Some(tree) = dir else {
                break;
            };
            let entry = find_entry(repo, tree, name, scratch, deadline)?;
            dir = entry
                .filter(|entry| entry.mode.is_tree())
                .map(|entry| entry.oid);
            if let Some(entry) = entry.filter(|_| i + 1 == components.len() || dir.is_some()) {
                self.spine.push(entry);
            }
        }
        self.kept = Some(KeptParent {
            id: node.id,
            root: node.tree,
            dir,
        });
        Ok(dir)
    }

    fn bytes(
        &mut self,
        repo: &gix::Repository,
        dir: Option<ObjectId>,
        deadline: Deadline,
    ) -> Step<&[u8]> {
        let Some(dir) = dir else {
            return Ok(&[]);
        };
        if self.loaded != Some(dir) {
            load_tree(repo, dir, &mut self.buf, deadline)?;
            self.loaded = Some(dir);
        }
        Ok(&self.buf)
    }

    fn at(&self, i: usize) -> Option<Identity> {
        self.spine.get(i).copied()
    }
}

fn load_tree(
    repo: &gix::Repository,
    tree: ObjectId,
    buf: &mut Vec<u8>,
    deadline: Deadline,
) -> Step<()> {
    deadline.check()?;
    let data = repo
        .try_find(&tree, buf)
        .map_err(|_| Stopped::Object)?
        .ok_or(Stopped::Object)?;
    if data.kind != Kind::Tree {
        return Err(Stopped::Object);
    }
    Ok(())
}

fn find_entry(
    repo: &gix::Repository,
    tree: ObjectId,
    name: &BStr,
    scratch: &mut Vec<u8>,
    deadline: Deadline,
) -> Step<Option<Identity>> {
    load_tree(repo, tree, scratch, deadline)?;
    for (i, entry) in TreeRefIter::from_bytes(scratch, repo.object_hash()).enumerate() {
        deadline.checkpoint(i)?;
        let entry = entry.map_err(|_| Stopped::Object)?;
        if entry.filename == name {
            return Ok(Some(Identity {
                mode: entry.mode,
                oid: entry.oid.to_owned(),
            }));
        }
    }
    Ok(None)
}

impl Trees<'_> {
    fn keep_parent(&mut self) {
        if self.parent.kept.and_then(|kept| kept.dir) == self.here.loaded
            && self.here.loaded.is_some()
        {
            std::mem::swap(&mut self.here.buf, &mut self.parent.buf);
            std::mem::swap(&mut self.here.loaded, &mut self.parent.loaded);
        }
        std::mem::swap(&mut self.here, &mut self.parent);
    }

    fn compare(
        &mut self,
        commit: &Node<'_>,
        parent: &Node<'_>,
        paths: &Paths<'_, '_>,
        pending: &FixedBitSet,
    ) -> Step<Option<FixedBitSet>> {
        let here = self.here.locate(
            self.repo,
            commit,
            &paths.components,
            &mut self.scratch,
            self.deadline,
        )?;
        let parent = self.parent.locate(
            self.repo,
            parent,
            &paths.components,
            &mut self.scratch,
            self.deadline,
        )?;
        let mut same = None;
        let mut changed = |bit| {
            if pending.contains(bit) {
                same.get_or_insert_with(|| pending.clone()).set(bit, false);
            }
        };
        if paths.directory {
            let child_count = paths.paths.len() - paths.components.len();
            for i in 0..paths.components.len() {
                self.deadline.checkpoint(i)?;
                if self.here.at(i) != self.parent.at(i) {
                    changed(child_count + i);
                }
            }
            if here != parent && pending.minimum().is_some_and(|bit| bit < child_count) {
                let here = self.here.bytes(self.repo, here, self.deadline)?;
                let parent = self.parent.bytes(self.repo, parent, self.deadline)?;
                compare_children(
                    here,
                    parent,
                    self.repo.object_hash(),
                    self.deadline,
                    |entry| {
                        if let Some(&bit) = paths.children.get(entry.filename) {
                            changed(bit);
                        }
                    },
                )?;
            }
        } else if let Some(i) = paths.components.len().checked_sub(1)
            && self.here.at(i) != self.parent.at(i)
        {
            changed(0);
        }
        Ok(same)
    }
}

fn compare_children(
    here: &[u8],
    parent: &[u8],
    hash: gix::hash::Kind,
    deadline: Deadline,
    mut changed: impl FnMut(EntryRef<'_>),
) -> Step<()> {
    for (i, entry) in TreeEntries::Both.compare(here, parent, hash).enumerate() {
        deadline.checkpoint(i)?;
        if let ComparedEntry::Changed(entry) = entry.map_err(|_| Stopped::Object)? {
            changed(entry);
        }
    }
    Ok(())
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

pub(crate) fn walk_entry(
    repo: &gix::Repository,
    head: ObjectId,
    path: &CanonicalPath,
    deadline: Instant,
) -> Walk {
    walk(repo, head, path, None::<std::iter::Empty<&BStr>>, deadline)
}

pub(crate) fn walk_tree<'a>(
    repo: &gix::Repository,
    head: ObjectId,
    path: &CanonicalPath,
    names: impl Iterator<Item = &'a BStr>,
    deadline: Instant,
) -> Walk {
    walk(repo, head, path, Some(names), deadline)
}

fn walk<'a>(
    repo: &gix::Repository,
    head: ObjectId,
    path: &CanonicalPath,
    names: Option<impl Iterator<Item = &'a BStr>>,
    deadline: Instant,
) -> Walk {
    let mut out = Walk::default();
    let mut stats = WalkGuard::new();
    let deadline = Deadline(deadline);
    let result = (|| {
        deadline.check()?;
        let graph = commit_graph(repo);
        let graph = graph.as_ref();
        let head_node = node(repo, graph, head).ok_or_else(|| {
            warn!(%head, "last-commit walk could not start");
            Stopped::Object
        })?;
        let bloom = graph.and_then(|graph| bloom_settings(repo, graph));
        let paths = Paths::new(path, names, bloom, deadline)?;
        walk_paths(
            repo, graph, head_node, &paths, deadline, &mut out, &mut stats,
        )?;
        Ok(())
    })();
    stats.outcome = match result {
        Ok(()) if out.complete => "resolved",
        Err(Stopped::Deadline) => "deadline",
        _ => "error",
    };
    out
}

fn walk_paths<'g>(
    repo: &gix::Repository,
    graph: Option<&'g Graph>,
    head: Node<'g>,
    paths: &Paths<'_, '_>,
    deadline: Deadline,
    out: &mut Walk,
    stats: &mut WalkGuard,
) -> Step<()> {
    deadline.check()?;
    if paths.paths.is_empty() {
        out.complete = true;
        return Ok(());
    }
    let mut all = FixedBitSet::with_capacity(paths.paths.len());
    all.insert_range(..);
    let mut queue = BinaryHeap::from([head.queue_key()]);
    let mut active = HashMap::from([(
        head.id,
        Active {
            node: head,
            pending: all,
        },
    )]);
    let mut trees = Trees {
        repo,
        deadline,
        scratch: Vec::new(),
        here: Side::default(),
        parent: Side::default(),
    };

    while let Some((_, _, id)) = queue.pop() {
        deadline.check()?;
        stats.commits += 1;
        let Active {
            node: commit,
            mut pending,
        } = active.remove(&id).expect("queued commits are active");
        if !trees.here.is_for(&commit) {
            trees.here.invalidate();
        }
        trees.parent.invalidate();
        let mut kept = None;

        for (i, &parent_id) in commit.parents.iter().enumerate() {
            deadline.check()?;
            let parent = node(repo, graph, parent_id).ok_or_else(|| {
                warn!(%id, parent = %parent_id, "last-commit parent unavailable");
                Stopped::Object
            })?;

            let same = if commit.tree == parent.tree {
                if let Some(here) = &mut trees.here.kept {
                    here.id = parent.id;
                }
                kept = None;
                None
            } else if i == 0 && !paths.maybe_changed(commit.filter, &pending, deadline)? {
                // a bloom miss only rules out pending paths, not changes elsewhere in the tree
                None
            } else {
                let same = trees.compare(&commit, &parent, paths, &pending)?;
                kept = Some(parent.id);
                same
            };
            let follows_all = same.is_none();
            let same = match same {
                None => std::mem::take(&mut pending),
                Some(same) => {
                    if same.is_clear() {
                        continue;
                    }
                    pending.difference_with(&same);
                    same
                }
            };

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
            if follows_all {
                break;
            }
        }
        if kept.is_some() && queue.peek().map(|entry| entry.2) == kept {
            trees.keep_parent();
        }
        for (i, bit) in pending.ones().enumerate() {
            deadline.checkpoint(i)?;
            out.commits.insert(paths.paths[bit].clone(), id);
        }
    }

    deadline.check()?;
    out.complete = out.commits.len() == paths.paths.len();
    Ok(())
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

    type Case<'a, K> = (Option<&'a str>, &'a str, Vec<(K, ObjectId)>);

    fn assert_walks<K: AsRef<[u8]>>(dir: &Path, cases: &[Case<K>]) {
        let head = head(dir);
        let check = |repo: &gix::Repository| {
            for (entry, dir, expected) in cases {
                let expected: HashMap<BString, ObjectId> = expected
                    .iter()
                    .map(|(path, id)| (path.as_ref().into(), *id))
                    .collect();
                let deadline = Instant::now() + BUDGET;
                let walk = if let Some(path) = entry {
                    walk_entry(repo, head, &CanonicalPath::new(path).unwrap(), deadline)
                } else {
                    let root = repo.find_commit(head).unwrap().tree().unwrap();
                    let tree = if dir.is_empty() {
                        root
                    } else {
                        let oid = root.lookup_entry_by_path(dir).unwrap().unwrap().object_id();
                        repo.find_tree(oid).unwrap()
                    };
                    let entries = tree.decode().unwrap().entries;
                    walk_tree(
                        repo,
                        head,
                        &CanonicalPath::new(dir).unwrap(),
                        entries.iter().map(|entry| entry.filename),
                        deadline,
                    )
                };
                assert!(walk.complete, "{entry:?} {dir:?}");
                assert_eq!(walk.commits, expected, "{entry:?} {dir:?}");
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
        commit(p, "docs/x", "2");
        let c = commit(p, "src/c", "1");
        let head = commit(p, "docs/y", "1");

        assert_walks(
            p,
            &[
                (
                    None,
                    "src",
                    vec![("src", c), ("src/a", a), ("src/lib", b), ("src/c", c)],
                ),
                (None, "", vec![("src", c), ("docs", head)]),
                (Some("src"), "", vec![("src", c)]),
                (Some("src/a"), "", vec![("src/a", a)]),
                (Some("/src//lib/./b/"), "", vec![("src/lib/b", b)]),
                (
                    None,
                    "src/lib",
                    vec![("src", c), ("src/lib", b), ("src/lib/b", b)],
                ),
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
                    None,
                    "src",
                    vec![("src", merge), ("src/a", a), ("src/s", s), ("src/m", m)],
                ),
                (None, "", vec![("src", merge), ("docs", d)]),
            ],
        );
    }

    fn mktree(dir: &Path, listing: &[u8]) -> String {
        let mut mktree = Command::new("git")
            .arg("mktree")
            .current_dir(dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut mktree.stdin.take().unwrap(), listing).unwrap();
        let out = mktree.wait_with_output().unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn walk_directory_bloom_matches_without_graph_across_merges_and_empty_trees() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "-q", "-b", "main"]);
        let a = commit(p, "wide/a", "1");
        git(p, &["branch", "side"]);
        let b = commit(p, "wide/b", "2");
        let main = commit(p, "main.txt", "3");

        git(p, &["switch", "-q", "side"]);
        let side = commit(p, "side.txt", "4");
        git(p, &["switch", "-q", "main"]);
        git(p, &["merge", "-q", "--no-ff", "-m", "merge", "side"]);
        assert_walks(
            p,
            &[(
                None,
                "wide",
                vec![("wide", b), ("wide/a", a), ("wide/b", b)],
            )],
        );
        std::fs::remove_file(p.join(".git/objects/info/commit-graph")).unwrap();

        let empty = mktree(p, b"");
        let listing = git(p, &["ls-tree", "HEAD:wide"]);
        let wide = mktree(
            p,
            format!("{listing}\n040000 tree {empty}\tempty\n").as_bytes(),
        );
        let rest = git(p, &["ls-tree", "HEAD", "--", "main.txt", "side.txt"]);
        let listing = format!("{rest}\n040000 tree {wide}\twide\n040000 tree {empty}\tempty\n");
        let added = commit_tree(p, &mktree(p, listing.as_bytes()), &[head(p)], 2_000_000_000);
        git(p, &["update-ref", "HEAD", &added.to_string()]);
        assert_walks(
            p,
            &[
                (
                    None,
                    "wide",
                    vec![
                        ("wide", added),
                        ("wide/a", a),
                        ("wide/b", b),
                        ("wide/empty", added),
                    ],
                ),
                (
                    None,
                    "",
                    vec![
                        ("empty", added),
                        ("wide", added),
                        ("main.txt", main),
                        ("side.txt", side),
                    ],
                ),
                (Some("wide/empty"), "", vec![("wide/empty", added)]),
                (Some("wide"), "", vec![("wide", added)]),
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
        let tree = mktree(p, &listing);
        let added = git(
            p,
            &["commit-tree", &tree, "-p", &first.to_string(), "-m", "ff"],
        );
        git(p, &["update-ref", "HEAD", &added]);
        git(p, &["reset", "-q"]);
        let added = ObjectId::from_hex(added.as_bytes()).unwrap();

        std::fs::write(p.join("a"), "2").unwrap();
        git(p, &["add", "a"]);
        git(p, &["commit", "-q", "-m", "a"]);
        let last = head(p);

        assert_walks(p, &[(None, "", vec![(B("a"), last), (B(b"\xff"), added)])]);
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

        assert_walks(p, &[(None, "", vec![("file2", b5), ("file", b2)])]);
    }

    fn commit_tree(dir: &Path, tree: &str, parents: &[ObjectId], stamp: i64) -> ObjectId {
        let mut cmd = Command::new("git");
        cmd.current_dir(dir)
            .args(["commit-tree", tree, "-m", "plumbing"])
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .env("GIT_AUTHOR_DATE", format!("@{stamp} +0000"))
            .env("GIT_COMMITTER_DATE", format!("@{stamp} +0000"));
        for parent in parents {
            cmd.arg("-p").arg(parent.to_string());
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{:?}", out.stderr.as_bstr());
        ObjectId::from_hex(out.stdout.trim()).unwrap()
    }

    #[test]
    fn walk_criss_cross_with_skewed_timestamps() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "-q", "-b", "main"]);
        commit(p, "src/f", "base");
        commit(p, "src/g", "base");
        let base = commit(p, "src/shared", "base");
        commit(p, "src/f", "a");
        let a_tree = git(p, &["write-tree"]);
        let a = commit_tree(p, &a_tree, &[base], 200_000);
        git(p, &["reset", "-q", "--hard", &base.to_string()]);
        commit(p, "src/g", "b");
        let b_tree = git(p, &["write-tree"]);
        let b = commit_tree(p, &b_tree, &[base], 100_000);
        let ab = commit_tree(p, &a_tree, &[a, b], 75_000);
        let ba = commit_tree(p, &b_tree, &[b, a], 300_000);

        git(p, &["checkout", &a.to_string(), "--", "src/f"]);
        let tip_tree = git(p, &["write-tree"]);
        let tip = commit_tree(p, &tip_tree, &[ab, ba], 150_000);
        git(p, &["update-ref", "HEAD", &tip.to_string()]);
        assert_walks(
            p,
            &[
                (
                    None,
                    "src",
                    vec![
                        ("src", tip),
                        ("src/f", a),
                        ("src/g", b),
                        ("src/shared", base),
                    ],
                ),
                (Some("src/f"), "", vec![("src/f", a)]),
                (Some("src/g"), "", vec![("src/g", b)]),
            ],
        );
    }

    #[test]
    fn walk_modes_kinds_and_rename_then_readd() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "-q", "-b", "main"]);
        let submodule_commit = commit(p, "src/exec", "same contents");
        commit(p, "src/tree", "blob");
        commit(p, "src/link/child", "nested");
        let sibling = commit(p, "src/a.txt", "always here");

        git(p, &["rm", "-qf", "src/tree"]);
        let tree = commit(p, "src/tree/child", "nested");

        commit(p, "src/readded", "same contents");
        git(p, &["mv", "src/readded", "src/moved"]);
        git(p, &["commit", "-qm", "rename"]);
        let moved = head(p);
        let readded = commit(p, "src/readded", "same contents");

        git(p, &["update-index", "--chmod=+x", "src/exec"]);
        git(p, &["commit", "-qm", "mode only"]);
        let executable = head(p);

        git(p, &["rm", "-qr", "src/link"]);
        git(
            p,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{submodule_commit},src/link"),
            ],
        );
        git(p, &["commit", "-qm", "gitlink"]);
        let link = head(p);
        git(p, &["commit", "--allow-empty", "-qm", "unchanged root"]);

        assert_walks(
            p,
            &[
                (
                    None,
                    "src",
                    vec![
                        ("src", link),
                        ("src/a.txt", sibling),
                        ("src/exec", executable),
                        ("src/link", link),
                        ("src/moved", moved),
                        ("src/readded", readded),
                        ("src/tree", tree),
                    ],
                ),
                (Some("src/exec"), "", vec![("src/exec", executable)]),
                (Some("src/tree/child"), "", vec![("src/tree/child", tree)]),
                (Some("src/link"), "", vec![("src/link", link)]),
                (Some("src/readded"), "", vec![("src/readded", readded)]),
            ],
        );
    }

    #[test]
    fn expired_walk_is_incomplete() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        git(p, &["init", "-q", "-b", "main"]);
        let head = commit(p, "a", "1");
        let repo = gix::open(p).unwrap();
        let deadline = Instant::now();
        let entry = walk_entry(&repo, head, &CanonicalPath::new("a").unwrap(), deadline);
        let tree = walk_tree(
            &repo,
            head,
            &CanonicalPath::new("").unwrap(),
            [BStr::new("a")].into_iter(),
            deadline,
        );
        for result in [entry, tree] {
            assert!(!result.complete);
            assert!(result.commits.is_empty());
        }
    }
}
