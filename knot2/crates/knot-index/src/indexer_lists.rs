use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use knot_cob::{ChangePayload, CobStore, HistoryModel};
use knot_cobs::{
    IndexerAllow, IndexerAllowCob, IndexerBlocks, IndexerBlocksCob, SocialBody, SocialChange,
    SocialCob, SocialObject,
};
use knot_git::Repo;
use knot_types::{AccountDid, ChangeId, CobId, Indexer, RecordBody, ServiceDid, TypeName};

use crate::IndexError;
use crate::intern::{AccountKey, Interner, RepoKey};

// an allow entry as written, whose editor may no longer have access
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) indexer: Indexer,
    pub(crate) editor: AccountDid,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RepoIndexers {
    entries: Vec<Entry>,
    blocked: Vec<ServiceDid>,
}

impl RepoIndexers {
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn blocked(&self) -> &[ServiceDid] {
        &self.blocked
    }
}

struct Live {
    object: SocialObject,
    body: RecordBody,
    tip: ChangeId,
}

fn live<B: SocialBody>(store: &CobStore, object: CobId) -> Result<Option<Live>, IndexError> {
    let (state, tip) = store.materialize::<SocialCob<B>>(object)?;
    let Some((live, version)) = state
        .object()
        .and_then(|live| Some((live, live.version()?)))
    else {
        return Ok(None);
    };
    let type_name = SocialChange::<B>::type_name();
    let delta = store.changes_of(&type_name, object, HistoryModel::Convergent, None)?;
    let body = delta
        .changes
        .into_iter()
        .rev()
        .filter_map(|change| change.record.into_body())
        .find(|body| body.cid() == version)
        .ok_or_else(|| IndexError::Decode {
            change: tip,
            type_name,
            reason: "the live record has no bytes".to_owned(),
        })?;
    Ok(Some(Live {
        object: live.clone(),
        body,
        tip,
    }))
}

fn decoding(live: &Live, type_name: TypeName) -> impl Fn(String) -> IndexError {
    let change = live.tip;
    move |reason| IndexError::Decode {
        change,
        type_name: type_name.clone(),
        reason,
    }
}

fn read_entries(store: &CobStore) -> Result<Vec<Entry>, IndexError> {
    let mut entries: Vec<Entry> = Vec::new();
    for object in store.list::<IndexerAllowCob>()? {
        let Some(live) = live::<IndexerAllow>(store, object)? else {
            continue;
        };
        let decode = decoding(&live, SocialChange::<IndexerAllow>::type_name());
        let did = ServiceDid::new(live.object.address().rkey().as_str())
            .map_err(|error| decode(error.to_string()))?;
        if entries.iter().any(|entry| *entry.indexer.did() == did) {
            return Err(decode(format!("{did} has two live allow entries")));
        }
        let indexer = knot_record::indexers::stored_allow(&live.body)
            .and_then(|terms| terms.for_indexer(did).map_err(|error| error.to_string()))
            .map_err(&decode)?;
        entries.push(Entry {
            indexer,
            editor: live.object.editor().clone(),
        });
    }
    entries.sort_by(|a, b| a.indexer.did().cmp(b.indexer.did()));
    Ok(entries)
}

fn read_blocked(store: &CobStore) -> Result<Vec<ServiceDid>, IndexError> {
    let object = match store.list::<IndexerBlocksCob>()?.as_slice() {
        [] => return Ok(Vec::new()),
        [object] => *object,
        many => {
            return Err(IndexError::Ambiguous {
                type_name: SocialChange::<IndexerBlocks>::type_name(),
                count: many.len(),
            });
        }
    };
    let Some(live) = live::<IndexerBlocks>(store, object)? else {
        return Ok(Vec::new());
    };
    knot_record::indexers::stored_blocks(&live.body)
        .map_err(decoding(&live, SocialChange::<IndexerBlocks>::type_name()))
}

pub(crate) fn read_indexers(git: &Repo) -> Result<RepoIndexers, IndexError> {
    let store = CobStore::new(git);
    Ok(RepoIndexers {
        entries: read_entries(&store)?,
        blocked: read_blocked(&store)?,
    })
}

// missing from `repos` means not read yet, not an empty list
pub(crate) struct IndexerLists {
    repos: scc::HashMap<RepoKey, RepoIndexers>,
    listed_on: scc::HashMap<AccountKey, BTreeSet<RepoKey>>,
    writing: Mutex<HashMap<RepoKey, u64>>,
    tickets: AtomicU64,
}

impl IndexerLists {
    pub(crate) fn new() -> Self {
        Self {
            repos: scc::HashMap::new(),
            listed_on: scc::HashMap::new(),
            writing: Mutex::new(HashMap::new()),
            tickets: AtomicU64::new(0),
        }
    }

    // take the ticket before reading the disk, or a stale read can win with a newer ticket
    pub(crate) fn ticket(&self) -> u64 {
        self.tickets.fetch_add(1, Ordering::AcqRel)
    }

    pub(crate) fn contains(&self, repo: RepoKey) -> bool {
        self.repos.contains_sync(&repo)
    }

    pub(crate) fn get(&self, repo: RepoKey) -> Option<RepoIndexers> {
        self.repos.read_sync(&repo, |_, lists| lists.clone())
    }

    pub(crate) fn unblocked_entry(&self, repo: RepoKey, did: &AccountDid) -> Option<Option<Entry>> {
        self.repos.read_sync(&repo, |_, lists| {
            lists
                .entries
                .iter()
                .find(|entry| entry.indexer.did().is(did))
                .filter(|entry| !lists.blocked.contains(entry.indexer.did()))
                .cloned()
        })
    }

    pub(crate) fn set(
        &self,
        interner: &Interner,
        repo: RepoKey,
        ticket: u64,
        lists: Option<RepoIndexers>,
    ) {
        let mut newest = self
            .writing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if newest.get(&repo).is_some_and(|newest| *newest > ticket) {
            return;
        }
        newest.insert(repo, ticket);
        let keys = |lists: &RepoIndexers| -> BTreeSet<AccountKey> {
            lists
                .entries
                .iter()
                .map(|entry| interner.intern_account(&AccountDid::from(entry.indexer.did())))
                .collect()
        };
        let before = self
            .repos
            .read_sync(&repo, |_, lists| keys(lists))
            .unwrap_or_default();
        let after = lists.as_ref().map(keys).unwrap_or_default();
        match lists {
            Some(lists) => {
                self.repos.upsert_sync(repo, lists);
            }
            None => {
                let _ = self.repos.remove_sync(&repo);
            }
        }
        #[cfg(test)]
        crate::schedules::checkpoint(crate::schedules::Point::ListPublished);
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

    // `_newest` has to live until `work` returns, or a set can land mid check
    pub(crate) fn unchanged<T>(&self, work: impl FnOnce() -> T) -> T {
        let _newest = self
            .writing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        work()
    }

    pub(crate) fn repos_listing(&self, account: AccountKey) -> Vec<RepoKey> {
        self.listed_on
            .read_sync(&account, |_, repos| repos.iter().copied().collect())
            .unwrap_or_default()
    }
}
