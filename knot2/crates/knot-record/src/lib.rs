pub mod blocks;
pub mod chain;
pub mod git_ref;
pub mod mst;
pub mod proof;

use bytes::Bytes;
use cid::Cid;
use knot_types::{AccountDid, RecordBody, RecordBodyError, UnixSeconds};
use serde::Serialize;
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("atproto block error: {0}")]
    Block(#[from] jacquard_repo::RepoError),
    #[error("covering proof failed to invert the commit cold")]
    ColdInversion,
    #[error("createdAt {0} is outside the rfc3339 range")]
    CreatedAtUnrenderable(i64),
}

pub type Result<T, E = RecordError> = std::result::Result<T, E>;

pub const MEMBER_INVITE_COLLECTION: &str = "sh.tangled.knot.memberInvite";

pub const COLLABORATOR_INVITE_COLLECTION: &str = "sh.tangled.repo.collaboratorInvite";

pub fn member_invite_collection() -> knot_types::RecordCollection {
    knot_types::RecordCollection::new(MEMBER_INVITE_COLLECTION)
        .expect("Member invite collection is valid nsid")
}

pub fn collaborator_invite_collection() -> knot_types::RecordCollection {
    knot_types::RecordCollection::new(COLLABORATOR_INVITE_COLLECTION)
        .expect("Collaborator invite collection is valid nsid")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InviteRecord {
    #[serde(rename = "$type")]
    record_type: &'static str,
    #[serde(rename = "createdAt")]
    created_at: String,
    #[serde(rename = "x-tngl-editor")]
    editor: AccountDid,
}

impl InviteRecord {
    pub fn new(
        collection: &'static str,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            record_type: collection,
            created_at: chrono::DateTime::from_timestamp(created_at.get(), 0)
                .map(|time| time.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
                .ok_or(RecordError::CreatedAtUnrenderable(created_at.get()))?,
            editor,
        })
    }

    pub fn bytes(&self) -> Vec<u8> {
        serde_ipld_dagcbor::to_vec(self).expect("three text fields always encode as dag-cbor")
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        RecordBody::new(self.bytes())
    }
}

pub fn cid_of(block: &[u8]) -> Cid {
    knot_types::dag_cbor_cid(block)
}

pub fn car_bytes(root: Cid, blocks: &std::collections::BTreeMap<Cid, Bytes>) -> Vec<u8> {
    let header = iroh_car::CarHeader::new_v1(vec![root]);
    let header_bytes = header.encode().expect("a car header encodes");
    let mut out = Vec::new();
    varint(&mut out, header_bytes.len());
    out.extend_from_slice(&header_bytes);
    blocks.iter().for_each(|(cid, data)| {
        let cid_bytes = cid.to_bytes();
        varint(&mut out, cid_bytes.len() + data.len());
        out.extend_from_slice(&cid_bytes);
        out.extend_from_slice(data);
    });
    out
}

fn varint(out: &mut Vec<u8>, mut value: usize) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        out.push(byte | if value == 0 { 0 } else { 0x80 });
        if value == 0 {
            return;
        }
    }
}

#[cfg(test)]
mod car_tests {
    use super::*;
    use std::collections::BTreeMap;

    #[tokio::test]
    async fn the_sync_car_writer_matches_jacquards_byte_for_byte() {
        let one = cid_of(b"a record body");
        let two = cid_of(b"another record body");
        let root = cid_of(b"a commit");
        let blocks = BTreeMap::from([
            (one, Bytes::from_static(b"a record body")),
            (two, Bytes::from_static(b"another record body")),
            (root, Bytes::from_static(b"a commit")),
        ]);
        assert_eq!(
            car_bytes(root, &blocks),
            jacquard_repo::car::write_car_bytes(root, blocks.clone())
                .await
                .unwrap()
        );
    }
}

pub struct CommitSigner<'a>(&'a dyn knot_runtime::Signer);

impl<'a> CommitSigner<'a> {
    pub fn new(signer: &'a dyn knot_runtime::Signer) -> Self {
        Self(signer)
    }
}

impl jacquard_repo::commit::SigningKey for CommitSigner<'_> {
    fn sign_bytes(&self, data: &[u8]) -> jacquard_repo::Result<Bytes> {
        Ok(Bytes::from(self.0.sign(data).as_bytes().to_vec()))
    }

    fn public_key(&self) -> Vec<u8> {
        self.0.public_key().as_bytes().to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> AccountDid {
        AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap()
    }

    #[test]
    fn the_invite_record_bytes_are_frozen() {
        let member = InviteRecord::new(
            MEMBER_INVITE_COLLECTION,
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
        .unwrap();
        assert_eq!(
            member.bytes(),
            [
                0xa3, 0x65, b'$', b't', b'y', b'p', b'e', 0x78, 0x1c, b's', b'h', b'.', b't', b'a',
                b'n', b'g', b'l', b'e', b'd', b'.', b'k', b'n', b'o', b't', b'.', b'm', b'e', b'm',
                b'b', b'e', b'r', b'I', b'n', b'v', b'i', b't', b'e', 0x69, b'c', b'r', b'e', b'a',
                b't', b'e', b'd', b'A', b't', 0x74, b'2', b'0', b'2', b'5', b'-', b'0', b'8', b'-',
                b'1', b'3', b'T', b'1', b'3', b':', b'0', b'1', b':', b'3', b'6', b'Z', 0x6d, b'x',
                b'-', b't', b'n', b'g', b'l', b'-', b'e', b'd', b'i', b't', b'o', b'r', 0x78, 0x20,
                b'd', b'i', b'd', b':', b'p', b'l', b'c', b':', b'3', b'f', b'w', b'e', b'c', b'd',
                b'n', b'v', b't', b'c', b's', b'c', b'j', b'n', b'r', b'x', b'2', b'p', b'4', b'n',
                b'7', b'a', b'l', b'z',
            ],
            "the first emitted record freezes this wire format: $type first, length-first key order, seconds precision, utc z"
        );
        let collaborator = InviteRecord::new(
            COLLABORATOR_INVITE_COLLECTION,
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
        .unwrap();
        assert_eq!(
            collaborator.bytes()[7..9],
            [0x78, 0x22],
            "the collaborator variant differs only in carrying its own 34 character $type"
        );
    }

    #[test]
    fn a_timestamp_outside_the_rfc3339_range_is_refused_at_construction() {
        assert!(matches!(
            InviteRecord::new(
                MEMBER_INVITE_COLLECTION,
                UnixSeconds::new(i64::MAX),
                editor()
            ),
            Err(RecordError::CreatedAtUnrenderable(i64::MAX))
        ));
    }
}
