use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use knot_cob2::{Address, Store};
use knot_cobs::{Editor, IndexerAllow, IndexerBlocks, SocialBody};
use knot_git::Repo;
use knot_record::indexers::{BLOCKS_RKEY, stored_allow, stored_blocks};
use knot_types::{AccountDid, Indexer, Nsid, RecordBody, Rkey, ServiceDid};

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

fn nsid<B: SocialBody>() -> Nsid {
    Nsid::new_static(B::COLLECTION).expect("A social collection is an nsid")
}

fn body(bytes: Vec<u8>) -> Result<RecordBody, IndexError> {
    RecordBody::new(bytes).map_err(|error| IndexError::Chain(error.to_string()))
}

fn read_entries(store: &Store) -> Result<Vec<Entry>, IndexError> {
    let mut entries = Vec::new();
    for (rkey, bytes) in store.records_at_tip(&nsid::<IndexerAllow>())? {
        let body = body(bytes)?;
        if body.is_tombstone() {
            continue;
        }
        let invalid = |reason: String| {
            IndexError::Chain(format!(
                "the indexer allow entry {rkey} doesn't read: {reason}"
            ))
        };
        let did = ServiceDid::new(rkey.as_str()).map_err(|error| invalid(error.to_string()))?;
        let indexer = stored_allow(&body)
            .and_then(|terms| terms.for_indexer(did).map_err(|error| error.to_string()))
            .map_err(invalid)?;
        let editor = serde_ipld_dagcbor::from_slice::<Editor>(body.as_bytes())
            .map_err(|error| invalid(error.to_string()))?
            .editor
            .ok_or_else(|| invalid("it names no editor".to_owned()))?;
        entries.push(Entry { indexer, editor });
    }
    entries.sort_by(|a, b| a.indexer.did().cmp(b.indexer.did()));
    Ok(entries)
}

fn read_blocked(store: &Store) -> Result<Vec<ServiceDid>, IndexError> {
    let address = Address::new(
        nsid::<IndexerBlocks>(),
        Rkey::new_static(BLOCKS_RKEY).expect("The blocks rkey is an rkey"),
    );
    let Some(bytes) = store.record_bytes_at_tip(&address)? else {
        return Ok(Vec::new());
    };
    let body = body(bytes)?;
    if body.is_tombstone() {
        return Ok(Vec::new());
    }
    stored_blocks(&body)
        .map_err(|reason| IndexError::Chain(format!("the indexer blocks don't read: {reason}")))
}

pub(crate) fn read_indexers(git: &Repo) -> Result<RepoIndexers, IndexError> {
    let store = Store::open(git.git().clone());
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
