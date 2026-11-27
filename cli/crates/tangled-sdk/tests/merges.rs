use futures::executor::block_on;
use serde_json::json;
use tangled::write::{OnExhausted, Retry, WritePolicy};

const APPVIEW: &str = "https://appview.test";
const CID: &str = "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm";
const NEXT_CID: &str = "bafyreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku";
const MERGE: &str = "sh.tangled.git.mergeCommit";
const GET_RECORD: &str = "com.atproto.repo.getRecord";
const PUT_RECORD: &str = "com.atproto.repo.putRecord";
const TICKET: &str = "at://did:plc:repo/org.tangled.track.ticket/7";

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

fn ticket(state: &str, target_branch: Option<&str>) -> serde_json::Value {
    let mut value = json!({
        "$type": "org.tangled.track.ticket",
        "title": { "$type": "org.tangled.markup.markdown#inline", "text": "Fix the crash" },
        "state": state,
        "createdAt": "2026-11-01T10:00:00.000Z"
    });
    if let Some(branch) = target_branch {
        value["targetBranch"] = json!(branch);
    }
    json!({ "uri": TICKET, "cid": CID, "value": value })
}

fn written() -> tangled_testkit::Reply {
    reply(json!({ "uri": TICKET, "cid": NEXT_CID }))
}

fn attested() -> tangled_testkit::Reply {
    reply(json!({
        "uri": "at://did:plc:alice/org.tangled.graph.attestation/3l",
        "cid": CID
    }))
}

fn setup(target_branch: Option<&str>) -> tangled_testkit::FakeHttp {
    setup_on("knot.test", target_branch)
}

fn setup_on(knot: &str, target_branch: Option<&str>) -> tangled_testkit::FakeHttp {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(
        "org.tangled.repo.getRepoByRepoDid",
        reply(json!({
            "uri": "at://did:plc:repo/org.tangled.repo.manifest/self",
            "cid": CID,
            "knot": knot,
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
            "did": "did:plc:alice",
            "handle": "alice.test",
            "accessJwt": "access",
            "refreshJwt": "refresh"
        })),
    )
    .reply(
        "com.atproto.server.getServiceAuth",
        reply(json!({ "token": "user-token" })),
    )
    .reply(GET_RECORD, reply(ticket("open", target_branch)))
    .reply(
        "org.tangled.temp.review.listPatches",
        reply(if target_branch.is_none() {
            json!({ "items": [], "total": 0 })
        } else {
            json!({
                "items": [{
                    "uri": "at://did:plc:repo/org.tangled.review.patch/p2",
                    "cid": CID,
                    "value": {
                        "$type": "org.tangled.review.patch",
                        "ticket": "7",
                        "base": { "oid": "a".repeat(40) },
                        "head": { "oid": "b".repeat(40) },
                        "source": { "repo": "did:plc:fork", "branch": "fix-crash" },
                        "createdAt": "2026-11-01T10:00:00.000Z"
                    }
                }],
                "total": 3
            })
        }),
    )
    .reply(
        "org.tangled.temp.git.getRef",
        reply(json!({
            "name": "refs/heads/main",
            "oid": "c".repeat(40),
            "message": "tip",
            "author": { "name": "a", "email": "a@test", "when": "2026-11-01T10:00:00.000Z" },
            "totalCommits": 4
        })),
    );
    http
}

fn pulls(http: &tangled_testkit::FakeHttp) -> tangled::pulls::PullHandler {
    let tangled = block_on(
        http.client(APPVIEW)
            .login("alice.test", "password")
            .pds("https://pds.test")
            .send(),
    )
    .unwrap();
    tangled
        .repo("did:plc:repo".parse::<tangled::RepoDid>().unwrap())
        .pulls()
}

fn fast(attempts: usize, on_exhausted: OnExhausted) -> WritePolicy {
    WritePolicy {
        attest: Retry::immediate(attempts),
        knot: Retry::immediate(attempts),
        undo: Retry::immediate(attempts),
        on_exhausted,
    }
}

fn knot_puts(http: &tangled_testkit::FakeHttp) -> Vec<tangled_testkit::Call> {
    http.calls_to(PUT_RECORD)
        .into_iter()
        .filter(|call| call.uri.starts_with("https://knot.test/"))
        .collect()
}

