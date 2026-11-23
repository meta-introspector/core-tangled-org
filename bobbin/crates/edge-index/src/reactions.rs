use std::collections::HashMap;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use bobbin_runtime::RuntimeHasher;

use crate::{EdgeKeyId, SourceId, estimated_hashmap_heap_bytes};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ReactionKind {
    ThumbsUp,
    ThumbsDown,
    Laugh,
    Tada,
    Confused,
    Heart,
    Rocket,
    Eyes,
}

impl ReactionKind {
    pub const ALL: [Self; 8] = [
        Self::ThumbsUp,
        Self::ThumbsDown,
        Self::Laugh,
        Self::Tada,
        Self::Confused,
        Self::Heart,
        Self::Rocket,
        Self::Eyes,
    ];

    pub fn wire(self) -> &'static str {
        match self {
            Self::ThumbsUp => "👍",
            Self::ThumbsDown => "👎",
            Self::Laugh => "😆",
            Self::Tada => "🎉",
            Self::Confused => "🫤",
            Self::Heart => "❤️",
            Self::Rocket => "🚀",
            Self::Eyes => "👀",
        }
    }

    pub fn from_wire(reaction: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.wire() == reaction)
    }

    fn index(self) -> usize {
        self as usize
    }
}

pub(crate) struct ReactionInner {
    // deletes only carry the source uri after its edges are already removed
    by_source: HashMap<SourceId, (EdgeKeyId, ReactionKind), RuntimeHasher>,
    counts: HashMap<EdgeKeyId, [u8; 8], RuntimeHasher>,
    // subjects past u8::MAX for any emoji move here instead of saturating
    large: HashMap<EdgeKeyId, [u32; 8], RuntimeHasher>,
}

impl ReactionInner {
    pub fn kind_of(&self, source: SourceId) -> Option<(EdgeKeyId, ReactionKind)> {
        self.by_source.get(&source).copied()
    }

    pub fn add(&mut self, source: SourceId, key: EdgeKeyId, kind: ReactionKind) {
        self.forget(source);
        self.by_source.insert(source, (key, kind));
        self.bump(key, kind);
    }

    pub fn forget(&mut self, source: SourceId) {
        if let Some((key, kind)) = self.by_source.remove(&source) {
            self.drop_one(key, kind);
        }
    }

    fn bump(&mut self, key: EdgeKeyId, kind: ReactionKind) {
        let i = kind.index();
        if let Some(large) = self.large.get_mut(&key) {
            large[i] = large[i].saturating_add(1);
            return;
        }
        let counts = self.counts.entry(key).or_default();
        if let Some(next) = counts[i].checked_add(1) {
            counts[i] = next;
            return;
        }
        let mut large = counts.map(u32::from);
        large[i] += 1;
        self.counts.remove(&key);
        self.large.insert(key, large);
    }

    fn drop_one(&mut self, key: EdgeKeyId, kind: ReactionKind) {
        let i = kind.index();
        if let Some(large) = self.large.get_mut(&key) {
            large[i] = large[i].saturating_sub(1);
            if large.iter().all(|&count| count == 0) {
                self.large.remove(&key);
            }
        } else if let Some(counts) = self.counts.get_mut(&key) {
            counts[i] = counts[i].saturating_sub(1);
            if counts.iter().all(|&count| count == 0) {
                self.counts.remove(&key);
            }
        }
    }

    pub fn counts(&self, key: EdgeKeyId) -> Vec<(ReactionKind, u64)> {
        let counts = match (self.large.get(&key), self.counts.get(&key)) {
            (Some(large), _) => large.map(u64::from),
            (None, Some(counts)) => counts.map(u64::from),
            (None, None) => return Vec::new(),
        };
        ReactionKind::ALL
            .into_iter()
            .map(|kind| (kind, counts[kind.index()]))
            .filter(|&(_, count)| count > 0)
            .collect()
    }

    pub fn heap_bytes(&self) -> u64 {
        estimated_hashmap_heap_bytes(&self.by_source)
            + estimated_hashmap_heap_bytes(&self.counts)
            + estimated_hashmap_heap_bytes(&self.large)
    }
}

pub(crate) struct ReactionIndex {
    inner: RwLock<ReactionInner>,
}

impl ReactionIndex {
    pub fn new(hasher: RuntimeHasher) -> Self {
        Self {
            inner: RwLock::new(ReactionInner {
                by_source: HashMap::with_hasher(hasher.clone()),
                counts: HashMap::with_hasher(hasher.clone()),
                large: HashMap::with_hasher(hasher),
            }),
        }
    }

    pub fn write(&self) -> RwLockWriteGuard<'_, ReactionInner> {
        self.inner.write().expect("reaction index rwlock poisoned")
    }

    pub fn read(&self) -> RwLockReadGuard<'_, ReactionInner> {
        self.inner.read().expect("reaction index rwlock poisoned")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_stay_exact_past_u8() {
        let index = ReactionIndex::new(RuntimeHasher::default());
        let mut inner = index.write();
        let key = EdgeKeyId::from_raw(7);
        for _ in 0..=u32::from(u8::MAX) {
            inner.bump(key, ReactionKind::Heart);
        }
        inner.bump(key, ReactionKind::Eyes);
        let past = u64::from(u8::MAX) + 1;
        assert_eq!(
            inner.counts(key),
            vec![(ReactionKind::Heart, past), (ReactionKind::Eyes, 1)]
        );
        inner.drop_one(key, ReactionKind::Heart);
        assert_eq!(inner.counts(key)[0], (ReactionKind::Heart, past - 1));
    }

    #[test]
    fn wire_round_trips_every_lexicon_emoji() {
        for kind in ReactionKind::ALL {
            assert_eq!(ReactionKind::from_wire(kind.wire()), Some(kind));
        }
        assert_eq!(ReactionKind::from_wire("🦀"), None);
    }
}
