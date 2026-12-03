mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::{World, git_router, nsid, owner, post_authed, serve_router};
use http::StatusCode;
use knot_cob::{ChangePayload, CobHome, CobStore, KnotAuthored};
use knot_git::RefUpdate;
use knot_runtime::{HttpLimits, ReqwestHttp, Signature, Signer as _};
use knot_types::{
    AccountDid, Oid, RefName, RepoDid, RepoName, RepoRkey, ServiceDid, Tid, UnixSeconds, Visibility,
};
use parking_lot::Mutex;
use tokio_util::sync::CancellationToken;

const FOSTER_SECRET: &str = "foster-pearl";
const FOSTER_OWNER: &str = "did:plc:boltfulboy";
const REPO: &str = "did:plc:feralpearl";
const COLLECTION: &str = "org.tangled.track.ticket";
const RKEY: &str = "1";
const CREATED_AT: &str = "1970-01-01T00:18:20Z";
const ACK_PATH: &str = "/xrpc/org.tangled.temp.server.ackHandover";
const HANDOVER: &str = "org.tangled.temp.server.handoverRepo";
const CANCEL: &str = "org.tangled.temp.server.cancelHandover";

#[derive(Clone)]
struct AckSink {
    bodies: Arc<Mutex<Vec<serde_json::Value>>>,
    refuse_first: usize,
}

impl AckSink {
    fn len(&self) -> usize {
        self.bodies.lock().len()
    }
}

fn ok_sink() -> AckSink {
    AckSink {
        bodies: Arc::new(Mutex::new(Vec::new())),
        refuse_first: 0,
    }
}

fn ack_edge(sink: AckSink) -> axum::Router {
    axum::Router::new().route(
        ACK_PATH,
        axum::routing::post(move |body: axum::body::Bytes| async move {
            let posted: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let seen = sink.len();
            sink.bodies.lock().push(posted);
            let status = if sink.refuse_first > seen {
                StatusCode::INTERNAL_SERVER_ERROR
            } else {
                StatusCode::OK
            };
            (status, "{}")
        }),
    )
}

fn did_edge(document: serde_json::Value) -> axum::Router {
    axum::Router::new().route(
        "/.well-known/did.json",
        axum::routing::get(move || async move { axum::Json(document.clone()) }),
    )
}

async fn serve_foster(world: &World, sink: AckSink) -> std::net::SocketAddr {
    serve_router(ack_edge(sink).fallback_service(git_router(world))).await
}

fn latest_commit_edge(rev: Tid) -> axum::Router {
    axum::Router::new().route(
        "/xrpc/com.atproto.sync.getLatestCommit",
        axum::routing::get(move || async move {
            axum::Json(serde_json::json!({
                "cid": "bafyreigbotv7hck4dnibcnf7oqny3je5yl7mlmoynqunmxm4naq6vcl5e",
                "rev": rev.to_string(),
            }))
        }),
    )
}

async fn serve_foster_with_rev(world: &World, sink: AckSink, rev: Tid) -> std::net::SocketAddr {
    serve_router(
        ack_edge(sink)
            .merge(latest_commit_edge(rev))
            .fallback_service(git_router(world)),
    )
    .await
}

async fn serve_stuck_foster(world: &World, sink: AckSink) -> std::net::SocketAddr {
    serve_router(ack_edge(sink).fallback_service(
        git_router(world).layer(axum::middleware::from_fn(
            |request: axum::http::Request<axum::body::Body>,
             next: axum::middleware::Next| async move {
                let listing = request.uri().path().ends_with("com.atproto.repo.listRecords");
                let response = next.run(request).await;
                if !listing {
                    return response;
                }
                let (mut parts, body) = response.into_parts();
                let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
                let mut page: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                page["cursor"] = serde_json::json!("0");
                parts.headers.remove(http::header::CONTENT_LENGTH);
                axum::response::Response::from_parts(
                    parts,
                    axum::body::Body::from(serde_json::to_vec(&page).unwrap()),
                )
            },
        )),
    ))
    .await
}

fn fostering() -> World {
    World::fostering(FOSTER_SECRET)
}

fn upgrading() -> World {
    let outbound = ReqwestHttp::new(HttpLimits {
        block_private_addresses: false,
        ..HttpLimits::default()
    })
    .unwrap();
    World::pulling(Arc::new(outbound))
}

fn repo_did() -> RepoDid {
    RepoDid::new(REPO).unwrap()
}

fn ticket_record(text: &str) -> serde_json::Value {
    serde_json::json!({
        "collection": COLLECTION,
        "rkey": RKEY,
        "author": FOSTER_OWNER,
        "createdAt": 1100,
        "record": {
            "$type": COLLECTION,
            "title": {"$type": "org.tangled.markup.markdown#inline", "text": text},
            "state": "open",
            "createdAt": CREATED_AT,
            "x-tngl-editor": FOSTER_OWNER,
        },
    })
}

async fn post_seed(world: &World, records: serde_json::Value) -> (StatusCode, serde_json::Value) {
    let (status, body) = common::post_raw(
        world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        common::basic_auth("admin", FOSTER_SECRET),
        serde_json::json!({
            "repoDid": REPO,
            "manifest": {"$type": "org.tangled.repo.manifest",
                "declaration": { "owner": FOSTER_OWNER, "name": "feralpearl" }},
            "records": records,
        }),
    )
    .await;
    let parsed = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
    (status, parsed)
}

async fn seed_foster_record(world: &World) {
    let origin_addr = serve_router(fake_origin_edge()).await;
    world.publish_plc_knot(REPO, &format!("http://{origin_addr}"));
    let (status, body) =
        post_seed(world, serde_json::json!([ticket_record("a feral pearl")])).await;
    assert_eq!(status, StatusCode::OK, "seed failed: {body}");
}

fn host_locally(world: &World) {
    let repo = repo_did();
    world.layout.create(&repo).unwrap();
    world.register(
        &repo,
        &RepoName::new("feralpearl").unwrap(),
        &RepoRkey::new("feralpearl").unwrap(),
    );
}

fn local_knot() -> World {
    let upgrade = upgrading();
    host_locally(&upgrade);
    upgrade
}

fn fake_origin_edge() -> axum::Router {
    axum::Router::new().route(
        "/xrpc/org.tangled.knot.describeKnot",
        axum::routing::get(|| async {
            axum::Json(serde_json::json!({"did": "did:web:origin.test", "capabilities": []}))
        }),
    )
}

async fn handover_pair(
    records: serde_json::Value,
    refuse_first: usize,
) -> (World, std::net::SocketAddr, AckSink, World) {
    handover_pair_with_rev(records, refuse_first, None).await
}