#[test]
fn a_rebase_merges_the_newest_patch_then_marks_the_ticket() {
    let http = setup(Some("main"));
    http.reply(MERGE, reply(serde_json::Value::Null))
        .reply(PUT_RECORD, written())
        .reply(PUT_RECORD, attested());

    let merged = block_on(pulls(&http).merge(7).send()).unwrap();

    assert_eq!(merged.style, tangled::models::MergeStyle::Rebase);
    assert_eq!(merged.branch, "main");
    assert_eq!(merged.target.to_string(), "c".repeat(40));
    assert_eq!(merged.head.to_string(), "b".repeat(40));
    assert_eq!(merged.version, 2);
    assert!(matches!(
        merged.ticket.attestation,
        tangled::write::Attestation::Attested { .. }
    ));

    let merge = &http.calls_to(MERGE)[0];
    assert!(merge.uri.starts_with(&format!("{APPVIEW}/xrpc/")));
    assert_eq!(
        merge.json(),
        json!({
            "target": { "repo": "did:plc:repo", "branch": "main", "commit": "c".repeat(40) },
            "source": { "repo": "did:plc:repo", "commit": "b".repeat(40) },
            "style": "rebase"
        })
    );
    let token = http
        .calls_to("com.atproto.server.getServiceAuth")
        .into_iter()
        .find(|call| call.query["lxm"] == "org.tangled.git.receivePack")
        .unwrap();
    assert_eq!(token.query["aud"], "did:web:knot.test");

    let get_ref = &http.calls_to("org.tangled.temp.git.getRef")[0];
    assert_eq!(get_ref.query["ref"], "refs/heads/main");
    assert_eq!(http.calls_to(GET_RECORD).len(), 1);
    let puts = knot_puts(&http);
    assert_eq!(puts.len(), 1);
    assert_eq!(puts[0].json()["swapRecord"], CID);
    assert_eq!(puts[0].json()["record"]["state"], "completed");
    assert_eq!(puts[0].json()["record"]["targetBranch"], "main");
}

#[test]
fn a_knot_with_a_port_gets_an_encoded_did() {
    let http = setup_on("knot.test:8443", Some("main"));
    http.reply(MERGE, reply(json!({})))
        .reply(PUT_RECORD, written())
        .reply(PUT_RECORD, attested());

    block_on(pulls(&http).merge(7).send()).unwrap();

    let token = http
        .calls_to("com.atproto.server.getServiceAuth")
        .into_iter()
        .find(|call| call.query["lxm"] == "org.tangled.git.receivePack")
        .unwrap();
    assert_eq!(token.query["aud"], "did:web:knot.test%3A8443");
}

#[test]
fn a_merge_commit_gets_a_default_message_and_the_author() {
    let http = setup(Some("main"));
    http.reply(MERGE, reply(json!({})))
        .reply(PUT_RECORD, written())
        .reply(PUT_RECORD, attested());

    block_on(
        pulls(&http)
            .merge(7)
            .style(tangled::models::MergeStyle::Merge)
            .author("Alice", "alice@example.com")
            .send(),
    )
    .unwrap();

    let body = http.calls_to(MERGE)[0].json();
    assert_eq!(body["style"], "merge");
    assert_eq!(
        body["mergeCommit"]["message"],
        "Merge pull request #7\n\nFix the crash"
    );
    assert_eq!(body["mergeCommit"]["author"]["name"], "Alice");
    assert_eq!(body["mergeCommit"]["author"]["email"], "alice@example.com");
    assert!(body["mergeCommit"]["author"]["when"].is_string());
}

#[test]
fn a_hidden_style_is_sent_and_the_server_error_comes_back() {
    let http = setup(Some("main"));
    http.reply(MERGE, failure(400, "InvalidRequest"));

    let style: tangled::models::MergeStyle = "squash-rebase".parse().unwrap();
    let error = block_on(pulls(&http).merge(7).style(style).send()).unwrap_err();

    assert_eq!(error.code(), Some("InvalidRequest"), "{error}");
    assert_eq!(http.calls_to(MERGE)[0].json()["style"], "squash-rebase");
    assert!(knot_puts(&http).is_empty());
}

#[test]
fn a_conflict_from_the_server_stops_before_the_ticket_write() {
    let http = setup(Some("main"));
    http.reply(MERGE, failure(409, "MergeConflict"));

    let error = block_on(pulls(&http).merge(7).send()).unwrap_err();

    assert_eq!(error.code(), Some("MergeConflict"), "{error}");
    assert_eq!(http.calls_to(MERGE).len(), 1);
    assert!(knot_puts(&http).is_empty());
}

#[test]
fn an_issue_is_not_merged() {
    let http = setup(None);

    let error = block_on(pulls(&http).merge(7).send()).unwrap_err();

    assert!(matches!(error, tangled::Error::WrongKind { .. }), "{error}");
    assert!(http.calls_to(MERGE).is_empty());
    assert!(http.calls_to("org.tangled.temp.git.getRef").is_empty());
}

#[test]
fn a_merge_that_never_reached_the_server_is_sent_again() {
    let http = setup(Some("main"));
    http.reply(MERGE, failure(503, "Unavailable"))
        .reply(MERGE, reply(json!({})))
        .reply(PUT_RECORD, written())
        .reply(PUT_RECORD, attested());

    block_on(
        pulls(&http)
            .merge(7)
            .policy(fast(3, OnExhausted::Rollback))
            .send(),
    )
    .unwrap();

    assert_eq!(http.calls_to(MERGE).len(), 2);
}

