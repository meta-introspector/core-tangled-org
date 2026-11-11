use std::collections::BTreeMap;

use jacquard_common::types::datetime::Datetime;
use jacquard_common::types::did::Did;
use jacquard_common::types::integer::LimitedU32;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::tid::Tid;
use jacquard_common::types::value::{Data, Object};
use jacquard_repo::mst::VerifiedWriteOp;
use jacquard_repo::{MemoryBlockStore, Mst};
use knot_cob2::index::{MstIndex, OriginIndex, RecordIndex};
use knot_cob2::{Address, Committed, Error, Op, Store, dag_cbor_cid};

fn later(time: &Datetime) -> Datetime {
    Datetime::new(*time.as_ref() + chrono::Duration::seconds(1))
}

fn n(nsid: &str) -> Nsid {
    Nsid::new_owned(format!("com.example.{nsid}")).unwrap()
}

fn k(rkey: &str) -> Rkey {
    Rkey::new_owned(rkey).unwrap()
}

fn a(collection: &str, rkey: &str) -> Address {
    Address::new(n(collection), k(rkey))
}

fn record(address: &Address, text: &str) -> Object {
    Object(
        [
            ("$type".into(), Data::from(address.collection.as_str())),
            ("text".into(), Data::from(text)),
        ]
        .into(),
    )
}

fn bytes(address: &Address, text: &str) -> Vec<u8> {
    serde_ipld_dagcbor::to_vec(&Data::Object(record(address, text))).unwrap()
}

enum Write {
    Put(Address, Object),
    Delete(Address),
}

fn put(address: Address, text: &str) -> Write {
    let record = record(&address, text);
    Write::Put(address, record)
}

fn tombstone(by: &Did) -> Object {
    Object(
        [
            ("$type".into(), Data::from("com.example.tombstone")),
            ("by".into(), Data::from(by.as_str())),
        ]
        .into(),
    )
}

fn soft_delete(address: Address, by: &Did) -> Write {
    Write::Put(address, tombstone(by))
}

fn delete(address: Address) -> Write {
    Write::Delete(address)
}

fn repo() -> Did {
    Did::new_static("did:plc:repo").unwrap()
}

fn key() -> k256::ecdsa::SigningKey {
    k256::ecdsa::SigningKey::from_slice(&[7; 32]).unwrap()
}

fn tid(time: &Datetime) -> Tid {
    Tid::from_datetime(LimitedU32::MIN, time.as_ref().to_utc())
}

fn open_store(dir: &std::path::Path) -> Store {
    Store::open(gix::init_bare(dir).unwrap())
}

async fn cold_invert(committed: &Committed) {
    let blocks = committed.firehose_blocks().await.unwrap();
    let mut tree = Mst::load(
        std::sync::Arc::new(MemoryBlockStore::new_from_blocks(blocks)),
        committed.data,
        None,
    );
    for op in committed.ops.iter().rev() {
        let key = format!("{}/{}", op.address.collection, op.address.rkey.as_str()).into();
        let op = match (op.prev, op.cid) {
            (None, Some(cid)) => VerifiedWriteOp::Create { key, cid },
            (Some(prev), Some(cid)) => VerifiedWriteOp::Update { key, cid, prev },
            (Some(prev), None) => VerifiedWriteOp::Delete { key, prev },
            (None, None) => unreachable!("no-op ops aren't reported"),
        };
        assert!(
            tree.invert_op(op).await.unwrap(),
            "op not invertible from the frame's blocks"
        );
    }
    let root = tree.root().await.unwrap();
    match committed.prev_data {
        Some(prev) => assert_eq!(root, prev),
        None => assert_eq!(
            root,
            Mst::new(std::sync::Arc::new(MemoryBlockStore::new()))
                .root()
                .await
                .unwrap()
        ),
    }
}

struct Chain {
    store: Store,
    mst: MstIndex,
    time: Datetime,
}