async fn handover_pair_with_rev(
    records: serde_json::Value,
    refuse_first: usize,
    foster_rev: Option<Tid>,
) -> (World, std::net::SocketAddr, AckSink, World) {
    let foster = fostering();
    let origin_addr = serve_router(fake_origin_edge()).await;
    foster.publish_plc_knot(REPO, &format!("http://{origin_addr}"));
    let (status, body) = post_seed(&foster, records).await;
    assert_eq!(status, StatusCode::OK, "seed failed: {body}");
    let sink = AckSink {
        refuse_first,
        ..ok_sink()
    };
    let foster_addr = match foster_rev {
        Some(rev) => serve_foster_with_rev(&foster, sink.clone(), rev).await,
        None => serve_foster(&foster, sink.clone()).await,
    };
    let upgrade = upgrading();
    host_locally(&upgrade);
    (foster, foster_addr, sink, upgrade)
}

async fn until(world: &World, ready: impl Fn(&World) -> bool) {
    for _ in 0..400 {
        if ready(world) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!(
        "the handover never reached the expected state: {}",
        sidecar(world)
    );
}

async fn settled(world: &World) -> serde_json::Value {
    until(world, |world| {
        let done = !sidecar_path(world).exists();
        let idle = world.state.handover_sessions.acquire(&repo_did()).is_some();
        done || (!sidecar(world)["error"].is_null() && idle)
    })
    .await;
    match sidecar_path(world).exists() {
        false => serde_json::json!({"state": "done"}),
        true => serde_json::json!({"state": "running", "error": sidecar(world)["error"]}),
    }
}

async fn post_trigger(
    world: &World,
    actor: &AccountDid,
    foster_addr: std::net::SocketAddr,
) -> (StatusCode, serde_json::Value) {
    post_authed(
        world,
        &nsid(HANDOVER),
        actor,
        serde_json::json!({
            "repoDid": REPO,
            "fosterUrl": format!("http://{foster_addr}"),
        }),
    )
    .await
}

async fn trigger(world: &World, foster_addr: std::net::SocketAddr) -> serde_json::Value {
    let (status, _) = post_trigger(world, &owner(), foster_addr).await;
    assert_eq!(status, StatusCode::OK, "the trigger route takes the job");
    settled(world).await
}

async fn cancel(world: &World, actor: &AccountDid) -> (StatusCode, serde_json::Value) {
    post_authed(
        world,
        &nsid(CANCEL),
        actor,
        serde_json::json!({ "repoDid": REPO }),
    )
    .await
}

fn sidecar_path(world: &World) -> std::path::PathBuf {
    world
        .layout
        .repo_path(&repo_did())
        .unwrap()
        .join("tangled.handover.json")
}

fn sidecar(world: &World) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(sidecar_path(world)).unwrap()).unwrap()
}

fn assert_pending(world: &World) {
    assert!(sidecar_path(world).exists(), "the failed job stays pending");
}

fn assert_retired(world: &World) {
    assert!(
        !sidecar_path(world).exists(),
        "a finished job leaves no sidecar"
    );
}

fn local_cob_refs(world: &World) -> BTreeMap<String, String> {
    let repo = repo_did();
    let git = world.layout.open(&repo).unwrap();
    git.references()
        .unwrap()
        .into_iter()
        .filter(|record| record.name.as_str().starts_with("refs/cobs/"))
        .map(|record| (record.name.as_str().to_owned(), record.target.to_string()))
        .collect()
}

async fn assert_cid_parity(foster: &World, upgrade: &World, collection: &str, rkey: &str) {
    let path =
        format!("/xrpc/com.atproto.repo.getRecord?repo={REPO}&collection={collection}&rkey={rkey}");
    let fetched = common::get_json(foster, &path).await;
    let local = common::get_json(upgrade, &path).await;
    assert_eq!(
        local["cid"], fetched["cid"],
        "the {rkey} record serves the foster knot's last cid"
    );
    assert_eq!(local["value"], fetched["value"]);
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

fn ack_signature_checks_out(world: &World, ack: &serde_json::Value) -> bool {
    let view = AckSignedView {
        context: "org.tangled.temp.handover.ack.v1",
        repo_did: ack["repoDid"].as_str().unwrap(),
        records: ack["records"].as_u64().unwrap(),
        acked_at: ack["ackedAt"].as_i64().unwrap(),
    };
    let signed = serde_ipld_dagcbor::to_vec(&view).unwrap();
    let signature = Signature::from_bytes(
        URL_SAFE_NO_PAD
            .decode(ack["signature"].as_str().unwrap())
            .unwrap(),
    );
    let public = world
        .state
        .secrets
        .public_key(&world.state.knot_did)
        .unwrap();
    knot_runtime::verify(&public, &signed, &signature)
}

#[tokio::test]
async fn an_upgrading_knot_pulls_its_records_back_and_goes_green() {
    let (foster, foster_addr, sink, upgrade) =
        handover_pair(serde_json::json!([ticket_record("a feral pearl")]), 1).await;
    let outcome = trigger(&upgrade, foster_addr).await;

    assert_eq!(outcome["state"], "done", "handover outcome: {outcome}");
    assert_eq!(
        sink.bodies.lock()[0]["records"],
        1,
        "one seeded record comes home"
    );
    assert_retired(&upgrade);
    assert_cid_parity(&foster, &upgrade, COLLECTION, RKEY).await;
    assert!(
        !local_cob_refs(&upgrade).is_empty(),
        "the cob refs came over with the objects"
    );
    assert_eq!(
        sink.len(),
        2,
        "a transiently rejected ack is retried in the session, which still ends green"
    );
    let ack = &sink.bodies.lock()[0];
    assert_eq!(ack["repoDid"], REPO);
    assert_eq!(ack["records"], 1);
    assert!(
        ack_signature_checks_out(&upgrade, ack),
        "the ack is signed by the upgrading knot's own key"
    );
}

#[tokio::test]
async fn a_foster_that_repeats_its_listrecords_page_cant_loop_the_confirm() {
    let foster = fostering();
    let origin_addr = serve_router(fake_origin_edge()).await;
    foster.publish_plc_knot(REPO, &format!("http://{origin_addr}"));
    let (status, body) =
        post_seed(&foster, serde_json::json!([ticket_record("a feral pearl")])).await;
    assert_eq!(status, StatusCode::OK, "seed failed: {body}");
    let foster_addr = serve_stuck_foster(&foster, ok_sink()).await;
    let upgrade = local_knot();
    let outcome = trigger(&upgrade, foster_addr).await;

    assert_eq!(outcome["state"], "running", "{outcome}");
    assert!(
        outcome["error"]
            .as_str()
            .unwrap()
            .contains("keeps returning the same page"),
        "the repeating page has to end the session, not loop it: {outcome}"
    );
    assert_pending(&upgrade);
}

#[tokio::test]
async fn a_foster_key_that_didnt_sign_the_graphs_stops_the_handover() {
    let foster = fostering();
    seed_foster_record(&foster).await;
    let sink = ok_sink();
    let knot = foster.state.knot_did.clone();
    let service = foster.state.knot_service_url.clone();
    let stranger = knot_runtime::K256Signer::generate(&knot_runtime::OsEntropy);
    let lying = knot_atproto::knot_did_document(&knot, &stranger.public_key(), &service);
    let addr = serve_router(did_edge(lying).fallback_service(git_router(&foster))).await;

    let upgrade = local_knot();
    let outcome = trigger(&upgrade, addr).await;

    assert_eq!(
        outcome["state"], "running",
        "a lying did document can't finish the handover: {outcome}"
    );
    assert!(
        outcome["error"]
            .as_str()
            .unwrap()
            .contains("isn't validly signed"),
        "the failure points at the unverified change: {outcome}"
    );
    assert_pending(&upgrade);
    assert!(
        local_cob_refs(&upgrade).is_empty(),
        "unverified graphs never touch the local refs"
    );
    assert_eq!(sink.len(), 0, "no ack without green");
}

#[tokio::test]
async fn a_crashed_handover_replays_to_green() {
    let (foster, foster_addr, sink, upgrade) =
        handover_pair(serde_json::json!([ticket_record("a feral pearl")]), 3).await;
    let first = trigger(&upgrade, foster_addr).await;
    assert_eq!(
        first["state"], "running",
        "the refused ack leaves it pending"
    );
    assert_pending(&upgrade);

    let second = trigger(&upgrade, foster_addr).await;
    assert_eq!(second["state"], "done", "the replay finishes: {second}");
    assert_eq!(sink.bodies.lock()[3]["records"], 1);
    assert_retired(&upgrade);
    assert_cid_parity(&foster, &upgrade, COLLECTION, RKEY).await;
    assert_eq!(sink.len(), 4, "the ack is resent, not remembered");
    assert!(
        sink.bodies
            .lock()
            .iter()
            .all(|ack| ack_signature_checks_out(&upgrade, ack)),
        "every ack is signed by the upgrading knot's key"
    );
}

#[tokio::test]
async fn only_a_knot_admin_may_trigger_a_handover() {
    let foster = fostering();
    let foster_addr = serve_foster(&foster, ok_sink()).await;
    let upgrade = local_knot();
    let stranger = AccountDid::new("did:plc:visitor").unwrap();
    let (status, _) = post_trigger(&upgrade, &stranger, foster_addr).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        !sidecar_path(&upgrade).exists(),
        "a refused trigger stages no job"
    );
}

