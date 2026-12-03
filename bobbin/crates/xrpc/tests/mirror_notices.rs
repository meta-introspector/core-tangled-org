use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{CoverageWatch, EdgeStore};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{OsEntropy, RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_space_sync::{
    NoticeInbox, Notices, NotifyRegistration, PrivateIndex, ServiceSigner, SpaceNotice,
    track_served,
};
use bobbin_xrpc::{AppState, router};
use http::{Request, Response, StatusCode};
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::tid::Tid;
use replicas::MemoryTopic;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;
use url::Url;
use wiremock::MockServer;

mod common;
use common::{now, plc_directory, private_index, seed_edge, signer};

const BOBBIN: &str = "did:web:bobbin.example";
const MIRROR: &str = "did:plc:mirrorxxxxxxxxxxxxxxxxxx";
const STRANGER: &str = "did:plc:strangerxxxxxxxxxxxxxxxx";
const GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";
const WRITE: &str = "org.tangled.space.notifyWrite";
const LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
const CONFIRM: &str = "org.tangled.space.confirmNotify";
const CHALLENGE: &str = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBA";
const REEF: &str = "did:plc:reef";
const OWNER: &str = "did:plc:nel";
const PEER: &str = "did:plc:squid";
const SUNNY: &str = "did:plc:sunny";
const WATERMARK: &str = "3kzzzzzzzzzz2";

struct World {
    app: axum::Router,
    inbox: NoticeInbox,
    index: Arc<PrivateIndex>,
    mirror: ServiceSigner,
    stranger: ServiceSigner,
    registration: Arc<NotifyRegistration>,
    _plc: MockServer,
}

async fn world() -> World {
    world_on(None).await
}

async fn world_on(topic: Option<&MemoryTopic>) -> World {
    let (mirror, stranger) = (signer(MIRROR, 3, None), signer(STRANGER, 4, None));
    let (plc, directory) = plc_directory(&[&mirror, &stranger]).await;
    let base = Url::parse("http://127.0.0.1:1").unwrap();
    let registration = Arc::new(NotifyRegistration::new(
        Url::parse("https://bobbin.example").unwrap(),
        &signer(BOBBIN, 5, None),
    ));
    let index = Arc::new(private_index(REEF, OWNER, PEER));
    let (notices, inbox) = Notices::channel(8, index.clone());
    let notices = match topic {
        Some(topic) => {
            let topic = signer(BOBBIN, 5, None).seal(
                Arc::new(topic.clone()),
                Arc::new(SystemClock::new()),
                Arc::new(OsEntropy),
            );
            let notices = notices.with_topic(topic.clone());
            let listener = Arc::new(notices.clone());
            replicas::follow(topic, listener, CancellationToken::new());
            notices
        }
        None => notices,
    };
    let edges = Arc::new(EdgeStore::new(RuntimeHasher::default()));
    for subject in [SUNNY, REEF] {
        seed_edge(&edges, "org.tangled.feed.star", subject, OWNER);
    }
    let state = AppState::new(
        Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
        SlingshotClient::with_default_http(base).unwrap(),
        edges,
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
        notices,
    );
    World {
        app: router(state),
        inbox,
        index,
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
        self.inbox.try_recv()
    }

    async fn reads(&self, viewer: &str) -> bool {
        let reef = Did::new_owned(REEF).unwrap();
        let viewer = Did::new_owned(viewer).unwrap();
        track_served(async { self.index.permits(&reef, Some(&viewer)) })
            .await
            .0
    }

    /// stands in for the worker's pull landing and settling the space
    async fn pulled(&self) {
        let reef = Did::new_owned(REEF).unwrap();
        for _ in 0..250 {
            self.index.caught_up(&reef, self.index.noticed(&reef));
            if self.reads(OWNER).await {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the instance never heard the topic");
    }

    async fn locks(&self, viewer: &str) -> bool {
        for _ in 0..250 {
            if !self.reads(viewer).await {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    async fn get(&self, uri: &str) -> (StatusCode, bytes::Bytes) {
        let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        (
            status,
            to_bytes(response.into_body(), 1 << 20).await.unwrap(),
        )
    }
}

fn collaborator_write(rev: &str) -> Value {
    json!({
        "space": REEF,
        "rev": rev,
        "ops": [{"action": "create", "collection": "org.tangled.graph.collaborator", "rkey": PEER}],
        "blocks": "",
    })
}

#[tokio::test]
async fn a_roster_change_sent_to_one_instance_locks_every_instance() {
    let topic = MemoryTopic::default();
    let instances = [world_on(Some(&topic)).await, world_on(Some(&topic)).await];
    for instance in &instances {
        instance
            .index
            .set_watermark(&Did::new_owned(REEF).unwrap(), Tid::new(WATERMARK).unwrap());
        instance.pulled().await;
        assert!(instance.reads(PEER).await);
    }
    let [sent, other] = &instances;
    let response = sent
        .post_json(
            WRITE,
            &sent.mirror,
            WRITE,
            collaborator_write("3mzzzzzzzzzz2"),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(sent.locks(PEER).await, "the instance the mirror reached");
    assert!(other.locks(PEER).await, "the other instance");
}

#[tokio::test]
async fn an_instance_without_a_subscription_keeps_private_reads_locked_but_answers_public_ones() {
    let topic = MemoryTopic::default();
    topic.refuse_subscribe(true);
    let (deaf, single) = (world_on(Some(&topic)).await, world().await);
    let reef = Did::new_owned(REEF).unwrap();
    deaf.index.caught_up(&reef, deaf.index.noticed(&reef));
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!deaf.reads(OWNER).await);
    assert!(single.reads(OWNER).await);
    for subject in [SUNNY, REEF] {
        let uri = format!("/xrpc/org.tangled.feed.countStars?subject={subject}");
        assert_eq!(deaf.get(&uri).await, single.get(&uri).await, "{subject}");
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
async fn a_write_locks_its_space_only_when_it_changes_who_may_read() {
    let world = world().await;
    let reef = Did::new_owned(REEF).unwrap();
    world
        .index
        .set_watermark(&reef, Tid::new("3kzzzzzzzzzz2").unwrap());
    let write = |rev: &str, collection: &str, rkey: &str| {
        json!({
            "space": REEF,
            "rev": rev,
            "ops": [{"action": "create", "collection": collection, "rkey": rkey}],
            "blocks": "",
        })
    };
    let reads = || async {
        track_served(async {
            world
                .index
                .permits(&reef, Some(&Did::new_owned(OWNER).unwrap()))
        })
        .await
        .0
    };
    for (rev, collection, rkey, locks) in [
        ("3lzzzzzzzzzz2", "org.tangled.track.ticket", "t2", false),
        // the last pull already read past 3j because it sits under the watermark
        (
            "3jzzzzzzzzzz2",
            "org.tangled.graph.collaborator",
            PEER,
            false,
        ),
        (
            "3mzzzzzzzzzz2",
            "org.tangled.graph.collaborator",
            PEER,
            true,
        ),
    ] {
        let response = world
            .post_json(WRITE, &world.mirror, WRITE, write(rev, collection, rkey))
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(reads().await, !locks, "{collection} at {rev}");
    }
}

#[tokio::test]
async fn any_instance_confirms_the_token_another_registered() {
    let (registered, answering) = (world().await, world().await);
    let input = json!({"token": registered.registration.token(), "challenge": CHALLENGE});
    let response = answering
        .post_json(CONFIRM, &answering.mirror, CONFIRM, input)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn only_the_mirror_is_heard_and_only_for_the_method_it_signed() {
    let mut world = world().await;
    assert_eq!(
        world
            .post_json(
                GRANTED,
                &world.stranger,
                GRANTED,
                json!({
                    "spaces": [REEF],
                    "leases": [{"space": REEF, "expiresAt": "2031-01-01T00:00:00Z"}],
                })
            )
            .await
            .status(),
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