impl Chain {
    async fn try_commit(&mut self, writes: Vec<Write>) -> Result<Committed, knot_cob2::Error> {
        let mut tx = self.store.begin(&mut self.mst).await?;
        for write in writes {
            match write {
                Write::Put(address, record) => {
                    let at = tx.cid_after_this_write(&address)?;
                    tx.put(address, at, record)?
                }
                Write::Delete(address) => {
                    let at = tx.cid_after_this_write(&address)?;
                    tx.delete(address, at)?
                }
            }
        }
        self.time = later(&self.time);
        let rev = tid(&self.time);
        let committed = tx.commit(&repo(), &key(), |_| rev, &self.time).await?;
        cold_invert(&committed).await;
        Ok(committed)
    }

    async fn try_apply(&mut self, writes: Vec<Write>) -> Result<gix::ObjectId, knot_cob2::Error> {
        Ok(self.try_commit(writes).await?.id)
    }

    async fn apply(&mut self, writes: Vec<Write>) -> gix::ObjectId {
        self.try_apply(writes).await.unwrap()
    }
}

async fn leaves(mst: &MstIndex) -> BTreeMap<Address, cid::Cid> {
    mst.tree()
        .leaves()
        .await
        .unwrap()
        .into_iter()
        .map(|(key, cid)| {
            let (collection, rkey) = key.split_once('/').unwrap();
            (
                Address::new(Nsid::new_owned(collection).unwrap(), k(rkey)),
                cid,
            )
        })
        .collect()
}

