use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use deadpool_redis::Pool;
use deadpool_redis::redis;
use gix::ObjectId;
use gix::bstr::ByteSlice as _;
use gix::revision::walk::Sorting;
use metrics::{counter, gauge, histogram};
use tracing::warn;

// TODO(boltless): change to something else like "/". currently empty to be v1-compatible
pub(crate) const DIR_KEY: &str = "";

const TTL: u64 = 30 * 24 * 60 * 60;

pub(crate) const BUDGET: Duration = Duration::from_secs(5);

fn cache_key(head: &ObjectId, tree_path: &str, name: &str) -> String {
    let joined = match (tree_path.is_empty(), name.is_empty()) {
        (true, true) => String::new(),
        (true, false) => name.to_owned(),
        (false, true) => tree_path.to_owned(),
        (false, false) => format!("{tree_path}/{name}"),
    };
    format!("last_commit:{head}:{joined}")
}

pub(crate) async fn load(
    pool: Option<&Pool>,
    head: &ObjectId,
    tree_path: &str,
    names: &[String],
) -> HashMap<String, ObjectId> {
    let Some(pool) = pool else {
        return HashMap::new();
    };
    if names.is_empty() {
        return HashMap::new();
    }
    let keys: Vec<String> = names
        .iter()
        .map(|name| cache_key(head, tree_path, name))
        .collect();

    let cached = async {
        let mut conn = pool.get().await?;
        let values = redis::cmd("MGET")
            .arg(&keys)
            .query_async::<Vec<Option<String>>>(&mut conn)
            .await?;
        anyhow::Ok(values)
    }
    .await;

    let cached = match cached {
        Ok(cached) => cached,
        Err(error) => {
            warn!(%error, "last-commit cache read failed");
            return HashMap::new();
        }
    };

    names
        .iter()
        .zip(cached)
        .filter_map(|(name, value)| {
            let oid = ObjectId::from_hex(value?.as_bytes()).ok()?;
            Some((name.clone(), oid))
        })
        .collect()
}

pub(crate) async fn store(
    pool: Option<&Pool>,
    head: &ObjectId,
    tree_path: &str,
    found: &HashMap<String, ObjectId>,
) {
    let Some(pool) = pool else { return };
    if found.is_empty() {
        return;
    }

    let written = async {
        let mut conn = pool.get().await?;
        let mut pipe = redis::pipe();
        for (name, oid) in found {
            pipe.cmd("SET")
                .arg(cache_key(head, tree_path, name))
                .arg(oid.to_string())
                .arg("EX")
                .arg(TTL)
                .ignore();
        }
        pipe.query_async::<()>(&mut conn).await?;
        anyhow::Ok(())
    }
    .await;

    if let Err(error) = written {
        warn!(%error, "last-commit cache write failed");
    }
}

fn commit_tree(repo: &gix::Repository, commit: ObjectId) -> Option<ObjectId> {
    repo.find_commit(commit)
        .ok()?
        .tree_id()
        .ok()
        .map(|id| id.detach())
}

fn subtree_of(
    repo: &gix::Repository,
    memo: &mut HashMap<ObjectId, Option<ObjectId>>,
    root: ObjectId,
    tree_path: &str,
) -> Option<ObjectId> {
    if let Some(cached) = memo.get(&root) {
        return *cached;
    }
    let found = if tree_path.is_empty() {
        Some(root)
    } else {
        repo.find_tree(root)
            .ok()
            .and_then(|tree| tree.lookup_entry_by_path(tree_path).ok().flatten())
            .filter(|entry| entry.mode().is_tree())
            .map(|entry| entry.object_id())
    };
    memo.insert(root, found);
    found
}

fn ensure_entries(
    repo: &gix::Repository,
    memo: &mut HashMap<ObjectId, HashMap<String, ObjectId>>,
    memo_entries: &mut usize,
    subtree: ObjectId,
) {
    if memo.contains_key(&subtree) {
        return;
    }
    let mut entries = HashMap::new();
    if let Ok(tree) = repo.find_tree(subtree) {
        for entry in tree.iter().flatten() {
            entries.insert(
                entry.filename().to_str_lossy().into_owned(),
                entry.object_id(),
            );
        }
    }
    *memo_entries += entries.len();
    memo.insert(subtree, entries);
}

struct WalkGuard {
    outcome: &'static str,
    commits: usize,
    memo_trees: usize,
    memo_entries: usize,
}

impl WalkGuard {
    fn new() -> Self {
        gauge!("gitmirror_last_commit_walks_running").increment(1);
        Self {
            outcome: "error",
            commits: 0,
            memo_trees: 0,
            memo_entries: 0,
        }
    }
}

impl Drop for WalkGuard {
    fn drop(&mut self) {
        gauge!("gitmirror_last_commit_walks_running").decrement(1);
        counter!("gitmirror_last_commit_walks_total", "outcome" => self.outcome).increment(1);
        histogram!("gitmirror_last_commit_commits_walked", "outcome" => self.outcome)
            .record(self.commits as f64);
        histogram!("gitmirror_last_commit_memo_trees").record(self.memo_trees as f64);
        histogram!("gitmirror_last_commit_memo_entries").record(self.memo_entries as f64);
    }
}

pub(crate) fn walk(
    repo: &gix::Repository,
    head: ObjectId,
    tree_path: &str,
    names: &[String],
    deadline: Instant,
) -> HashMap<String, ObjectId> {
    let mut out = HashMap::new();
    if names.is_empty() {
        return out;
    }
    let mut pending: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut stats = WalkGuard::new();

    let walk = repo
        .rev_walk([head])
        .sorting(Sorting::ByCommitTime(Default::default()))
        .all();
    let walk = match walk {
        Ok(walk) => walk,
        Err(error) => {
            warn!(%error, "last-commit walk could not start");
            return out;
        }
    };

    let mut subtrees: HashMap<ObjectId, Option<ObjectId>> = HashMap::new();
    let mut entries: HashMap<ObjectId, HashMap<String, ObjectId>> = HashMap::new();
    let empty = HashMap::new();

    for info in walk {
        if pending.is_empty() {
            break;
        }
        if Instant::now() >= deadline {
            stats.outcome = "deadline";
            break;
        }
        let Ok(info) = info else { break };
        stats.commits += 1;
        let Some(root) = commit_tree(repo, info.id) else {
            continue;
        };
        let current = subtree_of(repo, &mut subtrees, root, tree_path);
        let parent = info
            .parent_ids
            .first()
            .and_then(|parent| commit_tree(repo, *parent))
            .and_then(|root| subtree_of(repo, &mut subtrees, root, tree_path));

        if current == parent {
            continue;
        }

        if pending.remove(DIR_KEY) {
            out.insert(DIR_KEY.to_owned(), info.id);
        }
        if pending.is_empty() {
            break;
        }

        if let Some(subtree) = current {
            ensure_entries(repo, &mut entries, &mut stats.memo_entries, subtree);
        }
        if let Some(subtree) = parent {
            ensure_entries(repo, &mut entries, &mut stats.memo_entries, subtree);
        }
        let current = current.and_then(|s| entries.get(&s)).unwrap_or(&empty);
        let parent = parent.and_then(|s| entries.get(&s)).unwrap_or(&empty);

        let touched: Vec<&str> = pending
            .iter()
            .copied()
            .filter(|name| current.get(*name) != parent.get(*name))
            .collect();
        for name in touched {
            pending.remove(name);
            out.insert(name.to_owned(), info.id);
        }
    }

    if pending.is_empty() {
        stats.outcome = "resolved";
    }
    stats.memo_trees = entries.len();
    out
}
