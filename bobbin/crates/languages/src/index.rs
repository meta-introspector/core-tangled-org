use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gix_hash::ObjectId;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::did::Did;
use parking_lot::RwLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LanguageId(u32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    pub name: SmolStr,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RepoLanguages {
    pub commit: ObjectId,
    pub sizes: Box<[(LanguageId, i64)]>,
}

impl RepoLanguages {
    pub fn primary(&self) -> Option<LanguageId> {
        self.sizes.first().map(|(id, _)| *id)
    }
}

#[derive(Default)]
struct Interner {
    ids: HashMap<SmolStr, LanguageId>,
    languages: Vec<Language>,
}

impl Interner {
    fn intern(&mut self, name: &str) -> LanguageId {
        if let Some(id) = self.ids.get(name) {
            return *id;
        }
        let id =
            LanguageId(u32::try_from(self.languages.len()).expect("fewer than 2^32 languages"));
        let name = SmolStr::new(name);
        self.languages.push(Language { name: name.clone() });
        self.ids.insert(name, id);
        id
    }

    fn named(&self, name: &str) -> Option<LanguageId> {
        self.ids
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, id)| *id)
    }
}

#[derive(Default)]
struct ReposByLanguage(HashMap<LanguageId, HashSet<Did>>);

impl ReposByLanguage {
    fn insert(&mut self, language: LanguageId, repo: &Did) {
        self.0.entry(language).or_default().insert(repo.clone());
    }

    fn remove(&mut self, language: LanguageId, repo: &Did) {
        if let Entry::Occupied(mut repos) = self.0.entry(language) {
            repos.get_mut().remove(repo);
            if repos.get().is_empty() {
                repos.remove();
            }
        }
    }

    fn repos<'a>(&'a self, languages: &'a [LanguageId]) -> impl Iterator<Item = &'a Did> {
        languages.iter().filter_map(|id| self.0.get(id)).flatten()
    }
}

pub fn rank_languages<N: Ord>(sizes: &mut Vec<(N, i64)>) {
    sizes.retain(|(_, size)| *size > 0);
    sizes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
}

#[derive(Default)]
pub struct LanguageIndex {
    interner: RwLock<Interner>,
    repos: scc::HashMap<Did, Arc<RepoLanguages>>,
    by_primary: RwLock<ReposByLanguage>,
}

