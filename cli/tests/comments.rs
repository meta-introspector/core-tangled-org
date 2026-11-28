use std::process::Stdio;

use serde_json::{Value, json};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const CID: &str = "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm";
const COMMIT: &str = "ae47abd582bb137cfbd234ab33332e4064efc98d";
const ISSUE: &str = "3mzissue22222";
const PULL: &str = "3mzpull222222";
const COMMENT: &str = "3mzcomment222";
const REPLY: &str = "3mzreply22222";
const PINNED: &str = "3mzpinned2222";

fn ticket(rkey: &str) -> String {
    format!("at://did:plc:repo/org.tangled.track.ticket/{rkey}")
}

fn comment(rkey: &str) -> String {
    format!("at://did:plc:repo/org.tangled.feed.comment/{rkey}")
}

fn record(collection: &str, rkey: &str) -> Option<Value> {
    let markdown = json!({ "$type": "org.tangled.markup.markdown", "text": "hello" });
    let created = "2026-11-23T12:00:00.000Z";
    let on = |ticket_rkey: &str| json!({ "uri": ticket(ticket_rkey), "cid": CID });
    Some(match (collection, rkey) {
        ("org.tangled.track.ticket", ISSUE) => json!({
            "$type": "org.tangled.track.ticket",
            "title": { "$type": "org.tangled.markup.markdown#inline", "text": "It crashes" },
            "state": "open",
            "createdAt": created
        }),
        ("org.tangled.track.ticket", PULL) => json!({
            "$type": "org.tangled.track.ticket",
            "title": { "$type": "org.tangled.markup.markdown#inline", "text": "Fix it" },
            "state": "open",
            "targetBranch": "main",
            "createdAt": created
        }),
        ("org.tangled.feed.comment", COMMENT) => json!({
            "$type": "org.tangled.feed.comment",
            "subject": on(PULL),
            "body": markdown,
            "createdAt": created
        }),
        ("org.tangled.feed.comment", REPLY) => json!({
            "$type": "org.tangled.feed.comment",
            "subject": on(PULL),
            "replyTo": { "uri": comment(COMMENT), "cid": CID },
            "body": markdown,
            "createdAt": created
        }),
        ("org.tangled.feed.comment", PINNED) => json!({
            "$type": "org.tangled.feed.comment",
            "subject": on(PULL),
            "embed": {
                "$type": "org.tangled.embed.commit",
                "commit": { "$type": "org.tangled.git.oid", "oid": COMMIT },
                "repo": "did:plc:repo"
            },
            "body": markdown,
            "createdAt": created
        }),
        _ => return None,
    })
}

struct Router {
    base: String,
}

impl Respond for Router {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let path = request.url.path();
        let query: std::collections::HashMap<String, String> =
            request.url.query_pairs().into_owned().collect();
        let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
        match path.trim_start_matches("/xrpc/") {
            "blue.microcosm.identity.resolveMiniDoc" => ok(json!({
                "did": "did:plc:owner", "handle": "owner.test", "pds": self.base
            })),
            "com.atproto.identity.resolveHandle" => ok(json!({ "did": "did:plc:owner" })),
            "com.atproto.server.createSession" | "com.atproto.server.getSession" => ok(json!({
                "did": "did:plc:owner",
                "handle": "owner.test",
                "accessJwt": "access",
                "refreshJwt": "refresh"
            })),
            "com.atproto.server.getServiceAuth" => ok(json!({ "token": "service" })),
            "org.tangled.repo.getRepoByRepoDid" => ok(json!({
                "uri": "at://did:plc:repo/org.tangled.repo.manifest/self",
                "cid": CID,
                "knot": self.base,
                "value": {
                    "$type": "org.tangled.repo.manifest",
                    "declaration": { "owner": "did:plc:owner", "name": "repo" },
                    "createdAt": "2026-11-23T12:00:00.000Z"
                }
            })),
            "com.atproto.repo.getRecord" => {
                let (collection, rkey) = (&query["collection"], &query["rkey"]);
                match record(collection, rkey) {
                    Some(value) => ok(json!({
                        "uri": format!("at://did:plc:repo/{collection}/{rkey}"),
                        "cid": CID,
                        "value": value
                    })),
                    None => ResponseTemplate::new(400).set_body_json(
                        json!({ "error": "RecordNotFound", "message": "no record" }),
                    ),
                }
            }
            "com.atproto.repo.createRecord" => ok(json!({
                "uri": comment("3mznew2222222"),
                "cid": CID
            })),
            "com.atproto.repo.putRecord" => {
                let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
                let rkey = body["rkey"].as_str().unwrap_or("3l");
                let collection = body["collection"].as_str().unwrap_or_default();
                ok(json!({ "uri": format!("at://did:plc:repo/{collection}/{rkey}"), "cid": CID }))
            }
            "com.atproto.repo.deleteRecord" => ok(json!({})),
            other => ResponseTemplate::new(404)
                .set_body_json(json!({ "error": "NotFound", "message": other })),
        }
    }
}

struct Env {
    server: MockServer,
    dir: tempfile::TempDir,
}

