use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::num::NonZeroU32;
use std::sync::{RwLock, RwLockReadGuard};

use bobbin_runtime::RuntimeHasher;
use smallvec::SmallVec;

use crate::{
    AuthorId, BucketKey, EdgeKeyId, InlineKeys, PageLimit, PageStart, PageToken, SortDir, SourceId,
    StateKind, TotalCount, estimated_hashmap_heap_bytes,
};

#[derive(Clone, Copy)]
pub(crate) struct ProjectedState<K> {
    pub key: EdgeKeyId,
    pub kind: K,
    pub author: Option<AuthorId>,
    pub micros: u64,
}

#[derive(Default)]
enum AuthorCounts {
    #[default]
    Empty,
    One(AuthorId, NonZeroU32),
    // keep empty and single-author slots at 16 bytes instead of carrying hashmap inline
    #[expect(clippy::box_collection)]
    Many(Box<HashMap<AuthorId, NonZeroU32, RuntimeHasher>>),
}

impl AuthorCounts {
    fn len(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::One(..) => 1,
            Self::Many(authors) => authors.len(),
        }
    }

    fn insert(&mut self, author: AuthorId, hasher: &RuntimeHasher) {
        match self {
            Self::Empty => *self = Self::One(author, NonZeroU32::MIN),
            Self::One(id, count) if *id == author => *count = count.saturating_add(1),
            Self::One(id, count) => {
                let mut authors = HashMap::with_hasher(hasher.clone());
                authors.insert(*id, *count);
                authors.insert(author, NonZeroU32::MIN);
                *self = Self::Many(Box::new(authors));
            }
            Self::Many(authors) => {
                authors
                    .entry(author)
                    .and_modify(|c| *c = c.saturating_add(1))
                    .or_insert(NonZeroU32::MIN);
            }
        }
    }

    fn remove(&mut self, author: AuthorId) {
        match self {
            Self::One(id, count) if *id == author => {
                if let Some(next) = NonZeroU32::new(count.get() - 1) {
                    *count = next;
                } else {
                    *self = Self::Empty;
                }
            }
            Self::Many(authors) => {
                if let Entry::Occupied(mut entry) = authors.entry(author) {
                    if let Some(next) = NonZeroU32::new(entry.get().get() - 1) {
                        entry.insert(next);
                    } else {
                        entry.remove();
                    }
                }
                if authors.len() == 1 {
                    let (&id, &count) = authors.iter().next().unwrap();
                    *self = Self::One(id, count);
                }
            }
            _ => {}
        }
    }

    fn heap_bytes(&self) -> u64 {
        match self {
            Self::Many(authors) => {
                std::mem::size_of_val(authors.as_ref()) as u64
                    + estimated_hashmap_heap_bytes(authors)
            }
            _ => 0,
        }
    }
}

#[derive(Default)]
struct ViewBucket {
    keys: InlineKeys,
    authors: AuthorCounts,
}

struct StateViewInner<K> {
    projected: HashMap<SourceId, SmallVec<[ProjectedState<K>; 1]>, RuntimeHasher>,
    buckets: HashMap<(EdgeKeyId, K), ViewBucket, RuntimeHasher>,
}

pub(crate) struct ViewPage {
    pub keys: Vec<BucketKey>,
    pub next: Option<PageToken>,
    pub total: TotalCount,
}
impl ViewPage {
    pub(crate) fn collect(
        total: usize,
        keys: impl Iterator<Item = BucketKey>,
        limit: PageLimit,
    ) -> Self {
        let limit = limit.get() as usize;
        let mut keys: Vec<_> = keys.take(limit + 1).collect();
        let next = if keys.len() > limit {
            keys.truncate(limit);
            keys.last().map(|key| key.token())
        } else {
            None
        };
        Self {
            keys,
            next,
            total: TotalCount::from(total),
        }
    }
}

fn rank_page(blocks: &InlineKeys, start: PageStart, limit: PageLimit, dir: SortDir) -> ViewPage {
    let keys = blocks
        .resolve_start(start, dir)
        .into_iter()
        .flat_map(|cursor| blocks.directed(cursor, dir));
    ViewPage::collect(blocks.len(), keys, limit)
}

pub(crate) struct StateViewIndex<K> {
    inner: RwLock<StateViewInner<K>>,
}

impl<K: StateKind> StateViewIndex<K> {
    pub fn new(hasher: RuntimeHasher) -> Self {
        Self {
            inner: RwLock::new(StateViewInner {
                projected: HashMap::with_hasher(hasher.clone()),
                buckets: HashMap::with_hasher(hasher),
            }),
        }
    }

    fn read_inner(&self) -> RwLockReadGuard<'_, StateViewInner<K>> {
        self.inner.read().expect("state-view index rwlock poisoned")
    }

    pub fn apply_projection(&self, source: SourceId, current: SmallVec<[ProjectedState<K>; 1]>) {
        let inner = &mut *self
            .inner
            .write()
            .expect("state-view index rwlock poisoned");
        if let Some(previous) = inner.projected.remove(&source) {
            for projected in previous {
                let remove =
                    if let Some(view) = inner.buckets.get_mut(&(projected.key, projected.kind)) {
                        view.keys.remove(&BucketKey::new(projected.micros, source));
                        if let Some(author) = projected.author {
                            view.authors.remove(author);
                        }
                        view.keys.len() == 0
                    } else {
                        false
                    };
                if remove {
                    inner.buckets.remove(&(projected.key, projected.kind));
                }
            }
        }

        let hasher = inner.projected.hasher();
        for projected in current.iter().copied() {
            let view = inner
                .buckets
                .entry((projected.key, projected.kind))
                .or_default();
            view.keys.insert(BucketKey::new(projected.micros, source));
            if let Some(author) = projected.author {
                view.authors.insert(author, hasher);
            }
        }
        if !current.is_empty() {
            inner.projected.insert(source, current);
        }
    }

    pub fn counts(&self, key: EdgeKeyId, kind: K) -> (u64, u64) {
        let inner = self.read_inner();
        let Some(view) = inner.buckets.get(&(key, kind)) else {
            return (0, 0);
        };
        (view.keys.len() as u64, view.authors.len() as u64)
    }

    pub fn page(
        &self,
        key: EdgeKeyId,
        kind: K,
        start: PageStart,
        limit: PageLimit,
        dir: SortDir,
    ) -> Option<ViewPage> {
        let inner = self.read_inner();
        let view = inner.buckets.get(&(key, kind))?;
        Some(rank_page(&view.keys, start, limit, dir))
    }

    pub fn heap_bytes(&self) -> u64 {
        let inner = self.read_inner();
        estimated_hashmap_heap_bytes(&inner.projected)
            + estimated_hashmap_heap_bytes(&inner.buckets)
            + inner
                .projected
                .values()
                .filter(|states| states.spilled())
                .map(|states| (states.capacity() * std::mem::size_of::<ProjectedState<K>>()) as u64)
                .sum::<u64>()
            + inner
                .buckets
                .values()
                .map(|bucket| bucket.keys.heap_bytes() + bucket.authors.heap_bytes())
                .sum::<u64>()
    }
}
