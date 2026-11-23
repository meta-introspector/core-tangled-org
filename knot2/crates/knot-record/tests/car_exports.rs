use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use cid::Cid;
use futures::StreamExt;
use jacquard_repo::Mst;
use jacquard_repo::car::reader::ParsedCar;
use jacquard_repo::commit::Commit;
use jacquard_repo::mst::node::NodeData;
use jacquard_repo::storage::MemoryBlockStore;

use knot_record::mst;

fn export_dir() -> Option<PathBuf> {
    std::env::var("KNOT2_ATPROTO_CAR_EXPORTS")
        .map(PathBuf::from)
        .ok()
}

fn cars(dir: &PathBuf) -> Vec<PathBuf> {
    let mut cars: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("read the export directory")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "car"))
        .collect();
    cars.sort();
    cars
}

fn node_blocks(blocks: &BTreeMap<Cid, Bytes>, cid: Cid, nodes: &mut BTreeMap<Cid, Bytes>) {
    let bytes = &blocks[&cid];
    let node: NodeData = serde_ipld_dagcbor::from_slice(bytes).expect("mst blocks decode as nodes");
    nodes.insert(cid, bytes.clone());
    node.left.into_iter().for_each(|left| {
        node_blocks(blocks, left, nodes);
    });
    node.entries.into_iter().for_each(|entry| {
        entry.tree.into_iter().for_each(|sub| {
            node_blocks(blocks, sub, nodes);
        });
    });
}

#[allow(clippy::print_stderr, reason = "prints are fine in tests tbh")]
#[tokio::test]
async fn the_builder_reproduces_every_exported_tree_node_for_node() {
    let Some(dir) = export_dir() else {
        eprintln!("skipping: KNOT2_ATPROTO_CAR_EXPORTS isn't set");
        return;
    };
    let exports = cars(&dir);
    assert!(
        !exports.is_empty(),
        "no .car exports under {}",
        dir.display()
    );
    let holding_float_records = futures::stream::iter(exports.iter())
        .then(|path| async move {
            let parsed = parse(&std::fs::read(path).expect("read the export")).await;
            let commit: Commit<String> =
                serde_ipld_dagcbor::from_slice(&parsed.blocks[&parsed.root])
                    .expect("the root block is a signed commit");
            let root = *commit.data();
            let leaves: BTreeMap<String, Cid> = Mst::load(
                Arc::new(MemoryBlockStore::new_from_blocks(parsed.blocks.clone())),
                root,
                None,
            )
            .leaves()
            .await
            .expect("walk the exported tree for its records")
            .into_iter()
            .map(|(key, cid)| (key.to_string(), cid))
            .collect();
            let mut export_nodes = BTreeMap::new();
            node_blocks(&parsed.blocks, root, &mut export_nodes);
            let rebuilt = mst::build(&leaves)
                .await
                .expect("rebuild the tree from pairs alone");
            assert_eq!(
                rebuilt.root,
                root,
                "{}: the rebuilt root must equal the signed commit's data cid",
                path.display()
            );
            assert_eq!(
                rebuilt.nodes,
                export_nodes,
                "{}: every rebuilt node must be byte-identical",
                path.display()
            );
            eprintln!(
                "{}: {} records, {} mst nodes reproduced",
                path.display(),
                leaves.len(),
                export_nodes.len()
            );
            parsed.blocks.iter().for_each(|(cid, bytes)| {
                if let Ok(node) = serde_ipld_dagcbor::from_slice::<NodeData>(bytes) {
                    assert_eq!(
                        &serde_ipld_dagcbor::to_vec(&node).unwrap(),
                        bytes,
                        "{}: {cid} re-encodes byte-identically, canonical key order included",
                        path.display()
                    );
                }
            });
            parsed.blocks.values().any(|bytes| {
                serde_ipld_dagcbor::from_slice::<NodeData>(bytes).is_err() && bytes.contains(&0xfb)
            })
        })
        .collect::<Vec<bool>>()
        .await
        .into_iter()
        .any(|held| held);
    assert!(
        exports.len() >= 4,
        "the four real exports are the ground truth"
    );
    assert!(
        holding_float_records,
        "real exports carry float-holding records, which is why record bytes are stored verbatim"
    );
}

async fn parse(raw: &[u8]) -> ParsedCar {
    jacquard_repo::car::reader::parse_car_bytes(raw)
        .await
        .expect("parse the export")
}
