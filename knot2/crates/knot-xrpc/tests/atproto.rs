mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use cid::Cid;
use common::{World, fixture_collection, knot_host, nsid, owner, percent_encode, post_authed};
use futures::StreamExt;
use http::{HeaderValue, StatusCode, header};
use jacquard_repo::Mst;
use jacquard_repo::car::parse_car_bytes;
use jacquard_repo::storage::MemoryBlockStore;
use knot_git::Repo;
use knot_types::{DidRkey, RecordRkey, RepoDid, RepoName, UnixSeconds};
use tower::ServiceExt;

const FIVE_SECONDS: Duration = Duration::from_secs(5);

fn knot_repo(world: &World) -> RepoDid {
    RepoDid::new(world.state.knot_did.as_str()).unwrap()
}

async fn get(world: &World, path_and_query: &str) -> (StatusCode, HeaderValue, Vec<u8>) {
    let request = http::Request::builder()
        .method("GET")
        .uri(path_and_query)
        .body(Body::empty())
        .unwrap();
    let response = world.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static(""));
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, content_type, body)
}

async fn get_json(world: &World, path_and_query: &str) -> serde_json::Value {
    let (status, content_type, body) = get(world, path_and_query).await;
    assert_eq!(status, StatusCode::OK, "{path_and_query}");
    assert!(
        content_type
            .to_str()
            .unwrap()
            .starts_with("application/json"),
        "{path_and_query} serves json"
    );
    serde_json::from_slice(&body).unwrap()
}

async fn error_of(world: &World, path_and_query: &str) -> (StatusCode, serde_json::Value) {
    let (status, _content_type, body) = get(world, path_and_query).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{path_and_query}");
    (status, serde_json::from_slice(&body).unwrap())
}

fn published_world() -> World {
    let world = World::new();
    world.publish_meta(
        &[DidRkey::new("did:plc:limpet").unwrap()],
        UnixSeconds::new(1_000),
    );
    world.publish_meta(
        &[
            DidRkey::new("did:plc:limpet").unwrap(),
            DidRkey::new("did:plc:whelk").unwrap(),
        ],
        UnixSeconds::new(1_100),
    );
    world
}

async fn cold_tree(car: &[u8]) -> (Cid, BTreeMap<Cid, bytes::Bytes>) {
    let parsed = parse_car_bytes(car).await.unwrap();
    (parsed.root, parsed.blocks)
}

async fn cold_loaded_tree(car: &[u8]) -> Mst<MemoryBlockStore> {
    let (head, blocks) = cold_tree(car).await;
    let commit = jacquard_repo::commit::Commit::<String>::from_cbor(
        blocks.get(&head).expect("the commit block rides the car"),
    )
    .unwrap();
    Mst::load(
        Arc::new(MemoryBlockStore::new_from_blocks(blocks)),
        *commit.data(),
        None,
    )
}

