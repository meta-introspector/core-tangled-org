use std::sync::atomic::{AtomicBool, Ordering};

use gix_hash::ObjectId;

use super::{Error, traverse};

#[allow(missing_docs)]
pub struct Item<T> {
    pub offset: crate::data::Offset,
    pub next_offset: crate::data::Offset,
    pub data: T,
}

impl<T> Item<T> {
    pub(crate) fn new(
        offset: crate::data::Offset,
        next_offset: crate::data::Offset,
        data: T,
    ) -> Self {
        Item {
            offset,
            next_offset,
            data,
        }
    }
}

#[derive(Clone)]
enum Parent {
    Root,
    Base(u32),
    Pending(crate::data::Offset),
    Ref(ObjectId),
    Done,
}

#[allow(missing_docs)]
#[derive(Clone)]
pub struct Tree<T> {
    offsets: Vec<crate::data::Offset>,
    data: Vec<T>,
    parent: Vec<Parent>,
}

#[allow(missing_docs)]
impl<T> Tree<T> {
    pub fn with_capacity(num_objects: usize) -> Result<Self, Error> {
        Ok(Tree {
            offsets: Vec::with_capacity(num_objects),
            data: Vec::with_capacity(num_objects),
            parent: Vec::with_capacity(num_objects),
        })
    }

    pub fn num_items(&self) -> usize {
        self.parent
            .iter()
            .filter(|parent| !matches!(parent, Parent::Done))
            .count()
    }

    fn assert_incrementing(&self, offset: crate::data::Offset) -> Result<(), Error> {
        match self.offsets.last() {
            Some(&last) if offset <= last => Err(Error::InvariantIncreasingPackOffset {
                last_pack_offset: last,
                pack_offset: offset,
            }),
            _ => Ok(()),
        }
    }

    pub fn add_root(&mut self, offset: crate::data::Offset, data: T) -> Result<(), Error> {
        self.assert_incrementing(offset)?;
        self.offsets.push(offset);
        self.data.push(data);
        self.parent.push(Parent::Root);
        Ok(())
    }

    pub fn add_child(
        &mut self,
        base_offset: crate::data::Offset,
        offset: crate::data::Offset,
        data: T,
    ) -> Result<(), Error> {
        self.assert_incrementing(offset)?;
        let parent = match self.offsets.binary_search(&base_offset) {
            Ok(index) => Parent::Base(index as u32),
            Err(_) => Parent::Pending(base_offset),
        };
        self.offsets.push(offset);
        self.data.push(data);
        self.parent.push(parent);
        Ok(())
    }

    /// Add a delta whose base is the object `base_id`, to be found anywhere in the pack or appended to it later.
    pub fn add_ref_child(
        &mut self,
        base_id: ObjectId,
        offset: crate::data::Offset,
        data: T,
    ) -> Result<(), Error> {
        self.assert_incrementing(offset)?;
        self.offsets.push(offset);
        self.data.push(data);
        self.parent.push(Parent::Ref(base_id));
        Ok(())
    }

    /// The ids of the bases that deltas added with [`Self::add_ref_child()`] still wait for, sorted and deduplicated.
    pub fn ref_bases(&self) -> Vec<ObjectId> {
        let mut ids: Vec<_> = self
            .parent
            .iter()
            .filter_map(|parent| match parent {
                Parent::Ref(id) => Some(*id),
                _ => None,
            })
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    pub(super) fn into_forest(
        self,
        pack_entries_end: crate::data::Offset,
        object_hash: gix_hash::Kind,
    ) -> Result<(Forest<T>, Vec<u32>), traverse::Error> {
        let Tree {
            offsets,
            data,
            mut parent,
        } = self;
        let num_nodes = offsets.len();

        let mut child_start = vec![0u32; num_nodes + 1];
        let mut roots: Vec<u32> = Vec::new();
        let mut ref_children: Vec<(ObjectId, u32)> = Vec::new();
        for index in 0..num_nodes {
            if let Parent::Pending(base_offset) = parent[index] {
                let base = offsets.binary_search(&base_offset).map_err(|_| {
                    traverse::Error::OutOfPackRefDelta {
                        base_pack_offset: base_offset,
                    }
                })?;
                parent[index] = Parent::Base(base as u32);
            }
            match parent[index] {
                Parent::Root => roots.push(index as u32),
                Parent::Base(base) => child_start[base as usize + 1] += 1,
                Parent::Ref(base_id) => ref_children.push((base_id, index as u32)),
                Parent::Done => {}
                Parent::Pending(_) => unreachable!("pending parents were resolved above"),
            }
        }
        ref_children.sort_unstable();
        let claimed = ref_children
            .iter()
            .map(|_| AtomicBool::new(false))
            .collect();
        for index in 0..num_nodes {
            child_start[index + 1] += child_start[index];
        }
        let mut cursor = child_start.clone();
        let mut child_ids = vec![0u32; child_start[num_nodes] as usize];
        for index in 0..num_nodes {
            if let Parent::Base(base) = parent[index] {
                let slot = cursor[base as usize];
                child_ids[slot as usize] = index as u32;
                cursor[base as usize] = slot + 1;
            }
        }

        Ok((
            Forest {
                offsets,
                data,
                child_start,
                child_ids,
                ref_children,
                claimed,
                object_hash,
                pack_entries_end,
            },
            roots,
        ))
    }
}

pub(super) struct Forest<T> {
    offsets: Vec<crate::data::Offset>,
    pub(super) data: Vec<T>,
    child_start: Vec<u32>,
    child_ids: Vec<u32>,
    ref_children: Vec<(ObjectId, u32)>,
    claimed: Vec<AtomicBool>,
    object_hash: gix_hash::Kind,
    pack_entries_end: crate::data::Offset,
}

impl<T> Forest<T> {
    pub(super) fn offset(&self, id: u32) -> crate::data::Offset {
        self.offsets[id as usize]
    }

