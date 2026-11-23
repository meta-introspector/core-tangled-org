mod common;

use common::{World, nsid, owner};
use futures::StreamExt;

use knot_record::grant::GrantCollection;
use knot_types::{AccountDid, RecordCollection, RepoDid, RepoName};
use serde::Deserialize;

#[derive(Deserialize)]
struct CommitLine {
    repo: String,
    ops: Vec<OpLine>,
}

#[derive(Deserialize)]
struct OpLine {
    action: String,
    path: String,
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

#[derive(Deserialize)]
struct FrameHeader {
    t: String,
}

fn commit_of(bytes: &[u8]) -> Option<CommitLine> {
    let mut read = bytes;
    let header: FrameHeader = serde_ipld_dagcbor::de::from_reader_once(&mut read).ok()?;
    if header.t != "#commit" {
        return None;
    }
    serde_ipld_dagcbor::from_slice(read).ok()
}

async fn commits(ws: &mut Ws) -> Vec<CommitLine> {
    let mut seen = Vec::new();
    while let Ok(Some(next)) =
        tokio::time::timeout(std::time::Duration::from_secs(5), ws.next()).await
    {
        if let tokio_tungstenite::tungstenite::Message::Binary(bytes) = next.unwrap() {
            seen.extend(commit_of(&bytes));
        }
    }
    seen
}

fn ops(frames: &[CommitLine], repo: &RepoDid) -> Vec<(String, String)> {
    frames
        .iter()
        .filter(|commit| commit.repo == repo.as_str())
        .flat_map(|commit| commit.ops.iter())
        .map(|op| (op.action.clone(), op.path.clone()))
        .collect()
}

async fn records_of(
    world: &World,
    repo: &RepoDid,
    collection: &RecordCollection,
) -> Vec<serde_json::Value> {
    let (status, _headers, body) = common::get(
        world,
        format!(
            "/xrpc/com.atproto.repo.listRecords?repo={}&collection={}",
            common::percent_encode(repo.as_str()),
            collection.as_str()
        )
        .as_str(),
    )
    .await;
    assert_eq!(status, 200, "listRecords serves {collection} on {repo}");
    let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
    parsed["records"].as_array().cloned().unwrap_or_default()
}

async fn offer_member(
    world: &World,
    subject: &AccountDid,
) -> (http::StatusCode, serde_json::Value) {
    common::post_authed(
        world,
        &nsid("com.atproto.repo.createRecord"),
        &owner(),
        common::grant_body(
            &world.state.knot_repo,
            &GrantCollection::Member.records(),
            subject,
            "2026-09-11T00:00:00Z",
        ),
    )
    .await
}

async fn offer_collaborator(
    world: &World,
    repo: &RepoDid,
    subject: &AccountDid,
) -> (http::StatusCode, serde_json::Value) {
    common::post_as(
        world,
        &nsid("com.atproto.repo.createRecord"),
        &owner(),
        &knot_types::ServiceDid::new(repo.as_str()).unwrap(),
        common::grant_body(
            repo,
            &GrantCollection::Collaborator.records(),
            subject,
            "2026-09-11T00:00:00Z",
        ),
    )
    .await
}

async fn revoke_collaborator(
    world: &World,
    repo: &RepoDid,
    subject: &AccountDid,
) -> (http::StatusCode, serde_json::Value) {
    common::post_as(
        world,
        &nsid("com.atproto.repo.deleteRecord"),
        &owner(),
        &knot_types::ServiceDid::new(repo.as_str()).unwrap(),
        common::grant_delete_body(repo, &GrantCollection::Collaborator.records(), subject),
    )
    .await
}

#[tokio::test]
async fn the_offer_is_a_record_the_generic_surface_serves() {
    let world = World::administered();
    let (repo, _bare, _work) = common::empty_repo(&world, &RepoName::new("squid").unwrap());
    let addr = common::serve(&world).await;
    let (mut ws, _response) = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/xrpc/com.atproto.sync.subscribeRepos"
    ))
    .await
    .unwrap();

    let knot_repo = RepoDid::new(world.state.knot_did.as_str()).unwrap();
    let member = AccountDid::new("did:plc:limpet").unwrap();
    let collaborator = AccountDid::new("did:plc:whelk").unwrap();
    let member_collection = GrantCollection::Member.records();
    let collaborator_collection = GrantCollection::Collaborator.records();

    let (status, body) = offer_member(&world, &member).await;
    assert_eq!(status, 200, "createRecord served the member offer: {body}");
    let (status, body) = offer_collaborator(&world, &repo, &collaborator).await;
    assert_eq!(status, 200, "createRecord served the offer: {body}");

    let during = commits(&mut ws).await;
    assert_eq!(
        ops(&during, &knot_repo),
        vec![("create".into(), format!("{member_collection}/{member}"))],
        "the member offer emits 1 commit on the knot account: a create of the member record"
    );
    assert_eq!(
        ops(&during, &repo),
        vec![(
            "create".into(),
            format!("{collaborator_collection}/{collaborator}")
        )],
        "the collaborator offer emits 1 commit on the repository: a create of the record"
    );

    let members = records_of(&world, &knot_repo, &member_collection).await;
    assert_eq!(
        members.len(),
        1,
        "one member record, keyed by the offered member's DID"
    );
    assert_eq!(
        members[0]["uri"].as_str().unwrap(),
        format!("at://{knot_repo}/{member_collection}/{member}")
    );
    assert_eq!(
        members[0]["value"]["$type"].as_str().unwrap(),
        member_collection.as_str()
    );
    assert!(
        members[0]["value"]["createdAt"].as_str().is_some(),
        "the record has the offer's createdAt"
    );

    let (status, _headers, body) = common::get(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={}&collection={}&rkey={}",
            common::percent_encode(knot_repo.as_str()),
            member_collection.as_str(),
            common::percent_encode(member.as_str())
        ),
    )
    .await;
    assert_eq!(status, 200, "getRecord returns the member record");
    let fetched: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        fetched["value"]["$type"].as_str().unwrap(),
        member_collection.as_str(),
        "getRecord finds the record by its DID rkey"
    );

    let (status, _body) = revoke_collaborator(&world, &repo, &collaborator).await;
    assert_eq!(status, 200, "deleteRecord revokes the collaborator");
    assert_eq!(
        ops(&commits(&mut ws).await, &repo),
        vec![(
            "update".into(),
            format!("{collaborator_collection}/{collaborator}")
        )],
        "deleteRecord emits 1 commit on the repository: the collaborator record's tombstone"
    );
    let listed = records_of(&world, &repo, &collaborator_collection).await;
    assert_eq!(
        listed
            .iter()
            .map(|record| record["value"]["$type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["org.tangled.cob.tombstone"],
        "listRecords serves the removed collaborator record as its tombstone"
    );
}
