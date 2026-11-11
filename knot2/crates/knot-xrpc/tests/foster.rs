mod common;

use common::World;
use http::StatusCode;

const SECRET: &str = "foster-pearl";
const OWNER: &str = "did:plc:boltfulboy";
const REPO: &str = "did:plc:feralpearl";
const TICKETS: &str = "org.tangled.track.ticket";

fn ticket(title: &str) -> serde_json::Value {
    serde_json::json!({
        "$type": TICKETS,
        "title": { "$type": "org.tangled.markup.markdown#inline", "text": title },
        "state": "feral",
        "createdAt": "1970-01-01T00:18:20Z",
        "x-tngl-editor": OWNER,
    })
}

fn seed(records: serde_json::Value, deletes: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "repoDid": REPO,
        "manifest": {
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": OWNER, "name": "boltfulboy" },
        },
        "records": records,
        "deletes": deletes,
    })
}

async fn post_seed(world: &World, body: serde_json::Value) -> serde_json::Value {
    let (status, raw) = common::post_raw(
        world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        common::basic_auth("admin", SECRET),
        body,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&raw));
    serde_json::from_slice(&raw).unwrap()
}

async fn versions(world: &World, rkey: &str) -> serde_json::Value {
    common::get_json(
        world,
        &format!(
            "/xrpc/org.tangled.repo.listRecordVersions?uri={}",
            common::percent_encode(&format!("at://{REPO}/{TICKETS}/{rkey}"))
        ),
    )
    .await
}

#[tokio::test]
async fn seeded_records_and_erases_read_back() {
    let world = World::fostering(SECRET);
    let record = |rkey: &str, created_at: i64| {
        serde_json::json!({
            "collection": TICKETS,
            "rkey": rkey,
            "author": OWNER,
            "createdAt": created_at,
            "record": ticket(&format!("pearl {rkey}")),
        })
    };
    let body = seed(
        serde_json::json!([record("1", 1100), record("2", 1200)]),
        serde_json::json!([{ "collection": TICKETS, "rkey": "2" }]),
    );
    let seeded = post_seed(&world, body).await;
    assert_eq!(seeded["did"], REPO);
    let results = seeded["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert!(
        results.iter().all(|result| result.get("error").is_none()),
        "{results:?}"
    );

    let listed = common::get_json(
        &world,
        &format!("/xrpc/com.atproto.repo.listRecords?repo={REPO}&collection={TICKETS}"),
    )
    .await;
    let records = listed["records"].as_array().unwrap();
    assert_eq!(records.len(), 2, "a deleted record reads as its tombstone");
    let fetched = common::get_json(
        &world,
        &format!("/xrpc/com.atproto.repo.getRecord?repo={REPO}&collection={TICKETS}&rkey=1"),
    )
    .await;
    assert_eq!(fetched["value"]["state"], "feral", "served verbatim");
    assert_eq!(fetched["value"]["x-tngl-editor"], OWNER);

    let kept = versions(&world, "1").await;
    assert_eq!(kept["total"], 1);
    assert_eq!(
        kept["versions"][0]["createdAt"],
        "1970-01-01T00:18:20.000000Z"
    );
    assert_eq!(kept["versions"][0]["editor"], OWNER);
    let erased = versions(&world, "2").await;
    assert_eq!(erased["total"], 2);
    assert_eq!(
        erased["versions"][0]["createdAt"],
        "1970-01-01T00:20:00.000000Z"
    );
    assert!(erased["versions"][1].get("cid").is_none(), "{erased}");

    let again = post_seed(
        &world,
        seed(
            serde_json::json!([record("1", 1100)]),
            serde_json::json!([]),
        ),
    )
    .await;
    assert!(
        again["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|result| result.get("error").is_none()),
        "{again}"
    );
    assert_eq!(
        versions(&world, "1").await["total"],
        1,
        "a re-seed is a no-op"
    );
}
