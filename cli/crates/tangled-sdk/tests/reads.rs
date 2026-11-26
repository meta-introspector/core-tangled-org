use futures::executor::block_on;
use serde_json::json;

const APPVIEW: &str = "https://appview.test";
const ENRICH: &str = "org.tangled.query.enrichResponse";

const CID: &str = "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm";

fn record(rkey: u32, target_branch: Option<&str>) -> serde_json::Value {
    let mut value = json!({
        "$type": "org.tangled.track.ticket",
        "title": { "$type": "org.tangled.markup.markdown#inline", "text": format!("ticket {rkey}") },
        "state": "open",
        "createdAt": "2026-11-01T10:00:00.000Z"
    });
    if let Some(branch) = target_branch {
        value["targetBranch"] = json!(branch);
    }
    value
}

fn hit(rkey: u32, target_branch: Option<&str>) -> serde_json::Value {
    json!({
        "uri": format!("at://did:plc:repo/org.tangled.track.ticket/{rkey}"),
        "cid": CID,
        "nsid": "org.tangled.track.ticket",
        "score": 1.0,
        "value": record(rkey, target_branch),
        "author": "did:plc:author",
        "state": "open",
        "commentCount": 2
    })
}

fn page(hits: Vec<serde_json::Value>, cursor: Option<&str>) -> tangled_testkit::Reply {
    let mut output = json!({ "hits": hits });
    if let Some(cursor) = cursor {
        output["cursor"] = json!(cursor);
    }
    tangled_testkit::Reply::json(json!({
        "output": output,
        "data": {
            "did:plc:author": {
                "org.tangled.track.ticket:.repo": {
                    "blue.microcosm.identity.resolveMiniDoc": {
                        "did": "did:plc:author",
                        "handle": "author.test",
                        "pds": "https://pds.test"
                    }
                }
            }
        }
    }))
}

fn client(http: &tangled_testkit::FakeHttp) -> tangled::Tangled {
    http.client(APPVIEW)
}

fn repo() -> tangled::RepoDid {
    "did:plc:repo".parse().unwrap()
}

fn issues(http: &tangled_testkit::FakeHttp) -> tangled::issues::IssueHandler {
    client(http).repo(repo()).issues()
}

#[test]
fn lists_issues_across_pages() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(ENRICH, page(vec![hit(3, None), hit(2, None)], Some("c1")))
        .reply(ENRICH, page(vec![hit(1, None)], None));
    let tangled = client(&http);
    let first = block_on(tangled.repo(repo()).issues().list().send()).unwrap();
    assert_eq!(first.items.len(), 2);
    assert_eq!(first.cursor.as_deref(), Some("c1"));
    assert_eq!(first.items[0].title(), "ticket 3");
    assert_eq!(first.items[0].author.handle.as_deref(), Some("author.test"));
    assert_eq!(first.items[0].state, tangled::models::TicketState::Open);
    assert_eq!(first.items[0].comment_count, 2);
    let second = block_on(tangled.get_page(&first)).unwrap().unwrap();
    assert_eq!(second.items.len(), 1);
    assert!(block_on(tangled.get_page(&second)).unwrap().is_none());

    let calls = http.calls_to(ENRICH);
    assert_eq!(calls.len(), 2);
    let first = calls[0].json();
    assert_eq!(first["xrpc"], "org.tangled.search.query");
    assert_eq!(first["params"]["repo"], "did:plc:repo");
    assert_eq!(first["params"]["kind"], "issue");
    assert_eq!(first["params"]["nsid"], "org.tangled.track.ticket");
    assert_eq!(first["params"]["q"], "is:open");
    assert!(first["params"].get("cursor").is_none());
    assert_eq!(calls[1].json()["params"]["cursor"], "c1");
}

#[test]
fn builder_parameters_reach_the_search() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(ENRICH, page(vec![hit(3, None)], None));
    block_on(
        issues(&http)
            .list()
            .states(tangled::models::TicketState::ALL)
            .labels(["bug"])
            .query("crash")
            .direction(tangled::params::Direction::Ascending)
            .per_page(5)
            .send(),
    )
    .unwrap();
    let params = &http.calls_to(ENRICH)[0].json()["params"];
    assert_eq!(params["q"], "crash");
    assert_eq!(params["label"], json!(["bug"]));
    assert_eq!(params["sort"], "created-asc");
    assert_eq!(params["limit"], 5);
}