#[tokio::test]
async fn history_indexes_and_bloom_agree() {
    let dir = tempfile::tempdir().unwrap();
    let mut chain = Chain {
        store: open_store(dir.path()),
        mst: MstIndex::default(),
        time: Datetime::new(chrono::DateTime::UNIX_EPOCH.fixed_offset()),
    };
    let (alice, bob) = (
        &Did::new_static("did:plc:alice").unwrap(),
        &Did::new_static("did:plc:bob").unwrap(),
    );

    let c1 = chain
        .apply(vec![put(a("post", "1"), "hi"), put(a("like", "x"), "")])
        .await;
    for i in 0..50 {
        chain.apply(vec![put(a("noise", &i.to_string()), "")]).await;
    }
    let c2 = chain.apply(vec![put(a("post", "1"), "edited")]).await;
    let c3 = chain.apply(vec![soft_delete(a("post", "1"), bob)]).await;
    assert!(matches!(
        chain
            .try_apply(vec![soft_delete(a("post", "1"), bob)])
            .await,
        Err(Error::Empty)
    ));
    assert!(matches!(
        chain.try_apply(vec![delete(a("post", "nope"))]).await,
        Err(Error::NoRecord(_))
    ));
    assert!(matches!(
        chain
            .try_apply(vec![put(a("post", "nope"), ""), delete(a("post", "nope"))])
            .await,
        Err(Error::Empty)
    ));
    assert!(matches!(chain.try_apply(vec![]).await, Err(Error::Empty)));
    assert!(matches!(
        chain.try_apply(vec![put(a("noise", "0"), "")]).await,
        Err(Error::Empty)
    ));
    assert_eq!(
        chain.store.record_bytes_at_tip(&a("post", "1")).unwrap(),
        Some(serde_ipld_dagcbor::to_vec(&Data::Object(tombstone(bob))).unwrap())
    );
    let c4 = chain.apply(vec![put(a("post", "1"), "edited")]).await;
    assert_eq!(
        chain.store.record_bytes_at_tip(&a("post", "1")).unwrap(),
        Some(bytes(&a("post", "_"), "edited"))
    );
    assert!(
        chain
            .try_apply(vec![
                put(a("post", "2"), ""),
                soft_delete(a("post", "2"), alice)
            ])
            .await
            .is_ok()
    );

    let mut outside = MstIndex::default();
    let mut stale = chain.store.begin(&mut outside).await.unwrap();
    stale
        .put(a("post", "3"), None, record(&a("post", "3"), ""))
        .unwrap();
    let mut tx = chain.store.begin(&mut chain.mst).await.unwrap();
    tx.put(a("post", "4"), None, record(&a("post", "4"), ""))
        .unwrap();
    chain.time = later(&chain.time);
    let rev = tid(&chain.time);
    let c = tx
        .commit(&repo(), &key(), |_| rev, &chain.time)
        .await
        .unwrap();
    cold_invert(&c).await;
    let rev = tid(&later(&chain.time));
    assert!(matches!(
        stale.commit(&repo(), &key(), |_| rev, &chain.time).await,
        Err(Error::Moved)
    ));
    let mut tx = chain.store.begin(&mut chain.mst).await.unwrap();
    tx.put(a("post", "5"), None, record(&a("post", "5"), ""))
        .unwrap();
    let since = c.rev.clone();
    assert!(matches!(
        tx.commit(
            &repo(),
            &key(),
            |parent| parent.cloned().unwrap(),
            &chain.time
        )
        .await,
        Err(Error::StaleRev { .. })
    ));
    assert_eq!(chain.store.tip().unwrap(), Some(c.id));
    assert_eq!(since, c.rev);

    let store = &chain.store;
    let history = store.list_record_versions(&a("post", "1")).unwrap();
    let commits: Vec<_> = history.iter().map(|v| v.commit).collect();
    assert_eq!(commits, vec![c4, c3, c2, c1]);
    let deleted = serde_ipld_dagcbor::to_vec(&Data::Object(tombstone(bob))).unwrap();
    assert_eq!(history[1].cid, dag_cbor_cid(&deleted));
    assert_eq!(
        history[0].cid,
        dag_cbor_cid(&bytes(&a("post", "_"), "edited"))
    );
    assert_eq!(history[3].cid, dag_cbor_cid(&bytes(&a("post", "_"), "hi")));
    assert!(
        store
            .list_record_versions(&a("post", "missing"))
            .unwrap()
            .is_empty()
    );

    let status = std::process::Command::new("git")
        .args([
            "-c",
            "commitGraph.changedPathsVersion=2",
            "commit-graph",
            "write",
            "--reachable",
            "--changed-paths",
        ])
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success());

    let store = Store::open(gix::open(dir.path()).unwrap());
    assert_eq!(
        store.list_record_versions(&a("post", "1")).unwrap(),
        history
    );
    assert_eq!(
        store
            .first_record_version(&a("like", "x"))
            .unwrap()
            .unwrap()
            .commit,
        c1
    );

    let incremental = leaves(&chain.mst).await;
    assert_eq!(incremental.len(), 1 + 1 + 50 + 1 + 1);
    assert_eq!(
        incremental[&a("post", "1")],
        dag_cbor_cid(&bytes(&a("post", "_"), "edited"))
    );
    assert_eq!(
        incremental[&a("post", "2")],
        dag_cbor_cid(&serde_ipld_dagcbor::to_vec(&Data::Object(tombstone(alice))).unwrap())
    );
    let mut fresh = MstIndex::default();
    fresh.catch_up_to_tip(&chain.store).await.unwrap();
    let root = chain.mst.tree().root().await.unwrap();
    assert_eq!(fresh.tree().root().await.unwrap(), root);

    let store = &chain.store;
    let path = dir.path().join("origins.cbor");
    let mut origins = OriginIndex::load(&path);
    origins.catch_up_to_tip(store).unwrap();
    origins.verify_matches_tip(store).unwrap();
    origins.save(&path).unwrap();
    let origin = origins.get(&a("post", "1")).unwrap();
    assert_eq!(origin.commit, c1);
    assert_eq!(origin.blob, history[3].blob);
    assert_eq!(
        origins.list_in_collection_after(&n("noise"), None).count(),
        50
    );
    assert_eq!(
        origins
            .list_in_collection_after(&n("noise"), Some(&k("8")))
            .count(),
        1
    );

    assert_eq!(
        OriginIndex::load(&path)
            .get(&a("post", "1"))
            .unwrap()
            .commit,
        c1
    );
    let c6 = chain.apply(vec![put(a("post", "6"), "newer")]).await;
    let store = &chain.store;
    assert!(matches!(
        OriginIndex::load(&path).verify_matches_tip(store),
        Err(Error::Drift(_))
    ));
    let mut origins = OriginIndex::load(&path);
    origins.catch_up_to_tip(store).unwrap();
    origins.verify_matches_tip(store).unwrap();
    assert_eq!(origins.get(&a("post", "6")).unwrap().commit, c6);
    assert_eq!(origins.get(&a("post", "1")).unwrap().commit, c1);

    let mut records = RecordIndex::default();
    records.catch_up_to_tip(store).unwrap();
    let records_file = dir.path().join("records.cbor");
    records.save(&records_file).unwrap();
    let records = RecordIndex::load(&records_file);
    for version in &history {
        assert_eq!(records.get(&version.cid), Some(version.blob));
    }
    assert_eq!(
        records.get(&dag_cbor_cid(&bytes(&a("post", "_"), "hi"))),
        Some(history[3].blob)
    );
}

