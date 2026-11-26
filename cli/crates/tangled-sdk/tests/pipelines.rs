use futures::executor::block_on;
use serde_json::json;

const APPVIEW: &str = "https://appview.test";
const GET_REPO: &str = "org.tangled.repo.getRepoByRepoDid";
const QUERY: &str = "org.tangled.ci.queryPipelines";
const GET: &str = "org.tangled.ci.getPipeline";
const COMMIT: &str = "ae47abd582bb137cfbd234ab33332e4064efc98d";

fn repo() -> tangled::RepoDid {
    "did:plc:repo".parse().unwrap()
}

fn manifest(spindle: Option<&str>) -> tangled_testkit::Reply {
    let mut value = json!({
        "$type": "org.tangled.repo.manifest",
        "declaration": { "owner": "did:plc:owner", "name": "core" },
        "createdAt": "2026-01-01T00:00:00.000Z"
    });
    if let Some(spindle) = spindle {
        value["spindle"] = json!(spindle);
    }
    tangled_testkit::Reply::json(json!({
        "uri": "at://did:plc:repo/org.tangled.repo.manifest/self",
        "cid": "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm",
        "knot": "knot.test",
        "value": value
    }))
}

fn pipeline(id: &str, repo: &str) -> serde_json::Value {
    json!({
        "id": id,
        "repo": repo,
        "commit": COMMIT,
        "trigger": {
            "$type": "org.tangled.ci.trigger.manual",
            "repo": repo,
            "commit": COMMIT,
            "inputs": [{ "key": "ENV", "value": "staging" }]
        },
        "workflows": [{
            "id": "build",
            "status": "running",
            "definition": {
                "id": "build",
                "source": {
                    "$type": "org.tangled.ci.defs#fileSource",
                    "repo": repo,
                    "commit": COMMIT,
                    "path": ".tangled/workflows/build.yml"
                },
                "triggers": ["org.tangled.ci.trigger.manual"]
            }
        }]
    })
}

fn setup(
    spindle: Option<&str>,
) -> (
    tangled_testkit::FakeHttp,
    tangled::pipelines::PipelineHandler,
) {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(GET_REPO, manifest(spindle));
    let pipelines = http.client(APPVIEW).repo(repo()).pipelines();
    (http, pipelines)
}

#[test]
fn lists_pipelines_page_by_page_from_the_spindle() {
    let (http, pipelines) = setup(Some("did:web:spindle.test"));
    http.reply(
        QUERY,
        tangled_testkit::Reply::json(json!({
            "total": 3,
            "cursor": "2:3",
            "pipelines": [pipeline("p3", "did:plc:repo"), pipeline("p2", "did:plc:repo")]
        })),
    )
    .reply(
        QUERY,
        tangled_testkit::Reply::json(
            json!({ "total": 3, "pipelines": [pipeline("p1", "did:plc:repo")] }),
        ),
    );
    let head = tangled::ObjectId::from_hex(COMMIT.as_bytes()).unwrap();
    let first = block_on(
        pipelines
            .list()
            .commits([head])
            .triggers([tangled::models::pipelines::TriggerKind::Manual])
            .per_page(2)
            .send(),
    )
    .unwrap();
    assert_eq!(first.total, Some(3));
    assert_eq!(first.items[0].id.as_str(), "p3");
    let manual = match &first.items[0].trigger {
        tangled::models::pipelines::Trigger::Manual(manual) => manual,
        other => panic!("{other:?}"),
    };
    assert_eq!(manual.inputs[0].key, "ENV");

    let tangled = pipelines.client();
    let second = block_on(tangled.get_page(&first)).unwrap().unwrap();
    assert_eq!(second.items[0].id.as_str(), "p1");
    assert!(block_on(tangled.get_page(&second)).unwrap().is_none());

    let calls = http.calls_to(QUERY);
    assert_eq!(calls.len(), 2);
    assert!(calls[0].uri.starts_with("https://spindle.test/xrpc/"));
    assert_eq!(calls[0].query["repo"], "did:plc:repo");
    assert_eq!(calls[0].query["commits"], COMMIT);
    assert_eq!(calls[0].query["triggers"], "org.tangled.ci.trigger.manual");
    assert_eq!(calls[0].query["limit"], "2");
    assert_eq!(calls[1].query["cursor"], "2:3");
}

