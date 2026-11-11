use std::collections::BTreeMap;

use bytes::Bytes;
use cid::Cid;
use gix::ObjectId;
use jacquard_common::types::datetime::Datetime;
use jacquard_common::types::did::Did;
use jacquard_common::types::tid::Tid;
use jacquard_common::types::value::{Data, Object};
use jacquard_repo::commit::{SigningKey, UnsignedCommit};
use jacquard_repo::{MemoryBlockStore, Mst, MstDiff};

use crate::index::{self, MstIndex};
use crate::{Address, COMMIT_FILE, Error, Store, dag_cbor_cid};

#[derive(Debug, Clone, PartialEq)]
pub struct Op {
    pub address: Address,
    pub cid: Option<Cid>,
    pub prev: Option<Cid>,
}

struct Parent {
    id: ObjectId,
    rev: Tid,
    data: Cid,
}

type ParentRecord = Option<(ObjectId, Cid)>;

struct Staged {
    oid: ObjectId,
    cid: Cid,
    bytes: Bytes,
    reaffirmed: bool,
}

pub struct Tx<'a> {
    store: &'a Store,
    mst: &'a mut MstIndex,
    parent: Option<Parent>,
    before: BTreeMap<Address, ParentRecord>,
    staged: BTreeMap<Address, Option<Staged>>,
}

pub struct Committed {
    pub id: ObjectId,
    pub cid: Cid,
    pub commit: Bytes,
    pub rev: Tid,
    pub since: Option<Tid>,
    pub prev_data: Option<Cid>,
    pub data: Cid,
    pub ops: Vec<Op>,
    records: BTreeMap<Cid, Bytes>,
    before: Mst<MemoryBlockStore>,
    after: Mst<MemoryBlockStore>,
    diff: MstDiff,
}

impl Store {
    pub async fn begin<'a>(&'a self, mst: &'a mut MstIndex) -> Result<Tx<'a>, Error> {
        let parent = self
            .tip()?
            .map(|id| -> Result<_, Error> {
                let (rev, data) = self.signed_rev_and_root(id)?;
                Ok(Parent { id, rev, data })
            })
            .transpose()?;
        mst.catch_up_and_verify_against_signed_root(self, parent.as_ref().map(|p| (p.id, p.data)))
            .await?;
        mst.drop_unreachable_nodes().await?;
        Ok(Tx {
            store: self,
            mst,
            parent,
            before: BTreeMap::new(),
            staged: BTreeMap::new(),
        })
    }
}

