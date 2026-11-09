mod common;

use std::time::Duration;

use futures::StreamExt;
use http::{HeaderMap, StatusCode};
use ipld_core::ipld::Ipld;
use knot_types::{AccountDid, Did, Indexers, RepoDid, ServiceDid, UnixSeconds, Visibility};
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
const GET_RECORD: &str = "com.atproto.repo.getRecord";
const PUT_RECORD: &str = "com.atproto.repo.putRecord";

fn world() -> World {
    let bobbin = Did::new_owned(common::bobbin().as_str()).unwrap();
    let defaults = declared(bobbin.as_str(), &[DESCRIBE]);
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

async fn heard(world: &World, path: &str, repo: &RepoDid) -> Vec<common::Sent> {
    let matching = |world: &World| -> Vec<common::Sent> {
        world
            .sent()
            .into_iter()
            .filter(|sent| sent.url.path() == path && sent.body.to_string().contains(repo.as_str()))
            .collect()
    };
    let mut heard = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        while heard.is_empty() {
            heard.extend(matching(world));
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("nothing was sent to {path} about {repo}"));
    heard
}

struct Frame {
    kind: String,
    did: Option<String>,
    ops: Vec<String>,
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
    }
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
        kinds.push(frame.kind);
        if frame.ops.contains(&erased) {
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

    let writes = heard(&world, "/xrpc/org.tangled.space.notifyWrite", &hidden).await;
    assert!(
        writes
            .iter()
            .any(|sent| sent.body.to_string().contains(MANIFEST)),
        "bobbin heard the manifest edit as a private write: {:?}",
        writes.iter().map(|sent| &sent.body).collect::<Vec<_>>()
    );
    knot_xrpc::notify::sweep(&world.state, &mut memory).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !world
            .sent()
            .iter()
            .any(|sent| sent.url.path() == "/xrpc/org.tangled.knot.notifyLeaseLapsed"),
        "a published repo doesn't lapse, the indexers keep their copy"
    );

    // one commit per erased indexer record, the default entry and then the blocks
    let birth = ["#identity", "#account", "#sync", "#commit", "#commit"];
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
