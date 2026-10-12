mod common;

use common::{World, nsid, owner};
use futures::StreamExt;

use knot_record::grant::GrantCollection;
use knot_types::{AccountDid, RecordCollection, RepoDid, RepoName};
use serde::Deserialize;
use serde_json::json;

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

    let (status, body) = common::post_authed(
        &world,
        &nsid("sh.tangled.knot.addMember"),
        &owner(),
        json!({ "subject": &member }),
    )
    .await;
    assert_eq!(status, 200, "addMember served the offer: {body}");
    let (status, body) = common::post_authed(
        &world,
        &nsid("sh.tangled.repo.addCollaborator"),
        &owner(),
        json!({ "repo": &repo, "subject": &collaborator }),
    )
    .await;
    assert_eq!(status, 200, "addCollaborator served the offer: {body}");

    let during = commits(&mut ws).await;
    assert_eq!(
        ops(&during, &knot_repo),
        vec![("create".into(), format!("{member_collection}/{member}"))],
        "addMember emits one commit on the knot account: a create of the member record"
    );
    assert_eq!(
        ops(&during, &repo),
        vec![(
            "create".into(),
            format!("{collaborator_collection}/{collaborator}")
        )],
        "addCollaborator emits one commit on the repository: a create of the collaborator record"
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

    let (status, _body) = common::post_authed(
        &world,
        &nsid("sh.tangled.repo.removeCollaborator"),
        &owner(),
        json!({ "repo": &repo, "subject": &collaborator }),
    )
    .await;
    assert_eq!(status, 200, "removeCollaborator succeeds");
    assert_eq!(
        ops(&commits(&mut ws).await, &repo),
        vec![(
            "delete".into(),
            format!("{collaborator_collection}/{collaborator}")
        )],
        "removeCollaborator emits one commit on the repository: a delete of the collaborator record"
    );
    assert_eq!(
        records_of(&world, &repo, &collaborator_collection)
            .await
            .len(),
        0,
        "listRecords returns zero collaborator records after the removal"
    );
}