#[tokio::test]
async fn a_repo_the_foster_knot_doesnt_host_settles_without_an_ack() {
    let foster = fostering();
    let sink = ok_sink();
    let foster_addr = serve_foster(&foster, sink.clone()).await;
    let upgrade = local_knot();
    let outcome = trigger(&upgrade, foster_addr).await;
    assert_eq!(outcome["state"], "done", "{outcome}");
    assert_retired(&upgrade);
    assert!(
        upgrade
            .layout
            .repo_path(&repo_did())
            .unwrap()
            .join("tangled.handover.done")
            .exists(),
        "an real, non-shadowed repo is happily in the right place forever, like never queried for again"
    );
    assert_eq!(
        sink.len(),
        0,
        "lack of records returned back to us, so we don't ack"
    );
    let git = upgrade.layout.open(&repo_did()).unwrap();
    assert_eq!(
        CobStore::new(&git).cobs().unwrap().len(),
        0,
        "no cobs were invented on the local side"
    );
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Stranger {
    note: String,
}

impl ChangePayload for Stranger {
    const TYPE: &'static str = "org.tangled.test.stranger";
}

impl KnotAuthored for Stranger {}

fn plant_stranger_cob(world: &World) {
    let repo = repo_did();
    let git = world.layout.open(&repo).unwrap();
    let store = CobStore::new(&git);
    let home = CobHome::from(&repo);
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    store
        .create(
            &home,
            &Stranger {
                note: "an odd barnacle".to_string(),
            },
            &signer,
            UnixSeconds::new(1100),
        )
        .unwrap();
}

#[tokio::test]
async fn a_crashed_handover_replays_on_boot() {
    let (_foster, foster_addr, sink, upgrade) =
        handover_pair(serde_json::json!([ticket_record("a feral pearl")]), 3).await;
    let first = trigger(&upgrade, foster_addr).await;
    assert_eq!(
        first["state"], "running",
        "the refused ack leaves it pending"
    );

    let stray = RepoDid::new("did:plc:straypearl").unwrap();
    upgrade.layout.create(&stray).unwrap();
    let stray_sidecar = upgrade
        .layout
        .repo_path(&stray)
        .unwrap()
        .join("tangled.handover.json");
    std::fs::write(&stray_sidecar, b"{").unwrap();
    assert_eq!(
        knot_xrpc::handover::recover(&upgrade.state),
        vec![repo_did()],
        "recover finds the running job in the repo dir and skips the undecodable one"
    );

    knot_xrpc::handover::run_boot(
        Arc::clone(&upgrade.state),
        CancellationToken::new(),
        None,
        4,
    )
    .await;

    assert_retired(&upgrade);
    assert_eq!(sink.bodies.lock()[3]["records"], 1);
    assert!(knot_xrpc::handover::recover(&upgrade.state).is_empty());
    assert_eq!(sink.len(), 4, "the boot replay resends the ack");
    assert!(
        stray_sidecar.exists(),
        "an undecodable sidecar is left alone"
    );
}

#[tokio::test]
async fn a_stuck_handover_job_can_be_canceled_by_an_admin() {
    let (_foster, foster_addr, _, upgrade) =
        handover_pair(serde_json::json!([ticket_record("a feral pearl")]), 3).await;
    let first = trigger(&upgrade, foster_addr).await;
    assert_eq!(
        first["state"], "running",
        "the refused ack leaves the job stuck"
    );

    let (status, outcome) = cancel(&upgrade, &owner()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(outcome["repoDid"], REPO);
    assert_retired(&upgrade);
    assert!(knot_xrpc::handover::recover(&upgrade.state).is_empty());

    let (status, _) = cancel(&upgrade, &owner()).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "canceling twice finds no job"
    );
}

#[tokio::test]
async fn a_reserved_handover_returns_409_to_a_second_trigger() {
    let (_foster, foster_addr, _, upgrade) =
        handover_pair(serde_json::json!([ticket_record("a feral pearl")]), 0).await;
    let reservation = upgrade
        .state
        .handover_sessions
        .acquire(&repo_did())
        .unwrap();
    let (status, _) = post_trigger(&upgrade, &owner(), foster_addr).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = cancel(&upgrade, &owner()).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "cancel finds no sidecar");
    drop(reservation);

    let outcome = trigger(&upgrade, foster_addr).await;
    assert_eq!(
        outcome["state"], "done",
        "once the reservation drops the handover runs: {outcome}"
    );
}

