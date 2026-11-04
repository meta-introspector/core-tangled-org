use std::collections::BTreeSet;
use std::sync::Mutex;

use knot_cob::{ChangePayload, CobStore, HistoryModel};
use knot_cobs::{SyncerListChange, SyncerListCob};
use knot_git::Repo;
use knot_types::{AccountDid, Syncers};

use crate::IndexError;
use crate::intern::{AccountKey, Interner, RepoKey};

pub(crate) fn read_syncers(git: &Repo) -> Result<Syncers, IndexError> {
    let store = CobStore::new(git);
    let object = match store.list::<SyncerListCob>()?.as_slice() {
        [] => return Ok(Syncers::default()),
        [object] => *object,
        many => {
            return Err(IndexError::Ambiguous {
                type_name: SyncerListChange::type_name(),
                count: many.len(),
            });
        }
    };
    let (state, tip) = store.materialize::<SyncerListCob>(object)?;
    let Some(version) = state.object().and_then(|object| object.version()) else {
        return Ok(Syncers::default());
    };
    let delta = store.changes_of(
        &SyncerListChange::type_name(),
        object,
        HistoryModel::Convergent,
        None,
    )?;
    let decode = |reason: String| IndexError::Decode {
        change: tip,
        type_name: SyncerListChange::type_name(),
        reason,
    };
    let body = delta
        .changes
        .into_iter()
        .rev()
        .filter_map(|change| change.record.into_body())
        .find(|body| body.cid() == version)
        .ok_or_else(|| decode("the live syncer list has no record bytes".to_owned()))?;
    knot_record::syncers::stored_syncers(&body).map_err(decode)
}

// missing from `lists` means not read yet, not an empty list
pub(crate) struct SyncerLists {
    lists: scc::HashMap<RepoKey, Syncers>,
    listed_on: scc::HashMap<AccountKey, BTreeSet<RepoKey>>,
    writing: Mutex<()>,
}

impl SyncerLists {
    pub(crate) fn new() -> Self {
        Self {
            lists: scc::HashMap::new(),
            listed_on: scc::HashMap::new(),
            writing: Mutex::new(()),
        }
    }

    pub(crate) fn get(&self, repo: RepoKey) -> Option<Syncers> {
        self.lists.read_sync(&repo, |_, syncers| syncers.clone())
    }

    pub(crate) fn set(&self, interner: &Interner, repo: RepoKey, syncers: Option<Syncers>) {
        let _guard = self
            .writing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let keys = |syncers: &Syncers| -> BTreeSet<AccountKey> {
            syncers
                .iter()
                .map(|syncer| interner.intern_account(&AccountDid::from(syncer.did())))
                .collect()
        };
        let before = self.get(repo).as_ref().map(keys).unwrap_or_default();
        let after = syncers.as_ref().map(keys).unwrap_or_default();
        match syncers {
            Some(syncers) => {
                self.lists.upsert_sync(repo, syncers);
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
