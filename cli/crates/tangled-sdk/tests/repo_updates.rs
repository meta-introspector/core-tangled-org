use futures::executor::block_on;
use serde_json::json;
use tangled::write::{OnExhausted, Retry, WritePolicy};

const APPVIEW: &str = "https://appview.test";
const CID: &str = "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm";
const NEXT_CID: &str = "bafyreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku";
const LOOKUP: &str = "org.tangled.repo.getRepoByRepoDid";
const GET_RECORD: &str = "com.atproto.repo.getRecord";
const PUT_RECORD: &str = "com.atproto.repo.putRecord";
const MANIFEST: &str = "at://did:plc:repo/org.tangled.repo.manifest/self";

fn reply(body: serde_json::Value) -> tangled_testkit::Reply {
    tangled_testkit::Reply::json(body)
}

fn failure(status: u16, error: &str) -> tangled_testkit::Reply {
    tangled_testkit::Reply::error(
        http::StatusCode::from_u16(status).unwrap(),
        error,
        "it failed",
    )
}

fn manifest(extra: serde_json::Value) -> serde_json::Value {
    let mut value = json!({
        "$type": "org.tangled.repo.manifest",
        "declaration": { "owner": "did:plc:owner", "name": "core" },
        "createdAt": "2026-01-01T00:00:00.000Z",
        "x-tngl-editor": "did:plc:owner"
    });
    for (key, field) in extra.as_object().unwrap() {
        value[key] = field.clone();
    }
    value
}

