use std::collections::BTreeSet;
use std::sync::Mutex;

use knot_cob::{ChangePayload, CobStore, HistoryModel};
use knot_cobs::{IndexerListChange, IndexerListCob};
use knot_git::Repo;
use knot_types::{AccountDid, Indexers};

use crate::IndexError;
use crate::intern::{AccountKey, Interner, RepoKey};

pub(crate) fn read_indexers(git: &Repo) -> Result<Indexers, IndexError> {
    let store = CobStore::new(git);
    let object = match store.list::<IndexerListCob>()?.as_slice() {
        [] => return Ok(Indexers::default()),
        [object] => *object,
        many => {
            return Err(IndexError::Ambiguous {
                type_name: IndexerListChange::type_name(),
                count: many.len(),
            });
        }
    };
    let (state, tip) = store.materialize::<IndexerListCob>(object)?;
    let Some(version) = state.object().and_then(|object| object.version()) else {
        return Ok(Indexers::default());
    };
    let delta = store.changes_of(
        &IndexerListChange::type_name(),
        object,
        HistoryModel::Convergent,
        None,
    )?;
    let decode = |reason: String| IndexError::Decode {
        change: tip,
        type_name: IndexerListChange::type_name(),
        reason,
    };
    let body = delta
        .changes
        .into_iter()
        .rev()
        .filter_map(|change| change.record.into_body())
        .find(|body| body.cid() == version)
        .ok_or_else(|| decode("the live indexer list has no record bytes".to_owned()))?;
    knot_record::indexers::stored_indexers(&body).map_err(decode)
}

// missing from `lists` means not read yet, not an empty list
pub(crate) struct IndexerLists {
    lists: scc::HashMap<RepoKey, Indexers>,
    listed_on: scc::HashMap<AccountKey, BTreeSet<RepoKey>>,
    writing: Mutex<()>,
}

impl IndexerLists {
    pub(crate) fn new() -> Self {
        Self {
            lists: scc::HashMap::new(),
            listed_on: scc::HashMap::new(),
            writing: Mutex::new(()),
        }
    }

    pub(crate) fn get(&self, repo: RepoKey) -> Option<Indexers> {
        self.lists.read_sync(&repo, |_, indexers| indexers.clone())
    }

    pub(crate) fn set(&self, interner: &Interner, repo: RepoKey, indexers: Option<Indexers>) {
        let _guard = self
            .writing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let keys = |indexers: &Indexers| -> BTreeSet<AccountKey> {
            indexers
                .iter()
                .map(|indexer| interner.intern_account(&AccountDid::from(indexer.did())))
                .collect()
        };
        let before = self.get(repo).as_ref().map(keys).unwrap_or_default();
        let after = indexers.as_ref().map(keys).unwrap_or_default();
        match indexers {
            Some(indexers) => {
                self.lists.upsert_sync(repo, indexers);
            }
            None => {
                let _ = self.lists.remove_sync(&repo);
            }
        }
        before.difference(&after).for_each(|gone| {
            let _ = self.listed_on.remove_if_sync(gone, |repos| {
                repos.remove(&repo);
                repos.is_empty()
            });
        });
        after.difference(&before).for_each(|added| {
            self.listed_on
                .entry_sync(*added)
                .or_default()
                .get_mut()
                .insert(repo);
        });
    }

    pub(crate) fn repos_listing(&self, account: AccountKey) -> Vec<RepoKey> {
        self.listed_on
            .read_sync(&account, |_, repos| repos.iter().copied().collect())
            .unwrap_or_default()
    }
}
