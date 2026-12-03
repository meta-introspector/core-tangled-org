use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;
use std::sync::Arc;

use crate::blocks::{self, GitBlocks};
use crate::mst;
use bytes::Bytes;
use cid::Cid;
use futures::{StreamExt, TryStreamExt};
use jacquard_common::types::did::Did;
use jacquard_common::types::tid::{Ticker, Tid};
use jacquard_repo::Mst;
use jacquard_repo::commit::{Commit, UnsignedCommit};
use jacquard_repo::mst::VerifiedWriteOp;
use jacquard_repo::storage::BlockStore;
use knot_git::{Identity, NewCommit, RefUpdate, Repo};
use knot_runtime::Signer;
use knot_types::{
    AtUri, AuthorName, Email, MstKey, Oid, RecordAddress, RecordBody, RecordCid, RecordCollection,
    RefName, RepoDid, UnixMicros, UnixSeconds,
};

pub const CHAIN_REF: &str = "refs/atproto/commit";
const COMMIT_BLOB: &str = "commit";
const INTERNAL_REGISTRY_COLLECTIONS: &[&str] = &[
    "org.tangled.knot.repoRegistry",
    "sh.tangled.knot.repoRegistry",
];
pub const FRAME_BLOB: &str = "frame";

pub const MAX_OPS_PER_COMMIT: usize = 200;
pub const MAX_OPS_PER_APPLY: usize = 2_000;
pub const MAX_COMMIT_BLOCKS_BYTES: usize = 2_000_000;

pub trait Emit {
    fn rev(&mut self, prev: Option<&Tid>) -> Tid;
    fn frame(&self, chunk: &CommitChunk) -> Option<Bytes>;
    fn committed(&mut self, chunk: &CommitChunk, frame: Option<Bytes>);
}

impl Emit for Ticker {
    fn rev(&mut self, prev: Option<&Tid>) -> Tid {
        self.next(prev.cloned())
    }

    fn frame(&self, _chunk: &CommitChunk) -> Option<Bytes> {
        None
    }

    fn committed(&mut self, _chunk: &CommitChunk, _frame: Option<Bytes>) {}
}

#[derive(Debug, thiserror::Error)]
pub enum ChainError {
    #[error("record layer error: {0}")]
    Record(#[from] crate::RecordError),
    #[error("atproto block error: {0}")]
    Block(#[from] jacquard_repo::RepoError),
    #[error("a single record still exceeds the {MAX_COMMIT_BLOCKS_BYTES} byte blocks limit")]
    ChunkTooLarge,
    #[error("the chain at {CHAIN_REF} is already materialized")]
    AlreadyMaterialized,
    #[error("the chain at {CHAIN_REF} isn't materialized")]
    NotEnabled,
    #[error("{uri} already has record at {current}, please update it instead of creating")]
    RecordExists {
        uri: AtUri<String>,
        current: RecordCid,
    },
    #[error("{uri} has no record to write over")]
    RecordAbsent { uri: AtUri<String> },
    #[error(
        "{uri} is at {current}, and the write was made from {claimed}; please rebase from {current}"
    )]
    RecordMoved {
        uri: AtUri<String>,
        current: RecordCid,
        claimed: RecordCid,
    },
    #[error("{address} takes one op per chain write, and this one repeats op")]
    RecordContested { address: RecordAddress },
    #[error("Chain write takes {limit} ops at a time and this one has {ops}")]
    TooManyOps { ops: usize, limit: usize },
    #[error("{address} has {found}, which isn't dag-cbor record CID")]
    LeafForeign {
        address: RecordAddress,
        found: Box<Cid>,
    },
    #[error(
        "{written} of {planned} commits were written, before this chain write stopped: {reason}"
    )]
    PartlyApplied {
        written: usize,
        planned: usize,
        reason: Box<ChainError>,
    },
    #[error("git error: {0}")]
    Git(#[from] knot_git::GitError),
    #[error("malformed atproto chain: {0}")]
    Malformed(String),
}

#[derive(Debug, Clone)]
pub struct ChainTip {
    pub git: Oid,
    pub data: Cid,
    pub rev: Tid,
    pub blocks: Oid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Create { key: MstKey, cid: Cid },
    Update { key: MstKey, cid: Cid, prev: Cid },
    Delete { key: MstKey, prev: Cid },
}

impl Op {
    pub fn key(&self) -> &MstKey {
        match self {
            Op::Create { key, .. } | Op::Update { key, .. } | Op::Delete { key, .. } => key,
        }
    }

    pub fn cid(&self) -> Option<Cid> {
        match self {
            Op::Create { cid, .. } | Op::Update { cid, .. } => Some(*cid),
            Op::Delete { .. } => None,
        }
    }