#[test]
fn streams_stop_paging_early() {
    use futures::StreamExt as _;
    use futures::TryStreamExt as _;
    let http = tangled_testkit::FakeHttp::new();
    http.reply(ENRICH, page(vec![hit(3, None), hit(2, None)], Some("c1")));
    let tangled = client(&http);
    let first = block_on(tangled.repo(repo()).issues().list().send()).unwrap();
    let items: Vec<_> = block_on(first.into_stream(&tangled).take(2).try_collect()).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(http.calls_to(ENRICH).len(), 1);
}

#[test]
fn lists_pulls_with_one_request() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(ENRICH, page(vec![hit(7, Some("main"))], None));
    let pulls = block_on(client(&http).repo(repo()).pulls().list().send()).unwrap();
    assert_eq!(pulls.items.len(), 1);
    let pull = &pulls.items[0];
    assert!(pull.is_pull());
    assert_eq!(pull.target_branch(), Some("main"));
    assert_eq!(pull.comment_count, 2);
    assert_eq!(http.calls_to(ENRICH)[0].json()["params"]["kind"], "pull");
    assert_eq!(http.calls().len(), 1);
}

fn patch_item(rkey: &str, head: char) -> serde_json::Value {
    json!({
        "uri": format!("at://did:plc:repo/org.tangled.review.patch/{rkey}"),
        "cid": CID,
        "value": {
            "$type": "org.tangled.review.patch",
            "ticket": "7",
            "base": { "oid": "a".repeat(40) },
            "head": { "oid": head.to_string().repeat(40) },
            "source": { "repo": "did:plc:fork", "branch": "feature" },
            "createdAt": "2026-11-01T10:00:00.000Z"
        }
    })
}

fn pull_with_patches(http: &tangled_testkit::FakeHttp, pages: &[serde_json::Value]) {
    for page in pages {
        http.reply(
            "org.tangled.temp.review.listPatches",
            tangled_testkit::Reply::json(page.clone()),
        );
    }
}

fn reads_no_ticket(http: &tangled_testkit::FakeHttp) {
    assert!(http.calls_to("org.tangled.track.getTicketView").is_empty());
    assert!(http.calls_to("org.tangled.feed.countComments").is_empty());
}

#[test]
fn reads_the_latest_patch_with_one_list_call() {
    let http = tangled_testkit::FakeHttp::new();
    pull_with_patches(
        &http,
        &[json!({ "items": [patch_item("third", 'c')], "cursor": "next", "total": 3 })],
    );
    let patches = client(&http).repo(repo()).pulls().patches(7);
    let latest = block_on(patches.latest().send()).unwrap();
    assert_eq!(latest.version, 2);
    assert_eq!(latest.head().unwrap().to_string(), "c".repeat(40));
    assert_eq!(latest.source_branch(), Some("feature"));
    assert_eq!(latest.head_repo().unwrap().as_str(), "did:plc:fork");
    let calls = http.calls_to("org.tangled.temp.review.listPatches");
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].query.get("order").map(String::as_str),
        Some("desc")
    );
    assert_eq!(calls[0].query.get("limit").map(String::as_str), Some("1"));
    reads_no_ticket(&http);
}

#[test]
fn reads_the_latest_patch_by_listing_when_the_server_sends_no_total() {
    let http = tangled_testkit::FakeHttp::new();
    pull_with_patches(
        &http,
        &[
            json!({ "items": [patch_item("second", 'c')] }),
            json!({ "items": [patch_item("first", 'b'), patch_item("second", 'c')] }),
        ],
    );
    let patches = client(&http).repo(repo()).pulls().patches(7);
    let latest = block_on(patches.read(tangled::patches::Version::Latest).send()).unwrap();
    assert_eq!(latest.version, 1);
    assert_eq!(latest.head().unwrap().to_string(), "c".repeat(40));
    assert_eq!(
        http.calls_to("org.tangled.temp.review.listPatches").len(),
        2
    );
    reads_no_ticket(&http);
}

#[test]
fn reads_a_patch_by_its_zero_based_version_with_one_call() {
    let http = tangled_testkit::FakeHttp::new();
    pull_with_patches(
        &http,
        &[
            json!({ "items": [patch_item("second", 'c')], "total": 2 }),
            json!({ "items": [], "total": 2 }),
        ],
    );
    let patches = client(&http).repo(repo()).pulls().patches(7);
    let second = block_on(patches.read(1).send()).unwrap();
    assert_eq!(second.version, 1);
    assert_eq!(second.head().unwrap().to_string(), "c".repeat(40));
    let calls = http.calls_to("org.tangled.temp.review.listPatches");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].query.get("order").map(String::as_str), Some("asc"));
    assert_eq!(calls[0].query.get("offset").map(String::as_str), Some("1"));
    assert_eq!(calls[0].query.get("limit").map(String::as_str), Some("1"));
    assert!(block_on(patches.read(2).send()).unwrap_err().is_not_found());
    reads_no_ticket(&http);
}