#[tokio::test]
async fn every_frame_inverts_from_its_own_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let mut chain = Chain {
        store: open_store(dir.path()),
        mst: MstIndex::default(),
        time: Datetime::new(chrono::DateTime::UNIX_EPOCH.fixed_offset()),
    };
    let addresses: Vec<_> = (0..400).map(|i| a("post", &format!("r{i:04}"))).collect();
    for chunk in addresses.chunks(40) {
        chain
            .try_commit(
                chunk
                    .iter()
                    .map(|address| put(address.clone(), ""))
                    .collect(),
            )
            .await
            .unwrap();
    }
    let mut proofs = 0;
    for address in addresses.iter().step_by(3) {
        let old: std::collections::BTreeSet<_> = chain
            .mst
            .tree()
            .collect_node_cids()
            .await
            .unwrap()
            .into_iter()
            .collect();
        let committed = chain
            .try_commit(vec![delete(address.clone())])
            .await
            .unwrap();
        let new = chain.mst.tree().collect_node_cids().await.unwrap();
        let blocks = committed.firehose_blocks().await.unwrap();
        proofs += new
            .iter()
            .filter(|cid| old.contains(cid) && blocks.contains_key(cid))
            .count();
    }
    assert!(proofs > 0, "some deletes needed unchanged nodes as proof");
}

#[tokio::test]
async fn a_reaffirm_commits_the_unchanged_record() {
    let dir = tempfile::tempdir().unwrap();
    let mut chain = Chain {
        store: open_store(dir.path()),
        mst: MstIndex::default(),
        time: Datetime::new(chrono::DateTime::UNIX_EPOCH.fixed_offset()),
    };
    let first = chain
        .try_commit(vec![put(a("post", "1"), "hi")])
        .await
        .unwrap();
    let cid = dag_cbor_cid(&bytes(&a("post", "1"), "hi"));
    let mut tx = chain.store.begin(&mut chain.mst).await.unwrap();
    assert!(matches!(
        tx.reaffirm(a("post", "2"), cid),
        Err(Error::Mismatch { .. })
    ));
    assert!(tx.is_empty());
    tx.reaffirm(a("post", "1"), cid).unwrap();
    assert!(!tx.is_empty());
    chain.time = later(&chain.time);
    let rev = tid(&chain.time);
    let committed = tx
        .commit(&repo(), &key(), |_| rev, &chain.time)
        .await
        .unwrap();
    assert_eq!(
        committed.ops,
        vec![Op {
            address: a("post", "1"),
            cid: Some(cid),
            prev: Some(cid),
        }]
    );
    assert_eq!(committed.data, first.data);
    assert_eq!(committed.prev_data, Some(first.data));
    assert_eq!(committed.since, Some(first.rev));
    assert_eq!(chain.store.tip().unwrap(), Some(committed.id));
    assert!(
        committed
            .firehose_blocks()
            .await
            .unwrap()
            .contains_key(&cid)
    );
}

async fn tree_of(
    car: &[u8],
) -> (
    cid::Cid,
    Mst<MemoryBlockStore>,
    BTreeMap<cid::Cid, bytes::Bytes>,
) {
    let parsed = jacquard_repo::car::parse_car_bytes(car).await.unwrap();
    let commit = jacquard_repo::commit::Commit::<jacquard_common::SmolStr>::from_cbor(
        &parsed.blocks[&parsed.root],
    )
    .unwrap();
    let data = *commit.data();
    let tree = Mst::load(
        std::sync::Arc::new(MemoryBlockStore::new_from_blocks(parsed.blocks.clone())),
        data,
        None,
    );
    (parsed.root, tree, parsed.blocks)
}

async fn complete(
    tree: &Mst<MemoryBlockStore>,
    blocks: &BTreeMap<cid::Cid, bytes::Bytes>,
) -> usize {
    let leaves = tree.leaves().await.unwrap();
    for (_, cid) in &leaves {
        assert_eq!(dag_cbor_cid(&blocks[cid]), *cid);
    }
    leaves.len()
}

