use std::collections::BTreeMap;
use std::sync::Mutex;

use bytes::Bytes;
use cid::Cid;
use gix::objs::tree::EntryKind;
use jacquard_repo::error::RepoError;
use jacquard_repo::storage::BlockStore;
use knot_git::Repo;
use knot_types::Oid;

use crate::chain::ChainError;

pub const BLOCKS_TREE: &str = "blocks";

fn shard(cid: &Cid) -> Option<(String, String)> {
    let text = cid.to_string();
    Some((text.get(7..8)?.to_owned(), text.get(8..9)?.to_owned()))
}

fn malformed(error: impl std::fmt::Display) -> ChainError {
    ChainError::Malformed(error.to_string())
}

fn tree_entries(
    git: &gix::Repository,
    oid: gix::ObjectId,
) -> Result<BTreeMap<String, gix::ObjectId>, ChainError> {
    let object = git.find_object(oid).map_err(malformed)?;
    let tree = object.try_into_tree().map_err(malformed)?;
    let entries: Vec<(String, gix::ObjectId)> = tree
        .iter()
        .map(|entry| {
            entry
                .map_err(malformed)
                .map(|entry| (entry.filename().to_string(), entry.id().detach()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(entries.into_iter().collect())
}

fn write_tree(
    git: &gix::Repository,
    entries: BTreeMap<String, gix::ObjectId>,
    kind: EntryKind,
) -> Result<gix::ObjectId, ChainError> {
    let tree = gix::objs::Tree {
        entries: entries
            .into_iter()
            .map(|(name, oid)| gix::objs::tree::Entry {
                mode: kind.into(),
                filename: name.into(),
                oid,
            })
            .collect(),
    };
    Ok(git.write_object(tree).map_err(malformed)?.detach())
}

type Shard = (String, String);

type ShardedBlocks<'a> = BTreeMap<Shard, Vec<(&'a Cid, &'a Bytes)>>;

fn shards_of(blocks: &BTreeMap<Cid, Bytes>) -> Result<ShardedBlocks<'_>, ChainError> {
    let mut shards: ShardedBlocks<'_> = BTreeMap::new();
    blocks.iter().try_for_each(|(cid, bytes)| {
        shards
            .entry(shard(cid).ok_or_else(|| malformed("a block cid too short to shard"))?)
            .or_default()
            .push((cid, bytes));
        Ok::<_, ChainError>(())
    })?;
    Ok(shards)
}

pub fn merge_tree(
    repo: &Repo,
    base: Option<Oid>,
    blocks: &BTreeMap<Cid, Bytes>,
) -> Result<Oid, ChainError> {
    let git = repo.git();
    let mut firsts = base
        .map(|base| tree_entries(git, base.object_id()))
        .transpose()?
        .unwrap_or_default();
    shards_of(blocks)?
        .into_iter()
        .try_for_each(|((first, second), written)| {
            let seconds = firsts
                .get(&first)
                .map(|tree| tree_entries(git, *tree))
                .transpose()?
                .unwrap_or_default();
            let mut cids = seconds
                .get(&second)
                .map(|tree| tree_entries(git, *tree))
                .transpose()?
                .unwrap_or_default();
            written.into_iter().try_for_each(|(cid, bytes)| {
                let blob = git.write_blob(bytes).map_err(malformed)?.detach();
                cids.insert(cid.to_string(), blob);
                Ok::<_, ChainError>(())
            })?;
            let mut seconds = seconds;
            seconds.insert(second, write_tree(git, cids, EntryKind::Blob)?);
            firsts.insert(first, write_tree(git, seconds, EntryKind::Tree)?);
            Ok::<_, ChainError>(())
        })?;
    Ok(Oid::from(write_tree(git, firsts, EntryKind::Tree)?))
}

pub fn blocks_tree_of(repo: &Repo, commit: Oid) -> Result<Option<Oid>, ChainError> {
    let object = repo
        .git()
        .find_object(commit.object_id())
        .map_err(malformed)?;
    let tree = object
        .try_into_commit()
        .map_err(malformed)?
        .tree()
        .map_err(malformed)?;
    Ok(tree
        .find_entry(BLOCKS_TREE)
        .map(|entry| Oid::from(entry.id().detach())))
}

fn subtree_at(
    git: &gix::Repository,
    tree: gix::ObjectId,
    name: &str,
) -> Result<Option<gix::ObjectId>, RepoError> {
    let object = git
        .find_object(tree)
        .map_err(|error| RepoError::storage(error).with_context("reading a block shard"))?;
    let tree = object.try_into_tree().map_err(RepoError::storage)?;
    Ok(tree.find_entry(name).map(|entry| entry.id().detach()))
}

fn poisoned() -> RepoError {
    RepoError::storage(std::io::Error::other("block store lock poisoned"))
}

pub struct GitBlocks {
    git: Mutex<gix::Repository>,
    root: gix::ObjectId,
}

impl Clone for GitBlocks {
    fn clone(&self) -> Self {
        Self {
            git: Mutex::new(
                self.git
                    .lock()
                    .map_err(|_| poisoned())
                    .expect("the holding thread never panics while holding it")
                    .clone(),
            ),
            root: self.root,
        }
    }
}

impl GitBlocks {
    pub fn at(repo: &Repo, root: Oid) -> Self {
        Self {
            git: Mutex::new(repo.git().clone()),
            root: root.object_id(),
        }
    }

    fn blob(&self, cid: &Cid) -> Result<Option<Bytes>, RepoError> {
        self.in_git(cid)
    }

    fn in_git(&self, cid: &Cid) -> Result<Option<Bytes>, RepoError> {
        let Some((first, second)) = shard(cid) else {
            return Ok(None);
        };
        let git = self.git.lock().map_err(|_| poisoned())?;
        let Some(first_tree) = subtree_at(&git, self.root, &first)? else {
            return Ok(None);
        };
        let Some(second_tree) = subtree_at(&git, first_tree, &second)? else {
            return Ok(None);
        };
        let Some(blob) = subtree_at(&git, second_tree, &cid.to_string())? else {
            return Ok(None);
        };
        let object = git
            .find_object(blob)
            .map_err(|error| RepoError::storage(error).with_context("reading a block blob"))?;
        match object.try_into_blob() {
            Ok(blob) => Ok(Some(Bytes::from(blob.data.clone()))),
            Err(_) => Ok(None),
        }
    }
}

impl BlockStore for GitBlocks {
    async fn get(&self, cid: &Cid) -> jacquard_repo::error::Result<Option<Bytes>> {
        self.blob(cid)
    }

    async fn put(&self, _data: &[u8]) -> jacquard_repo::error::Result<Cid> {
        Err(writes_refused())
    }

    async fn has(&self, cid: &Cid) -> jacquard_repo::error::Result<bool> {
        Ok(self.blob(cid)?.is_some())
    }

    async fn put_many(
        &self,
        _blocks: impl IntoIterator<Item = (Cid, Bytes)> + Send,
    ) -> jacquard_repo::error::Result<()> {
        Err(writes_refused())
    }

    async fn get_many(&self, cids: &[Cid]) -> jacquard_repo::error::Result<Vec<Option<Bytes>>> {
        cids.iter().map(|cid| self.blob(cid)).collect()
    }

    async fn apply_commit(
        &self,
        _commit: jacquard_repo::repo::CommitData,
    ) -> jacquard_repo::error::Result<()> {
        Err(writes_refused())
    }
}

fn writes_refused() -> RepoError {
    RepoError::invalid("the git block tree is written with the chain, never directly")
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use jacquard_repo::storage::BlockStore;

    use crate::cid_of;

    use super::*;

    fn repo() -> (tempfile::TempDir, Repo) {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repo::create(dir.path().join("repo")).unwrap();
        (dir, repo)
    }
    #[tokio::test]
    async fn blocks_round_trip_and_merge_through_a_sharded_tree() {
        let (_dir, repo) = repo();
        let blocks: BTreeMap<Cid, Bytes> = ["wakame", "kombu", "nori"]
            .into_iter()
            .map(|name| (cid_of(name.as_bytes()), Bytes::from(name)))
            .collect();
        let held = *blocks.keys().next().unwrap();
        let text = held.to_string();
        let (first, second) = shard(&held).unwrap();
        assert_eq!(
            (first.as_str(), second.as_str()),
            (&text[7..8], &text[8..9]),
            "the shard directories sit where a dag-cbor cid first varies: every one begins bafyrei",
        );
        let tree = merge_tree(&repo, None, &blocks).unwrap();
        let grown = merge_tree(
            &repo,
            Some(tree),
            &BTreeMap::from([(cid_of(b"late"), Bytes::from_static(b"late"))]),
        )
        .unwrap();
        let store = GitBlocks::at(&repo, grown);
        for (cid, bytes) in &blocks {
            assert_eq!(
                store.get(cid).await.unwrap().as_deref(),
                Some(bytes.as_ref())
            );
        }
        assert_eq!(
            store.get(&cid_of(b"late")).await.unwrap().as_deref(),
            Some(&b"late"[..]),
            "a merge keeps the blocks an earlier tree holds and adds the new ones"
        );
        assert!(store.has(&held).await.unwrap());
        assert_eq!(
            store.get(&cid_of(b"stranger")).await.unwrap(),
            None,
            "a cid the tree never held answers as absent"
        );
    }

    #[tokio::test]
    async fn a_delta_merge_leaves_untouched_shard_trees_alone() {
        let (_dir, repo) = repo();
        let first = BTreeMap::from([(cid_of(b"first"), Bytes::from_static(b"first"))]);
        let tree = merge_tree(&repo, None, &first).unwrap();
        let held = *first.keys().next().unwrap();
        let second: BTreeMap<Cid, Bytes> = (0..64u32)
            .map(|n| format!("stranger-{n}"))
            .map(|text| (cid_of(text.as_bytes()), Bytes::from(text)))
            .find(|(cid, _)| shard(cid) != shard(&held))
            .into_iter()
            .collect();
        assert_eq!(
            second.len(),
            1,
            "the fixture must land in two different shards or the test pins nothing"
        );
        let grown = merge_tree(&repo, Some(tree), &second).unwrap();
        let git = repo.git();
        let untouched = tree_entries(git, tree.object_id()).unwrap();
        let merged = tree_entries(git, grown.object_id()).unwrap();
        let (held_first, held_second) = shard(&held).expect("a stored cid is long enough to shard");
        assert_eq!(
            tree_entries(git, *untouched.get(&held_first).unwrap())
                .unwrap()
                .get(&held_second),
            tree_entries(git, *merged.get(&held_first).unwrap())
                .unwrap()
                .get(&held_second),
            "the untouched shard tree comes through the merge byte for byte"
        );
        assert_ne!(tree, grown, "the root still moves with the new blocks");
    }

    #[test]
    fn leaf_blobs_carry_blob_mode_so_git_reads_the_tree_clean() {
        let (_dir, repo) = repo();
        let blocks: BTreeMap<Cid, Bytes> = ["wakame", "kombu"]
            .into_iter()
            .map(|name| (cid_of(name.as_bytes()), Bytes::from(name)))
            .collect();
        let root = merge_tree(&repo, None, &blocks).unwrap();
        let git = repo.git();
        let entry_at = |oid: gix::ObjectId, name: &str| {
            let object = git.find_object(oid).unwrap();
            let tree = object.try_into_tree().unwrap();
            let entry = tree
                .find_entry(name)
                .unwrap_or_else(|| panic!("the shard tree holds {name}"));
            (entry.id().detach(), entry.mode())
        };
        for cid in blocks.keys() {
            let (first, second) = shard(cid).expect("a stored cid is long enough to shard");
            let (first_tree, first_mode) = entry_at(root.object_id(), &first);
            assert!(first_mode.is_tree(), "the first level names directories");
            let (second_tree, second_mode) = entry_at(first_tree, &second);
            assert!(second_mode.is_tree(), "the second level names directories");
            let (_, leaf_mode) = entry_at(second_tree, &cid.to_string());
            assert!(
                leaf_mode.is_blob(),
                "a stored block reads as a blob, not as a subtree"
            );
        }
    }

    #[test]
    fn a_cid_too_short_to_shard_reads_as_absent_and_writes_as_an_error() {
        let empty = Cid::from_str("bafkqaaa").unwrap();
        assert_eq!(empty.to_string().len(), 8);
        assert_eq!(
            shard(&empty),
            None,
            "the empty raw cidv1 stops at eight characters"
        );
        let (_dir, repo) = repo();
        let stored = GitBlocks::at(&repo, merge_tree(&repo, None, &BTreeMap::new()).unwrap());
        assert_eq!(
            futures::executor::block_on(stored.get(&empty)).unwrap(),
            None,
            "an unshardable cid answers as absent, not as a panic"
        );
        assert!(merge_tree(&repo, None, &BTreeMap::from([(empty, Bytes::new())])).is_err());
    }
}