impl Env {
    async fn new() -> Self {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(Router { base: server.uri() })
            .mount(&server)
            .await;
        let env = Self {
            server,
            dir: tempfile::tempdir().unwrap(),
        };
        let login = env
            .run(&[
                "auth",
                "login",
                "--app-password",
                "--password",
                "secret",
                "--insecure-storage",
                "owner.test",
            ])
            .await;
        assert!(login.status.success(), "{}", text(&login.stderr));
        env.server.reset().await;
        Mock::given(any())
            .respond_with(Router {
                base: env.server.uri(),
            })
            .mount(&env.server)
            .await;
        env
    }

    async fn run(&self, args: &[&str]) -> std::process::Output {
        let url = self.server.uri();
        tokio::process::Command::new(env!("CARGO_BIN_EXE_tangled"))
            .args([
                "--appview",
                &url,
                "--pds-url",
                &url,
                "--knot-url",
                &url,
                "-R",
                "did:plc:repo",
                "--no-pager",
                "--color",
                "never",
                "--config",
                "auth.storage=file",
            ])
            .args(args)
            .env_remove("TANGLED_REPO")
            .env("TANGLED_CACHE_DIR", self.dir.path())
            .env("TANGLED_CONFIG_DIR", self.dir.path())
            .env("TANGLED_STATE_DIR", self.dir.path())
            .stdin(Stdio::null())
            .output()
            .await
            .unwrap()
    }

    async fn writes(&self, nsid: &str) -> Vec<Value> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|request| request.url.path() == format!("/xrpc/{nsid}"))
            .map(|request| serde_json::from_slice(&request.body).unwrap_or_default())
            .filter(|body: &Value| body["collection"] == "org.tangled.feed.comment")
            .collect()
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[tokio::test]
async fn a_comment_on_a_pull_can_be_pinned() {
    let env = Env::new().await;

    let output = env
        .run(&["comment", "create", PULL, "-b", "here", "--commit", COMMIT])
        .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let created = env.writes("com.atproto.repo.createRecord").await;
    assert_eq!(created.len(), 1);
    assert_eq!(created[0]["record"]["subject"]["uri"], ticket(PULL));
    assert_eq!(created[0]["record"]["embed"]["commit"]["oid"], COMMIT);
}

#[tokio::test]
async fn a_pin_on_an_issue_is_refused() {
    let env = Env::new().await;

    let output = env
        .run(&["comment", "create", ISSUE, "-b", "here", "--commit", COMMIT])
        .await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains(&format!(
            "{ISSUE} is an issue; --commit only works on a pull request"
        )),
        "{stderr}"
    );
    assert!(env.writes("com.atproto.repo.createRecord").await.is_empty());
}

#[tokio::test]
async fn a_reply_can_not_be_pinned() {
    let env = Env::new().await;

    let output = env
        .run(&["comment", "edit", REPLY, "--commit", COMMIT])
        .await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("is a reply, and a reply can not be pinned"),
        "{stderr}"
    );
    assert!(stderr.contains("--detach"), "{stderr}");
    assert!(env.writes("com.atproto.repo.putRecord").await.is_empty());
}

#[tokio::test]
async fn a_pinned_comment_can_not_become_a_reply() {
    let env = Env::new().await;

    let output = env
        .run(&["comment", "edit", PINNED, "--reply-to", COMMENT])
        .await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(stderr.contains("is pinned to ae47abd"), "{stderr}");
    assert!(stderr.contains("--unpin"), "{stderr}");
    assert!(env.writes("com.atproto.repo.putRecord").await.is_empty());
}

#[tokio::test]
async fn unpin_and_detach_remove_the_pin_and_the_parent() {
    let env = Env::new().await;

    let unpinned = env.run(&["comment", "edit", PINNED, "--unpin"]).await;
    let detached = env.run(&["comment", "edit", REPLY, "--detach"]).await;

    assert!(unpinned.status.success(), "{}", text(&unpinned.stderr));
    assert!(detached.status.success(), "{}", text(&detached.stderr));
    let edits = env.writes("com.atproto.repo.putRecord").await;
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0]["rkey"], PINNED);
    assert!(edits[0]["record"].get("embed").is_none(), "{}", edits[0]);
    assert_eq!(edits[1]["rkey"], REPLY);
    assert!(edits[1]["record"].get("replyTo").is_none(), "{}", edits[1]);
}

#[tokio::test]
async fn an_edit_that_changes_nothing_says_so() {
    let env = Env::new().await;

    let output = env.run(&["comment", "edit", COMMENT, "--unpin"]).await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains(&format!("{COMMENT} is not pinned")),
        "{stderr}"
    );
}

#[tokio::test]
async fn a_reply_to_a_reply_is_refused() {
    let env = Env::new().await;

    let output = env.run(&["comment", "reply", REPLY, "-b", "hi"]).await;

    assert!(!output.status.success());
    let stderr = text(&output.stderr);
    assert!(stderr.contains("replies are one level deep"), "{stderr}");
    assert!(env.writes("com.atproto.repo.createRecord").await.is_empty());
}