#[test]
fn reads_one_pipeline_and_finds_a_workflow() {
    let (http, pipelines) = setup(Some("did:web:spindle.test"));
    http.reply(
        GET,
        tangled_testkit::Reply::json(pipeline("p1", "did:plc:repo")),
    );
    let pipeline = block_on(pipelines.read("p1").send()).unwrap();
    let build = pipeline.workflow("build").unwrap();
    assert_eq!(build.status, tangled::models::WorkflowStatus::Running);
    assert!(!pipeline.is_finished());
    assert_eq!(http.calls_to(GET)[0].query["pipeline"], "p1");
}

#[test]
fn a_pipeline_of_another_repo_is_refused() {
    let (http, pipelines) = setup(Some("did:web:spindle.test"));
    http.reply(
        GET,
        tangled_testkit::Reply::json(pipeline("p1", "did:plc:other")),
    );
    let error = block_on(pipelines.read("p1").send()).unwrap_err();
    assert!(matches!(error, tangled::Error::Decode { .. }), "{error}");
}

#[test]
fn a_missing_pipeline_is_not_found() {
    let (http, pipelines) = setup(Some("did:web:spindle.test"));
    http.reply(
        GET,
        tangled_testkit::Reply::error(http::StatusCode::BAD_REQUEST, "PipelineNotFound", "no"),
    );
    let error = block_on(pipelines.read("p9").send()).unwrap_err();
    assert!(error.is_not_found(), "{error}");
}

#[test]
fn a_repo_with_no_spindle_says_so() {
    let (_http, pipelines) = setup(None);
    let error = block_on(pipelines.list().send()).unwrap_err();
    assert!(matches!(error, tangled::Error::NoSpindle { .. }), "{error}");
}

#[test]
fn with_spindle_overrides_the_manifest() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(GET_REPO, manifest(None)).reply(
        QUERY,
        tangled_testkit::Reply::json(json!({ "total": 0, "pipelines": null })),
    );
    let tangled = http
        .client(APPVIEW)
        .with_spindle("http://localhost:6555")
        .unwrap();
    let page = block_on(tangled.repo(repo()).pipelines().list().send()).unwrap();
    assert!(page.items.is_empty());
    assert!(
        http.calls_to(QUERY)[0]
            .uri
            .starts_with("http://localhost:6555/xrpc/")
    );
}

#[test]
fn lists_definitions_on_a_ref() {
    let (http, pipelines) = setup(Some("did:web:spindle.test"));
    http.reply(
        "org.tangled.ci.listWorkflowDefinitions",
        tangled_testkit::Reply::json(json!({
            "workflows": [pipeline("p1", "did:plc:repo")["workflows"][0]["definition"]]
        })),
    );
    let definitions = block_on(pipelines.definitions().git_ref("main").send()).unwrap();
    assert!(definitions[0].is_manual());
    let call = &http.calls_to("org.tangled.ci.listWorkflowDefinitions")[0];
    assert_eq!(call.query["ref"], "main");
    let definitions = block_on(pipelines.definitions().send()).unwrap();
    assert_eq!(definitions.len(), 1);
    let call = &http.calls_to("org.tangled.ci.listWorkflowDefinitions")[1];
    assert!(!call.query.contains_key("ref"));
}

#[test]
fn actions_need_an_account() {
    let (_http, pipelines) = setup(Some("did:web:spindle.test"));
    let error = block_on(pipelines.cancel("p1").send()).unwrap_err();
    assert!(matches!(error, tangled::Error::Unauthenticated), "{error}");
}

