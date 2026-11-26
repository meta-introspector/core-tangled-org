use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::SinkExt as _;
use serde_json::json;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::time::timeout;

const COMMIT: &str = "ae47abd582bb137cfbd234ab33332e4064efc98d";
const OTHER: &str = "ae99abd582bb137cfbd234ab33332e4064efc98d";

#[derive(Clone)]
struct Server {
    url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

fn manifest(spindle: Option<&str>) -> serde_json::Value {
    let mut value = json!({
        "$type": "org.tangled.repo.manifest",
        "declaration": {"owner": "did:plc:owner", "name": "repo"},
        "createdAt": "2026-11-23T12:00:00.000Z"
    });
    if let Some(spindle) = spindle {
        value["spindle"] = json!(spindle);
    }
    json!({
        "uri": "at://did:plc:repo/org.tangled.repo.manifest/self",
        "cid": "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm",
        "value": value
    })
}

fn run(name: &str, status: &str, error: Option<&str>) -> serde_json::Value {
    let mut run = json!({
        "id": name,
        "status": status,
        "startedAt": "2026-11-25T10:00:00Z",
        "finishedAt": "2026-11-25T10:01:39Z",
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
    });
    if let Some(error) = error {
        run["error"] = json!(error);
    }
    run
}

fn pipeline(id: &str, commit: &str, runs: Vec<serde_json::Value>) -> serde_json::Value {
    json!({
        "id": id,
        "repo": "did:plc:repo",
        "commit": commit,
        "createdAt": "2026-11-25T10:00:00Z",
        "trigger": {
            "$type": "org.tangled.event.push",
            "repo": "did:plc:repo",
            "ref": "refs/heads/main",
            "oldSha": "0000000000000000000000000000000000000000",
            "newSha": commit
        },
        "workflows": runs
    })
}

fn failed_pipeline() -> serde_json::Value {
    pipeline(
        "p1",
        COMMIT,
        vec![
            run("build.yml", "success", None),
            run("lint.yml", "failed", Some("The step exited with code 1.")),
        ],
    )
}

fn answer(path: &str, spindle: Option<&str>) -> serde_json::Value {
    if path.contains("blue.microcosm.identity.resolveMiniDoc") {
        json!({"did": "did:plc:owner", "handle": "owner.test", "pds": "https://pds.test"})
    } else if path.contains("org.tangled.repo.getRepoByRepoDid") {
        manifest(spindle)
    } else if path.contains("org.tangled.ci.queryPipelines") && path.contains("cursor=") {
        json!({ "total": 4, "pipelines": [
            pipeline("p2", OTHER, vec![run("build.yml", "running", None)]),
            pipeline("p1", COMMIT, vec![run("build.yml", "success", None)]),
        ]})
    } else if path.contains("org.tangled.ci.queryPipelines") {
        json!({ "total": 4, "cursor": "3:4", "pipelines": [
            pipeline("p4", COMMIT, vec![run("build.yml", "success", None)]),
            failed_pipeline(),
        ]})
    } else if path.contains("org.tangled.ci.getPipeline") && path.contains("pipeline=pr1") {
        let mut pull = pipeline("pr1", COMMIT, vec![run("build.yml", "success", None)]);
        pull["sourceRepo"] = json!("did:plc:fork");
        pull["trigger"] = json!({
            "$type": "org.tangled.event.pullRequest",
            "sourceBranch": "fix-lint",
            "sourceRepo": "did:plc:fork",
            "targetBranch": "main"
        });
        pull
    } else if path.contains("org.tangled.ci.getPipeline") {
        failed_pipeline()
    } else {
        panic!("unexpected request {path}")
    }
}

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

async fn stream_logs(socket: tokio::net::TcpStream) {
    let mut websocket = tokio_tungstenite::accept_async(socket).await.unwrap();
    let time = "2026-11-25T10:00:00Z";
    let frames = [
        frame(
            "#control",
            json!({"workflow": "build.yml", "step": 0, "content": "compile", "status": "start", "kind": "user", "time": time}),
        ),
        frame(
            "#data",
            json!({"workflow": "build.yml", "step": 0, "content": "built\n", "stream": "stdout", "time": time}),
        ),
        frame(
            "#control",
            json!({"workflow": "lint.yml", "step": 0, "content": "lint", "status": "start", "kind": "user", "time": time}),
        ),
        frame(
            "#data",
            json!({"workflow": "lint.yml", "step": 0, "content": "bad message\n", "stream": "stderr", "time": time}),
        ),
        frame(
            "#control",
            json!({"workflow": "lint.yml", "step": 0, "content": "lint", "status": "end", "outcome": "failed", "time": time}),
        ),
        frame(
            "#control",
            json!({"workflow": "build.yml", "step": 0, "content": "compile", "status": "end", "outcome": "success", "time": time}),
        ),
    ];
    for frame in frames {
        websocket.send(frame).await.unwrap();
    }
    let _ = websocket.close(None).await;
}

async fn server(spindle: Option<&'static str>) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let seen = Arc::clone(&seen);
            tokio::spawn(async move {
                let mut peeked = [0_u8; 2048];
                let size = socket.peek(&mut peeked).await.unwrap();
                let head = String::from_utf8_lossy(&peeked[..size]).into_owned();
                let path = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                seen.lock().unwrap().push(path.clone());
                if head.to_ascii_lowercase().contains("upgrade: websocket") {
                    stream_logs(socket).await;
                    return;
                }
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    headers.push(socket.read_u8().await.unwrap());
                }
                let body = answer(&path, spindle).to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            });
        }
    });
    Server { url, requests }
}

