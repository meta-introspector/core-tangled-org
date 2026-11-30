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