    pub fn prev(&self) -> Option<Cid> {
        match self {
            Op::Create { .. } => None,
            Op::Update { prev, .. } | Op::Delete { prev, .. } => Some(*prev),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitChunk {
    pub commit: Vec<u8>,
    pub rev: Tid,
    pub prev_rev: Option<Tid>,
    pub data: Cid,
    pub prev_data: Option<Cid>,
    pub ops: Vec<Op>,
    pub blocks: BTreeMap<Cid, Bytes>,
}

pub enum Due {
    Keep(RecordCid),
    Write(RecordBody),
}

pub trait Records {
    fn due(&self) -> &BTreeMap<MstKey, Due>;
    fn extra_blocks(&self) -> BTreeMap<Cid, Bytes> {
        BTreeMap::new()
    }
}

pub struct InTree {
    due: BTreeMap<MstKey, Due>,
}

pub fn in_tree(bodies: BTreeMap<MstKey, RecordBody>) -> impl Records {
    InTree {
        due: bodies
            .into_iter()
            .map(|(key, body)| (key, Due::Write(body)))
            .collect(),
    }
}

impl Records for InTree {
    fn due(&self) -> &BTreeMap<MstKey, Due> {
        &self.due
    }
}

pub fn blocks_bytes(blocks: &BTreeMap<Cid, Bytes>) -> usize {
    blocks.values().map(Bytes::len).sum()
}

pub fn tip(repo: &Repo) -> Result<Option<ChainTip>, ChainError> {
    let name = RefName::new(CHAIN_REF).expect("chain ref name parses");
    let Some(git_oid) = repo.find_ref(&name)? else {
        return Ok(None);
    };
    let commit = commit_blob(repo, git_oid)?;
    let blocks = blocks::blocks_tree_of(repo, git_oid)?
        .ok_or_else(|| ChainError::Malformed("chain commit has no blocks tree".into()))?;
    Ok(Some(ChainTip {
        git: git_oid,
        data: *commit.data(),
        rev: commit.rev().clone(),
        blocks,
    }))
}

pub fn commit_bytes(repo: &Repo, tip: &ChainTip) -> Result<Vec<u8>, ChainError> {
    raw_commit_bytes(repo, tip.git)
}

pub fn commit_cid(bytes: &[u8]) -> Result<Cid, ChainError> {
    Ok(Commit::<String>::from_cbor(bytes)?.to_cid()?)
}

pub fn load_tree(repo: &Repo, tip: &ChainTip) -> Mst<GitBlocks> {
    Mst::load(Arc::new(GitBlocks::at(repo, tip.blocks)), tip.data, None)
}

pub async fn leaves(repo: &Repo) -> Result<BTreeMap<MstKey, Cid>, ChainError> {
    match tip(repo)? {
        Some(tip) => keyed_leaves(&load_tree(repo, &tip)).await,
        None => Ok(BTreeMap::new()),
    }
}

async fn keyed_leaves<S: BlockStore + Sync + 'static>(
    tree: &Mst<S>,
) -> Result<BTreeMap<MstKey, Cid>, ChainError> {
    tree.leaves()
        .await?
        .into_iter()
        .map(|(key, cid)| MstKey::new(key.as_str().to_owned()).map(|key| (key, cid)))
        .collect::<Result<BTreeMap<_, _>, _>>()
        .map_err(|error| ChainError::Malformed(error.to_string()))
}

pub struct ChainStep {
    pub next: Option<Oid>,
    pub rev: Tid,
    pub framed: bool,
    pub frame: Option<Bytes>,
}

fn step(repo: &Repo, oid: Oid, load_frame: bool) -> Result<ChainStep, ChainError> {
    let git = repo.git();
    let commit = git
        .find_object(oid.object_id())
        .map_err(|error| ChainError::Malformed(error.to_string()))?
        .try_into_commit()
        .map_err(|error| ChainError::Malformed(error.to_string()))?;
    let next = commit
        .parent_ids()
        .next()
        .map(|parent| Oid::from(parent.detach()));
    let tree = commit
        .tree()
        .map_err(|error| ChainError::Malformed(error.to_string()))?;
    let commit_bytes = blob_in(git, &tree, COMMIT_BLOB)?
        .ok_or_else(|| ChainError::Malformed("chain commit is missing its commit blob".into()))?;
    let rev = Commit::<String>::from_cbor(&commit_bytes)
        .map_err(ChainError::from)?
        .rev()
        .clone();
    let framed = tree.find_entry(FRAME_BLOB).is_some();
    let frame = if load_frame {
        blob_in(git, &tree, FRAME_BLOB)?
    } else {
        None
    };
    Ok(ChainStep {
        next,
        rev,
        framed,
        frame,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraversalEnd {
    Exhausted,
    Limited,
    Broken,
}

impl TraversalEnd {
    fn degraded(self) -> Self {
        match self {
            TraversalEnd::Exhausted => TraversalEnd::Broken,
            settled => settled,
        }
    }
}

pub struct FramedRevs {
    pub found: Vec<(UnixMicros, Oid)>,
    pub end: TraversalEnd,
}

pub fn framed_revs(repo: &Repo, start: Oid, after: UnixMicros, limit: usize) -> FramedRevs {
    let mut found = Vec::new();
    let mut end = TraversalEnd::Exhausted;
    let mut next = Some(start);
    while let Some(oid) = next {
        match step(repo, oid, false) {
            Ok(step) => {
                if UnixMicros::new(step.rev.timestamp()) <= after {
                    break;
                }
                if step.framed {
                    if found.len() >= limit {
                        end = TraversalEnd::Limited;
                        break;
                    }
                    found.push((UnixMicros::new(step.rev.timestamp()), oid));
                }
                next = step.next;
            }
            Err(error) => {
                tracing::warn!(%error, "a chain wouldn't walk, so its older commits stay unreplayed");
                end = TraversalEnd::Broken;
                break;
            }
        }
    }
    FramedRevs { found, end }
}

pub struct FramesAfter {
    pub found: Vec<(Tid, Bytes)>,
    pub end: TraversalEnd,
}

pub fn frames_after(repo: &Repo, start: Oid, after: UnixMicros, limit: usize) -> FramesAfter {
    let traversal = framed_revs(repo, start, after, limit);
    let mut end = traversal.end;
    let mut found = Vec::with_capacity(traversal.found.len());
    traversal
        .found
        .into_iter()
        .for_each(|(_, oid)| match step(repo, oid, true) {
        Ok(stepped) => match stepped.frame {
            Some(frame) => found.push((stepped.rev, frame)),
            None => end = end.degraded(),
        },
        Err(error) => {
            tracing::warn!(%error, "A chain wouldn't yield a frame, so the blocks stay unserved.");
            end = end.degraded();
        }
    });
    FramesAfter { found, end }
}

pub fn frame_of(repo: &Repo, oid: Oid) -> Result<Option<(Tid, Bytes)>, ChainError> {
    let stepped = step(repo, oid, true)?;
    match stepped.frame {
        Some(frame) => Ok(Some((stepped.rev, frame))),
        None => Ok(None),
    }
}

pub struct FramesTo {
    pub found: Vec<(Tid, Bytes)>,
    pub reached: bool,
}

pub fn frames_to(repo: &Repo, start: Oid, until: Oid, limit: usize) -> FramesTo {
    let mut found = Vec::new();
    let mut reached = false;
    let mut next = Some(start);
    while let Some(oid) = next {
        if oid == until {
            reached = true;
            break;
        }
        if found.len() >= limit {
            break;
        }
        match step(repo, oid, true) {
            Ok(stepped) => {
                if let Some(frame) = stepped.frame {
                    found.push((stepped.rev, frame));
                }
                next = stepped.next;
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    "A chain wouldn't traverse to the requested commit, so the frames stay unserved."
                );
                break;
            }
        }
    }
    FramesTo { found, reached }
}

pub struct UnframedTip {
    pub rev: Tid,
    pub commit: Vec<u8>,
}

pub fn unframed_tip(repo: &Repo) -> Result<Option<UnframedTip>, ChainError> {
    let Some(tip) = tip(repo)? else {
        return Ok(None);
    };
    let stepped = step(repo, tip.git, false)?;
    if stepped.framed {
        return Ok(None);
    }
    Ok(Some(UnframedTip {
        rev: stepped.rev,
        commit: raw_commit_bytes(repo, tip.git)?,
    }))
}

pub fn frame_blob(repo: &Repo, oid: Oid) -> Result<Option<Bytes>, ChainError> {
    blob_in(repo.git(), &tree_of(repo, oid)?, FRAME_BLOB)
}

fn tree_of(repo: &Repo, git_oid: Oid) -> Result<gix::Tree<'_>, ChainError> {
    repo.git()
        .find_object(git_oid.object_id())
        .map_err(|error| ChainError::Malformed(error.to_string()))?
        .try_into_commit()
        .map_err(|error| ChainError::Malformed(error.to_string()))?
        .tree()
        .map_err(|error| ChainError::Malformed(error.to_string()))
}

fn blob_in(
    git: &gix::Repository,
    tree: &gix::Tree<'_>,
    name: &str,
) -> Result<Option<Bytes>, ChainError> {
    tree.find_entry(name)
        .map(|entry| {
            git.find_object(entry.id())
                .map(|object| Bytes::from(object.detach().data))
        })
        .transpose()
        .map_err(|error| ChainError::Malformed(error.to_string()))
}

fn commit_blob(repo: &Repo, git_oid: Oid) -> Result<Commit<String>, ChainError> {
    let bytes = raw_commit_bytes(repo, git_oid)?;
    Commit::<String>::from_cbor(&bytes).map_err(ChainError::from)
}

pub fn raw_commit_bytes(repo: &Repo, git_oid: Oid) -> Result<Vec<u8>, ChainError> {
    Ok(Vec::from(
        blob_in(repo.git(), &tree_of(repo, git_oid)?, COMMIT_BLOB)?
            .ok_or_else(|| ChainError::Malformed("chain commit is missing its commit blob".into()))?
            .as_ref(),
    ))
}

fn did_of(did: &RepoDid) -> Result<Did<String>, ChainError> {
    Did::<String>::from_str(did.as_str()).map_err(|error| ChainError::Malformed(error.to_string()))
}

pub async fn initialize(
    repo: &Repo,
    did: &RepoDid,
    signer: &dyn Signer,
    emit: &mut dyn Emit,
    now: UnixSeconds,
) -> Result<CommitChunk, ChainError> {
    if tip(repo)?.is_some() {
        return Err(ChainError::AlreadyMaterialized);
    }
    let rev = emit.rev(None);
    let empty = mst::empty();
    let (data, blocks) = empty.collect_blocks().await?;
    let signed = UnsignedCommit::new_unsigned(did_of(did)?, data, rev.clone(), None)
        .sign(&crate::CommitSigner::new(signer))?;
    let chunk = CommitChunk {
        commit: signed.to_cbor()?,
        rev,
        prev_rev: None,
        data,
        prev_data: None,
        ops: Vec::new(),
        blocks,
    };
    let frame = emit.frame(&chunk);
    let blocks_tree = blocks::merge_tree(repo, None, &chunk.blocks)?;
    write_chain_commit(
        repo,
        None,
        &chunk.commit,
        now,
        Some(blocks_tree),
        frame.clone(),
    )?;
    emit.committed(&chunk, frame);
    Ok(chunk)
}

pub async fn materialize(
    repo: &Repo,
    did: &RepoDid,
    records: &dyn Records,
    signer: &dyn Signer,
    emit: &mut dyn Emit,
    now: UnixSeconds,
) -> Result<Vec<CommitChunk>, ChainError> {
    if tip(repo)?.is_some() {
        return Err(ChainError::AlreadyMaterialized);
    }
    let ops: Vec<VerifiedWriteOp> = records
        .due()
        .iter()
        .map(|(key, due)| match due {
            Due::Write(record) => Ok(VerifiedWriteOp::Create {
                key: key.as_str().into(),
                cid: record.cid().cid(),
            }),
            Due::Keep(_) => Err(ChainError::Malformed(format!(
                "a kept record can't seed an empty chain: {key}"
            ))),
        })
        .collect::<Result<Vec<_>, ChainError>>()?;
    let mut plan = Plan {
        repo,
        did: did_of(did)?,
        signer,
        emit,
        prev_rev: None,
        prev_data: None,
        tree: mst::empty(),
        parent: None,
        blocks_tree: None,
        extra_blocks: records.extra_blocks(),
        now,
    };
    plan_chunks(&mut plan, records, ops).await
}

pub async fn sync(
    repo: &Repo,
    did: &RepoDid,
    collections: &[RecordCollection],
    records: &dyn Records,
    signer: &dyn Signer,
    emit: &mut dyn Emit,
    now: UnixSeconds,
) -> Result<Vec<CommitChunk>, ChainError> {
    let prefixes: Vec<String> = collections
        .iter()
        .map(|collection| format!("{}/", collection.as_str()))
        .collect();
    let synced = |key: &MstKey| {
        prefixes
            .iter()
            .any(|prefix| key.as_str().starts_with(prefix))
    };
    if let Some(key) = records.due().keys().find(|key| !synced(key)) {
        return Err(ChainError::Malformed(format!(
            "the record key {key} isn't in the collections this chain syncs"
        )));
    }
    let Some(tip) = tip(repo)? else {
        return Err(ChainError::NotEnabled);
    };
    let before = load_tree(repo, &tip);
    let leaves = keyed_leaves(&before).await?;
    let mut ops: Vec<VerifiedWriteOp> = records
        .due()
        .iter()
        .filter_map(|(key, due)| match (due, leaves.get(key)) {
            (Due::Write(record), None) => Some(Ok(VerifiedWriteOp::Create {
                key: key.as_str().into(),
                cid: record.cid().cid(),
            })),
            (Due::Write(record), Some(prev)) if *prev != record.cid().cid() => {
                Some(Ok(VerifiedWriteOp::Update {
                    key: key.as_str().into(),
                    cid: record.cid().cid(),
                    prev: *prev,
                }))
            }
            (Due::Keep(kept), Some(prev)) if *prev == kept.cid() => None,
            (Due::Keep(_), _) => Some(Err(ChainError::Malformed(format!(
                "a kept record isn't on the chain: {key}"
            )))),
            (Due::Write(_), Some(_)) => None,
        })
        .collect::<Result<Vec<_>, ChainError>>()?;
    ops.extend(
        leaves
            .iter()
            .filter(|(key, _)| synced(key) && !records.due().contains_key(*key))
            .map(|(key, prev)| VerifiedWriteOp::Delete {
                key: key.as_str().into(),
                prev: *prev,
            }),
    );
    let extra_blocks = records.extra_blocks();
    if ops.is_empty() && extra_blocks.is_empty() {
        return Ok(Vec::new());
    }
    let mut plan = Plan {
        repo,
        did: did_of(did)?,
        signer,
        emit,
        prev_rev: Some(tip.rev.clone()),
        prev_data: Some(tip.data),
        tree: before,
        parent: Some(tip.git),
        blocks_tree: Some(tip.blocks),
        extra_blocks,
        now,
    };
    plan_chunks(&mut plan, records, ops).await
}

pub async fn settle(
    repo: &Repo,
    did: &RepoDid,
    collections: &[RecordCollection],
    records: &dyn Records,
    signer: &dyn Signer,
    emit: &mut dyn Emit,
    now: UnixSeconds,
) -> Result<Vec<CommitChunk>, ChainError> {
    match tip(repo)? {
        Some(_) => sync(repo, did, collections, records, signer, emit, now).await,
        None => materialize(repo, did, records, signer, emit, now).await,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordOp {
    Create { record: RecordBody },
    Update { record: RecordBody, from: RecordCid },
    Reaffirm { record: RecordBody },
    Delete { from: RecordCid },
}

impl RecordOp {
    fn record(&self) -> Option<&RecordBody> {
        match self {
            Self::Create { record } | Self::Update { record, .. } | Self::Reaffirm { record } => {
                Some(record)
            }
            Self::Delete { .. } => None,
        }
    }
}

fn adopt(address: &RecordAddress, current: Cid) -> Result<RecordCid, ChainError> {
    RecordCid::new(current).ok_or_else(|| ChainError::LeafForeign {
        address: address.clone(),
        found: Box::new(current),
    })
}

fn write_op(
    repo: &RepoDid,
    address: &RecordAddress,
    key: &MstKey,
    op: &RecordOp,
    current: Option<Cid>,
) -> Result<Option<VerifiedWriteOp>, ChainError> {
    let from = match op {
        RecordOp::Create { .. } => None,
        RecordOp::Update { from, .. } | RecordOp::Delete { from } => Some(*from),
        RecordOp::Reaffirm { record } => Some(record.cid()),
    };
    if let Some((claimed, current)) = from.zip(current)
        && claimed.cid() != current
    {
        return Err(ChainError::RecordMoved {
            uri: address.at_uri(repo),
            current: adopt(address, current)?,
            claimed,
        });
    }
    match (op, current) {
        (RecordOp::Create { record }, None) => Ok(Some(VerifiedWriteOp::Create {
            key: key.as_str().into(),
            cid: record.cid().cid(),
        })),
        (RecordOp::Create { .. }, Some(current)) => Err(ChainError::RecordExists {
            uri: address.at_uri(repo),
            current: adopt(address, current)?,
        }),
        (RecordOp::Update { .. } | RecordOp::Reaffirm { .. } | RecordOp::Delete { .. }, None) => {
            Err(ChainError::RecordAbsent {
                uri: address.at_uri(repo),
            })
        }
        (RecordOp::Update { record, .. }, Some(current)) if record.cid().cid() == current => {
            Ok(None)
        }
        (RecordOp::Update { record, .. } | RecordOp::Reaffirm { record }, Some(current)) => {
            Ok(Some(VerifiedWriteOp::Update {
                key: key.as_str().into(),
                cid: record.cid().cid(),
                prev: current,
            }))
        }
        (RecordOp::Delete { .. }, Some(current)) => Ok(Some(VerifiedWriteOp::Delete {
            key: key.as_str().into(),
            prev: current,
        })),
    }
}

pub async fn apply(
    repo: &Repo,
    did: &RepoDid,
    ops: &[(RecordAddress, RecordOp)],
    signer: &dyn Signer,
    emit: &mut dyn Emit,
    now: UnixSeconds,
) -> Result<Vec<CommitChunk>, ChainError> {
    if ops.len() > MAX_OPS_PER_APPLY {
        return Err(ChainError::TooManyOps {
            ops: ops.len(),
            limit: MAX_OPS_PER_APPLY,
        });
    }
    let keyed: Vec<(MstKey, &RecordAddress, &RecordOp)> = ops
        .iter()
        .map(|(address, op)| (address.mst_key(), address, op))
        .collect();
    keyed
        .iter()
        .try_fold(BTreeSet::new(), |mut seen, (key, address, _)| {
            seen.insert(key)
                .then_some(seen)
                .ok_or_else(|| ChainError::RecordContested {
                    address: (*address).clone(),
                })
        })?;
    let Some(tip) = tip(repo)? else {
        return Err(ChainError::NotEnabled);
    };
    let before = load_tree(repo, &tip);
    let verified = futures::stream::iter(&keyed)
        .then(|(key, address, op)| {
            let before = &before;
            async move {
                let current = before.get(key.as_str()).await?;
                write_op(did, address, key, op, current)
            }
        })
        .try_collect::<Vec<Option<VerifiedWriteOp>>>()
        .await?
        .into_iter()
        .flatten()
        .collect::<Vec<VerifiedWriteOp>>();
    let (mut writes, mut deletes): (Vec<VerifiedWriteOp>, Vec<VerifiedWriteOp>) = verified
        .into_iter()
        .partition(|op| !matches!(op, VerifiedWriteOp::Delete { .. }));
    writes.sort_by_key(|op| op_key(op).to_owned());
    deletes.sort_by_key(|op| op_key(op).to_owned());
    writes.append(&mut deletes);
    let verified = writes;
    if verified.is_empty() {
        return Ok(Vec::new());
    }
    let records = in_tree(
        keyed
            .into_iter()
            .filter_map(|(key, _, op)| op.record().map(|record| (key, record.clone())))
            .collect(),
    );
    let mut plan = Plan {
        repo,
        did: did_of(did)?,
        signer,
        emit,
        prev_rev: Some(tip.rev.clone()),
        prev_data: Some(tip.data),
        tree: before,
        parent: Some(tip.git),
        blocks_tree: Some(tip.blocks),
        extra_blocks: records.extra_blocks(),
        now,
    };
    plan_chunks(&mut plan, &records, verified).await
}

fn op_key(op: &VerifiedWriteOp) -> &str {
    match op {
        VerifiedWriteOp::Create { key, .. }
        | VerifiedWriteOp::Update { key, .. }
        | VerifiedWriteOp::Delete { key, .. } => key.as_str(),
    }
}

fn ops_of(ops: &[VerifiedWriteOp]) -> Vec<Op> {
    ops.iter()
        .map(|op| {
            let key = MstKey::new(op_key(op).to_owned()).expect("verified op keys fit the mst");
            match op {
                VerifiedWriteOp::Create { cid, .. } => Op::Create { key, cid: *cid },
                VerifiedWriteOp::Update { cid, prev, .. } => Op::Update {
                    key,
                    cid: *cid,
                    prev: *prev,
                },
                VerifiedWriteOp::Delete { prev, .. } => Op::Delete { key, prev: *prev },
            }
        })
        .collect()
}

struct Plan<'a, S> {
    repo: &'a Repo,
    did: Did<String>,
    signer: &'a dyn Signer,
    emit: &'a mut dyn Emit,
    prev_rev: Option<Tid>,
    prev_data: Option<Cid>,
    tree: Mst<S>,
    parent: Option<Oid>,
    blocks_tree: Option<Oid>,
    extra_blocks: BTreeMap<Cid, Bytes>,
    now: UnixSeconds,
}

struct ChunkDraft<S> {
    tree: Mst<S>,
    data: Cid,
    ops: Vec<Op>,
    blocks: BTreeMap<Cid, Bytes>,
}

impl<S> ChunkDraft<S> {
    fn over_limits(&self) -> bool {
        self.blocks.values().map(Bytes::len).sum::<usize>() > MAX_COMMIT_BLOCKS_BYTES
    }
}

async fn plan_chunks<S: BlockStore + Sync + 'static>(
    plan: &mut Plan<'_, S>,
    records: &dyn Records,
    ops: Vec<VerifiedWriteOp>,
) -> Result<Vec<CommitChunk>, ChainError> {
    if ops.iter().any(|op| {
        !matches!(op, VerifiedWriteOp::Delete { .. })
            && op_key(op)
                .split_once('/')
                .is_some_and(|(collection, _)| INTERNAL_REGISTRY_COLLECTIONS.contains(&collection))
    }) {
        return Err(ChainError::Malformed(
            "the knot registry is not a record collection".into(),
        ));
    }
    let intended = ops.len().div_ceil(MAX_OPS_PER_COMMIT);
    let mut out = Vec::new();
    let planned = futures::stream::iter(ops)
        .chunks(MAX_OPS_PER_COMMIT)
        .map(Vec::from)
        .fold(
            Ok::<(&mut Plan<'_, S>, &mut Vec<CommitChunk>), ChainError>((plan, &mut out)),
            |acc, slice| async move {
                let (plan, out) = acc?;
                emit_chunk(plan, records, slice, out).await?;
                Ok((plan, out))
            },
        )
        .await
        .map(|_| ());
    match (planned, out.is_empty()) {
        (Ok(()), _) => {}
        (Err(error), true) => return Err(error),
        (Err(error), false) => {
            return Err(ChainError::PartlyApplied {
                written: out.len(),
                planned: intended,
                reason: Box::new(error),
            });
        }
    }
    drain_extras(plan, records, &mut out).await?;
    Ok(out)
}

async fn drain_extras<S: BlockStore + Sync + 'static>(
    plan: &mut Plan<'_, S>,
    records: &dyn Records,
    out: &mut Vec<CommitChunk>,
) -> Result<(), ChainError> {
    if plan.extra_blocks.is_empty() {
        return Ok(());
    }
    let before = plan.extra_blocks.len();
    emit_chunk(plan, records, Vec::new(), out).await?;
    if plan.extra_blocks.len() == before {
        return Err(ChainError::ChunkTooLarge);
    }
    Box::pin(drain_extras(plan, records, out)).await
}

fn take_extra_blocks<S>(plan: &mut Plan<'_, S>, draft: &mut ChunkDraft<S>) {
    let mut budget = MAX_COMMIT_BLOCKS_BYTES
        .saturating_sub(draft.blocks.values().map(Bytes::len).sum::<usize>());
    let taken: Vec<Cid> = plan
        .extra_blocks
        .iter()
        .take_while(|(_, bytes)| {
            let fits = bytes.len() <= budget;
            budget = budget.saturating_sub(bytes.len().min(budget));
            fits
        })
        .map(|(cid, _)| *cid)
        .collect();
    draft.blocks.extend(
        taken
            .into_iter()
            .filter_map(|cid| plan.extra_blocks.remove(&cid).map(|bytes| (cid, bytes))),
    );
}

async fn emit_chunk<S: BlockStore + Sync + 'static>(
    plan: &mut Plan<'_, S>,
    records: &dyn Records,
    slice: Vec<VerifiedWriteOp>,
    out: &mut Vec<CommitChunk>,
) -> Result<(), ChainError> {
    let mut draft = draft_chunk(plan, records, &slice).await?;
    take_extra_blocks(plan, &mut draft);
    if !draft.over_limits() {
        let chunk = sign_chunk(plan, draft).await?;
        write_chunk(plan, &chunk)?;
        out.push(chunk);
        return Ok(());
    }
    if slice.len() == 1 {
        return Err(ChainError::ChunkTooLarge);
    }
    let (head, tail) = slice.split_at(slice.len() / 2);
    Box::pin(emit_chunk(plan, records, head.to_vec(), out)).await?;
    Box::pin(emit_chunk(plan, records, tail.to_vec(), out)).await
}

fn write_chunk<S>(plan: &mut Plan<'_, S>, chunk: &CommitChunk) -> Result<(), ChainError> {
    let frame = plan.emit.frame(chunk);
    let grown = blocks::merge_tree(plan.repo, plan.blocks_tree, &chunk.blocks)?;
    let written = write_chain_commit(
        plan.repo,
        plan.parent,
        &chunk.commit,
        plan.now,
        Some(grown),
        frame.clone(),
    )?;
    plan.parent = Some(written);
    plan.blocks_tree = Some(grown);
    plan.emit.committed(chunk, frame);
    Ok(())
}

async fn draft_chunk<S: BlockStore + Sync + 'static>(
    plan: &Plan<'_, S>,
    records: &dyn Records,
    ops: &[VerifiedWriteOp],
) -> Result<ChunkDraft<S>, ChainError> {
    let applied = mst::apply(&plan.tree, ops).await?;
    let mut blocks =
        crate::proof::covering_blocks(&plan.tree, &applied.tree, &applied.diff).await?;
    for op in ops {
        let (key, cid) = match op {
            VerifiedWriteOp::Update { key, cid, prev } if cid == prev => {
                // the diff omits unchanged leaves, but a cold verifier still needs the path
                applied.tree.blocks_for_path(key, &mut blocks).await?;
                (key, cid)
            }
            VerifiedWriteOp::Create { key, cid } | VerifiedWriteOp::Update { key, cid, .. } => {
                (key, cid)
            }
            VerifiedWriteOp::Delete { .. } => continue,
        };
        let Some(Due::Write(body)) = records.due().get(key.as_str()) else {
            continue;
        };
        blocks.insert(*cid, Bytes::copy_from_slice(body.as_bytes()));
    }
    Ok(ChunkDraft {
        data: mst::root(&applied.tree).await?,
        ops: ops_of(ops),
        blocks,
        tree: applied.tree,
    })
}
async fn sign_chunk<S: BlockStore + Sync + 'static>(
    plan: &mut Plan<'_, S>,
    draft: ChunkDraft<S>,
) -> Result<CommitChunk, ChainError> {
    let rev = plan.emit.rev(plan.prev_rev.as_ref());
    let prev_rev = plan.prev_rev.clone();
    plan.prev_rev = Some(rev.clone());
    let signed = UnsignedCommit::new_unsigned(plan.did.clone(), draft.data, rev.clone(), None)
        .sign(&crate::CommitSigner::new(plan.signer))?;
    let prev_data = plan.prev_data;
    plan.tree = draft.tree;
    plan.prev_data = Some(draft.data);
    Ok(CommitChunk {
        commit: signed.to_cbor()?,
        rev,
        prev_rev,
        data: draft.data,
        prev_data,
        ops: draft.ops,
        blocks: draft.blocks,
    })
}