fn logged_in(
    spindle: &str,
) -> (
    tangled_testkit::FakeHttp,
    tangled::pipelines::PipelineHandler,
) {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(GET_REPO, manifest(Some(spindle)))
        .reply(
            "com.atproto.server.createSession",
            tangled_testkit::Reply::json(json!({
                "did": "did:plc:alice",
                "handle": "alice.test",
                "accessJwt": "access",
                "refreshJwt": "refresh"
            })),
        )
        .reply(
            "com.atproto.server.getServiceAuth",
            tangled_testkit::Reply::json(json!({ "token": "user-token" })),
        );
    let tangled = block_on(
        http.client(APPVIEW)
            .login("alice.test", "password")
            .pds("https://pds.test")
            .send(),
    )
    .unwrap();
    let pipelines = tangled.repo(repo()).pipelines();
    (http, pipelines)
}

#[test]
fn cancel_uses_a_repo_token_from_the_knot() {
    let (http, pipelines) = logged_in("did:web:spindle.test");
    http.reply(
        "org.tangled.repo.mintToken",
        tangled_testkit::Reply::json(json!({ "token": "repo-token" })),
    )
    .reply(
        "org.tangled.ci.cancelPipeline",
        tangled_testkit::Reply::json(json!({})),
    );
    block_on(pipelines.cancel("p1").workflows(["build"]).send()).unwrap();

    let mint = &http.calls_to("org.tangled.repo.mintToken")[0];
    assert!(mint.uri.starts_with("https://knot.test/xrpc/"));
    assert_eq!(mint.json()["aud"], "did:web:spindle.test");
    assert_eq!(mint.json()["lxm"], "org.tangled.ci.cancelPipeline");
    let auths = http.calls_to("com.atproto.server.getServiceAuth");
    assert_eq!(auths[0].query["aud"], "did:plc:repo");
    assert_eq!(auths[0].query["lxm"], "org.tangled.repo.mintToken");

    let cancel = &http.calls_to("org.tangled.ci.cancelPipeline")[0];
    assert_eq!(cancel.headers["authorization"], "Bearer repo-token");
    assert_eq!(
        cancel.json(),
        json!({ "repo": "did:plc:repo", "pipeline": "p1", "workflows": ["build"] })
    );
}

#[test]
fn approve_falls_back_to_a_user_token() {
    let (http, pipelines) = logged_in("did:web:spindle.test");
    http.reply(
        "org.tangled.ci.approvePipeline",
        tangled_testkit::Reply::json(json!({})),
    );
    block_on(pipelines.approve("p1").send()).unwrap();

    let approve = &http.calls_to("org.tangled.ci.approvePipeline")[0];
    assert_eq!(approve.headers["authorization"], "Bearer user-token");
    let auths = http.calls_to("com.atproto.server.getServiceAuth");
    let user = auths.last().unwrap();
    assert_eq!(user.query["aud"], "did:web:spindle.test");
    assert_eq!(user.query["lxm"], "org.tangled.ci.approvePipeline");
}

#[test]
fn retry_returns_the_new_pipeline() {
    let (http, pipelines) = logged_in("did:web:spindle.test");
    http.reply(
        "org.tangled.ci.retryPipeline",
        tangled_testkit::Reply::json(json!({ "pipeline": "p2" })),
    );
    let rerun = block_on(pipelines.retry("p1").send()).unwrap();
    assert_eq!(rerun.as_str(), "p2");
    let body = http.calls_to("org.tangled.ci.retryPipeline")[0].json();
    assert!(body.get("workflows").is_none());
}

#[test]
fn trigger_sends_a_manual_event() {
    let (http, pipelines) = logged_in("did:web:spindle.test");
    http.reply(
        "org.tangled.event.notifyEvent",
        tangled_testkit::Reply::json(
            json!({ "ci": { "pipelines": ["p5"], "message": "started" } }),
        ),
    );
    let head = tangled::ObjectId::from_hex(COMMIT.as_bytes()).unwrap();
    let started = block_on(
        pipelines
            .trigger()
            .commit(head)
            .git_ref("refs/heads/main")
            .workflows(["deploy"])
            .inputs([("ENV", "staging")])
            .send(),
    )
    .unwrap();
    assert_eq!(started.pipelines[0].as_str(), "p5");
    assert_eq!(started.message.as_deref(), Some("started"));
    assert_eq!(
        http.calls_to("org.tangled.event.notifyEvent")[0].json(),
        json!({
            "repo": "did:plc:repo",
            "event": {
                "$type": "org.tangled.ci.trigger.manual",
                "repo": "did:plc:repo",
                "commit": COMMIT,
                "ref": "refs/heads/main",
                "workflows": ["deploy"],
                "inputs": [{ "key": "ENV", "value": "staging" }]
            }
        })
    );
}