async fn root_data_of(world: &World) -> Cid {
    let meta = Repo::open(&world.state.meta_path).unwrap();
    knot_record::chain::tip(&meta).unwrap().unwrap().data
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
#[derive(serde::Deserialize)]
struct CommitProbe {
    seq: u64,
    rebase: bool,
    repo: String,
    rev: String,
    ops: Vec<serde::de::IgnoredAny>,
}

#[derive(serde::Deserialize)]
struct SyncProbe {
    seq: u64,
    did: String,
    rev: String,
    #[serde(with = "serde_bytes")]
    blocks: Vec<u8>,
}

fn frame_header(frame: &[u8]) -> (serde_json::Value, &[u8]) {
    let mut read = frame;
    let header: serde_json::Value = serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
    (header, read)
}

fn frame_payload<T: serde::de::DeserializeOwned>(rest: &[u8]) -> T {
    serde_ipld_dagcbor::from_slice(rest).unwrap()
}

async fn next_binary(ws: &mut Ws) -> Vec<u8> {
    let received = tokio::time::timeout(FIVE_SECONDS, ws.next())
        .await
        .expect("a frame arrives within the timeout")
        .expect("the stream stays open")
        .expect("the frame is readable");
    match received {
        tokio_tungstenite::tungstenite::Message::Binary(bytes) => bytes.to_vec(),
        other => panic!("the frame is binary, not {other:?}"),
    }
}

async fn drain_binaries(ws: &mut Ws) -> Vec<Vec<u8>> {
    let mut seen = Vec::new();
    while let Ok(Some(Ok(frame))) = tokio::time::timeout(FIVE_SECONDS, ws.next()).await {
        if let tokio_tungstenite::tungstenite::Message::Binary(bytes) = frame {
            seen.push(bytes.to_vec());
        }
    }
    seen
}

#[tokio::test]
async fn an_unmodified_cold_client_verifies_a_record_off_the_proof_car() {
    let world = published_world();
    let knot = knot_repo(&world);
    let collection = fixture_collection();
    let key = format!("{collection}/did:plc:limpet");
    let (status, content_type, body) = get(
        &world,
        &format!(
            "/xrpc/com.atproto.sync.getRecord?did={knot}&collection={collection}&rkey=did%3Aplc%3Alimpet"
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type, "application/vnd.ipld.car");
    let latest = get_json(
        &world,
        &format!("/xrpc/com.atproto.sync.getLatestCommit?did={knot}"),
    )
    .await;
    let head: Cid = latest["cid"].as_str().unwrap().parse().unwrap();
    let (root, blocks) = cold_tree(&body).await;
    assert_eq!(root, head, "the car roots at the signed commit");
    let commit = jacquard_repo::commit::Commit::<String>::from_cbor(
        blocks.get(&head).expect("the commit block rides the car"),
    )
    .unwrap();
    assert_eq!(
        commit.data(),
        &root_data_of(&world).await,
        "the commit's data cid names the tree the car proves"
    );
    let found = cold_loaded_tree(&body)
        .await
        .get(&key)
        .await
        .unwrap()
        .expect("the record is present");
    let record: serde_json::Value =
        serde_ipld_dagcbor::from_slice(blocks.get(&found).unwrap()).unwrap();
    assert_eq!(record["createdAt"], "1970-01-01T00:18:20Z");
    assert_eq!(record["x-tngl-editor"], owner().as_str());
    assert_eq!(
        record["$type"],
        collection.as_str(),
        "the stored bytes carry their own $type, so a cold car reader can type the record"
    );

    let (_status, _type, absent) = get(
        &world,
        &format!(
            "/xrpc/com.atproto.sync.getRecord?did={knot}&collection={collection}&rkey=did%3Aplc%3Aabsent"
        ),
    )
    .await;
    assert!(
        cold_loaded_tree(&absent)
            .await
            .get(&format!("{collection}/did:plc:absent"))
            .await
            .unwrap()
            .is_none(),
        "non-inclusion is a proof, not an error"
    );
    let (_, error) = error_of(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={knot}&collection={collection}&rkey=did%3Aplc%3Aabsent"
        ),
    )
    .await;
    assert_eq!(error["error"], "RecordNotFound");

    let described = get_json(
        &world,
        &format!("/xrpc/com.atproto.repo.describeRepo?repo={knot}"),
    )
    .await;
    assert_eq!(
        described["handle"],
        knot_host().as_str(),
        "the knot's own handle is its hostname"
    );
    assert!(
        described["didDoc"].is_object(),
        "the knot's own repo carries a did doc"
    );
    assert_eq!(described["collections"], serde_json::json!([&collection]));

    let (other_repo, _bare, _kept) = common::empty_repo(&world, &RepoName::new("squid").unwrap());
    let described_other = get_json(
        &world,
        &format!("/xrpc/com.atproto.repo.describeRepo?repo={other_repo}"),
    )
    .await;
    assert_eq!(
        described_other["didDoc"],
        serde_json::json!({}),
        "a non-knot repo still sends the required field, empty for now"
    );

    let described = get_json(&world, "/xrpc/com.atproto.server.describeServer").await;
    assert_eq!(described["did"], knot.as_str());
    let resolved = get_json(
        &world,
        &format!(
            "/xrpc/com.atproto.identity.resolveHandle?handle={}",
            knot_host()
        ),
    )
    .await;
    assert_eq!(resolved["did"], knot.as_str());
    let (_, error) = error_of(
        &world,
        "/xrpc/com.atproto.identity.resolveHandle?handle=stranger.example",
    )
    .await;
    assert_eq!(error["error"], "HandleNotFound");
}

#[tokio::test]
async fn get_repo_serves_the_whole_tree_and_get_blocks_serves_named_cids() {
    let world = published_world();
    let knot = knot_repo(&world);
    let latest = get_json(
        &world,
        &format!("/xrpc/com.atproto.sync.getLatestCommit?did={knot}"),
    )
    .await;
    let head: Cid = latest["cid"].as_str().unwrap().parse().unwrap();

    let (status, _content_type, body) = get(
        &world,
        &format!("/xrpc/com.atproto.sync.getRepo?did={knot}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (root, _blocks) = cold_tree(&body).await;
    assert_eq!(root, head);
    assert_eq!(
        cold_loaded_tree(&body).await.leaves().await.unwrap().len(),
        2,
        "the whole grant list exports"
    );
    for wanted in [head, "bafkqaaa".parse::<Cid>().unwrap()] {
        let (status, _content_type, body) = get(
            &world,
            &format!("/xrpc/com.atproto.sync.getBlocks?did={knot}&cids={wanted}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (root, blocks) = cold_tree(&body).await;
        assert_eq!(root, head, "the car still roots at the commit");
        assert_eq!(
            blocks.contains_key(&wanted),
            wanted == head,
            "a named block is served and a cid too short to shard reads as absent, not a panic"
        );
    }
}

#[tokio::test]
async fn a_removal_takes_the_record_off_the_surface() {
    let world = published_world();
    let knot = knot_repo(&world);
    let collection = fixture_collection();
    world.publish_meta(
        &[DidRkey::new("did:plc:whelk").unwrap()],
        UnixSeconds::new(1_200),
    );
    let listed = get_json(
        &world,
        &format!("/xrpc/com.atproto.repo.listRecords?repo={knot}&collection={collection}"),
    )
    .await;
    assert_eq!(
        listed["records"][0]["uri"],
        format!("at://{knot}/{collection}/did:plc:whelk"),
        "the record the sync left out is gone, and whelk is the only row left"
    );
}

#[tokio::test]
async fn hosted_repositories_read_over_com_atproto_until_a_chain_exists() {
    let world = World::new();
    let collection = fixture_collection();
    let (repo, bare, _kept) = common::empty_repo(&world, &RepoName::new("squid").unwrap());
    world.publish(
        &repo,
        std::path::Path::new(&bare),
        &[RecordRkey::new("did:plc:limpet").unwrap()],
        UnixSeconds::new(1_000),
    );
    let listed = get_json(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.listRecords?repo={}&collection={collection}",
            percent_encode(repo.as_str())
        ),
    )
    .await;
    assert_eq!(
        listed["records"][0]["uri"],
        format!("at://{}/{collection}/did:plc:limpet", repo.as_str()),
        "a repo with a chain lists its own records"
    );
    let repos = get_json(&world, "/xrpc/com.atproto.sync.listRepos").await;
    assert!(
        repos["repos"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["did"] == repo.as_str()),
        "a repo with a chain is listed"
    );

    let (lonely, _name, _kept) = common::empty_repo(&world, &RepoName::new("lonely").unwrap());
    let did = percent_encode(lonely.as_str());
    let (_, error) = error_of(
        &world,
        &format!("/xrpc/com.atproto.sync.getLatestCommit?did={did}"),
    )
    .await;
    assert_eq!(error["error"], "RepoNotFound");
    let repos = get_json(&world, "/xrpc/com.atproto.sync.listRepos").await;
    assert!(
        !repos["repos"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["did"] == lonely.as_str()),
        "a registered repo with no chain has no head to name"
    );
    let described = get_json(
        &world,
        &format!("/xrpc/com.atproto.sync.getRepoStatus?did={did}"),
    )
    .await;
    assert_eq!(described["active"], true);
    assert!(
        described.get("rev").is_none(),
        "a repo with no chain carries no rev rather than a null one"
    );
}

#[tokio::test]
async fn an_evicted_cursor_answers_an_out_of_cursor_info_frame() {
    let world = published_world();
    let knot = knot_repo(&world);
    let addr = common::serve(&world).await;
    let (mut ws, _response) = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/xrpc/com.atproto.sync.subscribeRepos?cursor=0"
    ))
    .await
    .unwrap();
    let first = next_binary(&mut ws).await;
    let (header, rest) = frame_header(&first);
    let payload: CommitProbe = frame_payload(rest);
    assert_eq!(header["op"], 1);
    assert_eq!(
        header["t"], "#commit",
        "a zero cursor against a window that lost nothing replays without an info frame"
    );
    assert_eq!(payload.repo, knot.as_str());
    assert!(!payload.rebase);
    assert!(payload.seq > 0);
    let second = next_binary(&mut ws).await;
    let (header, _rest) = frame_header(&second);
    assert_eq!(header["t"], "#commit", "both records reach the stream");

    let mut rkeys = vec![
        DidRkey::new("did:plc:limpet").unwrap(),
        DidRkey::new("did:plc:whelk").unwrap(),
    ];
    (0..10).for_each(|n| {
        rkeys.push(DidRkey::new(format!("did:plc:subject{n}")).unwrap());
        world.publish_meta(&rkeys, UnixSeconds::new(2_000 + n));
    });
    let (mut ws, _response) = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/xrpc/com.atproto.sync.subscribeRepos?cursor=0"
    ))
    .await
    .unwrap();
    let notified = next_binary(&mut ws).await;
    let (header, rest) = frame_header(&notified);
    assert_eq!(header["t"], "#info");
    let info: serde_json::Value = frame_payload(rest);
    assert_eq!(info["name"], "AgedNonCommitCursor");
    let seqs = drain_binaries(&mut ws)
        .await
        .iter()
        .map(|bytes| frame_payload::<CommitProbe>(frame_header(bytes).1).seq)
        .collect::<Vec<_>>();
    assert_eq!(
        seqs.len(),
        12,
        "every commit the ring evicted still replays off the chains"
    );
    assert!(
        seqs.windows(2).all(|pair| pair[0] < pair[1]),
        "the replay arrives in seq order"
    );
}