fn write_chain_commit(
    repo: &Repo,
    parent: Option<Oid>,
    commit_bytes: &[u8],
    now: UnixSeconds,
    blocks_tree: Option<Oid>,
    frame: Option<Bytes>,
) -> Result<Oid, ChainError> {
    let git = repo.git();
    let blob = git
        .write_blob(commit_bytes)
        .map_err(|error| ChainError::Malformed(error.to_string()))?
        .detach();
    let mut entries: Vec<gix::objs::tree::Entry> = blocks_tree
        .into_iter()
        .map(|tree| gix::objs::tree::Entry {
            mode: gix::objs::tree::EntryKind::Tree.into(),
            filename: blocks::BLOCKS_TREE.into(),
            oid: tree.object_id(),
        })
        .collect();
    if let Some(frame) = frame {
        let oid = git
            .write_blob(frame.as_ref())
            .map_err(|error| ChainError::Malformed(error.to_string()))?
            .detach();
        entries.push(gix::objs::tree::Entry {
            mode: gix::objs::tree::EntryKind::Blob.into(),
            filename: FRAME_BLOB.into(),
            oid,
        });
    }
    entries.push(gix::objs::tree::Entry {
        mode: gix::objs::tree::EntryKind::Blob.into(),
        filename: COMMIT_BLOB.into(),
        oid: blob,
    });

    // The essence of trying to fit the cylinderical atproto into the square git hole.
    // Every commit on atproto has a given tree w/ a blocks subtree in it, a commit blob,
    // and a frame blob in which there's a firehose frame we must store.
    // To make it fit, especially given that gix just orders exactly however we give it,
    // we just have to be really careful to not mess up the ordering or else atproto-wise
    // we'll get a wrong hash out the top. Hence the appended '/' to trick git a bit into thinking
    // `blocks/` is above '.' but below '0'.
    // There's a test at a_tree_entry_sorts_as_git_sorts_it_with_a_subtree_slash.
    entries.sort_by(git_entry_order);
    let tree = git
        .write_object(gix::objs::Tree { entries })
        .map_err(|error| ChainError::Malformed(error.to_string()))?
        .detach();
    let identity = Identity {
        name: AuthorName::new("knot"),
        email: Email::new("noreply@knot"),
        time: now,
        offset_seconds: 0,
    };
    let id = repo.write_commit(&NewCommit {
        tree: Oid::from(tree),
        parents: parent.iter().copied().collect(),
        author: identity.clone(),
        committer: identity,
        message: String::new(),
        extra_headers: Vec::new(),
    })?;
    let name = RefName::new(CHAIN_REF).expect("chain ref name parses");
    let update = match parent {
        Some(old) => RefUpdate::Update { name, old, new: id },
        None => RefUpdate::Create { name, new: id },
    };
    repo.update_ref(&update)?;
    Ok(id)
}

