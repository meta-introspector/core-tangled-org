
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use bobbin_runtime::RuntimeHasher;
use smallvec::SmallVec;

use crate::sorted_blocks::SortedBlocks;
use crate::{
    AuthorId, BucketKey, EdgeKeyId, PageLimit, PageStart, PageToken, SortDir, SourceId, StateKind,
    TotalCount, bump_author, drop_author,
};

#[derive(Clone, Copy)]
pub(crate) struct ProjectedState<K> {
    pub key: EdgeKeyId,
    pub kind: K,
    pub author: Option<AuthorId>,
    pub micros: u64,
    // by-buckets never get author sub-views since the bucket key is already the author
    pub by_bucket: bool,
}

pub(crate) struct ViewBucket {
    blocks: SortedBlocks<BucketKey>,
    authors: HashMap<AuthorId, NonZeroU32, RuntimeHasher>,
}

pub(crate) struct StateViewInner<K> {
    pub projected: HashMap<SourceId, SmallVec<[ProjectedState<K>; 1]>, RuntimeHasher>,
    buckets: HashMap<(EdgeKeyId, K), ViewBucket, RuntimeHasher>,
    // eager author sub-views so author queries rank select instead of scanning
    author_views: HashMap<(EdgeKeyId, Option<K>, AuthorId), SortedBlocks<BucketKey>, RuntimeHasher>,
}

pub(crate) struct ViewPage {
    pub keys: Vec<BucketKey>,
    pub next: Option<PageToken>,
    pub total: TotalCount,
}
// maps start offset/cursor onto a rank-selected page and total count
fn rank_page(
    blocks: &SortedBlocks<BucketKey>,
    start: PageStart,
    limit: PageLimit,
    dir: SortDir,
) -> ViewPage {
    let total = TotalCount::from(blocks.len());
    let limit_usize = limit.get() as usize;
    let Some(cursor) = blocks.resolve_start(start, dir) else {
        return ViewPage {
            keys: Vec::new(),
            next: None,
            total,
        };
    };
    let mut keys: Vec<BucketKey> = blocks.directed(cursor, dir).take(limit_usize + 1).collect();
    let next = if keys.len() > limit_usize {
        keys.truncate(limit_usize);
        keys.last().map(|k| k.token())
    } else {
        None
    };
    ViewPage { keys, next, total }
}

pub(crate) struct StateViewIndex<K> {
    inner: RwLock<StateViewInner<K>>,
}

impl<K: StateKind> StateViewIndex<K> {
    pub fn new(hasher: RuntimeHasher) -> Self {
        Self {
            inner: RwLock::new(StateViewInner {
                projected: HashMap::with_hasher(hasher.clone()),
                buckets: HashMap::with_hasher(hasher.clone()),
                author_views: HashMap::with_hasher(hasher.clone()),
            }),
        }
    }

