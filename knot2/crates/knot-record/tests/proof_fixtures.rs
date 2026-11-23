#![allow(
    clippy::print_stderr,
    reason = "tests are allowed to print to stderror"
)]
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use cid::Cid;
use futures::StreamExt;
use jacquard_repo::mst::VerifiedWriteOp;
use serde_json::Value;

use knot_record::mst;
use knot_record::proof;

const MAX_OVER_EMISSION_FACTOR: usize = 2;

fn interop_dir() -> PathBuf {
    std::env::var("KNOT_ATPROTO_INTEROP_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../third_party/atproto-interop-tests")
        })
}

fn fixtures_available() -> bool {
    std::env::var_os("KNOT_ATPROTO_INTEROP_DIR").is_some()
        || interop_dir()
            .join("firehose/commit-proof-fixtures.json")
            .is_file()
}

fn fixtures() -> Vec<Value> {
    let path = interop_dir().join("firehose/commit-proof-fixtures.json");
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&raw).expect("commit proof fixtures parse as json")
}

fn strings(vector: &Value, field: &str) -> Vec<String> {
    vector[field]
        .as_array()
        .expect("field holds an array")
        .iter()
        .map(|value| value.as_str().expect("entries are strings").to_owned())
        .collect()
}

fn cid(text: &str) -> Cid {
    text.parse().expect("fixture cids parse")
}

fn pairs(keys: &[String], leaf: Cid) -> BTreeMap<String, Cid> {
    keys.iter().map(|key| (key.clone(), leaf)).collect()
}

fn ops(vector: &Value, leaf: Cid) -> Vec<VerifiedWriteOp> {
    strings(vector, "adds")
        .into_iter()
        .map(|key| VerifiedWriteOp::Create {
            key: key.into(),
            cid: leaf,
        })
        .chain(
            strings(vector, "dels")
                .into_iter()
                .map(|key| VerifiedWriteOp::Delete {
                    key: key.into(),
                    prev: leaf,
                }),
        )
        .collect()
}

#[tokio::test]
async fn the_covering_set_is_a_superset_that_inverts_cold_with_a_bounded_size() {
    if !fixtures_available() {
        eprintln!("skipping covering-set fixture proof: atproto interop fixtures unavailable");
        return;
    }
    futures::stream::iter(fixtures().iter())
        .for_each(|vector| async {
            let comment = vector["comment"].as_str().unwrap();
            let leaf = cid(vector["leafValue"].as_str().unwrap());
            let keys = strings(vector, "keys");
            assert_eq!(
                mst::build(&pairs(&keys, leaf))
                    .await
                    .unwrap()
                    .root
                    .to_string(),
                vector["rootBeforeCommit"].as_str().unwrap(),
                "{comment}: the builder must reproduce rootBeforeCommit from the pairs alone"
            );
            let before = mst::tree_of(&pairs(&keys, leaf)).await.unwrap();
            let after = mst::apply(&before, &ops(vector, leaf)).await.unwrap();
            let root = mst::root(&after.tree).await.unwrap();
            assert_eq!(
                root.to_string(),
                vector["rootAfterCommit"].as_str().unwrap(),
                "{comment}: applying the vector's ops must reach rootAfterCommit"
            );
            let covering = proof::covering_blocks(&before, &after.tree, &after.diff)
                .await
                .unwrap();
            let expected: BTreeSet<Cid> = strings(vector, "blocksInProof")
                .iter()
                .map(|text| cid(text))
                .collect();
            expected.iter().for_each(|cid| {
                assert!(
                    covering.contains_key(cid),
                    "{comment}: the covering set must contain {cid}"
                );
            });
            assert!(
                covering.len() <= expected.len() * MAX_OVER_EMISSION_FACTOR,
                "{comment}: emitted {} blocks over the expected {}, and over-emission can't grow \
                 unwatched",
                covering.len(),
                expected.len(),
            );
            assert_eq!(
                proof::cold_invert(&covering, root, &ops(vector, leaf))
                    .await
                    .unwrap()
                    .to_string(),
                vector["rootBeforeCommit"].as_str().unwrap(),
                "{comment}: a consumer given only the emitted blocks recovers prevData"
            );
        })
        .await;
}

#[tokio::test]
async fn mst_diff_alone_under_emits_on_neighbor_two_layers_down() {
    if !fixtures_available() {
        eprintln!("skipping mst diff under-emission proof: atproto interop fixtures unavailable");
        return;
    }
    let all = fixtures();
    let vector = all
        .iter()
        .find(|vector| {
            vector["comment"].as_str() == Some("add on edge with neighbor two layers down")
        })
        .expect("the named fixture is vendored");
    let leaf = cid(vector["leafValue"].as_str().unwrap());
    let after = mst::apply(
        &mst::tree_of(&pairs(&strings(vector, "keys"), leaf))
            .await
            .unwrap(),
        &ops(vector, leaf),
    )
    .await
    .unwrap();
    assert!(
        after.diff.new_mst_blocks.len() < strings(vector, "blocksInProof").len(),
        "mst diff blocks alone under-emit on this vector, which is why the union exists"
    );
}
