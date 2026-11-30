mod common;

use std::sync::Arc;

use common::{World, basic_auth, git_router, nsid, owner, post_authed, serve_router};
use http::StatusCode;
use knot_runtime::{HttpLimits, ReqwestHttp};
use knot_types::{RepoDid, RepoName, RepoRkey};
use tower::ServiceExt as _;

const SECRET: &str = "foster-pearl";
const OWNER: &str = "did:plc:boltfulboy";
const REPO: &str = "did:plc:feralpearl";
const TICKETS: &str = "org.tangled.track.ticket";

fn repo_did() -> RepoDid {
    RepoDid::new(REPO).unwrap()
}

fn ticket(
    rkey: &str,
    created_at: i64,
    title: &str,
    blob: Option<&serde_json::Value>,
) -> serde_json::Value {
    let mut record = serde_json::json!({
        "$type": TICKETS,
        "title": { "$type": "org.tangled.markup.markdown#inline", "text": title },
        "state": "open",
        "createdAt": "1970-01-01T00:18:20Z",
        "x-tngl-editor": OWNER,
    });
    if let Some(blob) = blob {
        record["attachment"] = blob.clone();
    }
    serde_json::json!({ "collection": TICKETS, "rkey": rkey, "author": OWNER, "createdAt": created_at, "record": record })
}

async fn seed(world: &World, records: serde_json::Value, deletes: serde_json::Value) {
    let (status, body) = common::post_raw(
        world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        basic_auth("admin", SECRET),
        serde_json::json!({
            "repoDid": REPO,
            "manifest": {
                "$type": "org.tangled.repo.manifest",
                "declaration": { "owner": OWNER, "name": "feralpearl" },
            },
            "records": records,
            "deletes": deletes,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(
        body["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|result| result.get("error").is_none()),
        "{body}"
    );
}

async fn upload_blob(world: &World, bytes: &[u8]) -> serde_json::Value {
    let mut request = http::Request::post(format!(
        "/xrpc/org.tangled.temp.server.uploadBlob?repoDid={REPO}"
    ))
    .header(http::header::CONTENT_TYPE, "application/x-whelk-report")
    .body(axum::body::Body::from(bytes.to_vec()))
    .unwrap();
    request.headers_mut().extend(basic_auth("admin", SECRET));
    let response = world.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice::<serde_json::Value>(&body).unwrap()["blob"].clone()
}

fn versions_path(rkey: &str) -> String {
    format!(
        "/xrpc/org.tangled.repo.listRecordVersions?uri={}",
        common::percent_encode(&format!("at://{REPO}/{TICKETS}/{rkey}"))
    )
}

type Unmarked = Arc<std::sync::Mutex<Vec<serde_json::Value>>>;

async fn serve_slingshot() -> (std::net::SocketAddr, Unmarked) {
    let unmarked = Unmarked::default();
    let seen = Arc::clone(&unmarked);
    let addr = serve_router(axum::Router::new().route(
        "/xrpc/org.tangled.foster.unmarkLiarAccount",
        axum::routing::post(move |headers: http::HeaderMap| async move {
            use base64::Engine as _;
            let token = headers[http::header::AUTHORIZATION]
                .to_str()
                .unwrap()
                .strip_prefix("Bearer ")
                .unwrap();
            let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(token.split('.').nth(1).unwrap())
                .unwrap();
            seen.lock()
                .unwrap()
                .push(serde_json::from_slice(&claims).unwrap());
            axum::Json(serde_json::json!({ "unmarked": true }))
        }),
    ))
    .await;
    (addr, unmarked)
}

fn upgrading(slingshot: std::net::SocketAddr) -> World {
    let outbound = ReqwestHttp::new(HttpLimits {
        block_private_addresses: false,
        ..HttpLimits::default()
    })
    .unwrap();
    let upgrade = World::pulling(
        Arc::new(outbound),
        knot_atproto::Slingshot::new(format!("http://{slingshot}").parse().unwrap()).unwrap(),
    );
    upgrade.layout.create(&repo_did()).unwrap();
    upgrade.register(
        &repo_did(),
        &RepoName::new("feralpearl").unwrap(),
        &RepoRkey::new("feralpearl").unwrap(),
    );
    upgrade
}

/// Triggers the import and waits for its session to end; the job sidecar if one is left.
async fn hand_over(upgrade: &World, foster: std::net::SocketAddr) -> Option<serde_json::Value> {
    let (status, body) = post_authed(
        upgrade,
        &nsid("org.tangled.temp.server.handoverRepo"),
        &owner(),
        serde_json::json!({ "repoDid": REPO, "fosterUrl": format!("http://{foster}") }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let job = upgrade
        .layout
        .repo_path(&repo_did())
        .unwrap()
        .join("tangled.handover.json");
    let read = || {
        std::fs::read(&job)
            .ok()
            .map(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).unwrap())
    };
    for _ in 0..400 {
        let idle = upgrade
            .state
            .handover_sessions
            .acquire(&repo_did())
            .is_some();
        if idle {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    read()
}

#[tokio::test]
async fn a_handover_replays_the_foster_chain_and_the_foster_keeps_hosting() {
    let foster = World::fostering_with_grace(SECRET);
    seed(
        &foster,
        serde_json::json!([
            ticket("1", 1100, "first", None),
            ticket("2", 1150, "doomed", None)
        ]),
        serde_json::json!([]),
    )
    .await;
    let blob = upload_blob(&foster, b"a feral pearl's report").await;
    seed(
        &foster,
        serde_json::json!([ticket("1", 1200, "second", Some(&blob))]),
        serde_json::json!([{ "collection": TICKETS, "rkey": "2" }]),
    )
    .await;

    let (slingshot, unmarked) = serve_slingshot().await;
    let upgrade = upgrading(slingshot);
    let foster_addr = serve_router(git_router(&foster)).await;
    let left = hand_over(&upgrade, foster_addr).await;
    assert!(left.is_some(), "the job waits for the plc document");
    assert!(
        unmarked.lock().unwrap().is_empty(),
        "nothing unmarks before plc points here"
    );

    upgrade.settle_plc(&repo_did());
    let left = hand_over(&upgrade, foster_addr).await;
    assert!(left.is_none(), "the job finished: {left:?}");

    for rkey in ["1", "2"] {
        let home = common::get_json(&upgrade, &versions_path(rkey)).await;
        let away = common::get_json(&foster, &versions_path(rkey)).await;
        assert_eq!(home["total"], 2, "{home}");
        for (home, away) in home["versions"]
            .as_array()
            .unwrap()
            .iter()
            .zip(away["versions"].as_array().unwrap())
        {
            assert_eq!(home["createdAt"], away["createdAt"]);
            assert_eq!(home.get("cid"), away.get("cid"));
        }
    }
    let cid = common::blob_cid_of(&blob["ref"]["$link"]);
    let (status, _, bytes) = common::get(
        &upgrade,
        &format!("/xrpc/com.atproto.sync.getBlob?did={REPO}&cid={cid}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&bytes[..], b"a feral pearl's report");

    assert!(
        matches!(
            foster.state.index.owner_of(&repo_did()),
            knot_index::Resolved::Ready(Some(_))
        ),
        "the foster still hosts the repo after the import"
    );
    let unmarked = unmarked.lock().unwrap();
    assert_eq!(unmarked.len(), 1, "{unmarked:?}");
    assert_eq!(unmarked[0]["iss"], REPO);
    assert_eq!(unmarked[0]["lxm"], "org.tangled.foster.unmarkLiarAccount");
}
