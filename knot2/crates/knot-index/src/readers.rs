use std::collections::BTreeSet;
use std::sync::Mutex;

use crate::Resolved;
use crate::intern::{AccountKey, RepoKey};

// both ways so listing an account's repos doesn't scan every repo
pub(crate) struct Readers {
    readers_of: scc::HashMap<RepoKey, BTreeSet<AccountKey>>,
    repos_of: scc::HashMap<AccountKey, BTreeSet<RepoKey>>,
    unknown: scc::HashSet<RepoKey>,
    writing: Mutex<()>,
}

impl Readers {
    pub(crate) fn new() -> Self {
        Self {
            readers_of: scc::HashMap::new(),
            repos_of: scc::HashMap::new(),
            unknown: scc::HashSet::new(),
            writing: Mutex::new(()),
        }
    }

    // `readers` runs under the lock so two syncs can't write out of order
    pub(crate) fn sync(
        &self,
        repo: RepoKey,
        readers: impl FnOnce() -> Resolved<BTreeSet<AccountKey>>,
    ) {
        let _guard = self
            .writing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Resolved::Ready(readers) = readers() else {
            let _ = self.unknown.insert_sync(repo);
            return;
        };
        let _ = self.unknown.remove_sync(&repo);
        self.replace(repo, readers);
    }

    pub(crate) fn drop_repo(&self, repo: RepoKey) {
        let _guard = self
            .writing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = self.unknown.remove_sync(&repo);
        self.replace(repo, BTreeSet::new());
    }

    fn replace(&self, repo: RepoKey, readers: BTreeSet<AccountKey>) {
        let previous = self
            .readers_of
            .read_sync(&repo, |_, readers| readers.clone())
            .unwrap_or_default();
        if readers.is_empty() {
            let _ = self.readers_of.remove_sync(&repo);
        } else {
            self.readers_of.upsert_sync(repo, readers.clone());
        }
        previous.difference(&readers).for_each(|gone| {
            let _ = self.repos_of.remove_if_sync(gone, |repos| {
                repos.remove(&repo);
                repos.is_empty()
            });
        });
        readers.difference(&previous).for_each(|added| {
            self.repos_of
                .entry_sync(*added)
                .or_default()
                .get_mut()
                .insert(repo);
        });
    }

    pub(crate) fn known_repos(&self) -> Vec<RepoKey> {
        let mut repos = self.unknown_repos();
        self.readers_of.iter_sync(|repo, _| {
            repos.push(*repo);
            true
        });
        repos
    }

    pub(crate) fn unknown_repos(&self) -> Vec<RepoKey> {
        let mut repos = Vec::new();
        self.unknown.iter_sync(|repo| {
            repos.push(*repo);
            true
        });
        repos
    }

    pub(crate) fn repos_of(&self, account: AccountKey) -> Vec<RepoKey> {
        self.repos_of
            .read_sync(&account, |_, repos| repos.iter().copied().collect())
            .unwrap_or_default()
    }
}
