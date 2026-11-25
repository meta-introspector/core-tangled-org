//! Generic atproto repository store on git: one linear chain of snapshots under a single ref.
//!
//! ```text
//! <ref> → commit (one atproto commit each)
//!   tree:
//!     COMMIT                          atproto commit over the MST root, signed at write time
//!     record/<nsid>/<hash2>/<rkey>    dag-cbor record bytes, stored as given
//! ```

mod error;
pub mod git;
pub mod index;
pub mod mst;
mod proof;
mod read;
mod write;

use std::path::Path;

use cid::Cid;
use gix::ObjectId;
use gix::bstr::{BStr, BString, ByteSlice};
use jacquard_common::SmolStr;
use jacquard_common::types::datetime::Datetime;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::tid::Tid;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::Digest;

pub use error::Error;
pub use read::{ChainCommit, Snapshot};
pub use write::{Committed, Op, Tx};

pub const ATPROTO_REF: &str = "refs/atproto/commits/v1";
const COMMIT_FILE: &str = "COMMIT";
const RECORDS_DIR: &str = "record";
const DAG_CBOR_CODEC: u64 = 0x71;
const SHA2_256_CODE: u64 = 0x12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub collection: Nsid,
    pub rkey: Rkey,
}

impl Ord for Address {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (&self.collection, self.rkey.as_str()).cmp(&(&other.collection, other.rkey.as_str()))
    }
}

impl PartialOrd for Address {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.collection, self.rkey.as_str())
    }
}

impl Address {
    pub fn new(collection: Nsid, rkey: Rkey) -> Self {
        Self { collection, rkey }
    }

    /// `record/<nsid>/<hash2>/<rkey>` in the chain's tree.
    pub fn path(&self) -> BString {
        let rkey = self.rkey.as_str();
        let shard = sha2::Sha256::digest(rkey.as_bytes())[0];
        format!("{RECORDS_DIR}/{}/{shard:02x}/{rkey}", self.collection).into()
    }