#[test]
fn trigger_refuses_bad_input_names() {
    let (http, pipelines) = logged_in("did:web:spindle.test");
    let head = tangled::ObjectId::from_hex(COMMIT.as_bytes()).unwrap();
    let error = block_on(
        pipelines
            .trigger()
            .commit(head)
            .inputs([("bad-name", "x")])
            .send(),
    )
    .unwrap_err();
    assert!(matches!(error, tangled::Error::Invalid { .. }), "{error}");
    assert!(http.calls_to("org.tangled.event.notifyEvent").is_empty());
}

#[cfg(feature = "events")]
mod logs {
    use std::time::Duration;

    use futures::SinkExt as _;
    use futures::TryStreamExt as _;
    use serde_json::json;
    use tangled::models::pipelines::LogFrame;

    fn frame(t: &str, body: serde_json::Value) -> tokio_tungstenite::tungstenite::Message {
        #[derive(serde::Serialize)]
        struct Header<'a> {
            op: i64,
            t: &'a str,
        }
        let mut bytes = serde_ipld_dagcbor::to_vec(&Header { op: 1, t }).unwrap();
        bytes.extend(serde_ipld_dagcbor::to_vec(&body).unwrap());
        tokio_tungstenite::tungstenite::Message::Binary(bytes.into())
    }

    #[tokio::test]
    #[allow(clippy::result_large_err)]
    async fn streams_a_workflow_log_until_the_spindle_closes() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let spindle = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut query = None;
            let mut socket = tokio_tungstenite::accept_hdr_async(
                socket,
                |request: &http::Request<()>, response| {
                    query = request.uri().query().map(str::to_owned);
                    Ok(response)
                },
            )
            .await
            .unwrap();
            let time = "2026-11-25T10:00:00Z";
            socket
                .send(frame(
                    "#control",
                    json!({ "workflow": "build", "step": 0, "content": "build", "status": "start", "kind": "user", "time": time }),
                ))
                .await
                .unwrap();
            socket
                .send(frame(
                    "#data",
                    json!({ "workflow": "build", "step": 0, "content": "hello", "stream": "stdout", "time": time }),
                ))
                .await
                .unwrap();
            socket
                .send(frame(
                    "#control",
                    json!({ "workflow": "build", "step": 0, "content": "build", "status": "end", "outcome": "success", "time": time }),
                ))
                .await
                .unwrap();
            socket.close(None).await.unwrap();
            query.unwrap()
        });

        let http = tangled_testkit::FakeHttp::new();
        http.reply(
            super::GET,
            tangled_testkit::Reply::json(super::pipeline("p1", "did:plc:repo")),
        );
        let tangled = http.client(super::APPVIEW).with_spindle(&spindle).unwrap();
        let workflows = tangled.repo(super::repo()).pipelines().workflows("p1");

        let Err(missing) = workflows.logs("deploy").send().await else {
            panic!("a missing workflow streamed");
        };
        assert!(missing.is_not_found(), "{missing}");

        let frames: Vec<LogFrame> = tokio::time::timeout(Duration::from_secs(5), async {
            workflows
                .logs("build")
                .send()
                .await
                .unwrap()
                .try_collect()
                .await
                .unwrap()
        })
        .await
        .unwrap();
        assert_eq!(frames.len(), 3);
        assert!(matches!(&frames[1], LogFrame::Line(line) if line.content == "hello"));
        assert!(frames.iter().all(|frame| frame.workflow() == "build"));

        let query = server.await.unwrap();
        assert!(query.contains("repo=did%3Aplc%3Arepo"), "{query}");
        assert!(query.contains("pipeline=p1"), "{query}");
        assert!(query.contains("workflows=build"), "{query}");
    }
}
