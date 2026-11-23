use either::Either;
use ftree::FenwickTree;

use crate::{PageCursor, PageRank, PageStart, PageToken, SortDir};

const BLOCK_TARGET: usize = 256;
const BLOCK_SPLIT_AT: usize = 2 * BLOCK_TARGET;
const BLOCK_MERGE_AT: usize = 64;

pub(crate) trait PageKey: Copy + Ord {
    fn token(self) -> PageToken;
    fn from_token(tok: PageToken) -> Self;
}

pub(crate) fn resolve_start<K: PageKey>(
    len: usize,
    start: PageStart,
    dir: SortDir,
    select: impl FnOnce(PageRank) -> Option<K>,
) -> Option<PageCursor> {
    match start {
        PageStart::Cursor(c) => Some(c),
        PageStart::Offset(o) if o.get() == 0 => Some(PageCursor::Start),
        PageStart::Offset(o) => {
            let len = len as u64;
            let o = o.get();
            if o >= len {
                return None;
            }
            let pred_rank = match dir {
                SortDir::Asc => o - 1,
                SortDir::Desc => len - o,
            };
            select(PageRank::new(pred_rank as usize)).map(|k| PageCursor::After(k.token()))
        }
    }
}

pub(crate) fn directed_slice<K: PageKey>(
    sources: &[K],
    cursor: PageCursor,
    dir: SortDir,
) -> impl Iterator<Item = K> + '_ {
    match dir {
        SortDir::Asc => {
            let start = match cursor {
                PageCursor::Start => 0,
                PageCursor::After(tok) => sources.partition_point(|k| *k <= K::from_token(tok)),
            };
            Either::Left(sources[start..].iter().copied())
        }
        SortDir::Desc => {
            let end = match cursor {
                PageCursor::Start => sources.len(),
                PageCursor::After(tok) => sources.partition_point(|k| *k < K::from_token(tok)),
            };
            Either::Right(sources[..end].iter().rev().copied())
        }
    }
}

struct Block<K> {
    keys: Vec<K>,
    min: K,
    max: K,
}

impl<K: Copy + Ord> Block<K> {
    fn new(keys: Vec<K>) -> Self {
        debug_assert!(!keys.is_empty());
        debug_assert!(keys.windows(2).all(|w| w[0] <= w[1]));
        let min = keys[0];
        let max = *keys.last().unwrap();
        Self { keys, min, max }
    }

    fn update_bounds(&mut self) {
        debug_assert!(!self.keys.is_empty());
        self.min = self.keys[0];
        self.max = *self.keys.last().unwrap();
    }

    fn len(&self) -> usize {
        self.keys.len()
    }
}

pub(crate) struct SortedBlocks<K> {
    blocks: Vec<Block<K>>,
    fenwick: FenwickTree<u32>,
    len: usize,
}