#[tokio::test]
async fn exports_rebuild_the_repository() {
    let dir = tempfile::tempdir().unwrap();
    let mut chain = Chain {
        store: open_store(dir.path()),
        mst: MstIndex::default(),
        time: Datetime::new(chrono::DateTime::UNIX_EPOCH.fixed_offset()),
    };
    let addresses: Vec<_> = (0..120).map(|i| a("post", &format!("r{i:04}"))).collect();
    for chunk in addresses.chunks(30) {
        chain
            .try_commit(
                chunk
                    .iter()
                    .map(|address| put(address.clone(), address.rkey.as_str()))
                    .collect(),
            )
            .await
            .unwrap();
    }
    let old = chain
        .store
        .verified_tip_snapshot(&mut chain.mst)
        .await
        .unwrap()
        .unwrap();
    let old_car = chain.store.export_car(&old, None).await.unwrap();

    chain
        .apply(vec![
            put(addresses[3].clone(), "v2"),
            put(addresses[70].clone(), "v2 too"),
        ])
        .await;
    chain
        .apply(vec![
            delete(addresses[10].clone()),
            delete(addresses[90].clone()),
        ])
        .await;
    chain.apply(vec![put(a("post", "new"), "v1")]).await;
    let new = chain
        .store
        .verified_tip_snapshot(&mut chain.mst)
        .await
        .unwrap()
        .unwrap();
    let full = chain.store.export_car(&new, None).await.unwrap();
    let (root, tree, blocks) = tree_of(&full).await;
    assert_eq!(root, dag_cbor_cid(&blocks[&root]));
    assert_eq!(complete(&tree, &blocks).await, 120 - 2 + 1);
    assert_eq!(tree.root().await.unwrap(), new.data);

    let since = chain.store.export_car(&new, Some(&old.rev)).await.unwrap();
    let (_, _, since_blocks) = tree_of(&since).await;
    assert!(since_blocks.len() < blocks.len());
    let records: Vec<_> = tree
        .leaves()
        .await
        .unwrap()
        .into_iter()
        .map(|(_, cid)| cid)
        .collect();
    let mut shipped: Vec<_> = since_blocks
        .keys()
        .filter(|cid| records.contains(cid))
        .copied()
        .collect();
    shipped.sort();
    let mut changed = vec![
        dag_cbor_cid(&bytes(&addresses[3], "v2")),
        dag_cbor_cid(&bytes(&addresses[70], "v2 too")),
        dag_cbor_cid(&bytes(&a("post", "new"), "v1")),
    ];
    changed.sort();
    assert_eq!(
        shipped, changed,
        "a since export ships exactly the records written since"
    );
    let before_chain = tid(&Datetime::new(chrono::DateTime::UNIX_EPOCH.fixed_offset()));
    assert_eq!(
        chain
            .store
            .export_car(&new, Some(&before_chain))
            .await
            .unwrap(),
        full,
        "a rev before the chain exports everything"
    );
    let (_, _, mut union) = tree_of(&old_car).await;
    union.extend(since_blocks);
    let tree = Mst::load(
        std::sync::Arc::new(MemoryBlockStore::new_from_blocks(union.clone())),
        new.data,
        None,
    );
    assert_eq!(
        complete(&tree, &union).await,
        120 - 2 + 1,
        "old export + since export = new repo"
    );

    let (_, _, nothing) =
        tree_of(&chain.store.export_car(&new, Some(&new.rev)).await.unwrap()).await;
    assert_eq!(
        nothing.len(),
        1,
        "only the commit: nothing changed since the snapshot's own rev"
    );

    for (address, present) in [(&addresses[70], true), (&addresses[10], false)] {
        let (_, tree, blocks) =
            tree_of(&chain.store.record_proof_car(&new, address).await.unwrap()).await;
        let key = format!("{}/{}", address.collection, address.rkey.as_str());
        let found = tree.get(&key).await.unwrap();
        assert_eq!(found.is_some(), present);
        if let Some(cid) = found {
            assert_eq!(dag_cbor_cid(&blocks[&cid]), cid);
        }
    }
}