    pub(super) fn next_offset(&self, id: u32) -> crate::data::Offset {
        self.offsets
            .get(id as usize + 1)
            .copied()
            .unwrap_or(self.pack_entries_end)
    }

    pub(super) fn entry_slice(&self, id: u32) -> crate::data::EntryRange {
        self.offset(id)..self.next_offset(id)
    }

    pub(super) fn children(&self, id: u32) -> &[u32] {
        let start = self.child_start[id as usize] as usize;
        let end = self.child_start[id as usize + 1] as usize;
        &self.child_ids[start..end]
    }

    pub(super) fn item(&self, id: u32, data: T) -> Item<T> {
        Item::new(self.offset(id), self.next_offset(id), data)
    }

    /// Hand the ref-deltas based on the object of `kind` with `decompressed` data to the caller, unless an object
    /// with the same id already took them.
    pub(super) fn claim_ref_children(
        &self,
        kind: gix_object::Kind,
        decompressed: &[u8],
    ) -> Result<std::ops::Range<usize>, gix_hash::hasher::Error> {
        if self.ref_children.is_empty() {
            return Ok(0..0);
        }
        let id = gix_object::compute_hash(self.object_hash, kind, decompressed)?;
        let start = self.ref_children.partition_point(|(base, _)| *base < id);
        let end = start + self.ref_children[start..].partition_point(|(base, _)| *base == id);
        if start == end
            || self.claimed[start]
                .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
        {
            return Ok(0..0);
        }
        Ok(start..end)
    }

    pub(super) fn ref_child_ids(
        &self,
        claimed: std::ops::Range<usize>,
    ) -> impl Iterator<Item = u32> + '_ {
        self.ref_children[claimed].iter().map(|(_, id)| *id)
    }
}

impl<T: Clone> Forest<T> {
    /// The deltas whose base never showed up, along with everything based on them. All other nodes are kept as
    /// done so entry boundaries stay intact.
    pub(super) fn into_unresolved(self) -> Option<Tree<T>> {
        let mut waiting: Vec<Option<Parent>> = (0..self.offsets.len()).map(|_| None).collect();
        let mut stack = Vec::new();
        for (base_id, id) in &self.ref_children {
            let group_start = self
                .ref_children
                .partition_point(|(base, _)| base < base_id);
            if !self.claimed[group_start].load(Ordering::Relaxed) {
                waiting[*id as usize] = Some(Parent::Ref(*base_id));
                stack.push(*id);
            }
        }
        if stack.is_empty() {
            return None;
        }
        while let Some(id) = stack.pop() {
            for &child in self.children(id) {
                waiting[child as usize] = Some(Parent::Pending(self.offset(id)));
                stack.push(child);
            }
        }
        Some(Tree {
            parent: waiting
                .into_iter()
                .map(|parent| parent.unwrap_or(Parent::Done))
                .collect(),
            offsets: self.offsets,
            data: self.data,
        })
    }
}

#[cfg(test)]
mod tests {
    mod from_offsets_in_pack {
        use std::sync::atomic::AtomicBool;

        use crate as pack;

        const SMALL_PACK_INDEX: &str =
            "objects/pack/pack-a2bf8e71d8c18879e499335762dd95119d93d9f1.idx";
        const SMALL_PACK: &str = "objects/pack/pack-a2bf8e71d8c18879e499335762dd95119d93d9f1.pack";

        const INDEX_V1: &str = "objects/pack/pack-c0438c19fb16422b6bbcce24387b3264416d485b.idx";
        const PACK_FOR_INDEX_V1: &str =
            "objects/pack/pack-c0438c19fb16422b6bbcce24387b3264416d485b.pack";

        use gix_testtools::fixture_path;

        #[test]
        fn v1() -> Result<(), Box<dyn std::error::Error>> {
            tree(INDEX_V1, PACK_FOR_INDEX_V1)
        }

        #[test]
        fn v2() -> Result<(), Box<dyn std::error::Error>> {
            tree(SMALL_PACK_INDEX, SMALL_PACK)
        }

        fn tree(index_path: &str, pack_path: &str) -> Result<(), Box<dyn std::error::Error>> {
            let idx = pack::index::File::at(fixture_path(index_path), gix_hash::Kind::Sha1)?;
            crate::cache::delta::Tree::from_offsets_in_pack(
                &fixture_path(pack_path),
                idx.sorted_offsets().into_iter(),
                &|ofs| *ofs,
                &|id| idx.lookup(id).map(|index| idx.pack_offset_at_index(index)),
                &mut gix_features::progress::Discard,
                &AtomicBool::new(false),
                gix_hash::Kind::Sha1,
            )?;
            Ok(())
        }
    }

    mod size {
        use gix_testtools::size_ok;

        use super::super::Item;

        #[test]
        fn size_of_pack_tree_item() {
            let actual = std::mem::size_of::<[Item<()>; 7_500_000]>();
            let expected = 120_000_000;
            assert!(
                size_ok(actual, expected),
                "we don't want these to grow unnoticed: {actual} <~ {expected}"
            );
        }
    }
}
