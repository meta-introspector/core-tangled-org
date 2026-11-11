use std::fmt;
use std::num::NonZeroU32;

use cid::Cid as BlockCid;
use cid::multihash::Multihash;
use ipld_core::ipld::Ipld;
use jacquard_common::types::crypto::{DAG_CBOR, SHA2_256};
use jacquard_common::types::string::AtUri;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ids::{AccountDid, RecordCollection, RecordRkey, RepoDid};

pub(crate) const MST_KEY_MAX_BYTES: usize = 256;

pub(crate) const RECORD_RKEY_BYTES: usize = 13;

pub const MAX_RECORD_BYTES: usize = 1_000_000;

pub const TOMBSTONE_TYPE: &str = "org.tangled.cob.tombstone";

#[derive(Serialize, Deserialize)]
struct Tombstone<'a> {
    #[serde(rename = "$type", borrow)]
    kind: Option<&'a str>,
    #[serde(rename = "x-tngl-editor", skip_serializing_if = "Option::is_none")]
    editor: Option<&'a str>,
}

const SHA2_256_BYTES: usize = 32;
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AddressParseError {
    #[error("URI authority has to be a repository DID")]
    Authority,
    #[error("Collection is missing from the URI or isn't a record collection")]
    Collection,
    #[error("The URI's record key is missing, or rkey isn't a TID, label key, or DID")]
    RecordKey,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RecordAddress {
    collection: RecordCollection,
    rkey: RecordRkey,
}

impl RecordAddress {
    pub const fn new(collection: RecordCollection, rkey: RecordRkey) -> Self {
        Self { collection, rkey }
    }

    pub const fn collection(&self) -> &RecordCollection {
        &self.collection
    }

    pub const fn rkey(&self) -> &RecordRkey {
        &self.rkey
    }

    pub fn parse_path(path: &str) -> Result<Self, AddressParseError> {
        let (collection, rkey) = path.split_once('/').ok_or(AddressParseError::Collection)?;
        let collection =
            RecordCollection::new(collection).map_err(|_| AddressParseError::Collection)?;
        let rkey = RecordRkey::new(rkey).map_err(|_| AddressParseError::RecordKey)?;
        Ok(Self { collection, rkey })
    }

    pub fn mst_key(&self) -> MstKey {
        MstKey(format!(
            "{}/{}",
            self.collection.as_str(),
            self.rkey.as_str()
        ))
    }

    pub fn at_uri(&self, repo: &RepoDid) -> AtUri<String> {
        AtUri::from_parts_owned(repo.as_str(), self.collection.as_str(), self.rkey.as_str())
            .expect("Repo DID, collection NSID and record key compose at-uri")
    }

    pub fn parse_at_uri(uri: &AtUri<String>) -> Result<(RepoDid, Self), AddressParseError> {
        let repo =
            RepoDid::new(uri.authority().as_str()).map_err(|_| AddressParseError::Authority)?;
        let collection = uri
            .collection()
            .and_then(|collection| RecordCollection::new(collection.as_str()).ok())
            .ok_or(AddressParseError::Collection)?;
        let rkey = uri
            .rkey()
            .and_then(|rkey| RecordRkey::new(rkey.as_ref()).ok())
            .ok_or(AddressParseError::RecordKey)?;
        Ok((repo, Self { collection, rkey }))
    }
}

impl fmt::Display for RecordAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.mst_key().as_str())
    }
}

#[derive(Debug, thiserror::Error)]
#[error("MST key of {0} bytes is over {MST_KEY_MAX_BYTES} byte limit")]
pub struct MstKeyTooLong(pub usize);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MstKey(String);