#[tokio::test]
async fn account_creation_announces_identity_account_and_an_empty_commit() {
    let world = World::administered();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let addr = common::serve(&world).await;
    let (mut ws, _response) = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/xrpc/com.atproto.sync.subscribeRepos"
    ))
    .await
    .unwrap();
    let (status, body) = post_authed(
        &world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        serde_json::json!({ "name": "limpet" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create failed: {body}");
    let repo_did = body["did"].as_str().unwrap().to_owned();
    let identity = next_binary(&mut ws).await;
    let (header, rest) = frame_header(&identity);
    assert_eq!(header["t"], "#identity");
    let payload: serde_json::Value = frame_payload(rest);
    assert_eq!(payload["did"], repo_did);
    let identity_seq = payload["seq"].as_u64().unwrap();

    let account = next_binary(&mut ws).await;
    let (header, rest) = frame_header(&account);
    assert_eq!(header["t"], "#account");
    let payload: serde_json::Value = frame_payload(rest);
    assert_eq!(payload["did"], repo_did);
    assert_eq!(payload["active"], true);
    let account_seq = payload["seq"].as_u64().unwrap();

    let commit = next_binary(&mut ws).await;
    let (header, rest) = frame_header(&commit);
    assert_eq!(header["t"], "#commit");
    let payload: CommitProbe = frame_payload(rest);
    assert_eq!(payload.repo, repo_did);
    assert_eq!(
        payload.ops.len(),
        0,
        "a fresh account's first commit is empty"
    );
    assert!(
        identity_seq < account_seq && account_seq < payload.seq,
        "creation goes identity, account, commit"
    );
    let mut last_seq = payload.seq;
    let mut last_rev = payload.rev;
    loop {
        let frame = next_binary(&mut ws).await;
        let (header, rest) = frame_header(&frame);
        match header["t"].as_str() {
            Some("#commit") => {
                let payload: CommitProbe = frame_payload(rest);
                assert_eq!(payload.repo, repo_did);
                assert!(
                    last_seq < payload.seq,
                    "creation's commits stay in seq order"
                );
                last_seq = payload.seq;
                last_rev = payload.rev;
            }
            Some("#sync") => {
                let payload: SyncProbe = frame_payload(rest);
                assert!(
                    last_seq < payload.seq,
                    "the sync assertion follows the commit it names"
                );
                assert_eq!(payload.did, repo_did);
                assert_eq!(
                    payload.rev, last_rev,
                    "the sync frame asserts the last commit creation announced"
                );
                assert!(
                    !payload.blocks.is_empty(),
                    "the sync frame carries that commit in its CAR"
                );
                break;
            }
            other => panic!("creation announced an unexpected frame: {other:?}"),
        }
    }

    let (status, body) = post_authed(
        &world,
        &nsid("org.tangled.repo.deleteRepo"),
        &owner(),
        serde_json::json!({ "repo": repo_did, "force": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "delete failed: {body}");
    let closed = drain_binaries(&mut ws)
        .await
        .iter()
        .filter(|bytes| frame_header(bytes).0["t"] == "#account")
        .map(|bytes| frame_payload::<serde_json::Value>(frame_header(bytes).1))
        .next_back()
        .expect("an account frame closed the lifecycle");
    assert_eq!(closed["did"], repo_did);
    assert_eq!(closed["active"], false);
    assert_eq!(closed["status"], "deleted");
}
#[tokio::test]
async fn subscribers_behind_a_proxy_are_counted_by_their_own_address() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let world = World::behind_proxy();
    let addr = common::serve(&world).await;
    let subscribe = |client: &str| {
        let mut request = format!("ws://{addr}/xrpc/com.atproto.sync.subscribeRepos")
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("x-forwarded-for", HeaderValue::from_str(client).unwrap());
        tokio_tungstenite::connect_async(request)
    };

    // the test world admits 4 subscribers per address
    let mut held = Vec::new();
    for client in 1..=5 {
        held.push(subscribe(&format!("198.51.100.{client}")).await.unwrap());
    }
    for _ in 0..4 {
        held.push(subscribe("198.51.100.200").await.unwrap());
    }
    let refused = match subscribe("198.51.100.200").await.unwrap_err() {
        tokio_tungstenite::tungstenite::Error::Http(response) => response,
        other => panic!("the handshake answers http, not {other:?}"),
    };
    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn a_non_integer_cursor_is_rejected_in_the_xrpc_error_shape() {
    let addr = common::serve(&published_world()).await;
    let error = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/xrpc/com.atproto.sync.subscribeRepos?cursor=soon"
    ))
    .await
    .unwrap_err();
    let response = match error {
        tokio_tungstenite::tungstenite::Error::Http(response) => response,
        other => panic!("the handshake answers http, not {other:?}"),
    };
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = response.into_body().unwrap_or_default();
    let error: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(error["error"], "InvalidRequest");
    assert_eq!(error["message"], "cursor must be an integer");
}

#[tokio::test]
async fn a_future_cursor_answers_an_error_frame_and_a_try_again_close() {
    let addr = common::serve(&published_world()).await;
    let (mut ws, _response) = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/xrpc/com.atproto.sync.subscribeRepos?cursor=9000000000000000000"
    ))
    .await
    .unwrap();
    let refused = next_binary(&mut ws).await;
    let (header, rest) = frame_header(&refused);
    let refusal: serde_json::Value = frame_payload(rest);
    assert_eq!(header["op"], -1);
    assert!(
        header.get("t").is_none(),
        "an error frame carries no type field"
    );
    assert_eq!(refusal["error"], "FutureCursor");
    let closed = tokio::time::timeout(FIVE_SECONDS, ws.next())
        .await
        .expect("the close arrives within the timeout")
        .expect("the stream ends")
        .expect("the close is readable");
    match closed {
        tokio_tungstenite::tungstenite::Message::Close(Some(frame)) => assert_eq!(
            u16::from(frame.code),
            1013,
            "the client is told to try again later"
        ),
        other => panic!("the stream closes with a code, not {other:?}"),
    }
}

