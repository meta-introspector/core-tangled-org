#![cfg(feature = "events")]

use std::time::Duration;

use futures::SinkExt as _;
use futures::StreamExt as _;
use futures::TryStreamExt as _;
use serde_json::json;
use tangled::Events as _;
use tangled::events;
use tokio::sync::oneshot;
use tokio::time::timeout;
use tokio_tungstenite::accept_hdr_async;

const DID: &str = "did:plc:repo";
const CID: &str = "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm";
const DATE: &str = "2026-11-01T10:00:00.000Z";
const TICKET: &str = "at://did:plc:repo/org.tangled.track.ticket/1";

fn repo() -> tangled::models::Repo {
    tangled::models::Repo {
        did: tangled::Did::new_owned(DID).unwrap(),
        owner: None,
        name: "repo".into(),
        uri: tangled::AtUri::new_owned(format!("at://{DID}/org.tangled.repo.manifest/self"))
            .unwrap(),
        cid: None,
        knot: None,
        spindle: None,
        description: None,
        manifest: serde_json::Value::Null,
    }
}

fn ticket() -> tangled::models::Ticket {
    serde_json::from_value(json!({
        "uri": TICKET,
        "cid": CID,
        "author": {"did": "did:plc:owner", "handle": "owner.test"},
        "state": "open",
        "value": {
            "$type": "org.tangled.track.ticket",
            "title": {"$type": "org.tangled.markup.markdown#inline", "text": "ticket"},
            "state": "open",
            "createdAt": DATE
        }
    }))
    .unwrap()
}

fn event(
    collection: tangled::events::Collection,
    rkey: &str,
    time: i64,
    record: Option<serde_json::Value>,
) -> serde_json::Value {
    let mut commit = json!({
        "rev": "3lbj3vcz4g22a",
        "operation": if record.is_some() {"create"} else {"delete"},
        "collection": collection.nsid(),
        "rkey": rkey
    });
    if let Some(record) = record {
        commit["record"] = record;
        commit["cid"] = json!(CID);
    }
    json!({"did": DID, "time_us": time, "kind": "commit", "commit": commit})
}

fn comment(subject: &str) -> serde_json::Value {
    json!({
        "$type": tangled::events::Collection::Comment.nsid(),
        "subject": {"$type": "com.atproto.repo.strongRef", "uri": subject, "cid": CID},
        "body": {"$type": "org.tangled.markup.markdown", "text": "hello"},
        "createdAt": DATE
    })
}

fn reaction(subject: &str) -> serde_json::Value {
    json!({
        "$type": tangled::events::Collection::Reaction.nsid(),
        "subject": {"uri": subject, "cid": CID},
        "reaction": "🎉",
        "createdAt": DATE
    })
}

async fn server() -> (tokio::net::TcpListener, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("ws://{}", listener.local_addr().unwrap());
    (listener, endpoint)
}

#[allow(clippy::result_large_err)]
async fn accept(
    listener: &tokio::net::TcpListener,
) -> (
    tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    url::Url,
) {
    let (socket, _) = listener.accept().await.unwrap();
    let mut uri = None;
    let stream = accept_hdr_async(socket, |request: &http::Request<()>, response| {
        uri = Some(url::Url::parse(&format!("ws://localhost{}", request.uri())).unwrap());
        Ok(response)
    })
    .await
    .unwrap();
    (stream, uri.unwrap())
}

async fn send(
    socket: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    event: serde_json::Value,
) {
    socket
        .send(tokio_tungstenite::tungstenite::Message::Text(
            event.to_string().into(),
        ))
        .await
        .unwrap();
}

