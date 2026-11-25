use std::collections::{BTreeSet, HashSet};
use std::time::Instant;

use gix::ObjectId;
use gix::commitgraph::file::Commit as GraphCommit;
use gix::commitgraph::{BloomFilterSettings, Graph};
use gix::objs::Exists as _;
use gix::revision::walk::Sorting;
use gix::revwalk::graph::Commit;

use knot_git::limits::Deadline;

use crate::error::XrpcError;

const LEFT: u8 = 1;
const RIGHT: u8 = 2;
const COMMON: u8 = LEFT | RIGHT;
// strict ancestors of a common commit cannot be merge bases
const STALE: u8 = COMMON | 4;

type Rank = (u32, i64, ObjectId);

enum Goal<'a> {
    MergeBase(&'a mut BTreeSet<Rank>),
    Boundary(&'a mut HashSet<ObjectId>),
}

impl Goal<'_> {
    fn mark(&mut self, rank: Rank, sides: u8) {
        match self {
            Self::MergeBase(bases) if sides == COMMON => {
                bases.insert(rank);
            }
            Self::MergeBase(bases) if sides == STALE => {
                bases.remove(&rank);
            }
            Self::Boundary(hidden) if matches!(sides, COMMON | STALE) => {
                hidden.insert(rank.2);
            }
            _ => {}
        }
    }

    fn needs_stale(&self, generation: u32, branched: bool, oldest_visible: u32) -> bool {
        match self {
            // clock skew can put a second visible branch ahead of its hidden ancestors
            Self::Boundary(_) => branched && generation >= oldest_visible,
            Self::MergeBase(bases) => {
                bases.len() > 1 && bases.first().is_some_and(|oldest| oldest.0 <= generation)
            }
        }
    }
}

fn paint(
    repo: &gix::Repository,
    cache: Option<&Graph>,
    left: &[ObjectId],
    right: &[ObjectId],
    mut goal: Goal<'_>,
    mut check: impl FnMut() -> Result<(), XrpcError>,
) -> Result<(), XrpcError> {
    let shallow = repo
        .shallow_commits()
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    let mut graph = repo.revision_graph::<Commit<u8>>(cache);
    let mut live = BTreeSet::new();
    let mut stale = BTreeSet::new();
    let mut branched = left.len() > 1;
    let mut oldest_visible = u32::MAX;
    let mut pending = Vec::new();
    pending.extend(left.iter().map(|id| (*id, LEFT)));
    pending.extend(right.iter().map(|id| (*id, RIGHT)));
    loop {
        for (id, sides) in pending.drain(..) {
            check()?;
            let commit = graph
                .get_or_insert_commit(id, |_| {})
                .map_err(|e| XrpcError::Internal(e.to_string()))?
                .ok_or_else(|| XrpcError::Internal(format!("missing commit {id}")))?;
            if commit.data & sides == sides {
                continue;
            }
            commit.data |= sides;
            let rank = (
                commit.generation.unwrap_or(u32::MAX),
                commit.commit_time,
                id,
            );
            if commit.data == LEFT {
                oldest_visible = oldest_visible.min(rank.0);
                branched |= commit.parents.len() > 1;
            }
            goal.mark(rank, commit.data);
            if commit.data == STALE {
                live.remove(&rank);
                stale.insert(rank);
            } else {
                live.insert(rank);
            }
        }
        check()?;
        let Some(&next) = live.last().max(stale.last()) else {
            break;
        };
        if live.is_empty() && !goal.needs_stale(next.0, branched, oldest_visible) {
            break;
        }
        let commit = graph.get(&next.2).expect("queued commit");
        let sides = commit.data;
        if sides == STALE {
            stale.remove(&next);
        } else {
            live.remove(&next);
        }
        if shallow
            .as_ref()
            .is_some_and(|shallow| shallow.binary_search(&next.2).is_ok())
        {
            continue;
        }
        let inherited = if sides == COMMON { STALE } else { sides };
        pending.extend(commit.parents.iter().map(|id| (*id, inherited)));
    }
    Ok(())
}

pub(crate) fn commit_graph(repo: &gix::Repository) -> Option<Graph> {
    knot_git::commit_graph(repo).ok().flatten()
}

pub(crate) fn merge_base_before(
    repo: &gix::Repository,
    base: ObjectId,
    head: ObjectId,
    deadline: Instant,
) -> Result<Option<ObjectId>, XrpcError> {
    let check = || {
        Deadline(deadline)
            .check()
            .map_err(|_| XrpcError::MergeBaseTimeout)
    };
    check()?;
    if base == head {
        return Ok(Some(base));
    }
    let cache = commit_graph(repo);
    let mut bases = BTreeSet::new();
    paint(
        repo,
        cache.as_ref(),
        &[base],
        &[head],
        Goal::MergeBase(&mut bases),
        check,
    )?;
    // scratch repos may lack generation numbers. the same tips must still pick the same base
    Ok(bases.iter().map(|base| base.2).max())
}

pub(crate) struct CommitWalk<'repo> {
    walk: gix::revision::Walk<'repo>,
    deadline: Deadline,
    timeout: XrpcError,
}

