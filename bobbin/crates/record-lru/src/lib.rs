use std::cell::RefCell;
use std::sync::Arc;
use std::sync::OnceLock;

use bobbin_types::record::RecordBody;
use bytes::Bytes;
use jacquard_common::DefaultStr;
use jacquard_common::types::cid::IpldCid;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::{AtUri, Cid};
use quick_cache::sync::Cache;
use quick_cache::{OptionsBuilder, Weighter};
use zstd::bulk::{Compressor, Decompressor};
use zstd::dict::{DecoderDictionary, EncoderDictionary};

static RECORD_DICT: &[u8] = include_bytes!("record.dict");
const COMPRESS_LEVEL: i32 = 1;

static ENCODER_DICT: OnceLock<EncoderDictionary<'static>> = OnceLock::new();
static DECODER_DICT: OnceLock<DecoderDictionary<'static>> = OnceLock::new();

fn encoder_dict() -> &'static EncoderDictionary<'static> {
    ENCODER_DICT.get_or_init(|| EncoderDictionary::copy(RECORD_DICT, COMPRESS_LEVEL))
}

fn decoder_dict() -> &'static DecoderDictionary<'static> {
    DECODER_DICT.get_or_init(|| DecoderDictionary::copy(RECORD_DICT))
}

thread_local! {
    static COMPRESSOR: RefCell<Compressor<'static>> = RefCell::new(
        Compressor::with_prepared_dictionary(encoder_dict()).expect("zstd compressor init"),
    );
    static DECOMPRESSOR: RefCell<Decompressor<'static>> = RefCell::new(
        Decompressor::with_prepared_dictionary(decoder_dict()).expect("zstd decompressor init"),
    );
}