async fn refusal(world: &World, query: String) {
    let (_, error) = error_of(world, &query).await;
    assert_eq!(error["error"], "InvalidRequest", "{query}");
}

#[tokio::test]
async fn malformed_collections_rkeys_and_cid_lists_answer_invalid_request() {
    let world = published_world();
    let knot = knot_repo(&world);
    let collection = fixture_collection();
    [
        format!(
            "/xrpc/com.atproto.sync.getRecord?did={knot}&collection=not%20an%20nsid&rkey=did%3Aplc%3Alimpet"
        ),
        format!(
            "/xrpc/com.atproto.sync.getRecord?did={knot}&collection={collection}&rkey=has%20spaces"
        ),
        format!(
            "/xrpc/com.atproto.repo.getRecord?repo={knot}&collection=all+wrong&rkey=did%3Aplc%3Alimpet"
        ),
        format!("/xrpc/com.atproto.repo.listRecords?repo={knot}&collection=also+wrong"),
        format!(
            "/xrpc/com.atproto.sync.getBlocks?did={knot}&{}",
            (0..1001).map(|n| format!("cids=bafkqaa{n}")).collect::<Vec<_>>().join("&")
        ),
    ]
    .into_iter()
    .for_each(|query| futures::executor::block_on(refusal(&world, query)));
}

#[tokio::test]
async fn a_deleted_repo_did_stays_refused_after_a_restart() {
    use knot_types::Visibility;
    use serde_json::json;

    let world = World::administered();
    let repos = [
        world.fixture_repo("open", Visibility::Public),
        world.fixture_repo("hidden", Visibility::Private),
    ];
    for did in &repos {
        let (status, body) = post_authed(
            &world,
            &nsid("org.tangled.repo.deleteRepo"),
            &owner(),
            json!({ "repo": did, "force": true }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    let world = world.restarted().await;
    for did in &repos {
        let (status, body) = post_authed(
            &world,
            &nsid("org.tangled.repo.reserveKey"),
            &owner(),
            json!({ "repo": did }),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{did}: {body}");
        assert!(
            body["message"].as_str().unwrap().contains("deleted"),
            "{body}"
        );
    }
}