async fn tangled(server: &Server, spindle: bool, args: &[&str]) -> std::process::Output {
    let storage = tempfile::tempdir().unwrap();
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_tangled"));
    command
        .args([
            "--appview",
            &server.url,
            "-R",
            "did:plc:repo",
            "--no-pager",
            "--color",
            "never",
        ])
        .args(args)
        .env_remove("TANGLED_REPO")
        .env_remove("TANGLED_SPINDLE_URL")
        .env("TANGLED_CACHE_DIR", storage.path())
        .env("TANGLED_CONFIG_DIR", storage.path())
        .env("TANGLED_STATE_DIR", storage.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if spindle {
        command.args(["--spindle-url", &server.url]);
    }
    let child = command.spawn().unwrap();
    timeout(Duration::from_secs(20), child.wait_with_output())
        .await
        .unwrap()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[tokio::test]
async fn list_pages_until_the_limit() {
    let server = server(None).await;
    let output = tangled(
        &server,
        true,
        &["pipelines", "list", "-L", "3", "-t", "push,manual"],
    )
    .await;
    assert!(output.status.success(), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    let ids: Vec<&str> = stdout
        .lines()
        .map(|line| line.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(ids, ["p4", "p1", "p2"], "{stdout}");
    assert!(
        stdout.lines().nth(1).unwrap().contains("1/2  ✗  failed"),
        "{stdout}"
    );
    assert!(stdout.contains(" ae47abd5 "), "{stdout}");
    assert!(stdout.contains(" ae99abd5 "), "{stdout}");

    let requests = server.requests.lock().unwrap().clone();
    let queries: Vec<&String> = requests
        .iter()
        .filter(|path| path.contains("queryPipelines"))
        .collect();
    assert_eq!(queries.len(), 2, "{requests:?}");
    assert!(queries[0].contains("limit=3"), "{}", queries[0]);
    assert!(
        queries[0].contains("triggers=org.tangled.event.push"),
        "{}",
        queries[0]
    );
    assert!(
        queries[0].contains("triggers=org.tangled.ci.trigger.manual"),
        "{}",
        queries[0]
    );
    assert!(queries[1].contains("cursor=3%3A4"), "{}", queries[1]);
}

#[tokio::test]
async fn list_prints_json() {
    let server = server(None).await;
    let output = tangled(
        &server,
        true,
        &["pipelines", "list", "-L", "1", "-F", "json"],
    )
    .await;
    assert!(output.status.success(), "{}", text(&output.stderr));
    let pipelines: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(pipelines.as_array().unwrap().len(), 1);
    assert_eq!(pipelines[0]["id"], "p4");
}

#[tokio::test]
async fn view_shows_the_workflows() {
    let server = server(None).await;
    let output = tangled(&server, true, &["pipelines", "view", "p1"]).await;
    assert!(output.status.success(), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    assert!(stdout.starts_with("pipeline p1 ✗ failed\n"), "{stdout}");
    assert!(stdout.contains(&format!("commit   {COMMIT}")), "{stdout}");
    assert!(
        stdout.contains("✗ failed   lint.yml   1m 39s  The step exited with code 1."),
        "{stdout}"
    );
    assert!(
        stdout.contains("/owner.test/repo/pipelines/p1/workflow/build.yml"),
        "{stdout}"
    );
}

#[tokio::test]
async fn logs_prefix_each_workflow_and_report_failures() {
    let server = server(None).await;
    let output = tangled(&server, true, &["pipelines", "logs", "p1", "--exit-status"]).await;
    let stdout = text(&output.stdout);
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stdout}\n{stderr}");
    assert_eq!(
        stdout,
        "build.yml │ ▸ compile\n\
         build.yml │ built\n\
         lint.yml  │ ▸ lint\n\
         lint.yml  │ bad message\n\
         lint.yml  │ ✗ lint failed\n\
         build.yml │ ✓ compile\n"
    );
    assert!(
        stderr.contains("pipeline p1: build.yml success, lint.yml failed"),
        "{stderr}"
    );
    assert!(
        stderr.contains("workflow lint.yml of pipeline p1 ended with status failed"),
        "{stderr}"
    );
    let requests = server.requests.lock().unwrap().clone();
    let socket = requests
        .iter()
        .find(|path| path.contains("subscribePipelineLogs"))
        .unwrap();
    assert!(socket.contains("pipeline=p1"), "{socket}");
    assert!(!socket.contains("workflows="), "{socket}");
}

#[tokio::test]
async fn logs_of_one_workflow_have_no_prefix() {
    let server = server(None).await;
    let output = tangled(
        &server,
        true,
        &["pipelines", "logs", "p1", "-w", "lint.yml"],
    )
    .await;
    assert!(output.status.success(), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    assert!(stdout.starts_with("▸ compile\n"), "{stdout}");
    let requests = server.requests.lock().unwrap().clone();
    let socket = requests
        .iter()
        .find(|path| path.contains("subscribePipelineLogs"))
        .unwrap();
    assert!(socket.contains("workflows=lint.yml"), "{socket}");
}

#[tokio::test]
async fn logs_name_the_workflows_when_one_is_missing() {
    let server = server(None).await;
    let output = tangled(
        &server,
        true,
        &["pipelines", "logs", "p1", "-w", "nope.yml"],
    )
    .await;
    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("pipeline p1 has no workflow `nope.yml`"),
        "{stderr}"
    );
    assert!(
        stderr.contains("its workflows are build.yml, lint.yml"),
        "{stderr}"
    );
}

#[tokio::test]
async fn a_repo_with_no_spindle_gets_a_hint() {
    let server = server(None).await;
    let output = tangled(&server, false, &["pipelines", "list"]).await;
    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(stderr.contains("has no spindle"), "{stderr}");
    assert!(stderr.contains("hint: set a spindle"), "{stderr}");
}

#[tokio::test]
async fn the_spindle_in_the_manifest_is_used() {
    let server = server(Some("did:web:localhost%3A1")).await;
    let output = tangled(&server, false, &["pipelines", "list"]).await;
    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("localhost:1") || stderr.contains("could not reach"),
        "{stderr}"
    );
    assert!(
        stderr.contains("hint: the spindle of this repository could not be reached"),
        "{stderr}"
    );
}

#[tokio::test]
async fn a_pull_from_a_fork_names_the_fork() {
    let server = server(None).await;
    let output = tangled(&server, true, &["pipelines", "view", "pr1"]).await;
    assert!(output.status.success(), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    assert!(stdout.contains("ref      main\n"), "{stdout}");
    assert!(
        stdout.contains("source   owner.test/repo:fix-lint\n"),
        "{stdout}"
    );
    let requests = server.requests.lock().unwrap().clone();
    assert!(
        requests
            .iter()
            .any(|path| path.contains("getRepoByRepoDid") && path.contains("did%3Aplc%3Afork")),
        "{requests:?}"
    );
}
