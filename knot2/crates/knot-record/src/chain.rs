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
    RefName, RepoDid, UnixSeconds,
};

pub const CHAIN_REF: &str = "refs/atproto/commit";
const COMMIT_BLOB: &str = "commit";
pub const FRAME_BLOB: &str = "frame";

pub const MAX_OPS_PER_COMMIT: usize = 200;
pub const MAX_OPS_PER_APPLY: usize = 2_000;
pub const MAX_COMMIT_BLOCKS_BYTES: usize = 2_000_000;
pub const MAX_FRAME_BYTES: usize = 5_000_000;
const OP_FRAME_OVERHEAD_BYTES: usize = 256;

pub trait Emit {
    fn rev(&mut self, prev: Option<&Tid>) -> Tid;
    fn frame(&self, chunk: &CommitChunk) -> Option<Bytes>;
    fn committed(&mut self, frame: Option<Bytes>);
}

impl Emit for Ticker {
    fn rev(&mut self, prev: Option<&Tid>) -> Tid {
        self.next(prev.cloned())
    }

    fn frame(&self, _chunk: &CommitChunk) -> Option<Bytes> {
        None
    }

    fn committed(&mut self, _frame: Option<Bytes>) {}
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
    #[error("{uri} is at {current}, and write was made from {named}, please rebase from {current}")]
    RecordMoved {
        uri: AtUri<String>,
        current: RecordCid,
        named: RecordCid,
    },
    #[error("{address} takes one op per chain write, and this one names op twice")]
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
    Create { key: String, cid: Cid },
    Update { key: String, cid: Cid, prev: Cid },
    Delete { key: String, prev: Cid },
}

