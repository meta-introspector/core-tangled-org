use std::collections::HashMap;
use std::ops::ControlFlow;
use std::time::Instant;

use knot_git::{EntryKind, GitError, MAX_TREE_DEPTH, Repo, SizedEntry};
use knot_types::{LanguageBytes, Oid};

use crate::classify::{self, LanguageName, READ_LIMIT};

pub fn analyze(
    repo: &Repo,
    commit: Oid,
    deadline: Option<Instant>,
) -> Result<HashMap<LanguageName, LanguageBytes>, GitError> {
    let mut sizes: HashMap<LanguageName, LanguageBytes> = HashMap::new();
    let root = repo.peel_to_tree(commit)?;
    let _budget = walk(repo, root, "", 0, deadline, &mut sizes)?;
    Ok(sizes)
}

fn walk(
    repo: &Repo,
    tree: Oid,
    dir: &str,
    depth: usize,
    deadline: Option<Instant>,
    sizes: &mut HashMap<LanguageName, LanguageBytes>,
) -> Result<ControlFlow<()>, GitError> {
    if depth > MAX_TREE_DEPTH || deadline.is_some_and(|deadline| Instant::now() >= deadline) {
        return Ok(ControlFlow::Break(()));
    }
    let entries = repo.tree_entries(tree)?;
    entries
        .iter()
        .try_fold(ControlFlow::Continue(()), |flow, entry| {
            if flow.is_break() || deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Ok(ControlFlow::Break(()));
            }
            let path = match dir.is_empty() {
                true => entry.name.clone(),
                false => format!("{dir}/{}", entry.name),
            };
            match entry.kind {
                EntryKind::Tree => match classify::descends(&path) {
                    false => Ok(ControlFlow::Continue(())),
                    true => walk(repo, entry.oid, &path, depth + 1, deadline, sizes),
                },
                EntryKind::Blob | EntryKind::BlobExecutable => {
                    if classify::counts(&path) {
                        tally(repo, entry, &path, sizes)?;
                    }
                    Ok(ControlFlow::Continue(()))
                }
                EntryKind::Link | EntryKind::Commit => Ok(ControlFlow::Continue(())),
            }
        })
}

fn tally(
    repo: &Repo,
    entry: &SizedEntry,
    path: &str,
    sizes: &mut HashMap<LanguageName, LanguageBytes>,
) -> Result<(), GitError> {
    let content = match classify::reads_content(entry.size) {
        true => {
            let blob = repo.read_blob(entry.oid)?;
            blob[..blob.len().min(READ_LIMIT)].to_vec()
        }
        false => Vec::new(),
    };
    classify::tally(path, entry.size, &content, sizes);
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::LanguageName;

    #[test]
    fn language_name_round_trips_through_as_str() {
        let rust = LanguageName::new("Rust");
        assert_eq!(rust.as_str(), "Rust");
    }

    #[test]
    fn language_names_compare_and_hash_by_value() {
        use std::collections::HashSet;

        assert_eq!(LanguageName::new("Go"), LanguageName::new("Go"));
        assert_ne!(LanguageName::new("Go"), LanguageName::new("Zig"));
        let set: HashSet<LanguageName> = [LanguageName::new("Go"), LanguageName::new("Go")]
            .into_iter()
            .collect();
        assert_eq!(set.len(), 1);
    }
}
