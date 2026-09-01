use std::collections::HashMap;
use std::convert::Infallible;
use std::io::Cursor as IoCursor;

use bobbin_edge_index::Offer;
use bobbin_runtime::UnixMicros;
use bytes::Bytes;
use jacquard_api::com_atproto::sync::subscribe_repos;
use jacquard_common::DefaultStr;
use jacquard_common::types::cid::Cid;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use serde::Deserialize;
use thiserror::Error;

const TYPE_COMMIT: &str = "#commit";
const TYPE_INFO: &str = "#info";

const MAX_CBOR_DEPTH: usize = 64;

#[derive(Debug, Error)]
pub enum FirehoseError {
    #[error("frame header didn't decode: {0}")]
    Header(#[from] serde_ipld_dagcbor::DecodeError<std::io::Error>),
    #[error("frame body didn't decode: {0}")]
    Body(#[from] serde_ipld_dagcbor::DecodeError<Infallible>),
    #[error("frame ended mid-value")]
    Truncated,
    #[error("cbor nesting deeper than the decoder's bound")]
    TooDeep,
    #[error("malformed cbor at byte {0}")]
    Malformed(usize),
    #[error("frame names neither an op or a type")]
    NoTypeOrError,
    #[error("frame car didn't parse: {0}")]
    Car(#[from] cid::Error),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Frame {
    Commit(Commit),
    Info { name: String },
    Error { name: String, message: String },
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Commit {
    pub repo: Did<DefaultStr>,
    pub seq: i64,
    pub rev: String,
    pub records: Vec<RecordOp>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordOp {
    pub action: OpAction,
    pub collection: Nsid<DefaultStr>,
    pub rkey: Rkey<DefaultStr>,
    pub record: Option<Bytes>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpAction {
    Create,
    Update,
    Delete,
}

impl OpAction {
    pub fn is_delete(self) -> bool {
        matches!(self, Self::Delete)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InviteEvent {
    KnotMember,
    RepoCollaborator,
}

impl InviteEvent {
    const KINDS: [Self; 2] = [Self::KnotMember, Self::RepoCollaborator];

    pub const fn collection(self) -> &'static str {
        match self {
            Self::KnotMember => "sh.tangled.knot.memberInvite",
            Self::RepoCollaborator => "sh.tangled.repo.collaboratorInvite",
        }
    }

    pub fn of(collection: &Nsid<DefaultStr>) -> Option<Self> {
        Self::KINDS
            .into_iter()
            .find(|kind| kind.collection() == collection.as_str())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InviteTarget {
    Knot,
    Repo(Did<DefaultStr>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct InviteOp {
    pub target: InviteTarget,
    pub invitee: Did<DefaultStr>,
    pub offer: Option<Offer>,
}

#[derive(Deserialize)]
struct InviteWire {
    #[serde(rename = "createdAt", deserialize_with = "crate::client::knot_stamp")]
    created_at: UnixMicros,
    #[serde(rename = "x-tngl-editor")]
    editor: Did<DefaultStr>,
}

pub fn invite_op_of(op: &RecordOp, kind: InviteEvent, repo: &Did<DefaultStr>) -> Option<InviteOp> {
    let target = match kind {
        InviteEvent::KnotMember => InviteTarget::Knot,
        InviteEvent::RepoCollaborator => InviteTarget::Repo(repo.clone()),
    };
    let invitee = Did::<DefaultStr>::new_owned(op.rkey.as_str()).ok()?;
    let offer = if op.action.is_delete() {
        None
    } else {
        let wire: InviteWire = serde_ipld_dagcbor::from_slice(op.record.as_deref()?).ok()?;
        Some(Offer {
            invited_by: wire.editor,
            offered_at: wire.created_at,
        })
    };
    Some(InviteOp {
        target,
        invitee,
        offer,
    })
}

#[derive(Deserialize)]
struct Header {
    op: Option<i64>,
    t: Option<String>,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: String,
    message: String,
}

#[derive(Deserialize)]
struct InfoBody {
    name: String,
}

pub fn decode_frame(data: &[u8]) -> Result<Frame, FirehoseError> {
    scan_depth(data)?;
    let mut reader = IoCursor::new(data);
    let head: Header = serde_ipld_dagcbor::de::from_reader_once(&mut reader)?;
    let body = &data[reader.position() as usize..];
    match (head.op, head.t.as_deref()) {
        (Some(op), _) if op < 0 => {
            let body: ErrorBody = serde_ipld_dagcbor::from_slice(body)?;
            Ok(Frame::Error {
                name: body.error,
                message: body.message,
            })
        }
        (_, Some(TYPE_COMMIT)) => {
            let message: subscribe_repos::Commit<DefaultStr> =
                serde_ipld_dagcbor::from_slice(body)?;
            Ok(Frame::Commit(commit_of(message)))
        }
        (_, Some(TYPE_INFO)) => Ok(Frame::Info {
            name: serde_ipld_dagcbor::from_slice::<InfoBody>(body)?.name,
        }),
        (_, Some(_)) => Ok(Frame::Other),
        _ => Err(FirehoseError::NoTypeOrError),
    }
}

pub fn is_outdated_cursor(frame: &Frame) -> bool {
    matches!(frame, Frame::Info { name } if name == "OutdatedCursor")
}

pub fn is_future_cursor(frame: &Frame) -> bool {
    matches!(frame, Frame::Error { name, .. } if name == "FutureCursor")
}

fn commit_of(message: subscribe_repos::Commit<DefaultStr>) -> Commit {
    let mut commit = Commit {
        repo: message.repo,
        seq: message.seq,
        rev: message.rev.to_string(),
        records: Vec::new(),
    };
    if message.ops.is_empty() {
        return commit;
    }
    let car = match car_blocks(&message.blocks) {
        Ok(car) => car,
        Err(err) => {
            tracing::warn!(repo = %commit.repo, error = %err, "frame car unreadable, dropping the ops");
            return commit;
        }
    };
    let repo = commit.repo.as_ref().to_owned();
    commit.records = message
        .ops
        .into_iter()
        .filter_map(|op| record_of(&repo, op, &car))
        .collect();
    commit
}

fn record_of(
    repo: &str,
    op: subscribe_repos::RepoOp<DefaultStr>,
    car: &HashMap<Cid, &[u8]>,
) -> Option<RecordOp> {
    let action = match op.action {
        subscribe_repos::RepoOpAction::Create => OpAction::Create,
        subscribe_repos::RepoOpAction::Update => OpAction::Update,
        subscribe_repos::RepoOpAction::Delete => OpAction::Delete,
        subscribe_repos::RepoOpAction::Other(_) => return None,
    };
    let (collection, rkey) = op.path.split_once('/')?;
    let collection = Nsid::<DefaultStr>::new_owned(collection).ok()?;
    let rkey = Rkey::<DefaultStr>::new_owned(rkey).ok()?;
    if !action.is_delete() && op.cid.is_none() {
        return None;
    }
    let record = if action.is_delete() {
        None
    } else {
        match op.cid.as_ref().and_then(|link| car.get(&link.0)) {
            Some(bytes) => Some(Bytes::copy_from_slice(bytes)),
            None => {
                tracing::warn!(repo, rkey = %rkey, "op record missing from the frame car, dropping the op");
                return None;
            }
        }
    };
    Some(RecordOp {
        action,
        collection,
        rkey,
        record,
    })
}

fn car_blocks(car: &[u8]) -> Result<HashMap<Cid, &[u8]>, FirehoseError> {
    let mut wire = Wire { data: car, pos: 0 };
    let header_len = wire.varint()?;
    if header_len > 1024 * 1024 {
        return Err(FirehoseError::Malformed(wire.pos));
    }
    wire.take(header_len as usize)?;
    let mut blocks = HashMap::new();
    while wire.pos < wire.data.len() {
        let len = wire.varint()? as usize;
        let mut blob = wire.take(len)?;
        let cid = cid::Cid::read_bytes(&mut blob)?;
        blocks.insert(Cid::from(cid), blob);
    }
    Ok(blocks)
}

fn scan_depth(data: &[u8]) -> Result<(), FirehoseError> {
    let mut wire = Wire { data, pos: 0 };
    while wire.pos < wire.data.len() {
        wire.skip(0)?;
    }
    Ok(())
}

struct Wire<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Wire<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FirehoseError> {
        let rest = self.data.get(self.pos..).ok_or(FirehoseError::Truncated)?;
        let out = rest.get(..n).ok_or(FirehoseError::Truncated)?;
        self.pos += n;
        Ok(out)
    }

    fn head(&mut self) -> Result<(u8, u64), FirehoseError> {
        let byte = self.take(1)?[0];
        let major = byte >> 5;
        let arg = match byte & 0x1f {
            info @ 0..=23 => u64::from(info),
            24 => u64::from(self.take(1)?[0]),
            25 => u64::from(u16::from_be_bytes(self.take(2)?.try_into().unwrap())),
            26 => u64::from(u32::from_be_bytes(self.take(4)?.try_into().unwrap())),
            27 => u64::from_be_bytes(self.take(8)?.try_into().unwrap()),
            _ => return Err(FirehoseError::Malformed(self.pos)),
        };
        Ok((major, arg))
    }

    fn skip(&mut self, depth: usize) -> Result<(), FirehoseError> {
        if depth > MAX_CBOR_DEPTH {
            return Err(FirehoseError::TooDeep);
        }
        let (major, arg) = self.head()?;
        match major {
            0 | 1 => Ok(()),
            2 | 3 => self.take(arg as usize).map(|_| ()),
            4 => (0..arg).try_for_each(|_| self.skip(depth + 1)),
            5 => (0..arg).try_for_each(|_| {
                self.skip(depth + 1)?;
                self.skip(depth + 1)
            }),
            6 => self.skip(depth + 1),
            7 => {
                if arg >= 32 {
                    return Err(FirehoseError::Malformed(self.pos));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn varint(&mut self) -> Result<u64, FirehoseError> {
        let mut out: u64 = 0;
        let mut shift = 0u32;
        loop {
            let byte = self.take(1)?[0];
            out |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(out);
            }
            shift += 7;
            if shift > 63 {
                return Err(FirehoseError::Malformed(self.pos));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testcbor::*;
    use super::*;

    #[test]
    fn commit_frame_resolves_record_bytes_from_the_car() {
        let record = unhex(FROZEN_PUSHED_REF);
        let bytes = commit_frame(
            "did:plc:scallop",
            1_770_000_000_000_000,
            vec![git_ref_op(
                "create",
                "refs~2fheads~2fmain",
                Some(TEST_CID.to_vec()),
            )],
            car(&[&record]),
        );
        let Frame::Commit(commit) = decode_frame(&bytes).unwrap() else {
            panic!("expected a commit frame");
        };
        assert_eq!(commit.repo.as_ref(), "did:plc:scallop");
        assert_eq!(commit.seq, 1_770_000_000_000_000);
        assert_eq!(commit.records.len(), 1);
        let op = &commit.records[0];
        assert_eq!(op.action, OpAction::Create);
        assert_eq!(op.collection.as_str(), GIT_REF_COLLECTION);
        assert_eq!(op.rkey.as_str(), "refs~2fheads~2fmain");
        assert_eq!(op.record.as_deref(), Some(record.as_slice()));
    }

    #[test]
    fn delete_op_decodes_with_empty_record() {
        let bytes = commit_frame(
            "did:plc:scallop",
            7,
            vec![git_ref_op("delete", "refs~2ftags~2fv1", None)],
            car(&[]),
        );
        let Frame::Commit(commit) = decode_frame(&bytes).unwrap() else {
            panic!("expected a commit frame");
        };
        assert_eq!(commit.records.len(), 1);
        assert_eq!(commit.records[0].action, OpAction::Delete);
        assert_eq!(commit.records[0].record, None);
    }

    #[test]
    fn only_ops_whose_record_is_in_the_car_survive_decode() {
        let other_cid = vec![0x01, 0x55, 0x00, 0x01, 0xff];
        let bytes = commit_frame(
            "did:plc:scallop",
            9,
            vec![git_ref_op("update", "refs~2fheads~2fdev", Some(other_cid))],
            car(&[&unhex(FROZEN_BARE_REF)]),
        );
        let Frame::Commit(commit) = decode_frame(&bytes).unwrap() else {
            panic!("expected a commit frame");
        };
        assert!(commit.records.is_empty());
    }

    #[test]
    fn ops_whose_path_is_not_a_collection_and_record_key_are_dropped() {
        let record = unhex(FROZEN_BARE_REF);
        let cases = [
            ("collection that is not an nsid", "not an nsid", "3mug"),
            (
                "record key with a slash in it",
                InviteEvent::KnotMember.collection(),
                "did:plc:limpet/extra",
            ),
        ];

        cases.into_iter().for_each(|(case, collection, rkey)| {
            let bytes = commit_frame(
                "did:plc:scallop",
                11,
                vec![invite_op(collection, rkey, Some(TEST_CID.to_vec()))],
                car(&[&record]),
            );
            let Frame::Commit(commit) = decode_frame(&bytes).unwrap() else {
                panic!("expected a commit frame");
            };
            assert!(commit.records.is_empty(), "an op with a {case} survived");
        });
    }

    #[test]
    fn error_frame_body_is_decoded_after_the_header() {
        let mut bytes = encode_one(&Val::Map(vec![(t("op"), Val::Nint(0))]));
        bytes.extend(encode_one(&Val::Map(vec![
            (t("error"), t("FutureCursor")),
            (t("message"), t("the cursor is ahead of this stream")),
        ])));
        let frame = decode_frame(&bytes).unwrap();
        assert!(is_future_cursor(&frame));
        assert!(!is_outdated_cursor(&frame));
    }

    #[test]
    fn outdated_cursor_info_frame_is_recognized() {
        let mut bytes = encode_one(&Val::Map(vec![(t("t"), t("#info"))]));
        bytes.extend(encode_one(&Val::Map(vec![
            (t("name"), t("OutdatedCursor")),
            (t("live"), Val::Bool(false)),
        ])));
        let frame = decode_frame(&bytes).unwrap();
        assert!(is_outdated_cursor(&frame));
        assert!(!is_future_cursor(&frame));
    }

    #[test]
    fn non_map_frame_is_rejected() {
        assert!(decode_frame(&encode_one(&Val::Array(vec![]))).is_err());
    }

    #[test]
    fn truncated_frame_is_rejected() {
        let full = encode_one(&Val::Map(vec![(t("t"), t("#commit"))]));
        assert!(matches!(
            decode_frame(&full[..full.len() - 1]),
            Err(FirehoseError::Truncated)
        ));
    }

    #[test]
    fn deeply_nested_unknown_fields_hit_the_depth_bound() {
        fn nest(depth: usize) -> Val {
            (0..depth).fold(Val::Text(String::new()), |val, _| Val::Array(vec![val]))
        }
        let bytes = encode_one(&Val::Map(vec![(t("x"), nest(MAX_CBOR_DEPTH + 8))]));
        assert!(matches!(decode_frame(&bytes), Err(FirehoseError::TooDeep)));

        let mut bytes = encode_one(&Val::Map(vec![(t("t"), t("#mystery"))]));
        bytes.extend(encode_one(&nest(MAX_CBOR_DEPTH - 4)));
        assert_eq!(decode_frame(&bytes).unwrap(), Frame::Other);
    }

    #[test]
    fn malformed_invite_never_decodes_to_offer() {
        let collection = InviteEvent::KnotMember.collection();
        let full = invite_record(collection, "2026-06-01T00:00:00Z", "did:plc:akshay");
        let knot = Did::<DefaultStr>::new_owned("did:web:knot.oyster.cafe").unwrap();
        let cases = [
            (
                "record key that isn't a did",
                "3lkm2xqbolt2s",
                full.clone(),
            ),
            (
                "body cut short of its last field",
                "did:plc:limpet",
                full[..full.len() - 4].to_vec(),
            ),
        ];

        cases.into_iter().for_each(|(case, rkey, body)| {
            let op = RecordOp {
                action: OpAction::Create,
                collection: Nsid::<DefaultStr>::new_owned(collection).unwrap(),
                rkey: Rkey::<DefaultStr>::new_owned(rkey).unwrap(),
                record: Some(Bytes::from(body)),
            };
            assert!(
                invite_op_of(&op, InviteEvent::KnotMember, &knot).is_none(),
                "invite with {case} still decoded"
            );
        });
    }
}

#[cfg(test)]
pub(crate) mod testcbor {

    const TAG_CID: u64 = 42;
    pub(crate) const GIT_REF_COLLECTION: &str = "sh.tangled.git.ref";

    pub(crate) const FROZEN_PUSHED_REF: &str = "a4637368617828616261626162616261626162616261626162616261626162616261626162616261626162616261626524747970657273682e74616e676c65642e6769742e7265666d782d746e676c2d656469746f726e6469643a706c633a6c696d70657473782d746e676c2d707573682d6f7074696f6e738167736b69702d6369";
    pub(crate) const FROZEN_BARE_REF: &str = "a2637368617840636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646524747970657273682e74616e676c65642e6769742e726566";

    #[derive(Clone)]
    pub(crate) enum Val {
        Text(String),
        Bytes(Vec<u8>),
        Uint(u64),
        Nint(u64),
        Bool(bool),
        Array(Vec<Val>),
        Map(Vec<(Val, Val)>),
        CidLink(Vec<u8>),
    }

    pub(crate) fn t(s: &str) -> Val {
        Val::Text(s.to_owned())
    }

    fn head(major: u8, arg: u64, out: &mut Vec<u8>) {
        match arg {
            24..=255 => {
                out.push(major << 5 | 24);
                out.push(arg as u8);
            }
            256..=65535 => {
                out.push(major << 5 | 25);
                out.extend_from_slice(&(arg as u16).to_be_bytes());
            }
            65536..=4294967295 => {
                out.push(major << 5 | 26);
                out.extend_from_slice(&(arg as u32).to_be_bytes());
            }
            _ => {
                out.push(major << 5 | 27);
                out.extend_from_slice(&arg.to_be_bytes());
            }
        }
    }

    fn encode(val: &Val, out: &mut Vec<u8>) {
        match val {
            Val::Text(s) => {
                head(3, s.len() as u64, out);
                out.extend_from_slice(s.as_bytes());
            }
            Val::Bytes(b) => {
                head(2, b.len() as u64, out);
                out.extend_from_slice(b);
            }
            Val::Uint(n) => head(0, *n, out),
            Val::Nint(n) => head(1, *n, out),
            Val::Bool(b) => out.push(if *b { 0xf5 } else { 0xf4 }),
            Val::Array(items) => {
                head(4, items.len() as u64, out);
                items.iter().for_each(|item| encode(item, out));
            }
            Val::Map(pairs) => {
                head(5, pairs.len() as u64, out);
                pairs.iter().for_each(|(key, value)| {
                    encode(key, out);
                    encode(value, out);
                });
            }
            Val::CidLink(cid) => {
                head(6, TAG_CID, out);
                head(2, cid.len() as u64 + 1, out);
                out.push(0);
                out.extend_from_slice(cid);
            }
        }
    }

    pub(crate) fn encode_one(val: &Val) -> Vec<u8> {
        let mut out = Vec::new();
        encode(val, &mut out);
        out
    }

    pub(crate) fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    pub(crate) const TEST_CID: &[u8] = &[0x01, 0x55, 0x00, 0x04, 0xde, 0xad, 0xbe, 0xef];

    fn varint(mut value: usize, out: &mut Vec<u8>) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            if value == 0 {
                out.push(byte);
                return;
            }
            out.push(byte | 0x80);
        }
    }

    pub(crate) fn car(records: &[&[u8]]) -> Vec<u8> {
        let header = encode_one(&Val::Map(vec![
            (t("roots"), Val::Array(vec![])),
            (t("version"), Val::Uint(1)),
        ]));
        let mut out = Vec::new();
        varint(header.len(), &mut out);
        out.extend_from_slice(&header);
        for record in records {
            varint(TEST_CID.len() + record.len(), &mut out);
            out.extend_from_slice(TEST_CID);
            out.extend_from_slice(record);
        }
        out
    }

    pub(crate) fn commit_frame(repo: &str, seq: i64, ops: Vec<Val>, car_bytes: Vec<u8>) -> Vec<u8> {
        let mut bytes = encode_one(&Val::Map(vec![(t("t"), t("#commit"))]));
        let mut payload = encode_one(&Val::Map(vec![
            (t("repo"), t(repo)),
            (t("seq"), Val::Uint(seq as u64)),
            (t("rev"), t("3zzzzzzzzzzzz")),
            (t("time"), t("2026-08-27T00:00:00Z")),
            (t("tooBig"), Val::Bool(false)),
            (t("rebase"), Val::Bool(false)),
            (t("blobs"), Val::Array(vec![])),
            (t("commit"), Val::CidLink(TEST_CID.to_vec())),
            (t("ops"), Val::Array(ops)),
            (t("blocks"), Val::Bytes(car_bytes)),
        ]));
        bytes.append(&mut payload);
        bytes
    }

    pub(crate) fn git_ref_op(action: &str, rkey: &str, cid: Option<Vec<u8>>) -> Val {
        let mut pairs = vec![
            (t("action"), t(action)),
            (t("path"), t(&format!("{GIT_REF_COLLECTION}/{rkey}"))),
        ];
        if let Some(cid) = cid {
            pairs.push((t("cid"), Val::CidLink(cid)));
        }
        Val::Map(pairs)
    }

    pub(crate) fn invite_op(collection: &str, rkey: &str, cid: Option<Vec<u8>>) -> Val {
        let mut pairs = vec![
            (t("action"), t("create")),
            (t("path"), t(&format!("{collection}/{rkey}"))),
        ];
        if let Some(cid) = cid {
            pairs.push((t("cid"), Val::CidLink(cid)));
        }
        Val::Map(pairs)
    }

    pub(crate) fn invite_record(collection: &str, created_at: &str, editor: &str) -> Vec<u8> {
        encode_one(&Val::Map(vec![
            (t("$type"), t(collection)),
            (t("createdAt"), t(created_at)),
            (t("x-tngl-editor"), t(editor)),
        ]))
    }
}