impl Op {
    pub fn key(&self) -> &str {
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

#[derive(Debug, Clone)]
pub struct CommitChunk {
    pub commit: Vec<u8>,
    pub rev: Tid,
    pub prev_rev: Option<Tid>,
    pub data: Cid,
    pub prev_data: Option<Cid>,
    pub ops: Vec<Op>,
    pub blocks: BTreeMap<Cid, Bytes>,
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
        .ok_or_else(|| ChainError::Malformed("chain commit is missing its blocks tree".into()))?;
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

pub struct FramedRevs {
    pub found: Vec<(u64, Oid)>,
    pub hit_limit: bool,
}

pub fn framed_revs(repo: &Repo, start: Oid, after: u64, limit: usize) -> FramedRevs {
    let mut found = Vec::new();
    let mut hit_limit = false;
    let mut next = Some(start);
    while let Some(oid) = next {
        match step(repo, oid, false) {
            Ok(step) => {
                if step.rev.timestamp() <= after {
                    break;
                }
                if step.framed {
                    if found.len() >= limit {
                        hit_limit = true;
                        break;
                    }
                    found.push((step.rev.timestamp(), oid));
                }
                next = step.next;
            }
            Err(error) => {
                tracing::warn!(%error, "a chain wouldn't walk, so its older commits stay unreplayed");
                break;
            }
        }
    }
    FramedRevs { found, hit_limit }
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

fn raw_commit_bytes(repo: &Repo, git_oid: Oid) -> Result<Vec<u8>, ChainError> {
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
    emit.committed(frame);
    Ok(chunk)
}

pub async fn materialize(
    repo: &Repo,
    did: &RepoDid,
    records: &BTreeMap<MstKey, RecordBody>,
    signer: &dyn Signer,
    emit: &mut dyn Emit,
    now: UnixSeconds,
) -> Result<Vec<CommitChunk>, ChainError> {
    if tip(repo)?.is_some() {
        return Err(ChainError::AlreadyMaterialized);
    }
    let mut plan = Plan {
        did: did_of(did)?,
        signer,
        emit,
        prev_rev: None,
        prev_data: None,
        tree: mst::empty(),
    };
    let ops: Vec<VerifiedWriteOp> = records
        .iter()
        .map(|(key, body)| VerifiedWriteOp::Create {
            key: key.as_str().into(),
            cid: crate::cid_of(body.as_bytes()),
        })
        .collect();
    let chunks = plan_chunks(&mut plan, records, records.keys().cloned().collect(), ops).await?;
    append_commits(repo, None, None, &chunks, now, emit)?;
    Ok(chunks)
}

fn append_commits(
    repo: &Repo,
    parent: Option<Oid>,
    blocks_tree: Option<Oid>,
    chunks: &[CommitChunk],
    now: UnixSeconds,
    emit: &mut dyn Emit,
) -> Result<(), ChainError> {
    let written = chunks.iter().try_fold(
        (parent, blocks_tree, 0usize),
        |(parent, tree, written), chunk| {
            let frame = emit.frame(chunk);
            let step = blocks::merge_tree(repo, tree, &chunk.blocks).and_then(|grown| {
                write_chain_commit(repo, parent, &chunk.commit, now, Some(grown), frame.clone())
                    .map(|commit| (Some(commit), Some(grown), written + 1))
            });
            match step {
                Ok(next) => {
                    emit.committed(frame);
                    Ok(next)
                }
                Err(error) => Err((written, error)),
            }
        },
    );
    match written {
        Ok(_) => Ok(()),
        Err((0, error)) => Err(error),
        Err((written, error)) => Err(ChainError::PartlyApplied {
            written,
            planned: chunks.len(),
            reason: Box::new(error),
        }),
    }
}

pub async fn sync(
    repo: &Repo,
    did: &RepoDid,
    collection: &RecordCollection,
    records: &BTreeMap<MstKey, RecordBody>,
    signer: &dyn Signer,
    emit: &mut dyn Emit,
    now: UnixSeconds,
) -> Result<Vec<CommitChunk>, ChainError> {
    let prefix = format!("{}/", collection.as_str());
    if let Some(key) = records
        .keys()
        .find(|key| !key.as_str().starts_with(&prefix))
    {
        return Err(ChainError::Malformed(format!(
            "the record key {key} sits outside the {collection} collection this chain syncs"
        )));
    }
    let Some(tip) = tip(repo)? else {
        return Err(ChainError::NotEnabled);
    };
    let before = load_tree(repo, &tip);
    let leaves: BTreeMap<MstKey, Cid> = before
        .leaves()
        .await?
        .into_iter()
        .map(|(key, cid)| MstKey::new(key.as_str().to_owned()).map(|key| (key, cid)))
        .collect::<Result<BTreeMap<_, _>, _>>()
        .map_err(|error| ChainError::Malformed(error.to_string()))?;
    let mut ops: Vec<VerifiedWriteOp> = records
        .iter()
        .filter_map(|(key, body)| {
            let cid = crate::cid_of(body.as_bytes());
            match leaves.get(key) {
                None => Some(VerifiedWriteOp::Create {
                    key: key.as_str().into(),
                    cid,
                }),
                Some(prev) if *prev != cid => Some(VerifiedWriteOp::Update {
                    key: key.as_str().into(),
                    cid,
                    prev: *prev,
                }),
                Some(_) => None,
            }
        })
        .collect();
    ops.extend(
        leaves
            .iter()
            .filter(|(key, _)| key.as_str().starts_with(&prefix) && !records.contains_key(*key))
            .map(|(key, prev)| VerifiedWriteOp::Delete {
                key: key.as_str().into(),
                prev: *prev,
            }),
    );
    if ops.is_empty() {
        return Ok(Vec::new());
    }
    let mut plan = Plan {
        did: did_of(did)?,
        signer,
        emit,
        prev_rev: Some(tip.rev.clone()),
        prev_data: Some(tip.data),
        tree: before,
    };
    let chunks = plan_chunks(&mut plan, records, records.keys().cloned().collect(), ops).await?;
    append_commits(repo, Some(tip.git), Some(tip.blocks), &chunks, now, emit)?;
    Ok(chunks)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordOp {
    Create { record: RecordBody },
    Update { record: RecordBody, from: RecordCid },
    Delete { from: RecordCid },
}

impl RecordOp {
    fn record(&self) -> Option<&RecordBody> {
        match self {
            Self::Create { record } | Self::Update { record, .. } => Some(record),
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
    op: &RecordOp,
    current: Option<Cid>,
) -> Result<VerifiedWriteOp, ChainError> {
    let key = address.mst_key();
    match (op, current) {
        (RecordOp::Create { record }, None) => Ok(VerifiedWriteOp::Create {
            key: key.as_str().into(),
            cid: record.cid().cid(),
        }),
        (RecordOp::Create { .. }, Some(current)) => Err(ChainError::RecordExists {
            uri: address.at_uri(repo),
            current: adopt(address, current)?,
        }),
        (RecordOp::Update { .. } | RecordOp::Delete { .. }, None) => {
            Err(ChainError::RecordAbsent {
                uri: address.at_uri(repo),
            })
        }
        (RecordOp::Update { from, .. } | RecordOp::Delete { from }, Some(current))
            if from.cid() != current =>
        {
            Err(ChainError::RecordMoved {
                uri: address.at_uri(repo),
                current: adopt(address, current)?,
                named: *from,
            })
        }
        (RecordOp::Update { record, .. }, Some(current)) => Ok(VerifiedWriteOp::Update {
            key: key.as_str().into(),
            cid: record.cid().cid(),
            prev: current,
        }),
        (RecordOp::Delete { .. }, Some(current)) => Ok(VerifiedWriteOp::Delete {
            key: key.as_str().into(),
            prev: current,
        }),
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
    let all_keys = ops
        .iter()
        .try_fold(BTreeSet::<MstKey>::new(), |mut seen, (address, _)| {
            seen.insert(address.mst_key())
                .then_some(seen)
                .ok_or_else(|| ChainError::RecordContested {
                    address: address.clone(),
                })
        })?;
    let Some(tip) = tip(repo)? else {
        return Err(ChainError::NotEnabled);
    };
    let before = load_tree(repo, &tip);
    let verified = futures::stream::iter(ops)
        .then(|(address, op)| {
            let before = &before;
            async move {
                let current = before.get(address.mst_key().as_str()).await?;
                write_op(did, address, op, current)
            }
        })
        .try_collect::<Vec<VerifiedWriteOp>>()
        .await?;
    if verified.is_empty() {
        return Ok(Vec::new());
    }
    let records: BTreeMap<MstKey, RecordBody> = ops
        .iter()
        .filter_map(|(address, op)| {
            op.record()
                .map(|record| (address.mst_key(), record.clone()))
        })
        .collect();
    let mut plan = Plan {
        did: did_of(did)?,
        signer,
        emit,
        prev_rev: Some(tip.rev.clone()),
        prev_data: Some(tip.data),
        tree: before,
    };
    let chunks = plan_chunks(&mut plan, &records, all_keys, verified).await?;
    append_commits(repo, Some(tip.git), Some(tip.blocks), &chunks, now, emit)?;
    Ok(chunks)
}

fn wire_ops(ops: &[VerifiedWriteOp]) -> Vec<Op> {
    ops.iter()
        .map(|op| match op {
            VerifiedWriteOp::Create { key, cid } => Op::Create {
                key: key.as_str().to_owned(),
                cid: *cid,
            },
            VerifiedWriteOp::Update { key, cid, prev } => Op::Update {
                key: key.as_str().to_owned(),
                cid: *cid,
                prev: *prev,
            },
            VerifiedWriteOp::Delete { key, prev } => Op::Delete {
                key: key.as_str().to_owned(),
                prev: *prev,
            },
        })
        .collect()
}

struct Plan<'a, S> {
    did: Did<String>,
    signer: &'a dyn Signer,
    emit: &'a mut dyn Emit,
    prev_rev: Option<Tid>,
    prev_data: Option<Cid>,
    tree: Mst<S>,
}

struct ChunkDraft<S> {
    tree: Mst<S>,
    data: Cid,
    ops: Vec<Op>,
    ops_wire: usize,
    blocks: BTreeMap<Cid, Bytes>,
}

impl<S> ChunkDraft<S> {
    fn over_limits(&self) -> bool {
        let bytes = blocks_bytes(&self.blocks);
        bytes > MAX_COMMIT_BLOCKS_BYTES || bytes + self.ops_wire > MAX_FRAME_BYTES
    }
}

async fn plan_chunks<S: BlockStore + Sync + 'static>(
    plan: &mut Plan<'_, S>,
    records: &BTreeMap<MstKey, RecordBody>,
    all_keys: BTreeSet<MstKey>,
    ops: Vec<VerifiedWriteOp>,
) -> Result<Vec<CommitChunk>, ChainError> {
    let mut out = Vec::new();
    futures::stream::iter(ops)
        .chunks(MAX_OPS_PER_COMMIT)
        .map(Vec::from)
        .fold(
            Ok::<(&mut Plan<'_, S>, &mut Vec<CommitChunk>), ChainError>((plan, &mut out)),
            |acc, slice| {
                let (records, all_keys) = (records, &all_keys);
                async move {
                    let (plan, out) = acc?;
                    emit_chunk(plan, records, all_keys, slice, out).await?;
                    Ok((plan, out))
                }
            },
        )
        .await?;
    Ok(out)
}

async fn emit_chunk<S: BlockStore + Sync + 'static>(
    plan: &mut Plan<'_, S>,
    records: &BTreeMap<MstKey, RecordBody>,
    all_keys: &BTreeSet<MstKey>,
    slice: Vec<VerifiedWriteOp>,
    out: &mut Vec<CommitChunk>,
) -> Result<(), ChainError> {
    let draft = draft_chunk(plan, records, all_keys, &slice).await?;
    if !draft.over_limits() {
        out.push(sign_chunk(plan, draft).await?);
        return Ok(());
    }
    if slice.len() == 1 {
        return Err(ChainError::ChunkTooLarge);
    }
    let (head, tail) = slice.split_at(slice.len() / 2);
    Box::pin(emit_chunk(plan, records, all_keys, head.to_vec(), out)).await?;
    Box::pin(emit_chunk(plan, records, all_keys, tail.to_vec(), out)).await
}

async fn draft_chunk<S: BlockStore + Sync + 'static>(
    plan: &Plan<'_, S>,
    records: &BTreeMap<MstKey, RecordBody>,
    all_keys: &BTreeSet<MstKey>,
    ops: &[VerifiedWriteOp],
) -> Result<ChunkDraft<S>, ChainError> {
    let applied = mst::apply(&plan.tree, ops).await?;
    let mut blocks = crate::proof::covering_blocks(&applied.tree, &applied.diff, all_keys).await?;
    ops.iter().for_each(|op| match op {
        VerifiedWriteOp::Create { key, cid } | VerifiedWriteOp::Update { key, cid, .. } => {
            if let Some(body) = records.get(key.as_str()) {
                blocks.insert(*cid, Bytes::copy_from_slice(body.as_bytes()));
            }
        }
        VerifiedWriteOp::Delete { .. } => {}
    });
    let wire = wire_ops(ops);
    Ok(ChunkDraft {
        data: mst::root(&applied.tree).await?,
        ops_wire: wire
            .iter()
            .map(|op| OP_FRAME_OVERHEAD_BYTES + op.key().len())
            .sum(),
        ops: wire,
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
    use knot_types::AccountDid;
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

    fn records(count: usize) -> BTreeMap<MstKey, RecordBody> {
        (0..count)
            .map(|n| {
                let record = crate::InviteRecord::new(
                    crate::MEMBER_INVITE_COLLECTION,
                    UnixSeconds::new(n as i64),
                    AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap(),
                )
                .unwrap();
                (
                    MstKey::new(format!(
                        "{}/did:plc:subject{n}",
                        crate::MEMBER_INVITE_COLLECTION
                    ))
                    .unwrap(),
                    record.body().unwrap(),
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
            records,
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
    async fn five_hundred_roll_entries_chunk_into_limited_commits() {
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
            "empty roll doesn't materialize any commit at all"
        );
        assert!(tip(&repo).unwrap().is_none());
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
                    MstKey::new(format!("sh.tangled.knot.memberInvite/did:plc:wide{n}")).unwrap(),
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
        load_tree(repo, &tip(repo).unwrap().unwrap())
            .leaves()
            .await
            .unwrap()
            .into_iter()
            .map(|(key, cid)| (MstKey::new(key.as_str().to_owned()).unwrap(), cid))
            .collect()
    }

    #[tokio::test]
    async fn sync_appends_create_update_and_delete_onto_the_enabled_chain() {
        let (_dir, repo) = repo();
        let signer = key();
        let mut records = records(3);
        enable(&repo, &records, &signer).await.unwrap();
        let enabled = tip(&repo).unwrap().unwrap();

        records.remove("sh.tangled.knot.memberInvite/did:plc:subject0");
        records.insert(
            MstKey::new("sh.tangled.knot.memberInvite/did:plc:subject3".to_owned()).unwrap(),
            crate::InviteRecord::new(
                crate::MEMBER_INVITE_COLLECTION,
                UnixSeconds::new(99),
                AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap(),
            )
            .unwrap()
            .body()
            .unwrap(),
        );
        let chunks = sync(
            &repo,
            &repo_did(),
            &crate::member_invite_collection(),
            &records,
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
                .map(|op| op.key().to_owned())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([
                "sh.tangled.knot.memberInvite/did:plc:subject0".to_owned(),
                "sh.tangled.knot.memberInvite/did:plc:subject3".to_owned(),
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
            &crate::member_invite_collection(),
            &records,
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
            assert!(
                blocks_bytes(&chunk.blocks)
                    + chunk.ops.iter().map(|op| op.key().len()).sum::<usize>()
                    <= MAX_FRAME_BYTES
            );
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
                &crate::member_invite_collection(),
                &records(1),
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
                &crate::member_invite_collection(),
                &records,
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
        let foreign = "other.collection/did:plc:subject9";
        mixed.insert(
            MstKey::new(foreign.to_owned()).unwrap(),
            records(2).values().next().unwrap().clone(),
        );
        enable(&repo, &mixed, &signer).await.unwrap();

        let chunks = sync(
            &repo,
            &repo_did(),
            &crate::member_invite_collection(),
            &records(2),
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
                .any(|chunk| chunk.ops.iter().any(|op| op.key() == foreign)),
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
                &crate::member_invite_collection(),
                &outside,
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
        records.insert(
            MstKey::new("sh.tangled.knot.memberInvite/did:plc:late".to_owned()).unwrap(),
            crate::InviteRecord::new(
                crate::MEMBER_INVITE_COLLECTION,
                UnixSeconds::new(7),
                AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap(),
            )
            .unwrap()
            .body()
            .unwrap(),
        );
        chunks.extend(
            sync(
                &repo,
                &repo_did(),
                &crate::member_invite_collection(),
                &records,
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
                &crate::member_invite_collection(),
                &records(1),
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

        fn committed(&mut self, frame: Option<Bytes>) {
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
            &records(2),
            &key(),
            &mut emit,
            UnixSeconds::new(1),
        )
        .await
        .unwrap();
        let appended = sync(
            &repo,
            &repo_did(),
            &crate::member_invite_collection(),
            &records(4),
            &key(),
            &mut emit,
            UnixSeconds::new(2),
        )
        .await
        .unwrap();
        let start = tip(&repo).unwrap().unwrap().git;
        let mut read = framed_revs(&repo, start, 0, usize::MAX)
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
        let one_short = framed_revs(&repo, start, 0, 1);
        assert_eq!(
            one_short.found,
            vec![(tip(&repo).unwrap().unwrap().rev.timestamp(), start)],
            "a walk one frame short keeps only the newest commit"
        );
        assert!(
            one_short.hit_limit,
            "the walk names the history it left behind"
        );
        assert!(
            !framed_revs(&repo, start, 0, 2).hit_limit,
            "a walk that reaches the bottom of the chain names no cap"
        );
    }

    fn issue_collection() -> RecordCollection {
        RecordCollection::new("sh.tangled.repo.issue").unwrap()
    }

    fn issue_address(n: u64) -> RecordAddress {
        RecordAddress::new(
            knot_types::RecordCollection::new("sh.tangled.repo.issue").unwrap(),
            knot_types::RecordRkey::minted(Tid::from_time(1_700_000_000_000_000 + n, 0)),
        )
    }

    fn issue_body(revision: u64) -> RecordBody {
        RecordBody::new(issue_record(revision)).expect("Issue record is dag-cbor")
    }

    fn issue_record(revision: u64) -> Vec<u8> {
        serde_ipld_dagcbor::to_vec(&BTreeMap::from([
            ("$type", "sh.tangled.repo.issue".to_owned()),
            ("title", format!("kelp {revision}")),
        ]))
        .unwrap()
    }

    fn issues(count: u64) -> BTreeMap<MstKey, RecordBody> {
        (0..count)
            .map(|n| (issue_address(n).mst_key(), issue_body(n)))
            .collect()
    }

    fn cid_at(records: &BTreeMap<MstKey, RecordBody>, address: &RecordAddress) -> RecordCid {
        records[address.mst_key().as_str()].cid()
    }

    #[tokio::test]
    async fn apply_appends_one_op_and_leaves_every_other_record_where_it_was() {
        let (_dir, repo) = repo();
        let base = issues(4);
        enable(&repo, &base, &key()).await.unwrap();
        let before = tip(&repo).unwrap().unwrap();

        let chunks = apply(
            &repo,
            &repo_did(),
            &[(
                issue_address(9),
                RecordOp::Create {
                    record: issue_body(9),
                },
            )],
            &key(),
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await
        .unwrap();

        assert_eq!(chunks.len(), 1, "one op is one commit");
        assert_eq!(
            chunks[0].ops,
            vec![Op::Create {
                key: issue_address(9).mst_key().as_str().to_owned(),
                cid: crate::cid_of(&issue_record(9)),
            }],
            "Frame names exactly the op the caller asked for"
        );
        assert_eq!(chunks[0].prev_data, Some(before.data));
        assert_eq!(
            crate::proof::cold_invert(&chunks[0].blocks, chunks[0].data, &verified(&chunks[0].ops))
                .await
                .unwrap(),
            before.data,
            "the consumer inverts the chunk, back to the previous root, from the frame alone"
        );

        let leaves = leaves_of(&repo).await;
        assert_eq!(
            leaves.len(),
            5,
            "four records were live and one arrived, with no resync in between"
        );
        base.keys().for_each(|key| {
            assert!(leaves.contains_key(key), "{key} went missing under apply");
        });
    }

    #[tokio::test]
    async fn apply_names_the_current_cid_when_the_record_isnt_where_the_writer_left_it() {
        let (_dir, repo) = repo();
        let base = issues(2);
        enable(&repo, &base, &key()).await.unwrap();
        let chain_tip = tip(&repo).unwrap().unwrap().git;
        let live = cid_at(&base, &issue_address(0));
        let stale =
            RecordCid::new(crate::cid_of(&issue_record(77))).expect("Fixture record is dag-cbor");

        let moved = apply(
            &repo,
            &repo_did(),
            &[(
                issue_address(0),
                RecordOp::Update {
                    record: issue_body(1),
                    from: stale,
                },
            )],
            &key(),
            &mut Ticker::new(),
            UnixSeconds::new(2),
        )
        .await;
        match moved {
            Err(ChainError::RecordMoved {
                uri,
                current,
                named,
            }) => {
                assert_eq!(
                    current, live,
                    "Moved record answers with the current version"
                );
                assert_eq!(named, stale);
                assert_eq!(
                    uri,
                    issue_address(0).at_uri(&repo_did()),
                    "and with at-uri to rebase onto"
                );
            }
            other => panic!("Edit from version that moved on must be refused, got {other:?}"),
        }

        let existing = apply(
            &repo,
            &repo_did(),
            &[(
                issue_address(0),
                RecordOp::Create {
                    record: issue_body(3),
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
            &[(issue_address(5), RecordOp::Delete { from: live })],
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
                    issue_address(0),
                    RecordOp::Update {
                        record: issue_body(4),
                        from: live,
                    },
                ),
                (issue_address(0), RecordOp::Delete { from: live }),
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

    fn op_map(chunks: &[CommitChunk]) -> BTreeMap<String, (Option<Cid>, Option<Cid>)> {
        chunks
            .iter()
            .flat_map(|chunk| chunk.ops.iter())
            .map(|op| (op.key().to_owned(), (op.cid(), op.prev())))
            .collect()
    }

    async fn enabled_root(repo: &Repo, base: &BTreeMap<MstKey, RecordBody>) -> Cid {
        enable(repo, base, &key()).await.unwrap();
        tip(repo).unwrap().unwrap().data
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("Current-thread runtime builds")
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig { cases: 24, ..proptest::prelude::ProptestConfig::default() })]

        #[test]
        fn a_run_of_apply_reaches_the_root_one_sync_reaches(
            actions in proptest::collection::vec(0u8..3, 9)
        ) {
            let base = issues(6);
            let (_sync_dir, sync_repo) = repo();
            let (_apply_dir, apply_repo) = repo();
            let runtime = runtime();
            let (synced, applied) = runtime.block_on(async {
                let start = enabled_root(&sync_repo, &base).await;
                proptest::prop_assert_eq!(
                    start,
                    enabled_root(&apply_repo, &base).await,
                    "two chains over one record set start from one root"
                );

                let desired: BTreeMap<MstKey, RecordBody> = (0..9u64)
                    .zip(&actions)
                    .filter_map(|(n, action)| {
                        let key = issue_address(n).mst_key();
                        match (base.contains_key(&key), action) {
                            (true, 0) => Some((key, issue_body(n))),
                            (true, 1) => Some((key, issue_body(100))),
                            (true, _) | (false, 0) => None,
                            (false, _) => Some((key, issue_body(n))),
                        }
                    })
                    .collect();
                let ops: Vec<(RecordAddress, RecordOp)> = (0..9u64)
                    .zip(&actions)
                    .filter_map(|(n, action)| {
                        let address = issue_address(n);
                        let existing = base
                            .contains_key(address.mst_key().as_str())
                            .then(|| cid_at(&base, &address));
                        match (existing, action) {
                            (_, 0) => None,
                            (Some(from), 1) => Some((
                                address,
                                RecordOp::Update {
                                    record: issue_body(100),
                                    from,
                                },
                            )),
                            (Some(from), _) => Some((address, RecordOp::Delete { from })),
                            (None, _) => Some((
                                address,
                                RecordOp::Create {
                                    record: issue_body(n),
                                },
                            )),
                        }
                    })
                    .collect();

                let synced = sync(
                    &sync_repo,
                    &repo_did(),
                    &issue_collection(),
                    &desired,
                    &key(),
                    &mut Ticker::new(),
                    UnixSeconds::new(2),
                )
                .await
                .unwrap();
                let applied = apply(
                    &apply_repo,
                    &repo_did(),
                    &ops,
                    &key(),
                    &mut Ticker::new(),
                    UnixSeconds::new(2),
                )
                .await
                .unwrap();
                Ok((synced, applied))
            })?;

            proptest::prop_assert_eq!(
                op_map(&applied),
                op_map(&synced),
                "Run of apply names the same ops the whole-collection diff derives"
            );
            proptest::prop_assert_eq!(
                tip(&apply_repo).unwrap().unwrap().data,
                tip(&sync_repo).unwrap().unwrap().data,
                "MST, a pure function of the record set, gives both paths one root"
            );
            runtime.block_on(async {
                proptest::prop_assert!(
                    futures::stream::iter(&applied)
                        .then(|chunk| async move {
                            crate::proof::cold_invert(
                                &chunk.blocks,
                                chunk.data,
                                &verified(&chunk.ops),
                            )
                            .await
                            .ok()
                                == chunk.prev_data
                        })
                        .all(|inverted| async move { inverted })
                        .await,
                    "every chunk apply emits inverts cold out of its own blocks"
                );
                Ok(())
            })?;
        }
    }

    #[test]
    fn a_tree_entry_sorts_as_git_sorts_it_with_a_subtree_slash() {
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