impl<K: PageKey> SortedBlocks<K> {
    pub fn from_sorted(keys: Vec<K>) -> Self {
        debug_assert!(keys.windows(2).all(|w| w[0] <= w[1]));
        let len = keys.len();
        let blocks = keys
            .chunks(BLOCK_TARGET)
            .map(|c| Block::new(c.to_vec()))
            .collect();
        let mut store = Self {
            blocks,
            fenwick: FenwickTree::new(),
            len,
        };
        store.rebuild_fenwick();
        store
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn last(&self) -> Option<K> {
        self.blocks.last().map(|block| block.max)
    }

    fn rebuild_fenwick(&mut self) {
        self.fenwick = FenwickTree::from_iter(self.blocks.iter().map(|b| b.len() as u32));
    }

    pub fn select(&self, rank: PageRank) -> Option<K> {
        let rank = rank.get();
        if rank >= self.len {
            return None;
        }
        // ftree is 1-indexed, so rank shifts up and the remainder shifts back
        let position = u32::try_from(rank.checked_add(1)?).ok()?;
        let (bi, offset) = self.fenwick.index_of_with_remainder(position);
        Some(self.blocks[bi].keys[offset as usize - 1])
    }

    pub fn resolve_start(&self, start: PageStart, dir: SortDir) -> Option<PageCursor> {
        resolve_start(self.len, start, dir, |rank| self.select(rank))
    }

    pub fn insert(&mut self, key: K) -> bool {
        let Some(last_block) = self.blocks.last_mut() else {
            self.blocks.push(Block::new(vec![key]));
            self.len = 1;
            self.rebuild_fenwick();
            return true;
        };
        // fast path for append-heavy ingestion avoids block binary search
        if key > last_block.max {
            if last_block.len() >= BLOCK_TARGET {
                let mut keys = Vec::with_capacity(BLOCK_TARGET);
                keys.push(key);
                self.blocks.push(Block::new(keys));
                self.fenwick.push(1);
                self.len += 1;
                return true;
            }
            last_block.keys.push(key);
            last_block.max = key;
            let bi = self.blocks.len() - 1;
            self.len += 1;
            self.after_insert(bi);
            return true;
        }
        let bi = self.blocks.partition_point(|b| b.max < key);
        match self.blocks[bi].keys.binary_search(&key) {
            Ok(_) => false,
            Err(pos) => {
                self.blocks[bi].keys.insert(pos, key);
                self.blocks[bi].update_bounds();
                self.len += 1;
                self.after_insert(bi);
                true
            }
        }
    }

    fn after_insert(&mut self, bi: usize) {
        self.fenwick.add_at(bi, 1);
        if self.blocks[bi].len() < BLOCK_SPLIT_AT {
            return;
        }
        let tail_keys = self.blocks[bi].keys.split_off(BLOCK_TARGET);
        let tail_len = tail_keys.len() as u32;
        self.blocks[bi].update_bounds();
        if bi + 1 == self.blocks.len() {
            self.blocks.push(Block::new(tail_keys));
            self.fenwick.sub_at(bi, tail_len);
            self.fenwick.push(tail_len);
        } else {
            self.blocks.insert(bi + 1, Block::new(tail_keys));
            self.rebuild_fenwick();
        }
    }

    pub fn remove(&mut self, key: &K) -> bool {
        let bi = self.blocks.partition_point(|b| b.max < *key);
        if bi == self.blocks.len() {
            return false;
        }
        match self.blocks[bi].keys.binary_search(key) {
            Ok(pos) => {
                let old_len = self.blocks[bi].keys.len();
                self.blocks[bi].keys.remove(pos);
                self.len -= 1;
                if self.blocks[bi].keys.is_empty() {
                    if bi + 1 == self.blocks.len() {
                        let _ = self.blocks.pop();
                        let popped = self.fenwick.pop();
                        debug_assert!(popped);
                    } else {
                        self.blocks.remove(bi);
                        self.rebuild_fenwick();
                    }
                } else {
                    if pos == 0 || pos + 1 == old_len {
                        self.blocks[bi].update_bounds();
                    }
                    self.after_remove(bi);
                }
                true
            }
            Err(_) => false,
        }
    }

    fn merge_blocks(&mut self, target: usize, source: usize) {
        let removed = self.blocks.remove(source);
        self.blocks[target].keys.extend(removed.keys);
        self.blocks[target].update_bounds();
        self.rebuild_fenwick();
    }

    // merge underfilled block into adjacent neighbor when combined size fits split limit
    fn after_remove(&mut self, bi: usize) {
        debug_assert!(!self.blocks[bi].keys.is_empty());
        if self.blocks[bi].len() < BLOCK_MERGE_AT {
            if bi > 0 && self.blocks[bi - 1].len() + self.blocks[bi].len() < BLOCK_SPLIT_AT {
                self.merge_blocks(bi - 1, bi);
                return;
            }
            if bi + 1 < self.blocks.len()
                && self.blocks[bi].len() + self.blocks[bi + 1].len() < BLOCK_SPLIT_AT
            {
                self.merge_blocks(bi, bi + 1);
                return;
            }
        }
        self.fenwick.sub_at(bi, 1);
    }

    pub fn directed(&self, cursor: PageCursor, dir: SortDir) -> Box<dyn Iterator<Item = K> + '_> {
        match dir {
            SortDir::Asc => {
                let (bi, skip) = match cursor {
                    PageCursor::Start => (0, 0),
                    PageCursor::After(tok) => {
                        let key = K::from_token(tok);
                        let bi = self.blocks.partition_point(|b| b.max <= key);
                        if bi == self.blocks.len() {
                            return Box::new(std::iter::empty());
                        }
                        (bi, self.blocks[bi].keys.partition_point(|k| *k <= key))
                    }
                };
                Box::new(
                    self.blocks[bi..]
                        .iter()
                        .enumerate()
                        .flat_map(move |(i, b)| {
                            let from = if i == 0 { skip } else { 0 };
                            b.keys[from..].iter().copied()
                        }),
                )
            }
            SortDir::Desc => {
                if self.blocks.is_empty() {
                    return Box::new(std::iter::empty());
                }
                let (bi, take) = match cursor {
                    PageCursor::Start => (self.blocks.len() - 1, usize::MAX),
                    PageCursor::After(tok) => {
                        let key = K::from_token(tok);
                        // locate block for key, stepping to predecessor block if key is at block boundary
                        let bi = self.blocks.partition_point(|b| b.max < key);
                        if bi == self.blocks.len() {
                            (self.blocks.len() - 1, usize::MAX)
                        } else {
                            let take = self.blocks[bi].keys.partition_point(|k| *k < key);
                            if take > 0 {
                                (bi, take)
                            } else if bi > 0 {
                                (bi - 1, usize::MAX)
                            } else {
                                return Box::new(std::iter::empty());
                            }
                        }
                    }
                };
                Box::new(
                    self.blocks[..=bi]
                        .iter()
                        .enumerate()
                        .rev()
                        .flat_map(move |(i, b)| {
                            let upto = if i == bi { take.min(b.len()) } else { b.len() };
                            b.keys[..upto].iter().rev().copied()
                        }),
                )
            }
        }
    }