#[tokio::test]
async fn a_decoy_verification_method_cant_misdirect_the_foster_key() {
    let foster = fostering();
    seed_foster_record(&foster).await;
    let sink = ok_sink();
    let knot = foster.state.knot_did.clone();
    let service = foster.state.knot_service_url.clone();
    let real = foster.state.secrets.public_key(&knot).unwrap();
    let stranger = knot_runtime::K256Signer::generate(&knot_runtime::OsEntropy);
    let mut document =
        serde_json::to_value(knot_atproto::knot_did_document(&knot, &real, &service)).unwrap();
    let mut other = serde_json::to_value(knot_atproto::knot_did_document(
        &knot,
        &stranger.public_key(),
        &service,
    ))
    .unwrap();
    other["verificationMethod"][0]["id"] = serde_json::json!(format!("{}#rotation", knot.as_str()));
    let mut methods = other["verificationMethod"].as_array().unwrap().clone();
    methods.append(document["verificationMethod"].as_array_mut().unwrap());
    *document.get_mut("verificationMethod").unwrap() = serde_json::Value::Array(methods);
    let addr = serve_router(
        ack_edge(sink.clone())
            .fallback_service(did_edge(document).fallback_service(git_router(&foster))),
    )
    .await;

    let upgrade = local_knot();
    let outcome = trigger(&upgrade, addr).await;
    assert_eq!(
        outcome["state"], "done",
        "the key comes from the #atproto method, so the decoy is skipped: {outcome}"
    );
    assert_eq!(sink.len(), 1);
}

#[tokio::test]
async fn a_cob_type_with_an_unknown_history_model_blocks_the_handover() {
    let (foster, foster_addr, _, upgrade) =
        handover_pair(serde_json::json!([ticket_record("a feral pearl")]), 0).await;
    plant_stranger_cob(&foster);
    let outcome = trigger(&upgrade, foster_addr).await;
    assert_eq!(
        outcome["state"], "running",
        "an unverifiable history model can't go green: {outcome}"
    );
    assert!(
        outcome["error"].as_str().unwrap().contains("history model"),
        "the error reports the type this knot can't vouch for: {outcome}"
    );
    assert!(
        local_cob_refs(&upgrade).is_empty(),
        "no refs are applied while a served type can't be trusted"
    );
}

#[tokio::test]
async fn empty_seed_still_fosters_manifest() {
    let foster = fostering();
    let (status, body) = post_seed(&foster, serde_json::json!([])).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["did"], REPO, "the shadow hosts the supplied repo DID");
    assert_eq!(
        body["results"],
        serde_json::json!([]),
        "no records, no results"
    );
}

#[tokio::test]
async fn an_empty_shadow_cant_go_green() {
    let foster = fostering();
    host_locally(&foster);
    let sink = ok_sink();
    let foster_addr = serve_foster(&foster, sink.clone()).await;

    let upgrade = local_knot();
    let outcome = trigger(&upgrade, foster_addr).await;
    assert_eq!(outcome["state"], "running", "{outcome}");
    assert!(
        outcome["error"].as_str().unwrap().contains("empty shadow"),
        "the failure points at the empty shell: {outcome}"
    );
    assert!(local_cob_refs(&upgrade).is_empty());
    assert_eq!(sink.len(), 0, "no ack without records");
}