async fn leaves_in(mst: &MstIndex, collection: &str) -> Vec<(String, cid::Cid)> {
    leaves(mst)
        .await
        .into_iter()
        .filter(|(address, _)| address.collection == n(collection))
        .map(|(address, cid)| (address.rkey.as_str().to_owned(), cid))
        .collect()
}

fn rkeys(listed: Vec<(Rkey, cid::Cid)>) -> Vec<(String, cid::Cid)> {
    listed
        .into_iter()
        .map(|(rkey, cid)| (rkey.as_str().to_owned(), cid))
        .collect()
}

const NEIGHBOURS: [&str; 4] = ["a.b", "a.b.c", "a.b0", "a.bc"];

async fn pages(
    snapshot: &knot_cob2::Snapshot,
    collection: &str,
    after: Option<Rkey>,
    limit: usize,
    reverse: bool,
) -> Vec<(String, cid::Cid)> {
    let (mut all, mut after) = (Vec::new(), after);
    loop {
        let page = snapshot
            .list_collection(&n(collection), after.as_ref(), limit, reverse)
            .await
            .unwrap();
        assert!(page.len() <= limit);
        let Some((last, _)) = page.last() else {
            return all;
        };
        after = Some(last.clone());
        all.extend(rkeys(page));
    }
}

async fn assert_lists_match_leaves(chain: &mut Chain) {
    let snapshot = chain
        .store
        .verified_tip_snapshot(&mut chain.mst)
        .await
        .unwrap()
        .unwrap();
    for collection in NEIGHBOURS.into_iter().chain(["absent"]) {
        let expected = leaves_in(&chain.mst, collection).await;
        let mut reversed = expected.clone();
        reversed.reverse();
        assert_eq!(
            pages(&snapshot, collection, None, usize::MAX, false).await,
            expected,
            "{collection}"
        );
        assert_eq!(
            pages(&snapshot, collection, None, 7, false).await,
            expected,
            "{collection}"
        );
        assert_eq!(
            pages(&snapshot, collection, None, 7, true).await,
            reversed,
            "{collection}"
        );
        // A cursor at a key, and one between keys.
        for cursor in ["2050", "2050a"] {
            let past = |order: &[(String, cid::Cid)], reverse: bool| -> Vec<_> {
                order
                    .iter()
                    .filter(|(r, _)| {
                        if reverse {
                            r.as_str() < cursor
                        } else {
                            r.as_str() > cursor
                        }
                    })
                    .cloned()
                    .collect()
            };
            assert_eq!(
                pages(&snapshot, collection, Some(k(cursor)), 7, false).await,
                past(&expected, false),
                "{collection} {cursor}"
            );
            assert_eq!(
                pages(&snapshot, collection, Some(k(cursor)), 7, true).await,
                past(&reversed, true),
                "{collection} {cursor}"
            );
        }
    }
}

#[tokio::test]
async fn list_collection_matches_the_leaves() {
    let dir = tempfile::tempdir().unwrap();
    let mut chain = Chain {
        store: open_store(dir.path()),
        mst: MstIndex::default(),
        time: Datetime::new(chrono::DateTime::UNIX_EPOCH.fixed_offset()),
    };
    assert!(
        chain
            .store
            .verified_tip_snapshot(&mut chain.mst)
            .await
            .unwrap()
            .is_none(),
        "no tip"
    );

    for batch in 0..4 {
        let writes = NEIGHBOURS
            .into_iter()
            .flat_map(|collection| {
                (0..100).map(move |i| put(a(collection, &format!("{batch}{i:03}")), ""))
            })
            .collect();
        chain.apply(writes).await;
    }
    assert!(leaves_in(&chain.mst, "a.b").await.len() == 400);
    assert_lists_match_leaves(&mut chain).await;

    chain
        .apply(
            (0..400)
                .step_by(3)
                .map(|i| delete(a("a.b", &format!("{}{:03}", i / 100, i % 100))))
                .collect(),
        )
        .await;
    assert_lists_match_leaves(&mut chain).await;
    let everything = leaves(&chain.mst).await.into_keys().map(delete).collect();
    chain.apply(everything).await;
    assert!(leaves(&chain.mst).await.is_empty());
    assert_lists_match_leaves(&mut chain).await;
}
