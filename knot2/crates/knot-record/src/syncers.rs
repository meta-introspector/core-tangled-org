use knot_types::{
    AccountDid, Nsid, RecordBody, RecordBodyError, ServiceDid, Syncer, SyncerError, Syncers,
    UnixSeconds,
};
use serde::{Deserialize, Serialize, Serializer};

use crate::{CreatedAt, RecordError, encoded};

pub const SYNCERS_COLLECTION: &str = "org.tangled.space.syncers";

pub const SYNCERS_RKEY: &str = "self";

collection!(
    syncers_collection,
    SYNCERS_COLLECTION,
    "Syncers collection is valid NSID"
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncerEntry {
    pub did: ServiceDid,
    pub lxm: Vec<Nsid>,
}

impl SyncerEntry {
    fn of(syncer: &Syncer) -> Self {
        Self {
            did: syncer.did().clone(),
            lxm: syncer.lxm().to_vec(),
        }
    }
}

pub fn syncers_of(entries: Vec<SyncerEntry>) -> Result<Syncers, SyncerError> {
    entries
        .into_iter()
        .map(|entry| Syncer::new(entry.did, entry.lxm))
        .collect::<Result<_, _>>()
        .and_then(Syncers::new)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncersRecord {
    syncers: Syncers,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl SyncersRecord {
    pub fn new(
        syncers: Syncers,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            syncers,
            created_at: CreatedAt::at(created_at)?,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
struct SyncersEncoding<'a> {
    syncers: Vec<SyncerEntry>,
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for SyncersRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        SyncersEncoding {
            syncers: self.syncers.iter().map(SyncerEntry::of).collect(),
            record_type: syncers_collection(),
            created_at: &self.created_at,
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}

// only the knot writes this, and a field we don't know comes from a newer knot
#[derive(Deserialize)]
struct StoredSyncers {
    syncers: Vec<SyncerEntry>,
}

pub fn stored_syncers(record: &RecordBody) -> Result<Syncers, String> {
    let stored: StoredSyncers =
        serde_ipld_dagcbor::from_slice(record.as_bytes()).map_err(|error| error.to_string())?;
    syncers_of(stored.syncers).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> AccountDid {
        AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap()
    }

    fn bobbin() -> Syncer {
        Syncer::new(
            ServiceDid::new("did:web:bobbin.example").unwrap(),
            vec![Nsid::new_owned("com.atproto.sync.getRepo").unwrap()],
        )
        .unwrap()
    }

    #[test]
    fn a_syncers_record_round_trips_through_its_stored_form() {
        let syncers = Syncers::new(vec![bobbin()]).unwrap();
        let record =
            SyncersRecord::new(syncers.clone(), UnixSeconds::new(1_755_090_096), editor()).unwrap();
        let body = record.body().unwrap();
        let value: serde_json::Value = serde_ipld_dagcbor::from_slice(body.as_bytes()).unwrap();
        assert_eq!(value["$type"], SYNCERS_COLLECTION);
        assert_eq!(value["syncers"][0]["did"], "did:web:bobbin.example");
        assert_eq!(value["syncers"][0]["lxm"][0], "com.atproto.sync.getRepo");
        assert_eq!(value["x-tngl-editor"], editor().as_str());
        assert_eq!(stored_syncers(&body).unwrap(), syncers);
    }
}
