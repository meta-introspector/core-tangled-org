use std::process::Stdio;
use std::time::Duration;

use futures::SinkExt as _;
use futures::StreamExt as _;
use serde_json::json;
use tokio::io::AsyncBufReadExt as _;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::time::timeout;

static PROCESS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn appview() -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                headers.push(socket.read_u8().await.unwrap());
            }
            let request = String::from_utf8_lossy(&headers);
            let body = if request.contains("blue.microcosm.identity.resolveMiniDoc") {
                json!({"did": "did:plc:owner", "handle": "owner.test", "pds": "https://pds.test"})
            } else {
                assert!(
                    request.contains("org.tangled.repo.getRepoByRepoDid"),
                    "{request}"
                );
                json!({
                "uri": "at://did:plc:repo/org.tangled.repo.manifest/self",
                "cid": "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm",
                "value": {
                    "$type": "org.tangled.repo.manifest",
                    "declaration": {"owner": "did:plc:owner", "name": "repo"},
                    "createdAt": "2026-11-23T12:00:00.000Z"
                }
                })
            }
            .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (endpoint, task)
}

fn start(
    appview: &str,
    jetstream: &str,
    args: &[&str],
) -> (tokio::process::Child, tempfile::TempDir) {
    let storage = tempfile::tempdir().unwrap();
    let child = tokio::process::Command::new(env!("CARGO_BIN_EXE_tangled"))
        .args([
            "--appview",
            appview,
            "-R",
            "did:plc:repo",
            "event",
            "listen",
            "--jetstream",
            jetstream,
        ])
        .args(args)
        .env_remove("TANGLED_REPO")
        .env_remove("TANGLED_JETSTREAM")
        .env("TANGLED_CACHE_DIR", storage.path())
        .env("TANGLED_CONFIG_DIR", storage.path())
        .env("TANGLED_STATE_DIR", storage.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    (child, storage)
}

fn event(time: i64) -> serde_json::Value {
    json!({
        "kind": "commit", "did": "did:plc:repo", "time_us": time,
        "commit": {"rev": "3lbj3vcz4g22a", "operation": "delete", "collection": "org.tangled.track.ticket", "rkey": "1"}
    })
}

#[tokio::test]
async fn prints_ndjson_and_exits_after_the_requested_count() {
    let _guard = PROCESS.lock().await;
    for count in [1, 2] {
        let (appview, appview_task) = appview().await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("ws://{}", listener.local_addr().unwrap());
        let (child, _storage) = if count == 1 {
            start(&appview, &endpoint, &[])
        } else {
            start(&appview, &endpoint, &["--count", "2"])
        };
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut websocket = tokio_tungstenite::accept_async(socket).await.unwrap();
            for time in 1..=count {
                websocket
                    .send(tokio_tungstenite::tungstenite::Message::Text(
                        event(time).to_string().into(),
                    ))
                    .await
                    .unwrap();
            }
            let _ = websocket.next().await;
        });
        let output = timeout(Duration::from_secs(15), child.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let records: Vec<serde_json::Value> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(records, (1..=count).map(event).collect::<Vec<_>>());
        server.await.unwrap();
        appview_task.abort();
    }
}

#[tokio::test]
async fn timeout_exits_with_status_eight_and_disconnects() {
    let _guard = PROCESS.lock().await;
    let (appview, appview_task) = appview().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (child, _storage) = start(
        &appview,
        &format!("ws://{}", listener.local_addr().unwrap()),
        &["--timeout", "2"],
    );
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut websocket = tokio_tungstenite::accept_async(socket).await.unwrap();
        timeout(Duration::from_secs(10), websocket.next())
            .await
            .unwrap();
    });
    let output = timeout(Duration::from_secs(15), child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(8),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("event listener timed out"));
    server.await.unwrap();
    appview_task.abort();
}

#[tokio::test]
async fn follow_flushes_each_record_and_handles_a_closed_pipe() {
    let _guard = PROCESS.lock().await;
    let (appview, appview_task) = appview().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (mut child, _storage) = start(
        &appview,
        &format!("ws://{}", listener.local_addr().unwrap()),
        &["--follow"],
    );
    let (socket, _) = timeout(Duration::from_secs(10), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let mut websocket = tokio_tungstenite::accept_async(socket).await.unwrap();
    let mut stdout = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
    websocket
        .send(tokio_tungstenite::tungstenite::Message::Text(
            event(1).to_string().into(),
        ))
        .await
        .unwrap();
    let line = timeout(Duration::from_secs(5), stdout.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&line).unwrap(),
        event(1)
    );
    drop(stdout);
    websocket
        .send(tokio_tungstenite::tungstenite::Message::Text(
            event(2).to_string().into(),
        ))
        .await
        .unwrap();
    assert!(
        timeout(Duration::from_secs(5), child.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    appview_task.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn ctrl_c_stops_following() {
    let _guard = PROCESS.lock().await;
    let (appview, appview_task) = appview().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (mut child, _storage) = start(
        &appview,
        &format!("ws://{}", listener.local_addr().unwrap()),
        &["--follow"],
    );
    let (socket, _) = timeout(Duration::from_secs(10), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let mut websocket = tokio_tungstenite::accept_async(socket).await.unwrap();
    assert!(
        tokio::process::Command::new("kill")
            .args(["-INT", &child.id().unwrap().to_string()])
            .status()
            .await
            .unwrap()
            .success()
    );
    assert!(
        timeout(Duration::from_secs(5), child.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    let _ = timeout(Duration::from_secs(5), websocket.next())
        .await
        .unwrap();
    appview_task.abort();
}
