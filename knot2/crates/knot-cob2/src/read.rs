use std::collections::BTreeMap;

use cid::Cid;
use gix::ObjectId;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::tid::Tid;

use crate::index::{self, MstIndex, RecordIndex};
use crate::mst;
use crate::{Address, Error, Op, Store, dag_cbor_cid};

#[derive(Clone)]
pub struct Snapshot {
    pub commit: ObjectId,
    pub rev: Tid,
    pub data: Cid,
    tree: mst::Tree,
}

impl Snapshot {
    pub fn records_mst(&self) -> &mst::Tree {
        &self.tree
    }

    pub fn list_collection(
        &self,
        collection: &Nsid,
        after: Option<&Rkey>,
        limit: usize,
        reverse: bool,
    ) -> Result<Vec<(Rkey, Cid)>, Error> {
        index::list_collection(&self.tree, collection, after, limit, reverse)
    }
}

pub struct ChainCommit {
    pub id: ObjectId,
    parent: Option<ObjectId>,
    pub rev: Tid,
}

impl Store {
    pub fn commits_after_rev(&self, after: Option<&Tid>) -> Result<Vec<ChainCommit>, Error> {
        let mut newer = Vec::new();
        for entry in self.git.log(self.tip()?) {
            let entry = entry?;
            let (rev, _) = self.signed_rev_and_root(entry.id)?;
            if after.is_some_and(|after| !rev.newer_than(after)) {
                break;
            }
            newer.push(ChainCommit {
                id: entry.id,
                parent: entry.parent,
                rev,
            });
        }
        newer.reverse();
        Ok(newer)
    }

    pub fn commit_ops(&self, commit: &ChainCommit) -> Result<Vec<Op>, Error> {
        let cid_of = |oid| -> Result<Cid, Error> { Ok(dag_cbor_cid(&self.git.read_blob(oid)?)) };
        self.changed_record_oids(commit.parent, commit.id)?
            .into_iter()
            .map(|(address, oid)| {
                let prev = commit
                    .parent
                    .map(|parent| self.record_oid_at(parent, &address))
                    .transpose()?
                    .flatten()
                    .map(cid_of)
                    .transpose()?;
                Ok(Op {
                    cid: oid.map(cid_of).transpose()?,
                    prev,
                    address,
                })
            })
            .collect()
    }

    pub fn verified_tip_snapshot(&self, mst: &mut MstIndex) -> Result<Option<Snapshot>, Error> {
        let Some(commit) = self.tip()? else {
            mst.catch_up_and_verify_against_signed_root(self, None)?;
            return Ok(None);
        };
        let (rev, data) = self.signed_rev_and_root(commit)?;
        mst.catch_up_and_verify_against_signed_root(self, Some((commit, data)))?;
        Ok(Some(Snapshot {
            commit,
            rev,
            data,
            tree: mst.tree().clone(),
        }))
    }

    fn newest_commit_at_or_before_rev(
        &self,
        from: ObjectId,
        rev: &Tid,
    ) -> Result<Option<ObjectId>, Error> {
        for entry in self.git.log(Some(from)) {
            let entry = entry?;
            // TIDs sort lexicographically in time order.
            if self.signed_rev_and_root(entry.id)?.0.as_str() <= rev.as_str() {
                return Ok(Some(entry.id));
            }
        }
        Ok(None)
    }

    fn commit_at_since(
        &self,
        snapshot: &Snapshot,
        since: Option<&Tid>,
    ) -> Result<Option<ObjectId>, Error> {
        Ok(match since {
            Some(rev) => self.newest_commit_at_or_before_rev(snapshot.commit, rev)?,
            None => None,
        })
    }

    pub fn record_oids_changed_since(
        &self,
        snapshot: &Snapshot,
        since: Option<&Tid>,
    ) -> Result<Vec<(Address, Option<ObjectId>)>, Error> {
        match self.commit_at_since(snapshot, since)? {
            None => Ok(self
                .record_oids_at(snapshot.commit)?
                .into_iter()
                .map(|(address, oid)| (address, Some(oid)))
                .collect()),
            Some(base) => self.changed_record_oids(Some(base), snapshot.commit),
        }
    }

