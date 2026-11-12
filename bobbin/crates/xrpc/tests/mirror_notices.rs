use std::sync::Arc;

use axum::body::Body;
use bobbin_edge_index::{CoverageWatch, EdgeStore};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{OsEntropy, ReqwestHttp, RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_space_sync::{ServiceSigner, SpaceNotice};
use bobbin_xrpc::{AppState, router};
use http::{Request, StatusCode};
use jacquard_common::deps::fluent_uri::Uri;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_identity::JacquardResolver;
use jacquard_identity::resolver::PlcSource;
use k256::ecdsa::SigningKey;
use tokio::sync::mpsc;
use tower::ServiceExt;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const BOBBIN: &str = "did:web:bobbin.example";
const MIRROR: &str = "did:plc:mirrorxxxxxxxxxxxxxxxxxx";
const STRANGER: &str = "did:plc:strangerxxxxxxxxxxxxxxxx";
const GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";
const WRITE: &str = "org.tangled.space.notifyWrite";
const LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
const REEF: &str = "did:plc:reef";

fn signer(did: &str, seed: u8) -> ServiceSigner {
    let key = SigningKey::from_slice(&[seed; 32]).unwrap();
    let mut bytes = vec![0x81, 0x26];
    bytes.extend_from_slice(&key.to_bytes());
    ServiceSigner::new(
        Did::new_owned(did).unwrap(),
        &format!("z{}", bs58::encode(bytes).into_string()),
        None,
        &OsEntropy,
    )
    .unwrap()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

struct World {
    app: axum::Router,
    inbox: mpsc::Receiver<SpaceNotice>,
    mirror: ServiceSigner,
    stranger: ServiceSigner,
    _plc: MockServer,
}

async fn world() -> World {
    let plc = MockServer::start().await;
    let (mirror, stranger) = (signer(MIRROR, 3), signer(STRANGER, 4));
    for (did, signer) in [(MIRROR, &mirror), (STRANGER, &stranger)] {
        Mock::given(method("GET"))
            .and(path(format!("/{did}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(signer.did_document()))
            .mount(&plc)
            .await;
    }
    let directory =
        JacquardResolver::new(ReqwestHttp::new(reqwest::Client::new()), Default::default())
            .with_plc_source(PlcSource::PlcDirectory {
                base: Uri::parse(format!("{}/", plc.uri()).as_str())
                    .unwrap()
                    .to_owned(),
            });
    let base = Url::parse("http://127.0.0.1:1").unwrap();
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
    .with_mirror_notices(Did::new_owned(MIRROR).unwrap(), notices);
    World {
        app: router(state),
        inbox,
        mirror,
        stranger,
        _plc: plc,
    }
}

impl World {
    async fn post(&self, method: &str, from: &ServiceSigner, lxm: &str) -> StatusCode {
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
            .body(Body::from(format!(r#"{{"spaces":["{REEF}"]}}"#)))
            .unwrap();
        self.app.clone().oneshot(request).await.unwrap().status()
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
