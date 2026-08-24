use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;
use std::sync::Arc;

use crate::blocks::{self, GitBlocks};
use crate::mst;
use bytes::Bytes;
use cid::Cid;
use futures::StreamExt;
use jacquard_common::types::did::Did;
use jacquard_common::types::tid::{Ticker, Tid};
use jacquard_repo::Mst;
use jacquard_repo::commit::{Commit, UnsignedCommit};
use jacquard_repo::mst::VerifiedWriteOp;
use jacquard_repo::storage::BlockStore;
use knot_git::{Identity, NewCommit, RefUpdate, Repo};
use knot_runtime::Signer;
use knot_types::{AuthorName, Email, Oid, RefName, UnixSeconds};

pub const CHAIN_REF: &str = "refs/atproto/commit";
const COMMIT_BLOB: &str = "commit";
pub const FRAME_BLOB: &str = "frame";

pub const MAX_OPS_PER_COMMIT: usize = 200;
pub const MAX_COMMIT_BLOCKS_BYTES: usize = 2_000_000;
pub const MAX_RECORD_BLOCK_BYTES: usize = 1_000_000;
pub const MAX_FRAME_BYTES: usize = 5_000_000;
const OP_FRAME_OVERHEAD_BYTES: usize = 256;

pub trait Emit {
    fn rev(&mut self, prev: Option<&Tid>) -> Tid;
    fn frame(&mut self, chunk: &CommitChunk) -> Option<Bytes>;
}

impl Emit for Ticker {
    fn rev(&mut self, prev: Option<&Tid>) -> Tid {
        self.next(prev.cloned())
    }

