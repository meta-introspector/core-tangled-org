use std::collections::HashMap;

use bobbin_types::record::RecordBody;
use bytes::Bytes;
use cid::Cid;
use jacquard_common::types::{did::Did, nsid::Nsid, recordkey::Rkey, string::AtUri, tid::Tid};
use jacquard_common::{DefaultStr, RawData};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

// same as the knot's default xrpc response cap
pub(crate) const MAX_CAR_BYTES: usize = 10 * 1024 * 1024;
const MAX_BLOCKS: usize = 100_000;
const MAX_RECORD_BYTES: usize = 1024 * 1024;
const DAG_CBOR: u64 = 0x71;

#[derive(Debug, thiserror::Error)]
pub(crate) enum CarError {
    #[error("CAR exceeds sync limits")]
    TooLarge,
    #[error("invalid CAR framing")]
    Framing,
    #[error("invalid DAG-CBOR: {0}")]
    Decode(String),
    #[error("missing CAR block {0}")]
    Missing(Cid),
    #[error("CAR block {0} has an unsupported or wrong hash")]
    Hash(Cid),
    #[error("CAR commit doesn't match the requested repo or revision")]
    Commit,
}

#[derive(Deserialize)]
struct Header {
    version: u64,
    roots: [Cid; 1],
}

#[derive(Deserialize)]
pub(crate) struct Commit {
    did: Did<DefaultStr>,
    version: u64,
    pub(crate) rev: Tid,
}

pub(crate) struct Car<'a> {
    root: Cid,
    blocks: HashMap<Cid, &'a [u8]>,
}

impl<'a> Car<'a> {
    pub(crate) fn read(mut bytes: &'a [u8]) -> Result<Self, CarError> {
        if bytes.len() > MAX_CAR_BYTES {
            return Err(CarError::TooLarge);
        }
        let header = section(&mut bytes)?;
        if header.len() > 1024 {
            return Err(CarError::Framing);
        }
        let Header {
            version: 1,
            roots: [root],
        } = decode(header)?
        else {
            return Err(CarError::Framing);
        };
        let mut blocks = HashMap::new();
        for _ in 0..MAX_BLOCKS {
            if bytes.is_empty() {
                return Ok(Self { root, blocks });
            }
            let mut data = section(&mut bytes)?;
            let cid = Cid::read_bytes(&mut data).map_err(|_| CarError::Framing)?;
            let hash = cid.hash();
            if hash.code() != 0x12 || hash.digest() != Sha256::digest(data).as_slice() {
                return Err(CarError::Hash(cid));
            }
            blocks.insert(cid, data);
        }
        if !bytes.is_empty() {
            return Err(CarError::TooLarge);
        }
        Ok(Self { root, blocks })
    }

    pub(crate) fn commit(&self, repo: &Did<DefaultStr>) -> Result<Commit, CarError> {
        let commit: Commit = decode(self.dag_cbor(self.root)?)?;
        if commit.version != 3 || &commit.did != repo {
            return Err(CarError::Commit);
        }
        Ok(commit)
    }

    fn dag_cbor(&self, cid: Cid) -> Result<&'a [u8], CarError> {
        if cid.codec() != DAG_CBOR {
            return Err(CarError::Decode("unexpected block codec".to_owned()));
        }
        self.blocks.get(&cid).copied().ok_or(CarError::Missing(cid))
    }

    pub(crate) fn records(&self) -> Records<'_, 'a> {
        Records {
            car: self,
            values: HashMap::new(),
            remaining: 2 * MAX_CAR_BYTES,
        }
    }
}

pub(crate) struct Records<'car, 'buf> {
    car: &'car Car<'buf>,
    values: HashMap<Cid, Bytes>,
    remaining: usize,
}

impl Records<'_, '_> {
    pub(crate) fn record(
        &mut self,
        repo: &Did<DefaultStr>,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
        cid: Cid,
    ) -> Result<RecordBody, CarError> {
        let value = match self.values.entry(cid) {
            std::collections::hash_map::Entry::Occupied(value) => value.get().clone(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let raw = self.car.dag_cbor(cid)?;
                if raw.len() > MAX_RECORD_BYTES {
                    return Err(CarError::TooLarge);
                }
                let decoded: RawData<'_> = decode(raw)?;
                let value = serde_json::to_vec(&decoded)
                    .map_err(|error| CarError::Decode(error.to_string()))?;
                self.remaining = self
                    .remaining
                    .checked_sub(value.len())
                    .ok_or(CarError::TooLarge)?;
                entry.insert(Bytes::from(value)).clone()
            }
        };
        let uri = AtUri::from_parts_owned(repo, collection, rkey)
            .map_err(|error| CarError::Decode(error.to_string()))?;
        Ok(RecordBody {
            uri,
            cid: cid.into(),
            value,
        })
    }
}

fn section<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8], CarError> {
    let (len, tail) = unsigned_varint::decode::usize(bytes).map_err(|_| CarError::Framing)?;
    let (section, rest) = tail.split_at_checked(len).ok_or(CarError::Framing)?;
    *bytes = rest;
    Ok(section)
}

fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, CarError> {
    serde_ipld_dagcbor::from_slice(bytes).map_err(|error| CarError::Decode(error.to_string()))
}
