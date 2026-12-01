mod common;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use common::{World, basic_auth, get_json, serve_router};
use http::StatusCode;
use knot_cob::CobStore;
use knot_cobs::RepoRegistryCob;
use knot_runtime::{K256Signer, OsEntropy, Signer as _};
use knot_types::{KnotId, KnotServiceUrl, ObjectFormat, RepoDid, UnixSeconds};

const FOSTER_SECRET: &str = "foster-pearl";
const FOSTER_OWNER: &str = "did:plc:boltfulboy";
const REPO: &str = "did:plc:feralpearl";
const COLLECTION: &str = "org.tangled.track.ticket";
const RKEY: &str = "1";
const ACK_PATH: &str = "/xrpc/org.tangled.temp.server.ackHandover";
const ORIGIN_DID: &str = "did:web:origin.test";
const ACK_CONTEXT: &str = "org.tangled.temp.handover.ack.v1";

fn repo_did() -> RepoDid {
    RepoDid::new(REPO).unwrap()
}

fn ticket_record(text: &str) -> serde_json::Value {
    serde_json::json!({"collection": COLLECTION, "rkey": RKEY, "author": FOSTER_OWNER, "createdAt": 1100,
        "record": {"$type": COLLECTION,
            "title": {"$type": "org.tangled.markup.markdown#inline", "text": text},
            "state": "open", "createdAt": "1970-01-01T00:18:20Z", "x-tngl-editor": FOSTER_OWNER}})
}

async fn post_seed(world: &World, records: serde_json::Value) -> (StatusCode, serde_json::Value) {
    let (status, body) = common::post_raw(
        world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        basic_auth("admin", FOSTER_SECRET),
        serde_json::json!({
            "repoDid": REPO, "records": records,
            "manifest": {"$type": "org.tangled.repo.manifest",
                "declaration": { "owner": FOSTER_OWNER, "name": "feralpearl" }},
        }),
    )
    .await;
    let parsed = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
    (status, parsed)
}

async fn seed_foster_record(world: &World) {
    let (status, body) =
        post_seed(world, serde_json::json!([ticket_record("a feral pearl")])).await;
    assert_eq!(status, StatusCode::OK, "seed failed: {body}");
}

fn json_get(payload: serde_json::Value) -> axum::routing::MethodRouter {
    axum::routing::get(move || {
        let payload = payload.clone();
        async move { axum::Json(payload) }
    })
}

fn knot_origin(signer: &K256Signer, capabilities: &[&str]) -> axum::Router {
    let document = knot_atproto::knot_did_document(
        &KnotId::new(ORIGIN_DID).unwrap(),
        &signer.public_key(),
        &KnotServiceUrl::new("https://origin.test").unwrap(),
    );
    axum::Router::new()
        .route(
            "/xrpc/org.tangled.knot.describeKnot",
            json_get(serde_json::json!({"did": ORIGIN_DID, "capabilities": capabilities})),
        )
        .route("/.well-known/did.json", json_get(document))
}

fn knot_social_origin(signer: &K256Signer) -> axum::Router {
    knot_origin(signer, &["knot-social-writes"])
}

async fn serve_origin(world: &World, signer: &K256Signer) -> String {
    let path =
        format!("/xrpc/com.atproto.repo.getRecord?repo={REPO}&collection={COLLECTION}&rkey={RKEY}");
    let fetched = get_json(world, &path).await;
    let cid = fetched["cid"].as_str().unwrap().to_string();
    let origin = knot_social_origin(signer).route(
        "/xrpc/com.atproto.repo.getRecord",
        json_get(
            serde_json::json!({"uri": format!("at://{REPO}/{COLLECTION}/{RKEY}"),
            "cid": cid, "value": fetched["value"].clone()}),
        ),
    );
    format!("http://{}", serve_router(origin).await)
}