    fn frame(&mut self, _chunk: &CommitChunk) -> Option<Bytes> {
        None
    }
}
#[derive(Debug, thiserror::Error)]
pub enum ChainError {
    #[error("record layer error: {0}")]
    Record(#[from] crate::RecordError),
    #[error("atproto block error: {0}")]
    Block(#[from] jacquard_repo::RepoError),
    #[error("a record block of {0} bytes is over the {MAX_RECORD_BLOCK_BYTES} byte limit")]
    RecordTooLarge(usize),
    #[error("a single record still exceeds the {MAX_COMMIT_BLOCKS_BYTES} byte blocks limit")]
    ChunkTooLarge,
    #[error("the chain at {CHAIN_REF} is already materialized")]
    AlreadyMaterialized,
    #[error("the chain at {CHAIN_REF} isn't materialized")]
    NotEnabled,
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

fn record_too_large(records: &BTreeMap<String, Vec<u8>>) -> Option<usize> {
    records
        .values()
        .map(Vec::len)
        .find(|len| *len > MAX_RECORD_BLOCK_BYTES)
}

fn did_of(did: &str) -> Result<Did<String>, ChainError> {
    Did::<String>::from_str(did).map_err(|error| ChainError::Malformed(error.to_string()))
}

pub async fn initialize(
    repo: &Repo,
    did: &str,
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
    write_chain_commit(repo, None, &chunk.commit, now, Some(blocks_tree), frame)?;
    Ok(chunk)
}

pub async fn materialize(
    repo: &Repo,
    did: &str,
    records: &BTreeMap<String, Vec<u8>>,
    signer: &dyn Signer,
    emit: &mut dyn Emit,
    now: UnixSeconds,
) -> Result<Vec<CommitChunk>, ChainError> {
    if let Some(len) = record_too_large(records) {
        return Err(ChainError::RecordTooLarge(len));
    }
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
        .keys()
        .map(|key| VerifiedWriteOp::Create {
            key: key.as_str().into(),
            cid: crate::cid_of(&records[key]),
        })
        .collect();
    let chunks = plan_chunks(&mut plan, records, ops).await?;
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
    chunks
        .iter()
        .try_fold((parent, blocks_tree), |(parent, tree), chunk| {
            let grown = blocks::merge_tree(repo, tree, &chunk.blocks)?;
            let commit = write_chain_commit(
                repo,
                parent,
                &chunk.commit,
                now,
                Some(grown),
                emit.frame(chunk),
            )?;
            Ok::<_, ChainError>((Some(commit), Some(grown)))
        })?;
    Ok(())
}

pub async fn sync(
    repo: &Repo,
    did: &str,
    collection: &str,
    records: &BTreeMap<String, Vec<u8>>,
    signer: &dyn Signer,
    emit: &mut dyn Emit,
    now: UnixSeconds,
) -> Result<Vec<CommitChunk>, ChainError> {
    if let Some(len) = record_too_large(records) {
        return Err(ChainError::RecordTooLarge(len));
    }
    let prefix = format!("{collection}/");
    if let Some(key) = records.keys().find(|key| !key.starts_with(&prefix)) {
        return Err(ChainError::Malformed(format!(
            "the record key {key} sits outside the {collection} collection this chain syncs"
        )));
    }
    let Some(tip) = tip(repo)? else {
        return Err(ChainError::NotEnabled);
    };
    let before = load_tree(repo, &tip);
    let leaves: BTreeMap<String, Cid> = before
        .leaves()
        .await?
        .into_iter()
        .map(|(key, cid)| (key.as_str().to_owned(), cid))
        .collect();
    let mut ops: Vec<VerifiedWriteOp> = records
        .iter()
        .filter_map(|(key, bytes)| {
            let cid = crate::cid_of(bytes);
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
            .filter(|(key, _)| key.starts_with(&prefix) && !records.contains_key(*key))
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
    let chunks = plan_chunks(&mut plan, records, ops).await?;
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
    records: &BTreeMap<String, Vec<u8>>,
    ops: Vec<VerifiedWriteOp>,
) -> Result<Vec<CommitChunk>, ChainError> {
    let all_keys: BTreeSet<String> = records.keys().cloned().collect();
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
    records: &BTreeMap<String, Vec<u8>>,
    all_keys: &BTreeSet<String>,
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
    records: &BTreeMap<String, Vec<u8>>,
    all_keys: &BTreeSet<String>,
    ops: &[VerifiedWriteOp],
) -> Result<ChunkDraft<S>, ChainError> {
    let applied = mst::apply(&plan.tree, ops).await?;
    let mut blocks = crate::proof::covering_blocks(&applied.tree, &applied.diff, all_keys).await?;
    ops.iter().for_each(|op| match op {
        VerifiedWriteOp::Create { key, cid } | VerifiedWriteOp::Update { key, cid, .. } => {
            if let Some(bytes) = records.get(key.as_str()) {
                blocks.insert(*cid, Bytes::from(bytes.clone()));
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
    entries.sort_by(|a, b| a.filename.cmp(&b.filename));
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

#[cfg(test)]
mod tests {
    use super::*;
    use jacquard_repo::BlockStore;
    use knot_runtime::K256Signer;
    use knot_types::AccountDid;
    use std::collections::BTreeSet;

    const DID: &str = "did:web:knot.example";

    fn repo() -> (tempfile::TempDir, Repo) {
        let dir = tempfile::tempdir().unwrap();
        let layout = knot_git::Layout::new(dir.path());
        let did = knot_types::RepoDid::new("did:plc:squid").unwrap();
        (dir, layout.create(&did).unwrap())
    }

    fn records(count: usize) -> BTreeMap<String, Vec<u8>> {
        (0..count)
            .map(|n| {
                let record = crate::InviteRecord::new(
                    crate::MEMBER_INVITE_COLLECTION,
                    UnixSeconds::new(n as i64),
                    AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap(),
                )
                .unwrap();
                (
                    format!("sh.tangled.knot.memberInvite/did:plc:subject{n}"),
                    record.bytes(),
                )
            })
            .collect()
    }

    async fn enable(
        repo: &Repo,
        records: &BTreeMap<String, Vec<u8>>,
        signer: &K256Signer,
    ) -> Result<Vec<CommitChunk>, ChainError> {
        materialize(
            repo,
            DID,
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
    async fn five_hundred_roster_entries_chunk_into_limited_commits() {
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
            "an empty roster materializes no commit at all"
        );
        assert!(tip(&repo).unwrap().is_none());
        let mut fat = records(1);
        fat.insert(
            "sh.tangled.knot.memberInvite/did:plc:wide".to_owned(),
            vec![0u8; MAX_RECORD_BLOCK_BYTES + 1],
        );
        assert!(matches!(
            enable(&repo, &fat, &key()).await,
            Err(ChainError::RecordTooLarge(_))
        ));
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
        let records: BTreeMap<String, Vec<u8>> = (0..3)
            .map(|n| {
                (
                    format!("sh.tangled.knot.memberInvite/did:plc:wide{n}"),
                    vec![n as u8 + 1; 900_000],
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
            .for_each(|bytes| assert!(served.contains(&crate::cid_of(bytes))));
    }

    async fn leaves_of(repo: &Repo) -> BTreeMap<String, Cid> {
        load_tree(repo, &tip(repo).unwrap().unwrap())
            .leaves()
            .await
            .unwrap()
            .into_iter()
            .map(|(key, cid)| (key.as_str().to_owned(), cid))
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
            "sh.tangled.knot.memberInvite/did:plc:subject3".to_owned(),
            crate::InviteRecord::new(
                crate::MEMBER_INVITE_COLLECTION,
                UnixSeconds::new(99),
                AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap(),
            )
            .unwrap()
            .bytes(),
        );
        let chunks = sync(
            &repo,
            DID,
            crate::MEMBER_INVITE_COLLECTION,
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
        records.iter().for_each(|(key, bytes)| {
            assert_eq!(leaves.get(key), Some(&crate::cid_of(bytes)));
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
            DID,
            crate::MEMBER_INVITE_COLLECTION,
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
                DID,
                crate::MEMBER_INVITE_COLLECTION,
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
                DID,
                crate::MEMBER_INVITE_COLLECTION,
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
            foreign.to_owned(),
            records(2).values().next().unwrap().clone(),
        );
        enable(&repo, &mixed, &signer).await.unwrap();

        let chunks = sync(
            &repo,
            DID,
            crate::MEMBER_INVITE_COLLECTION,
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
            foreign.to_owned(),
            records(2).values().next().unwrap().clone(),
        );
        assert!(matches!(
            sync(
                &repo,
                DID,
                crate::MEMBER_INVITE_COLLECTION,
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
            "sh.tangled.knot.memberInvite/did:plc:late".to_owned(),
            crate::InviteRecord::new(
                crate::MEMBER_INVITE_COLLECTION,
                UnixSeconds::new(7),
                AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap(),
            )
            .unwrap()
            .bytes(),
        );
        chunks.extend(
            sync(
                &repo,
                DID,
                crate::MEMBER_INVITE_COLLECTION,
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
        let chunk = initialize(&repo, DID, &key(), &mut Ticker::new(), UnixSeconds::new(1))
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
            "the genesis commit holds no records"
        );
        assert!(matches!(
            initialize(&repo, DID, &key(), &mut Ticker::new(), UnixSeconds::new(2)).await,
            Err(ChainError::AlreadyMaterialized)
        ));
        assert_eq!(
            sync(
                &repo,
                DID,
                crate::MEMBER_INVITE_COLLECTION,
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

        fn frame(&mut self, chunk: &CommitChunk) -> Option<Bytes> {
            let frame = Bytes::from(chunk.rev.to_string());
            self.frames.push(Some(frame.clone()));
            Some(frame)
        }
    }

    #[tokio::test]
    async fn the_replay_walk_stops_at_its_limit() {
        let (_dir, repo) = repo();
        let mut emit = Collecting::default();
        let enabled = materialize(
            &repo,
            DID,
            &records(2),
            &key(),
            &mut emit,
            UnixSeconds::new(1),
        )
        .await
        .unwrap();
        let appended = sync(
            &repo,
            DID,
            crate::MEMBER_INVITE_COLLECTION,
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
}