pub trait RecordStore: Send + Sync {
    fn get(&self, uri: &AtUri<DefaultStr>) -> Option<Arc<RecordBody>>;
    fn put(&self, uri: AtUri<DefaultStr>, body: Arc<RecordBody>);
    fn put_packed(&self, uri: AtUri<DefaultStr>, body: PackedBody) {
        if let Ok(body) = body.unpack(&uri) {
            self.put(uri, body);
        }
    }
    fn remove(&self, uri: &AtUri<DefaultStr>);
    fn remove_repo(&self, did: &Did<DefaultStr>);
    fn cache_stats(&self) -> Option<CacheStats> {
        None
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CacheStats {
    pub weight: u64,
    pub len: u64,
    pub capacity: u64,
}

pub struct NoopRecordStore;

impl RecordStore for NoopRecordStore {
    fn get(&self, _uri: &AtUri<DefaultStr>) -> Option<Arc<RecordBody>> {
        None
    }
    fn put(&self, _uri: AtUri<DefaultStr>, _body: Arc<RecordBody>) {}
    fn put_packed(&self, _uri: AtUri<DefaultStr>, _body: PackedBody) {}
    fn remove(&self, _uri: &AtUri<DefaultStr>) {}
    fn remove_repo(&self, _did: &Did<DefaultStr>) {}
}

#[derive(Clone, Debug)]
pub struct CacheCapacity {
    pub bytes: u64,
    pub estimated_items: usize,
}

impl CacheCapacity {
    pub fn from_bytes(bytes: u64) -> Self {
        const TYPICAL_RECORD_BYTES: u64 = 512;
        let estimated = bytes.div_ceil(TYPICAL_RECORD_BYTES).max(64) as usize;
        Self {
            bytes,
            estimated_items: estimated,
        }
    }
}

// cache hits clone under the shard lock. keep the payload shared until lookup finishes
#[derive(Clone)]
enum Payload {
    Raw(Arc<[u8]>),
    Zstd {
        compressed: Arc<[u8]>,
        plain_len: u32,
    },
}

impl Payload {
    fn pack(value: Bytes) -> Self {
        if let Ok(plain_len) = u32::try_from(value.len())
            && let Ok(compressed) = COMPRESSOR.with_borrow_mut(|c| c.compress(&value))
            && compressed.len() < value.len()
        {
            return Self::Zstd {
                compressed: Arc::from(compressed.as_slice()),
                plain_len,
            };
        }
        Self::Raw(Arc::from(value.as_ref()))
    }

    fn bytes(&self) -> &Arc<[u8]> {
        match self {
            Self::Raw(bytes)
            | Self::Zstd {
                compressed: bytes, ..
            } => bytes,
        }
    }

    fn plain(self) -> Result<Bytes, Arc<[u8]>> {
        match self {
            Self::Raw(bytes) => Ok(Bytes::from_owner(bytes)),
            Self::Zstd {
                compressed,
                plain_len,
            } => DECOMPRESSOR
                .with_borrow_mut(|d| d.decompress(&compressed, plain_len as usize))
                .map(Bytes::from)
                .map_err(|_| compressed),
        }
    }
}

#[derive(Clone)]
enum StoredCid {
    Str(DefaultStr),
    Ipld(Arc<(IpldCid, DefaultStr)>),
}

impl StoredCid {
    fn pack(cid: Cid<DefaultStr>) -> Self {
        match cid {
            Cid::Str(s) => Self::Str(s),
            Cid::Ipld { cid, s } => Self::Ipld(Arc::new((cid, s))),
        }
    }

    fn unpack(self) -> Cid<DefaultStr> {
        match self {
            Self::Str(s) => Cid::Str(s),
            Self::Ipld(parsed) => {
                let (cid, s) = Arc::unwrap_or_clone(parsed);
                Cid::Ipld { cid, s }
            }
        }
    }

    fn heap_weight(&self) -> usize {
        let (s, outer) = match self {
            Self::Str(s) => (s, 0),
            Self::Ipld(parsed) => (
                &parsed.1,
                allocation_weight(std::mem::size_of_val(parsed.as_ref()) + ARC_HEADER),
            ),
        };
        let text = if s.is_heap_allocated() {
            allocation_weight(s.len() + ARC_HEADER)
        } else {
            0
        };
        outer.saturating_add(text)
    }
}

#[derive(Clone)]
pub struct PackedBody {
    cid: StoredCid,
    payload: Payload,
}

impl PackedBody {
    pub fn pack(cid: Cid<DefaultStr>, value: Bytes) -> Self {
        Self {
            cid: StoredCid::pack(cid),
            payload: Payload::pack(value),
        }
    }

    pub fn cid(&self) -> Cid<DefaultStr> {
        self.cid.clone().unpack()
    }

    fn unpack(self, uri: &AtUri<DefaultStr>) -> Result<Arc<RecordBody>, Arc<[u8]>> {
        Ok(Arc::new(RecordBody {
            uri: uri.clone(),
            value: self.payload.plain()?,
            cid: self.cid.unpack(),
        }))
    }
}

#[derive(Clone)]
struct ByteWeighter;

const ARC_HEADER: usize = 2 * size_of::<usize>();
// resident entry size plus slab links, table slots, and ghost headroom
const ENTRY_OVERHEAD: usize = (size_of::<Box<str>>() + size_of::<PackedBody>() + 16) * 3 / 2 + 8;

fn allocation_weight(bytes: usize) -> usize {
    // round up like jemalloc's four size classes per doubling, minimum 16 bytes
    bytes
        .checked_next_power_of_two()
        .and_then(|n| bytes.checked_next_multiple_of(16.max(n / 8)))
        .unwrap_or(usize::MAX)
}

impl Weighter<Box<str>, PackedBody> for ByteWeighter {
    fn weight(&self, key: &Box<str>, val: &PackedBody) -> u64 {
        let key = allocation_weight(key.len());
        let payload = allocation_weight(val.payload.bytes().len() + ARC_HEADER);
        [ENTRY_OVERHEAD, key, payload, val.cid.heap_weight()]
            .into_iter()
            .fold(0, usize::saturating_add) as u64
    }
}

pub struct LruRecordStore {
    cache: Cache<Box<str>, PackedBody, ByteWeighter>,
}

impl LruRecordStore {
    pub fn new(capacity: CacheCapacity) -> Self {
        let options = OptionsBuilder::new()
            .estimated_items_capacity(capacity.estimated_items)
            .weight_capacity(capacity.bytes)
            .ghost_allocation(1.0 / 16.0)
            .build()
            .expect("cache options");
        Self {
            cache: Cache::with_options(
                options,
                ByteWeighter,
                Default::default(),
                Default::default(),
            ),
        }
    }
}

impl RecordStore for LruRecordStore {
    fn get(&self, uri: &AtUri<DefaultStr>) -> Option<Arc<RecordBody>> {
        self.cache
            .get(uri.as_str())?
            .unpack(uri)
            .inspect_err(|bad| {
                self.cache
                    .remove_if(uri.as_str(), |body| Arc::ptr_eq(body.payload.bytes(), bad));
            })
            .ok()
    }

    fn put(&self, uri: AtUri<DefaultStr>, body: Arc<RecordBody>) {
        self.put_packed(uri, PackedBody::pack(body.cid.clone(), body.value.clone()));
    }

    fn put_packed(&self, uri: AtUri<DefaultStr>, body: PackedBody) {
        self.cache.insert(uri.as_str().into(), body);
    }

    fn remove(&self, uri: &AtUri<DefaultStr>) {
        self.cache.remove(uri.as_str());
    }

    fn remove_repo(&self, did: &Did<DefaultStr>) {
        let prefix = format!("at://{did}/");
        self.cache.retain(|uri, _| !uri.starts_with(&prefix));
    }

    fn cache_stats(&self) -> Option<CacheStats> {
        Some(CacheStats {
            weight: self.cache.weight(),
            len: self.cache.len() as u64,
            capacity: self.cache.capacity(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::at;
    use jacquard_common::types::string::Cid;

    fn body(uri: AtUri<DefaultStr>, payload: &[u8]) -> Arc<RecordBody> {
        let cid: Cid<DefaultStr> = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i"
            .parse()
            .unwrap();
        Arc::new(RecordBody {
            uri,
            cid,
            value: Bytes::copy_from_slice(payload),
        })
    }

    fn high_entropy(seed: u64, len: usize) -> Vec<u8> {
        use std::hash::{Hash, Hasher};
        let mut out = Vec::with_capacity(len);
        let mut counter = seed;
        while out.len() < len {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            counter.hash(&mut hasher);
            out.extend_from_slice(&hasher.finish().to_le_bytes());
            counter = counter.wrapping_add(1);
        }
        out.truncate(len);
        out
    }

    #[test]
    fn put_then_get_round_trips_through_compression() {
        let store = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        let uri = at("at://did:plc:nel/sh.tangled.repo/r1");
        let payload = br#"{"$type":"sh.tangled.repo","name":"oyster","knot":"oyster.cafe"}"#;
        let b = body(uri.clone(), payload);
        store.put(uri.clone(), b.clone());
        let got = store.get(&uri).expect("hit");
        assert_eq!(got.value, b.value, "decompressed body must equal original");
        assert_eq!(got.cid, b.cid);
    }

    #[test]
    fn a_packed_body_reads_back_like_a_put_one() {
        let store = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        let uri = at("at://did:plc:nel/sh.tangled.repo/r1");
        let payload = br#"{"$type":"sh.tangled.repo","name":"oyster","knot":"oyster.cafe"}"#;
        let b = body(uri.clone(), payload);
        store.put_packed(
            uri.clone(),
            PackedBody::pack(b.cid.clone(), b.value.clone()),
        );
        let got = store.get(&uri).expect("hit");
        assert_eq!(got.value, b.value);
        assert_eq!(got.cid, b.cid);
    }

    #[test]
    fn remove_evicts_entry() {
        let store = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        let uri = at("at://did:plc:nel/sh.tangled.repo/r1");
        store.put(uri.clone(), body(uri.clone(), br#"{"v":1}"#));
        assert!(store.get(&uri).is_some());
        store.remove(&uri);
        assert!(store.get(&uri).is_none());
    }

    #[test]
    fn miss_returns_none() {
        let store = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        assert!(
            store
                .get(&at("at://did:plc:abalone/sh.tangled.repo/r1"))
                .is_none()
        );
    }

    #[test]
    fn byte_capacity_evicts_incompressible_entries() {
        let store = LruRecordStore::new(CacheCapacity::from_bytes(2_048));
        let resident = (0..16)
            .map(|i| {
                let uri = at(&format!(
                    "at://did:plc:olaren/org.tangled.snippet.string/r{i}"
                ));
                store.put(uri.clone(), body(uri.clone(), &high_entropy(i, 900)));
                uri
            })
            .collect::<Vec<_>>()
            .iter()
            .filter(|uri| store.get(uri).is_some())
            .count();
        assert!(
            resident < 16,
            "byte cap must evict incompressible bodies, observed {resident} of 16 resident"
        );
    }

    #[test]
    fn a_bad_frame_is_evicted_on_read() {
        let store = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        let uri = at("at://did:plc:nel/sh.tangled.repo/r1");
        let bad = PackedBody {
            cid: StoredCid::Str("cid".into()),
            payload: Payload::Zstd {
                compressed: Arc::from([0xff]),
                plain_len: 42,
            },
        };
        store.put_packed(uri.clone(), bad);
        assert_eq!(store.cache.len(), 1);
        assert!(store.get(&uri).is_none());
        assert_eq!(store.cache.len(), 0);
    }

    #[test]
    fn capacity_estimates_items_floor() {
        let cap = CacheCapacity::from_bytes(0);
        assert_eq!(cap.estimated_items, 64, "tiny caches still need a floor");
    }

    #[test]
    fn incompressible_body_round_trips_via_raw() {
        let store = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        let uri = at("at://did:plc:olaren/org.tangled.snippet.string/r1");
        let payload = high_entropy(7, 300);
        let stored = body(uri.clone(), &payload);
        store.put(uri.clone(), stored.clone());
        let got = store.get(&uri).expect("hit");
        assert_eq!(
            got.value, stored.value,
            "incompressible body must round-trip byte-exact through the raw path"
        );
    }

    #[test]
    fn cid_round_trip_preserves_parsed_form_and_string_spelling() {
        let store = LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024));
        let uri = at("at://did:plc:olaren/org.tangled.git.refs/self");
        let seed = body(uri.clone(), br#"{"v":1}"#);
        let ipld = seed.cid.to_ipld().unwrap();
        let alternate = ipld
            .to_string_of_base(jacquard_common::types::cid::ATP_CID_BASE)
            .unwrap()
            .to_ascii_uppercase();
        for cid in [
            Cid::Str(alternate.clone().into()),
            Cid::Ipld {
                cid: ipld,
                s: alternate.into(),
            },
        ] {
            let packed = PackedBody::pack(cid.clone(), seed.value.clone());
            assert_eq!(packed.cid(), cid);
            store.put_packed(uri.clone(), packed);
            let got = store.get(&uri).unwrap();
            assert_eq!(got.cid, cid);
            assert_eq!(got.cid.as_str(), cid.as_str());
        }
    }
}