impl Tx<'_> {
    pub fn cid_after_this_write(&mut self, address: &Address) -> Result<Option<Cid>, Error> {
        if let Some(staged) = self.staged.get(address) {
            return Ok(staged.as_ref().map(|staged| staged.cid));
        }
        Ok(self.parent_record(address)?.map(|(_, cid)| cid))
    }

    fn parent_record(&mut self, address: &Address) -> Result<ParentRecord, Error> {
        if let Some(before) = self.before.get(address) {
            return Ok(*before);
        }
        let oid = match &self.parent {
            Some(parent) => self.store.record_oid_at(parent.id, address)?,
            None => None,
        };
        let before = match oid {
            Some(oid) => Some((oid, dag_cbor_cid(&self.store.git.read_blob(oid)?))),
            None => None,
        };
        self.before.insert(address.clone(), before);
        Ok(before)
    }

    pub fn put(
        &mut self,
        address: Address,
        expect: Option<Cid>,
        record: Object,
    ) -> Result<(), Error> {
        self.expect(&address, expect)?;
        self.stage(address, serde_ipld_dagcbor::to_vec(&Data::Object(record))?)
    }

    pub fn put_bytes(
        &mut self,
        address: Address,
        expect: Option<Cid>,
        bytes: &[u8],
    ) -> Result<(), Error> {
        self.expect(&address, expect)?;
        let record: Object = serde_ipld_dagcbor::from_slice(bytes)?;
        let encoded = serde_ipld_dagcbor::to_vec(&Data::Object(record))?;
        if encoded != bytes {
            return Err(Error::NotCanonical(address));
        }
        self.stage(address, encoded)
    }

    fn stage(&mut self, address: Address, bytes: Vec<u8>) -> Result<(), Error> {
        let cid = dag_cbor_cid(&bytes);
        let oid = self.store.git.put_blob(&bytes)?;
        self.staged.insert(
            address,
            Some(Staged {
                oid,
                cid,
                bytes: bytes.into(),
                reaffirmed: false,
            }),
        );
        Ok(())
    }

    pub fn reaffirm(&mut self, address: Address, expect: Cid) -> Result<(), Error> {
        self.expect(&address, Some(expect))?;
        if let Some(Some(staged)) = self.staged.get_mut(&address) {
            staged.reaffirmed = true;
            return Ok(());
        }
        let (oid, cid) = self
            .parent_record(&address)?
            .ok_or_else(|| Error::NoRecord(address.clone()))?;
        let bytes = self.store.git.read_blob(oid)?;
        self.staged.insert(
            address,
            Some(Staged {
                oid,
                cid,
                bytes: bytes.into(),
                reaffirmed: true,
            }),
        );
        Ok(())
    }

    pub fn delete(&mut self, address: Address, expect: Option<Cid>) -> Result<(), Error> {
        self.expect(&address, expect)?;
        if expect.is_none() {
            return Err(Error::NoRecord(address));
        }
        self.staged.insert(address, None);
        Ok(())
    }

    fn expect(&mut self, address: &Address, expect: Option<Cid>) -> Result<(), Error> {
        let at = self.cid_after_this_write(address)?;
        if at != expect {
            return Err(Error::Mismatch {
                address: address.clone(),
                at,
            });
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.staged.iter().all(|(address, staged)| {
            !staged.as_ref().is_some_and(|staged| staged.reaffirmed)
                && self.before[address].map(|(oid, _)| oid)
                    == staged.as_ref().map(|staged| staged.oid)
        })
    }

    pub async fn commit(
        self,
        did: &Did,
        signer: &impl SigningKey,
        next_rev: impl FnOnce(Option<&Tid>) -> Tid,
        time: &Datetime,
    ) -> Result<Committed, Error> {
        if self.is_empty() {
            return Err(Error::Empty);
        }
        let Tx {
            store,
            mst,
            parent,
            before,
            staged,
        } = self;
        let ops: Vec<Op> = staged
            .iter()
            .filter_map(|(address, staged)| {
                let op = Op {
                    address: address.clone(),
                    cid: staged.as_ref().map(|staged| staged.cid),
                    prev: before[address].map(|(_, cid)| cid),
                };
                let reaffirmed = staged.as_ref().is_some_and(|staged| staged.reaffirmed);
                (op.cid != op.prev || reaffirmed).then_some(op)
            })
            .collect();
        let old = mst.tree().clone();
        let new = old
            .batch(
                &ops.iter()
                    .filter_map(|op| index::write_op_between(&op.address, op.prev, op.cid))
                    .collect::<Vec<_>>(),
            )
            .await?;
        new.persist().await?;
        let diff = old.diff(&new).await?;
        let data = new.root().await?;

        let since = parent.as_ref().map(|p| p.rev.clone());
        let rev = next_rev(since.as_ref());
        // TIDs sort lexicographically in time order.
        if let Some(since) = &since
            && rev.as_str() <= since.as_str()
        {
            return Err(Error::StaleRev {
                rev,
                parent: since.clone(),
            });
        }

        let commit: Bytes = UnsignedCommit::new_unsigned(did.clone(), data, rev.clone(), None)
            .sign(signer)?
            .to_cbor()?
            .into();
        let commit_oid = store.git.put_blob(&commit)?;
        let changes = staged
            .iter()
            .map(|(address, staged)| (address.path(), staged.as_ref().map(|staged| staged.oid)))
            .chain([(COMMIT_FILE.into(), Some(commit_oid))]);
        let id = store.git.commit_changes(
            &crate::chain_signature(time),
            crate::chain_ref(),
            changes,
            parent.as_ref().map(|p| p.id),
        )?;
        mst.move_to_tip(Some(id), new.clone());
        Ok(Committed {
            id,
            cid: dag_cbor_cid(&commit),
            commit,
            rev,
            since,
            prev_data: parent.map(|p| p.data),
            data,
            records: staged
                .into_values()
                .flatten()
                .map(|staged| (staged.cid, staged.bytes))
                .collect(),
            ops,
            before: old,
            after: new,
            diff,
        })
    }
}

impl Committed {
    pub async fn firehose_blocks(&self) -> Result<BTreeMap<Cid, Bytes>, Error> {
        let mut blocks =
            crate::proof::blocks_to_invert_ops(&self.before, &self.after, &self.diff).await?;
        blocks.extend(self.records.clone());
        blocks.insert(self.cid, self.commit.clone());
        Ok(blocks)
    }
}
