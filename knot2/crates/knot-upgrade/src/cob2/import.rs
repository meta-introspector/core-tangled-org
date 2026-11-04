use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

use jacquard_common::types::cid::IpldCid;
use jacquard_common::types::datetime::Datetime;
use jacquard_common::types::did::Did;
use jacquard_common::types::tid::Tid;
use jacquard_common::types::value::{Data, Object};
use knot_cob2::index::{MstIndex, OriginIndex};
use knot_cob2::{Address, Store};
use knot_runtime::K256Signer;
use knot_types::{AccountDid, ChangeId, UnixSeconds};

use super::address_at;
use super::tombstone::{EDITOR, is_tombstone, tombstone};
use crate::Failure;

pub(super) enum Planned {
    Put(Vec<u8>),
    Erase(Option<AccountDid>),
    Delete,
}

pub(super) struct Pending {
    pub(super) at: UnixSeconds,
    pub(super) change: ChangeId,
    pub(super) address: Address,
    pub(super) write: Planned,
}

impl Pending {
    fn cid(&self) -> Result<IpldCid, Failure> {
        Ok(match &self.write {
            Planned::Put(bytes) => knot_cob2::dag_cbor_cid(bytes),
            Planned::Erase(editor) => knot_cob2::dag_cbor_cid(&serde_ipld_dagcbor::to_vec(
                &Data::Object(tombstone(editor.as_ref())),
            )?),
            Planned::Delete => {
                return Err(format!("a hard delete of {} has no CID", self.address).into());
            }
        })
    }
}

pub(super) fn unwritten(
    store: &Store,
    versions: Vec<Pending>,
) -> Result<Option<Vec<Pending>>, Failure> {
    let mut expected: BTreeMap<&Address, Vec<IpldCid>> = BTreeMap::new();
    for version in &versions {
        expected
            .entry(&version.address)
            .or_default()
            .push(version.cid()?);
    }
    let mut written: BTreeMap<Address, usize> = BTreeMap::new();
    for (address, cids) in expected {
        // newest first
        let history = store.list_record_versions(address)?;
        if history.len() > cids.len()
            || history
                .iter()
                .rev()
                .zip(&cids)
                .any(|(version, cid)| version.cid != *cid)
        {
            return Ok(None);
        }
        written.insert(address.clone(), history.len());
    }
    Ok(Some(
        versions
            .into_iter()
            .filter(|version| match written.get_mut(&version.address) {
                Some(0) => true,
                Some(left) => {
                    *left -= 1;
                    false
                }
                None => true,
            })
            .collect(),
    ))
}

pub(super) fn merged(queues: Vec<Vec<Pending>>) -> Vec<Pending> {
    let mut queues: Vec<VecDeque<Pending>> = queues.into_iter().map(VecDeque::from).collect();
    let mut heads: BinaryHeap<Reverse<(UnixSeconds, ChangeId, usize)>> = queues
        .iter()
        .enumerate()
        .filter_map(|(at, queue)| {
            queue
                .front()
                .map(|head| Reverse((head.at, head.change, at)))
        })
        .collect();
    let mut out = Vec::new();
    while let Some(Reverse((_, _, at))) = heads.pop() {
        let Some(version) = queues[at].pop_front() else {
            continue;
        };
        out.push(version);
        if let Some(head) = queues[at].front() {
            heads.push(Reverse((head.at, head.change, at)));
        }
    }
    out
}

fn datetime(at: UnixSeconds) -> Result<Datetime, Failure> {
    let time = chrono::DateTime::from_timestamp(at.get(), 0)
        .ok_or_else(|| format!("{} is out of range", at.get()))?;
    Ok(Datetime::new(time.fixed_offset()))
}

fn rev_at(prev: Option<&Tid>, at: UnixSeconds) -> Tid {
    let floor = prev.map_or(0, |prev| prev.timestamp() + 1);
    let micros = u64::try_from(at.get())
        .unwrap_or(0)
        .saturating_mul(1_000_000);
    Tid::from_time(micros.max(floor), 0)
}

