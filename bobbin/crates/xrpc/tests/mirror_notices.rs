use std::sync::Arc;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{CoverageWatch, EdgeStore};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{OsEntropy, RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_space_sync::{Notices, NotifyRegistration, PrivateIndex, ServiceSigner, SpaceNotice};
use bobbin_xrpc::{AppState, router};
use http::{Request, Response, StatusCode};
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tower::ServiceExt;
use url::Url;
use wiremock::MockServer;

mod common;
use common::{now, plc_directory, signer};

const BOBBIN: &str = "did:web:bobbin.example";
const MIRROR: &str = "did:plc:mirrorxxxxxxxxxxxxxxxxxx";
const STRANGER: &str = "did:plc:strangerxxxxxxxxxxxxxxxx";
const GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";
const WRITE: &str = "org.tangled.space.notifyWrite";
const LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
const CONFIRM: &str = "org.tangled.space.confirmNotify";
const CHALLENGE: &str = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBA";
const REEF: &str = "did:plc:reef";

struct World {
    app: axum::Router,
    inbox: mpsc::Receiver<SpaceNotice>,
    mirror: ServiceSigner,
    stranger: ServiceSigner,
    registration: Arc<NotifyRegistration>,
    _plc: MockServer,
}

async fn world() -> World {
    let (mirror, stranger) = (signer(MIRROR, 3, None), signer(STRANGER, 4, None));
    let (plc, directory) = plc_directory(&[&mirror, &stranger]).await;
    let base = Url::parse("http://127.0.0.1:1").unwrap();
    let registration = Arc::new(NotifyRegistration::new(
        Url::parse("https://bobbin.example").unwrap(),
        &OsEntropy,
    ));
    let (notices, inbox) = mpsc::channel(8);
    let state = AppState::new(
        Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
        SlingshotClient::with_default_http(base).unwrap(),
        Arc::new(EdgeStore::new(RuntimeHasher::default())),
        Arc::new(CoverageWatch::new()),
        Arc::new(SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap())
            as Arc<dyn SearchReader>,
        Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
        Arc::new(directory),
    )
    .with_service_did(Did::new_owned(BOBBIN).unwrap())
    .with_mirror_notices(
        Did::new_owned(MIRROR).unwrap(),
        registration.clone(),
        Notices::new(notices, Arc::new(PrivateIndex::new())),
    );
    World {
        app: router(state),
        inbox,
        mirror,
        stranger,
        registration,
        _plc: plc,
    }
}

impl World {
    async fn post(&self, method: &str, from: &ServiceSigner, lxm: &str) -> StatusCode {
        self.post_json(method, from, lxm, json!({"spaces": [REEF]}))
            .await
            .status()
    }

    async fn post_json(
        &self,
        method: &str,
        from: &ServiceSigner,
        lxm: &str,
        body: Value,
    ) -> Response<Body> {
        let token = from.token(
            &Did::new_owned(BOBBIN).unwrap(),
            &Nsid::new_owned(lxm).unwrap(),
            now(),
        );
        let request = Request::builder()
            .method("POST")
            .uri(format!("/xrpc/{method}"))
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.app.clone().oneshot(request).await.unwrap()
    }

    fn heard(&mut self) -> Option<SpaceNotice> {
        self.inbox.try_recv().ok()
    }
}

#[tokio::test]
async fn a_notice_from_the_mirror_reaches_the_private_sync() {
    let mut world = world().await;
    let reef = || vec![Did::new_owned(REEF).unwrap()];
    assert_eq!(
        world.post(GRANTED, &world.mirror, GRANTED).await,
        StatusCode::OK
    );
    assert_eq!(world.heard(), Some(SpaceNotice::Changed(reef())));
    assert_eq!(
        world.post(LAPSED, &world.mirror, LAPSED).await,
        StatusCode::OK
    );
    assert_eq!(world.heard(), Some(SpaceNotice::Gone(reef())));
}

#[tokio::test]
async fn only_the_mirror_is_heard_and_only_for_the_method_it_signed() {
    let mut world = world().await;
    assert_eq!(
        world.post(GRANTED, &world.stranger, GRANTED).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        world.post(GRANTED, &world.mirror, WRITE).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(world.heard(), None);
}

#[tokio::test]
async fn notify_registration_echoes_only_for_the_mirror_with_the_issued_token() {
    let world = world().await;
    let input = || json!({"token": world.registration.token(), "challenge": CHALLENGE});
    let response = world
        .post_json(CONFIRM, &world.mirror, CONFIRM, input())
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let answer = to_bytes(response.into_body(), 1024).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&answer).unwrap(),
        json!({"challenge": CHALLENGE})
    );

    for (issuer, lxm, body) in [
        (&world.stranger, CONFIRM, input()),
        (&world.mirror, WRITE, input()),
        (
            &world.mirror,
            CONFIRM,
            json!({"token": CHALLENGE, "challenge": CHALLENGE}),
        ),
    ] {
        let response = world.post_json(CONFIRM, issuer, lxm, body).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    let invalid = json!({"token": world.registration.token(), "challenge": "a=="});
    let response = world
        .post_json(CONFIRM, &world.mirror, CONFIRM, invalid)
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}