    pub fn from_path(path: &BStr) -> Option<Self> {
        let mut parts = path.to_str().ok()?.split('/');
        match (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) {
            (Some(RECORDS_DIR), Some(collection), Some(_), Some(rkey), None) => Some(Self::new(
                Nsid::new_owned(collection).ok()?,
                Rkey::new_owned(rkey).ok()?,
            )),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    pub commit: ObjectId,
    pub time: Datetime,
    pub cid: Cid,
    /// git blob object ID
    pub blob: ObjectId,
}

pub struct Store {
    git: git::Repository,
    chain: gix::refs::FullName,
}

pub(crate) fn datetime_from_git_time(time: gix::date::Time) -> Datetime {
    let time = chrono::DateTime::from_timestamp(time.seconds, 0).unwrap_or_default();
    Datetime::new(time.fixed_offset())
}

pub(crate) fn chain_signature(time: &Datetime) -> gix::actor::Signature {
    gix::actor::Signature {
        name: "atproto".into(),
        email: "atproto@localhost".into(),
        time: gix::date::Time::new(time.as_ref().timestamp(), 0),
    }
}

pub fn dag_cbor_cid(bytes: &[u8]) -> Cid {
    let digest = sha2::Sha256::digest(bytes);
    let mh = cid::multihash::Multihash::wrap(SHA2_256_CODE, &digest)
        .expect("SHA-256 digest is 32 bytes, well within multihash capacity");
    Cid::new_v1(DAG_CBOR_CODEC, mh)
}

pub(crate) mod oid {
    use gix::ObjectId;
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(id: &ObjectId, serializer: S) -> Result<S::Ok, S::Error> {
        serde_bytes::Bytes::new(id.as_bytes()).serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<ObjectId, D::Error> {
        let bytes = serde_bytes::ByteBuf::deserialize(deserializer)?;
        ObjectId::try_from(bytes.as_slice()).map_err(D::Error::custom)
    }

    #[derive(Serialize, Deserialize)]
    pub(crate) struct Raw(#[serde(with = "self")] pub ObjectId);

    pub mod option {
        use super::*;

        pub fn serialize<S: Serializer>(
            id: &Option<ObjectId>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            id.map(Raw).serialize(serializer)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<ObjectId>, D::Error> {
            Ok(Option::<Raw>::deserialize(deserializer)?.map(|raw| raw.0))
        }
    }

    pub mod values {
        use std::collections::BTreeMap;

        use super::*;

        pub fn serialize<K: Serialize, S: Serializer>(
            map: &BTreeMap<K, ObjectId>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            serializer.collect_seq(map.iter().map(|(key, id)| (key, Raw(*id))))
        }

        pub fn deserialize<'de, K, D>(deserializer: D) -> Result<BTreeMap<K, ObjectId>, D::Error>
        where
            K: Deserialize<'de> + Ord,
            D: Deserializer<'de>,
        {
            Ok(Vec::<(K, Raw)>::deserialize(deserializer)?
                .into_iter()
                .map(|(key, raw)| (key, raw.0))
                .collect())
        }
    }
}

pub(crate) fn load_sidecar<T: DeserializeOwned>(path: &Path) -> Result<T, Error> {
    Ok(serde_ipld_dagcbor::from_slice(&std::fs::read(path)?)?)
}

pub(crate) fn save_sidecar<T: Serialize>(path: &Path, value: &T) -> Result<(), Error> {
    let staged = path.with_added_extension("tmp");
    std::fs::write(&staged, serde_ipld_dagcbor::to_vec(value)?)?;
    Ok(std::fs::rename(staged, path)?)
}

pub(crate) struct Catchup {
    pub(crate) tip: Option<ObjectId>,
    pub(crate) indexed_tip_not_in_chain: bool,
    pub(crate) steps: Vec<git::LogEntry>,
}

impl Store {
    pub fn open(repo: gix::Repository) -> Self {
        Self::open_at(
            repo,
            ATPROTO_REF
                .try_into()
                .expect("ATPROTO_REF is a valid full ref name"),
        )
    }

    pub fn open_at(repo: gix::Repository, chain: gix::refs::FullName) -> Self {
        Self {
            git: git::Repository::open(repo),
            chain,
        }
    }

    pub fn tip(&self) -> Result<Option<ObjectId>, Error> {
        Ok(self.git.ref_target(self.chain.as_ref())?)
    }

    pub fn signed_tip(&self) -> Result<Option<(Cid, Tid)>, Error> {
        self.tip()?
            .map(|tip| {
                let bytes = self.signed_commit_bytes(tip)?;
                let signed = jacquard_repo::commit::Commit::<SmolStr>::from_cbor(&bytes)?;
                Ok((dag_cbor_cid(&bytes), signed.rev().clone()))
            })
            .transpose()
    }

    pub(crate) fn signed_rev_and_root(&self, commit: ObjectId) -> Result<(Tid, Cid), Error> {
        let bytes = self.signed_commit_bytes(commit)?;
        let signed = jacquard_repo::commit::Commit::<SmolStr>::from_cbor(&bytes)?;
        Ok((signed.rev().clone(), *signed.data()))
    }

    pub fn signed_commit_bytes(&self, commit: ObjectId) -> Result<Vec<u8>, Error> {
        let oid = self
            .git
            .blob_at(commit, COMMIT_FILE.into())?
            .ok_or_else(|| Error::Inconsistent(format!("{commit} has no {COMMIT_FILE}")))?;
        Ok(self.git.read_blob(oid)?)
    }

    pub(crate) fn record_oid_at(
        &self,
        commit: ObjectId,
        address: &Address,
    ) -> Result<Option<ObjectId>, Error> {
        Ok(self.git.blob_at(commit, address.path().as_ref())?)
    }

    pub fn record_bytes_at_tip(&self, address: &Address) -> Result<Option<Vec<u8>>, Error> {
        let Some(tip) = self.tip()? else {
            return Ok(None);
        };
        Ok(self
            .record_oid_at(tip, address)?
            .map(|oid| self.git.read_blob(oid))
            .transpose()?)
    }

    pub fn records_at_tip(&self, collection: &Nsid) -> Result<Vec<(Rkey, Vec<u8>)>, Error> {
        let Some(tip) = self.tip()? else {
            return Ok(Vec::new());
        };
        let dir = BString::from(format!("{RECORDS_DIR}/{collection}"));
        self.git
            .ls_subtree(tip, dir.as_ref())?
            .into_iter()
            .map(|(path, oid)| {
                let path = BString::from(format!("{dir}/{path}"));
                let address = Address::from_path(path.as_ref())
                    .ok_or_else(|| Error::Inconsistent(format!("{path} isn't a record path")))?;
                Ok((address.rkey, self.git.read_blob(oid)?))
            })
            .collect()
    }

    pub(crate) fn record_oids_at(
        &self,
        commit: ObjectId,
    ) -> Result<Vec<(Address, ObjectId)>, Error> {
        Ok(self
            .git
            .ls_tree(commit)?
            .into_iter()
            .filter_map(|(path, oid)| Some((Address::from_path(path.as_ref())?, oid)))
            .collect())
    }

    pub(crate) fn changed_record_oids(
        &self,
        from: Option<ObjectId>,
        to: ObjectId,
    ) -> Result<Vec<(Address, Option<ObjectId>)>, Error> {
        Ok(self
            .git
            .changed_blobs(from, to)?
            .into_iter()
            .filter_map(|(path, oid)| Some((Address::from_path(path.as_ref())?, oid)))
            .collect())
    }

    pub(crate) fn commits_after(&self, indexed: Option<ObjectId>) -> Result<Catchup, Error> {
        let tip = self.tip()?;
        let mut steps = Vec::new();
        let mut reached_indexed = false;
        for entry in self.git.log(tip) {
            let entry = entry?;
            if Some(entry.id) == indexed {
                reached_indexed = true;
                break;
            }
            steps.push(entry);
        }
        steps.reverse();
        Ok(Catchup {
            tip,
            indexed_tip_not_in_chain: indexed.is_some() && !reached_indexed,
            steps,
        })
    }

    pub fn list_record_versions(&self, address: &Address) -> Result<Vec<Version>, Error> {
        let Some(tip) = self.tip()? else {
            return Ok(Vec::new());
        };
        self.git
            .log_with_path(tip, address.path().as_ref())?
            .into_iter()
            .map(|(entry, blob)| {
                Ok(Version {
                    commit: entry.id,
                    time: datetime_from_git_time(entry.time),
                    cid: dag_cbor_cid(&self.git.read_blob(blob)?),
                    blob,
                })
            })
            .collect()
    }

    pub fn first_record_version(&self, address: &Address) -> Result<Option<Version>, Error> {
        Ok(self.list_record_versions(address)?.pop())
    }
}
