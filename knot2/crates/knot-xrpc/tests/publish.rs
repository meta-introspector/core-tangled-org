mod common;

use std::time::Duration;

use futures::StreamExt;
use http::{HeaderMap, StatusCode};
use ipld_core::ipld::Ipld;
use jacquard_repo::commit::Commit;
use jacquard_repo::mst::VerifiedWriteOp;
use knot_storage::{RepoKv, RepoKvKey};
use knot_types::{
    AccountDid, ContributionPolicy, Did, Indexers, RepoDid, ServiceDid, UnixSeconds, Visibility,
};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use common::{
    World, bearer_headers, declared, get_with_headers, knot_service_did, nsid, owner, post_as,
    post_authed, stranger,
};

const MANIFEST: &str = "org.tangled.repo.manifest";
const BLOCKS: &str = "org.tangled.space.indexer.blocks";
const ALLOW: &str = "org.tangled.space.indexer.allow";
const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const LIST_SPACES: &str = "org.tangled.space.listSpaces";
const GET_RECORD: &str = "com.atproto.repo.getRecord";
const PUT_RECORD: &str = "com.atproto.repo.putRecord";

fn world() -> World {
    let bobbin = Did::new_owned(common::bobbin().as_str()).unwrap();
    let defaults = declared(bobbin.as_str(), &[DESCRIBE, LIST_SPACES]);
    let world = World::declaring_administered(Indexers::new(vec![defaults]).unwrap());
    world.publish_service(&bobbin, "#tangled_indexer", "https://bobbin.example");
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    world
}

