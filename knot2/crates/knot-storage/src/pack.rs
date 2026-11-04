use std::collections::HashSet;
use std::fmt;
use std::time::Duration;

use knot_types::{ObjectCount, Oid, UnixSeconds};

use crate::{
    ByteSink, IngestError, RefGeneration, RefUpdate, RefUpdateError, RepoStores, StorageError,
};

const MAX_OBJECTS: ObjectCount = ObjectCount::new(16_000_000);
const MAX_OBJECT_BYTES: MaxObjectBytes = MaxObjectBytes::new(512 * 1024 * 1024);
const MAX_TOTAL_BYTES: MaxTotalBytes = MaxTotalBytes::new(16 * 1024 * 1024 * 1024);
const MAX_DELTA_DEPTH: DeltaDepth = DeltaDepth::new(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackLimits {
    pub max_objects: ObjectCount,
    pub max_object_bytes: MaxObjectBytes,
    pub max_total_bytes: MaxTotalBytes,
    pub max_delta_depth: DeltaDepth,
}

impl Default for PackLimits {
    fn default() -> Self {
        Self {
            max_objects: MAX_OBJECTS,
            max_object_bytes: MAX_OBJECT_BYTES,
            max_total_bytes: MAX_TOTAL_BYTES,
            max_delta_depth: MAX_DELTA_DEPTH,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeltaDepth(usize);

impl DeltaDepth {
    pub const ZERO: Self = Self(0);

    pub const fn new(depth: usize) -> Self {
        Self(depth)
    }

    pub const fn get(self) -> usize {
        self.0
    }

    pub const fn deeper(self) -> Self {
        Self(self.0 + 1)
    }

    pub const fn exceeds(self, max: DeltaDepth) -> bool {
        self.0 > max.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MaxObjectBytes(u64);

impl MaxObjectBytes {
    pub const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub const fn exceeded_by(self, size: u64) -> bool {
        size > self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MaxTotalBytes(u64);

impl MaxTotalBytes {
    pub const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub const fn exceeded_by(self, size: u64) -> bool {
        size > self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackLimit {
    Objects,
    ObjectBytes,
    TotalBytes,
    DeltaDepth,
}

impl fmt::Display for PackLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PackLimit::Objects => "object count",
            PackLimit::ObjectBytes => "per-object size",
            PackLimit::TotalBytes => "total decompressed size",
            PackLimit::DeltaDepth => "delta chain depth",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TreeDepth(u32);

impl TreeDepth {
    pub const fn new(depth: u32) -> Self {
        Self(depth)
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    pub const fn deeper(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    pub const fn is_exhausted(self) -> bool {
        self.0 == 0
    }

    pub const fn shallower(self) -> Self {
        Self(self.0.saturating_sub(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    None,
    BlobNone,
    BlobLimit(u64),
    TreeDepth(TreeDepth),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackBudget {
    max_objects: ObjectCount,
    stall: Option<Duration>,
}

impl PackBudget {
    pub fn new(max_objects: ObjectCount, stall: Duration) -> Self {
        Self {
            max_objects,
            stall: Some(stall),
        }
    }

    pub fn unbounded() -> Self {
        Self {
            max_objects: ObjectCount::new(usize::MAX),
            stall: None,
        }
    }

    pub fn max_objects(self) -> ObjectCount {
        self.max_objects
    }

    pub fn stall(self) -> Option<Duration> {
        self.stall
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WantOids(Vec<Oid>);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HaveOids(Vec<Oid>);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShallowCut(Vec<Oid>);

macro_rules! oid_set {
    ($name:ident) => {
        impl $name {
            pub fn new(oids: Vec<Oid>) -> Self {
                Self(oids)
            }

            pub fn as_slice(&self) -> &[Oid] {
                &self.0
            }

            pub fn iter(&self) -> std::slice::Iter<'_, Oid> {
                self.0.iter()
            }

            pub fn len(&self) -> usize {
                self.0.len()
            }

            pub fn is_empty(&self) -> bool {
                self.0.is_empty()
            }
        }

        impl FromIterator<Oid> for $name {
            fn from_iter<I: IntoIterator<Item = Oid>>(iter: I) -> Self {
                Self(iter.into_iter().collect())
            }
        }
    };
}

oid_set!(WantOids);
oid_set!(HaveOids);
oid_set!(ShallowCut);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackHash(Oid);

impl PackHash {
    pub fn new(value: &str) -> Option<Self> {
        Oid::from_hex(value).ok().map(Self)
    }

    pub fn to_hex(&self) -> String {
        self.0.to_hex()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackQuery {
    pub wants: WantOids,
    pub haves: HaveOids,
    pub shallow: ShallowCut,
    pub filter: Filter,
    pub thin: bool,
    pub budget: PackBudget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub send: Vec<Oid>,
    pub client_has: HashSet<Oid>,
    pub thin: bool,
}

impl Selection {
    pub fn count(&self) -> ObjectCount {
        ObjectCount::new(self.send.len())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackStats {
    pub objects: ObjectCount,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackEntry {
    pub hash: PackHash,
    pub bytes: u64,
    pub modified: UnixSeconds,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedSummary {
    pub self_contained: bool,
    pub present: HashSet<Oid>,
}

pub trait PackStore: Send + Sync {
    fn begin_ingest(&self, limits: PackLimits) -> Result<Box<dyn IngestSession>, StorageError>;

    fn select(&self, query: &PackQuery) -> Result<Selection, StorageError>;

    fn write_pack(&self, selection: &Selection, out: ByteSink) -> Result<PackStats, StorageError>;

    fn packs(&self) -> Result<Vec<PackEntry>, StorageError>;
}

pub trait IngestSession: Send {
    fn write(&mut self, chunk: &[u8]) -> Result<(), StorageError>;

    fn finish(self: Box<Self>) -> Result<Box<dyn StagedIngest>, IngestError>;
}

pub trait StagedIngest: Send {
    fn stores(&self) -> &RepoStores;

    fn summary(&self) -> &StagedSummary;

    fn apply(self: Box<Self>, updates: &[RefUpdate]) -> Result<RefGeneration, RefUpdateError>;

    fn abort(self: Box<Self>) -> Result<(), StorageError>;
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::ObjectType;

    use super::*;

    // TODO: make these configurable! Keep forgetting.
    #[test]
    fn default_pack_limits_to_the_maximums() {
        let limits = PackLimits::default();
        assert_eq!(limits.max_objects.get(), 16_000_000);
        assert_eq!(limits.max_object_bytes.get(), 512 * 1024 * 1024);
        assert_eq!(limits.max_total_bytes.get(), 16 * 1024 * 1024 * 1024);
        assert_eq!(limits.max_delta_depth.get(), 50);
    }

    #[test]
    fn limit_labels_match() {
        assert_eq!(PackLimit::Objects.to_string(), "object count");
        assert_eq!(PackLimit::ObjectBytes.to_string(), "per-object size");
        assert_eq!(PackLimit::TotalBytes.to_string(), "total decompressed size");
        assert_eq!(PackLimit::DeltaDepth.to_string(), "delta chain depth");
    }

    #[test]
    fn selection_only_counts_what_it_sends_in_practice() {
        let a = Oid::from_hex("1111111111111111111111111111111111111111").unwrap();
        let b = Oid::from_hex("2222222222222222222222222222222222222222").unwrap();
        let selection = Selection {
            send: vec![a, b],
            client_has: HashSet::from([a]),
            thin: true,
        };
        assert_eq!(selection.count(), ObjectCount::new(2));
    }

    #[derive(Default)]
    struct MapState {
        objects: HashMap<Oid, (ObjectType, Vec<u8>)>,
        next: u64,
    }

    struct MapObjects(parking_lot::Mutex<MapState>);

    impl MapObjects {
        fn fresh(&self) -> Oid {
            let mut state = self.0.lock();
            state.next += 1;
            Oid::from_hex(&format!("{:040x}", state.next)).unwrap()
        }
    }

    impl crate::ObjectStore for MapObjects {
        fn contains(&self, oid: &Oid) -> Result<bool, StorageError> {
            Ok(self.0.lock().objects.contains_key(oid))
        }

        fn header(&self, oid: &Oid) -> Result<Option<(ObjectType, u64)>, StorageError> {
            Ok(self
                .0
                .lock()
                .objects
                .get(oid)
                .map(|(kind, bytes)| (*kind, bytes.len() as u64)))
        }

        fn read(
            &self,
            oid: &Oid,
            _limit: crate::ReadLimit,
        ) -> Result<Option<Vec<u8>>, StorageError> {
            Ok(self
                .0
                .lock()
                .objects
                .get(oid)
                .map(|(_, bytes)| bytes.clone()))
        }

        fn reader(&self, oid: &Oid) -> Result<Option<crate::ByteSource>, StorageError> {
            Ok(self
                .0
                .lock()
                .objects
                .get(oid)
                .map(|(_, bytes)| crate::ByteSource::from_vec(bytes.clone())))
        }

        fn put(&self, kind: ObjectType, bytes: &[u8]) -> Result<Oid, StorageError> {
            let oid = self.fresh();
            self.0.lock().objects.insert(oid, (kind, bytes.to_vec()));
            Ok(oid)
        }
    }

    #[test]
    fn default_put_batch_stores_every_object_in_order() {
        use crate::ObjectStore;

        let store = MapObjects(parking_lot::Mutex::new(MapState::default()));
        let blob = (ObjectType::Blob, b"kelp".to_vec());
        let tree = (ObjectType::Tree, b"tree".to_vec());
        let dyn_store: &dyn ObjectStore = &store;
        let oids = dyn_store.put_batch(&[blob, tree]).unwrap();
        assert_eq!(oids.len(), 2);
        assert_ne!(oids[0], oids[1]);
        assert_eq!(
            dyn_store.read(&oids[0], crate::ReadLimit::ENTIRE).unwrap(),
            Some(b"kelp".to_vec())
        );
        assert_eq!(
            dyn_store.header(&oids[1]).unwrap(),
            Some((ObjectType::Tree, 4))
        );
    }

    fn _every_pack_trait_stays_dyn_callable(
        _: &dyn PackStore,
        _: &dyn IngestSession,
        _: &dyn StagedIngest,
    ) {
    }
}
