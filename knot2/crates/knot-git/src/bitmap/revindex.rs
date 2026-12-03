use std::collections::HashMap;
use std::path::Path;

use knot_types::Oid;

use super::{BitPosition, IndexPosition};
use crate::error::GitError;

// hashtag easter egg
const RIDX_SIGNATURE: u32 = 0x5249_4458;
const RIDX_HEADER_LEN: usize = 12;

pub(crate) trait Order {
    fn len(&self) -> usize;
    fn index_of(&self, oid: Oid) -> Option<IndexPosition>;
    fn bit_at_index(&self, position: IndexPosition) -> BitPosition;
    fn oid_at_bit(&self, bit: BitPosition) -> Oid;
}

pub(crate) struct OrderTable {
    oids: Vec<Oid>,
    bit_to_index: Vec<IndexPosition>,
    index_to_bit: Vec<BitPosition>,
    by_oid: HashMap<Oid, IndexPosition>,
}

impl OrderTable {
    fn build<K: Ord>(oids: Vec<Oid>, placement: impl Fn(u32) -> K) -> Self {
        let count = oids.len() as u32;
        let mut order: Vec<u32> = (0..count).collect();
        order.sort_by_key(|position| placement(*position));
        let bit_to_index: Vec<IndexPosition> = order
            .iter()
            .map(|position| IndexPosition::new(*position))
            .collect();
        let index_to_bit = order.iter().enumerate().fold(
            vec![BitPosition::new(0); oids.len()],
            |mut table, (bit, position)| {
                table[*position as usize] = BitPosition::new(bit as u32);
                table
            },
        );
        let by_oid: HashMap<Oid, IndexPosition> = oids
            .iter()
            .enumerate()
            .map(|(position, oid)| (*oid, IndexPosition::new(position as u32)))
            .collect();
        Self {
            oids,
            bit_to_index,
            index_to_bit,
            by_oid,
        }
    }

    pub(crate) fn from_index(index: &gix_pack::index::File) -> Self {
        let count = index.num_objects();
        let oids: Vec<Oid> = (0..count)
            .map(|position| Oid::from(index.oid_at_index(position).to_owned()))
            .collect();
        let offsets: Vec<u64> = (0..count)
            .map(|position| index.pack_offset_at_index(position))
            .collect();
        Self::build(oids, |position| offsets[position as usize])
    }

    pub(crate) fn from_file(file: &gix_pack::multi_index::File) -> Result<Self, GitError> {
        let count = file.num_objects();
        let oids: Vec<Oid> = (0..count)
            .map(|position| Oid::from(file.oid_at_index(position).to_owned()))
            .collect();
        let placement: Vec<(u32, u64)> = (0..count)
            .map(|position| file.pack_id_and_pack_offset_at_index(position))
            .collect::<Result<_, _>>()
            .map_err(|error| GitError::Backend(error.to_string()))?;
        Ok(Self::build(oids, |position| placement[position as usize]))
    }

    pub(crate) fn index_positions_in_bit_order(&self) -> &[IndexPosition] {
        &self.bit_to_index
    }
}

impl Order for OrderTable {
    fn len(&self) -> usize {
        self.oids.len()
    }

    fn index_of(&self, oid: Oid) -> Option<IndexPosition> {
        self.by_oid.get(&oid).copied()
    }

    fn bit_at_index(&self, position: IndexPosition) -> BitPosition {
        self.index_to_bit[position.get() as usize]
    }

    fn oid_at_bit(&self, bit: BitPosition) -> Oid {
        self.oids[self.bit_to_index[bit.get() as usize].get() as usize]
    }
}

pub(crate) fn write(
    path: &Path,
    order: &OrderTable,
    kind: gix::hash::Kind,
    checksum: &gix_hash::ObjectId,
) -> Result<(), GitError> {
    let mut out = Vec::new();
    out.extend_from_slice(&RIDX_SIGNATURE.to_be_bytes());
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(&hash_id(kind).to_be_bytes());
    order
        .index_positions_in_bit_order()
        .iter()
        .for_each(|position| out.extend_from_slice(&position.get().to_be_bytes()));
    out.extend_from_slice(checksum.as_slice());
    let mut hasher = gix_hash::hasher(kind);
    hasher.update(&out);
    let digest = hasher
        .try_finalize()
        .map_err(|error| GitError::Backend(format!("revindex checksum: {error}")))?;
    out.extend_from_slice(digest.as_slice());
    super::writer::install(path, &out)
}