async fn create_repo(world: &World, name: &str, private: bool) -> RepoDid {
    let (status, created) = post_authed(
        world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        json!({ "name": name, "private": private }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "creating {name}: {created}");
    RepoDid::new(created["did"].as_str().unwrap()).unwrap()
}

async fn record(
    world: &World,
    repo: &RepoDid,
    collection: &str,
    headers: HeaderMap,
) -> (StatusCode, Value) {
    let path = format!("/xrpc/{GET_RECORD}?repo={repo}&collection={collection}&rkey=self");
    let (status, _, body) = get_with_headers(world, &path, headers).await;
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

async fn owners_record(world: &World, repo: &RepoDid, collection: &str) -> (StatusCode, Value) {
    let headers = bearer_headers(&nsid(GET_RECORD), &owner(), &knot_service_did());
    record(world, repo, collection, headers).await
}

async fn put_manifest(
    world: &World,
    actor: &AccountDid,
    repo: &RepoDid,
    edit: impl FnOnce(&mut Value),
) -> (StatusCode, Value) {
    let (status, current) = owners_record(world, repo, MANIFEST).await;
    assert_eq!(status, StatusCode::OK, "{current}");
    let mut manifest = current["value"].clone();
    edit(&mut manifest);
    post_as(
        world,
        &nsid(PUT_RECORD),
        actor,
        &ServiceDid::new(repo.as_str()).unwrap(),
        json!({
            "repo": repo,
            "collection": MANIFEST,
            "rkey": "self",
            "swapRecord": current["cid"],
            "record": manifest,
        }),
    )
    .await
}

fn visibility(world: &World, repo: &RepoDid) -> Visibility {
    match world.state.index.visibility_of(repo) {
        knot_index::Resolved::Ready(Some(visibility)) => visibility,
        other => panic!("{repo} has no settled visibility: {other:?}"),
    }
}

fn policy(world: &World, repo: &RepoDid) -> ContributionPolicy {
    match world.state.index.contribution_policy(repo) {
        knot_index::Resolved::Ready(Some(row)) => row.policy(),
        other => panic!("{repo} has no settled policy: {other:?}"),
    }
}

async fn private_spaces(world: &World) -> Value {
    let headers = bearer_headers(&nsid(LIST_SPACES), &common::bobbin(), &knot_service_did());
    let (status, _, body) = get_with_headers(world, &format!("/xrpc/{LIST_SPACES}"), headers).await;
    let answer: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(status, StatusCode::OK, "{answer}");
    answer["spaces"].clone()
}

struct Frame {
    kind: String,
    did: Option<String>,
    ops: Vec<String>,
    payload: Ipld,
}

fn frame_of(bytes: &[u8]) -> Frame {
    let mut read = bytes;
    let header: Ipld = serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
    let payload: Ipld = serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
    let get = |map: &Ipld, key: &str| match map {
        Ipld::Map(entries) => entries.get(key).cloned(),
        _ => None,
    };
    let text = |map: &Ipld, key: &str| match get(map, key) {
        Some(Ipld::String(value)) => Some(value),
        _ => None,
    };
    let ops = match get(&payload, "ops") {
        Some(Ipld::List(ops)) => ops
            .iter()
            .filter_map(|op| Some(format!("{} {}", text(op, "action")?, text(op, "path")?)))
            .collect(),
        _ => Vec::new(),
    };
    Frame {
        kind: text(&header, "t").unwrap_or_default(),
        did: text(&payload, "did").or_else(|| text(&payload, "repo")),
        ops,
        payload,
    }
}

async fn check_manifest_announcement(payload: Ipld) {
    let Ipld::Map(payload) = payload else {
        panic!("commit payload is not a map");
    };
    let (Ipld::Bytes(blocks), Ipld::Link(prev_data), Ipld::List(ops)) =
        (&payload["blocks"], &payload["prevData"], &payload["ops"])
    else {
        panic!("missing commit proof");
    };
    let [Ipld::Map(op)] = &ops[..] else {
        panic!("the manifest announcement should only touch the manifest");
    };
    let (Ipld::String(path), Ipld::Link(cid), Ipld::Link(prev)) =
        (&op["path"], &op["cid"], &op["prev"])
    else {
        panic!("the manifest op is missing its path or CID");
    };
    assert_eq!(cid, prev);
    let car = knot_record::car_blocks(blocks).unwrap();
    let [root] = car.roots.as_slice() else {
        panic!("the commit frame must carry one CAR root");
    };
    let commit = Commit::<String>::from_cbor(&car.blocks[root]).unwrap();
    assert_eq!(payload["commit"], Ipld::Link(*root));
    assert_eq!(payload["rev"], Ipld::String(commit.rev().to_string()));
    let manifest: Value = serde_ipld_dagcbor::from_slice(&car.blocks[cid]).unwrap();
    assert_eq!(manifest["visibility"], "public");
    let root = knot_record::proof::cold_invert(
        &car.blocks,
        *commit.data(),
        &[VerifiedWriteOp::Update {
            key: path.as_str().into(),
            cid: *cid,
            prev: *prev,
        }],
    )
    .await
    .unwrap();
    assert_eq!(root, *prev_data);
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn subscribe(addr: std::net::SocketAddr, query: &str) -> Ws {
    let (ws, _) = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/xrpc/com.atproto.sync.subscribeRepos{query}"
    ))
    .await
    .unwrap();
    ws
}

// the repo's frames up to the erase of its indexer blocks, which is the last thing publishing does
async fn frames_until_published(ws: &mut Ws, repo: &RepoDid) -> Vec<String> {
    let erased = format!("delete {BLOCKS}/self");
    let mut kinds = Vec::new();
    let changed_manifest = format!("update {MANIFEST}/self");
    let mut saw_birth = false;
    let mut saw_manifest = false;
    loop {
        let next = tokio::time::timeout(Duration::from_secs(10), ws.next())
            .await
            .unwrap_or_else(|_| panic!("the firehose went quiet after {kinds:?}"))
            .expect("the stream stays open")
            .expect("the frame is readable");
        let Message::Binary(bytes) = next else {
            continue;
        };
        let frame = frame_of(&bytes);
        if frame.did.as_deref() != Some(repo.as_str()) {
            continue;
        }
        saw_birth |= frame.kind == "#identity";
        if saw_birth && frame.ops.contains(&changed_manifest) {
            check_manifest_announcement(frame.payload).await;
            saw_manifest = true;
        }
        kinds.push(frame.kind);
        if frame.ops.contains(&erased) {
            assert!(
                saw_manifest,
                "the public stream never announced the changed manifest: {kinds:?}"
            );
            return kinds;
        }
    }
}

#[tokio::test]
async fn a_private_repos_manifest_says_so_and_a_public_ones_says_nothing() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    let open = create_repo(&world, "daisy", false).await;
    let (_, manifest) = owners_record(&world, &hidden, MANIFEST).await;
    assert_eq!(manifest["value"]["visibility"], "private");
    let (_, manifest) = owners_record(&world, &open, MANIFEST).await;
    assert!(manifest["value"].get("visibility").is_none(), "{manifest}");
}