    // refresh runs under write lock to avoid committing stale projections
    pub fn write_inner(&self) -> RwLockWriteGuard<'_, StateViewInner<K>> {
        self.inner
            .write()
            .expect("state-view index rwlock poisoned")
    }

    fn read_inner(&self) -> RwLockReadGuard<'_, StateViewInner<K>> {
        self.inner.read().expect("state-view index rwlock poisoned")
    }

    // updates state view buckets and per-author sub-views on state transition
    pub fn apply_projection(
        inner: &mut StateViewInner<K>,
        source: SourceId,
        current: &SmallVec<[ProjectedState<K>; 1]>,
    ) {
        if let Some(previous) = inner.projected.remove(&source) {
            for projected in previous {
                let remove =
                    if let Some(view) = inner.buckets.get_mut(&(projected.key, projected.kind)) {
                        view.blocks
                            .remove(&BucketKey::new(projected.micros, source));
                        if let Some(author) = projected.author {
                            drop_author(&mut view.authors, author);
                        }
                        view.blocks.len() == 0
                    } else {
                        false
                    };
                if remove {
                    inner.buckets.remove(&(projected.key, projected.kind));
                }
                if let Some(author) = projected.author
                    && !projected.by_bucket
                {
                    for kind in [Some(projected.kind), None] {
                        let remove = if let Some(blocks) =
                            inner.author_views.get_mut(&(projected.key, kind, author))
                        {
                            blocks.remove(&BucketKey::new(projected.micros, source));
                            blocks.len() == 0
                        } else {
                            false
                        };
                        if remove {
                            inner.author_views.remove(&(projected.key, kind, author));
                        }
                    }
                }
            }
        }

        for projected in current.iter().copied() {
            let view = inner
                .buckets
                .entry((projected.key, projected.kind))
                .or_insert_with(|| ViewBucket {
                    blocks: SortedBlocks::from_sorted(Vec::new()),
                    authors: HashMap::with_hasher(RuntimeHasher::default()),
                });
            view.blocks.insert(BucketKey::new(projected.micros, source));
            if let Some(author) = projected.author {
                bump_author(&mut view.authors, author);
                if !projected.by_bucket {
                    for kind in [Some(projected.kind), None] {
                        inner
                            .author_views
                            .entry((projected.key, kind, author))
                            .or_insert_with(|| SortedBlocks::from_sorted(Vec::new()))
                            .insert(BucketKey::new(projected.micros, source));
                    }
                }
            }
        }
        if !current.is_empty() {
            inner.projected.insert(source, current.clone());
        }
    }

    pub fn counts(&self, key: EdgeKeyId, kind: K, author: Option<AuthorId>) -> (u64, u64) {
        let inner = self.read_inner();
        match author {
            Some(author) => {
                let count = inner
                    .author_views
                    .get(&(key, Some(kind), author))
                    .map_or(0, |blocks| blocks.len() as u64);
                (count, u64::from(count != 0))
            }
            None => {
                let Some(view) = inner.buckets.get(&(key, kind)) else {
                    return (0, 0);
                };
                (view.blocks.len() as u64, view.authors.len() as u64)
            }
        }
    }

    // kind is None for author-only queries which hit the any-kind view
    pub fn page(
        &self,
        key: EdgeKeyId,
        kind: Option<K>,
        start: PageStart,
        limit: PageLimit,
        dir: SortDir,
        author: Option<AuthorId>,
    ) -> Option<ViewPage> {
        let inner = self.read_inner();
        match author {
            None => {
                let view = inner.buckets.get(&(key, kind?))?;
                Some(rank_page(&view.blocks, start, limit, dir))
            }
            Some(author) => {
                let page = inner
                    .author_views
                    .get(&(key, kind, author))
                    .map(|blocks| rank_page(blocks, start, limit, dir))
                    .unwrap_or(ViewPage {
                        keys: Vec::new(),
                        next: None,
                        total: TotalCount::ZERO,
                    });
                Some(page)
            }
        }
    }

    pub fn heap_bytes(&self) -> u64 {
        let inner = self.read_inner();
        let projected = inner.projected.capacity()
            * (std::mem::size_of::<SourceId>()
                + std::mem::size_of::<SmallVec<[ProjectedState<K>; 1]>>()
                + 1)
            + inner
                .projected
                .values()
                .filter(|states| states.spilled())
                .map(|states| states.capacity() * std::mem::size_of::<ProjectedState<K>>())
                .sum::<usize>();
        let buckets = inner.buckets.capacity()
            * (std::mem::size_of::<(EdgeKeyId, K)>() + std::mem::size_of::<ViewBucket>() + 1);
        let author_slots = inner
            .buckets
            .values()
            .map(|bucket| {
                bucket.authors.capacity()
                    * (std::mem::size_of::<AuthorId>() + std::mem::size_of::<NonZeroU32>() + 1)
            })
            .sum::<usize>();
        let author_views = inner.author_views.capacity()
            * (std::mem::size_of::<(EdgeKeyId, Option<K>, AuthorId)>()
                + std::mem::size_of::<SortedBlocks<BucketKey>>()
                + 1);
        let blocks: u64 = inner
            .buckets
            .values()
            .map(|b| b.blocks.heap_bytes())
            .sum::<u64>()
            + inner
                .author_views
                .values()
                .map(|b| b.heap_bytes())
                .sum::<u64>();
        (projected + buckets + author_slots + author_views) as u64 + blocks
    }
}
