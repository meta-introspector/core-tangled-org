use knot_types::{
    AccountDid, Indexer, IndexerError, Indexers, Nsid, RecordBody, RecordBodyError, ServiceDid,
    UnixSeconds,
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
}