impl MstKey {
    pub fn new(key: String) -> Result<Self, MstKeyTooLong> {
        if key.len() > MST_KEY_MAX_BYTES {
            Err(MstKeyTooLong(key.len()))
        } else {
            Ok(Self(key))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for MstKey {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MstKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SubjectNumber(NonZeroU32);

impl SubjectNumber {
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    pub const fn new(value: u32) -> Option<Self> {
        match NonZeroU32::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    pub const fn get(self) -> u32 {
        self.0.get()
    }

    pub const fn after(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }
}

impl fmt::Display for SubjectNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0.get())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sha256Digest([u8; SHA2_256_BYTES]);

impl Sha256Digest {
    pub const fn new(digest: [u8; SHA2_256_BYTES]) -> Self {
        Self(digest)
    }

    pub fn hash(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    pub const fn bytes(self) -> [u8; SHA2_256_BYTES] {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordCid([u8; SHA2_256_BYTES]);

impl RecordCid {
    pub fn new(cid: BlockCid) -> Option<Self> {
        let hash = cid.hash();
        let dag_cbor_sha256 = cid.codec() == DAG_CBOR && hash.code() == SHA2_256;
        dag_cbor_sha256
            .then(|| <[u8; SHA2_256_BYTES]>::try_from(hash.digest()).ok())
            .flatten()
            .map(Self)
    }

    pub fn parse(sent: &str) -> Option<Self> {
        sent.parse::<BlockCid>().ok().and_then(Self::new)
    }

    pub fn of(body: &RecordBody) -> Self {
        Self(Sha256::digest(body.as_bytes()).into())
    }

    pub fn cid(self) -> BlockCid {
        BlockCid::new_v1(DAG_CBOR, sha2_256_multihash(&self.0))
    }
}

impl Serialize for RecordCid {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.cid().serialize(serializer)
    }
}

fn sha2_256_multihash(digest: &[u8; SHA2_256_BYTES]) -> Multihash<64> {
    Multihash::<64>::wrap(SHA2_256, digest).expect("Sha2-256 digest fits 64 byte multihash")
}

pub fn dag_cbor_cid(block: &[u8]) -> BlockCid {
    BlockCid::new_v1(DAG_CBOR, sha2_256_multihash(&Sha256::digest(block).into()))
}

impl<'de> Deserialize<'de> for RecordCid {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let cid = BlockCid::deserialize(deserializer)?;
        Self::new(cid).ok_or_else(|| {
            serde::de::Error::custom("A record CID is dag-cbor hashed with sha2-256")
        })
    }
}

const RAW: u64 = 0x55;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlobCid(Sha256Digest);

impl BlobCid {
    pub fn new(cid: BlockCid) -> Option<Self> {
        let hash = cid.hash();
        let raw_sha256 = cid.codec() == RAW && hash.code() == SHA2_256;
        raw_sha256
            .then(|| <[u8; SHA2_256_BYTES]>::try_from(hash.digest()).ok())
            .flatten()
            .map(|digest| Self(Sha256Digest::new(digest)))
    }

    pub const fn from_digest(digest: Sha256Digest) -> Self {
        Self(digest)
    }

    pub fn cid(self) -> BlockCid {
        BlockCid::new_v1(RAW, sha2_256_multihash(&self.0.bytes()))
    }

    pub const fn digest(self) -> Sha256Digest {
        self.0
    }
}

impl Serialize for BlobCid {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match serializer.is_human_readable() {
            true => BlobLink {
                link: self.cid().to_string(),
            }
            .serialize(serializer),
            false => self.cid().serialize(serializer),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct BlobLink {
    #[serde(rename = "$link")]
    link: String,
}

impl BlobCid {
    fn parse_cid(sent: &str) -> Result<Self, String> {
        sent.parse::<BlockCid>()
            .map_err(|error| format!("`cid` must be a CID, and this one doesn't parse: {error}"))
            .and_then(|cid| {
                Self::new(cid).ok_or_else(|| {
                    "A blob CID addresses raw sha2-256 bytes, and this one doesn't.".to_owned()
                })
            })
    }
}

struct BlobCidVisitor;

impl<'de> serde::de::Visitor<'de> for BlobCidVisitor {
    type Value = BlobCid;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("A blob CID as a string or a `$link` map.")
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
        BlobCid::parse_cid(value).map_err(E::custom)
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        BlobLink::deserialize(serde::de::value::MapAccessDeserializer::new(map))
            .and_then(|sent| BlobCid::parse_cid(&sent.link).map_err(serde::de::Error::custom))
    }
}

impl<'de> Deserialize<'de> for BlobCid {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match deserializer.is_human_readable() {
            true => deserializer.deserialize_any(BlobCidVisitor),
            false => Self::new(BlockCid::deserialize(deserializer)?).ok_or_else(|| {
                serde::de::Error::custom("A blob CID is raw bytes hashed with sha2-256.")
            }),
        }
    }
}

impl fmt::Display for BlobCid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cid().fmt(f)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RecordBodyError {
    #[error("Record body is dag-cbor and these bytes aren't: {0}")]
    NotDagCbor(String),
    #[error(
        "Record body is canonical dag-cbor, and these {0} bytes aren't canonical encoding of their value"
    )]
    NotCanonical(usize),
    #[error("Record body of {0} bytes is over {MAX_RECORD_BYTES} byte limit")]
    Oversized(usize),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordBody(Vec<u8>);

impl RecordBody {
    pub fn new(bytes: Vec<u8>) -> Result<Self, RecordBodyError> {
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(RecordBodyError::Oversized(bytes.len()));
        }
        let value: Ipld = serde_ipld_dagcbor::from_slice(&bytes)
            .map_err(|error| RecordBodyError::NotDagCbor(error.to_string()))?;
        let canonical = serde_ipld_dagcbor::to_vec(&value)
            .map_err(|error| RecordBodyError::NotDagCbor(error.to_string()))?;
        if canonical == bytes {
            Ok(Self(bytes))
        } else {
            Err(RecordBodyError::NotCanonical(bytes.len()))
        }
    }

    pub fn from_cbor<T: Serialize>(value: &T) -> Result<Self, RecordBodyError> {
        let bytes = serde_ipld_dagcbor::to_vec(value)
            .map_err(|error| RecordBodyError::NotDagCbor(error.to_string()))?;
        Self::new(bytes)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn cid(&self) -> RecordCid {
        RecordCid::of(self)
    }

    pub fn tombstone(editor: Option<&AccountDid>) -> Self {
        Self::from_cbor(&Tombstone {
            kind: Some(TOMBSTONE_TYPE),
            editor: editor.map(AccountDid::as_str),
        })
        .expect("A tombstone encodes as a record")
    }

    pub fn is_tombstone(&self) -> bool {
        serde_ipld_dagcbor::from_slice::<Tombstone>(&self.0)
            .is_ok_and(|record| record.kind == Some(TOMBSTONE_TYPE))
    }
}

impl fmt::Display for RecordCid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.cid(), f)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_RECORD_BYTES, MST_KEY_MAX_BYTES, RecordAddress, RecordBody, RecordBodyError, RecordCid,
        SubjectNumber,
    };
    use crate::ids::{AccountDid, RecordCollection, RecordRkey, RepoDid};

    fn address() -> RecordAddress {
        RecordAddress::new(
            RecordCollection::new("org.tangled.repo.issue").unwrap(),
            RecordRkey::new("3lubrptx57d22").unwrap(),
        )
    }

    #[test]
    fn tombstones_are_recognised() {
        let editor = AccountDid::new("did:plc:squid").unwrap();
        assert!(RecordBody::tombstone(None).is_tombstone());
        assert!(RecordBody::tombstone(Some(&editor)).is_tombstone());
        let record = RecordBody::from_cbor(&super::Tombstone {
            kind: Some("org.tangled.repo.issue"),
            editor: None,
        })
        .unwrap();
        assert!(!record.is_tombstone());
    }

    #[test]
    fn address_round_trips_through_its_at_uri() {
        let repo = RepoDid::new("did:plc:squid").unwrap();
        assert_eq!(
            RecordAddress::parse_at_uri(&address().at_uri(&repo)),
            Ok((repo.clone(), address())),
            "parse_at_uri ought to undo at_uri exactly"
        );
        assert_eq!(
            RecordAddress::parse_at_uri(&crate::AtUri::new_owned("at://did:plc:squid").unwrap()),
            Err(super::AddressParseError::Collection),
            "An at-uri without a collection shouldn't parse as a record address"
        );
    }

    #[test]
    fn an_address_renders_the_mst_key_and_the_at_uri_of_one_repo() {
        let repo = RepoDid::new("did:plc:squid").unwrap();
        assert_eq!(
            address().mst_key().as_str(),
            "org.tangled.repo.issue/3lubrptx57d22"
        );
        assert_eq!(
            address().at_uri(&repo).as_str(),
            "at://did:plc:squid/org.tangled.repo.issue/3lubrptx57d22",
            "At-uri client resolves is an address under repository DID"
        );
    }

    #[test]
    fn record_key_parses_as_a_tid_or_a_composed_slug() {
        assert!(
            RecordRkey::new("3lubrptx57d22").is_ok_and(|rkey| rkey.as_label_key().is_some()),
            "a TID-shaped record key can still key a label def"
        );
        assert!(
            RecordRkey::new("wont-fix.2").is_ok_and(|rkey| rkey.as_label_key().is_some()),
            "A label def's record key is the slug the owner composed"
        );
        assert!(
            RecordRkey::new("self").is_ok_and(|rkey| rkey.as_label_key().is_some()),
            "`self` is a slug here, and a DID isn't a slug: the colon isn't in the slug \
             charset"
        );
        assert!(
            RecordRkey::new("did:plc:squid").is_ok_and(|rkey| rkey.as_label_key().is_none()),
            "a grant record is keyed by the subject's DID"
        );
        assert!(
            RecordRkey::new("did:web:knot.nel.pet:8080").is_err(),
            "a ported did:web is a development form that isn't valid as a record key"
        );
        assert!(RecordRkey::new("").is_err());
        assert!(
            crate::LabelKey::new("documentation").is_ok(),
            "a TID-shaped key is still a label key"
        );
        let composed = RecordRkey::composed(crate::LabelKey::new("wont-fix.2").unwrap());
        assert!(
            RecordRkey::new(composed.as_str())
                .is_ok_and(|reparsed| reparsed.as_label_key().is_some()),
            "A composed key re-parses as composed, whatever string boundary the round trip crossed"
        );
    }

    #[test]
    fn a_subject_number_starts_at_one_and_stops_before_it_repeats_the_last_one() {
        assert_eq!(SubjectNumber::FIRST.get(), 1);
        assert_eq!(SubjectNumber::FIRST.after(), SubjectNumber::new(2));
        assert!(SubjectNumber::new(7) > SubjectNumber::new(1));
        assert_eq!(SubjectNumber::new(7).unwrap().to_string(), "#7");
        assert_eq!(SubjectNumber::new(0), None, "We start at #1 here");
        assert!(
            serde_json::from_str::<SubjectNumber>("0").is_err(),
            "`0` from JSON fails the same rule as `SubjectNumber::new`"
        );
        assert_eq!(
            serde_json::from_str::<SubjectNumber>("7").unwrap(),
            SubjectNumber::new(7).unwrap()
        );
        assert_eq!(
            SubjectNumber::new(u32::MAX).unwrap().after(),
            None,
            "Count runs out instead of handing the last number out twice"
        );
    }

    #[test]
    fn a_collection_that_would_overrun_an_mst_key_isnt_a_record_collection() {
        let room = MST_KEY_MAX_BYTES - super::RECORD_RKEY_BYTES - 1;
        let segments = [
            "a".repeat(57),
            "a".repeat(57),
            "a".repeat(57),
            "a".repeat(56),
        ];
        let longest = format!("org.tangled.{}", segments.join("."));
        assert_eq!(longest.len(), room);
        let collection = RecordCollection::new(&longest).expect("Longest key still fits");
        assert_eq!(
            RecordAddress::new(collection, RecordRkey::new("3lubrptx57d22").unwrap())
                .mst_key()
                .as_str()
                .len(),
            MST_KEY_MAX_BYTES,
            "Bound is MST's own maximum key length, and this address is exactly that long"
        );
        assert!(
            RecordCollection::new(format!("{longest}a")).is_err(),
            "objects never end up with one, addresses MST would refuse can't be built"
        );
    }

    #[test]
    fn a_record_body_parses_before_a_cid_labels_it_dag_cbor() {
        let body = RecordBody::new(
            serde_ipld_dagcbor::to_vec(&std::collections::BTreeMap::from([("text", "kelp")]))
                .unwrap(),
        )
        .expect("dag-cbor serializer wrote parses back");
        assert_eq!(body.cid(), RecordCid::of(&body));
        assert!(
            matches!(
                RecordBody::new(vec![0; MAX_RECORD_BYTES + 1]),
                Err(RecordBodyError::Oversized(_))
            ),
            "Body over the limit is turned away before it is decoded, whatever its bytes are"
        );
        assert!(
            RecordBody::new(vec![0xff, 0x00]).is_err(),
            "bytes parse before digest runs, label on CID claims them"
        );
        assert!(
            RecordBody::new([body.as_bytes(), b"trailing"].concat()).is_err(),
            "Trailing bytes don't decode; dag-cbor is one complete value"
        );
    }

    #[test]
    fn address_round_trips_through_mst_path() {
        assert_eq!(
            RecordAddress::parse_path(address().mst_key().as_str()),
            Ok(address()),
            "parse_path ought to undo mst_key exactly"
        );
        assert!(
            RecordAddress::parse_path("org.tangled.repo.issue").is_err(),
            "a path without a record key can't be a record address"
        );
        assert!(
            RecordAddress::parse_path("org.tangled.repo.issue/not-a-tid-or-key!").is_err(),
            "a path whose key half isn't an rkey can't be a record address"
        );
    }

    fn door_out_of(bytes: &[u8]) -> &'static str {
        match RecordBody::new(bytes.to_vec()) {
            Ok(_) => "accepted",
            Err(RecordBodyError::NotDagCbor(_)) => "not dag-cbor",
            Err(RecordBodyError::NotCanonical(_)) => "not canonical",
            Err(RecordBodyError::Oversized(_)) => "oversized",
        }
    }