fn setup(extra: serde_json::Value) -> tangled_testkit::FakeHttp {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(
        LOOKUP,
        reply(json!({
            "uri": MANIFEST,
            "cid": CID,
            "knot": "knot.test",
            "value": manifest(json!({}))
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
        reply(json!({ "uri": MANIFEST, "cid": CID, "value": manifest(extra) })),
    );
    http
}

fn written() -> tangled_testkit::Reply {
    reply(json!({ "uri": MANIFEST, "cid": NEXT_CID }))
}

fn attested() -> tangled_testkit::Reply {
    reply(json!({
        "uri": "at://did:plc:owner/org.tangled.graph.attestation/3l",
        "cid": CID
    }))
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

fn did() -> tangled::RepoDid {
    "did:plc:repo".parse().unwrap()
}

fn knot_puts(http: &tangled_testkit::FakeHttp) -> Vec<serde_json::Value> {
    http.calls_to(PUT_RECORD)
        .into_iter()
        .filter(|call| call.uri.starts_with("https://knot.test/"))
        .map(|call| call.json())
        .collect()
}

#[test]
fn an_update_writes_the_fields_and_keeps_the_rest() {
    let http = setup(json!({ "defaultBranch": "main", "topics": ["git"] }));
    http.reply(PUT_RECORD, written())
        .reply(PUT_RECORD, attested());

    let written = block_on(
        client(&http)
            .repo(did())
            .update()
            .description("A git forge")
            .website("https://tangled.org")
            .spindle("https://spindle.test:8443")
            .add_topics(["atproto", "git"])
            .send(),
    )
    .unwrap();

    assert_eq!(written.cid.to_string(), NEXT_CID);
    assert_eq!(http.calls_to(GET_RECORD).len(), 1);
    let puts = knot_puts(&http);
    assert_eq!(puts.len(), 1);
    assert_eq!(puts[0]["swapRecord"], CID);
    assert_eq!(puts[0]["rkey"], "self");
    assert_eq!(
        puts[0]["record"],
        json!({
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": "did:plc:owner", "name": "core" },
            "createdAt": "2026-01-01T00:00:00.000Z",
            "description": "A git forge",
            "website": "https://tangled.org/",
            "spindle": "did:web:spindle.test%3A8443",
            "topics": ["git", "atproto"]
        })
    );
}

#[test]
fn an_empty_value_removes_the_field() {
    let http = setup(json!({
        "description": "old",
        "website": "https://old.test",
        "spindle": "did:web:spindle.test",
        "topics": ["git"]
    }));
    http.reply(PUT_RECORD, written())
        .reply(PUT_RECORD, attested());

    block_on(
        client(&http)
            .repo(did())
            .update()
            .description("")
            .website(" ")
            .spindle("")
            .topics(Vec::<String>::new())
            .send(),
    )
    .unwrap();

    let record = &knot_puts(&http)[0]["record"];
    for field in ["description", "website", "spindle", "topics"] {
        assert!(record.get(field).is_none(), "{field}: {record}");
    }
}

#[test]
fn topics_are_set_and_removed() {
    let http = setup(json!({ "topics": ["git", "rust", "atproto"] }));
    http.reply(PUT_RECORD, written())
        .reply(PUT_RECORD, attested());

    block_on(
        client(&http)
            .repo(did())
            .update()
            .topics(["rust", "git", "rust"])
            .remove_topics(["git"])
            .send(),
    )
    .unwrap();

    assert_eq!(knot_puts(&http)[0]["record"]["topics"], json!(["rust"]));
}

#[test]
fn topics_are_trimmed() {
    let http = setup(json!({ "topics": ["git", "rust"] }));
    http.reply(PUT_RECORD, written())
        .reply(PUT_RECORD, attested());

    block_on(
        client(&http)
            .repo(did())
            .update()
            .add_topics([" git", "forge "])
            .remove_topics(["rust "])
            .send(),
    )
    .unwrap();

    assert_eq!(
        knot_puts(&http)[0]["record"]["topics"],
        json!(["git", "forge"])
    );
}

#[test]
fn an_update_that_changes_nothing_is_not_written() {
    let http = setup(json!({ "description": "same", "defaultBranch": "main" }));

    let error = block_on(
        client(&http)
            .repo(did())
            .update()
            .description("same")
            .send(),
    )
    .unwrap_err();

    assert!(matches!(error, tangled::Error::Unchanged { .. }), "{error}");
    assert!(knot_puts(&http).is_empty());
}

#[test]
fn a_website_the_knot_already_has_is_unchanged() {
    let http = setup(json!({ "website": "https://tangled.org/" }));

    let error = block_on(
        client(&http)
            .repo(did())
            .update()
            .website("https://tangled.org")
            .send(),
    )
    .unwrap_err();

    assert!(matches!(error, tangled::Error::Unchanged { .. }), "{error}");
}

#[test]
fn an_update_with_no_changes_sends_nothing() {
    let http = setup(json!({}));

    let error = block_on(client(&http).repo(did()).update().send()).unwrap_err();

    assert!(
        error.to_string().contains("no changes requested"),
        "{error}"
    );
    assert!(http.calls_to(GET_RECORD).is_empty());
}

#[test]
fn an_update_purges_the_cached_repository() {
    let http = setup(json!({}));
    http.reply(PUT_RECORD, written())
        .reply(PUT_RECORD, attested());
    let tangled = client(&http);
    let resolver = tangled.resolver();

    block_on(resolver.lookup_repo(&did())).unwrap();
    block_on(resolver.lookup_repo(&did())).unwrap();
    assert_eq!(http.calls_to(LOOKUP).len(), 1);

    block_on(tangled.repo(did()).update().description("new").send()).unwrap();
    block_on(resolver.lookup_repo(&did())).unwrap();
    assert_eq!(http.calls_to(LOOKUP).len(), 2);
}

#[test]
fn a_refused_update_comes_back_from_the_knot() {
    let http = setup(json!({}));
    http.reply(PUT_RECORD, failure(403, "Forbidden"));

    let error = block_on(client(&http).repo(did()).update().description("new").send()).unwrap_err();

    assert_eq!(error.status(), Some(http::StatusCode::FORBIDDEN), "{error}");
}

#[test]
fn a_changed_manifest_is_stale() {
    let http = setup(json!({}));
    http.reply(PUT_RECORD, failure(400, "InvalidSwap"));

    let error = block_on(client(&http).repo(did()).update().description("new").send()).unwrap_err();

    assert!(matches!(error, tangled::Error::Stale { .. }), "{error}");
}

#[test]
fn a_failed_attestation_puts_the_old_manifest_back() {
    let http = setup(json!({ "description": "old" }));
    http.reply(PUT_RECORD, written())
        .reply(PUT_RECORD, failure(502, "BadGateway"))
        .reply(PUT_RECORD, reply(json!({ "uri": MANIFEST, "cid": CID })));

    let error = block_on(
        client(&http)
            .repo(did())
            .update()
            .description("new")
            .policy(WritePolicy {
                attest: Retry::immediate(1),
                knot: Retry::immediate(1),
                undo: Retry::immediate(1),
                on_exhausted: OnExhausted::Rollback,
            })
            .send(),
    )
    .unwrap_err();

    assert!(
        matches!(error, tangled::Error::RolledBack { .. }),
        "{error}"
    );
    let puts = knot_puts(&http);
    assert_eq!(puts.len(), 2);
    assert_eq!(puts[1]["swapRecord"], NEXT_CID);
    assert_eq!(puts[1]["record"]["description"], "old");
}