#[tokio::test]
async fn setting_the_manifest_public_publishes_a_private_repo() {
    let world = world();
    let indexer = Did::new_owned(common::bobbin().as_str()).unwrap();
    world.register_notify(&indexer, "bobbin.example").await;
    let hidden = create_repo(&world, "vault", true).await;
    let bobbin = ServiceDid::from(common::bobbin());
    let now = world.state.now();
    world.state.index.refresh_lease(&hidden, &bobbin, now);
    let mut memory = knot_xrpc::notify::SweepMemory::default();
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    let (status, _) = record(&world, &hidden, MANIFEST, HeaderMap::new()).await;
    assert_ne!(status, StatusCode::OK, "a stranger can't read it yet");
    let addr = common::serve(&world).await;
    let mut live = subscribe(addr, "").await;
    let private_of = |world: &World| match world.state.index.private_repos_of(&owner()) {
        knot_index::Resolved::Ready(repos) => repos,
        knot_index::Resolved::Warming => panic!("the private listing is warming"),
    };
    assert_eq!(private_of(&world), std::slice::from_ref(&hidden));
    assert_eq!(private_spaces(&world).await[0]["uri"], hidden.as_str());

    let (status, answer) = put_manifest(&world, &owner(), &hidden, |manifest| {
        manifest["visibility"] = json!("public");
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    assert_eq!(visibility(&world, &hidden), Visibility::Public);
    let (status, manifest) = record(&world, &hidden, MANIFEST, HeaderMap::new()).await;
    assert_eq!(status, StatusCode::OK, "anyone reads it now: {manifest}");
    assert_eq!(manifest["value"]["visibility"], "public");
    let (status, _) = owners_record(&world, &hidden, BLOCKS).await;
    assert_ne!(status, StatusCode::OK, "the indexer blocks are erased");
    let allowed = format!(
        "/xrpc/{GET_RECORD}?repo={hidden}&collection={ALLOW}&rkey={}",
        common::bobbin()
    );
    let headers = bearer_headers(&nsid(GET_RECORD), &owner(), &knot_service_did());
    let (status, _, _) = get_with_headers(&world, &allowed, headers).await;
    assert_ne!(status, StatusCode::OK, "the indexer entries are erased");
    assert_eq!(world.state.index.lease_expiry(&hidden, &bobbin, now), None);
    assert!(
        private_of(&world).is_empty(),
        "it left the owner's private listing"
    );

    assert_eq!(private_spaces(&world).await, json!([]));
    let fence = create_repo(&world, "fence", true).await;
    world.state.index.refresh_lease(&fence, &bobbin, now);
    world.sent();
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    let at = UnixSeconds::new(5_000);
    let rkey = |rkey: &str| knot_types::RecordRkey::new(rkey).unwrap();
    world.publish(
        &hidden,
        &world.layout.repo_path(&hidden).unwrap(),
        &[rkey("after")],
        at,
    );
    world.publish(
        &fence,
        &world.layout.repo_path(&fence).unwrap(),
        &[rkey("fence")],
        at,
    );
    // one dispatcher and one queue per registration deliver earlier notices before `fence`
    let mut heard = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        while !heard
            .iter()
            .any(|sent: &common::Sent| sent.body["space"] == fence.as_str())
        {
            heard.extend(world.sent());
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the fence reaches bobbin");
    let heard: Vec<_> = heard
        .into_iter()
        .map(|sent| (sent.url.path().to_owned(), sent.body))
        .collect();
    assert!(
        !heard
            .iter()
            .any(|(path, _)| path == "/xrpc/org.tangled.knot.notifyLeaseLapsed"),
        "a published repo doesn't lapse, the indexers keep their copy: {heard:?}"
    );
    assert!(
        !heard
            .iter()
            .any(|(_, body)| body["space"] == hidden.as_str()),
        "nothing private goes out once it's public: {heard:?}"
    );

    // one commit per erased indexer record, the default entry and then the blocks
    let birth = [
        "#identity",
        "#account",
        "#sync",
        "#commit",
        "#commit",
        "#commit",
    ];
    assert_eq!(frames_until_published(&mut live, &hidden).await, birth);
    let replayed = frames_until_published(&mut subscribe(addr, "?cursor=0").await, &hidden).await;
    let (private_era, tail) = replayed.split_at(replayed.len() - birth.len());
    assert_eq!(tail, birth, "replay ends with the same birth: {replayed:?}");
    assert!(
        !private_era.is_empty() && private_era.iter().all(|kind| kind == "#commit"),
        "the private history replays as plain commits before it: {replayed:?}"
    );
}

#[tokio::test]
async fn visibility_only_goes_from_private_to_public() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    let open = create_repo(&world, "daisy", false).await;

    let (status, answer) = put_manifest(&world, &owner(), &hidden, |manifest| {
        manifest.as_object_mut().unwrap().remove("visibility");
    })
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert_eq!(visibility(&world, &hidden), Visibility::Private);

    let (status, answer) = put_manifest(&world, &owner(), &open, |manifest| {
        manifest["visibility"] = json!("private");
    })
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert_eq!(visibility(&world, &open), Visibility::Public);

    let (status, answer) = put_manifest(&world, &stranger(), &hidden, |manifest| {
        manifest["visibility"] = json!("public");
    })
    .await;
    assert_ne!(status, StatusCode::OK, "{answer}");
    assert_eq!(visibility(&world, &hidden), Visibility::Private);
}

#[tokio::test]
async fn a_private_repo_starts_collaborators_only_in_its_manifest_and_its_row() {
    let world = world();
    assert_eq!(world.state.contribution_policy, ContributionPolicy::Anyone);
    let hidden = create_repo(&world, "vault", true).await;
    let open = create_repo(&world, "daisy", false).await;

    let (_, manifest) = owners_record(&world, &hidden, MANIFEST).await;
    assert_eq!(manifest["value"]["contributionPolicy"], "collaborators");
    assert_eq!(policy(&world, &hidden), ContributionPolicy::Collaborators);
    let (_, manifest) = owners_record(&world, &open, MANIFEST).await;
    assert_eq!(manifest["value"]["contributionPolicy"], "anyone");
    assert_eq!(policy(&world, &open), ContributionPolicy::Anyone);
}

#[tokio::test]
async fn a_private_repo_takes_a_policy_change_like_a_public_one() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;

    let (status, answer) = put_manifest(&world, &owner(), &hidden, |manifest| {
        manifest["contributionPolicy"] = json!("members");
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(visibility(&world, &hidden), Visibility::Private);
    assert_eq!(policy(&world, &hidden), ContributionPolicy::Members);
}

#[tokio::test]
async fn publishing_and_opening_to_anyone_take_one_edit() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;

    let (status, answer) = put_manifest(&world, &owner(), &hidden, |manifest| {
        manifest["visibility"] = json!("public");
        manifest["contributionPolicy"] = json!("anyone");
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(visibility(&world, &hidden), Visibility::Public);
    assert_eq!(policy(&world, &hidden), ContributionPolicy::Anyone);
}

#[tokio::test]
async fn repeating_a_publish_that_stopped_after_its_policy_write_finishes_it() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    world.set_policy(&hidden, ContributionPolicy::Anyone);

    let (status, answer) = put_manifest(&world, &owner(), &hidden, |manifest| {
        manifest["visibility"] = json!("public");
        manifest["contributionPolicy"] = json!("anyone");
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(visibility(&world, &hidden), Visibility::Public);
    assert_eq!(policy(&world, &hidden), ContributionPolicy::Anyone);
    let (status, manifest) = record(&world, &hidden, MANIFEST, HeaderMap::new()).await;
    assert_eq!(status, StatusCode::OK, "{manifest}");
    assert_eq!(manifest["value"]["visibility"], "public");
    let (status, _) = owners_record(&world, &hidden, BLOCKS).await;
    assert_ne!(status, StatusCode::OK, "the indexer blocks are erased");
}

#[tokio::test]
async fn publishing_a_private_repo_serves_its_prior_record_versions_publicly() {
    let world = world();
    let hidden = create_repo(&world, "vault", true).await;
    let repo_svc = ServiceDid::new(hidden.as_str()).unwrap();
    let (status, created) = post_as(
        &world,
        &nsid("com.atproto.repo.createRecord"),
        &owner(),
        &repo_svc,
        json!({
            "repo": hidden,
            "collection": "org.tangled.track.ticket",
            "record": {
                "$type": "org.tangled.track.ticket",
                "repo": hidden,
                "title": "opened while private",
                "body": "v1",
                "state": "open",
                "createdAt": "2026-09-11T00:00:00Z",
            },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let uri = created["uri"].as_str().unwrap();
    let cid = created["cid"].as_str().unwrap();

    let versions_path = format!(
        "/xrpc/org.tangled.repo.listRecordVersions?uri={}",
        common::percent_encode(uri)
    );
    let (before_status, _, _) = get_with_headers(&world, &versions_path, HeaderMap::new()).await;
    assert_eq!(before_status, StatusCode::NOT_FOUND);

    let (status, answer) = put_manifest(&world, &owner(), &hidden, |manifest| {
        manifest["visibility"] = json!("public");
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    let (after_status, _, body) = get_with_headers(&world, &versions_path, HeaderMap::new()).await;
    assert_eq!(after_status, StatusCode::OK);
    let versions: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(versions["versions"][0]["cid"], cid);
}

async fn create_private_fork(world: &World, source: &RepoDid, name: &str) -> RepoDid {
    world.publish_plc_pds(
        &Did::new_owned(source.as_str()).unwrap(),
        &world.state.knot_service_url,
    );
    let (status, answer) = post_authed(
        world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        json!({
            "name": name,
            "private": true,
            "source": {"$type": "org.tangled.repo.defs#sourceTangled", "did": source},
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    RepoDid::new(answer["did"].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn publishing_a_private_fork_never_exports_its_private_source() {
    let world = world();
    let source = create_repo(&world, "cove", true).await;
    let processed = world.state.imports.processed();
    let fork = create_private_fork(&world, &source, "fork").await;
    let (_, manifest) = owners_record(&world, &fork, MANIFEST).await;
    assert!(manifest["value"].get("source").is_none(), "{manifest}");
    let first = manifest["cid"].as_str().unwrap();
    let no_source = |body: &[u8]| {
        assert!(
            !body
                .windows(source.as_str().len())
                .any(|part| part == source.as_str().as_bytes())
        )
    };
    let export_path = format!("/xrpc/com.atproto.sync.getRepo?did={fork}");
    let auth = bearer_headers(
        &nsid("com.atproto.sync.getRepo"),
        &owner(),
        &knot_service_did(),
    );
    let (status, _, car) = get_with_headers(&world, &export_path, auth).await;
    assert_eq!(status, StatusCode::OK);
    no_source(&car);

    tokio::time::timeout(Duration::from_secs(10), async {
        while world.state.imports.processed() == processed {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the fork import finished");
    assert_eq!(world.layout.open(&fork).unwrap().origin_url(), None);
    let kv = knot_git::SidecarKv::new(world.layout.repo_path(&fork).unwrap());
    let job: Value =
        serde_json::from_slice(&kv.get(RepoKvKey::ImportJob).unwrap().unwrap()).unwrap();
    assert!(
        job.get("source").is_none() && job.get("private_source").is_none(),
        "{job}"
    );

    let addr = common::serve(&world).await;
    let (status, published) = put_manifest(&world, &owner(), &fork, |manifest| {
        manifest["visibility"] = json!("public");
    })
    .await;
    assert_eq!(status, StatusCode::OK, "{published}");

    let (status, manifest) = record(&world, &fork, MANIFEST, HeaderMap::new()).await;
    assert_eq!(status, StatusCode::OK, "{manifest}");
    assert!(manifest["value"].get("source").is_none(), "{manifest}");
    let versions = format!(
        "/xrpc/org.tangled.repo.listRecordVersions?uri={}",
        common::percent_encode(&format!("at://{fork}/{MANIFEST}/self"))
    );
    let (status, _, body) = get_with_headers(&world, &versions, HeaderMap::new()).await;
    assert_eq!(status, StatusCode::OK);
    let versions: Value = serde_json::from_slice(&body).unwrap();
    let versions = versions["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 2);
    let mut cids = Vec::new();
    for version in versions {
        cids.push(format!("cids={}", version["cid"].as_str().unwrap()));
    }
    let (status, _, blocks) = get_with_headers(
        &world,
        &format!(
            "/xrpc/com.atproto.sync.getBlocks?did={fork}&{}",
            cids.join("&")
        ),
        HeaderMap::new(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let blocks = knot_record::car_blocks(&blocks).unwrap();
    assert!(blocks.blocks.keys().any(|cid| cid.to_string() == first));
    for bytes in blocks.blocks.values() {
        no_source(bytes);
    }
    for since in ["", "&since=2222222222222"] {
        let (status, _, car) = get_with_headers(
            &world,
            &format!("/xrpc/com.atproto.sync.getRepo?did={fork}{since}"),
            HeaderMap::new(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        no_source(&car);
    }
    let (status, _, car) = get_with_headers(
        &world,
        &format!("/xrpc/com.atproto.sync.getRecord?did={fork}&collection={MANIFEST}&rkey=self"),
        HeaderMap::new(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    no_source(&car);

    let status_path = format!("/xrpc/org.tangled.repo.getImportStatus?repo={fork}");
    let (status, _, body) = get_with_headers(&world, &status_path, HeaderMap::new()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"status": "present"})
    );

    let mut failed = job;
    failed["state"] = json!("failed");
    failed["source"] = json!(format!(
        "{}/{source}",
        world.state.knot_service_url.as_str().trim_end_matches('/')
    ));
    failed["private_source"] = json!(source);
    failed["error"] = json!(format!("could not read {source}"));
    kv.put(RepoKvKey::ImportJob, &serde_json::to_vec(&failed).unwrap())
        .unwrap();
    let auth = bearer_headers(
        &nsid("org.tangled.repo.getImportStatus"),
        &owner(),
        &knot_service_did(),
    );
    for headers in [HeaderMap::new(), auth] {
        let (status, _, body) = get_with_headers(&world, &status_path, headers).await;
        assert_eq!(status, StatusCode::OK);
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["status"], "failed");
        no_source(&body);
    }

    let mut replay = subscribe(addr, "?cursor=0").await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(Ok(Message::Binary(bytes))) = replay.next().await {
            let frame = frame_of(&bytes);
            if frame.did.as_deref() != Some(fork.as_str()) {
                continue;
            }
            no_source(&bytes);
            if frame.ops.contains(&format!("delete {BLOCKS}/self")) {
                return;
            }
        }
        panic!("published fork never appeared on the replay");
    })
    .await
    .expect("replay reached the end of publication");
}