fn git_entry_order(left: &gix::objs::tree::Entry, right: &gix::objs::tree::Entry) -> Ordering {
    let (a, b) = (left.filename.as_slice(), right.filename.as_slice());
    let shared = a.len().min(b.len());
    a[..shared].cmp(&b[..shared]).then_with(|| {
        past_shared(a, shared, left.mode.is_tree()).cmp(&past_shared(
            b,
            shared,
            right.mode.is_tree(),
        ))
    })
}

fn past_shared(name: &[u8], shared: usize, tree: bool) -> Option<u8> {
    match (name.get(shared), tree) {
        (Some(byte), _) => Some(*byte),
        (None, true) => Some(b'/'),
        (None, false) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use jacquard_repo::BlockStore;
    use knot_runtime::K256Signer;
    use proptest::strategy::Strategy;
    use std::collections::BTreeSet;

    const DID: &str = "did:web:knot.example";

    fn repo_did() -> RepoDid {
        RepoDid::new(DID).unwrap()
    }

    fn repo() -> (tempfile::TempDir, Repo) {
        let dir = tempfile::tempdir().unwrap();
        let layout = knot_git::Layout::new(dir.path());
        let did = knot_types::RepoDid::new("did:plc:squid").unwrap();
        (dir, layout.create(&did).unwrap())
    }

    const COLLECTION: &str = "org.tangled.test.record";

    fn collection() -> knot_types::RecordCollection {
        knot_types::RecordCollection::new(COLLECTION).unwrap()
    }

    #[derive(serde::Serialize)]
    struct Fixture {
        #[serde(rename = "$type")]
        record_type: &'static str,
        #[serde(rename = "createdAt")]
        created_at: i64,
    }

    fn body(at: i64) -> RecordBody {
        crate::encoded(&Fixture {
            record_type: COLLECTION,
            created_at: at,
        })
        .unwrap()
    }

    fn records(count: usize) -> BTreeMap<MstKey, RecordBody> {
        (0..count)
            .map(|n| {
                (
                    MstKey::new(format!("{COLLECTION}/record{n}")).unwrap(),
                    body(n as i64),
                )
            })
            .collect()
    }

    async fn enable(
        repo: &Repo,
        records: &BTreeMap<MstKey, RecordBody>,
        signer: &K256Signer,
    ) -> Result<Vec<CommitChunk>, ChainError> {
        materialize(
            repo,
            &repo_did(),
            &in_tree(records.clone()),
            signer,
            &mut Ticker::new(),
            UnixSeconds::new(1),
        )
        .await
    }

    fn key() -> K256Signer {
        K256Signer::from_slice(&[9u8; 32]).unwrap()
    }

    fn verified(ops: &[Op]) -> Vec<VerifiedWriteOp> {
        ops.iter()
            .map(|op| match op {
                Op::Create { key, cid } => VerifiedWriteOp::Create {
                    key: key.as_str().into(),
                    cid: *cid,
                },
                Op::Update { key, cid, prev } => VerifiedWriteOp::Update {
                    key: key.as_str().into(),
                    cid: *cid,
                    prev: *prev,
                },
                Op::Delete { key, prev } => VerifiedWriteOp::Delete {
                    key: key.as_str().into(),
                    prev: *prev,
                },
            })
            .collect()
    }

    #[tokio::test]
    async fn the_knot_registry_stays_out_of_the_record_chain() {
        let (_dir, repo) = repo();
        let signer = key();
        let registry = "org.tangled.knot.repoRegistry";
        let entries = BTreeMap::from([(
            MstKey::new(format!("{registry}/registration")).unwrap(),
            body(0),
        )]);

        assert!(enable(&repo, &entries, &signer).await.is_err());
        assert!(tip(&repo).unwrap().is_none());

        let public = records(1);
        assert_eq!(enable(&repo, &public, &signer).await.unwrap().len(), 1);
        let before = leaves_of(&repo).await;
        assert_eq!(before.len(), 1);
        assert!(before.contains_key(public.keys().next().unwrap()));

        let result = sync(
            &repo,
            &repo_did(),
            &[RecordCollection::new(registry).unwrap()],
            &in_tree(entries),
            &signer,
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await;
        assert!(result.is_err());
        assert_eq!(leaves_of(&repo).await, before);
    }

    #[tokio::test]
    async fn five_hundred_records_chunk_into_limited_commits() {
        let (_dir, repo) = repo();
        let chunks = enable(&repo, &records(500), &key()).await.unwrap();
        assert_eq!(
            chunks
                .iter()
                .map(|chunk| chunk.ops.len())
                .collect::<Vec<_>>(),
            vec![200, 200, 100],
            "anything over 200 operations splits into several commits"
        );
        chunks.windows(2).for_each(|pair| {
            assert!(
                pair[1].rev.newer_than(&pair[0].rev),
                "each chunk carries its own strictly increasing rev"
            );
            assert_eq!(pair[1].prev_data, Some(pair[0].data));
        });
        assert_eq!(chunks[0].prev_data, None);
        chunks.iter().for_each(|chunk| {
            assert!(blocks_bytes(&chunk.blocks) <= MAX_COMMIT_BLOCKS_BYTES);
            assert!(chunk.blocks.len() >= chunk.ops.len());
        });
        assert_eq!(
            tip(&repo).unwrap().map(|tip| tip.data),
            chunks.last().map(|chunk| chunk.data)
        );
    }

    #[tokio::test]
    async fn a_second_enablement_is_refused_and_the_tip_stands() {
        let (_dir, repo) = repo();
        assert!(
            enable(&repo, &BTreeMap::new(), &key())
                .await
                .unwrap()
                .is_empty(),
            "an empty grant list doesn't materialize any commit"
        );
        assert!(tip(&repo).unwrap().is_none());
        assert!(
            leaves_of(&repo).await.is_empty(),
            "a repo without a chain serves an empty leaf list instead of an error"
        );
        let first = enable(&repo, &records(1), &key()).await.unwrap();
        assert!(matches!(
            enable(&repo, &records(1), &key()).await,
            Err(ChainError::AlreadyMaterialized)
        ));
        assert_eq!(
            tip(&repo).unwrap().map(|tip| tip.data),
            first.last().map(|chunk| chunk.data),
            "the refusal leaves the first chain as it was"
        );
    }

    struct WithExtras {
        due: BTreeMap<MstKey, Due>,
        extras: BTreeMap<Cid, Bytes>,
    }

    impl WithExtras {
        fn writing(records: &BTreeMap<MstKey, RecordBody>, extras: BTreeMap<Cid, Bytes>) -> Self {
            Self {
                due: records
                    .iter()
                    .map(|(key, body)| (key.clone(), Due::Write(body.clone())))
                    .collect(),
                extras,
            }
        }

        fn keeping(leaves: &BTreeMap<MstKey, Cid>, extras: BTreeMap<Cid, Bytes>) -> Self {
            Self {
                due: leaves
                    .iter()
                    .filter_map(|(key, cid)| Some((key.clone(), Due::Keep(RecordCid::new(*cid)?))))
                    .collect(),
                extras,
            }
        }
    }

    impl Records for WithExtras {
        fn due(&self) -> &BTreeMap<MstKey, Due> {
            &self.due
        }

        fn extra_blocks(&self) -> BTreeMap<Cid, Bytes> {
            self.extras.clone()
        }
    }

    #[tokio::test]
    async fn extra_blocks_merge_into_the_chain_and_stay_servable() {
        let (_dir, repo) = repo();
        let historical: BTreeMap<Cid, Bytes> = [body(50), body(51)]
            .into_iter()
            .map(|body| (body.cid().cid(), Bytes::from(body.as_bytes().to_vec())))
            .collect();
        let chunks = materialize(
            &repo,
            &repo_did(),
            &WithExtras::writing(&records(2), historical),
            &key(),
            &mut Ticker::new(),
            UnixSeconds::new(1),
        )
        .await
        .unwrap();
        let served: BTreeSet<Cid> = chunks
            .iter()
            .flat_map(|chunk| chunk.blocks.keys().copied())
            .collect();
        let blocks_at_tip = tip(&repo).unwrap().unwrap().blocks;
        futures::stream::iter([
            (
                body(50).cid().cid(),
                Bytes::from(body(50).as_bytes().to_vec()),
            ),
            (
                body(51).cid().cid(),
                Bytes::from(body(51).as_bytes().to_vec()),
            ),
        ])
        .for_each(|(cid, bytes)| {
            let repo = &repo;
            let served = &served;
            async move {
                assert!(served.contains(&cid), "the chunk blocks name {cid}");
                assert_eq!(
                    blocks::GitBlocks::at(repo, blocks_at_tip)
                        .get(&cid)
                        .await
                        .unwrap(),
                    Some(bytes),
                    "the block tree holds the historical body by its own cid"
                );
            }
        })
        .await;
    }

    #[tokio::test]
    async fn extras_without_ops_are_committed_on_their_own() {
        let (_dir, repo) = repo();
        enable(&repo, &records(1), &key()).await.unwrap();
        let extra = body(99);
        let cid = extra.cid().cid();
        let chunks = sync(
            &repo,
            &repo_did(),
            &[collection()],
            &WithExtras::keeping(
                &leaves_of(&repo).await,
                BTreeMap::from([(cid, Bytes::from(extra.as_bytes().to_vec()))]),
            ),
            &key(),
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        assert_eq!(
            chunks.len(),
            1,
            "one commit is written for the extra blocks"
        );
        assert!(
            chunks[0].ops.is_empty(),
            "the commit has no record ops, only the extra blocks"
        );
        let tip = tip(&repo).unwrap().unwrap();
        assert_eq!(
            blocks::GitBlocks::at(&repo, tip.blocks)
                .get(&cid)
                .await
                .unwrap(),
            Some(Bytes::from(body(99).as_bytes().to_vec())),
            "a sync without record ops still writes the historical body"
        );
    }

    #[tokio::test]
    async fn commits_verify_against_the_signing_key_and_serialize_prev_as_an_explicit_null() {
        let (_dir, repo) = repo();
        let signer = key();
        let chunks = enable(&repo, &records(3), &signer).await.unwrap();
        let explicit_null = [0x64, b'p', b'r', b'e', b'v', 0xf6];
        chunks.iter().for_each(|chunk| {
            let commit = Commit::<String>::from_cbor(&chunk.commit).unwrap();
            let unsigned = serde_ipld_dagcbor::to_vec(&UnsignedCommit {
                did: commit.did.clone(),
                version: commit.version,
                data: *commit.data(),
                rev: commit.rev().clone(),
                prev: commit.prev().copied(),
            })
            .unwrap();
            assert!(knot_runtime::verify(
                &signer.public_key(),
                &unsigned,
                &knot_runtime::Signature::from_bytes(commit.sig().to_vec()),
            ));
            assert!(
                chunk
                    .commit
                    .windows(explicit_null.len())
                    .any(|window| window == explicit_null),
                "omitting prev is an interop bug: it sits inside the signed bytes"
            );
        });
    }

    #[tokio::test]
    async fn over_wide_chunks_split_in_half_until_they_fit() {
        let (_dir, repo) = repo();
        let records: BTreeMap<MstKey, RecordBody> = (0..3)
            .map(|n| {
                (
                    MstKey::new(format!("{COLLECTION}/wide{n}")).unwrap(),
                    RecordBody::new(
                        serde_ipld_dagcbor::to_vec(&format!("{n}{}", "x".repeat(900_000))).unwrap(),
                    )
                    .unwrap(),
                )
            })
            .collect();
        let chunks = enable(&repo, &records, &key()).await.unwrap();
        assert_eq!(
            chunks
                .iter()
                .map(|chunk| chunk.ops.len())
                .collect::<Vec<_>>(),
            vec![1, 2],
            "a chunk over the blocks limit splits in half before it is signed"
        );
        chunks
            .iter()
            .for_each(|chunk| assert!(blocks_bytes(&chunk.blocks) <= MAX_COMMIT_BLOCKS_BYTES));
        let served: BTreeSet<Cid> = chunks
            .iter()
            .flat_map(|chunk| chunk.blocks.keys())
            .copied()
            .collect();
        records
            .values()
            .for_each(|body| assert!(served.contains(&crate::cid_of(body.as_bytes()))));
    }

    async fn leaves_of(repo: &Repo) -> BTreeMap<MstKey, Cid> {
        leaves(repo).await.unwrap()
    }

    #[tokio::test]
    async fn sync_appends_create_update_and_delete_onto_the_enabled_chain() {
        let (_dir, repo) = repo();
        let signer = key();
        let mut records = records(3);
        enable(&repo, &records, &signer).await.unwrap();
        let enabled = tip(&repo).unwrap().unwrap();

        records.remove(format!("{COLLECTION}/record0").as_str());
        records.insert(
            MstKey::new(format!("{COLLECTION}/record3")).unwrap(),
            body(99),
        );
        let chunks = sync(
            &repo,
            &repo_did(),
            std::slice::from_ref(&collection()),
            &in_tree(records.clone()),
            &signer,
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        assert_eq!(chunks.len(), 1, "a changed record set appends one commit");
        let chunk = &chunks[0];
        assert_eq!(
            chunk
                .ops
                .iter()
                .map(|op| op.key().as_str().to_owned())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([
                format!("{COLLECTION}/record0"),
                format!("{COLLECTION}/record3"),
            ]),
            "the append carries the delete beside the create"
        );
        assert!(chunk.rev.newer_than(&enabled.rev));
        assert_eq!(chunk.prev_data, Some(enabled.data));
        assert_eq!(
            Some(
                crate::proof::cold_invert(&chunk.blocks, chunk.data, &verified(&chunk.ops))
                    .await
                    .unwrap(),
            ),
            chunk.prev_data,
            "the chunk's blocks alone carry a covering proof back to the previous root"
        );
        let leaves = leaves_of(&repo).await;
        assert_eq!(leaves.len(), 3);
        records.iter().for_each(|(key, body)| {
            assert_eq!(leaves.get(key), Some(&crate::cid_of(body.as_bytes())));
        });
    }

    #[tokio::test]
    async fn a_bulk_sync_splits_into_limited_commits_that_invert_cold() {
        let (_dir, repo) = repo();
        let signer = key();
        enable(&repo, &records(1), &signer).await.unwrap();
        let enabled = tip(&repo).unwrap().unwrap();
        let records = records(450);
        let chunks = sync(
            &repo,
            &repo_did(),
            std::slice::from_ref(&collection()),
            &in_tree(records),
            &signer,
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        assert_eq!(
            chunks
                .iter()
                .map(|chunk| chunk.ops.len())
                .collect::<Vec<_>>(),
            vec![200, 200, 49],
            "an append splits at the same operation ceiling enablement does"
        );
        chunks.iter().for_each(|chunk| {
            assert!(chunk.ops.len() <= MAX_OPS_PER_COMMIT);
            assert!(blocks_bytes(&chunk.blocks) <= MAX_COMMIT_BLOCKS_BYTES);
        });
        chunks.windows(2).for_each(|pair| {
            assert!(pair[1].rev.newer_than(&pair[0].rev));
            assert_eq!(pair[1].prev_data, Some(pair[0].data));
        });
        let recovered = futures::stream::iter(chunks.iter().rev())
            .fold(
                Ok::<Cid, std::convert::Infallible>(chunks.last().unwrap().data),
                |root, chunk| async move {
                    let root = root?;
                    let inverted =
                        crate::proof::cold_invert(&chunk.blocks, root, &verified(&chunk.ops))
                            .await
                            .unwrap();
                    assert_eq!(chunk.prev_data, Some(inverted));
                    Ok(inverted)
                },
            )
            .await
            .unwrap();
        assert_eq!(recovered, enabled.data);
        assert_eq!(
            leaves_of(&repo).await.len(),
            450,
            "the new tip holds every synced record"
        );
    }

    #[tokio::test]
    async fn sync_before_enablement_is_refused_and_unchanging_sync_leaves_tip_alone() {
        let (_dir, repo) = repo();
        assert!(matches!(
            sync(
                &repo,
                &repo_did(),
                std::slice::from_ref(&collection()),
                &in_tree(records(1)),
                &key(),
                &mut Ticker::new(),
                UnixSeconds::new(1)
            )
            .await,
            Err(ChainError::NotEnabled)
        ));
        let signer = key();
        let records = records(2);
        enable(&repo, &records, &signer).await.unwrap();
        let before = tip(&repo).unwrap().unwrap();
        assert!(
            sync(
                &repo,
                &repo_did(),
                std::slice::from_ref(&collection()),
                &in_tree(records),
                &signer,
                &mut Ticker::new(),
                UnixSeconds::new(2)
            )
            .await
            .unwrap()
            .is_empty()
        );
        assert_eq!(tip(&repo).unwrap().unwrap().git, before.git);
    }

    #[tokio::test]
    async fn sync_leaves_records_outside_its_collection_alone() {
        let (_dir, repo) = repo();
        let signer = key();
        let mut mixed = records(1);
        let foreign = "other.collection/record9";
        mixed.insert(
            MstKey::new(foreign.to_owned()).unwrap(),
            records(2).values().next().unwrap().clone(),
        );
        enable(&repo, &mixed, &signer).await.unwrap();

        let chunks = sync(
            &repo,
            &repo_did(),
            std::slice::from_ref(&collection()),
            &in_tree(records(2)),
            &signer,
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        let leaves = leaves_of(&repo).await;
        assert_eq!(leaves.len(), 3, "the append adds one member invite");
        assert!(
            leaves.contains_key(foreign),
            "a collection's sync never deletes another collection's records"
        );
        assert!(
            !chunks
                .iter()
                .any(|chunk| chunk.ops.iter().any(|op| op.key().as_str() == foreign)),
            "the foreign record rides no op"
        );

        let mut outside = records(1);
        outside.insert(
            MstKey::new(foreign.to_owned()).unwrap(),
            records(2).values().next().unwrap().clone(),
        );
        assert!(matches!(
            sync(
                &repo,
                &repo_did(),
                std::slice::from_ref(&collection()),
                &in_tree(outside),
                &signer,
                &mut Ticker::new(),
                UnixSeconds::new(3)
            )
            .await,
            Err(ChainError::Malformed(_))
        ));
    }

    #[tokio::test]
    async fn every_block_the_chain_writes_is_readable_off_the_tip_alone() {
        let (_dir, repo) = repo();
        let signer = key();
        let mut records = records(2);
        let mut chunks = enable(&repo, &records, &signer).await.unwrap();
        records.insert(MstKey::new(format!("{COLLECTION}/late")).unwrap(), body(7));
        chunks.extend(
            sync(
                &repo,
                &repo_did(),
                std::slice::from_ref(&collection()),
                &in_tree(records.clone()),
                &signer,
                &mut Ticker::new(),
                UnixSeconds::new(2),
            )
            .await
            .unwrap(),
        );
        let tip = tip(&repo).unwrap().unwrap();
        let stored = GitBlocks::at(&repo, tip.blocks);
        let served: Vec<(Cid, Bytes)> = chunks
            .iter()
            .flat_map(|chunk| chunk.blocks.clone())
            .collect();
        for (cid, bytes) in &served {
            assert_eq!(
                stored.get(cid).await.unwrap().as_deref(),
                Some(bytes.as_ref()),
                "the tip's blocks tree holds every block the chain ever wrote, {cid}"
            );
        }
        assert_eq!(
            leaves_of(&repo).await.len(),
            records.len(),
            "enabled and appended records all sit in the one tree"
        );
        assert_eq!(
            commit_cid(&chunks.last().unwrap().commit).unwrap(),
            commit_cid(&commit_bytes(&repo, &tip).unwrap()).unwrap()
        );
    }

    #[tokio::test]
    async fn a_fresh_account_initializes_with_an_empty_commit_and_one_more_tip() {
        let (_dir, repo) = repo();
        let chunk = initialize(
            &repo,
            &repo_did(),
            &key(),
            &mut Ticker::new(),
            UnixSeconds::new(1),
        )
        .await
        .unwrap();
        assert!(chunk.ops.is_empty());
        assert_eq!(chunk.prev_rev, None);
        assert_eq!(chunk.prev_data, None);
        let tip = tip(&repo).unwrap().unwrap();
        assert_eq!(tip.rev, chunk.rev);
        assert_eq!(tip.data, chunk.data);
        assert!(
            leaves_of(&repo).await.is_empty(),
            "Genesis commit has no records"
        );
        assert!(matches!(
            initialize(
                &repo,
                &repo_did(),
                &key(),
                &mut Ticker::new(),
                UnixSeconds::new(2)
            )
            .await,
            Err(ChainError::AlreadyMaterialized)
        ));
        assert_eq!(
            sync(
                &repo,
                &repo_did(),
                std::slice::from_ref(&collection()),
                &in_tree(records(1)),
                &key(),
                &mut Ticker::new(),
                UnixSeconds::new(2),
            )
            .await
            .unwrap()
            .len(),
            1,
            "an invite after genesis appends onto the empty commit"
        );
    }

    #[derive(Default)]
    struct Collecting {
        frames: Vec<Option<Bytes>>,
    }

    impl Emit for Collecting {
        fn rev(&mut self, _prev: Option<&Tid>) -> Tid {
            Tid::from_time(1_700_000_000_000_000 + self.frames.len() as u64, 0)
        }

        fn frame(&self, chunk: &CommitChunk) -> Option<Bytes> {
            Some(Bytes::from(chunk.rev.to_string()))
        }

        fn committed(&mut self, _chunk: &CommitChunk, frame: Option<Bytes>) {
            self.frames.push(frame);
        }
    }

    #[tokio::test]
    async fn the_replay_walk_stops_at_its_limit() {
        let (_dir, repo) = repo();
        let mut emit = Collecting::default();
        let enabled = materialize(
            &repo,
            &repo_did(),
            &in_tree(records(2)),
            &key(),
            &mut emit,
            UnixSeconds::new(1),
        )
        .await
        .unwrap();
        let appended = sync(
            &repo,
            &repo_did(),
            std::slice::from_ref(&collection()),
            &in_tree(records(4)),
            &key(),
            &mut emit,
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        let start = tip(&repo).unwrap().unwrap().git;
        let mut read = framed_revs(&repo, start, UnixMicros::new(0), usize::MAX)
            .found
            .into_iter()
            .map(|(_micros, oid)| frame_blob(&repo, oid).unwrap().unwrap())
            .collect::<Vec<_>>();
        read.reverse();
        assert_eq!(
            read,
            enabled
                .iter()
                .chain(appended.iter())
                .map(|chunk| Bytes::from(chunk.rev.to_string()))
                .collect::<Vec<_>>(),
            "the walk hands back every stored frame, oldest first"
        );
        let one_short = framed_revs(&repo, start, UnixMicros::new(0), 1);
        assert_eq!(
            one_short.found,
            vec![(
                UnixMicros::new(tip(&repo).unwrap().unwrap().rev.timestamp()),
                start,
            )],
            "a walk one frame short keeps only the newest commit"
        );
        assert_eq!(
            one_short.end,
            TraversalEnd::Limited,
            "the walk should report the history it left behind"
        );
        assert_eq!(
            framed_revs(&repo, start, UnixMicros::new(0), 2).end,
            TraversalEnd::Exhausted,
            "a walk shouldn't hit the limit when it reaches the bottom of the chain"
        );
    }

    #[tokio::test]
    async fn stalled_chain_marks_frames_incomplete() {
        let (_dir, repo) = repo();
        let mut emit = Collecting::default();
        materialize(
            &repo,
            &repo_did(),
            &in_tree(records(2)),
            &key(),
            &mut emit,
            UnixSeconds::new(1),
        )
        .await
        .unwrap();
        sync(
            &repo,
            &repo_did(),
            std::slice::from_ref(&collection()),
            &in_tree(records(4)),
            &key(),
            &mut emit,
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        let start = tip(&repo).unwrap().unwrap().git;
        let older = step(&repo, start, false).unwrap().next.unwrap();
        let hex = older.to_string();
        let object = repo
            .git()
            .git_dir()
            .join("objects")
            .join(&hex[..2])
            .join(&hex[2..]);
        std::fs::remove_file(&object).unwrap();
        std::fs::write(&object, b"not a commit anymore").unwrap();

        let fresh = knot_git::Layout::new(_dir.path())
            .open(&RepoDid::new("did:plc:squid").unwrap())
            .unwrap();
        let start = tip(&fresh).unwrap().unwrap().git;
        let traversed = frames_after(&fresh, start, UnixMicros::new(0), usize::MAX);
        assert_eq!(traversed.found.len(), 1, "the tip's own frame still yields");
        assert_eq!(
            traversed.end,
            TraversalEnd::Broken,
            "An unreadable older commit ends the traversal as broken, distinct from a \
             complete history and from the window."
        );
    }

    #[tokio::test]
    async fn frames_to_stops_at_requested_commit_excluding_it() {
        let (_foreign_dir, right) = repo();
        let (_dir, repo) = repo();
        let mut emit = Collecting::default();
        materialize(
            &repo,
            &repo_did(),
            &in_tree(records(2)),
            &key(),
            &mut emit,
            UnixSeconds::new(1),
        )
        .await
        .unwrap();
        sync(
            &repo,
            &repo_did(),
            std::slice::from_ref(&collection()),
            &in_tree(records(4)),
            &key(),
            &mut emit,
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        let start = tip(&repo).unwrap().unwrap().git;
        let older = step(&repo, start, false).unwrap().next.unwrap();
        let traversed = frames_to(&repo, start, older, usize::MAX);
        assert_eq!(
            traversed.found.len(),
            1,
            "Traversal to an ancestor returns only the commits after it."
        );
        assert!(traversed.reached);
        assert_eq!(traversed.found[0].0, tip(&repo).unwrap().unwrap().rev);

        let empty = frames_to(&repo, start, start, usize::MAX);
        assert!(empty.reached);
        assert!(
            empty.found.is_empty(),
            "The target's own frame belongs to the caller's base rather than the delta."
        );

        let cut = frames_to(&repo, start, older, 0);
        assert!(
            !cut.reached && cut.found.is_empty(),
            "A zero limit is unreached, not an empty delta."
        );

        materialize(
            &right,
            &repo_did(),
            &in_tree(records(2)),
            &key(),
            &mut Collecting::default(),
            UnixSeconds::new(3),
        )
        .await
        .unwrap();
        let foreign = tip(&right).unwrap().unwrap().git;
        let traversed = frames_to(&repo, start, foreign, usize::MAX);
        assert!(
            !traversed.reached,
            "Commit from another chain is never an ancestor, so the delta must say so."
        );
        assert_eq!(
            traversed.found.len(),
            2,
            "The traversal still returns every frame on the way down."
        );
    }

    fn chain_ticket_collection() -> RecordCollection {
        RecordCollection::new("org.tangled.track.ticket").unwrap()
    }

    fn ticket_address(n: u64) -> RecordAddress {
        RecordAddress::new(
            knot_types::RecordCollection::new("org.tangled.track.ticket").unwrap(),
            knot_types::RecordRkey::minted(Tid::from_time(1_700_000_000_000_000 + n, 0)),
        )
    }

    fn ticket_body(revision: u64) -> RecordBody {
        RecordBody::new(ticket_record_bytes(revision)).expect("Issue record is dag-cbor")
    }

    fn ticket_record_bytes(revision: u64) -> Vec<u8> {
        serde_ipld_dagcbor::to_vec(&BTreeMap::from([
            ("$type", "org.tangled.track.ticket".to_owned()),
            ("title", format!("kelp {revision}")),
        ]))
        .unwrap()
    }

    fn ticket_records(count: u64) -> BTreeMap<MstKey, RecordBody> {
        (0..count)
            .map(|n| (ticket_address(n).mst_key(), ticket_body(n)))
            .collect()
    }

    fn cid_at(records: &BTreeMap<MstKey, RecordBody>, address: &RecordAddress) -> RecordCid {
        records[address.mst_key().as_str()].cid()
    }

    struct Framing;

    impl Emit for Framing {
        fn rev(&mut self, prev: Option<&Tid>) -> Tid {
            Ticker::new().next(prev.cloned())
        }

        fn frame(&self, chunk: &CommitChunk) -> Option<Bytes> {
            Some(Bytes::from(
                chunk
                    .blocks
                    .keys()
                    .map(Cid::to_string)
                    .collect::<Vec<_>>()
                    .join("\n"),
            ))
        }

        fn committed(&mut self, _chunk: &CommitChunk, _frame: Option<Bytes>) {}
    }

    #[tokio::test]
    async fn planned_chunk_keeps_leaf_in_git_and_frame_lists_it() {
        let (_dir, repo) = repo();
        enable(&repo, &ticket_records(1), &key()).await.unwrap();
        let body = ticket_body(7);
        let chunks = apply(
            &repo,
            &repo_did(),
            &[(
                ticket_address(7),
                RecordOp::Create {
                    record: body.clone(),
                },
            )],
            &key(),
            &mut Framing,
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        let [chunk] = chunks.as_slice() else {
            panic!("one op must be one commit, found {}", chunks.len());
        };
        let leaf = body.cid().cid();
        assert!(
            chunk.blocks.contains_key(&leaf),
            "the planned chunk must include the record's bytes"
        );
        let tip = tip(&repo).unwrap().unwrap();
        let stored = frame_blob(&repo, tip.git).unwrap().unwrap();
        assert!(
            std::str::from_utf8(&stored)
                .unwrap()
                .contains(&leaf.to_string()),
            "the stored frame oughtta list every block it wrote, including the leaf"
        );
        assert!(
            std::str::from_utf8(&stored)
                .unwrap()
                .contains(&tip.data.to_string()),
            "the stored frame ought to keep the MST proof"
        );
        let git_only = GitBlocks::at(&repo, tip.blocks);
        assert_eq!(
            git_only.get(&leaf).await.unwrap().as_deref(),
            Some(body.as_bytes()),
            "the git block tree must answer the leaf directly"
        );
        assert_eq!(
            leaves_of(&repo).await.get(&ticket_address(7).mst_key()),
            Some(&leaf),
            "the MST must point at the leaf whichever store answers it"
        );
    }

    #[tokio::test]
    async fn chunks_split_at_blocks_byte_limit() {
        let (_dir, repo) = repo();
        enable(&repo, &ticket_records(1), &key()).await.unwrap();
        let heft = |n: u64| {
            RecordBody::new(
                serde_ipld_dagcbor::to_vec(&BTreeMap::from([
                    ("$type", "org.tangled.track.ticket".to_owned()),
                    ("title", format!("kelp {n}")),
                    ("body", "k".repeat(900_000)),
                ]))
                .unwrap(),
            )
            .unwrap()
        };
        let ops: Vec<(RecordAddress, RecordOp)> = (0..3)
            .map(|n| {
                (
                    ticket_address(100 + n),
                    RecordOp::Create { record: heft(n) },
                )
            })
            .collect();
        let chunks = apply(
            &repo,
            &repo_did(),
            &ops,
            &key(),
            &mut Framing,
            UnixSeconds::new(3),
        )
        .await
        .unwrap();
        assert_eq!(
            chunks
                .iter()
                .map(|chunk| chunk.ops.len())
                .collect::<Vec<_>>(),
            vec![1, 2],
            "three records past the blocks byte limit oughtta split, so no commit draft keeps \
                unbounded record bytes in memory"
        );
        chunks.iter().for_each(|chunk| {
            assert!(
                blocks_bytes(&chunk.blocks) <= MAX_COMMIT_BLOCKS_BYTES,
                "each commit's blocks should stay under the {MAX_COMMIT_BLOCKS_BYTES} limit"
            );
        });
    }
    #[tokio::test]
    async fn apply_stamps_the_current_cid_when_the_record_moved() {
        let (_dir, repo) = repo();
        let base = ticket_records(2);
        enable(&repo, &base, &key()).await.unwrap();
        let chain_tip = tip(&repo).unwrap().unwrap().git;
        let live = cid_at(&base, &ticket_address(0));
        let stale = RecordCid::new(crate::cid_of(&ticket_record_bytes(77)))
            .expect("Fixture record is dag-cbor");

        let moved = apply(
            &repo,
            &repo_did(),
            &[(
                ticket_address(0),
                RecordOp::Update {
                    record: ticket_body(1),
                    from: stale,
                },
            )],
            &key(),
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await;
        let Err(ChainError::RecordMoved {
            uri,
            current,
            claimed,
        }) = &moved
        else {
            panic!("Edit from version that moved on should be rejected, got {moved:?}")
        };
        assert_eq!(
            current, &live,
            "Moved record ought to answer with the current version"
        );
        assert_eq!(claimed, &stale);
        assert_eq!(
            uri,
            &ticket_address(0).at_uri(&repo_did()),
            "and should include the at-uri to rebase onto"
        );

        let existing = apply(
            &repo,
            &repo_did(),
            &[(
                ticket_address(0),
                RecordOp::Create {
                    record: ticket_body(3),
                },
            )],
            &key(),
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await;
        assert!(
            matches!(existing, Err(ChainError::RecordExists { .. })),
            "Create never writes over a live record, got {existing:?}"
        );

        let absent = apply(
            &repo,
            &repo_did(),
            &[(ticket_address(5), RecordOp::Delete { from: live })],
            &key(),
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await;
        assert!(
            matches!(absent, Err(ChainError::RecordAbsent { .. })),
            "there's no record at that address to delete, got {absent:?}"
        );

        let twice = apply(
            &repo,
            &repo_did(),
            &[
                (
                    ticket_address(0),
                    RecordOp::Update {
                        record: ticket_body(4),
                        from: live,
                    },
                ),
                (ticket_address(0), RecordOp::Delete { from: live }),
            ],
            &key(),
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await;
        assert!(
            matches!(twice, Err(ChainError::RecordContested { .. })),
            "two ops on one address in one write have no defined order, got {twice:?}"
        );

        assert_eq!(
            tip(&repo).unwrap().unwrap().git,
            chain_tip,
            "every write above was turned away and left chain alone"
        );
    }

    type OpMap = BTreeMap<String, (Option<Cid>, Option<Cid>)>;

    fn op_map(chunks: &[CommitChunk]) -> OpMap {
        chunks
            .iter()
            .flat_map(|chunk| chunk.ops.iter())
            .map(|op| (op.key().as_str().to_owned(), (op.cid(), op.prev())))
            .collect()
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("Current-thread runtime builds")
    }

    const BASE_ISSUES: u64 = 20;
    const REACH: u64 = 30;
    const OVER_LIMIT_ISSUES: u64 = 240;
    const ENABLED_AT: u64 = 1_700_000_000_000_000;
    const WRITTEN_AT: u64 = 1_800_000_000_000_000;

    struct Stamped(u64);

    impl Emit for Stamped {
        fn rev(&mut self, _prev: Option<&Tid>) -> Tid {
            self.0 += 1;
            Tid::from_time(self.0, 0)
        }

        fn frame(&self, _chunk: &CommitChunk) -> Option<Bytes> {
            None
        }

        fn committed(&mut self, _chunk: &CommitChunk, _frame: Option<Bytes>) {}
    }

    fn faces(chunks: &[CommitChunk]) -> Vec<(CommitChunk, OpMap)> {
        chunks
            .iter()
            .map(|chunk| {
                (
                    CommitChunk {
                        ops: Vec::new(),
                        ..chunk.clone()
                    },
                    op_map(std::slice::from_ref(chunk)),
                )
            })
            .collect()
    }

    fn op_of(existing: Option<RecordBody>, action: u8, n: u64) -> Option<RecordOp> {
        match (existing, action) {
            (Some(body), 1) => Some(RecordOp::Update {
                from: body.cid(),
                record: body,
            }),
            (Some(body), 2) => Some(RecordOp::Update {
                from: body.cid(),
                record: ticket_body(1_000 + n),
            }),
            (Some(body), 3) => Some(RecordOp::Delete { from: body.cid() }),
            (Some(_), _) | (None, 0) => None,
            (None, _) => Some(RecordOp::Create {
                record: ticket_body(n),
            }),
        }
    }

    fn wanted(base: &BTreeMap<MstKey, RecordBody>, actions: &[u8]) -> BTreeMap<MstKey, RecordBody> {
        actions
            .iter()
            .enumerate()
            .filter_map(|(index, action)| {
                let n = index as u64;
                let key = ticket_address(n).mst_key();
                let existing = base.get(&key).cloned();
                match op_of(existing.clone(), *action, n) {
                    Some(op) => op.record().cloned().map(|record| (key, record)),
                    None => existing.map(|body| (key, body)),
                }
            })
            .collect()
    }

    fn ops_in_order(
        base: &BTreeMap<MstKey, RecordBody>,
        actions: &[u8],
        order: &[u64],
    ) -> Vec<(RecordAddress, RecordOp)> {
        order
            .iter()
            .filter_map(|n| {
                let address = ticket_address(*n);
                let existing = base.get(address.mst_key().as_str()).cloned();
                op_of(existing, actions[*n as usize], *n).map(|op| (address, op))
            })
            .collect()
    }

    async fn synced_and_applied(
        base: &BTreeMap<MstKey, RecordBody>,
        desired: BTreeMap<MstKey, RecordBody>,
        ops: &[(RecordAddress, RecordOp)],
    ) -> (Vec<CommitChunk>, Cid, Vec<CommitChunk>, Cid) {
        let (_sync_dir, sync_repo) = repo();
        let (_apply_dir, apply_repo) = repo();
        let enabled = async |repo: &Repo| {
            materialize(
                repo,
                &repo_did(),
                &in_tree(base.clone()),
                &key(),
                &mut Stamped(ENABLED_AT),
                UnixSeconds::new(1),
            )
            .await
            .unwrap()
        };
        let one_way = enabled(&sync_repo).await;
        let other_way = enabled(&apply_repo).await;
        assert_eq!(
            faces(&one_way),
            faces(&other_way),
            "two chains over one record set must start from one chain"
        );
        let synced = sync(
            &sync_repo,
            &repo_did(),
            std::slice::from_ref(&chain_ticket_collection()),
            &in_tree(desired),
            &key(),
            &mut Stamped(WRITTEN_AT),
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        let applied = apply(
            &apply_repo,
            &repo_did(),
            ops,
            &key(),
            &mut Stamped(WRITTEN_AT),
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        (
            synced,
            tip(&sync_repo).unwrap().unwrap().data,
            applied,
            tip(&apply_repo).unwrap().unwrap().data,
        )
    }

    async fn inverts_cold(chunks: &[CommitChunk]) -> bool {
        futures::stream::iter(chunks)
            .then(|chunk| async move {
                crate::proof::cold_invert(&chunk.blocks, chunk.data, &verified(&chunk.ops))
                    .await
                    .ok()
                    == chunk.prev_data
            })
            .all(|inverted| async move { inverted })
            .await
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig { cases: 16, ..proptest::prelude::ProptestConfig::default() })]

        #[test]
        fn apply_in_any_order_emits_chunk_that_sync_emits(
            drawn in proptest::collection::vec(0u8..5, REACH as usize),
            order in Strategy::prop_shuffle(proptest::prelude::Just((0..=REACH).collect::<Vec<u64>>()))
        ) {
            let actions: Vec<u8> = drawn.iter().copied().chain([2]).collect();
            let base = ticket_records(BASE_ISSUES);
            let ops = ops_in_order(&base, &actions, &order);
            let runtime = runtime();
            let (synced, sync_root, applied, apply_root) = runtime.block_on(
                synced_and_applied(&base, wanted(&base, &actions), &ops),
            );

            proptest::prop_assert_eq!(
                faces(&applied),
                faces(&synced),
                "whatever order its ops arrive in, apply must sign the commit the \
                    whole-collection diff signs and include the same proof blocks"
            );
            proptest::prop_assert_eq!(
                apply_root,
                sync_root,
                "MST, a pure function of the record set, gives both paths one root"
            );
            proptest::prop_assert!(
                runtime.block_on(inverts_cold(&applied)),
                "every chunk apply emits inverts cold out of its own blocks"
            );
        }
    }

    #[tokio::test]
    async fn one_op_apply_covers_neighbors_whole_collection_sync_covers() {
        let base = ticket_records(BASE_ISSUES);
        let base = &base;
        futures::stream::iter([
            (11u64, 2u8, "an update"),
            (7, 3, "a delete"),
            (BASE_ISSUES + 2, 2, "a create"),
        ])
        .for_each(|(n, action, shape)| async move {
            let actions: Vec<u8> = (0..BASE_ISSUES + 3)
                .map(|index| if index == n { action } else { 0 })
                .collect();
            let ops = ops_in_order(base, &actions, &[n]);
            let (synced, sync_root, applied, apply_root) =
                synced_and_applied(base, wanted(base, &actions), &ops).await;
            assert_eq!(
                faces(&applied),
                faces(&synced),
                "{shape} written through apply must cover the MST neighbors the \
                    whole-collection diff covers for the very same op"
            );
            assert_eq!(
                apply_root, sync_root,
                "{shape} oughtta reach one root either way"
            );
            assert!(
                inverts_cold(&applied).await,
                "{shape} ought to invert cold out of the blocks its own frame includes"
            );
        })
        .await;
    }

    #[tokio::test]
    async fn run_over_chunk_limit_emits_commits_that_sync_emits() {
        let actions: Vec<u8> = (0..320u64)
            .map(|n| match n {
                0..70 => 3,
                70..140 => 2,
                140..150 => 1,
                150..OVER_LIMIT_ISSUES => 0,
                _ => 2,
            })
            .collect();
        let order: Vec<u64> = (70..150).chain(240..320).chain(0..70).collect();
        let base = ticket_records(OVER_LIMIT_ISSUES);
        let ops = ops_in_order(&base, &actions, &order);
        let (synced, sync_root, applied, apply_root) =
            synced_and_applied(&base, wanted(&base, &actions), &ops).await;

        assert_eq!(
            applied
                .iter()
                .map(|chunk| chunk.ops.len())
                .collect::<Vec<_>>(),
            vec![200, 20],
            "the ten byte-identical updates among them produce no op, and 220 ops in one apply \
                ought to cross the 200-op limit into two commits"
        );
        assert_eq!(
            faces(&applied),
            faces(&synced),
            "both paths oughtta sign the same commits past the limit and cover them with \
                the same blocks"
        );
        assert_eq!(apply_root, sync_root);
    }

    #[tokio::test]
    async fn update_to_unchanged_bytes_skips_commit() {
        let (_dir, repo) = repo();
        let base = ticket_records(3);
        enable(&repo, &base, &key()).await.unwrap();
        let before = tip(&repo).unwrap().unwrap();
        let chunks = apply(
            &repo,
            &repo_did(),
            &[(
                ticket_address(1),
                RecordOp::Update {
                    record: ticket_body(1),
                    from: cid_at(&base, &ticket_address(1)),
                },
            )],
            &key(),
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        assert!(
            chunks.is_empty(),
            "a write of the bytes already at the address mustn't be a write, and mustn't create \
                a signed commit"
        );
        assert_eq!(
            tip(&repo).unwrap().unwrap().git,
            before.git,
            "the ref shouldn't move for it either"
        );
    }

    #[test]
    fn tree_entry_sorts_where_git_sorts_it_with_subtree_slash() {
        let entry = |name: &str, kind: gix::objs::tree::EntryKind| gix::objs::tree::Entry {
            mode: kind.into(),
            filename: name.into(),
            oid: gix::ObjectId::empty_blob(gix::hash::Kind::Sha1),
        };
        let blob = |name: &str| entry(name, gix::objs::tree::EntryKind::Blob);
        let tree = |name: &str| entry(name, gix::objs::tree::EntryKind::Tree);
        let mut entries = [
            blob("blocks."),
            tree("blocks"),
            blob("commit"),
            blob("blocks"),
            blob("frame"),
        ];
        entries.sort_by(git_entry_order);
        let sorted: Vec<String> = entries
            .iter()
            .map(|entry| {
                let slash = if entry.mode.is_tree() { "/" } else { "" };
                format!("{}{slash}", entry.filename)
            })
            .collect();
        assert_eq!(
            sorted,
            vec!["blocks", "blocks.", "blocks/", "commit", "frame"],
            "git compares subtree as though its name ended in slash. It rejects \
                trees whose entries arrive in any other order"
        );
    }
}
