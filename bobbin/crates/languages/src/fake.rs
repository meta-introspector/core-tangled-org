use gix_hash::ObjectId;
use jacquard_common::types::did::Did;

pub(crate) fn did(name: &str) -> Did {
    Did::new_owned(format!("did:plc:{name}")).expect("test did is valid")
}

pub(crate) fn oid(digit: char) -> ObjectId {
    ObjectId::from_hex(digit.to_string().repeat(40).as_bytes()).expect("test oid is valid")
}
