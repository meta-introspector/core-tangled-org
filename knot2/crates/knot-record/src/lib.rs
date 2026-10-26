macro_rules! collection {
    ($accessor:ident, $name:ident, $valid:literal) => {
        pub fn $accessor() -> knot_types::RecordCollection {
            knot_types::RecordCollection::new($name).expect($valid)
        }
    };
}

pub mod artifact;
pub mod attachment;
pub mod blocks;
pub mod chain;
pub mod comment;
pub mod git_refs;
pub mod grant;
pub mod label;
pub mod manifest;
pub mod mst;
pub mod proof;
pub mod pull;
pub mod reaction;
pub mod ticket;

use crate::ticket::{MAX_MENTIONS, MAX_REFERENCES, MarkdownBody, ProseError, TicketTitle};
use bytes::Bytes;
use cid::Cid;
use knot_types::{AccountDid, AtUri, RecordBody, RecordBodyError, RecordCid, UnixSeconds};
use serde::{Deserialize, Serialize, Serializer};
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("atproto block error: {0}")]
    Block(#[from] jacquard_repo::RepoError),
    #[error("covering proof failed to invert the commit cold")]
    ColdInversion,
    #[error("malformed atproto record: {0}")]
    Malformed(String),
    #[error("createdAt {0} is outside the RFC 3339 range")]
    CreatedAtUnrenderable(i64),
}

pub type Result<T, E = RecordError> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CreatedAt(String);

