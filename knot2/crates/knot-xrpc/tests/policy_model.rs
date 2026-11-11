mod common;

use std::collections::BTreeSet;

use http::StatusCode;
use knot_index::Resolved;
use knot_types::{ContributionPolicy, RepoDid, ServiceDid, UnixSeconds, Visibility};
use proptest::prelude::*;
use serde_json::{Value, json};

use common::{World, bearer_headers, get_with_headers, knot_service_did, nsid, owner, post_as};

const MANIFEST: &str = "org.tangled.repo.manifest";
const GET_RECORD: &str = "com.atproto.repo.getRecord";
const NAMES: [&str; 3] = ["anemone", "limpet", "whelk"];

#[derive(Debug, Clone)]
enum Op {
    Create { private: bool },
    Publish(usize, Option<ContributionPolicy>),
    SetPolicy(usize, ContributionPolicy),
    Drift(usize, ContributionPolicy),
    Restart,
}

fn policy() -> impl Strategy<Value = ContributionPolicy> {
    prop_oneof![
        Just(ContributionPolicy::Anyone),
        Just(ContributionPolicy::Members),
        Just(ContributionPolicy::Collaborators),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let repo = 0..NAMES.len();
    prop_oneof![
        any::<bool>().prop_map(|private| Op::Create { private }),
        (repo.clone(), prop::option::of(policy()))
            .prop_map(|(repo, policy)| Op::Publish(repo, policy)),
        (repo.clone(), policy()).prop_map(|(repo, policy)| Op::SetPolicy(repo, policy)),
        (repo, policy()).prop_map(|(repo, policy)| Op::Drift(repo, policy)),
        Just(Op::Restart),
    ]
}

async fn manifest(world: &World, repo: &RepoDid) -> Value {
    let path = format!("/xrpc/{GET_RECORD}?repo={repo}&collection={MANIFEST}&rkey=self");
    let headers = bearer_headers(&nsid(GET_RECORD), &owner(), &knot_service_did());
    let (status, _, body) = get_with_headers(world, &path, headers).await;
    let answer: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(status, StatusCode::OK, "{answer}");
    answer
}

async fn put_manifest(world: &World, repo: &RepoDid, edit: impl FnOnce(&mut Value)) -> StatusCode {
    let current = manifest(world, repo).await;
    let mut record = current["value"].clone();
    edit(&mut record);
    let (status, _) = post_as(
        world,
        &nsid("com.atproto.repo.putRecord"),
        &owner(),
        &ServiceDid::new(repo.as_str()).unwrap(),
        json!({
            "repo": repo,
            "collection": MANIFEST,
            "rkey": "self",
            "swapRecord": current["cid"],
            "record": record,
        }),
    )
    .await;
    status
}

fn row(world: &World, repo: &RepoDid) -> (Visibility, ContributionPolicy) {
    match (
        world.state.index.visibility_of(repo),
        world
            .state
            .index
            .contribution_policy(repo, world.state.contribution_policy),
    ) {
        (Resolved::Ready(Some(visibility)), Resolved::Ready(Some(row))) => {
            (visibility, row.policy())
        }
        other => panic!("{repo} has no settled row: {other:?}"),
    }
}

async fn declared(world: &World, repo: &RepoDid) -> ContributionPolicy {
    match manifest(world, repo).await["value"].get("contributionPolicy") {
        Some(policy) => serde_json::from_value(policy.clone()).unwrap(),
        None => world.state.contribution_policy,
    }
}

async fn drive(ops: Vec<Op>) {
    let mut world = World::unshed();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let mut repos: Vec<RepoDid> = Vec::new();
    let mut drifted = BTreeSet::new();
    for (step, op) in ops.into_iter().enumerate() {
        match op {
            Op::Create { private } => {
                let Some(name) = NAMES.get(repos.len()) else {
                    continue;
                };
                let (status, created) = common::post_authed(
                    &world,
                    &nsid("org.tangled.repo.createRepo"),
                    &owner(),
                    json!({ "name": name, "defaultBranch": "main", "private": private }),
                )
                .await;
                assert_eq!(status, StatusCode::OK, "step {step}: {op:?} {created}");
                let repo = RepoDid::new(created["did"].as_str().unwrap()).unwrap();
                let starts = match private {
                    true => ContributionPolicy::Collaborators,
                    false => world.state.contribution_policy,
                };
                assert_eq!(declared(&world, &repo).await, starts, "step {step}: {op:?}");
                repos.push(repo);
            }
            Op::Publish(index, chosen) => {
                let Some(repo) = repos.get(index) else {
                    continue;
                };
                let was = declared(&world, repo).await;
                let status = put_manifest(&world, repo, |record| {
                    if row(&world, repo).0 == Visibility::Private {
                        record["visibility"] = json!("public");
                    }
                    if let Some(policy) = chosen {
                        record["contributionPolicy"] = json!(policy);
                    }
                })
                .await;
                assert_eq!(status, StatusCode::OK, "step {step}: {op:?}");
                assert_eq!(
                    row(&world, repo).0,
                    Visibility::Public,
                    "step {step}: {op:?}"
                );
                if declared(&world, repo).await != was {
                    drifted.remove(&index);
                }
            }
            Op::SetPolicy(index, policy) => {
                let Some(repo) = repos.get(index) else {
                    continue;
                };
                let (visibility, was) = (row(&world, repo).0, declared(&world, repo).await);
                let status = put_manifest(&world, repo, |record| {
                    record["contributionPolicy"] = json!(policy);
                })
                .await;
                assert_eq!(status, StatusCode::OK, "step {step}: {op:?}");
                assert_eq!(row(&world, repo).0, visibility, "step {step}: {op:?}");
                if policy != was {
                    drifted.remove(&index);
                }
            }
            Op::Drift(index, policy) => {
                let Some(repo) = repos.get(index) else {
                    continue;
                };
                world.set_policy(repo, policy);
                if policy != declared(&world, repo).await {
                    drifted.insert(index);
                }
            }
            Op::Restart => {
                let before: Vec<_> = repos.iter().map(|repo| row(&world, repo)).collect();
                world = world.restarted().await;
                let state = std::sync::Arc::clone(&world.state);
                let failed = tokio::task::spawn_blocking(move || {
                    knot_xrpc::materialize::enable_surfaces(&state)
                })
                .await
                .unwrap();
                assert_eq!(failed, 0, "step {step}: the boot pass failed");
                for (index, (repo, before)) in repos.iter().zip(before).enumerate() {
                    if !drifted.contains(&index) {
                        assert_eq!(
                            row(&world, repo),
                            before,
                            "step {step}: a restart moved {repo}"
                        );
                    }
                }
                drifted.clear();
            }
        }
        for (_, repo) in repos
            .iter()
            .enumerate()
            .filter(|(index, _)| !drifted.contains(index))
        {
            assert_eq!(
                row(&world, repo).1,
                declared(&world, repo).await,
                "step {step}: {op:?} left {repo}'s row behind its manifest"
            );
        }
    }
}

#[test]
fn every_repos_policy_row_follows_its_manifest_across_publishing_and_restarts() {
    let cases = std::env::var("KNOT_POLICY_MODEL_CASES")
        .ok()
        .and_then(|cases| cases.parse().ok())
        .unwrap_or(32);
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases,
        ..ProptestConfig::default()
    });
    runner
        .run(&prop::collection::vec(op(), 1..16), |ops| {
            tokio::runtime::Runtime::new().unwrap().block_on(drive(ops));
            Ok(())
        })
        .unwrap();
}
