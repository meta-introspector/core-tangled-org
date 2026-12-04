#![allow(dead_code)]

use std::process::Stdio;

use serde_json::{Value, json};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

pub const CID: &str = "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm";
pub const COMMIT: &str = "ae47abd582bb137cfbd234ab33332e4064efc98d";
pub const OTHER: &str = "ae99abd582bb137cfbd234ab33332e4064efc98d";
pub const REFS: &str = "YWU0N2FiZDU4MmJiMTM3Y2ZiZDIzNGFiMzMzMzJlNDA2NGVmYzk4ZCByZWZzL2hlYWRzL21haW4KYWU5OWFiZDU4MmJiMTM3Y2ZiZDIzNGFiMzMzMzJlNDA2NGVmYzk4ZCByZWZzL2hlYWRzL3N0YWdpbmctenoKYWU5OWFiZDU4MmJiMTM3Y2ZiZDIzNGFiMzMzMzJlNDA2NGVmYzk4ZCByZWZzL3RhZ3MvdjIK";
pub const ISSUE: &str = "3mzissue22222";
pub const PULL: &str = "a-b_c.d:e~f";
pub const COMMENT: &str = "3mzcomment222";
pub const REPLY: &str = "3mzreply22222";
pub const PINNED: &str = "3mzpinned2222";
pub const REACTION: &str = "3mzreaction22";
pub const BLOB: &str = "bafkreibme22gw2h7y2h7tg2fhqotaqjucnbc24deqo72b6mkl2egezxhvy";
pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000";

pub fn ticket(rkey: &str) -> String {
    format!("at://did:plc:repo/org.tangled.track.ticket/{rkey}")
}

pub fn comment(rkey: &str) -> String {
    format!("at://did:plc:repo/org.tangled.feed.comment/{rkey}")
}

pub fn record(collection: &str, rkey: &str) -> Option<Value> {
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
            "subject": on(ISSUE),
            "body": markdown,
            "createdAt": created
        }),
        ("org.tangled.feed.comment", REPLY) => json!({
            "$type": "org.tangled.feed.comment",
            "subject": on(ISSUE),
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
        ("org.tangled.git.refs", "self") => json!({
            "$type": "org.tangled.git.refs",
            "defaultBranch": "main",
            "refs": { "$bytes": REFS }
        }),
        ("org.tangled.feed.reaction", REACTION) => json!({
            "$type": "org.tangled.feed.reaction",
            "subject": on(PULL),
            "reaction": "🚀",
            "createdAt": created
        }),
        _ => return None,
    })
}

fn pipeline(status: &str) -> Value {
    let run = |name: &str, status: &str| {
        json!({
            "id": name,
            "status": status,
            "definition": {
                "id": name,
                "source": {
                    "$type": "org.tangled.ci.defs#fileSource",
                    "repo": "did:plc:repo",
                    "commit": COMMIT,
                    "path": format!(".tangled/workflows/{name}")
                },
                "triggers": ["org.tangled.event.push"]
            }
        })
    };
    json!({
        "id": "3mzpipeline22",
        "repo": "did:plc:repo",
        "commit": COMMIT,
        "createdAt": "2026-11-25T10:00:00Z",
        "trigger": {
            "$type": "org.tangled.event.push",
            "repo": "did:plc:repo",
            "ref": "refs/heads/main",
            "oldSha": "0000000000000000000000000000000000000000",
            "newSha": COMMIT
        },
        "workflows": [
            run("build.yml", "success"),
            run("lint.yml", status),
            run("deploy.yml", "cancelled"),
        ]
    })
}

pub struct Router {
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
            "org.tangled.ci.getPipeline" | "org.tangled.ci.queryPipelines" => {
                let status = if query.get("pipeline").map(String::as_str) == Some("blocked") {
                    "blocked"
                } else {
                    "failed"
                };
                let pipeline = pipeline(status);
                if path.ends_with("getPipeline") {
                    ok(pipeline)
                } else {
                    ok(json!({ "total": 1, "pipelines": [pipeline] }))
                }
            }
            "org.tangled.ci.cancelPipeline" => ok(json!({})),
            "org.tangled.ci.approvePipeline" => {
                let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
                if body["pipeline"] == "blocked" {
                    ok(json!({}))
                } else {
                    ResponseTemplate::new(400).set_body_json(json!({
                        "error": "PipelineNotBlocked",
                        "message": "no workflow is blocked"
                    }))
                }
            }
            "org.tangled.ci.retryPipeline" => ok(json!({ "pipeline": "3mzrerun22222" })),
            "org.tangled.event.notifyEvent" => {
                ok(json!({ "ci": { "pipelines": ["3mzstarted222"], "message": "queued" } }))
            }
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
            "com.atproto.repo.createRecord" => {
                let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
                let collection = body["collection"].as_str().unwrap_or_default();
                ok(
                    json!({ "uri": format!("at://did:plc:repo/{collection}/3mznew2222222"), "cid": CID }),
                )
            }
            "com.atproto.repo.putRecord" => {
                let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
                let rkey = body["rkey"].as_str().unwrap_or("3l");
                let collection = body["collection"].as_str().unwrap_or_default();
                ok(json!({ "uri": format!("at://did:plc:repo/{collection}/{rkey}"), "cid": CID }))
            }
            "com.atproto.repo.deleteRecord" => ok(json!({})),
            "com.atproto.repo.uploadBlob" => {
                let mime = request
                    .headers
                    .get("content-type")
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or("application/octet-stream");
                ok(json!({
                    "blob": {
                        "$type": "blob",
                        "ref": { "$link": BLOB },
                        "mimeType": mime,
                        "size": request.body.len()
                    }
                }))
            }
            other => ResponseTemplate::new(404)
                .set_body_json(json!({ "error": "NotFound", "message": other })),
        }
    }
}

pub struct Env {
    pub server: MockServer,
    dir: tempfile::TempDir,
}

impl Env {
    pub async fn new() -> Self {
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
            .run(&["auth", "login", "--password", "secret", "owner.test"])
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

    pub async fn run(&self, args: &[&str]) -> std::process::Output {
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

    pub fn file(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path.display().to_string()
    }

    pub async fn calls(&self, nsid: &str) -> usize {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|request| request.url.path() == format!("/xrpc/{nsid}"))
            .count()
    }

    pub async fn writes(&self, nsid: &str) -> Vec<Value> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|request| request.url.path() == format!("/xrpc/{nsid}"))
            .map(|request| serde_json::from_slice(&request.body).unwrap_or_default())
            .filter(|body: &Value| {
                body["collection"]
                    .as_str()
                    .is_some_and(|collection| collection.starts_with("org.tangled.feed."))
            })
            .collect()
    }
}

impl Env {
    pub async fn spindle(&self, args: &[&str]) -> std::process::Output {
        let url = self.server.uri();
        let mut all = vec!["--spindle-url", url.as_str()];
        all.extend_from_slice(args);
        self.run(&all).await
    }

    pub async fn bodies(&self, nsid: &str) -> Vec<Value> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|request| request.url.path() == format!("/xrpc/{nsid}"))
            .map(|request| serde_json::from_slice(&request.body).unwrap_or_default())
            .collect()
    }

    pub async fn queries(&self, nsid: &str) -> Vec<String> {
        self.server
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|request| request.url.path() == format!("/xrpc/{nsid}"))
            .map(|request| request.url.query().unwrap_or_default().to_owned())
            .collect()
    }
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