#[test]
fn lists_the_patches_of_a_pull() {
    let http = tangled_testkit::FakeHttp::new();
    pull_with_patches(&http, &[json!({ "items": [patch_item("first", 'b')] })]);
    let patches = block_on(client(&http).repo(repo()).pulls().patches(7).list().send()).unwrap();
    let latest = patches.last().unwrap();
    assert_eq!(latest.version, 0);
    assert_eq!(latest.base().unwrap().to_string(), "a".repeat(40));
    assert_eq!(latest.head().unwrap().to_string(), "b".repeat(40));
    assert_eq!(latest.head_repo().unwrap().as_str(), "did:plc:fork");
    let listed = &http.calls_to("org.tangled.temp.review.listPatches")[0];
    assert_eq!(
        listed.query.get("ticket").map(String::as_str),
        Some("at://did:plc:repo/org.tangled.track.ticket/7")
    );
    reads_no_ticket(&http);
}

fn ticket_view(rkey: u32, repo: &str, target_branch: Option<&str>) -> serde_json::Value {
    let mut view = record(rkey, target_branch);
    view["uri"] = json!(format!("at://{repo}/org.tangled.track.ticket/{rkey}"));
    view["cid"] = json!(CID);
    view["author"] = json!({ "did": "did:plc:author", "handle": "author.test" });
    view["repo"] = json!({
        "did": repo,
        "owner": { "did": "did:plc:owner", "handle": "owner.test" },
        "slug": "core",
        "createdAt": "2026-01-01T00:00:00.000Z"
    });
    view
}

fn comment_count(count: u64) -> tangled_testkit::Reply {
    tangled_testkit::Reply::json(json!({ "count": count, "distinctAuthors": 1 }))
}

#[test]
fn get_has_the_same_data_as_a_list_item() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(
        "org.tangled.track.getTicketView",
        tangled_testkit::Reply::json(ticket_view(7, "did:plc:repo", None)),
    )
    .reply("org.tangled.feed.countComments", comment_count(4));
    let issue = block_on(issues(&http).read(7).send()).unwrap();
    assert_eq!(issue.comment_count, 4);
    assert_eq!(issue.author.handle.as_deref(), Some("author.test"));
    let counted = &http.calls_to("org.tangled.feed.countComments")[0];
    assert_eq!(
        counted.query.get("subject").map(String::as_str),
        Some("at://did:plc:repo/org.tangled.track.ticket/7")
    );
}

#[test]
fn a_ticket_number_can_have_a_hash() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(
        "org.tangled.track.getTicketView",
        tangled_testkit::Reply::json(ticket_view(9, "did:plc:repo", None)),
    )
    .reply("org.tangled.feed.countComments", comment_count(0));
    block_on(issues(&http).read("#9").send()).unwrap();
    let viewed = &http.calls_to("org.tangled.track.getTicketView")[0];
    assert_eq!(
        viewed.query.get("uri").map(String::as_str),
        Some("at://did:plc:repo/org.tangled.track.ticket/9")
    );
}

#[test]
fn labels_match_the_definitions_in_the_order_of_the_ticket() {
    let mut ticket = record(1, None);
    ticket["tangledLabels"] = json!([
        { "$type": "org.tangled.label.defs#labelToken", "key": "gone" },
        { "$type": "org.tangled.label.defs#labelToken", "key": "bug" }
    ]);
    let mut item = hit(1, None);
    item["value"] = ticket;
    let http = tangled_testkit::FakeHttp::new();
    http.reply(ENRICH, page(vec![item], None));
    let issue = block_on(issues(&http).list().send())
        .unwrap()
        .items
        .remove(0);
    let bug = tangled::models::LabelDefinition {
        uri: "at://did:plc:repo/org.tangled.label.definition/bug"
            .parse()
            .unwrap(),
        key: "bug".into(),
        name: "Bug".into(),
        color: Some("#ff0000".into()),
    };
    let labels = issue.labels(std::slice::from_ref(&bug));
    assert_eq!(labels.len(), 2);
    assert_eq!(labels[0].name, "gone");
    assert_eq!(labels[0].color, None);
    assert_eq!(labels[1], bug);
}

#[test]
fn closed_lists_ask_for_both_closed_states() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(ENRICH, page(vec![hit(3, None)], None));
    block_on(
        issues(&http)
            .list()
            .states([
                tangled::models::TicketState::Closed,
                tangled::models::TicketState::Completed,
            ])
            .send(),
    )
    .unwrap();
    let params = &http.calls_to(ENRICH)[0].json()["params"];
    assert_eq!(params["q"], "is:closed,completed");
}