impl CreatedAt {
    pub fn at(time: UnixSeconds) -> Result<Self, RecordError> {
        chrono::DateTime::from_timestamp(time.get(), 0)
            .map(|at| Self(at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)))
            .ok_or(RecordError::CreatedAtUnrenderable(time.get()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CidString(RecordCid);

impl From<RecordCid> for CidString {
    fn from(cid: RecordCid) -> Self {
        Self(cid)
    }
}

impl Serialize for CidString {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prose {
    pub(crate) title: TicketTitle,
    pub(crate) body: Option<MarkdownBody>,
    pub(crate) mentions: Option<Vec<AccountDid>>,
    pub(crate) references: Option<Vec<AtUri<String>>>,
}

impl Prose {
    pub fn new(
        title: TicketTitle,
        body: Option<MarkdownBody>,
        mentions: Option<Vec<AccountDid>>,
        references: Option<Vec<AtUri<String>>>,
    ) -> Result<Self, ProseError> {
        let mentioned = mentions.as_ref().map_or(0, Vec::len);
        let referenced = references.as_ref().map_or(0, Vec::len);
        match (mentioned > MAX_MENTIONS, referenced > MAX_REFERENCES) {
            (true, _) => Err(ProseError::TooManyMentions(mentioned)),
            (_, true) => Err(ProseError::TooManyReferences(referenced)),
            (false, false) => Ok(Self {
                title,
                body,
                mentions,
                references,
            }),
        }
    }
}

#[cfg(test)]
pub(crate) fn dag_cbor<T: Serialize>(value: &T) -> Vec<u8> {
    serde_ipld_dagcbor::to_vec(value).expect("Record text fields and lists encode as dag-cbor")
}

pub(crate) fn encoded<T: Serialize>(value: &T) -> Result<RecordBody, RecordBodyError> {
    RecordBody::from_cbor(value)
}

#[cfg(test)]
pub(crate) fn frozen(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

#[cfg(test)]
pub(crate) mod test_support {
    use crate::comment::CommentRef;
    use knot_types::{AccountDid, RecordAddress, RecordCid, RecordRkey, RepoDid};

    pub(crate) fn editor() -> AccountDid {
        AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap()
    }

    pub(crate) fn squid() -> RepoDid {
        RepoDid::new("did:plc:squid").unwrap()
    }

    pub(crate) fn subject() -> CommentRef {
        CommentRef::new(
            RecordAddress::new(
                crate::ticket::ticket_collection(),
                RecordRkey::new("3lubrptx57d22").unwrap(),
            ),
            RecordCid::new(knot_types::dag_cbor_cid(b"subject")).unwrap(),
        )
    }
}

pub fn cid_of(block: &[u8]) -> Cid {
    knot_types::dag_cbor_cid(block)
}

pub fn car_bytes(root: Cid, blocks: &std::collections::BTreeMap<Cid, Bytes>) -> Vec<u8> {
    let header = iroh_car::CarHeader::new_v1(vec![root]);
    let header_bytes = header.encode().expect("A CAR header encodes");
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

fn varint(out: &mut Vec<u8>, value: usize) {
    let chunks = std::iter::successors(Some(value), |value| (*value >= 0x80).then(|| value >> 7));
    out.extend(chunks.map(|value| ((value & 0x7f) as u8) | u8::from(value >= 0x80) << 7));
}

#[derive(Debug, thiserror::Error)]
pub enum CarError {
    #[error("CAR is cut short at byte {0}")]
    Truncated(usize),
    #[error("CAR varint at byte {0} doesn't fit a length")]
    Varint(usize),
    #[error("CAR header doesn't decode: {0}")]
    Header(String),
    #[error("CAR section at byte {at} is missing its CID: {reason}")]
    Cid { at: usize, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Car {
    pub roots: Vec<Cid>,
    pub blocks: std::collections::BTreeMap<Cid, Bytes>,
}

struct Varint {
    value: usize,
    after: usize,
}

fn read_varint(bytes: &[u8], at: usize) -> Result<Varint, CarError> {
    let tail = bytes.get(at..).ok_or(CarError::Truncated(at))?;
    let last = tail
        .iter()
        .take(10)
        .position(|byte| byte & 0x80 == 0)
        .ok_or(CarError::Truncated(at))?;
    let value = tail[..=last]
        .iter()
        .enumerate()
        .try_fold(0usize, |value, (index, byte)| {
            let part = usize::from(byte & 0x7f);
            let shift = (7 * index) as u32;
            part.checked_shl(shift)
                .filter(|shifted| shifted >> shift == part)
                .map(|shifted| value | shifted)
        })
        .ok_or(CarError::Varint(at))?;
    Ok(Varint {
        value,
        after: at + last + 1,
    })
}

pub fn car_blocks(bytes: &[u8]) -> Result<Car, CarError> {
    let framed = read_varint(bytes, 0)?;
    let header = bytes
        .get(framed.after..framed.after + framed.value)
        .ok_or(CarError::Truncated(framed.after))?;
    let roots = iroh_car::CarHeader::decode(header)
        .map_err(|error| CarError::Header(error.to_string()))?
        .roots()
        .to_vec();
    let mut at = framed.after + framed.value;
    let blocks = std::iter::from_fn(|| {
        (at < bytes.len()).then(|| {
            let framed = read_varint(bytes, at)?;
            let section = bytes
                .get(framed.after..framed.after + framed.value)
                .ok_or(CarError::Truncated(framed.after))?;
            let mut cursor = std::io::Cursor::new(&section);
            let cid = Cid::read_bytes(&mut cursor).map_err(|error| CarError::Cid {
                at: framed.after,
                reason: error.to_string(),
            })?;
            at = framed.after + framed.value;
            Ok((
                cid,
                Bytes::copy_from_slice(&section[cursor.position() as usize..]),
            ))
        })
    })
    .collect::<Result<std::collections::BTreeMap<_, _>, CarError>>()?;
    Ok(Car { roots, blocks })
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

    #[test]
    fn car_reader_inverts_car_writer() {
        let one = cid_of(b"a record body");
        let root = cid_of(b"a commit");
        let blocks = BTreeMap::from([
            (one, Bytes::from_static(b"a record body")),
            (root, Bytes::from_static(b"a commit")),
        ]);
        let written = car_bytes(root, &blocks);
        assert_eq!(
            car_blocks(&written).unwrap(),
            Car {
                roots: vec![root],
                blocks: blocks.clone()
            }
        );
        assert_eq!(
            car_bytes(root, &car_blocks(&written).unwrap().blocks),
            written,
            "A read then written CAR is the same bytes"
        );
        assert!(matches!(
            car_blocks(&written[..written.len() - 3]),
            Err(CarError::Truncated(_))
        ));
    }
}