#[test]
fn a_merge_that_failed_on_the_server_is_not_sent_again() {
    let http = setup(Some("main"));
    http.reply(MERGE, failure(502, "BadGateway"));

    let error = block_on(
        pulls(&http)
            .merge(7)
            .policy(fast(3, OnExhausted::Rollback))
            .send(),
    )
    .unwrap_err();

    assert!(
        matches!(error, tangled::Error::MaybeWritten { .. }),
        "{error}"
    );
    assert_eq!(http.calls_to(MERGE).len(), 1);
    assert!(knot_puts(&http).is_empty());
}

#[test]
fn the_default_policy_retries_the_ticket_write() {
    let http = setup(Some("main"));
    http.reply(MERGE, reply(json!({})))
        .reply(PUT_RECORD, failure(502, "BadGateway"))
        .reply(PUT_RECORD, failure(502, "BadGateway"))
        .reply(PUT_RECORD, written())
        .reply(PUT_RECORD, attested());

    block_on(pulls(&http).merge(7).send()).unwrap();

    assert_eq!(http.calls_to(MERGE).len(), 1);
    assert_eq!(knot_puts(&http).len(), 3);
}

#[test]
fn a_ticket_write_that_landed_before_it_failed_is_accepted() {
    let http = setup(Some("main"));
    http.reply(GET_RECORD, reply(ticket("completed", Some("main"))))
        .reply(MERGE, reply(json!({})))
        .reply(PUT_RECORD, failure(502, "BadGateway"))
        .reply(PUT_RECORD, failure(409, "Conflict"))
        .reply(PUT_RECORD, attested());

    let merged = block_on(
        pulls(&http)
            .merge(7)
            .policy(fast(3, OnExhausted::Rollback))
            .send(),
    )
    .unwrap();

    assert_eq!(knot_puts(&http).len(), 2);
    assert_eq!(http.calls_to(GET_RECORD).len(), 2);
    assert!(matches!(
        merged.ticket.attestation,
        tangled::write::Attestation::Attested { .. }
    ));
}

#[test]
fn a_ticket_write_that_keeps_failing_says_the_pull_is_merged() {
    let http = setup(Some("main"));
    http.reply(MERGE, reply(json!({})))
        .reply(PUT_RECORD, failure(502, "BadGateway"));

    let error = block_on(
        pulls(&http)
            .merge(7)
            .policy(fast(3, OnExhausted::Rollback))
            .send(),
    )
    .unwrap_err();

    let tangled::Error::MergedNotMarked { uri, branch, cause } = &error else {
        panic!("{error}");
    };
    assert_eq!(uri, TICKET);
    assert_eq!(branch, "main");
    assert_eq!(cause.code(), Some("BadGateway"));
    assert!(error.to_string().contains("Mark it as merged by hand"));
    assert_eq!(http.calls_to(MERGE).len(), 1);
    assert_eq!(knot_puts(&http).len(), 3);
}

#[test]
fn the_client_policy_is_used_when_the_request_has_none() {
    let http = setup(Some("main"));
    http.reply(MERGE, reply(json!({})))
        .reply(PUT_RECORD, failure(502, "BadGateway"));
    let pulls = {
        let tangled = block_on(
            http.client(APPVIEW)
                .login("alice.test", "password")
                .pds("https://pds.test")
                .send(),
        )
        .unwrap()
        .with_write_policy(WritePolicy::strict());
        tangled
            .repo("did:plc:repo".parse::<tangled::RepoDid>().unwrap())
            .pulls()
    };

    let error = block_on(pulls.merge(7).send()).unwrap_err();

    assert!(
        matches!(error, tangled::Error::MergedNotMarked { .. }),
        "{error}"
    );
    assert_eq!(knot_puts(&http).len(), 1);
}

#[test]
fn a_failed_attestation_rolls_back_the_state_and_says_the_pull_is_merged() {
    let http = setup(Some("main"));
    http.reply(MERGE, reply(json!({})))
        .reply(PUT_RECORD, written())
        .reply(PUT_RECORD, failure(502, "BadGateway"))
        .reply(PUT_RECORD, reply(json!({ "uri": TICKET, "cid": CID })));

    let error = block_on(
        pulls(&http)
            .merge(7)
            .policy(fast(1, OnExhausted::Rollback))
            .send(),
    )
    .unwrap_err();

    let tangled::Error::MergedNotMarked { cause, .. } = &error else {
        panic!("{error}");
    };
    assert!(
        matches!(**cause, tangled::Error::RolledBack { .. }),
        "{cause}"
    );
    let puts = knot_puts(&http);
    assert_eq!(puts.len(), 2);
    assert_eq!(puts[1].json()["record"]["state"], "open");
}

#[test]
fn mark_merged_only_writes_the_state() {
    let http = setup(Some("main"));
    http.reply(PUT_RECORD, written())
        .reply(PUT_RECORD, attested());

    block_on(pulls(&http).mark_merged(7).send()).unwrap();

    assert!(http.calls_to(MERGE).is_empty());
    assert_eq!(http.calls_to(GET_RECORD).len(), 1);
    assert_eq!(knot_puts(&http)[0].json()["record"]["state"], "completed");
}
