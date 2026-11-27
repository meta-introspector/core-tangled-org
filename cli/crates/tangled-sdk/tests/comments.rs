use futures::executor::block_on;
use serde_json::json;

const APPVIEW: &str = "https://appview.test";
const CID: &str = "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm";
const NEXT_CID: &str = "bafyreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku";
const GET_RECORD: &str = "com.atproto.repo.getRecord";
const PUT_RECORD: &str = "com.atproto.repo.putRecord";
const DELETE_RECORD: &str = "com.atproto.repo.deleteRecord";
const COMMENT: &str = "at://did:plc:repo/org.tangled.feed.comment/3mabc";
const TICKET: &str = "at://did:plc:repo/org.tangled.track.ticket/42";

fn reply(body: serde_json::Value) -> tangled_testkit::Reply {
    tangled_testkit::Reply::json(body)
}

fn comment() -> serde_json::Value {
    json!({
        "$type": "org.tangled.feed.comment",
        "subject": { "uri": TICKET, "cid": CID },
        "body": {
            "$type": "org.tangled.markup.markdown",
            "text": "old ![a](bafya)",
            "blobs": [{
                "$type": "org.tangled.markup.embed.image",
                "image": { "$type": "blob", "ref": { "$link": "bafya" }, "mimeType": "image/png", "size": 1 }
            }]
        },
        "createdAt": "2026-01-01T00:00:00.000Z",
        "x-tngl-editor": "did:plc:owner"
    })
}

fn setup() -> tangled_testkit::FakeHttp {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(
        "org.tangled.repo.getRepoByRepoDid",
        reply(json!({
            "uri": "at://did:plc:repo/org.tangled.repo.manifest/self",
            "cid": CID,
            "knot": "knot.test",
            "value": {
                "$type": "org.tangled.repo.manifest",
                "declaration": { "owner": "did:plc:owner", "name": "core" },
                "createdAt": "2026-01-01T00:00:00.000Z"
            }
        })),
    )
    .reply(
        "com.atproto.server.createSession",
        reply(json!({
            "did": "did:plc:owner",
            "handle": "owner.test",
            "accessJwt": "access",
            "refreshJwt": "refresh"
        })),
    )
    .reply(
        "com.atproto.server.getServiceAuth",
        reply(json!({ "token": "user-token" })),
    )
    .reply(
        GET_RECORD,
        reply(json!({ "uri": COMMENT, "cid": CID, "value": comment() })),
    );
    http
}

fn client(http: &tangled_testkit::FakeHttp) -> tangled::Tangled {
    block_on(
        http.client(APPVIEW)
            .login("owner.test", "password")
            .pds("https://pds.test")
            .send(),
    )
    .unwrap()
}

fn comments(http: &tangled_testkit::FakeHttp) -> tangled::comments::CommentHandler {
    client(http)
        .repo("did:plc:repo".parse::<tangled::RepoDid>().unwrap())
        .comments()
}

fn knot_calls(http: &tangled_testkit::FakeHttp, nsid: &str) -> Vec<serde_json::Value> {
    http.calls_to(nsid)
        .into_iter()
        .filter(|call| call.uri.starts_with("https://knot.test/"))
        .map(|call| call.json())
        .collect()
}

#[test]
fn an_update_changes_the_body_and_keeps_the_rest() {
    let http = setup();
    http.reply(
        PUT_RECORD,
        reply(json!({ "uri": COMMENT, "cid": NEXT_CID })),
    )
    .reply(
        PUT_RECORD,
        reply(json!({
            "uri": "at://did:plc:owner/org.tangled.graph.attestation/3l",
            "cid": CID
        })),
    );

    let written = block_on(comments(&http).update("3mabc").body("new").send()).unwrap();

    assert_eq!(written.cid.to_string(), NEXT_CID);
    let puts = knot_calls(&http, PUT_RECORD);
    assert_eq!(puts.len(), 1);
    assert_eq!(puts[0]["collection"], "org.tangled.feed.comment");
    assert_eq!(puts[0]["rkey"], "3mabc");
    assert_eq!(puts[0]["swapRecord"], CID);
    let mut expected = comment();
    expected.as_object_mut().unwrap().remove("x-tngl-editor");
    expected["body"] = json!({ "$type": "org.tangled.markup.markdown", "text": "new" });
    assert_eq!(puts[0]["record"], expected);
}

#[test]
fn an_update_keeps_the_images_the_body_names() {
    let http = setup();
    http.reply(
        PUT_RECORD,
        reply(json!({ "uri": COMMENT, "cid": NEXT_CID })),
    )
    .reply(
        PUT_RECORD,
        reply(json!({
            "uri": "at://did:plc:owner/org.tangled.graph.attestation/3l",
            "cid": CID
        })),
    );

    block_on(
        comments(&http)
            .update("3mabc")
            .body("new ![a](bafya)")
            .send(),
    )
    .unwrap();

    let record = &knot_calls(&http, PUT_RECORD)[0]["record"];
    assert_eq!(record["body"]["blobs"], comment()["body"]["blobs"]);
}

#[test]
fn an_update_with_the_same_body_is_not_written() {
    let http = setup();

    let error = block_on(
        comments(&http)
            .update("3mabc")
            .body("old ![a](bafya)")
            .send(),
    )
    .unwrap_err();

    assert!(matches!(error, tangled::Error::Unchanged { .. }), "{error}");
    assert!(knot_calls(&http, PUT_RECORD).is_empty());
}

#[test]
fn a_delete_removes_the_comment_that_it_read() {
    let http = setup();
    http.reply(DELETE_RECORD, reply(json!({})));

    block_on(comments(&http).delete("3mabc").send()).unwrap();

    let deletes = knot_calls(&http, DELETE_RECORD);
    assert_eq!(deletes.len(), 1);
    assert_eq!(deletes[0]["repo"], "did:plc:repo");
    assert_eq!(deletes[0]["collection"], "org.tangled.feed.comment");
    assert_eq!(deletes[0]["rkey"], "3mabc");
    assert_eq!(deletes[0]["swapRecord"], CID);
}

#[test]
fn a_bad_comment_id_sends_nothing() {
    let http = setup();

    let error = block_on(comments(&http).delete("a/b").send()).unwrap_err();

    assert!(matches!(error, tangled::Error::Invalid { .. }), "{error}");
    assert!(http.calls_to(GET_RECORD).is_empty());
}