    #[test]
    fn dag_cbor_that_isnt_canonical_is_no_record_body() {
        let cases: &[(&str, &str, &[u8])] = &[
            ("not canonical", "Non-minimal integer width", &[0x18, 0x05]),
            (
                "not dag-cbor",
                "an indefinite-length array",
                &[0x9f, 0x01, 0xff],
            ),
            (
                "not dag-cbor",
                "an indefinite-length string",
                &[0x7f, 0x61, 0x61, 0xff],
            ),
            (
                "not canonical",
                "map keys out of order",
                &[0xa2, 0x61, 0x62, 0x01, 0x61, 0x61, 0x01],
            ),
            (
                "not dag-cbor",
                "Duplicated map key",
                &[0xa2, 0x61, 0x61, 0x01, 0x61, 0x61, 0x02],
            ),
        ];
        cases.iter().for_each(|(door, why, bytes)| {
            assert_eq!(door_out_of(bytes), *door, "{why} is {door}");
        });
        assert_eq!(
            door_out_of(&[0x05]),
            "accepted",
            "Canonical spelling of the same integer is the one that stands"
        );
    }

    #[test]
    fn a_record_cid_with_the_wrong_codec_is_refused() {
        let body = RecordBody::new(serde_ipld_dagcbor::to_vec(&"kelp").unwrap()).unwrap();
        let raw = cid::Cid::new_v1(0x55, body.cid().cid().hash().to_owned());
        assert_eq!(
            RecordCid::new(raw),
            None,
            "A raw block is not a record, however well it hashes"
        );
        assert_eq!(RecordCid::new(body.cid().cid()), Some(body.cid()));
        let encoded = serde_ipld_dagcbor::to_vec(&raw).unwrap();
        assert!(
            serde_ipld_dagcbor::from_slice::<RecordCid>(&encoded).is_err(),
            "Wrong-codec CID from dag-cbor fails the same rule as `RecordCid::new`"
        );
    }
}