#[tokio::test]
async fn a_social_write_onto_a_shadow_repo_is_refused() {
    let foster = fostering();
    seed_foster_record(&foster).await;
    let repo = repo_did();
    let collection = common::ticket_collection();
    let (status, body) = common::post_as(
        &foster,
        &nsid("com.atproto.repo.createRecord"),
        &owner(),
        &ServiceDid::new(repo.as_str()).unwrap(),
        serde_json::json!({
            "repo": repo.as_str(),
            "collection": collection.as_str(),
            "record": {
                "$type": collection.as_str(),
                "repo": repo.as_str(),
                "title": "stray",
                "body": "a social write onto a shadow repo",
                "state": "open",
                "createdAt": "2026-09-11T00:00:00Z"
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(
        body.to_string().contains("only fostered here"),
        "the 403 comes from the fostered-repo check itself: {body}"
    );
}

async fn ticketed_pair(refuse_first: usize) -> (World, std::net::SocketAddr, AckSink, World) {
    handover_pair(
        serde_json::json!([ticket_record("a feral pearl")]),
        refuse_first,
    )
    .await
}

fn ticket_path() -> String {
    format!("/xrpc/com.atproto.repo.getRecord?repo={REPO}&collection={COLLECTION}&rkey={RKEY}")
}

async fn ticket_cid(world: &World) -> String {
    common::get_json(world, &ticket_path()).await["cid"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn delete_ticket(world: &World) {
    let (status, body) = common::post_as(
        world,
        &nsid("com.atproto.repo.deleteRecord"),
        &owner(),
        &ServiceDid::new(REPO).unwrap(),
        serde_json::json!({
            "repo": REPO, "rkey": RKEY, "collection": common::ticket_collection(),
            "swapRecord": ticket_cid(world).await,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "deleteRecord failed: {body}");
}

async fn edit_ticket(world: &World) {
    let (status, body) = common::post_as(
        world,
        &nsid("com.atproto.repo.putRecord"),
        &owner(),
        &ServiceDid::new(REPO).unwrap(),
        serde_json::json!({
            "repo": REPO, "rkey": RKEY, "collection": common::ticket_collection(),
            "swapRecord": ticket_cid(world).await,
            "record": {"$type": COLLECTION,
                "title": {"$type": "org.tangled.markup.markdown#inline", "text": "an edited pearl"},
                "state": "completed", "createdAt": CREATED_AT},
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "putRecord failed: {body}");
}

#[tokio::test]
async fn edit_to_pulled_ticket_succeeds() {
    let (_foster, foster_addr, _, upgrade) = ticketed_pair(0).await;
    let outcome = trigger(&upgrade, foster_addr).await;
    assert_eq!(outcome["state"], "done", "{outcome}");

    edit_ticket(&upgrade).await;
}

#[tokio::test]
async fn pulled_back_repos_mint_revs_above_foster_era() {
    let fostered = Tid::from_time(2_000_000_000_000_000, 0);
    let (_foster, foster_addr, _, upgrade) = handover_pair_with_rev(
        serde_json::json!([ticket_record("a feral pearl")]),
        0,
        Some(fostered.clone()),
    )
    .await;
    let outcome = trigger(&upgrade, foster_addr).await;
    assert_eq!(outcome["state"], "done", "{outcome}");

    edit_ticket(&upgrade).await;

    let latest = common::get_json(
        &upgrade,
        &format!(
            "/xrpc/com.atproto.sync.getLatestCommit?did={}",
            common::percent_encode(REPO),
        ),
    )
    .await;
    let minted: Tid = latest["rev"].as_str().unwrap().parse().unwrap();
    assert!(
        minted.timestamp() > fostered.timestamp(),
        "home knot minted {minted} at or below foster rev {fostered}"
    );
}

#[tokio::test]
async fn deleted_pulled_ticket_stays_deleted_through_reconcile() {
    let (_foster, foster_addr, _, upgrade) = ticketed_pair(0).await;
    let outcome = trigger(&upgrade, foster_addr).await;
    assert_eq!(outcome["state"], "done", "{outcome}");

    delete_ticket(&upgrade).await;

    let state = std::sync::Arc::clone(&upgrade.state);
    let surfaces = knot_xrpc::materialize::enable_surfaces;
    let failed = tokio::task::spawn_blocking(move || surfaces(&state))
        .await
        .unwrap();
    assert_eq!(failed, 0, "the reconcile pass after a delete stays green");

    let (status, error) = common::get_error(&upgrade, &ticket_path()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(error, "RecordNotFound", "the deleted record stays deleted");
}

#[tokio::test]
async fn delete_during_crashed_handover_doesnt_wedge_replay() {
    let (_foster, foster_addr, sink, upgrade) = ticketed_pair(3).await;
    let first = trigger(&upgrade, foster_addr).await;
    assert_eq!(
        first["state"], "running",
        "the rejected ack leaves it pending"
    );

    delete_ticket(&upgrade).await;

    let second = trigger(&upgrade, foster_addr).await;
    assert_eq!(
        second["state"], "done",
        "the replay converges past the delete: {second}"
    );
    assert_eq!(sink.len(), 4, "the ack goes out once the delete settles");
    assert_retired(&upgrade);

    let (status, error) = common::get_error(&upgrade, &ticket_path()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(
        error, "RecordNotFound",
        "the origin's delete outlives the handover"
    );
}

#[tokio::test]
async fn edit_during_crashed_handover_survives_replay() {
    let (foster, foster_addr, sink, upgrade) = ticketed_pair(3).await;
    let first = trigger(&upgrade, foster_addr).await;
    assert_eq!(
        first["state"], "running",
        "the rejected ack leaves it pending"
    );

    edit_ticket(&upgrade).await;

    let second = trigger(&upgrade, foster_addr).await;
    assert_eq!(
        second["state"], "done",
        "the replay goes green over the edit: {second}"
    );
    assert_eq!(sink.len(), 4, "the ack goes out once the edit settles");
    assert_retired(&upgrade);

    let fetched = common::get_json(&upgrade, &ticket_path()).await;
    assert_eq!(
        fetched["value"]["title"]["text"], "an edited pearl",
        "the origin's edit outlives the handover"
    );
    let shadow = common::get_json(&foster, &ticket_path()).await;
    assert_ne!(
        fetched["cid"], shadow["cid"],
        "the origin serves the edit, not the shadow's version"
    );
}

#[tokio::test]
async fn finished_handover_drops_seed_refs() {
    let (foster, foster_addr, _sink, upgrade) = ticketed_pair(0).await;
    let outcome = trigger(&upgrade, foster_addr).await;
    assert_eq!(outcome["state"], "done", "{outcome}");
    assert_cid_parity(&foster, &upgrade, COLLECTION, RKEY).await;

    let refs = local_cob_refs(&upgrade);
    assert!(
        refs.keys().all(|name| !name.contains("temp.seed")),
        "the transport refs go away once the handover is green: {refs:?}"
    );
    assert!(
        !refs.is_empty(),
        "the repo's own manifest and ticket cobs stay behind"
    );
}

#[tokio::test]
async fn a_settled_handover_that_kept_its_seeds_is_repaired() {
    let (foster, foster_addr, _sink, upgrade) = ticketed_pair(0).await;
    assert_eq!(trigger(&upgrade, foster_addr).await["state"], "done");
    let healthy = local_cob_refs(&upgrade);
    let served = ticket_cid(&upgrade).await;

    let seeds = local_cob_refs(&foster)
        .into_iter()
        .filter(|(name, _)| name.contains("temp.seed"))
        .map(|(name, target)| RefUpdate::Create {
            name: RefName::new(&name).unwrap(),
            new: Oid::from_hex(&target).unwrap(),
        });
    let tickets = healthy
        .iter()
        .filter(|(name, _)| name.contains(COLLECTION))
        .map(|(name, target)| RefUpdate::Delete {
            name: RefName::new(name).unwrap(),
            old: Oid::from_hex(target).unwrap(),
        });
    let broken: Vec<RefUpdate> = seeds.chain(tickets).collect();
    assert!(broken.len() >= 2, "{broken:?}");
    let git = upgrade.layout.open(&repo_did()).unwrap();
    git.update_refs(&broken).unwrap();

    let repaired = knot_xrpc::handover::repair(&upgrade.state, &repo_did())
        .await
        .unwrap();
    assert_eq!(repaired.map(|records| records.get()), Some(1));
    let refs = local_cob_refs(&upgrade);
    assert!(
        refs.keys().all(|name| !name.contains("temp.seed")),
        "the seeds are dropped: {refs:?}"
    );
    assert!(
        refs.keys().any(|name| name.contains(COLLECTION)),
        "the seeded ticket has its cob back: {refs:?}"
    );
    assert_eq!(ticket_cid(&upgrade).await, served);
    assert!(
        knot_xrpc::handover::repair(&upgrade.state, &repo_did())
            .await
            .unwrap()
            .is_none(),
        "a repaired repo has nothing left to repair"
    );
}

fn regress_foster_refs(world: &World, prior: &BTreeMap<String, String>) {
    let git = world.layout.open(&repo_did()).unwrap();
    let back = git
        .references()
        .unwrap()
        .into_iter()
        .filter_map(|record| {
            let name = record.name.as_str().to_owned();
            let old = prior.get(&name)?;
            (*old != record.target.to_string()).then(|| RefUpdate::Update {
                name: RefName::new(&name).unwrap(),
                old: record.target,
                new: Oid::from_hex(old).unwrap(),
            })
        })
        .collect::<Vec<_>>();
    git.update_refs(&back).unwrap();
}

#[tokio::test]
async fn a_regressed_foster_ref_cant_pull_the_local_ref_backwards() {
    let (foster, foster_addr, _, upgrade) =
        handover_pair(serde_json::json!([ticket_record("a feral pearl")]), 0).await;
    assert_eq!(trigger(&upgrade, foster_addr).await["state"], "done");
    let after_first = local_cob_refs(&foster);

    let (status, body) = post_seed(
        &foster,
        serde_json::json!([ticket_record("a feraler pearl")]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let outcome = trigger(&upgrade, foster_addr).await;
    assert_eq!(outcome["state"], "done", "{outcome}");
    let after_second = local_cob_refs(&foster);
    assert!(
        after_second != after_first,
        "the reseed must move the foster knot's cob refs"
    );

    regress_foster_refs(&foster, &after_first);
    std::fs::remove_file(settled_path(&upgrade, &repo_did())).unwrap();
    let outcome = trigger(&upgrade, foster_addr).await;
    assert_eq!(outcome["state"], "running", "{outcome}");
    assert!(
        outcome["error"]
            .as_str()
            .unwrap()
            .contains("while the knot's graph recorded"),
        "the green check catches the regressed foster ref: {outcome}"
    );
    assert!(
        after_second
            .iter()
            .filter(|(name, _)| !name.contains("temp.seed"))
            .all(|(name, target)| local_cob_refs(&upgrade).get(name) == Some(target)),
        "the local refs keep the newer tips"
    );
}

fn hanging_ack_edge() -> axum::Router {
    axum::Router::new().route(
        ACK_PATH,
        axum::routing::post(|| async { std::future::pending::<()>().await }),
    )
}

#[tokio::test]
async fn a_canceled_live_pull_stops_and_releases_the_repo() {
    let foster = fostering();
    seed_foster_record(&foster).await;
    let addr = serve_router(hanging_ack_edge().fallback_service(git_router(&foster))).await;
    let upgrade = local_knot();
    let (status, _) = post_trigger(&upgrade, &owner(), addr).await;
    assert_eq!(status, StatusCode::OK);
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let (status, outcome) = cancel(&upgrade, &owner()).await;
    assert_eq!(status, StatusCode::OK, "{outcome}");
    until(&upgrade, |world| {
        world.state.handover_sessions.acquire(&repo_did()).is_some()
    })
    .await;
    assert_retired(&upgrade);
}

fn host_extra(world: &World, did: &str, name: &str) -> RepoDid {
    let repo = RepoDid::new(did).unwrap();
    world.layout.create(&repo).unwrap();
    world.register(
        &repo,
        &RepoName::new(name).unwrap(),
        &RepoRkey::new(name).unwrap(),
    );
    repo
}

fn settled_path(world: &World, repo: &RepoDid) -> std::path::PathBuf {
    world
        .layout
        .repo_path(repo)
        .unwrap()
        .join("tangled.handover.done")
}

fn foster_knot(addr: std::net::SocketAddr) -> knot_xrpc::handover::FosterKnot {
    knot_xrpc::handover::FosterKnot::new(&format!("http://{addr}")).unwrap()
}

#[tokio::test]
async fn a_configured_foster_url_pulls_every_hosted_repo_home_and_never_asks_again() {
    let (foster, foster_addr, sink, upgrade) =
        handover_pair(serde_json::json!([ticket_record("a feral pearl")]), 0).await;
    let unshadowed = host_extra(&upgrade, "did:plc:straypearl", "straypearl");

    knot_xrpc::handover::run_boot(
        Arc::clone(&upgrade.state),
        CancellationToken::new(),
        Some(foster_knot(foster_addr)),
        4,
    )
    .await;

    assert!(settled_path(&upgrade, &repo_did()).exists());
    assert!(
        settled_path(&upgrade, &unshadowed).exists(),
        "a repo the foster knot doesn't shadow is settled without an ack"
    );
    assert_eq!(sink.len(), 1);
    assert_eq!(sink.bodies.lock()[0]["records"], 1);
    assert_cid_parity(&foster, &upgrade, COLLECTION, RKEY).await;
    assert!(knot_xrpc::handover::recover(&upgrade.state).is_empty());

    knot_xrpc::handover::run_boot(
        Arc::clone(&upgrade.state),
        CancellationToken::new(),
        Some(foster_knot(foster_addr)),
        4,
    )
    .await;
    assert_eq!(
        sink.len(),
        1,
        "a happily done repo is never pulled/acked a second time"
    );
}

#[tokio::test]
async fn a_boot_handover_never_names_a_private_repo_to_the_foster_knot() {
    let foster = fostering();
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = Arc::clone(&asked);
    let spy = axum::middleware::from_fn(
        move |request: axum::http::Request<axum::body::Body>, next: axum::middleware::Next| {
            let seen = Arc::clone(&seen);
            async move {
                seen.lock().push(request.uri().to_string());
                next.run(request).await
            }
        },
    );
    let foster_addr = serve_router(
        ack_edge(ok_sink())
            .fallback_service(git_router(&foster))
            .layer(spy),
    )
    .await;
    let upgrade = upgrading();
    let open = host_extra(&upgrade, "did:plc:openpearl", "openpearl");
    let hidden = upgrade.fixture_repo("hidden", Visibility::Private);
    let stale = upgrade.fixture_repo("stale", Visibility::Private);
    let job_path = |repo: &RepoDid| {
        upgrade
            .layout
            .repo_path(repo)
            .unwrap()
            .join("tangled.handover.json")
    };
    std::fs::write(
        job_path(&stale),
        serde_json::to_vec(&serde_json::json!({
            "repo": stale,
            "foster": foster_knot(foster_addr),
            "triggered_at": 1000,
        }))
        .unwrap(),
    )
    .unwrap();

    let (status, body) = post_authed(
        &upgrade,
        &nsid(HANDOVER),
        &owner(),
        serde_json::json!({
            "repoDid": hidden,
            "fosterUrl": format!("http://{foster_addr}"),
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    knot_xrpc::handover::run_boot(
        Arc::clone(&upgrade.state),
        CancellationToken::new(),
        Some(foster_knot(foster_addr)),
        4,
    )
    .await;

    let named = |repo: &RepoDid| {
        asked
            .lock()
            .iter()
            .filter(|uri| uri.contains(repo.as_str()))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert!(!named(&open).is_empty(), "a public repo is asked about");
    for repo in [&hidden, &stale] {
        assert!(
            named(repo).is_empty(),
            "the foster knot was asked about {repo}"
        );
    }
    assert!(!job_path(&hidden).exists());
}

#[tokio::test(start_paused = true)]
async fn a_down_foster_knot_records_every_repo_and_bounds_the_replay() {
    let upgrade = upgrading();
    let repos: Vec<_> = ["conch", "scallop", "abalone", "tuna", "winkle", "clam"]
        .iter()
        .map(|name| host_extra(&upgrade, &format!("did:plc:{name}"), name))
        .collect();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let dead = listener.local_addr().unwrap();
    drop(listener);

    knot_xrpc::handover::run_boot(
        Arc::clone(&upgrade.state),
        CancellationToken::new(),
        Some(foster_knot(dead)),
        4,
    )
    .await;
    assert!(
        repos.iter().all(|repo| {
            !upgrade
                .layout
                .repo_path(repo)
                .unwrap()
                .join("tangled.handover.json")
                .exists()
        }),
        "a foster knot that can't be reached stages no pull"
    );

    for repo in &repos {
        std::fs::write(
            upgrade
                .layout
                .repo_path(repo)
                .unwrap()
                .join("tangled.handover.json"),
            serde_json::json!({
                "repo": repo.as_str(),
                "foster": format!("http://{dead}"),
                "triggered_at": 1100
            })
            .to_string(),
        )
        .unwrap();
    }
    assert_eq!(
        knot_xrpc::handover::recover(&upgrade.state).len(),
        repos.len(),
        "the staged jobs decode and belong to this knot"
    );

    knot_xrpc::handover::run_boot(
        Arc::clone(&upgrade.state),
        CancellationToken::new(),
        None,
        4,
    )
    .await;

    let failed = repos
        .iter()
        .filter(|repo| {
            std::fs::read(
                upgrade
                    .layout
                    .repo_path(repo)
                    .unwrap()
                    .join("tangled.handover.json"),
            )
            .map(|bytes| {
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["error"].is_string()
            })
            .unwrap_or(false)
        })
        .count();
    assert_eq!(
        failed, 6,
        "every repo records the gateway error and the retry rounds bound the boot without parking"
    );
}

#[tokio::test(start_paused = true)]
async fn a_held_repo_doesnt_shift_the_rest_of_the_batch() {
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = Arc::clone(&asked);
    let foster_addr = serve_router(
        axum::Router::new()
            .fallback(|| async { StatusCode::BAD_GATEWAY })
            .layer(axum::middleware::from_fn(
                move |request: axum::http::Request<axum::body::Body>,
                      next: axum::middleware::Next| {
                    let seen = Arc::clone(&seen);
                    async move {
                        seen.lock().push(request.uri().to_string());
                        next.run(request).await
                    }
                },
            )),
    )
    .await;
    let upgrade = upgrading();
    let repos: Vec<_> = ["conch", "scallop", "abalone", "tuna", "winkle", "clam"]
        .iter()
        .map(|name| host_extra(&upgrade, &format!("did:plc:{name}"), name))
        .collect();
    for repo in &repos {
        std::fs::write(
            upgrade
                .layout
                .repo_path(repo)
                .unwrap()
                .join("tangled.handover.json"),
            serde_json::json!({
                "repo": repo.as_str(),
                "foster": format!("http://{foster_addr}"),
                "triggered_at": 1100
            })
            .to_string(),
        )
        .unwrap();
    }
    let held = upgrade.state.handover_sessions.acquire(&repos[0]).unwrap();

    knot_xrpc::handover::run_boot(
        Arc::clone(&upgrade.state),
        CancellationToken::new(),
        None,
        repos.len(),
    )
    .await;
    drop(held);

    let asked = asked.lock();
    assert!(
        asked.iter().all(|uri| !uri.contains(repos[0].as_str())),
        "the held repo never starts another handover"
    );
    let attempts: Vec<_> = repos[1..]
        .iter()
        .map(|repo| {
            asked
                .iter()
                .filter(|uri| uri.contains(repo.as_str()))
                .count()
        })
        .collect();
    assert!(attempts[0] > 1, "the failed handovers are retried");
    assert!(
        attempts.iter().all(|count| *count == attempts[0]),
        "every runnable repo keeps its own outcome: {attempts:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_boot_width_as_wide_as_the_queue_attempts_every_repo_in_one_pass() {
    let upgrade = upgrading();
    let repos: Vec<_> = ["conch", "scallop", "abalone", "tuna", "winkle", "clam"]
        .iter()
        .map(|name| host_extra(&upgrade, &format!("did:plc:{name}"), name))
        .collect();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let dead = listener.local_addr().unwrap();
    drop(listener);

    for repo in &repos {
        std::fs::write(
            upgrade
                .layout
                .repo_path(repo)
                .unwrap()
                .join("tangled.handover.json"),
            serde_json::json!({
                "repo": repo.as_str(),
                "foster": format!("http://{dead}"),
                "triggered_at": 1100
            })
            .to_string(),
        )
        .unwrap();
    }

    knot_xrpc::handover::run_boot(
        Arc::clone(&upgrade.state),
        CancellationToken::new(),
        None,
        repos.len(),
    )
    .await;

    let failed = repos
        .iter()
        .filter(|repo| {
            std::fs::read(
                upgrade
                    .layout
                    .repo_path(repo)
                    .unwrap()
                    .join("tangled.handover.json"),
            )
            .map(|bytes| {
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["error"].is_string()
            })
            .unwrap_or(false)
        })
        .count();
    assert_eq!(
        failed,
        repos.len(),
        "a boot width as wide as the queue sweeps every repo into the first pass"
    );
}

#[tokio::test]
async fn a_foster_url_without_the_foster_capability_stages_no_pull() {
    let upgrade = upgrading();
    let hosted = host_extra(&upgrade, "did:plc:conch", "conch");
    let plain = serve_router(axum::Router::new().route(
        "/xrpc/org.tangled.knot.describeKnot",
        axum::routing::get(|| async {
            axum::Json(serde_json::json!({
                "did": "did:web:plain.test",
                "capabilities": ["knot-acl"],
            }))
        }),
    ))
    .await;

    knot_xrpc::handover::run_boot(
        Arc::clone(&upgrade.state),
        CancellationToken::new(),
        Some(foster_knot(plain)),
        4,
    )
    .await;

    assert!(
        !upgrade
            .layout
            .repo_path(&hosted)
            .unwrap()
            .join("tangled.handover.json")
            .exists(),
        "a knot that doesn't take fostered repos stages no pull"
    );
    assert!(
        !settled_path(&upgrade, &hosted).exists(),
        "no repo settles against a url that isn't a foster knot"
    );
    assert!(knot_xrpc::handover::recover(&upgrade.state).is_empty());
}

#[tokio::test]
async fn a_seeded_link_and_bytes_encode_as_dag_cbor_not_as_maps() {
    use ipld_core::ipld::Ipld;
    const BLOB: &str = "bafkreifzjut3te2nhyekklss27nh3k72ysco7y32koao5eei66wof36n5e";
    let record = serde_json::json!({
        "$type": COLLECTION,
        "state": "open",
        "image": {
            "$type": "blob",
            "ref": {"$link": BLOB},
            "mimeType": "image/png",
            "size": 11,
        },
        "nonce": {"$bytes": "cGVhcmw"},
    });
    let foster = fostering();
    let (status, body) = post_seed(
        &foster,
        serde_json::json!([{
            "collection": COLLECTION,
            "rkey": RKEY,
            "author": FOSTER_OWNER,
            "createdAt": 1200,
            "record": record,
        }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the seed must succeed: {body}");
    assert!(body["results"][0]["error"].is_null(), "{body}");

    let ipld = Ipld::Map(BTreeMap::from([
        ("$type".to_owned(), Ipld::String(COLLECTION.to_owned())),
        ("state".to_owned(), Ipld::String("open".to_owned())),
        (
            "image".to_owned(),
            Ipld::Map(BTreeMap::from([
                ("$type".to_owned(), Ipld::String("blob".to_owned())),
                ("ref".to_owned(), Ipld::Link(BLOB.parse().unwrap())),
                ("mimeType".to_owned(), Ipld::String("image/png".to_owned())),
                ("size".to_owned(), Ipld::Integer(11)),
            ])),
        ),
        ("nonce".to_owned(), Ipld::Bytes(b"pearl".to_vec())),
    ]));
    let expected = knot_types::RecordBody::from_cbor(&ipld).unwrap().cid();

    let fetched = common::get_json(
        &foster,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={REPO}&collection={COLLECTION}&rkey={RKEY}"
        ),
    )
    .await;
    assert_eq!(fetched["cid"], expected.to_string(), "{fetched}");
    assert_eq!(fetched["value"]["image"]["ref"]["$link"], BLOB);
    assert_eq!(fetched["value"]["nonce"]["$bytes"], "cGVhcmw");
}

#[tokio::test]
async fn un_acked_shadow_will_mint_n_erase_via_admin() {
    let world = fostering();
    seed_foster_record(&world).await;
    assert_eq!(
        world.layout.open(&repo_did()).unwrap().object_format(),
        knot_types::ObjectFormat::SHA1,
        "it must shadow in the layout's default format"
    );
    let (status, raw) = common::post_raw(
        &world,
        "/xrpc/org.tangled.temp.server.reMintShadow",
        common::basic_auth("admin", FOSTER_SECRET),
        serde_json::json!({ "repoDid": REPO, "objectFormat": "sha256" }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "re-mint must succeed: {}",
        String::from_utf8_lossy(&raw)
    );
    assert_eq!(
        world.layout.open(&repo_did()).unwrap().object_format(),
        knot_types::ObjectFormat::SHA256,
        "shadow storage was re-minted in origin's format"
    );
    let fetched = common::get_json(&world, &ticket_path()).await;
    assert_eq!(
        fetched["value"]["title"]["text"], "a feral pearl",
        "our feral ahh records survived the re-mint"
    );
    let (status, raw) = common::post_raw(
        &world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        common::basic_auth("admin", FOSTER_SECRET),
        serde_json::json!({
            "repoDid": REPO,
            "manifest": {
                "$type": "org.tangled.repo.manifest",
                "declaration": { "owner": FOSTER_OWNER, "name": "feralpearl" }
            },
            "records": [],
            "deletes": [{ "collection": COLLECTION, "rkey": RKEY }],
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "admin-erase must succeed: {}",
        String::from_utf8_lossy(&raw)
    );
    let body: serde_json::Value = serde_json::from_slice(&raw).unwrap_or(serde_json::Value::Null);
    assert!(body["results"][0]["error"].is_null(), "{body}");
    let (status, _, gone) = common::get(&world, &ticket_path()).await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "erased record no longer served: {}",
        String::from_utf8_lossy(&gone)
    );
    let surfaces = std::sync::Arc::clone(&world.state);
    let failed =
        tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&surfaces))
            .await
            .unwrap();
    assert_eq!(failed, 0, "boot pass reconciles state");
    let (status, _, _) = common::get(&world, &ticket_path()).await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "restart doesn't resurrect the erased record"
    );
    let bounds = knot_events::ReplayBounds::new(
        knot_events::ReplayEvents::new(1024).unwrap(),
        knot_events::ReplayBytes::new(16 << 20).unwrap(),
    );
    let replayed = world
        .state
        .firehose
        .replay(knot_events::EventCursor::START, bounds);
    let erased = replayed.events.iter().any(|event| {
        let frame = String::from_utf8_lossy(&event.frame);
        frame.contains("delete") && frame.contains(&format!("{COLLECTION}/{RKEY}"))
    });
    assert!(erased, "erase announced itself as delete over firehose");
}

#[tokio::test]
async fn a_repo_still_moving_refuses_new_tickets_until_the_fostered_ones_are_home() {
    let mut fostered = ticket_record("the fostered pearl");
    fostered["rkey"] = serde_json::json!("1");
    let (_foster, foster_addr, _, upgrade) = handover_pair(serde_json::json!([fostered]), 0).await;
    let state = Arc::clone(&upgrade.state);
    tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&state))
        .await
        .unwrap();
    std::fs::write(
        sidecar_path(&upgrade),
        serde_json::to_vec(&serde_json::json!({
            "repo": REPO, "foster": format!("http://{foster_addr}/"), "triggered_at": 0,
        }))
        .unwrap(),
    )
    .unwrap();
    let open = |title: &'static str| {
        let upgrade = &upgrade;
        async move {
            common::post_as(
                upgrade,
                &nsid("com.atproto.repo.createRecord"),
                &owner(),
                &ServiceDid::new(REPO).unwrap(),
                serde_json::json!({
                    "repo": REPO,
                    "collection": COLLECTION,
                    "record": {"$type": COLLECTION, "repo": REPO, "title": title, "body": "",
                        "state": "open", "createdAt": "2026-09-11T00:00:00Z"},
                }),
            )
            .await
        }
    };

    let (status, body) = open("too early").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    let outcome = trigger(&upgrade, foster_addr).await;
    assert_eq!(outcome["state"], "done", "{outcome}");
    let (status, body) = open("after the move").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body["uri"].as_str().unwrap().ends_with("/2"),
        "the new ticket numbers after the fostered one: {body}"
    );
}
