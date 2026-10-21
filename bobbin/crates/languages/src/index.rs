use std::collections::HashMap;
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
}

#[derive(Default)]
pub struct LanguageIndex {
    interner: RwLock<Interner>,
    repos: scc::HashMap<Did, Arc<RepoLanguages>>,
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
        let mut sizes: Vec<(&str, i64)> = sizes.into_iter().filter(|(_, size)| *size > 0).collect();
        sizes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        let sizes = {
            let mut interner = self.interner.write();
            sizes
                .into_iter()
                .map(|(name, size)| (interner.intern(name), size))
                .collect()
        };
        let entry = Arc::new(RepoLanguages { commit, sizes });
        self.repos.upsert_sync(repo.clone(), Arc::clone(&entry));
        entry
    }

    pub fn remove(&self, repo: &Did) -> bool {
        self.repos.remove_sync(repo).is_some()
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
    fn a_repo_without_languages_has_no_primary() {
        let (index, repo) = (LanguageIndex::new(), did("repo"));
        index.apply(&repo, oid('a'), []);
        assert_eq!(index.commit(&repo), Some(oid('a')));
        assert!(index.primary(&repo).is_none());
        assert!(index.remove(&repo));
        assert!(index.get(&repo).is_none());
    }
}
