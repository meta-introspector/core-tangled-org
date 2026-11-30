use std::collections::{HashMap, HashSet};

use bobbin_types::record::RecordBody;
use bytes::Bytes;
use cid::Cid;
use jacquard_common::types::string::{AtUri, Cid as RecordCid};
use jacquard_common::types::{did::Did, nsid::Nsid, recordkey::Rkey, tid::Tid};
use jacquard_common::{DefaultStr, RawData};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::index::MAX_RECORDS_PER_SPACE;

// same as the knot's default xrpc response cap
pub(crate) const MAX_CAR_BYTES: usize = 10 * 1024 * 1024;
const MAX_BLOCKS: usize = 100_000;
const MAX_RECORD_BYTES: usize = 1024 * 1024;
const DAG_CBOR: u64 = 0x71;
const MAX_MST_KEY_BYTES: usize = 1024;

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
    #[error("invalid MST: {0}")]
    Mst(&'static str),
    #[error("too many records in the snapshot")]
    RecordLimit,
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
    pub(crate) data: Cid,
}

#[derive(Deserialize)]
struct Node<'a> {
    #[serde(rename = "l")]
    left: Option<Cid>,
    #[serde(rename = "e", borrow, deserialize_with = "read_entries")]
    entries: Vec<Entry<'a>>,
}

#[derive(Deserialize)]
struct Entry<'a> {
    #[serde(rename = "p")]
    prefix: usize,
    #[serde(rename = "k", borrow, with = "serde_bytes")]
    suffix: &'a [u8],
    #[serde(rename = "v")]
    value: Cid,
    #[serde(rename = "t")]
    right: Option<Cid>,
}

pub(crate) struct Leaf {
    pub(crate) collection: Nsid<DefaultStr>,
    pub(crate) rkey: Rkey<DefaultStr>,
    pub(crate) cid: Cid,
}

enum Walk {
    Node(Cid),
    Leaf(String, Cid),
}

fn read_entries<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Entry<'de>>, D::Error> {
    struct Entries;
    impl<'de> serde::de::Visitor<'de> for Entries {
        type Value = Vec<Entry<'de>>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("MST entries")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut entries = Vec::new();
            while let Some(entry) = seq.next_element()? {
                entries.push(entry);
            }
            Ok(entries)
        }
    }
    deserializer.deserialize_seq(Entries)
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

    pub(crate) fn leaves(&self, root: Cid) -> Result<Vec<Leaf>, CarError> {
        let mut stack = vec![Walk::Node(root)];
        let mut visited = HashSet::new();
        let mut leaves = Vec::new();
        let mut last_key = String::new();
        let mut pending_leaves = 0;
        while let Some(item) = stack.pop() {
            match item {
                Walk::Node(cid) => {
                    if !visited.insert(cid) {
                        return Err(CarError::Mst("repeated node"));
                    }
                    let node: Node<'_> = decode(self.dag_cbor(cid)?)?;
                    pending_leaves += node.entries.len();
                    if leaves.len() + pending_leaves > MAX_RECORDS_PER_SPACE {
                        return Err(CarError::RecordLimit);
                    }
                    self.push_node(node, &mut stack)?;
                }
                Walk::Leaf(key, cid) => {
                    pending_leaves -= 1;
                    if key <= last_key {
                        return Err(CarError::Mst("keys aren't increasing"));
                    }
                    let (collection, rkey) = key
                        .split_once('/')
                        .ok_or(CarError::Mst("key has no collection"))?;
                    let collection = Nsid::new_owned(collection)
                        .map_err(|_| CarError::Mst("invalid collection"))?;
                    let rkey =
                        Rkey::new_owned(rkey).map_err(|_| CarError::Mst("invalid record key"))?;
                    leaves.push(Leaf {
                        collection,
                        rkey,
                        cid,
                    });
                    last_key = key;
                }
            }
        }
        Ok(leaves)
    }

    fn push_node(&self, node: Node<'_>, stack: &mut Vec<Walk>) -> Result<(), CarError> {
        let start = stack.len();
        if let Some(left) = node.left {
            stack.push(Walk::Node(left));
        }
        let mut key = String::new();
        for entry in node.entries {
            let suffix = std::str::from_utf8(entry.suffix)
                .map_err(|_| CarError::Mst("invalid key suffix"))?;
            if !key.is_char_boundary(entry.prefix)
                || entry.prefix + suffix.len() > MAX_MST_KEY_BYTES
            {
                return Err(CarError::Mst("invalid key prefix or length"));
            }
            key.truncate(entry.prefix);
            key.push_str(suffix);
            stack.push(Walk::Leaf(key.clone(), entry.value));
            if let Some(right) = entry.right {
                stack.push(Walk::Node(right));
            }
        }
        stack[start..].reverse();
        Ok(())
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
            // `Cid::Ipld` serializes as bytes even to json
            cid: RecordCid::Str(cid.to_string().into()),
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

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::car::{Blocks, block, commit_car};
    use bobbin_testkit::{did, nsid, rkey};
    use serde_json::json;

    #[test]
    fn all_car_blocks_are_verified_even_if_no_op_uses_them() {
        let mut blocks = Blocks::new();
        let unused = block(&mut blocks, &json!({"title": "unused"}));
        blocks.get_mut(&unused).unwrap().push(0);
        let car = commit_car(blocks, "did:plc:reef", "3kzzzzzzzzzz2", unused);
        assert!(matches!(Car::read(&car), Err(CarError::Hash(cid)) if cid == unused));
    }

    #[test]
    fn a_record_from_a_car_serializes_its_cid_as_a_string() {
        let mut blocks = Blocks::new();
        let cid = block(&mut blocks, &json!({"title": "shell fell off"}));
        let bytes = commit_car(blocks, "did:plc:reef", "3kzzzzzzzzzz2", cid);
        let car = Car::read(&bytes).unwrap();
        let body = car
            .records()
            .record(
                &did("did:plc:reef"),
                &nsid("org.tangled.track.ticket"),
                &rkey("3kzzzzzzzzzz2"),
                cid,
            )
            .unwrap();
        assert_eq!(
            serde_json::to_value(&body.cid).unwrap(),
            json!(cid.to_string())
        );
    }

    #[test]
    fn a_section_cant_claim_more_bytes_than_the_input_contains() {
        let mut buf = unsigned_varint::encode::usize_buffer();
        let length_only = unsigned_varint::encode::usize(1024 * 1024, &mut buf);
        assert!(matches!(Car::read(length_only), Err(CarError::Framing)));
    }
}
