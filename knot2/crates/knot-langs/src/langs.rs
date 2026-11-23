use std::collections::HashMap;
use std::ops::ControlFlow;
use std::time::Instant;

use gengo_language::{Category, Language};
use knot_reads::{EntryKind, MAX_TREE_DEPTH, Reads, ReadsError, SizedEntry, TreeOid};
use knot_types::{LanguageBytes, Oid};

use crate::linguist;

const READ_LIMIT: usize = 16 * 1024;
const SIZE_LIMIT: u64 = 1024 * 1024;

use knot_types::LanguageName;

fn looks_binary(content: &[u8]) -> bool {
    content.contains(&0)
}

fn category_of(name: &'static str, fallback: Category) -> Category {
    name.parse::<Language>()
        .map(|language| language.category())
        .unwrap_or(fallback)
}

/// gengo's language list has no Janet yet; recognize its extension here.
// NOTE(amartin.beer): remove this once gengo has support for Janet, unless this
// fallback functionality is useful for other languages in the future.
fn fallback_language(path: &str) -> Option<(&'static str, Category)> {
    path.ends_with(".janet")
        .then_some(("Janet", Category::Programming))
}

pub fn analyze(
    reads: &Reads,
    commit: Oid,
    deadline: Option<Instant>,
) -> Result<HashMap<LanguageName, LanguageBytes>, ReadsError> {
    let mut sizes: HashMap<LanguageName, LanguageBytes> = HashMap::new();
    let root = reads.peel_to_tree(commit)?;
    let _budget = scan(reads, root, "", 0, deadline, &mut sizes)?;
    Ok(sizes)
}

fn scan(
    reads: &Reads,
    tree: TreeOid,
    dir: &str,
    depth: usize,
    deadline: Option<Instant>,
    sizes: &mut HashMap<LanguageName, LanguageBytes>,
) -> Result<ControlFlow<()>, ReadsError> {
    if depth > MAX_TREE_DEPTH || deadline.is_some_and(|deadline| Instant::now() >= deadline) {
        return Ok(ControlFlow::Break(()));
    }
    let entries = reads.tree_entries(tree)?;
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
                EntryKind::Tree => match (linguist::is_vendor_dir(&path), entry.tree()) {
                    (true, _) => Ok(ControlFlow::Continue(())),
                    (false, Some(subtree)) => {
                        scan(reads, subtree, &path, depth + 1, deadline, sizes)
                    }
                    (false, None) => Ok(ControlFlow::Continue(())),
                },
                EntryKind::Blob | EntryKind::BlobExecutable => {
                    if !linguist::is_skipped_path(&path) {
                        tally(reads, entry, &path, sizes)?;
                    }
                    Ok(ControlFlow::Continue(()))
                }
                EntryKind::Link | EntryKind::Commit => Ok(ControlFlow::Continue(())),
            }
        })
}

fn tally(
    reads: &Reads,
    entry: &SizedEntry,
    path: &str,
    sizes: &mut HashMap<LanguageName, LanguageBytes>,
) -> Result<(), ReadsError> {
    let blob = match entry.size <= SIZE_LIMIT {
        true => reads.read_blob(entry.oid)?,
        false => Vec::new(),
    };
    let content = &blob[..blob.len().min(READ_LIMIT)];
    if looks_binary(content) {
        return Ok(());
    }
    let Some((name, category)) = Language::pick(path, content, READ_LIMIT)
        .map(|language| (language.name(), language.category()))
        .or_else(|| fallback_language(path))
    else {
        return Ok(());
    };
    let name = LanguageName::new(linguist::group(name));
    if !matches!(
        category_of(name.as_str(), category),
        Category::Programming | Category::Markup
    ) {
        return Ok(());
    }
    let slot = sizes.entry(name).or_default();
    *slot = slot.saturating_add_bytes(entry.size);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn janet_is_recognized_without_gengo() {
        assert!(matches!(
            fallback_language("src/main.janet"),
            Some(("Janet", Category::Programming))
        ));
        assert!(fallback_language("main.janet.md").is_none());
    }
}