#[tokio::test]
async fn a_seed_declaring_sha256_mints_a_sha256_shadow_on_a_sha1_knot() {
    let world = World::fostering(FOSTER_SECRET);
    let (status, body) = common::post_raw(
        &world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        basic_auth("admin", FOSTER_SECRET),
        serde_json::json!({
            "repoDid": REPO, "records": [], "objectFormat": "sha256",
            "manifest": {"$type": "org.tangled.repo.manifest",
                "declaration": { "owner": FOSTER_OWNER, "name": "feralpearl" }},
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "seed failed: {body:?}");
    let shadow = world.layout.open(&repo_did()).unwrap();
    assert_eq!(shadow.object_format(), ObjectFormat::SHA256);
}

#[derive(serde::Serialize)]
struct AckSignedView<'a> {
    context: &'a str,
    #[serde(rename = "repoDid")]
    repo_did: &'a str,
    records: u64,
    #[serde(rename = "ackedAt")]
    acked_at: i64,
}

fn signed_ack(signer: &K256Signer, acked_at: i64) -> serde_json::Value {
    let view = AckSignedView {
        context: ACK_CONTEXT,
        repo_did: REPO,
        records: 1,
        acked_at,
    };
    let bytes = serde_ipld_dagcbor::to_vec(&view).unwrap();
    let signature = URL_SAFE_NO_PAD.encode(signer.sign(&bytes).as_bytes());
    serde_json::json!({"context": ACK_CONTEXT, "repoDid": REPO, "records": 1,
        "ackedAt": acked_at, "signature": signature})
}

async fn post_ack(world: &World, ack: serde_json::Value) -> (StatusCode, serde_json::Value) {
    let (status, body) = common::post_raw(world, ACK_PATH, http::HeaderMap::new(), ack).await;
    let parsed = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
    (status, parsed)
}

fn retired_at(world: &World) -> Option<i64> {
    let meta = knot_git::Repo::open(&world.state.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store.list::<RepoRegistryCob>().unwrap()[0];
    let (registry, _) = store.materialize::<RepoRegistryCob>(object).unwrap();
    registry
        .record_of(&repo_did())
        .and_then(|record| record.retired_at.map(UnixSeconds::get))
}

async fn seeded_origin() -> (World, K256Signer, String) {
    let foster = World::fostering_with_grace(FOSTER_SECRET);
    seed_foster_record(&foster).await;
    let signer = K256Signer::generate(&OsEntropy);
    let origin_url = serve_origin(&foster, &signer).await;
    foster.publish_plc_knot(REPO, &origin_url);
    (foster, signer, origin_url)
}

#[tokio::test]
async fn valid_ack_retires_shadow() {
    let (foster, signer, _) = seeded_origin().await;

    let (status, body) = post_ack(&foster, signed_ack(&signer, 1100)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        retired_at(&foster),
        Some(1100),
        "retiredAt follows the ack's ackedAt"
    );
}

#[tokio::test]
async fn retired_shadow_returns_409_to_further_seeds() {
    let (foster, signer, _) = seeded_origin().await;
    let (status, body) = post_ack(&foster, signed_ack(&signer, 1100)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = post_seed(
        &foster,
        serde_json::json!([ticket_record("a second pearl")]),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
}

#[tokio::test]
async fn forged_ack_rejected() {
    let (foster, _, _) = seeded_origin().await;

    let stranger = K256Signer::generate(&OsEntropy);
    let (status, _) = post_ack(&foster, signed_ack(&stranger, 1100)).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "the ack's signer isn't the foster key"
    );
    assert_eq!(
        retired_at(&foster),
        None,
        "a rejected ack doesn't retire the repo"
    );
}

#[tokio::test]
async fn plain_http_origin_off_loopback_rejected() {
    let (foster, signer, origin_url) = seeded_origin().await;
    let off_loopback = origin_url.replace("127.0.0.1", "foster.nel.pet");
    foster.publish_plc_knot(REPO, &off_loopback);

    let (status, body) = post_ack(&foster, signed_ack(&signer, 1100)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(
        retired_at(&foster),
        None,
        "no retire over plain http off loopback"
    );
}

#[tokio::test]
async fn data_url_origin_rejected() {
    let foster = World::fostering_with_grace(FOSTER_SECRET);
    foster.publish_plc_knot(REPO, "data:text/plain,a-knot");
    seed_foster_record(&foster).await;
    let signer = K256Signer::generate(&OsEntropy);

    let (status, body) = post_ack(&foster, signed_ack(&signer, 1100)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(
        retired_at(&foster),
        None,
        "a data url origin doesn't retire the shadow or panic the knot"
    );
}

#[tokio::test]
async fn pre_epoch_ack_rejected() {
    let (foster, signer, _) = seeded_origin().await;

    let (status, body) = post_ack(&foster, signed_ack(&signer, -1)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(
        retired_at(&foster),
        None,
        "a pre-epoch ackedAt can't retire anything"
    );
}

#[tokio::test]
async fn old_ack_after_newer_is_no_op() {
    let (foster, signer, _) = seeded_origin().await;

    let (status, body) = post_ack(&foster, signed_ack(&signer, 20)).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the newer ack retires first: {body}"
    );

    let (status, _) = post_ack(&foster, signed_ack(&signer, 10)).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "an old ack is a no-op, not an error"
    );
    assert_eq!(
        retired_at(&foster),
        Some(20),
        "an old ack can't retire a fresh shadow"
    );
}

#[tokio::test]
async fn replay_after_retire_returns_200() {
    let (foster, signer, _) = seeded_origin().await;

    let ack = signed_ack(&signer, 1100);
    let (status, body) = post_ack(&foster, ack.clone()).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the first ack retires the shadow: {body}"
    );

    let (status, _) = post_ack(&foster, ack).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a replay after retire is a 200, not an error"
    );
    assert_eq!(
        retired_at(&foster),
        Some(1100),
        "the replay doesn't move the retired state"
    );
}

#[tokio::test]
async fn seed_from_knot_social_origin_is_welcome() {
    let foster = World::fostering_with_grace(FOSTER_SECRET);
    let signer = K256Signer::generate(&OsEntropy);
    let origin = serve_router(knot_social_origin(&signer)).await;
    foster.publish_plc_knot(REPO, &format!("http://{origin}"));

    let (status, body) =
        post_seed(&foster, serde_json::json!([ticket_record("a feral pearl")])).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the PLC flip can point at the knot-social origin before the seed drain ends, so \
         seeding mustn't mind it: {body}"
    );
}

#[tokio::test]
async fn ack_from_origin_without_cobs_is_refused() {
    let foster = World::fostering_with_grace(FOSTER_SECRET);
    seed_foster_record(&foster).await;
    let signer = K256Signer::generate(&OsEntropy);
    let origin = serve_router(knot_origin(&signer, &[])).await;
    foster.publish_plc_knot(REPO, &format!("http://{origin}"));

    let (status, body) = post_ack(&foster, signed_ack(&signer, 1100)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["message"]
            .as_str()
            .is_some_and(|message| message.contains("doesn't serve COBs")),
        "the retire check lives at the ack, not the seed: {body}"
    );
    assert_eq!(
        retired_at(&foster),
        None,
        "a knot that can't serve the records can't retire the shadow"
    );
}

#[tokio::test]
async fn gc_takes_retired_repo_past_grace_window() {
    let (foster, signer, _) = seeded_origin().await;

    let (status, body) = post_ack(&foster, signed_ack(&signer, 0)).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "retire before the grace window: {body}"
    );

    foster.advance(std::time::Duration::from_secs(3_601));
    knot_xrpc::foster::gc_tick(&foster.state, &None).await;

    let meta = knot_git::Repo::open(&foster.state.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store.list::<RepoRegistryCob>().unwrap()[0];
    let (registry, _) = store.materialize::<RepoRegistryCob>(object).unwrap();
    assert!(
        registry.record_of(&repo_did()).is_none(),
        "the retired shadow is deregistered"
    );
    assert!(
        !foster.layout.repo_path(&repo_did()).unwrap().exists(),
        "the on-disk shadow is removed"
    );
    let tombstones = knot_xrpc::plc::deleted_dids(&meta).unwrap();
    assert!(
        !tombstones.contains(&repo_did()),
        "the repo is alive on the origin, so the retire GC writes no PLC tombstone"
    );
    assert!(!registry.was_deleted(&repo_did()));
    seed_foster_record(&foster).await;
}

#[derive(Default)]
struct LiarCalls {
    failing: std::sync::atomic::AtomicBool,
    seen: std::sync::Mutex<Vec<(Option<String>, serde_json::Value)>>,
}

fn liar_hydrant(calls: &std::sync::Arc<LiarCalls>) -> axum::Router {
    let calls = std::sync::Arc::clone(calls);
    axum::Router::new().route(
        "/xrpc/org.tangled.foster.adminUnmarkLiarAccount",
        axum::routing::post(move |headers: http::HeaderMap, body: String| {
            let calls = std::sync::Arc::clone(&calls);
            async move {
                let auth = headers
                    .get(http::header::AUTHORIZATION)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned);
                let payload = serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
                calls.seen.lock().unwrap().push((auth, payload));
                match calls.failing.load(std::sync::atomic::Ordering::SeqCst) {
                    true => (StatusCode::INTERNAL_SERVER_ERROR, String::new()),
                    false => (StatusCode::OK, r#"{"unmarked":1}"#.to_owned()),
                }
            }
        }),
    )
}

async fn seeded_liar_origin(
    calls: &std::sync::Arc<LiarCalls>,
) -> (World, K256Signer, knot_xrpc::foster::LiarHydrant) {
    let addr = serve_router(liar_hydrant(calls)).await;
    let liar = knot_xrpc::foster::LiarHydrant::new(&format!("http://{addr}"))
        .expect("a loopback hydrant url is trusted");
    let secret = knot_xrpc::legacy_admin::LegacyAdminSecret::new(FOSTER_SECRET)
        .expect("the test secret parses");
    let foster = World::fostering_liar(secret, liar.clone());
    seed_foster_record(&foster).await;
    let signer = K256Signer::generate(&OsEntropy);
    let origin_url = serve_origin(&foster, &signer).await;
    foster.publish_plc_knot(REPO, &origin_url);
    (foster, signer, liar)
}

fn registry_still_serves(world: &World) -> bool {
    let meta = knot_git::Repo::open(&world.state.meta_path).unwrap();
    let store = CobStore::new(&meta);
    let object = store.list::<RepoRegistryCob>().unwrap()[0];
    let (registry, _) = store.materialize::<RepoRegistryCob>(object).unwrap();
    registry.record_of(&repo_did()).is_some()
}

#[tokio::test]
async fn ack_releases_the_liar_resolution_and_gc_wipes_the_shadow() {
    let calls = std::sync::Arc::new(LiarCalls::default());
    let (foster, signer, liar) = seeded_liar_origin(&calls).await;

    let (status, body) = post_ack(&foster, signed_ack(&signer, 0)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let seen = calls.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "the retiring ack sends exactly one unmark");
    let (auth, payload) = &seen[0];
    assert_eq!(payload["dids"][0].as_str(), Some(REPO));
    let claims = auth
        .as_deref()
        .unwrap_or_default()
        .strip_prefix("Bearer ")
        .and_then(|token| token.split('.').nth(1))
        .and_then(|encoded| URL_SAFE_NO_PAD.decode(encoded).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .unwrap_or_default();
    assert_eq!(
        claims["lxm"].as_str(),
        Some("org.tangled.foster.adminUnmarkLiarAccount"),
        "the unmark token references its method"
    );
    assert_eq!(
        claims["iss"].as_str(),
        Some(foster.state.knot_did.as_str()),
        "the foster signs the unmark as itself"
    );

    foster.advance(std::time::Duration::from_secs(3_601));
    knot_xrpc::foster::gc_tick(&foster.state, &Some(liar)).await;

    assert!(
        !registry_still_serves(&foster),
        "the unmarked shadow is deregistered"
    );
    assert!(
        !foster.layout.repo_path(&repo_did()).unwrap().exists(),
        "the unmarked shadow leaves disk"
    );
}

#[tokio::test]
async fn gc_keeps_the_shadow_until_the_liar_takes_the_unmark() {
    let calls = std::sync::Arc::new(LiarCalls {
        failing: std::sync::atomic::AtomicBool::new(true),
        ..LiarCalls::default()
    });
    let (foster, signer, liar) = seeded_liar_origin(&calls).await;

    let (status, body) = post_ack(&foster, signed_ack(&signer, 0)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    foster.advance(std::time::Duration::from_secs(3_601));
    knot_xrpc::foster::gc_tick(&foster.state, &Some(liar.clone())).await;

    assert!(
        registry_still_serves(&foster),
        "a shadow the liar still points at survives its grace window"
    );
    assert!(
        foster.layout.repo_path(&repo_did()).unwrap().exists(),
        "a shadow the liar still points at stays on disk"
    );
    assert!(
        calls.seen.lock().unwrap().len() >= 2,
        "the ack and the sweep both asked the liar hydrant"
    );

    calls
        .failing
        .store(false, std::sync::atomic::Ordering::SeqCst);
    knot_xrpc::foster::gc_tick(&foster.state, &Some(liar)).await;

    assert!(
        !registry_still_serves(&foster),
        "the shadow goes once the liar takes the unmark"
    );
}

#[tokio::test]
async fn a_deleted_fostered_repo_isnt_seeded_again() {
    let world = World::fostering_administered_by(FOSTER_SECRET, common::owner());
    seed_foster_record(&world).await;
    let (status, body) = common::post_authed(
        &world,
        &common::nsid("org.tangled.repo.deleteRepo"),
        &common::owner(),
        serde_json::json!({ "repo": REPO, "force": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) =
        post_seed(&world, serde_json::json!([ticket_record("a feral pearl")])).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["message"].to_string().contains("deleted"), "{body}");
    assert!(world.layout.open(&repo_did()).is_err());
}
