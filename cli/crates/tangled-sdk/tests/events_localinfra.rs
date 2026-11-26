#![cfg(feature = "events")]

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::TryStreamExt as _;
use serde_json::json;
use tangled::Events as _;
use tangled::events;
use tokio::sync::broadcast;
use tokio::time::timeout;

const PDS: &str = "https://pds.tngl.boltless.dev";
const KNOT: &str = "https://knot2.tngl.boltless.dev";
const BOBBIN: &str = "https://bobbin.tngl.boltless.dev";
const JETSTREAM: &str = "wss://hydrant.tngl.boltless.dev/subscribe";
const REPO: &str = "did:plc:35vbwlqbtciobm5emdvgg7by";

struct Localinfra {
    http: reqwest::Client,
    session: String,
}

async fn json_response(request: reqwest::RequestBuilder) -> serde_json::Value {
    let response = request.send().await.unwrap();
    let status = response.status();
    let body = response.text().await.unwrap();
    assert!(status.is_success(), "{status}: {body}");
    serde_json::from_str(&body).unwrap()
}

impl Localinfra {
    async fn login() -> Self {
        let pem = std::fs::read(
            std::env::var("SSL_CERT_FILE").expect("set SSL_CERT_FILE to localinfra/certs/root.crt"),
        )
        .unwrap();
        let http = reqwest::Client::builder()
            .add_root_certificate(reqwest::Certificate::from_pem(&pem).unwrap())
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap();
        let login = json_response(
            http.post(format!("{PDS}/xrpc/com.atproto.server.createSession"))
                .json(&json!({"identifier": "bob.pds.tngl.boltless.dev", "password": "password"})),
        )
        .await;
        Self {
            http,
            session: login["accessJwt"].as_str().unwrap().into(),
        }
    }

    async fn token(&self, audience: &str, method: &str) -> String {
        json_response(
            self.http
                .get(format!("{PDS}/xrpc/com.atproto.server.getServiceAuth"))
                .bearer_auth(&self.session)
                .query(&[("aud", audience), ("lxm", method)]),
        )
        .await["token"]
            .as_str()
            .unwrap()
            .into()
    }

    async fn write(&self, method: &str, mut input: serde_json::Value) -> serde_json::Value {
        input["repo"] = json!(REPO);
        let token = self.token(REPO, method).await;
        json_response(
            self.http
                .post(format!("{KNOT}/xrpc/{method}"))
                .bearer_auth(token)
                .json(&input),
        )
        .await
    }

    async fn create(
        &self,
        collection: tangled::events::Collection,
        record: serde_json::Value,
    ) -> serde_json::Value {
        self.write(
            "com.atproto.repo.createRecord",
            json!({"collection": collection.nsid(), "record": record}),
        )
        .await
    }

    async fn update(
        &self,
        written: &serde_json::Value,
        mut record: serde_json::Value,
    ) -> serde_json::Value {
        let uri = tangled::AtUri::new(written["uri"].as_str().unwrap()).unwrap();
        record.as_object_mut().unwrap().remove("x-tngl-editor");
        self.write(
            "com.atproto.repo.putRecord",
            json!({
                "collection": uri.collection().unwrap().as_str(),
                "rkey": uri.rkey().unwrap().as_str(),
                "swapRecord": written["cid"],
                "record": record
            }),
        )
        .await
    }

    async fn delete(&self, written: &serde_json::Value) {
        let uri = tangled::AtUri::new(written["uri"].as_str().unwrap()).unwrap();
        self.write(
            "com.atproto.repo.deleteRecord",
            json!({
                "collection": uri.collection().unwrap().as_str(),
                "rkey": uri.rkey().unwrap().as_str(),
                "swapRecord": written["cid"]
            }),
        )
        .await;
    }

