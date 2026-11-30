use std::collections::BTreeMap;

use cid::Cid;
use serde::Serialize;
use sha2::{Digest as _, Sha256};

pub type Blocks = BTreeMap<Cid, Vec<u8>>;

pub fn block<T: Serialize>(blocks: &mut Blocks, data: &T) -> Cid {
    let bytes = serde_ipld_dagcbor::to_vec(data).unwrap();
    let hash = cid::multihash::Multihash::wrap(0x12, &Sha256::digest(&bytes)).unwrap();
    let cid = Cid::new_v1(0x71, hash);
    blocks.insert(cid, bytes);
    cid
}

pub fn commit_car(mut blocks: Blocks, did: &str, rev: &str, data: Cid) -> Vec<u8> {
    #[derive(Serialize)]
    struct Commit<'a> {
        did: &'a str,
        rev: &'a str,
        version: u64,
        data: Cid,
    }
    let root = block(
        &mut blocks,
        &Commit {
            did,
            rev,
            version: 3,
            data,
        },
    );
    let mut car = Vec::new();
    frame(
        &mut car,
        &iroh_car::CarHeader::new_v1(vec![root]).encode().unwrap(),
    );
    for (cid, value) in blocks {
        let mut section = cid.to_bytes();
        section.extend(value);
        frame(&mut car, &section);
    }
    car
}

pub fn frame(car: &mut Vec<u8>, bytes: &[u8]) {
    let mut varint = unsigned_varint::encode::usize_buffer();
    car.extend(unsigned_varint::encode::usize(bytes.len(), &mut varint));
    car.extend(bytes);
}

pub fn snapshot_car(
    blocks: Blocks,
    did: &str,
    rev: &str,
    mut leaves: Vec<(String, Cid)>,
) -> Vec<u8> {
    let mut blocks = blocks;
    leaves.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    let root = node(&mut blocks, &leaves);
    commit_car(blocks, did, rev, root)
}

#[derive(Serialize)]
pub struct Node<'a> {
    pub l: Option<Cid>,
    pub e: Vec<Entry<'a>>,
}

#[derive(Serialize)]
pub struct Entry<'a> {
    pub p: usize,
    #[serde(with = "serde_bytes")]
    pub k: &'a [u8],
    pub t: Option<Cid>,
    pub v: Cid,
}

fn node(blocks: &mut Blocks, leaves: &[(String, Cid)]) -> Cid {
    if leaves.len() > 8 {
        let mid = leaves.len() / 2;
        let left = node(blocks, &leaves[..mid]);
        let right = node(blocks, &leaves[mid + 1..]);
        let (key, cid) = &leaves[mid];
        return block(
            blocks,
            &Node {
                l: Some(left),
                e: vec![Entry {
                    p: 0,
                    k: key.as_bytes(),
                    t: Some(right),
                    v: *cid,
                }],
            },
        );
    }
    let mut previous = "";
    let e = leaves
        .iter()
        .map(|(key, cid)| {
            let p = previous
                .bytes()
                .zip(key.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            previous = key;
            Entry {
                p,
                k: &key.as_bytes()[p..],
                t: None,
                v: *cid,
            }
        })
        .collect();
    block(blocks, &Node { l: None, e })
}
