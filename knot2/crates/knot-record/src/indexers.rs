use std::collections::HashSet;
use std::time::Duration;

use knot_types::{
    AccountDid, Indexer, IndexerError, Indexers, Nsid, ParseError, RecordBody, RecordBodyError,
    RecordRkey, ServiceDid, UnixSeconds,
};
use serde::{Deserialize, Serialize, Serializer};

use crate::{CreatedAt, RecordError, encoded};

pub const INDEXERS_COLLECTION: &str = "org.tangled.space.syncers";

pub const INDEXERS_RKEY: &str = "self";

collection!(
    indexers_collection,
    INDEXERS_COLLECTION,
    "Indexers collection is valid NSID"
);

pub const ALLOW_COLLECTION: &str = "org.tangled.space.indexer.allow";

pub const BLOCKS_COLLECTION: &str = "org.tangled.space.indexer.blocks";

pub const BLOCKS_RKEY: &str = "self";

collection!(
    allow_collection,
    ALLOW_COLLECTION,
    "Indexer allow collection is valid NSID"
);

collection!(
    blocks_collection,
    BLOCKS_COLLECTION,
    "Indexer blocks collection is valid NSID"
);

pub fn allow_rkey(indexer: &ServiceDid) -> Result<RecordRkey, ParseError> {
    RecordRkey::new(indexer.as_str())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowRecord {
    lxm: Vec<Nsid>,
    ttl: Option<u64>,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl AllowRecord {
    pub fn new(
        indexer: &Indexer,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            lxm: indexer.lxm().to_vec(),
            ttl: indexer.ttl().map(|ttl| ttl.as_secs()),
            created_at: CreatedAt::at(created_at)?,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
struct AllowEncoding<'a> {
    lxm: &'a [Nsid],
    #[serde(skip_serializing_if = "Option::is_none")]
    ttl: Option<u64>,
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for AllowRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        AllowEncoding {
            lxm: &self.lxm,
            ttl: self.ttl,
            record_type: allow_collection(),
            created_at: &self.created_at,
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}

#[derive(Deserialize)]
struct StoredAllow {
    lxm: Vec<Nsid>,
    #[serde(default)]
    ttl: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowTerms {
    lxm: Vec<Nsid>,
    ttl: Option<Duration>,
}

impl AllowTerms {
    pub fn for_indexer(self, indexer: ServiceDid) -> Result<Indexer, IndexerError> {
        Indexer::new(indexer, self.lxm).map(|indexer| indexer.with_ttl(self.ttl))
    }
}

// the rkey names the indexer, so the record carries only what it may do
pub fn stored_allow(record: &RecordBody) -> Result<AllowTerms, String> {
    let stored: StoredAllow =
        serde_ipld_dagcbor::from_slice(record.as_bytes()).map_err(|error| error.to_string())?;
    if stored.lxm.is_empty() {
        return Err("an allow entry lists no methods".to_owned());
    }
    if stored.ttl == Some(0) {
        return Err("an allow entry's ttl can't be zero".to_owned());
    }
    Ok(AllowTerms {
        lxm: stored.lxm,
        ttl: stored.ttl.map(Duration::from_secs),
    })
}

pub fn blocked_of(dids: Vec<ServiceDid>) -> Result<Vec<ServiceDid>, IndexerError> {
    let mut seen = HashSet::new();
    match dids.iter().find(|did| !seen.insert(*did)) {
        Some(twice) => Err(IndexerError::Twice(twice.clone())),
        None => Ok(dids),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlocksRecord {
    indexers: Vec<ServiceDid>,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl BlocksRecord {
    pub fn new(
        indexers: Vec<ServiceDid>,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            indexers,
            created_at: CreatedAt::at(created_at)?,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
struct BlocksEncoding<'a> {
    indexers: &'a [ServiceDid],
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for BlocksRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        BlocksEncoding {
            indexers: &self.indexers,
            record_type: blocks_collection(),
            created_at: &self.created_at,
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}

#[derive(Deserialize)]
struct StoredBlocks {
    indexers: Vec<ServiceDid>,
}

pub fn stored_blocks(record: &RecordBody) -> Result<Vec<ServiceDid>, String> {
    let stored: StoredBlocks =
        serde_ipld_dagcbor::from_slice(record.as_bytes()).map_err(|error| error.to_string())?;
    blocked_of(stored.indexers).map_err(|error| error.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexerEntry {
    pub did: ServiceDid,
    pub lxm: Vec<Nsid>,
}

impl IndexerEntry {
    fn of(indexer: &Indexer) -> Self {
        Self {
            did: indexer.did().clone(),
            lxm: indexer.lxm().to_vec(),
        }
    }
}

pub fn indexers_of(entries: Vec<IndexerEntry>) -> Result<Indexers, IndexerError> {
    entries
        .into_iter()
        .map(|entry| Indexer::new(entry.did, entry.lxm))
        .collect::<Result<_, _>>()
        .and_then(Indexers::new)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexersRecord {
    indexers: Indexers,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl IndexersRecord {
    pub fn new(
        indexers: Indexers,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            indexers,
            created_at: CreatedAt::at(created_at)?,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
struct IndexersEncoding<'a> {
    #[serde(rename = "syncers")]
    indexers: Vec<IndexerEntry>,
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for IndexersRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        IndexersEncoding {
            indexers: self.indexers.iter().map(IndexerEntry::of).collect(),
            record_type: indexers_collection(),
            created_at: &self.created_at,
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}

// only the knot writes this, and a field we don't know comes from a newer knot
#[derive(Deserialize)]
struct StoredIndexers {
    #[serde(rename = "syncers")]
    indexers: Vec<IndexerEntry>,
}

pub fn stored_indexers(record: &RecordBody) -> Result<Indexers, String> {
    let stored: StoredIndexers =
        serde_ipld_dagcbor::from_slice(record.as_bytes()).map_err(|error| error.to_string())?;
    indexers_of(stored.indexers).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> AccountDid {
        AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap()
    }

    fn bobbin() -> Indexer {
        Indexer::new(
            ServiceDid::new("did:web:bobbin.example").unwrap(),
            vec![Nsid::new_owned("com.atproto.sync.getRepo").unwrap()],
        )
        .unwrap()
    }

    #[test]
    fn an_indexers_record_round_trips_through_its_stored_form() {
        let indexers = Indexers::new(vec![bobbin()]).unwrap();
        let record =
            IndexersRecord::new(indexers.clone(), UnixSeconds::new(1_755_090_096), editor())
                .unwrap();
        let body = record.body().unwrap();
        let value: serde_json::Value = serde_ipld_dagcbor::from_slice(body.as_bytes()).unwrap();
        assert_eq!(value["$type"], INDEXERS_COLLECTION);
        assert_eq!(value["syncers"][0]["did"], "did:web:bobbin.example");
        assert_eq!(value["syncers"][0]["lxm"][0], "com.atproto.sync.getRepo");
        assert_eq!(value["x-tngl-editor"], editor().as_str());
        assert_eq!(stored_indexers(&body).unwrap(), indexers);
    }

    fn bobbin_did() -> ServiceDid {
        ServiceDid::new("did:web:bobbin.example").unwrap()
    }

    #[test]
    fn an_allow_record_round_trips_through_its_stored_form() {
        let indexer = bobbin().with_ttl(Some(Duration::from_secs(86_400)));
        let record = AllowRecord::new(&indexer, UnixSeconds::new(1_755_090_096), editor()).unwrap();
        let body = record.body().unwrap();
        let value: serde_json::Value = serde_ipld_dagcbor::from_slice(body.as_bytes()).unwrap();
        assert_eq!(value["$type"], ALLOW_COLLECTION);
        assert_eq!(value["lxm"][0], "com.atproto.sync.getRepo");
        assert_eq!(value["ttl"], 86_400);
        assert_eq!(value["x-tngl-editor"], editor().as_str());
        assert_eq!(
            stored_allow(&body)
                .unwrap()
                .for_indexer(bobbin_did())
                .unwrap(),
            indexer
        );
    }

    #[test]
    fn an_allow_record_without_a_ttl_leaves_the_field_out() {
        let record =
            AllowRecord::new(&bobbin(), UnixSeconds::new(1_755_090_096), editor()).unwrap();
        let body = record.body().unwrap();
        let value: serde_json::Value = serde_ipld_dagcbor::from_slice(body.as_bytes()).unwrap();
        assert!(value.get("ttl").is_none());
        let terms = stored_allow(&body).unwrap();
        assert_eq!(terms.for_indexer(bobbin_did()).unwrap().ttl(), None);
    }

    #[test]
    fn a_zero_ttl_doesnt_read_back() {
        let indexer = bobbin().with_ttl(Some(Duration::ZERO));
        let body = AllowRecord::new(&indexer, UnixSeconds::new(1_755_090_096), editor())
            .unwrap()
            .body()
            .unwrap();
        assert!(stored_allow(&body).is_err());
    }

    #[test]
    fn a_blocks_record_round_trips_and_refuses_a_did_twice() {
        let blocked = vec![bobbin_did()];
        let body = BlocksRecord::new(blocked.clone(), UnixSeconds::new(1_755_090_096), editor())
            .unwrap()
            .body()
            .unwrap();
        let value: serde_json::Value = serde_ipld_dagcbor::from_slice(body.as_bytes()).unwrap();
        assert_eq!(value["$type"], BLOCKS_COLLECTION);
        assert_eq!(value["indexers"][0], "did:web:bobbin.example");
        assert_eq!(stored_blocks(&body).unwrap(), blocked);
        let twice = vec![bobbin_did(), bobbin_did()];
        assert_eq!(
            blocked_of(twice),
            Err(IndexerError::Twice(bobbin_did())),
            "a did can't be blocked twice"
        );
    }

    #[test]
    fn an_allow_key_is_the_indexers_did() {
        assert_eq!(
            allow_rkey(&bobbin_did()).unwrap().as_str(),
            "did:web:bobbin.example"
        );
    }
}