    async fn wait_for_ticket(&self, uri: &str) {
        timeout(Duration::from_secs(30), async {
            loop {
                let response = self
                    .http
                    .get(format!("{BOBBIN}/xrpc/org.tangled.track.getTicketView"))
                    .query(&[("uri", uri)])
                    .send()
                    .await
                    .unwrap();
                if response.status().is_success() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .expect("bobbin must index the new ticket")
    }

    async fn push(&self, dir: &Path, refspec: &str) {
        let token = self
            .token(
                "did:web:knot2.tngl.boltless.dev",
                "org.tangled.git.receivePack",
            )
            .await;
        let output = std::process::Command::new("git")
            .current_dir(dir)
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "http.extraHeader")
            .env(
                "GIT_CONFIG_VALUE_0",
                format!("Authorization: Bearer {token}"),
            )
            .env("GIT_SSL_CAINFO", std::env::var("SSL_CERT_FILE").unwrap())
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["push", "-q", &format!("{KNOT}/{REPO}"), refspec])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git push: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn ticket_record(title: &str) -> serde_json::Value {
    json!({
        "$type": tangled::events::Collection::Ticket.nsid(),
        "title": {"$type": "org.tangled.markup.markdown#inline", "text": title},
        "state": "open", "createdAt": jacquard_common::types::string::Datetime::now()
    })
}

fn repo() -> tangled::models::Repo {
    tangled::models::Repo {
        did: tangled::Did::new_owned(REPO).unwrap(),
        owner: None,
        name: "empty-repo".into(),
        uri: tangled::AtUri::new_owned(format!("at://{REPO}/org.tangled.repo.manifest/self"))
            .unwrap(),
        cid: None,
        knot: None,
        spindle: None,
        description: None,
        manifest: serde_json::Value::Null,
    }
}

async fn next(stream: &mut tangled::events::EventStream) -> tangled::events::JetstreamMessage {
    timeout(Duration::from_secs(20), stream.try_next())
        .await
        .expect("event should arrive")
        .unwrap()
        .expect("subscription should stay open")
}

async fn expect_record(
    stream: &mut tangled::events::EventStream,
    written: &serde_json::Value,
    operation: &str,
) -> tangled::events::JetstreamMessage {
    let event = next(stream).await;
    assert_eq!(
        events::uri(&event).unwrap().unwrap().as_str(),
        written["uri"].as_str().unwrap()
    );
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(value["commit"]["operation"], operation);
    if operation != "delete" {
        assert_eq!(value["commit"]["cid"], written["cid"]);
    }
    event
}

async fn proxy() -> (String, broadcast::Sender<()>, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("ws://{}", listener.local_addr().unwrap());
    let (disconnect, _) = broadcast::channel(1);
    let control = disconnect.clone();
    let task = tokio::spawn(async move {
        loop {
            let (mut downstream, _) = listener.accept().await.unwrap();
            let mut upstream = tokio::net::TcpStream::connect("127.0.0.1:52584")
                .await
                .unwrap();
            let mut stop = control.subscribe();
            tokio::select! {
                _ = tokio::io::copy_bidirectional(&mut downstream, &mut upstream) => {},
                _ = stop.recv() => {},
            }
        }
    });
    (endpoint, disconnect, task)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=SDK events test",
            "-c",
            "user.email=sdk-events@example.test",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the seeded localinfra stack, its network namespace, and SSL_CERT_FILE"]
async fn localinfra_records_refs_replay_and_reconnection() {
    let infra = Localinfra::login().await;
    let start = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_micros(),
    )
    .unwrap();
    let mut repository = repo()
        .events()
        .endpoint(JETSTREAM)
        .unwrap()
        .cursor(start)
        .unwrap()
        .subscribe()
        .await
        .unwrap();
    let mut record = ticket_record("SDK events integration");
    let mut written = infra
        .create(tangled::events::Collection::Ticket, record.clone())
        .await;
    let created = expect_record(&mut repository, &written, "create").await;
    let replay_cursor = events::cursor(&created);
    let uri = tangled::AtUri::new_owned(written["uri"].as_str().unwrap()).unwrap();
    infra.wait_for_ticket(uri.as_str()).await;
    let (endpoint, disconnect, proxy_task) = proxy().await;
    let mut ticket = tangled::events::Events::for_ticket(&uri)
        .unwrap()
        .endpoint(&endpoint)
        .unwrap()
        .retry_delay(Duration::from_millis(50))
        .unwrap()
        .subscribe()
        .await
        .unwrap();

    let unrelated = infra
        .create(
            tangled::events::Collection::Ticket,
            ticket_record("unrelated SDK event"),
        )
        .await;
    expect_record(&mut repository, &unrelated, "create").await;
    let label_key = format!("sdk-events-{start}");
    let label = infra
        .write(
            "com.atproto.repo.createRecord",
            json!({
                "collection": "org.tangled.label.definition", "rkey": label_key,
                "record": {
                    "$type": "org.tangled.label.definition", "name": label_key, "color": "#a855f7",
                    "createdAt": jacquard_common::types::string::Datetime::now()
                }
            }),
        )
        .await;
    record["title"]["text"] = json!("SDK event title changed");
    record["state"] = json!("closed");
    record["tangledLabels"] =
        json!([{"$type": "org.tangled.label.defs#labelToken", "key": label_key}]);
    written = infra.update(&written, record.clone()).await;
    expect_record(&mut repository, &written, "update").await;
    let changed = expect_record(&mut ticket, &written, "update").await;
    let typed = events::record::<lexicons::org_tangled::track::ticket::Ticket>(&changed)
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(&typed).unwrap()["title"]["text"],
        "SDK event title changed"
    );
    assert_eq!(serde_json::to_value(&typed).unwrap()["state"], "closed");
    assert_eq!(
        serde_json::to_value(&typed).unwrap()["tangledLabels"][0]["key"],
        label_key
    );

    let mut comment = infra.create(tangled::events::Collection::Comment, json!({
        "$type": tangled::events::Collection::Comment.nsid(),
        "subject": {"$type": "com.atproto.repo.strongRef", "uri": written["uri"], "cid": written["cid"]},
        "body": {"$type": "org.tangled.markup.markdown", "text": "SDK comment"}, "createdAt": jacquard_common::types::string::Datetime::now()
    })).await;
    let comment_event = expect_record(&mut repository, &comment, "create").await;
    expect_record(&mut ticket, &comment, "create").await;
    let mut comment_record: serde_json::Value = events::record(&comment_event).unwrap().unwrap();
    comment_record["body"]["text"] = json!("SDK comment edited");
    comment = infra.update(&comment, comment_record).await;
    expect_record(&mut repository, &comment, "update").await;
    expect_record(&mut ticket, &comment, "update").await;

    let reaction = infra.create(tangled::events::Collection::Reaction, json!({
        "$type": tangled::events::Collection::Reaction.nsid(), "subject": {"uri": comment["uri"], "cid": comment["cid"]},
        "reaction": "🎉", "createdAt": jacquard_common::types::string::Datetime::now()
    })).await;
    expect_record(&mut repository, &reaction, "create").await;
    expect_record(&mut ticket, &reaction, "create").await;

    disconnect.send(()).unwrap();
    infra.delete(&reaction).await;
    expect_record(&mut repository, &reaction, "delete").await;
    let resumed = timeout(Duration::from_secs(20), async {
        loop {
            let event = next(&mut ticket).await;
            if serde_json::to_value(&event).unwrap()["commit"]["operation"] == "delete" {
                break event;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        events::uri(&resumed).unwrap().unwrap().as_str(),
        reaction["uri"].as_str().unwrap()
    );
    infra.delete(&comment).await;
    expect_record(&mut repository, &comment, "delete").await;
    expect_record(&mut ticket, &comment, "delete").await;

    let mut replay = repo()
        .events()
        .endpoint(JETSTREAM)
        .unwrap()
        .cursor(replay_cursor)
        .unwrap()
        .collections([tangled::events::Collection::Ticket])
        .subscribe()
        .await
        .unwrap();
    let replayed = next(&mut replay).await;
    assert!(events::cursor(&replayed) >= replay_cursor);
    drop(replay);

    let dir = tempfile::tempdir().unwrap();
    let branch = format!("sdk-events-{start}");
    git(dir.path(), &["init", "-q", "--object-format=sha256"]);
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "SDK event base"],
    );
    let base = git(dir.path(), &["rev-parse", "HEAD"]);
    let refs_uri = format!("at://{REPO}/org.tangled.git.refs/self");
    infra
        .push(dir.path(), &format!("HEAD:refs/heads/{branch}"))
        .await;
    assert_eq!(
        events::uri(&next(&mut repository).await)
            .unwrap()
            .unwrap()
            .as_str(),
        refs_uri
    );
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "SDK event head"],
    );
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    for refspec in [
        format!("HEAD:refs/heads/{branch}"),
        format!("HEAD:refs/tags/{branch}"),
    ] {
        infra.push(dir.path(), &refspec).await;
        let event = next(&mut repository).await;
        let refs = events::record::<lexicons::org_tangled::git::refs::Refs>(&event)
            .unwrap()
            .unwrap();
        assert!(!refs.refs.is_empty());
        assert_eq!(events::uri(&event).unwrap().unwrap().as_str(), refs_uri);
    }

    let blob_token = infra.token(REPO, "com.atproto.repo.uploadBlob").await;
    let blob = json_response(
        infra
            .http
            .post(format!("{KNOT}/xrpc/com.atproto.repo.uploadBlob"))
            .bearer_auth(blob_token)
            .header("content-type", "text/plain")
            .body("SDK artifact"),
    )
    .await;
    let artifact = infra.create(tangled::events::Collection::Artifact, json!({
        "$type": tangled::events::Collection::Artifact.nsid(), "subject": {"$type": "org.tangled.git.oid", "oid": head},
        "name": "sdk-events.txt", "createdAt": jacquard_common::types::string::Datetime::now(), "artifact": blob["blob"]
    })).await;
    let event = expect_record(&mut repository, &artifact, "create").await;
    let decoded = events::record::<lexicons::org_tangled::repo::artifact::Artifact>(&event)
        .unwrap()
        .unwrap();
    assert_eq!(decoded.name.as_str(), "sdk-events.txt");
    infra.delete(&artifact).await;
    expect_record(&mut repository, &artifact, "delete").await;

    record["state"] = json!("open");
    record["targetBranch"] = json!(branch);
    written = infra.update(&written, record).await;
    expect_record(&mut repository, &written, "update").await;
    expect_record(&mut ticket, &written, "update").await;
    let patch = infra.write("org.tangled.review.submitPatch", json!({"patch": {
        "ticket": uri.rkey().unwrap().as_str(), "base": {"oid": base}, "head": {"oid": head},
        "sourceRepo": REPO, "sourceBranch": branch
    }})).await;
    expect_record(&mut repository, &patch, "create").await;
    expect_record(&mut ticket, &patch, "create").await;
    infra.delete(&patch).await;
    expect_record(&mut repository, &patch, "delete").await;
    expect_record(&mut ticket, &patch, "delete").await;

    for refspec in [
        format!(":refs/tags/{branch}"),
        format!(":refs/heads/{branch}"),
    ] {
        infra.push(dir.path(), &refspec).await;
        assert_eq!(
            events::uri(&next(&mut repository).await)
                .unwrap()
                .unwrap()
                .as_str(),
            refs_uri
        );
    }
    infra.delete(&written).await;
    expect_record(&mut repository, &written, "delete").await;
    expect_record(&mut ticket, &written, "delete").await;
    infra.delete(&unrelated).await;
    expect_record(&mut repository, &unrelated, "delete").await;
    infra.delete(&label).await;
    drop(ticket);
    drop(repository);
    proxy_task.abort();
}
