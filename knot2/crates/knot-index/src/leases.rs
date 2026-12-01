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

// what an allow entry's ttl may ask for
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseBounds {
    pub min: LeaseTtl,
    pub max: LeaseTtl,
}

impl LeaseBounds {
    pub const DEFAULT: Self = Self {
        min: LeaseTtl::from_days(1),
        max: LeaseTtl::from_days(30),
    };

    pub fn contains(self, ttl: Duration) -> bool {
        (self.min.get()..=self.max.get()).contains(&ttl)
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
    pub renewed_at: UnixSeconds,
}

pub(crate) type Pair = (RepoKey, AccountKey);

// a lease only stores when it was last refreshed. the expiry comes from the entry's ttl at
// check time, so a ttl change applies right away
pub(crate) struct ReadLeases {
    // the longest any entry's ttl can be, so pruning never drops a lease that could still be live
    retention: Duration,
    leases: scc::HashMap<Pair, UnixSeconds>,
    unsaved: AtomicBool,
}

impl ReadLeases {
    pub(crate) fn new(retention: Duration) -> Self {
        Self {
            retention,
            leases: scc::HashMap::new(),
            unsaved: AtomicBool::new(false),
        }
    }

    // a refresh within the hour leaves the lease alone, or every page load would rewrite the blob
    pub(crate) fn refresh(&self, pair: Pair, now: UnixSeconds) -> UnixSeconds {
        let (renewed_at, changed) = match self.leases.entry_sync(pair) {
            scc::hash_map::Entry::Occupied(mut occupied) => {
                let age = now.get().saturating_sub(occupied.get().get());
                let recent = (0..RENEW_AFTER_SECS).contains(&age);
                if !recent {
                    *occupied.get_mut() = now.max(*occupied.get());
                }
                (*occupied.get(), !recent)
            }
            scc::hash_map::Entry::Vacant(vacant) => {
                vacant.insert_entry(now);
                (now, true)
            }
        };
        if changed {
            self.unsaved.store(true, Ordering::Release);
        }
        renewed_at
    }

    pub(crate) fn renewed_at(&self, pair: Pair) -> Option<UnixSeconds> {
        self.leases.read_sync(&pair, |_, renewed_at| *renewed_at)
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

    pub(crate) fn held(&self) -> Vec<(Pair, UnixSeconds)> {
        let mut held = Vec::new();
        self.leases.iter_sync(|pair, renewed_at| {
            held.push((*pair, *renewed_at));
            true
        });
        held
    }

    fn possibly_live(&self, renewed_at: UnixSeconds, now: UnixSeconds) -> bool {
        renewed_at.saturating_add_secs(whole_secs(self.retention)) > now
    }

    pub(crate) fn load(&self, interner: &Interner, records: Vec<LeaseRecord>, now: UnixSeconds) {
        records
            .into_iter()
            .filter(|record| self.possibly_live(record.renewed_at, now))
            .for_each(|record| {
                let pair = (
                    interner.intern_repo(&record.repo),
                    interner.intern_account(&record.indexer.into()),
                );
                self.leases.upsert_sync(pair, record.renewed_at);
            });
    }

    pub(crate) fn take_unsaved(
        &self,
        interner: &Interner,
        now: UnixSeconds,
    ) -> Option<Vec<LeaseRecord>> {
        self.leases
            .retain_sync(|_, renewed_at| self.possibly_live(*renewed_at, now));
        if !self.unsaved.swap(false, Ordering::AcqRel) {
            return None;
        }
        let mut records = Vec::new();
        self.leases.iter_sync(|(repo, indexer), renewed_at| {
            records.push(LeaseRecord {
                repo: interner.resolve_repo(*repo),
                indexer: interner.resolve_account(*indexer).into(),
                renewed_at: *renewed_at,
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
