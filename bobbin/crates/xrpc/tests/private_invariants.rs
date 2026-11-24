use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{CoverageWatch, EdgeStore};
use bobbin_knot_proxy::MirrorProxy;
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{OsEntropy, RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_space_sync::{PrivateIndex, ServiceSigner};
use bobbin_xrpc::{AppState, router};
use bytes::Bytes;
use http::{Request, StatusCode};
use jacquard_common::DefaultStr;
use jacquard_common::types::nsid::Nsid;
use k256::ecdsa::SigningKey;
use serde_json::json;
use tower::ServiceExt;
use url::Url;
use wiremock::MockServer;
mod common;

use bobbin_testkit::did;
use common::CID;

const OWNER: &str = "did:plc:nel";
const PEER: &str = "did:plc:squid";
const REPO: &str = "did:plc:reef";
const MANIFEST: &str = "org.tangled.repo.manifest";
const COLLABORATOR: &str = "org.tangled.graph.collaborator";

fn signer() -> ServiceSigner {
    let key = SigningKey::from_slice(&[5u8; 32]).unwrap();
    let mut bytes = vec![0x81, 0x26];
    bytes.extend_from_slice(&key.to_bytes());
    ServiceSigner::new(
        did("did:web:indexer"),
        &format!("z{}", bs58::encode(bytes).into_string()),
        Some(Url::parse("https://indexer.oyster.cafe").unwrap()),
        &OsEntropy,
    )
    .unwrap()
}

async fn seeded_app() -> (AppState, MockServer) {
    let server = MockServer::start().await;
    let state = AppState::new(
        Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
        SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap(),
        Arc::new(EdgeStore::new(RuntimeHasher::default())),
        Arc::new(CoverageWatch::new()),
        Arc::new(SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap())
            as Arc<dyn SearchReader>,
        Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
        Arc::new(bobbin_xrpc::default_directory()),
    );
    let index = PrivateIndex::new();
    index.note_space(
        Url::parse("https://knot.oyster.cafe").unwrap(),
        &did(REPO),
        None,
    );
    for (collection, rkey, value) in [
        (
            MANIFEST,
            "self",
            json!({
                "$type": MANIFEST,
                "declaration": {"owner": OWNER, "name": "Shell-Cove"},
                "createdAt": "2026-11-10T00:00:00Z"
            }),
        ),
        (COLLABORATOR, PEER, json!({"$type": COLLABORATOR})),
    ] {
        let record = bobbin_types::record::RecordBody {
            uri: jacquard_common::types::string::AtUri::<DefaultStr>::from_parts_owned(
                REPO, collection, rkey,
            )
            .unwrap(),
            cid: jacquard_common::types::string::Cid::<DefaultStr>::new_owned(CID.as_bytes())
                .unwrap(),
            value: bytes::Bytes::from(value.to_string()),
        };
        index.put_record(&did(REPO), record);
    }
    let state = state
        .with_private(Arc::new(index))
        .with_mirror(Some(Arc::new(
            MirrorProxy::new(
                &Url::parse(&server.uri()).unwrap(),
                Arc::new(SystemClock::new()),
                RuntimeHasher::default(),
            )
            .unwrap(),
        )));
    (state, server)
}

async fn get(state: &AppState, target: &str) -> (StatusCode, Bytes) {
    let response = router(state.clone())
        .oneshot(Request::get(target).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, body)
}

fn seed_edge(state: &AppState, kind: &str, subject: &str, source: &str) {
    let source = jacquard_common::types::string::AtUri::<DefaultStr>::new_owned(format!(
        "at://{source}/org.tangled.repo.manifest/self"
    ))
    .unwrap();
    let edge = bobbin_types::edges::Edge {
        kind: Nsid::new_owned(kind).unwrap(),
        subject: bobbin_types::ids::SubjectRef::Did(did(subject)),
        source: source.clone(),
        sort_micros: 0,
    };
    state.edges.upsert_source(&source, vec![edge]);
}

#[tokio::test]
async fn private_stuff_is_definitely_not_relayable() {
    let (state, server) = seeded_app().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .respond_with(wiremock::ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    seed_edge(&state, "sh.tangled.repo.source", REPO, "did:plc:forker");
    seed_edge(
        &state,
        "org.tangled.feed.subscription",
        REPO,
        "did:plc:subscriber",
    );
    for target in [
        format!("/xrpc/org.tangled.repo.getRepoByRepoDid?repoDid={REPO}"),
        format!("/xrpc/org.tangled.repo.getRepoByName?owner={OWNER}&name=Shell-Cove"),
        format!(
            "/xrpc/org.tangled.track.getTicket?uri=at://{REPO}/org.tangled.track.ticket/3zzzzzzzzzzz2"
        ),
        format!("/xrpc/org.tangled.temp.git.getArchive?repo={REPO}&ref=main"),
        format!(
            "/xrpc/org.tangled.temp.track.listTicketEvents?ticket=at://{REPO}/org.tangled.track.ticket/3zzzzzzzzzzz2"
        ),
        format!("/xrpc/org.tangled.temp.git.listBranches?repo={REPO}"),
        format!("/xrpc/org.tangled.repo.countIssues?subject={REPO}"),
        format!("/xrpc/org.tangled.repo.listIssues?subject={REPO}"),
        format!("/xrpc/org.tangled.repo.listCollaborators?subject={REPO}"),
        format!("/xrpc/org.tangled.repo.countForks?subject={REPO}"),
        format!("/xrpc/org.tangled.repo.listForks?subject={REPO}"),
        format!("/xrpc/org.tangled.temp.notification.listRecipients?subject={REPO}"),
    ] {
        assert_eq!(
            get(&state, &target).await.0,
            StatusCode::NOT_FOUND,
            "{target}"
        );
    }
    let (_, private) = get(
        &state,
        &format!("/xrpc/org.tangled.repo.getRepoByRepoDid?repoDid={REPO}"),
    )
    .await;
    assert_eq!(
        private.as_ref(),
        b"{\"error\":\"RecordNotFound\",\"message\":\"record not found\"}"
    );
}

#[tokio::test]
async fn did_doc_advertises_xrpc_with_or_without_a_signer() {
    let (state, _server) = seeded_app().await;
    let signer = signer();
    let state = state.with_service_did(signer.did().clone());
    let expected = json!({
        "id": "#tangled_bobbin",
        "type": "TangledBobbin",
        "serviceEndpoint": "https://indexer",
    });
    let (status, body) = get(&state, "/.well-known/did.json").await;
    assert_eq!(status, StatusCode::OK);
    let doc: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(doc["id"], signer.did().as_str());
    assert_eq!(doc["service"], json!([expected]));
    assert!(doc.get("verificationMethod").is_none());

    let original = signer.did_document();
    let state = state.with_signer(Some(Arc::new(signer)));
    let (status, body) = get(&state, "/.well-known/did.json").await;
    assert_eq!(status, StatusCode::OK);
    let doc: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(doc["id"], original["id"]);
    assert_eq!(doc["service"], json!([original["service"][0], expected]));
    let key = doc["verificationMethod"][0]["publicKeyMultibase"]
        .as_str()
        .unwrap();
    assert_eq!(
        &bs58::decode(&key[1..]).into_vec().unwrap()[..2],
        &[0xe7, 0x01]
    );
}

#[tokio::test]
async fn public_stuff_is_being_served_normally_regardless() {
    let (state, _server) = seeded_app().await;
    seed_edge(
        &state,
        "sh.tangled.repo.source",
        "did:plc:shore",
        "did:plc:forker",
    );
    seed_edge(
        &state,
        "org.tangled.feed.subscription",
        "did:plc:shore",
        "did:plc:subscriber",
    );
    let (_, forks) = get(
        &state,
        "/xrpc/org.tangled.repo.countForks?subject=did:plc:shore",
    )
    .await;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&forks).unwrap()["count"],
        json!(1)
    );
    let (_, recipients) = get(
        &state,
        "/xrpc/org.tangled.temp.notification.listRecipients?subject=did:plc:shore",
    )
    .await;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&recipients).unwrap()["dids"],
        json!(["did:plc:subscriber"])
    );
    let (_, private) = get(
        &state,
        &format!("/xrpc/org.tangled.repo.getRepoByRepoDid?repoDid={REPO}"),
    )
    .await;
    let (_, unknown) = get(
        &state,
        "/xrpc/org.tangled.repo.getRepoByRepoDid?repoDid=did:plc:unheardof",
    )
    .await;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&unknown).unwrap(),
        serde_json::from_slice::<serde_json::Value>(&private).unwrap()
    );
}