async fn collect(builder: events::Events) -> Vec<tangled::events::JetstreamMessage> {
    timeout(Duration::from_secs(5), async {
        builder
            .reconnect(false)
            .subscribe()
            .await
            .unwrap()
            .try_collect::<Vec<_>>()
            .await
            .unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn repo_stream_preserves_records_and_operations_and_filters_dids() {
    let (listener, endpoint) = server().await;
    let mut update = event(
        tangled::events::Collection::Ticket,
        "1",
        10,
        Some(json!({
            "$type": tangled::events::Collection::Ticket.nsid(),
            "title": {"$type": "org.tangled.markup.markdown#inline", "text": "updated"},
            "state": "closed",
            "labels": {"values": [{"val": "test"}]},
            "createdAt": DATE
        })),
    );
    update["commit"]["operation"] = json!("update");
    let expected = update.clone();
    let task = tokio::spawn(async move {
        let (mut socket, uri) = accept(&listener).await;
        assert_eq!(uri.path(), "/subscribe");
        let query: Vec<_> = uri.query_pairs().collect();
        assert_eq!(query.iter().filter(|(k, _)| k == "wantedDids").count(), 1);
        assert!(query.iter().any(|(k, v)| k == "wantedDids" && v == DID));
        assert_eq!(
            query
                .iter()
                .filter(|(k, _)| k == "wantedCollections")
                .count(),
            6
        );
        let mut unrelated = update.clone();
        unrelated["did"] = json!("did:plc:unrelated");
        send(&mut socket, unrelated).await;
        send(&mut socket, update).await;
        for collection in tangled::events::Collection::ALL
            .into_iter()
            .filter(|c| *c != tangled::events::Collection::Ticket)
        {
            send(
                &mut socket,
                event(
                    collection,
                    "self",
                    11,
                    Some(json!({"$type": collection.nsid()})),
                ),
            )
            .await;
        }
        send(
            &mut socket,
            event(tangled::events::Collection::Ticket, "1", 12, None),
        )
        .await;
        socket.close(None).await.unwrap();
    });
    let received = collect(repo().events().endpoint(&endpoint).unwrap()).await;
    assert_eq!(received.len(), 7);
    assert_eq!(serde_json::to_value(&received[0]).unwrap(), expected);
    let ticket = events::record::<lexicons::org_tangled::track::ticket::Ticket>(&received[0])
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(&ticket).unwrap()["title"]["text"],
        "updated"
    );
    assert_eq!(events::uri(&received[0]).unwrap().unwrap().as_str(), TICKET);
    assert!(
        events::record::<serde_json::Value>(&received[6])
            .unwrap()
            .is_none()
    );
    task.await.unwrap();
}

#[tokio::test]
async fn ticket_stream_includes_related_records_and_observed_deletes() {
    let (listener, endpoint) = server().await;
    let task = tokio::spawn(async move {
        let (mut socket, _) = accept(&listener).await;
        let comment_uri = "at://did:plc:repo/org.tangled.feed.comment/c1";
        let cases = [
            event(tangled::events::Collection::Ticket, "2", 1, Some(json!({}))),
            event(
                tangled::events::Collection::Comment,
                "other",
                2,
                Some(comment("at://did:plc:repo/org.tangled.track.ticket/2")),
            ),
            event(tangled::events::Collection::Ticket, "1", 3, Some(json!({}))),
            event(
                tangled::events::Collection::Comment,
                "c1",
                4,
                Some(comment(TICKET)),
            ),
            event(
                tangled::events::Collection::Comment,
                "reply",
                5,
                Some(comment(comment_uri)),
            ),
            event(
                tangled::events::Collection::Reaction,
                "r1",
                6,
                Some(reaction(TICKET)),
            ),
            event(
                tangled::events::Collection::Reaction,
                "r2",
                7,
                Some(reaction(comment_uri)),
            ),
            event(
                tangled::events::Collection::Reaction,
                "other",
                8,
                Some(reaction("at://did:plc:repo/org.tangled.feed.comment/other")),
            ),
            event(
                tangled::events::Collection::Patch,
                "p1",
                9,
                Some(json!({
                    "$type": tangled::events::Collection::Patch.nsid(), "ticket": "1", "createdAt": DATE,
                    "base": {"oid": "a".repeat(40)}, "head": {"oid": "b".repeat(40)}
                })),
            ),
            event(
                tangled::events::Collection::Artifact,
                "a1",
                10,
                Some(json!({})),
            ),
            event(
                tangled::events::Collection::Refs,
                "self",
                11,
                Some(json!({})),
            ),
            event(tangled::events::Collection::Comment, "unseen", 12, None),
            event(tangled::events::Collection::Comment, "c1", 13, None),
            event(tangled::events::Collection::Reaction, "r2", 14, None),
            event(tangled::events::Collection::Patch, "p1", 15, None),
            event(tangled::events::Collection::Ticket, "1", 16, None),
        ];
        for value in cases {
            send(&mut socket, value).await;
        }
        socket.close(None).await.unwrap();
    });
    let received = collect(ticket().events().endpoint(&endpoint).unwrap()).await;
    assert_eq!(
        received.iter().map(events::cursor).collect::<Vec<_>>(),
        [3, 4, 5, 6, 7, 9, 13, 14, 15, 16]
    );
    task.await.unwrap();
}

#[tokio::test]
async fn reactions_only_still_tracks_comments_for_ticket_membership() {
    let (listener, endpoint) = server().await;
    let task =
        tokio::spawn(async move {
            let (mut socket, uri) = accept(&listener).await;
            assert!(uri.query_pairs().any(|(k, v)| k == "wantedCollections"
                && v == tangled::events::Collection::Comment.nsid()));
            send(
                &mut socket,
                event(
                    tangled::events::Collection::Comment,
                    "c1",
                    1,
                    Some(comment(TICKET)),
                ),
            )
            .await;
            send(
                &mut socket,
                event(
                    tangled::events::Collection::Reaction,
                    "r1",
                    2,
                    Some(reaction("at://did:plc:repo/org.tangled.feed.comment/c1")),
                ),
            )
            .await;
            send(
                &mut socket,
                event(tangled::events::Collection::Reaction, "r1", 3, None),
            )
            .await;
            socket.close(None).await.unwrap();
        });
    let received = collect(
        ticket()
            .events()
            .endpoint(&endpoint)
            .unwrap()
            .collections([tangled::events::Collection::Reaction]),
    )
    .await;
    assert_eq!(
        received.iter().map(events::cursor).collect::<Vec<_>>(),
        [2, 3]
    );
    task.await.unwrap();
}

#[tokio::test]
async fn reconnect_resumes_cursor_and_keeps_ticket_membership() {
    for graceful in [true, false] {
        let (listener, endpoint) = server().await;
        let task = tokio::spawn(async move {
            let (mut first, uri) = accept(&listener).await;
            assert!(uri.query_pairs().any(|(k, v)| k == "cursor" && v == "5"));
            send(
                &mut first,
                event(
                    tangled::events::Collection::Comment,
                    "c1",
                    10,
                    Some(comment(TICKET)),
                ),
            )
            .await;
            send(
                &mut first,
                event(
                    tangled::events::Collection::Ticket,
                    "2",
                    11,
                    Some(json!({})),
                ),
            )
            .await;
            if graceful {
                first.close(None).await.unwrap();
            }
            drop(first);
            let (mut second, uri) = accept(&listener).await;
            assert!(uri.query_pairs().any(|(k, v)| k == "cursor" && v == "11"));
            send(
                &mut second,
                event(tangled::events::Collection::Comment, "c1", 12, None),
            )
            .await;
            timeout(Duration::from_secs(5), second.next())
                .await
                .unwrap();
        });
        let mut stream = ticket()
            .events()
            .endpoint(&endpoint)
            .unwrap()
            .cursor(5)
            .unwrap()
            .retry_delay(Duration::from_millis(10))
            .unwrap()
            .subscribe()
            .await
            .unwrap();
        let first = timeout(Duration::from_secs(5), stream.try_next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(events::cursor(&first), 10);
        let second = timeout(Duration::from_secs(5), stream.try_next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(
            matches!(second, tangled::events::JetstreamMessage::Commit { commit, .. } if commit.operation == tangled::events::CommitOperation::Delete)
        );
        drop(stream);
        task.await.unwrap();
    }
}

#[tokio::test]
async fn dropping_an_unpolled_subscription_disconnects() {
    let (listener, endpoint) = server().await;
    let (closed, receiver) = oneshot::channel();
    let task = tokio::spawn(async move {
        let (mut socket, _) = accept(&listener).await;
        let _ = socket.next().await;
        closed.send(()).unwrap();
    });
    let stream = repo()
        .events()
        .endpoint(&endpoint)
        .unwrap()
        .subscribe()
        .await
        .unwrap();
    drop(stream);
    timeout(Duration::from_secs(5), receiver)
        .await
        .unwrap()
        .unwrap();
    task.await.unwrap();
}

#[tokio::test]
async fn malformed_messages_fail_and_end_the_stream() {
    let (listener, endpoint) = server().await;
    let task = tokio::spawn(async move {
        let (mut socket, _) = accept(&listener).await;
        socket
            .send(tokio_tungstenite::tungstenite::Message::Text(
                "not json".into(),
            ))
            .await
            .unwrap();
        let _ = socket.next().await;
    });
    let mut stream = repo()
        .events()
        .endpoint(&endpoint)
        .unwrap()
        .subscribe()
        .await
        .unwrap();
    assert!(matches!(
        timeout(Duration::from_secs(5), stream.try_next())
            .await
            .unwrap(),
        Err(tangled::Error::Decode { .. })
    ));
    assert!(stream.next().await.is_none());
    drop(stream);
    task.await.unwrap();
}

#[tokio::test]
async fn cancelling_reconnect_stops_further_connections() {
    let (listener, endpoint) = server().await;
    let task = tokio::spawn(async move {
        let (mut socket, _) = accept(&listener).await;
        socket.close(None).await.unwrap();
        drop(socket);
        assert!(
            timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_err()
        );
    });
    let mut stream = repo()
        .events()
        .endpoint(&endpoint)
        .unwrap()
        .retry_delay(Duration::from_millis(100))
        .unwrap()
        .subscribe()
        .await
        .unwrap();
    assert!(
        timeout(Duration::from_millis(20), stream.next())
            .await
            .is_err()
    );
    drop(stream);
    task.await.unwrap();
}

#[tokio::test]
async fn ping_frames_are_answered_and_not_emitted() {
    let (listener, endpoint) = server().await;
    let task = tokio::spawn(async move {
        let (mut socket, _) = accept(&listener).await;
        socket
            .send(tokio_tungstenite::tungstenite::Message::Ping(
                vec![1, 2, 3].into(),
            ))
            .await
            .unwrap();
        assert!(matches!(
            timeout(Duration::from_secs(2), socket.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap(),
            tokio_tungstenite::tungstenite::Message::Pong(_)
        ));
        send(
            &mut socket,
            event(
                tangled::events::Collection::Refs,
                "self",
                1,
                Some(json!({})),
            ),
        )
        .await;
        socket.close(None).await.unwrap();
    });
    assert_eq!(
        collect(repo().events().endpoint(&endpoint).unwrap())
            .await
            .len(),
        1
    );
    task.await.unwrap();
}

#[tokio::test]
async fn invalid_configuration_fails_before_connecting() {
    for endpoint in [
        "https://index.tangled.network",
        "ws://host/other",
        "ws://user:pass@host",
        "ws://host?cursor=1",
    ] {
        assert!(repo().events().endpoint(endpoint).is_err());
    }
    assert!(repo().events().cursor(-1).is_err());
    assert!(repo().events().retry_delay(Duration::ZERO).is_err());
    assert!(repo().events().collections([]).subscribe().await.is_err());
    assert!(
        ticket()
            .events()
            .collections([tangled::events::Collection::Refs])
            .subscribe()
            .await
            .is_err()
    );
}

#[test]
fn generated_records_decode_atproto_bytes_and_blob_links() {
    let refs: tangled::events::JetstreamMessage = serde_json::from_value(event(
        tangled::events::Collection::Refs,
        "self",
        1,
        Some(json!({
            "$type": tangled::events::Collection::Refs.nsid(), "defaultBranch": "main", "refs": {"$bytes": "aGVsbG8"}
        })),
    ))
    .unwrap();
    let decoded = events::record::<lexicons::org_tangled::git::refs::Refs>(&refs)
        .unwrap()
        .unwrap();
    assert_eq!(decoded.refs.as_ref(), b"hello");
    let artifact: tangled::events::JetstreamMessage = serde_json::from_value(event(tangled::events::Collection::Artifact, "a1", 2, Some(json!({
        "$type": tangled::events::Collection::Artifact.nsid(), "name": "file", "createdAt": DATE,
        "subject": {"$type": "org.tangled.git.oid", "oid": "a".repeat(40)},
        "artifact": {"$type": "blob", "ref": {"$link": CID}, "mimeType": "text/plain", "size": 5}
    })))).unwrap();
    let decoded = events::record::<lexicons::org_tangled::repo::artifact::Artifact>(&artifact)
        .unwrap()
        .unwrap();
    assert_eq!(decoded.name.as_str(), "file");
}

#[tokio::test]
async fn retries_failed_handshakes_and_reports_disconnect_when_disabled() {
    let (listener, endpoint) = server().await;
    let task = tokio::spawn(async move {
        let (first, _) = accept(&listener).await;
        drop(first);
        for _ in 0..2 {
            let (socket, _) = listener.accept().await.unwrap();
            drop(socket);
        }
        let (mut last, _) = accept(&listener).await;
        send(
            &mut last,
            event(tangled::events::Collection::Ticket, "1", 1, None),
        )
        .await;
        let _ = last.next().await;
    });
    let mut stream = repo()
        .events()
        .endpoint(&endpoint)
        .unwrap()
        .retry_delay(Duration::from_millis(10))
        .unwrap()
        .subscribe()
        .await
        .unwrap();
    assert_eq!(
        events::cursor(
            &timeout(Duration::from_secs(5), stream.try_next())
                .await
                .unwrap()
                .unwrap()
                .unwrap()
        ),
        1
    );
    drop(stream);
    task.await.unwrap();

    let (listener, endpoint) = server().await;
    let task = tokio::spawn(async move {
        let (socket, _) = accept(&listener).await;
        drop(socket);
    });
    let mut stream = repo()
        .events()
        .endpoint(&endpoint)
        .unwrap()
        .reconnect(false)
        .subscribe()
        .await
        .unwrap();
    assert!(matches!(
        timeout(Duration::from_secs(5), stream.try_next())
            .await
            .unwrap(),
        Err(tangled::Error::Transport { .. })
    ));
    task.await.unwrap();
}
