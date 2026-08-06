use ftree::FenwickTree;

use crate::{PageCursor, PageRank, PageStart, PageToken, SortDir};

const BLOCK_TARGET: usize = 256;
const BLOCK_SPLIT_AT: usize = 2 * BLOCK_TARGET;
const BLOCK_MERGE_AT: usize = 64;

pub(crate) trait PageKey: Copy + Ord {
    fn token(self) -> PageToken;
    fn from_token(tok: PageToken) -> Self;
}

struct Block<K> {
    keys: Vec<K>,
    min: K,
    max: K,
}

impl<K: Copy + Ord> Block<K> {
    fn new(mut keys: Vec<K>) -> Self {
        debug_assert!(!keys.is_empty());
        debug_assert!(keys.windows(2).all(|w| w[0] <= w[1]));
        if keys.capacity() < BLOCK_SPLIT_AT {
            keys.reserve(BLOCK_SPLIT_AT - keys.len());
        }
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

    fn rebuild_fenwick(&mut self) {
        self.fenwick = FenwickTree::from_iter(self.blocks.iter().map(|b| b.len() as u32));
    }

    // binary search fenwick prefix sums to map 0-indexed rank onto (block, offset)
    pub fn select(&self, rank: PageRank) -> Option<K> {
        let rank = rank.get();
        if rank >= self.len {
            return None;
        }
        let mut low = 0;
        let mut high = self.blocks.len();
        while low < high {
            let mid = low + (high - low) / 2;
            if (self.fenwick.prefix_sum(mid + 1, 0) as usize) <= rank {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let bi = low;
        let prev_sum = self.fenwick.prefix_sum(bi, 0) as usize;
        Some(self.blocks[bi].keys[rank - prev_sum])
    }

    // converts offset to exclusive cursor so directed() handles iteration
    pub fn resolve_start(&self, start: PageStart, dir: SortDir) -> Option<PageCursor> {
        match start {
            PageStart::Cursor(c) => Some(c),
            PageStart::Offset(o) if o.get() == 0 => Some(PageCursor::Start),
            PageStart::Offset(o) => {
                let len = self.len as u64;
                let o = o.get();
                if o >= len {
                    return None;
                }
                let pred_rank = match dir {
                    SortDir::Asc => o - 1,
                    SortDir::Desc => len - o,
                };
                self.select(PageRank::new(pred_rank as usize))
                    .map(|k| PageCursor::After(k.token()))
            }
        }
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

    // split block in half when split limit reached to bound insert copy costs
    fn after_insert(&mut self, bi: usize) {
        if self.blocks[bi].len() <= BLOCK_SPLIT_AT {
            self.fenwick.add_at(bi, 1);
            return;
        }
        let tail_keys = self.blocks[bi].keys.split_off(BLOCK_TARGET);
        self.blocks[bi].update_bounds();
        self.blocks.insert(bi + 1, Block::new(tail_keys));
        self.rebuild_fenwick();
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
                    self.blocks.remove(bi);
                    self.rebuild_fenwick();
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
            if bi > 0 && self.blocks[bi - 1].len() + self.blocks[bi].len() <= BLOCK_SPLIT_AT {
                self.merge_blocks(bi - 1, bi);
                return;
            }
            if bi + 1 < self.blocks.len()
                && self.blocks[bi].len() + self.blocks[bi + 1].len() <= BLOCK_SPLIT_AT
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
