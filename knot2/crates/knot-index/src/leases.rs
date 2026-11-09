use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use knot_types::{RepoDid, ServiceDid, UnixSeconds};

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
pub struct CoveredPairs {
    pub live: Vec<(RepoDid, ServiceDid, UnixSeconds)>,
    // can't tell if these still count because their indexer list won't load
    pub unknown: Vec<(RepoDid, ServiceDid)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseRecord {
    pub repo: RepoDid,
    pub indexer: ServiceDid,
    pub expires_at: UnixSeconds,
    pub renewed_at: UnixSeconds,
}

#[derive(Debug, Clone, Copy)]
struct Lease {
    expires_at: UnixSeconds,
    renewed_at: UnixSeconds,
}

pub(crate) type Pair = (RepoKey, AccountKey);

pub(crate) struct ReadLeases {
    ttl: LeaseTtl,
    leases: scc::HashMap<Pair, Lease>,
    unsaved: AtomicBool,
}

impl ReadLeases {
    pub(crate) fn new(ttl: LeaseTtl) -> Self {
        Self {
            ttl,
            leases: scc::HashMap::new(),
            unsaved: AtomicBool::new(false),
        }
    }

    // a refresh within the hour leaves the lease alone, or every page load would rewrite the blob
    pub(crate) fn refresh(&self, pair: Pair, now: UnixSeconds) -> UnixSeconds {
        let fresh = Lease {
            expires_at: now.saturating_add_secs(whole_secs(self.ttl.get())),
            renewed_at: now,
        };
        let (expiry, renewed) = match self.leases.entry_sync(pair) {
            scc::hash_map::Entry::Occupied(mut occupied) => {
                let age = now.get().saturating_sub(occupied.get().renewed_at.get());
                let recent = (0..RENEW_AFTER_SECS).contains(&age);
                if !recent {
                    *occupied.get_mut() = Lease {
                        expires_at: fresh.expires_at.max(occupied.get().expires_at),
                        ..fresh
                    };
                }
                (occupied.get().expires_at, !recent)
            }
            scc::hash_map::Entry::Vacant(vacant) => {
                vacant.insert_entry(fresh);
                (fresh.expires_at, true)
            }
        };
        if renewed {
            self.unsaved.store(true, Ordering::Release);
        }
        expiry
    }

    pub(crate) fn expiry(&self, pair: Pair) -> Option<UnixSeconds> {
        self.leases.read_sync(&pair, |_, lease| lease.expires_at)
    }

    pub(crate) fn drop_pair(&self, pair: Pair) -> bool {
        let dropped = self.leases.remove_sync(&pair).is_some();
        if dropped {
            self.unsaved.store(true, Ordering::Release);
        }
        dropped
    }

    pub(crate) fn drop_repo(&self, repo: RepoKey) {
        let before = self.leases.len();
        self.leases.retain_sync(|(leased, _), _| *leased != repo);
        if self.leases.len() != before {
            self.unsaved.store(true, Ordering::Release);
        }
    }

    pub(crate) fn live(&self, now: UnixSeconds) -> Vec<(Pair, UnixSeconds)> {
        let mut live = Vec::new();
        self.leases.iter_sync(|pair, lease| {
            if lease.expires_at > now {
                live.push((*pair, lease.expires_at));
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
                let pair = (
                    interner.intern_repo(&record.repo),
                    interner.intern_account(&record.indexer.into()),
                );
                self.leases.upsert_sync(
                    pair,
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
        self.leases.iter_sync(|(repo, indexer), lease| {
            records.push(LeaseRecord {
                repo: interner.resolve_repo(*repo),
                indexer: interner.resolve_account(*indexer).into(),
                expires_at: lease.expires_at,
                renewed_at: lease.renewed_at,
            });
            true
        });
        records
            .sort_by(|left, right| (&left.repo, &left.indexer).cmp(&(&right.repo, &right.indexer)));
        Some(records)
    }

    pub(crate) fn mark_unsaved(&self) {
        self.unsaved.store(true, Ordering::Release);
    }
}