    pub fn replace_last(&mut self, old: K, new: K) -> bool {
        let Some(last) = self.blocks.last_mut() else {
            return false;
        };
        if last.max != old || new <= old {
            return false;
        }
        *last.keys.last_mut().expect("nonempty block") = new;
        last.update_bounds();
        true
    }

    pub fn heap_bytes(&self) -> u64 {
        let block_overhead = std::mem::size_of::<Block<K>>() as u64;
        self.blocks.capacity() as u64 * block_overhead
            + self
                .blocks
                .iter()
                .map(|b| (b.keys.capacity() * std::mem::size_of::<K>()) as u64)
                .sum::<u64>()
            + (self.fenwick.len() * std::mem::size_of::<u32>()) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PageOffset;
    use std::collections::BTreeSet;

    #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
    struct TestKey {
        micros: u64,
        source: u32,
    }

    impl PageKey for TestKey {
        fn token(self) -> PageToken {
            PageToken::new(self.micros, self.source)
        }
        fn from_token(token: PageToken) -> Self {
            Self {
                micros: token.micros(),
                source: token.source(),
            }
        }
    }

    fn key(value: u32) -> TestKey {
        TestKey {
            micros: u64::from(value / 3),
            source: value,
        }
    }

    fn check(store: &SortedBlocks<TestKey>, expected: &BTreeSet<TestKey>) {
        let asc = expected.iter().copied().collect::<Vec<_>>();
        assert_eq!(store.len(), asc.len());
        assert_eq!(
            store
                .directed(PageCursor::Start, SortDir::Asc)
                .collect::<Vec<_>>(),
            asc,
        );
        assert_eq!(
            store
                .directed(PageCursor::Start, SortDir::Desc)
                .collect::<Vec<_>>(),
            asc.iter().rev().copied().collect::<Vec<_>>(),
        );
        for (rank, expected) in asc.iter().enumerate() {
            assert_eq!(store.select(PageRank::new(rank)), Some(*expected));
        }
        assert_eq!(store.select(PageRank::new(asc.len())), None);
        for dir in [SortDir::Asc, SortDir::Desc] {
            let mut expected = asc.clone();
            if dir == SortDir::Desc {
                expected.reverse();
            }
            for offset in [0, 1, 63, 255, 256, 257, 511, 512, asc.len()] {
                let got = store
                    .resolve_start(PageOffset::new(offset as u64).into(), dir)
                    .map(|cursor| store.directed(cursor, dir).take(7).collect::<Vec<_>>())
                    .unwrap_or_default();
                assert_eq!(
                    got,
                    expected
                        .iter()
                        .skip(offset)
                        .take(7)
                        .copied()
                        .collect::<Vec<_>>()
                );
            }
        }
        let total = store.fenwick.prefix_sum(store.blocks.len(), 0) as usize;
        assert_eq!(total, store.len());
        for block in &store.blocks {
            assert!(!block.keys.is_empty());
            assert!(block.len() < BLOCK_SPLIT_AT);
            assert_eq!(block.min, block.keys[0]);
            assert_eq!(block.max, *block.keys.last().unwrap());
        }
    }

    #[test]
    fn singleton_does_not_reserve_a_full_block() {
        let mut store = SortedBlocks::from_sorted(Vec::new());
        assert!(store.insert(key(0)));
        assert!(store.blocks[0].keys.capacity() < BLOCK_TARGET);
    }

    #[test]
    fn monotone_append_keeps_completed_blocks_dense() {
        let mut store = SortedBlocks::from_sorted(Vec::new());
        let mut expected = BTreeSet::new();
        for value in 0..(BLOCK_TARGET as u32 * 4 + 7) {
            assert!(store.insert(key(value)));
            expected.insert(key(value));
        }
        assert_eq!(store.blocks.len(), 5);
        for block in &store.blocks[..4] {
            assert_eq!(block.len(), BLOCK_TARGET);
            assert_eq!(block.keys.capacity(), BLOCK_TARGET);
        }
        check(&store, &expected);
    }

    #[test]
    fn mixed_mutations_preserve_rank_cursor_and_merge_invariants() {
        let mut store = SortedBlocks::from_sorted(Vec::new());
        let mut expected = BTreeSet::new();
        for value in 0..1500 {
            assert!(store.insert(key(value)));
            expected.insert(key(value));
        }
        let mut rng = 62_446_u64;
        for step in 0..12_000 {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let candidate = key(((rng >> 32) % 2400) as u32);
            if rng & 2 == 0 {
                assert_eq!(store.insert(candidate), expected.insert(candidate));
            } else {
                assert_eq!(store.remove(&candidate), expected.remove(&candidate));
            }
            if step % 251 == 0 {
                check(&store, &expected);
            }
        }
        check(&store, &expected);
        let remaining = expected.iter().copied().collect::<Vec<_>>();
        for candidate in remaining.into_iter().rev() {
            assert!(store.remove(&candidate));
            expected.remove(&candidate);
            if expected.len() % 127 == 0 {
                check(&store, &expected);
            }
        }
        check(&store, &expected);
    }

    #[test]
    fn last_and_singleton_tail_removal_preserve_ranks() {
        let mut store = SortedBlocks::from_sorted(Vec::new());
        assert_eq!(store.last(), None);
        assert!(store.insert(key(0)));
        assert_eq!(store.last(), Some(key(0)));
        assert!(store.remove(&key(0)));
        assert_eq!(store.last(), None);
        assert_eq!(store.fenwick.len(), 0);

        for blocks in [1u32, 2, 4, 8, 16] {
            let count = BLOCK_TARGET as u32 * blocks + 1;
            let mut expected = (0..count).map(key).collect::<BTreeSet<_>>();
            let mut store = SortedBlocks::from_sorted(expected.iter().copied().collect());
            for _ in 0..8 {
                assert!(store.remove(&key(count - 1)));
                expected.remove(&key(count - 1));
                assert_eq!(store.last(), Some(key(count - 2)));
                assert_eq!(store.fenwick.len(), blocks as usize);
                check(&store, &expected);
                assert!(store.insert(key(count - 1)));
                expected.insert(key(count - 1));
                assert_eq!(store.last(), Some(key(count - 1)));
                check(&store, &expected);
            }
        }
    }

    #[test]
    fn replacing_greatest_key_preserves_rank_and_count() {
        let mut store = SortedBlocks::from_sorted((0..1000).map(key).collect());
        assert!(store.replace_last(key(999), key(2000)));
        assert_eq!(store.len(), 1000);
        assert_eq!(store.select(PageRank::new(999)), Some(key(2000)));
        assert!(!store.replace_last(key(20), key(3000)));
        assert!(!store.replace_last(key(2000), key(0)));
        let mut expected = (0..999).map(key).collect::<BTreeSet<_>>();
        expected.insert(key(2000));
        check(&store, &expected);
    }
}
