use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::{Body, to_bytes};
use bobbin_edge_index::{AvatarCid, CoverageWatch, EdgeStore};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_types::edges::Edge;
use bobbin_types::ids::SubjectRef;
use bobbin_xrpc::{AppState, router};
use http::{Request, StatusCode};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::string::AtUri;
use serde_json::{Value, json};
use tower::ServiceExt;
use url::Url;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";
const AVATAR: &str = "bafkreigh2akiscaildc7gnvtklbsfhdgwz72eolmpckbqr5ej26byp3uli";
const STALE: &str = "bafkreiedx5qqvn3xuvybdystmk5mgjvfokzfwvz7syhmtjmrb27opaotym";
const PIC: &str = "did:plc:pic";
const PLAIN: &str = "did:plc:plain";
const NOBODY: &str = "did:plc:nobody";

fn now_micros() -> u64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    elapsed.as_micros() as u64
}

struct Harness {
    server: MockServer,
    edges: Arc<EdgeStore>,
    state: AppState,
}

impl Harness {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let edges = Arc::new(EdgeStore::new(RuntimeHasher::default()));
        let state = AppState::new(
            Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
            SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap(),
            edges.clone(),
            Arc::new(CoverageWatch::new()),
            Arc::new(
                SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap(),
            ) as Arc<dyn SearchReader>,
            Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
            Arc::new(bobbin_xrpc::default_directory()),
        );
        let harness = Self {
            server,
            edges,
            state,
        };
        let avatar = AvatarCid::from_ipld(&AVATAR.parse().unwrap()).unwrap();
        harness
            .state
            .avatars
            .apply(&Did::new_owned(PIC).unwrap(), avatar);
        // slingshot still has an older profile. a view that asks it gets the wrong avatar
        harness
            .mount_record(
                PIC,
                "org.tangled.actor.profile",
                "self",
                json!({
                    "$type": "org.tangled.actor.profile",
                    "avatar": {
                        "$type": "blob",
                        "ref": { "$link": STALE },
                        "mimeType": "image/png",
                        "size": 1234
                    }
                }),
            )
            .await;
        harness
            .mount_record(
                PLAIN,
                "org.tangled.actor.profile",
                "self",
                json!({ "$type": "org.tangled.actor.profile", "description": "no picture" }),
            )
            .await;
        harness
    }

    async fn mount_record(&self, repo: &str, collection: &str, rkey: &str, value: Value) {
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.getRecord"))
            .and(query_param("repo", repo))
            .and(query_param("collection", collection))
            .and(query_param("rkey", rkey))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "uri": format!("at://{repo}/{collection}/{rkey}"),
                "cid": CID,
                "value": value
            })))
            .mount(&self.server)
            .await;
    }

    async fn follow(&self, follower: &str, subject: &str, micros: u64) {
        let source = format!("at://{follower}/org.tangled.graph.follow/{subject}");
        let edge = |subject| Edge {
            kind: Nsid::new_static("org.tangled.graph.follow").unwrap(),
            subject,
            source: AtUri::<DefaultStr>::new_owned(&source).unwrap(),
            sort_micros: micros,
        };
        self.edges.add(edge(SubjectRef::Global));
        self.edges
            .add(edge(SubjectRef::Did(Did::new_owned(subject).unwrap())));
        self.mount_record(
            follower,
            "org.tangled.graph.follow",
            subject,
            json!({
                "$type": "org.tangled.graph.follow",
                "subject": subject,
                "createdAt": "2026-10-01T00:00:00Z"
            }),
        )
        .await;
    }

    async fn profile_fetches(&self) -> usize {
        let requests = self.server.received_requests().await.unwrap();
        requests
            .iter()
            .filter(|request| {
                request
                    .url
                    .query_pairs()
                    .any(|(key, value)| key == "collection" && value == "org.tangled.actor.profile")
            })
            .count()
    }

    async fn get(&self, uri: &str) -> Value {
        let response = router(self.state.clone())
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice(&to_bytes(response.into_body(), 1 << 20).await.unwrap()).unwrap()
    }
}

#[tokio::test]
async fn timeline_profiles_read_the_avatar_cid_from_the_index() {
    let harness = Harness::new().await;
    let now = now_micros();
    harness.follow(PIC, PLAIN, now).await;
    harness.follow(NOBODY, PIC, now - 1).await;

    let body = harness.get("/xrpc/org.tangled.feed.getTimeline").await;
    let feed = body["feed"].as_array().unwrap();
    assert_eq!(feed.len(), 2, "{body}");

    let first = &feed[0]["event"];
    assert_eq!(first["actor"]["did"], PIC);
    assert_eq!(first["actor"]["avatarCid"], AVATAR);
    assert_eq!(first["subject"]["did"], PLAIN);
    assert!(first["subject"].get("avatarCid").is_none(), "{first}");

    let second = &feed[1]["event"];
    assert_eq!(second["actor"]["did"], NOBODY);
    assert!(second["actor"].get("avatarCid").is_none(), "{second}");
    assert_eq!(second["subject"]["did"], PIC);
    assert_eq!(second["subject"]["avatarCid"], AVATAR);
    assert_eq!(harness.profile_fetches().await, 0);
}

#[tokio::test]
async fn trending_people_read_the_avatar_cid_from_the_index() {
    let harness = Harness::new().await;
    let now = now_micros();
    harness.follow("did:plc:a", PIC, now).await;
    harness.follow("did:plc:b", PIC, now).await;
    harness.follow("did:plc:a", PLAIN, now).await;

    let body = harness.get("/xrpc/org.tangled.actor.getTrending").await;
    let people = body["people"].as_array().unwrap();
    let person = |did: &str| {
        people
            .iter()
            .find(|p| p["did"] == did)
            .unwrap_or_else(|| panic!("{did} missing from {body}"))
    };
    assert_eq!(person(PIC)["avatarCid"], AVATAR);
    assert!(person(PLAIN).get("avatarCid").is_none(), "{body}");
    assert_eq!(harness.profile_fetches().await, 0);
}