    pub fn record_bytes_at(
        &self,
        snapshot: &Snapshot,
        address: &Address,
    ) -> Result<Option<Vec<u8>>, Error> {
        Ok(self
            .record_oid_at(snapshot.commit, address)?
            .map(|oid| self.git.read_blob(oid))
            .transpose()?)
    }

    // TODO: stream instead of buffering the whole CAR in CID order. Implement sync v1.1.
    pub fn export_car(&self, snapshot: &Snapshot, since: Option<&Tid>) -> Result<Vec<u8>, Error> {
        let commit = self.signed_commit_bytes(snapshot.commit)?;
        let cid = dag_cbor_cid(&commit);
        let mut blocks = BTreeMap::from([(cid, commit.into())]);
        let changed = self.record_oids_changed_since(snapshot, since)?;
        match self.commit_at_since(snapshot, since)? {
            None => blocks.extend(snapshot.tree.nodes()),
            Some(_) => {
                for (address, _) in &changed {
                    snapshot
                        .tree
                        .add_path(&index::mst_key(address), &mut blocks);
                }
            }
        }
        for oid in changed.into_iter().filter_map(|(_, oid)| oid) {
            let bytes = self.git.read_blob(oid)?;
            blocks.insert(dag_cbor_cid(&bytes), bytes.into());
        }
        Ok(car_bytes(cid, &blocks))
    }

    pub fn record_proof_car(
        &self,
        snapshot: &Snapshot,
        address: &Address,
    ) -> Result<Vec<u8>, Error> {
        let commit = self.signed_commit_bytes(snapshot.commit)?;
        let cid = dag_cbor_cid(&commit);
        let mut blocks = BTreeMap::from([(cid, commit.into())]);
        snapshot
            .tree
            .add_path(&index::mst_key(address), &mut blocks);
        if let Some(oid) = self.record_oid_at(snapshot.commit, address)? {
            let bytes = self.git.read_blob(oid)?;
            blocks.insert(dag_cbor_cid(&bytes), bytes.into());
        }
        Ok(car_bytes(cid, &blocks))
    }

    pub fn blocks_car(
        &self,
        snapshot: &Snapshot,
        records: &RecordIndex,
        wanted: &[Cid],
    ) -> Result<Vec<u8>, Error> {
        let commit = self.signed_commit_bytes(snapshot.commit)?;
        let cid = dag_cbor_cid(&commit);
        let mut blocks = BTreeMap::from([(cid, commit.into())]);
        let nodes = snapshot.tree.nodes();
        for &want in wanted {
            if blocks.contains_key(&want) {
                continue;
            }
            if let Some(node) = nodes.get(&want).cloned() {
                blocks.insert(want, node);
            } else if let Some(oid) = records.get(&want) {
                blocks.insert(want, self.git.read_blob(oid)?.into());
            }
        }
        Ok(car_bytes(cid, &blocks))
    }
}

fn car_bytes(root: Cid, blocks: &BTreeMap<Cid, bytes::Bytes>) -> Vec<u8> {
    #[derive(serde::Serialize)]
    struct Header<'a> {
        roots: &'a [Cid],
        version: u64,
    }
    let header = serde_ipld_dagcbor::to_vec(&Header {
        roots: &[root],
        version: 1,
    })
    .expect("a CAR header encodes");
    let mut out = Vec::new();
    varint(&mut out, header.len());
    out.extend_from_slice(&header);
    for (cid, data) in blocks {
        let cid = cid.to_bytes();
        varint(&mut out, cid.len() + data.len());
        out.extend_from_slice(&cid);
        out.extend_from_slice(data);
    }
    out
}

fn varint(out: &mut Vec<u8>, value: usize) {
    let chunks = std::iter::successors(Some(value), |value| (*value >= 0x80).then(|| value >> 7));
    out.extend(chunks.map(|value| ((value & 0x7f) as u8) | u8::from(value >= 0x80) << 7));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_car_matches_jacquards() {
        let record = dag_cbor_cid(b"a record body");
        let root = dag_cbor_cid(b"a commit");
        let blocks = BTreeMap::from([
            (record, bytes::Bytes::from_static(b"a record body")),
            (root, bytes::Bytes::from_static(b"a commit")),
        ]);
        assert_eq!(
            car_bytes(root, &blocks),
            jacquard_repo::car::write_car_bytes(root, blocks.clone())
                .await
                .unwrap()
        );
    }
}