#[test]
fn issue_refuses_a_pull_request() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(
        "org.tangled.track.getTicketView",
        tangled_testkit::Reply::json(ticket_view(7, "did:plc:repo", Some("main"))),
    )
    .reply("org.tangled.feed.countComments", comment_count(0));
    let error = block_on(issues(&http).read("7").send()).unwrap_err();
    assert!(
        matches!(error, tangled::Error::WrongKind { .. }),
        "{error:?}"
    );
}

#[test]
fn resolves_handle_before_repo_lookup_and_keeps_the_repo() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(
        "blue.microcosm.identity.resolveMiniDoc",
        tangled_testkit::Reply::json(json!({
            "did": "did:plc:owner",
            "handle": "tangled.org",
            "pds": "https://pds.test"
        })),
    )
    .reply(
        "org.tangled.repo.getRepoByName",
        tangled_testkit::Reply::json(json!({
            "uri": "at://did:plc:repo/org.tangled.repo.manifest/self",
            "cid": "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm",
            "knot": "knot.test",
            "value": {
                "$type": "org.tangled.repo.manifest",
                "declaration": { "owner": "did:plc:owner", "name": "core" },
                "description": "monorepo",
                "createdAt": "2026-01-01T00:00:00.000Z"
            }
        })),
    );
    let tangled = client(&http);
    let did = block_on(tangled.resolve_repo("@tangled.org", "core")).unwrap();
    assert_eq!(did.as_str(), "did:plc:repo");
    let again = block_on(tangled.resolve_repo("Tangled.org", " core ")).unwrap();
    assert_eq!(again, did);
    let repo = block_on(tangled.resolver().lookup_repo(&did)).unwrap();
    assert_eq!(repo.knot().unwrap(), "knot.test");
    assert_eq!(repo.name, "core");
    assert_eq!(
        http.calls_to("blue.microcosm.identity.resolveMiniDoc")
            .len(),
        1
    );
    assert!(
        http.calls_to("org.tangled.repo.getRepoByRepoDid")
            .is_empty()
    );
    let lookups = http.calls_to("org.tangled.repo.getRepoByName");
    assert_eq!(lookups.len(), 1);
    assert_eq!(
        lookups[0].query.get("owner").map(String::as_str),
        Some("did:plc:owner")
    );
}

#[test]
fn untyped_get_reads_json_and_raw_get_keeps_the_status() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(
        "blue.microcosm.identity.resolveMiniDoc",
        tangled_testkit::Reply::json(
            json!({ "did": "did:plc:owner", "handle": "tangled.org", "pds": "https://pds.test" }),
        ),
    )
    .reply(
        "org.tangled.missing",
        tangled_testkit::Reply::error(http::StatusCode::NOT_FOUND, "NotFound", "nope"),
    );
    let tangled = client(&http);
    let doc: serde_json::Value = block_on(tangled.get(
        "blue.microcosm.identity.resolveMiniDoc",
        Some(&[("identifier", "tangled.org")]),
    ))
    .unwrap();
    assert_eq!(doc["did"], "did:plc:owner");
    assert_eq!(http.calls()[0].query["identifier"], "tangled.org");
    let raw = block_on(tangled._get("org.tangled.missing")).unwrap();
    assert_eq!(raw.status(), http::StatusCode::NOT_FOUND);
    let error =
        block_on(tangled.get::<serde_json::Value, ()>("org.tangled.missing", None)).unwrap_err();
    assert!(error.is_not_found());
    assert_eq!(error.nsid(), Some("org.tangled.missing"));
}

#[test]
fn writes_need_an_account() {
    let http = tangled_testkit::FakeHttp::new();
    let error = block_on(issues(&http).create().title("x").send()).unwrap_err();
    assert!(
        matches!(error, tangled::Error::Unauthenticated),
        "{error:?}"
    );
    assert!(http.calls().is_empty());
}

#[test]
fn surfaces_xrpc_errors_with_retry_after() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(
        ENRICH,
        tangled_testkit::Reply::error(
            http::StatusCode::TOO_MANY_REQUESTS,
            "RateLimitExceeded",
            "slow down",
        )
        .header("retry-after", "7"),
    );
    let error = block_on(issues(&http).list().send()).unwrap_err();
    assert!(error.is_transient(), "{error:?}");
    assert_eq!(error.status(), Some(http::StatusCode::TOO_MANY_REQUESTS));
    assert_eq!(error.retry_after().map(|wait| wait.as_secs()), Some(7));
    assert!(matches!(error, tangled::Error::Xrpc { .. }));
}