impl<'repo> CommitWalk<'repo> {
    pub(crate) fn next(&mut self) -> Result<Option<gix::revision::walk::Info<'repo>>, XrpcError> {
        let check = || self.deadline.check().map_err(|_| self.timeout.clone());
        check()?;
        let next = self
            .walk
            .next()
            .transpose()
            .map_err(|e| XrpcError::Internal(e.to_string()))?;
        check()?;
        Ok(next)
    }
}

pub(crate) fn range_walk<'repo>(
    repo: &'repo gix::Repository,
    tips: &[ObjectId],
    hidden: &[ObjectId],
    deadline: Instant,
    timeout: XrpcError,
) -> Result<CommitWalk<'repo>, XrpcError> {
    let deadline = Deadline(deadline);
    let check = || deadline.check().map_err(|_| timeout.clone());
    check()?;
    let cache = commit_graph(repo);
    let mut boundary = HashSet::new();
    if !hidden.is_empty() {
        paint(
            repo,
            cache.as_ref(),
            tips,
            hidden,
            Goal::Boundary(&mut boundary),
            check,
        )?;
    }
    let walk = repo
        .rev_walk(tips.iter().copied())
        .use_commit_graph(cache.is_some())
        .with_commit_graph(cache)
        .sorting(Sorting::ByCommitTime(Default::default()))
        .selected(move |id| !deadline.expired() && !boundary.contains(id))
        .map_err(|e| XrpcError::Internal(e.to_string()))?;
    Ok(CommitWalk {
        walk,
        deadline,
        timeout,
    })
}

pub(crate) fn bloom_settings(repo: &gix::Repository, graph: &Graph) -> Option<BloomFilterSettings> {
    // git's changed-path filters omit tree-only edits like adding an empty directory
    graph.bloom_filter_settings().filter(|_| {
        !repo
            .objects
            .exists(&ObjectId::empty_tree(repo.object_hash()))
    })
}

pub(crate) fn bloom_filter(commit: GraphCommit<'_>) -> Option<&[u8]> {
    commit.bloom_filter().filter(|data| !data.is_empty())
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;
    use std::process::Command;
    use std::time::Duration;

    use gix::objs::{Kind, Write as _};

    use super::*;

    fn commit(repo: &gix::Repository, parents: &[ObjectId], time: i64) -> ObjectId {
        let mut buf = format!("tree {}\n", ObjectId::empty_tree(repo.object_hash()));
        for parent in parents {
            writeln!(buf, "parent {parent}").unwrap();
        }
        let author = format!("a <a@a> {time} +0000");
        write!(buf, "author {author}\ncommitter {author}\n\ntest\n").unwrap();
        repo.write_buf(Kind::Commit, buf.as_bytes()).unwrap()
    }

    #[test]
    fn skewed_criss_cross_bases_and_ranges_with_and_without_a_graph() {
        let dir = tempfile::tempdir().unwrap();
        let repo = gix::init_bare(dir.path()).unwrap();
        let mut root = commit(&repo, &[], 1000);
        for time in 1001..1100 {
            root = commit(&repo, &[root], time);
        }
        let a = commit(&repo, &[root], 400);
        let b1 = commit(&repo, &[root], 200);
        let b = commit(&repo, &[b1], 300);
        let left = commit(&repo, &[a, b], 100);
        let right = commit(&repo, &[b, a], 500);
        let tip = commit(&repo, &[left, right], 600);
        let check = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            for (one, two) in [(left, right), (right, left)] {
                assert_eq!(
                    merge_base_before(&repo, one, two, deadline).unwrap(),
                    Some(a.max(b))
                );
                let mut walk = range_walk(
                    &repo,
                    &[one, root, two],
                    &[two],
                    deadline,
                    XrpcError::ListCommitsTimeout,
                )
                .unwrap();
                assert_eq!(walk.next().unwrap().unwrap().id, one);
                assert!(walk.next().unwrap().is_none());
            }
        };
        check();
        std::fs::write(dir.path().join("refs/heads/main"), format!("{tip}\n")).unwrap();
        assert!(
            Command::new("git")
                .current_dir(dir.path())
                .args(["commit-graph", "write", "--reachable"])
                .status()
                .unwrap()
                .success()
        );
        check();

        let cache = repo.commit_graph().unwrap();
        let mut bases = BTreeSet::new();
        let mut steps = 0;
        paint(
            &repo,
            Some(&cache),
            &[left],
            &[right],
            Goal::MergeBase(&mut bases),
            || {
                steps += 1;
                Ok(())
            },
        )
        .unwrap();
        assert!(steps < 40, "visited the old common history: {steps} steps");
        let mut steps = 0;
        let err = paint(
            &repo,
            Some(&cache),
            &[left],
            &[right],
            Goal::Boundary(&mut HashSet::new()),
            || {
                steps += 1;
                if steps == 6 {
                    return Err(XrpcError::PatchTimeout);
                }
                Ok(())
            },
        )
        .unwrap_err();
        assert!(matches!(err, XrpcError::PatchTimeout));
    }
}