impl LanguageIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply<'a>(
        &self,
        repo: &Did,
        commit: ObjectId,
        sizes: impl IntoIterator<Item = (&'a str, i64)>,
    ) -> Arc<RepoLanguages> {
        let mut sizes: Vec<_> = sizes.into_iter().collect();
        rank_languages(&mut sizes);
        let sizes = {
            let mut interner = self.interner.write();
            sizes
                .into_iter()
                .map(|(name, size)| (interner.intern(name), size))
                .collect()
        };
        let entry = Arc::new(RepoLanguages { commit, sizes });
        let mut by_primary = self.by_primary.write();
        let previous = self
            .repos
            .upsert_sync(repo.clone(), Arc::clone(&entry))
            .and_then(|old| old.primary());
        if previous != entry.primary() {
            if let Some(previous) = previous {
                by_primary.remove(previous, repo);
            }
            if let Some(primary) = entry.primary() {
                by_primary.insert(primary, repo);
            }
        }
        entry
    }

    pub fn remove(&self, repo: &Did) -> bool {
        let mut by_primary = self.by_primary.write();
        let Some((_, old)) = self.repos.remove_sync(repo) else {
            return false;
        };
        if let Some(primary) = old.primary() {
            by_primary.remove(primary, repo);
        }
        true
    }

    pub fn repos_with_primary<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Vec<Did> {
        let ids: Vec<LanguageId> = {
            let interner = self.interner.read();
            names
                .into_iter()
                .filter_map(|name| interner.named(name))
                .collect()
        };
        self.by_primary.read().repos(&ids).cloned().collect()
    }

    /// repos whose primary language is named in every one of the lists
    pub fn repos_with_primary_in_all<'a, L>(&self, lists: impl IntoIterator<Item = L>) -> Vec<Did>
    where
        L: IntoIterator<Item = &'a str>,
    {
        let ids: Vec<LanguageId> = {
            let interner = self.interner.read();
            let mut lists = lists.into_iter().map(|names| {
                names
                    .into_iter()
                    .filter_map(|name| interner.named(name))
                    .collect::<HashSet<_>>()
            });
            let Some(first) = lists.next() else {
                return Vec::new();
            };
            lists
                .fold(first, |kept, ids| &kept & &ids)
                .into_iter()
                .collect()
        };
        self.by_primary.read().repos(&ids).cloned().collect()
    }

    pub fn get(&self, repo: &Did) -> Option<Arc<RepoLanguages>> {
        self.repos.read_sync(repo, |_, entry| Arc::clone(entry))
    }

    pub fn commit(&self, repo: &Did) -> Option<ObjectId> {
        self.repos.read_sync(repo, |_, entry| entry.commit)
    }

    pub fn primary(&self, repo: &Did) -> Option<Language> {
        self.get(repo)?.primary().map(|id| self.language(id))
    }

    pub fn languages(&self, repo: &Did) -> Option<Vec<(Language, i64)>> {
        let entry = self.get(repo)?;
        let interner = self.interner.read();
        Some(
            entry
                .sizes
                .iter()
                .map(|(id, size)| (interner.languages[id.0 as usize].clone(), *size))
                .collect(),
        )
    }

    pub fn language(&self, id: LanguageId) -> Language {
        self.interner.read().languages[id.0 as usize].clone()
    }

    pub fn len(&self) -> usize {
        self.repos.len()
    }

    pub fn is_empty(&self) -> bool {
        self.repos.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{did, oid};

    #[test]
    fn languages_are_kept_largest_first_without_empty_ones() {
        let (index, repo) = (LanguageIndex::new(), did("repo"));
        index.apply(
            &repo,
            oid('a'),
            [("Go", 10), ("Rust", 30), ("Nix", 0), ("C", 10)],
        );
        let names: Vec<_> = index
            .languages(&repo)
            .unwrap()
            .into_iter()
            .map(|(language, size)| (language.name, size))
            .collect();
        assert_eq!(
            names,
            [("Rust".into(), 30), ("C".into(), 10), ("Go".into(), 10)]
        );
        assert_eq!(index.primary(&repo).unwrap().name, "Rust");
        assert_eq!(index.commit(&repo), Some(oid('a')));
    }

    #[test]
    fn applying_again_replaces_the_previous_commit() {
        let (index, repo) = (LanguageIndex::new(), did("repo"));
        index.apply(&repo, oid('a'), [("Go", 10)]);
        index.apply(&repo, oid('b'), [("Rust", 5)]);
        assert_eq!(index.commit(&repo), Some(oid('b')));
        assert_eq!(index.primary(&repo).unwrap().name, "Rust");
        assert_eq!(index.len(), 1);
    }

    #[test]
    fn repos_share_interned_languages() {
        let index = LanguageIndex::new();
        let a = index.apply(&did("a"), oid('a'), [("Rust", 1)]);
        let b = index.apply(&did("b"), oid('b'), [("Rust", 2)]);
        assert_eq!(a.primary(), b.primary());
    }

    #[test]
    fn repos_are_found_by_primary_language_in_any_case() {
        let index = LanguageIndex::new();
        index.apply(&did("a"), oid('a'), [("Rust", 10), ("Go", 1)]);
        index.apply(&did("b"), oid('b'), [("Go", 10), ("Rust", 1)]);
        index.apply(&did("c"), oid('c'), [("Rust", 3)]);
        let mut rust = index.repos_with_primary(["rust"]);
        rust.sort();
        assert_eq!(rust, [did("a"), did("c")]);
        assert_eq!(index.repos_with_primary(["Go", "Nope"]), [did("b")]);

        index.apply(&did("a"), oid('d'), [("Go", 10)]);
        assert_eq!(index.repos_with_primary(["Rust"]), [did("c")]);
        assert!(index.remove(&did("c")));
        assert!(index.repos_with_primary(["Rust"]).is_empty());
    }

    #[test]
    fn repos_are_found_by_a_primary_language_every_list_names() {
        let index = LanguageIndex::new();
        index.apply(&did("a"), oid('a'), [("Rust", 10)]);
        index.apply(&did("b"), oid('b'), [("Go", 10)]);
        assert_eq!(
            index.repos_with_primary_in_all([["Rust", "Go"], ["go", "OCaml"]]),
            [did("b")]
        );
        assert!(
            index
                .repos_with_primary_in_all([["Rust"], ["Go"]])
                .is_empty()
        );
        assert_eq!(
            index.repos_with_primary_in_all([["Nope", "RUST"]]),
            [did("a")]
        );
        assert!(index.repos_with_primary_in_all([["Nope"]]).is_empty());
    }

    #[test]
    fn a_repo_without_languages_has_no_primary() {
        let (index, repo) = (LanguageIndex::new(), did("repo"));
        index.apply(&repo, oid('a'), []);
        assert_eq!(index.commit(&repo), Some(oid('a')));
        assert!(index.primary(&repo).is_none());
        assert!(index.remove(&repo));
        assert!(index.get(&repo).is_none());
    }
}