fn hash_id(kind: gix::hash::Kind) -> u32 {
    match kind {
        gix::hash::Kind::Sha256 => 2,
        _ => 1,
    }
}

pub(crate) enum Positions {
    Pack(gix_pack::index::File),
    Midx(gix_pack::multi_index::File),
}

impl Positions {
    fn len(&self) -> usize {
        match self {
            Positions::Pack(index) => index.num_objects() as usize,
            Positions::Midx(file) => file.num_objects() as usize,
        }
    }

    fn lookup(&self, oid: Oid) -> Option<IndexPosition> {
        match self {
            Positions::Pack(index) => index.lookup(oid.object_id()),
            Positions::Midx(file) => file.lookup(oid.object_id()),
        }
        .map(IndexPosition::new)
    }

    fn oid_at(&self, position: IndexPosition) -> Oid {
        match self {
            Positions::Pack(index) => Oid::from(index.oid_at_index(position.get()).to_owned()),
            Positions::Midx(file) => Oid::from(file.oid_at_index(position.get()).to_owned()),
        }
    }

    fn placement(&self, position: IndexPosition) -> Result<(u32, u64), GitError> {
        match self {
            Positions::Pack(index) => Ok((0, index.pack_offset_at_index(position.get()))),
            Positions::Midx(file) => file
                .pack_id_and_pack_offset_at_index(position.get())
                .map_err(|error| GitError::Backend(error.to_string())),
        }
    }
}

pub(crate) struct RevIndex {
    positions: Positions,
    map: memmap2::Mmap,
}

impl RevIndex {
    pub(crate) fn open(
        path: &Path,
        positions: Positions,
        kind: gix::hash::Kind,
        checksum: &gix_hash::ObjectId,
    ) -> Result<Option<Self>, GitError> {
        let Ok(file) = std::fs::File::open(path) else {
            return Ok(None);
        };
        let map = unsafe { memmap2::Mmap::map(&file) }
            .map_err(|error| GitError::Backend(format!("map revindex: {error}")))?;
        let raw = kind.len_in_bytes();
        let entries_end = RIDX_HEADER_LEN + 4 * positions.len();
        let valid = map.len() == entries_end + 2 * raw
            && map[..4] == RIDX_SIGNATURE.to_be_bytes()
            && map[4..8] == 1u32.to_be_bytes()
            && map[8..12] == hash_id(kind).to_be_bytes()
            && &map[entries_end..entries_end + raw] == checksum.as_slice();
        if !valid {
            return Err(GitError::Backend(format!(
                "revindex {} doesn't match its pack",
                path.display()
            )));
        }
        Ok(Some(Self { positions, map }))
    }

    pub(crate) fn len(&self) -> usize {
        self.positions.len()
    }

    fn index_at_bit(&self, bit: BitPosition) -> Result<IndexPosition, GitError> {
        let at = RIDX_HEADER_LEN + 4 * bit.get() as usize;
        let position = u32::from_be_bytes(self.map[at..at + 4].try_into().unwrap());
        if position as usize >= self.len() {
            return Err(GitError::Backend("revindex entry out of range".to_string()));
        }
        Ok(IndexPosition::new(position))
    }

    pub(crate) fn index_of(&self, oid: Oid) -> Option<IndexPosition> {
        self.positions.lookup(oid)
    }

    pub(crate) fn oid_at_bit(&self, bit: BitPosition) -> Result<Oid, GitError> {
        Ok(self.positions.oid_at(self.index_at_bit(bit)?))
    }

    pub(crate) fn locate(
        &self,
        oid: Oid,
    ) -> Result<Option<(IndexPosition, BitPosition)>, GitError> {
        let Some(position) = self.positions.lookup(oid) else {
            return Ok(None);
        };
        let target = self.positions.placement(position)?;
        let (mut low, mut high) = (0u32, self.len() as u32);
        while low < high {
            let mid = low + (high - low) / 2;
            let at = self
                .positions
                .placement(self.index_at_bit(BitPosition::new(mid))?)?;
            match at.cmp(&target) {
                std::cmp::Ordering::Less => low = mid + 1,
                std::cmp::Ordering::Greater => high = mid,
                std::cmp::Ordering::Equal => return Ok(Some((position, BitPosition::new(mid)))),
            }
        }
        Err(GitError::Backend(format!(
            "{oid} is missing from the revindex"
        )))
    }
}