pub(super) async fn append(
    store: &Store,
    mst: &mut MstIndex,
    did: &Did,
    signer: &K256Signer,
    versions: Vec<Pending>,
    unedited: &mut BTreeMap<String, usize>,
) -> Result<(), Failure> {
    let signer = knot_record::CommitSigner::new(signer);
    for version in versions {
        let mut tx = store.begin(mst).await?;
        let at = tx.cid_after_this_write(&version.address)?;
        match version.write {
            Planned::Put(bytes) => {
                let record: Object = serde_ipld_dagcbor::from_slice(&bytes)?;
                if !record.0.contains_key(EDITOR) {
                    *unedited
                        .entry(version.address.collection.to_string())
                        .or_default() += 1;
                }
                tx.put_bytes(version.address, at, &bytes)?;
            }
            Planned::Erase(editor) => {
                tx.put(version.address, at, tombstone(editor.as_ref()))?;
            }
            Planned::Delete => tx.delete(version.address, at)?,
        }
        let time = datetime(version.at)?;
        tx.commit(did, &signer, |prev| rev_at(prev, version.at), &time)
            .await?;
    }
    Ok(())
}

pub(super) async fn leaves(
    store: &Store,
    mst: &mut MstIndex,
) -> Result<BTreeMap<String, IpldCid>, Failure> {
    let Some(snapshot) = store.verified_tip_snapshot(mst).await? else {
        return Ok(BTreeMap::new());
    };
    Ok(snapshot
        .records_mst()
        .leaves()
        .await?
        .into_iter()
        .map(|(key, cid)| (key.to_string(), cid))
        .collect())
}

pub(super) fn mismatches(
    store: &Store,
    leaves: &BTreeMap<String, IpldCid>,
    old: &BTreeMap<String, IpldCid>,
    origins: &OriginIndex,
    roots: &[Address],
) -> Result<Vec<String>, Failure> {
    let mut differing: Vec<String> = old
        .iter()
        .filter(|(key, cid)| leaves.get(*key) != Some(cid))
        .map(|(key, _)| key.clone())
        .collect();
    for key in leaves.keys().filter(|key| !old.contains_key(*key)) {
        let bytes = store
            .record_bytes_at_tip(&address_at(key)?)?
            .ok_or_else(|| format!("{key} is in the MST but not in the tip tree"))?;
        let tombstone = serde_ipld_dagcbor::from_slice::<Object>(&bytes)
            .is_ok_and(|record| is_tombstone(&record));
        if !tombstone {
            differing.push(key.clone());
        }
    }
    origins.verify_matches_tip(store).map_err(Failure::from)?;
    for root in roots {
        if origins.get(root).is_none() {
            differing.push(format!("{root} (no origin)"));
        }
    }
    Ok(differing)
}

#[cfg(test)]
mod tests {
    use knot_types::Oid;

    use super::*;
    use crate::cob2::address;

    fn pending(at: i64, change: u8, rkey: &str) -> Pending {
        Pending {
            at: UnixSeconds::new(at),
            change: ChangeId::new(Oid::from_hex(&format!("{change:02x}").repeat(20)).unwrap()),
            address: address("org.tangled.feed.comment", rkey).unwrap(),
            write: Planned::Erase(None),
        }
    }

    #[test]
    fn merging_orders_by_time_but_keeps_each_queue_in_order() {
        let order: Vec<String> = merged(vec![
            vec![pending(5, 1, "a1"), pending(1, 2, "a2")],
            vec![pending(3, 3, "b1"), pending(9, 4, "b2")],
        ])
        .into_iter()
        .map(|version| version.address.rkey.to_string())
        .collect();
        assert_eq!(order, ["b1", "a1", "a2", "b2"]);
    }

    #[test]
    fn revs_increase_even_when_times_go_back() {
        let first = rev_at(None, UnixSeconds::new(10));
        let second = rev_at(Some(&first), UnixSeconds::new(5));
        assert_eq!(first.timestamp(), 10_000_000);
        assert_eq!(second.timestamp(), 10_000_001);
    }
}
