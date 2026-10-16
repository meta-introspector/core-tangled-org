use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use knot_types::{AccountDid, RepoDid, UnixSeconds};

use crate::Resolved;
use crate::intern::{AccountKey, Interner, RepoKey};
use crate::whole_secs;

const RENEW_AFTER_SECS: i64 = 3_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseTtl(Duration);

impl LeaseTtl {
    pub const DEFAULT: Self = Self::from_days(3);

    pub const fn from_days(days: u32) -> Self {
        Self(Duration::from_secs(days as u64 * 86_400))
    }

    pub const fn get(self) -> Duration {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoveredRepos {
    pub live: Vec<(RepoDid, UnixSeconds)>,
    pub unknown: Vec<RepoDid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseRecord {
    pub account: AccountDid,
    pub expires_at: UnixSeconds,
    pub renewed_at: UnixSeconds,
}

#[derive(Debug, Clone, Copy)]
struct Lease {
    expires_at: UnixSeconds,
    renewed_at: UnixSeconds,
}

pub(crate) struct ReadLeases {
    ttl: LeaseTtl,
    leases: scc::HashMap<AccountKey, Lease>,
    repos_of: scc::HashMap<AccountKey, BTreeSet<RepoKey>>,
    members_of: scc::HashMap<RepoKey, BTreeSet<AccountKey>>,
    unknown: scc::HashSet<RepoKey>,
    membership: Mutex<()>,
    unsaved: AtomicBool,
}

impl ReadLeases {
    pub(crate) fn new(ttl: LeaseTtl) -> Self {
        Self {
            ttl,
            leases: scc::HashMap::new(),
            repos_of: scc::HashMap::new(),
            members_of: scc::HashMap::new(),
            unknown: scc::HashSet::new(),
            membership: Mutex::new(()),
            unsaved: AtomicBool::new(false),
        }
    }

    // call `members` while holding the lock so two syncs can't write out of order
    pub(crate) fn sync(
        &self,
        repo: RepoKey,
        members: impl FnOnce() -> Resolved<BTreeSet<AccountKey>>,
    ) {
        let _guard = self
            .membership
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Resolved::Ready(members) = members() else {
            let _ = self.unknown.insert_sync(repo);
            return;
        };
        let _ = self.unknown.remove_sync(&repo);
        let previous = self
            .members_of
            .read_sync(&repo, |_, members| members.clone())
            .unwrap_or_default();
        if members.is_empty() {
            let _ = self.members_of.remove_sync(&repo);
        } else {
            self.members_of.upsert_sync(repo, members.clone());
        }
        previous.difference(&members).for_each(|gone| {
            let _ = self.repos_of.remove_if_sync(gone, |repos| {
                repos.remove(&repo);
                repos.is_empty()
            });
        });
        members.difference(&previous).for_each(|added| {
            self.repos_of
                .entry_sync(*added)
                .or_default()
                .get_mut()
                .insert(repo);
        });
    }

    pub(crate) fn repos_with_members(&self) -> Vec<RepoKey> {
        let mut repos = self.unknown_repos();
        self.members_of.iter_sync(|repo, _| {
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

    pub(crate) fn renew(&self, interner: &Interner, account: &AccountDid, now: UnixSeconds) {
        let Some(key) = interner.account(account) else {
            return;
        };
        if !self.repos_of.contains_sync(&key) {
            return;
        }
        let fresh = Lease {
            expires_at: now.saturating_add_secs(whole_secs(self.ttl.get())),
            renewed_at: now,
        };
        let renewed = match self.leases.entry_sync(key) {
            scc::hash_map::Entry::Occupied(mut occupied) => {
                let age = now.get().saturating_sub(occupied.get().renewed_at.get());
                let recent = (0..RENEW_AFTER_SECS).contains(&age);
                if !recent {
                    *occupied.get_mut() = Lease {
                        expires_at: fresh.expires_at.max(occupied.get().expires_at),
                        ..fresh
                    };
                }
                !recent
            }
            scc::hash_map::Entry::Vacant(vacant) => {
                vacant.insert_entry(fresh);
                true
            }
        };
        if renewed {
            self.unsaved.store(true, Ordering::Release);
        }
    }

    pub(crate) fn expiry(&self, interner: &Interner, account: &AccountDid) -> Option<UnixSeconds> {
        let key = interner.account(account)?;
        self.leases.read_sync(&key, |_, lease| lease.expires_at)
    }

    pub(crate) fn live(&self, now: UnixSeconds) -> Vec<(AccountKey, UnixSeconds)> {
        let mut live = Vec::new();
        self.leases.iter_sync(|account, lease| {
            if lease.expires_at > now {
                live.push((*account, lease.expires_at));
            }
            true
        });
        live
    }

    pub(crate) fn load(&self, interner: &Interner, records: Vec<LeaseRecord>, now: UnixSeconds) {
        records
            .into_iter()
            .filter(|record| record.expires_at > now)
            .for_each(|record| {
                self.leases.upsert_sync(
                    interner.intern_account(&record.account),
                    Lease {
                        expires_at: record.expires_at,
                        renewed_at: record.renewed_at,
                    },
                );
            });
    }

    pub(crate) fn take_unsaved(
        &self,
        interner: &Interner,
        now: UnixSeconds,
    ) -> Option<Vec<LeaseRecord>> {
        self.leases.retain_sync(|_, lease| lease.expires_at > now);
        if !self.unsaved.swap(false, Ordering::AcqRel) {
            return None;
        }
        let mut records = Vec::new();
        self.leases.iter_sync(|account, lease| {
            records.push(LeaseRecord {
                account: interner.resolve_account(*account),
                expires_at: lease.expires_at,
                renewed_at: lease.renewed_at,
            });
            true
        });
        records.sort_by(|left, right| left.account.cmp(&right.account));
        Some(records)
    }

    pub(crate) fn mark_unsaved(&self) {
        self.unsaved.store(true, Ordering::Release);
    }
}
