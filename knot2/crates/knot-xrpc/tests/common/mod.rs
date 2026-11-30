#![allow(dead_code)]

pub async fn serve(world: &World) -> std::net::SocketAddr {
    serve_router(world.router.clone()).await
}

pub async fn serve_router(router: axum::Router) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    addr
}

fn knot_multikey(world: &World) -> ActorId {
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    let sec1 = knot_runtime::Signer::public_key(&signer)
        .as_bytes()
        .to_vec();
    ActorId::new(knot_types::crypto::multikey(0xe7, &sec1)).unwrap()
}

pub async fn serve_local_plc(world: &World) -> std::net::SocketAddr {
    let multikey = knot_multikey(world);
    let endpoint = world.state.knot_service_url.clone();
    serve_router(axum::Router::new().route(
        "/{did}",
        axum::routing::get(
            move |axum::extract::Path(did): axum::extract::Path<String>| {
                let multikey = multikey.clone();
                let endpoint = endpoint.clone();
                async move {
                    let did = Did::new_owned(did).expect("the plc request path is a DID");
                    let doc = did_doc(&did, &multikey, Some(&endpoint), None, &[]);
                    let mut headers = axum::http::HeaderMap::new();
                    headers.insert(
                        axum::http::header::CONTENT_TYPE,
                        axum::http::HeaderValue::from_static("application/did+json"),
                    );
                    (headers, axum::Json(doc))
                }
            },
        ),
    ))
    .await
}

pub async fn serve_bob_pds(
    bob_did: &Did,
    attestation_rkey: &RecordRkey,
    subject_uri: &AtUri,
    subject_cid: &RecordCid,
) -> std::net::SocketAddr {
    let subject_cid = *subject_cid;
    let collection = RecordCollection::new("org.tangled.graph.attestation").unwrap();
    let uri = format!(
        "at://{}/{}/{}",
        bob_did.as_str(),
        collection.as_str(),
        attestation_rkey.as_str()
    );
    let value = serde_json::json!({
        "$type": collection.as_str(),
        "createdAt": "2026-09-11T00:00:00Z",
        "subject": { "uri": subject_uri.as_str(), "cid": subject_cid.cid().to_string() }
    });
    serve_router(axum::Router::new().route(
        "/xrpc/com.atproto.repo.getRecord",
        axum::routing::get(move || {
            let uri = uri.clone();
            let value = value.clone();
            async move {
                axum::Json(serde_json::json!({
                    "uri": uri,
                    "cid": subject_cid.cid().to_string(),
                    "value": value,
                }))
            }
        }),
    ))
    .await
}

pub fn git_router(world: &World) -> Router {
    let resolver = knot_pack::index_resolver(Arc::clone(&world.state.index));
    let (write, advertisement) = knot_pack::edge_routes(knot_pack::EdgeConfig {
        receive: Some(knot_xrpc::receive_advertiser(Arc::clone(&world.state))),
        authenticator: Some(knot_xrpc::read_authenticator(Arc::clone(&world.state))),
        ..knot_pack::EdgeConfig::serving(
            knot_acl::Repos::new(world.layout.clone()),
            resolver,
            Arc::new(knot_runtime::SystemClock),
        )
    });
    write
        .merge(advertisement.into_router())
        .merge(world.router.clone())
        .layer(axum::middleware::from_fn(tag_full_handshake))
}

pub async fn serve_pushes(world: &World) -> std::net::SocketAddr {
    serve_router(git_router(world)).await
}

pub fn tag_early<B>(mut request: http::Request<B>) -> http::Request<B> {
    request.extensions_mut().insert(knot_pack::EarlyData::Yes);
    request
}

// tests have no tls edge so untagged requests count as full handshakes
async fn tag_full_handshake(
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    if request.extensions().get::<knot_pack::EarlyData>().is_none() {
        request.extensions_mut().insert(knot_pack::EarlyData::No);
    }
    next.run(request).await
}

pub async fn http_push(
    work: &Path,
    addr: std::net::SocketAddr,
    did: &knot_types::RepoDid,
    actor: &knot_types::AccountDid,
    refspecs: &[&str],
) -> (bool, String) {
    let header = format!(
        "http.extraHeader=Authorization: Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!(
            "x-tangled-token:{}",
            service_jwt(&nsid("org.tangled.git.receivePack"), actor)
        ))
    );
    let url = format!("http://{addr}/{did}");
    let mut args = vec![
        "-c".to_string(),
        header,
        "push".to_string(),
        "-q".to_string(),
    ];
    args.push(url);
    args.extend(refspecs.iter().map(|spec| spec.to_string()));
    let work = work.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let output = std::process::Command::new("git")
            .args(&args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .current_dir(&work)
            .output()
            .expect("git is available");
        (
            output.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        )
    })
    .await
    .unwrap()
}

pub fn percent_encode(value: &str) -> String {
    value
        .as_bytes()
        .iter()
        .fold(String::with_capacity(value.len()), |mut out, byte| {
            match byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                true => out.push(*byte as char),
                false => out.push_str(&format!("%{byte:02X}")),
            }
            out
        })
}

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use base64::Engine;
use http::{HeaderMap, Request, StatusCode, header};
use k256::ecdsa::SigningKey;
use tower::ServiceExt;

use knot_atproto::Atproto;
use knot_git::Layout;
use knot_index::{Index, Resolved};
use knot_record::grant::GrantCollection;
use knot_record::manifest::{MANIFEST_RKEY, ManifestMeta, ManifestRecord, manifest_collection};
use knot_runtime::{
    FakeHttp, HttpRequest, HttpResponse, ManualClock, NetworkError, OsEntropy, UnixMicros,
};
use knot_secrets::{MasterKey, SealedStore};
use knot_types::{
    AccountDid, ActorId, AtUri, ContributionPolicy, Did, DidRkey, Indexers, KnotHostname, KnotId,
    KnotServiceUrl, Nsid, ObjectFormat, Oid, OwnerDid, RecordAddress, RecordCid, RecordCollection,
    RecordRkey, RepoDid, RepoName, RepoRkey, ServiceDid, UnixSeconds,
};
use knot_xrpc::{
    ArchiveLimit, Budgets, ByteLimits, CobLocks, GlobalQuota, LimitConfig, PerActorQuota,
    PreAuthLimiter, Reservations, ResponseLimit, XrpcState,
};

const KNOT_HOST: &str = "knot.nel.pet";
const OWNER: &str = "did:web:olaren.dev";
const FIXTURE_COLLECTION: &str = "org.tangled.test.record";
const TICKET_COLLECTION: &str = "org.tangled.track.ticket";

pub fn knot_host() -> KnotHostname {
    KnotHostname::new(KNOT_HOST).unwrap()
}

pub fn knot_service_did() -> ServiceDid {
    ServiceDid::new(format!("did:web:{KNOT_HOST}")).unwrap()
}

pub fn owner() -> AccountDid {
    AccountDid::new(OWNER).unwrap()
}

fn owner_did() -> OwnerDid {
    OwnerDid::new(OWNER).unwrap()
}

pub fn nsid(name: &str) -> Nsid {
    Nsid::new_owned(name).expect("the xrpc method is an NSID")
}

pub fn declared(did: &str, lxm: &[&str]) -> knot_types::Indexer {
    let lxm = lxm.iter().map(|method| nsid(method)).collect();
    knot_types::Indexer::new(knot_types::ServiceDid::new(did).unwrap(), lxm).unwrap()
}

pub fn bobbin() -> AccountDid {
    AccountDid::new("did:web:bobbin.example").unwrap()
}

pub fn stranger() -> AccountDid {
    AccountDid::new("did:plc:urchin").unwrap()
}

pub fn squid() -> AccountDid {
    AccountDid::new("did:plc:squid").unwrap()
}

pub fn kelp() -> AccountDid {
    AccountDid::new("did:plc:kelp").unwrap()
}

pub fn fencer() -> AccountDid {
    AccountDid::new("did:plc:fencer").unwrap()
}

pub fn ghost() -> RepoDid {
    RepoDid::new("did:plc:ghostfixture").unwrap()
}

pub fn world_declaring(lxm: &[&str]) -> World {
    let bobbin = declared(bobbin().as_str(), lxm);
    World::declaring(Indexers::new(vec![bobbin]).unwrap())
}

pub fn bearer_headers(method: &Nsid, actor: &AccountDid, audience: &ServiceDid) -> HeaderMap {
    bearer_headers_at(method, actor, audience, UnixSeconds::new(1_000))
}

pub fn bearer_headers_at(
    method: &Nsid,
    actor: &AccountDid,
    audience: &ServiceDid,
    now: UnixSeconds,
) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::AUTHORIZATION,
        format!("Bearer {}", service_jwt_at(method, actor, audience, now))
            .parse()
            .unwrap(),
    );
    headers
}

pub fn fixture_collection() -> RecordCollection {
    RecordCollection::new(FIXTURE_COLLECTION).unwrap()
}

pub fn ticket_collection() -> RecordCollection {
    RecordCollection::new(TICKET_COLLECTION).unwrap()
}

pub fn member_collection() -> RecordCollection {
    RecordCollection::new("org.tangled.knot.member").unwrap()
}

pub fn collaborator_collection() -> RecordCollection {
    RecordCollection::new("org.tangled.graph.collaborator").unwrap()
}

pub fn grant_body(
    repo: &RepoDid,
    collection: &RecordCollection,
    subject: &AccountDid,
    created_at: &str,
) -> serde_json::Value {
    serde_json::json!({
        "repo": repo,
        "collection": collection,
        "rkey": subject.as_str(),
        "record": {
            "$type": collection,
            "createdAt": created_at,
        },
    })
}

pub fn grant_delete_body(
    repo: &RepoDid,
    collection: &RecordCollection,
    subject: &AccountDid,
) -> serde_json::Value {
    serde_json::json!({
        "repo": repo,
        "collection": collection,
        "rkey": subject.as_str(),
    })
}

pub fn blob_cid_of(value: &serde_json::Value) -> knot_types::BlobCid {
    let sent = value.as_str().expect("a blob CID is a string");
    knot_types::BlobCid::new(cid::Cid::try_from(sent).expect("the CID parses"))
        .expect("the CID is raw sha2-256")
}

pub fn record_cid_of(value: &serde_json::Value) -> RecordCid {
    let sent = value.as_str().expect("a record CID is a string");
    RecordCid::new(cid::Cid::try_from(sent).expect("the CID parses"))
        .expect("the CID is dag-cbor sha2-256")
}

pub fn listed_cids(response: &serde_json::Value) -> Vec<knot_types::BlobCid> {
    response["cids"]
        .as_array()
        .map(|cids| cids.iter().map(blob_cid_of).collect())
        .unwrap_or_default()
}

pub fn commit_rev_of(response: &serde_json::Value) -> jacquard_common::types::tid::Tid {
    jacquard_common::types::tid::Tid::new(
        response["commit"]["rev"]
            .as_str()
            .expect("the write response has a rev"),
    )
    .expect("the rev parses as a TID")
}

pub fn rkey_of(response: &serde_json::Value) -> RecordRkey {
    RecordRkey::new(
        response["uri"]
            .as_str()
            .expect("the write response has a URI")
            .rsplit('/')
            .next()
            .expect("a URI ends in the rkey"),
    )
    .expect("a URI's tail is an rkey")
}

pub async fn create_ticket(
    world: &World,
    repo: &RepoDid,
    title: &str,
    body: &str,
) -> (RecordRkey, RecordCid) {
    let collection = ticket_collection();
    let (status, written) = post_as(
        world,
        &nsid("com.atproto.repo.createRecord"),
        &owner(),
        &ServiceDid::new(repo.as_str()).unwrap(),
        serde_json::json!({
            "repo": repo,
            "collection": &collection,
            "record": {
                "$type": &collection,
                "repo": repo,
                "title": title,
                "body": body,
                "state": "open",
                "createdAt": "2026-09-11T00:00:00Z"
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{written}");
    (rkey_of(&written), record_cid_of(&written["cid"]))
}

pub async fn create_patch(
    world: &World,
    repo: &RepoDid,
    ticket: &RecordRkey,
    base: &Oid,
    head: &Oid,
) -> (RecordRkey, RecordCid) {
    let (status, written) = post_as(
        world,
        &nsid("org.tangled.review.submitPatch"),
        &owner(),
        &ServiceDid::new(repo.as_str()).unwrap(),
        serde_json::json!({
            "repo": repo,
            "patch": {
                "ticket": ticket,
                "base": { "oid": base.to_hex() },
                "head": { "oid": head.to_hex() },
                "sourceRepo": repo
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{written}");
    (rkey_of(&written), record_cid_of(&written["cid"]))
}

#[derive(serde::Serialize)]
struct FixtureRecord<'a> {
    #[serde(rename = "$type")]
    record_type: &'a RecordCollection,
    #[serde(rename = "createdAt")]
    created_at: String,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

pub fn fixture_record(created_at: UnixSeconds) -> knot_types::RecordBody {
    let editor = owner();
    knot_types::RecordBody::new(
        serde_ipld_dagcbor::to_vec(&FixtureRecord {
            record_type: &fixture_collection(),
            created_at: chrono::DateTime::from_timestamp(created_at.get(), 0)
                .unwrap()
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            editor: &editor,
        })
        .unwrap(),
    )
    .unwrap()
}

pub type Responder = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, NetworkError> + Send + Sync>;

pub struct Sent {
    pub url: url::Url,
    pub authorization: Option<String>,
    pub body: serde_json::Value,
}

type Published = std::collections::HashMap<Did, Vec<(String, String)>>;

type WriteReplies = std::collections::VecDeque<(StatusCode, Option<&'static str>)>;

pub struct World {
    _dir: tempfile::TempDir,
    // keeps the import runner's shutdown sender alive for as long as the world is
    _shutdown: tokio::sync::watch::Sender<bool>,
    pub layout: Layout,
    pub lfs_dir: std::path::PathBuf,
    // the raw store so tests can seed and age objects without going through handlers
    pub lfs: Arc<knot_lfs::DiskStore>,
    pub router: Router,
    pub state: Arc<XrpcState<FakeHttp<Responder>, Arc<ManualClock>>>,
    clock: Arc<ManualClock>,
    plc_pds: Arc<std::sync::Mutex<std::collections::HashMap<Did, KnotServiceUrl>>>,
    plc_knots: Arc<std::sync::Mutex<std::collections::HashMap<Did, String>>>,
    services: Arc<std::sync::Mutex<Published>>,
    down: Arc<std::sync::Mutex<BTreeSet<String>>>,
    notify_tokens: Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>,
    write_replies: Arc<std::sync::Mutex<WriteReplies>>,
    held: Arc<Held>,
    sent: Arc<std::sync::Mutex<Vec<Sent>>>,
    limits: LimitConfig,
    plc_last_ops: Arc<std::sync::Mutex<std::collections::HashMap<Did, serde_json::Value>>>,
    declarations: Declarations,
    writer: knot_index::RepoIndexes,
}

#[derive(Default)]
struct Held {
    hosts: std::sync::Mutex<(BTreeSet<String>, usize)>,
    changed: std::sync::Condvar,
}

// held posts park worker threads and hang tokio shutdown if a panic skips release
pub struct HeldHost {
    held: Arc<Held>,
    host: String,
}

impl Drop for HeldHost {
    fn drop(&mut self) {
        let mut hosts = self
            .held
            .hosts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        hosts.0.remove(&self.host);
        self.held.changed.notify_all();
    }
}

type Declarations = Arc<std::sync::Mutex<std::collections::HashMap<(OwnerDid, RepoRkey), RepoDid>>>;

struct WorldSetup {
    admins: BTreeSet<AccountDid>,
    policy: knot_types::ContributionPolicy,
    legacy_admin_secret: Option<knot_xrpc::legacy_admin::LegacyAdminSecret>,
    git_http: Option<Arc<dyn knot_runtime::HttpTransport>>,
    slingshot: knot_atproto::Slingshot,
    proxy_trust: knot_types::ProxyTrust,
    indexers: Indexers,
    warmed: bool,
}

impl Default for WorldSetup {
    fn default() -> Self {
        Self {
            admins: BTreeSet::new(),
            policy: knot_types::ContributionPolicy::Anyone,
            legacy_admin_secret: None,
            git_http: None,
            slingshot: knot_atproto::Slingshot::new(
                "https://index.tangled.network".parse().unwrap(),
            )
            .unwrap(),
            proxy_trust: knot_types::ProxyTrust::default(),
            indexers: Indexers::default(),
            warmed: true,
        }
    }
}

impl World {
    pub fn publish_service(&self, did: &Did, id: &str, endpoint: &str) {
        self.services
            .lock()
            .unwrap()
            .entry(did.clone())
            .or_default()
            .push((id.to_string(), endpoint.to_string()));
    }

    pub async fn register_notify(&self, did: &Did, host: &str) {
        const REGISTER: &str = "org.tangled.space.registerNotify";
        let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([5; 32]);
        self.notify_token(host, &token);
        let actor = AccountDid::new(did.as_str()).unwrap();
        let headers = bearer_headers_at(
            &nsid(REGISTER),
            &actor,
            &knot_service_did(),
            self.state.now(),
        );
        let body = serde_json::json!({"endpoint": format!("https://{host}"), "token": token});
        let (status, answer) = post_raw(self, &format!("/xrpc/{REGISTER}"), headers, body).await;
        assert_eq!(status, StatusCode::OK, "register {host}: {answer:?}");
        let output: serde_json::Value = serde_json::from_slice(&answer).unwrap();
        assert_eq!(output, serde_json::json!({"created": true}));
        self.sent
            .lock()
            .unwrap()
            .retain(|sent| sent.url.path() != "/xrpc/org.tangled.space.confirmNotify");
    }

    pub fn reply_to_writes(
        &self,
        replies: impl IntoIterator<Item = (StatusCode, Option<&'static str>)>,
    ) {
        self.write_replies.lock().unwrap().extend(replies);
    }

    pub fn notify_token(&self, host: &str, token: &str) {
        self.notify_tokens
            .lock()
            .unwrap()
            .insert(host.to_owned(), token.to_owned());
    }

    pub fn set_host_down(&self, host: &str, down: bool) {
        let mut hosts = self.down.lock().unwrap();
        if down {
            hosts.insert(host.to_string());
        } else {
            hosts.remove(host);
        }
    }

    pub fn hold_host(&self, host: &str) -> HeldHost {
        self.held.hosts.lock().unwrap().0.insert(host.to_string());
        HeldHost {
            held: Arc::clone(&self.held),
            host: host.to_string(),
        }
    }

    pub async fn waiting_on_held(&self, count: usize) {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while self.held.hosts.lock().unwrap().1 < count {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("a post reaches the held host");
    }

    pub fn sent(&self) -> Vec<Sent> {
        std::mem::take(&mut *self.sent.lock().unwrap())
    }
    pub fn publish_plc_pds(&self, did: &Did, pds: &KnotServiceUrl) {
        self.plc_pds
            .lock()
            .unwrap()
            .insert(did.clone(), pds.clone());
    }

    pub fn publish_plc_knot(&self, did: &str, knot: &str) {
        self.plc_knots
            .lock()
            .unwrap()
            .insert(Did::new_owned(did).unwrap(), knot.to_string());
    }

    pub async fn restarted(self) -> Self {
        self.reboot(true).await
    }

    pub async fn restarted_while_warming(self) -> Self {
        self.reboot(false).await
    }

    async fn reboot(self, warmed: bool) -> Self {
        let stopped = tokio_util::sync::CancellationToken::new();
        stopped.cancel();
        knot_xrpc::notify::run_sweeper(Arc::clone(&self.state), stopped).await;
        knot_xrpc::persist_leases(
            &self.state.index,
            &self.state.repos,
            &self.state.knot_did,
            self.state.now(),
        );
        let setup = WorldSetup {
            admins: self.state.admins.clone(),
            indexers: self.state.indexers.clone(),
            warmed,
            ..WorldSetup::default()
        };
        let now = knot_runtime::Clock::now_unix_micros(&*self.clock);
        let services = self.services.lock().unwrap().clone();
        let limits = self.limits;
        let dir = {
            let old = self;
            let World { _dir, .. } = old;
            _dir
        };
        let world = Self::assemble(
            true,
            ByteLimits::default(),
            ObjectFormat::SHA1,
            limits,
            setup,
            Some((dir, now)),
        );
        *world.services.lock().unwrap() = services;
        world
    }
    pub fn settle_plc(&self, did: &RepoDid) {
        let signer = self.state.secrets.signer(&self.state.knot_did).unwrap();
        let nonce = knot_atproto::MintNonce::mint(
            &OsEntropy,
            &OwnerDid::new("did:plc:boltfulboy").unwrap(),
            &RepoRkey::new("settled").unwrap(),
        );
        let prepared =
            knot_atproto::prepare_repo_did(&signer, &self.state.knot_service_url, &nonce).unwrap();
        self.plc_last_ops.lock().unwrap().insert(
            Did::new_owned(did.as_str()).unwrap(),
            prepared.operation().clone(),
        );
    }
    pub fn advance(&self, delta: std::time::Duration) {
        self.clock.advance(delta);
    }

    pub fn new() -> Self {
        Self::build(true, ByteLimits::default(), ObjectFormat::SHA1)
    }

    pub fn unshed() -> Self {
        Self::build_with_limits(
            true,
            ByteLimits::default(),
            ObjectFormat::SHA1,
            LimitConfig::unmetered(),
        )
    }

    pub fn sha256() -> Self {
        Self::build(true, ByteLimits::default(), ObjectFormat::SHA256)
    }

    pub fn warming() -> Self {
        Self::build(false, ByteLimits::default(), ObjectFormat::SHA1)
    }

    pub fn warming_unmetered() -> Self {
        Self::build_with_limits(
            false,
            ByteLimits::default(),
            ObjectFormat::SHA1,
            LimitConfig::unmetered(),
        )
    }

    pub fn with_response_limit(response: ResponseLimit) -> Self {
        Self::build(
            true,
            ByteLimits {
                response,
                ..ByteLimits::default()
            },
            ObjectFormat::SHA1,
        )
    }

    pub fn with_archive_limit(archive: ArchiveLimit) -> Self {
        Self::build(
            true,
            ByteLimits {
                archive,
                ..ByteLimits::default()
            },
            ObjectFormat::SHA1,
        )
    }

    fn tailored(setup: WorldSetup) -> Self {
        Self::assemble(
            true,
            ByteLimits::default(),
            ObjectFormat::SHA1,
            LimitConfig::default(),
            setup,
            None,
        )
    }

    pub fn administered() -> Self {
        Self::tailored(WorldSetup {
            admins: BTreeSet::from([owner()]),
            ..WorldSetup::default()
        })
    }

    pub fn fostering(secret: &str) -> Self {
        Self::tailored(WorldSetup {
            legacy_admin_secret: knot_xrpc::legacy_admin::LegacyAdminSecret::new(secret).ok(),
            ..WorldSetup::default()
        })
    }

    pub fn fostering_administered_by(secret: &str, admin: AccountDid) -> Self {
        Self::tailored(WorldSetup {
            admins: BTreeSet::from([admin]),
            legacy_admin_secret: knot_xrpc::legacy_admin::LegacyAdminSecret::new(secret).ok(),
            ..WorldSetup::default()
        })
    }

    pub fn fostering_with_grace(secret: &str) -> Self {
        let limits = knot_runtime::HttpLimits {
            block_private_addresses: false,
            ..knot_runtime::HttpLimits::default()
        };
        Self::tailored(WorldSetup {
            legacy_admin_secret: knot_xrpc::legacy_admin::LegacyAdminSecret::new(secret).ok(),
            git_http: Some(Arc::new(knot_runtime::ReqwestHttp::new(limits).unwrap())),
            ..WorldSetup::default()
        })
    }

    pub fn pulling(
        git_http: Arc<dyn knot_runtime::HttpTransport>,
        slingshot: knot_atproto::Slingshot,
    ) -> Self {
        Self::tailored(WorldSetup {
            admins: BTreeSet::from([owner()]),
            git_http: Some(git_http),
            slingshot,
            ..WorldSetup::default()
        })
    }

    pub fn behind_proxy() -> Self {
        Self::tailored(WorldSetup {
            proxy_trust: knot_types::ProxyTrust::new(
                Some(http::HeaderName::from_static("x-forwarded-for")),
                knot_types::TrustedProxies::default(),
            ),
            ..WorldSetup::default()
        })
    }

    pub fn under(policy: knot_types::ContributionPolicy) -> Self {
        Self::tailored(WorldSetup {
            policy,
            ..WorldSetup::default()
        })
    }

    pub fn declaring(indexers: Indexers) -> Self {
        Self::tailored(WorldSetup {
            indexers,
            ..WorldSetup::default()
        })
    }

    pub fn declaring_with_operator(indexers: Indexers) -> Self {
        Self::tailored(WorldSetup {
            admins: BTreeSet::from([fencer()]),
            indexers,
            ..WorldSetup::default()
        })
    }

    pub fn declaring_administered(indexers: Indexers) -> Self {
        Self::tailored(WorldSetup {
            admins: BTreeSet::from([owner()]),
            indexers,
            ..WorldSetup::default()
        })
    }

    // the pre-auth limiter would shed racing requests
    pub fn declaring_unmetered(indexers: Indexers) -> Self {
        Self::assemble(
            true,
            ByteLimits::default(),
            ObjectFormat::SHA1,
            LimitConfig::unmetered(),
            WorldSetup {
                admins: BTreeSet::from([owner()]),
                indexers,
                ..WorldSetup::default()
            },
            None,
        )
    }

    fn build(rebuilt: bool, byte_limits: ByteLimits, object_format: ObjectFormat) -> Self {
        Self::build_with_limits(rebuilt, byte_limits, object_format, LimitConfig::default())
    }

    fn build_with_limits(
        rebuilt: bool,
        byte_limits: ByteLimits,
        object_format: ObjectFormat,
        limits: LimitConfig,
    ) -> Self {
        Self::assemble(
            rebuilt,
            byte_limits,
            object_format,
            limits,
            WorldSetup::default(),
            None,
        )
    }

    fn assemble(
        rebuilt: bool,
        byte_limits: ByteLimits,
        object_format: ObjectFormat,
        limits: LimitConfig,
        setup: WorldSetup,
        reuse: Option<(tempfile::TempDir, UnixMicros)>,
    ) -> Self {
        let WorldSetup {
            admins,
            policy,
            legacy_admin_secret,
            git_http,
            slingshot,
            proxy_trust,
            indexers,
            warmed,
        } = setup;
        let restarting = reuse.is_some();
        let (dir, started) =
            reuse.unwrap_or_else(|| (tempfile::tempdir().unwrap(), UnixMicros::new(1_000_000_000)));
        let scan_path = dir.path().join("repos");
        std::fs::create_dir_all(&scan_path).unwrap();
        let knot = KnotId::new(format!("did:web:{KNOT_HOST}")).unwrap();
        let layout = Layout::new(&scan_path)
            .with_object_format(object_format)
            .reserving_meta(&knot)
            .unwrap();
        layout.bootstrap_meta(&knot).unwrap();
        let meta_path = layout.meta_path(&knot).unwrap();
        let (index, repo_indexes) = Index::new(&knot, layout.clone()).split_repo_indexes();
        let index = Arc::new(index);
        if rebuilt {
            index.rebuild().unwrap();
        }
        if restarting {
            if warmed {
                index.warm_collaborators();
            }
            let now = UnixSeconds::new((started.get() / 1_000_000) as i64);
            knot_xrpc::load_leases(&index, &knot_acl::Repos::new(layout.clone()), &knot, now);
        }

        let plc_pds = Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        let plc_knots = Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        let pds_of = Arc::clone(&plc_pds);
        let knots_of = Arc::clone(&plc_knots);
        let services = Arc::new(std::sync::Mutex::new(Published::new()));
        let services_of = Arc::clone(&services);
        let down = Arc::new(std::sync::Mutex::new(BTreeSet::new()));
        let down_of = Arc::clone(&down);
        let notify_tokens = Arc::new(std::sync::Mutex::new(std::collections::HashMap::<
            String,
            String,
        >::new()));
        let tokens = Arc::clone(&notify_tokens);
        let held = Arc::new(Held::default());
        let held_of = Arc::clone(&held);
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sent_of = Arc::clone(&sent);
        let write_replies = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::<(
            StatusCode,
            Option<&'static str>,
        )>::new()));
        let replies = Arc::clone(&write_replies);
        let plc_last_ops = Arc::new(std::sync::Mutex::new(std::collections::HashMap::<
            Did,
            serde_json::Value,
        >::new()));
        let last_ops_of = Arc::clone(&plc_last_ops);
        let declarations = Declarations::default();
        let declared_by = Arc::clone(&declarations);
        let responder: Responder = Box::new(move |request| {
            let host = request.url.host_str().unwrap_or_default();
            if host == "index.tangled.network" {
                let query: std::collections::HashMap<_, _> = request.url.query_pairs().collect();
                let declared = OwnerDid::new(query["repo"].as_ref())
                    .ok()
                    .zip(RepoRkey::new(query["rkey"].as_ref()).ok())
                    .and_then(|key| declared_by.lock().unwrap().get(&key).cloned());
                return Ok(match declared {
                    Some(repo) => HttpResponse {
                        status: StatusCode::OK,
                        headers: http::HeaderMap::new(),
                        body: Bytes::from(format!(r#"{{"value":{{"repo":"{repo}"}}}}"#)),
                    },
                    None => HttpResponse {
                        status: StatusCode::NOT_FOUND,
                        headers: http::HeaderMap::new(),
                        body: Bytes::new(),
                    },
                });
            }
            if request.method == http::Method::POST {
                if down_of.lock().unwrap().contains(host) {
                    return Err(NetworkError::Connect(format!("{host} is down")));
                }
                let mut hosts = held_of.hosts.lock().unwrap();
                if hosts.0.contains(host) {
                    hosts.1 += 1;
                    while hosts.0.contains(host) {
                        hosts = held_of.changed.wait(hosts).unwrap();
                    }
                }
                drop(hosts);
            }
            if request.method == http::Method::POST
                || request.url.path() == "/xrpc/com.atproto.repo.getRecord"
            {
                sent_of.lock().unwrap().push(Sent {
                    url: request.url.clone(),
                    authorization: request
                        .headers
                        .get(header::AUTHORIZATION)
                        .and_then(|value| value.to_str().ok())
                        .map(str::to_string),
                    body: request
                        .body
                        .as_ref()
                        .and_then(|body| serde_json::from_slice(body).ok())
                        .unwrap_or_default(),
                });
            }
            if request.url.path() == "/xrpc/org.tangled.space.notifyWrite"
                && let Some((status, retry_after)) = replies.lock().unwrap().pop_front()
            {
                let mut headers = http::HeaderMap::new();
                if let Some(retry_after) = retry_after {
                    headers.insert(
                        header::RETRY_AFTER,
                        http::HeaderValue::from_static(retry_after),
                    );
                }
                return Ok(HttpResponse {
                    status,
                    headers,
                    body: bytes::Bytes::from_static(b"{}"),
                });
            }
            if request.url.path() == "/xrpc/org.tangled.space.confirmNotify" {
                let body: serde_json::Value =
                    serde_json::from_slice(request.body.as_ref().unwrap()).unwrap();
                let accepted = tokens
                    .lock()
                    .unwrap()
                    .get(host)
                    .is_some_and(|token| body["token"] == token.as_str());
                let challenge = if accepted {
                    body["challenge"].clone()
                } else {
                    serde_json::json!("the wrong challenge")
                };
                return Ok(HttpResponse {
                    status: StatusCode::OK,
                    headers: http::HeaderMap::new(),
                    body: serde_json::to_vec(&serde_json::json!({"challenge": challenge}))
                        .unwrap()
                        .into(),
                });
            }
            if host == "plc.directory"
                && let Some(did) = request.url.path().strip_suffix("/log/last")
            {
                let last_op = Did::new_owned(did.trim_start_matches('/'))
                    .ok()
                    .and_then(|did| last_ops_of.lock().unwrap().get(&did).cloned());
                return Ok(match last_op {
                    Some(op) => HttpResponse {
                        status: StatusCode::OK,
                        headers: http::HeaderMap::new(),
                        body: Bytes::from(op.to_string()),
                    },
                    None => HttpResponse {
                        status: StatusCode::NOT_FOUND,
                        headers: http::HeaderMap::new(),
                        body: Bytes::new(),
                    },
                });
            }
            let did = match host {
                "plc.directory" => Some(request.url.path().trim_start_matches('/').to_string()),
                host if request.url.path().ends_with("/.well-known/did.json") => {
                    Some(format!("did:web:{host}"))
                }
                _ => None,
            }
            .and_then(|did| Did::new_owned(did).ok());
            let body = match did {
                Some(did) => {
                    let knot = knots_of.lock().unwrap().get(&did).cloned();
                    did_doc_at(
                        &did,
                        // did:web dids here are services and services have no pds
                        pds_of
                            .lock()
                            .unwrap()
                            .get(&did)
                            .cloned()
                            .or_else(|| (!did.as_str().starts_with("did:web:")).then(default_pds))
                            .as_ref(),
                        knot.as_deref(),
                        &services_of
                            .lock()
                            .unwrap()
                            .get(&did)
                            .cloned()
                            .unwrap_or_default(),
                    )
                }
                None => Bytes::new(),
            };
            Ok(HttpResponse {
                status: StatusCode::OK,
                headers: http::HeaderMap::new(),
                body,
            })
        });
        let clock = Arc::new(ManualClock::new(started));
        let atproto = Arc::new(Atproto::new(
            FakeHttp::new(responder),
            Arc::clone(&clock),
            knot.clone(),
            knot_atproto::PlcDirectory::new(url::Url::parse("https://plc.directory/").unwrap())
                .unwrap(),
            Some(slingshot),
        ));
        let secrets = Arc::new(
            SealedStore::open(
                dir.path().join("keys.sealed"),
                &MasterKey::new([7u8; 32]).unwrap(),
                Box::new(OsEntropy),
            )
            .unwrap(),
        );
        secrets.ensure(&knot).unwrap();

        let lfs_store = dir.path().join("lfs");
        let lfs_handle = {
            std::fs::create_dir_all(&lfs_store).unwrap();
            knot_lfs::LfsHandle::open(
                knot_lfs::LfsStorePath::new(&lfs_store),
                knot_lfs::LfsSize::new(64 * 1024 * 1024),
                knot_lfs::FreeSpaceFloor::new(0),
            )
            .unwrap()
        };
        let raw_lfs = Arc::clone(&lfs_handle.store);
        let lfs = knot_xrpc::LfsWeb::new(knot_acl::Lfs::new(lfs_handle), 8);

        let (imports, import_jobs) = knot_xrpc::imports::ImportQueue::channel();
        let (notify, notices) = knot_xrpc::notify::NotifyQueue::channel();
        let shutdown = tokio::sync::watch::channel(false);
        let fostering = legacy_admin_secret.is_some();
        let firehose = Arc::new(
            knot_events::EventLog::new(
                Arc::clone(&clock),
                knot_events::ReplayBounds::new(
                    knot_events::ReplayEvents::new(if fostering { 64 } else { 8 }).unwrap(),
                    knot_events::ReplayBytes::new(16 << 20).unwrap(),
                ),
            )
            .with_frame_log(&meta_path.join("firehose"))
            .unwrap(),
        );
        let outbox = knot_xrpc::Outbox::open(&meta_path, Default::default());
        let state = Arc::new(XrpcState {
            imports,
            handover_sessions: Arc::new(knot_xrpc::handover::HandoverSessions::default()),
            repos: knot_acl::Repos::new(layout.clone()),
            index,
            repo_indexes: knot_acl::RepoIndexes::new(repo_indexes.clone()),
            atproto,
            secrets,
            entropy: Arc::new(OsEntropy),
            invite_codes: Default::default(),
            admins,
            admission: knot_types::AdmissionPolicy::Closed,
            contribution_policy: policy,
            knot_repo: knot_xrpc::knot_repo(&knot).unwrap(),
            knot_did: knot,
            knot_hostname: KnotHostname::new(KNOT_HOST).unwrap(),
            meta_path,
            knot_service_url: knot_types::KnotServiceUrl::new(format!("https://{KNOT_HOST}"))
                .unwrap(),
            writes: Arc::new(knot_resource::SubjectLimiter::new(
                knot_resource::RateLimit {
                    burst: knot_xrpc::Burst::literal(1_000),
                    refill: knot_xrpc::RefillMicros::literal(1_000),
                },
            )),
            social_budget: knot_resource::SocialBudgetBytes::new(1 << 28),
            limiter: Arc::new(PreAuthLimiter::with_config(limits)),
            cob_locks: Arc::new(CobLocks::default()),
            reservations: Arc::new(Reservations::new(
                knot_xrpc::ReservationTtl::new(1_000_000),
                PerActorQuota::new(16),
                GlobalQuota::new(16),
            )),
            proxy_trust,
            byte_limits,
            budgets: Budgets::default(),
            git_http: git_http.unwrap_or_else(|| {
                Arc::new(FakeHttp::new(|_request: &HttpRequest| {
                    Err(NetworkError::Connect(
                        "no git upstream is served in this test".to_string(),
                    ))
                }))
            }),
            pack_limits: knot_pack::PackLimits::default(),
            service_owner: AccountDid::new(OWNER).unwrap(),
            legacy_admin_secret,
            description: Default::default(),
            subscriber_admission: Arc::new(knot_events::SubscriberAdmission::new(
                knot_events::GlobalSubscriberLimit::new(16),
                knot_events::PerPeerSubscriberLimit::new(4),
            )),
            maintenance: knot_maintenance::MaintenanceHandle::disabled(),
            appview: knot_types::AppviewEndpoint::new("https://tangled.test").unwrap(),
            slots: knot_resource::Slots::testing(8),
            lfs,
            catalog: Arc::new(knot_messages::Catalog::defaults()),
            firehose,
            rkeys: Default::default(),
            read_only: false,
            outbox,
            indexers,
            notify,
        });
        // the runner lives like it does in the server, so wakes from tests are processed
        tokio::spawn(knot_xrpc::imports::run(
            Arc::clone(&state),
            import_jobs,
            shutdown.1.clone(),
        ));
        tokio::spawn(knot_xrpc::notify::run(
            Arc::clone(&state),
            notices,
            shutdown.1,
        ));
        let did_document = knot_atproto::knot_did_document(
            &state.knot_did,
            &knot_runtime::Signer::public_key(&state.secrets.signer(&state.knot_did).unwrap()),
            &state.knot_service_url,
        );
        let router = match fostering {
            true => knot_xrpc::router(Arc::clone(&state))
                .merge(knot_xrpc::foster::router(Arc::clone(&state))),
            false => knot_xrpc::router(Arc::clone(&state)),
        }
        .route(
            "/.well-known/did.json",
            axum::routing::get(move || {
                let document = did_document.clone();
                async move { axum::Json(document) }
            }),
        );
        Self {
            _dir: dir,
            _shutdown: shutdown.0,
            layout,
            lfs_dir: lfs_store,
            lfs: raw_lfs,
            router,
            state,
            clock,
            plc_pds,
            plc_knots,
            services,
            down,
            notify_tokens,
            write_replies,
            held,
            sent,
            limits,
            plc_last_ops,
            declarations,
            writer: repo_indexes,
        }
    }

    pub fn fixture_repo(&self, name: &str, visibility: knot_types::Visibility) -> RepoDid {
        let did = RepoDid::new(format!("did:plc:{name}fixture")).unwrap();
        self.layout.create(&did).unwrap();
        self.register_as(
            &did,
            &RepoName::new(name).unwrap(),
            &RepoRkey::new(name).unwrap(),
            visibility,
        );
        self.state.index.ensure_collaborators(&did).unwrap();
        did
    }

    // the records createRepo writes, minus the chain
    pub fn list_indexers(&self, repo: &RepoDid, indexers: &Indexers) {
        self.list_indexers_as(repo, indexers, &owner(), &[]);
    }

    pub fn list_indexers_as(
        &self,
        repo: &RepoDid,
        indexers: &Indexers,
        editor: &AccountDid,
        blocked: &[knot_types::ServiceDid],
    ) {
        self.write_indexer_lists_as(repo, indexers, editor, blocked);
        self.state.index.refresh_indexers(repo).unwrap();
    }

    pub fn write_indexer_lists_as(
        &self,
        repo: &RepoDid,
        indexers: &Indexers,
        editor: &AccountDid,
        blocked: &[knot_types::ServiceDid],
    ) {
        use knot_record::indexers::{
            AllowRecord, BLOCKS_RKEY, BlocksRecord, allow_collection, allow_rkey, blocks_collection,
        };

        let at = UnixSeconds::new(1_000);
        let blocks = BlocksRecord::new(blocked.to_vec(), at, owner())
            .unwrap()
            .body()
            .unwrap();
        self.open_social_record(
            repo,
            RecordAddress::new(blocks_collection(), RecordRkey::new(BLOCKS_RKEY).unwrap()),
            blocks,
        );
        for indexer in indexers.iter() {
            let body = AllowRecord::new(indexer, at, editor.clone())
                .unwrap()
                .body()
                .unwrap();
            let address =
                RecordAddress::new(allow_collection(), allow_rkey(indexer.did()).unwrap());
            self.open_social_record(repo, address, body);
        }
    }

    // opens the manifest the way createRepo does, which lets a publish go through the real route
    pub fn open_manifest(
        &self,
        repo: &RepoDid,
        name: &str,
        visibility: knot_types::Visibility,
    ) -> String {
        let meta = ManifestMeta {
            visibility: Some(visibility),
            ..ManifestMeta::default()
        };
        let body = manifest_body(&owner_did(), &RepoName::new(name).unwrap(), meta);
        let version = body.cid().to_string();
        self.open_social_record(repo, manifest_address(), body);
        version
    }

    fn open_social_record(
        &self,
        repo: &RepoDid,
        address: RecordAddress,
        body: knot_types::RecordBody,
    ) {
        let signer = self.state.secrets.signer(&self.state.knot_did).unwrap();
        let did = jacquard_common::types::did::Did::new_owned(repo.as_str()).unwrap();
        let index = match *repo == self.state.knot_repo {
            true => self.state.repo_indexes.meta(),
            false => self
                .state
                .repo_indexes
                .of(&knot_acl::ReadGrant::internal(repo.clone())),
        }
        .unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut index = index.lock().unwrap();
                let knot_index::RepoIndex {
                    store, mst, social, ..
                } = &mut *index;
                let chain_address = knot_index::chain_address(&address);
                let old = store
                    .record_bytes_at_tip(&chain_address)
                    .unwrap()
                    .map(|bytes| knot_types::RecordBody::new(bytes).unwrap());
                let mut tx = store.begin(mst).unwrap();
                let at = tx.cid_after_this_write(&chain_address).unwrap();
                tx.put_bytes(chain_address, at, body.as_bytes()).unwrap();
                if tx.is_empty() {
                    return;
                }
                tx.commit(
                    &did,
                    &knot_record::CommitSigner::new(&signer),
                    |prev| jacquard_common::types::tid::Ticker::new().next(prev.cloned()),
                    &jacquard_common::types::string::Datetime::now(),
                )
                .unwrap();
                social.put(&address, old.as_ref(), &body);
            });
        });
        self.state.index.record_written(repo, &address, &body);
    }

    pub fn list_default_indexers(&self, repo: &RepoDid) {
        self.list_indexers(repo, &self.state.indexers.clone());
    }

    pub fn register(&self, did: &RepoDid, name: &RepoName, rkey: &RepoRkey) {
        self.register_as(did, name, rkey, knot_types::Visibility::default());
    }

    pub fn register_as(
        &self,
        did: &RepoDid,
        name: &RepoName,
        rkey: &RepoRkey,
        visibility: knot_types::Visibility,
    ) {
        self.write_registration(did, name, rkey, visibility);
        self.state.index.refresh_manifest(did);
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    tokio::runtime::Runtime::new()
                        .unwrap()
                        .block_on(knot_xrpc::announce_tips(
                            Arc::clone(&self.state),
                            vec![did.clone()],
                            tokio_util::sync::CancellationToken::new(),
                        ))
                })
                .join()
                .unwrap();
        });
    }

    pub fn register_for(
        &self,
        owner: &OwnerDid,
        did: &RepoDid,
        name: &RepoName,
        visibility: knot_types::Visibility,
    ) {
        let rkey = RepoRkey::from_repo_name(name).unwrap();
        self.write_registration_for(owner, did, name, &rkey, visibility);
        self.state.index.refresh_manifest(did);
    }

    pub fn write_registration(
        &self,
        did: &RepoDid,
        name: &RepoName,
        rkey: &RepoRkey,
        visibility: knot_types::Visibility,
    ) {
        self.write_registration_for(&owner_did(), did, name, rkey, visibility);
    }

    fn write_registration_for(
        &self,
        owner: &OwnerDid,
        did: &RepoDid,
        name: &RepoName,
        rkey: &RepoRkey,
        visibility: knot_types::Visibility,
    ) {
        if visibility == knot_types::Visibility::Public {
            self.declarations
                .lock()
                .unwrap()
                .insert((owner.clone(), rkey.clone()), did.clone());
        }
        let meta = ManifestMeta {
            visibility: Some(visibility),
            ..ManifestMeta::default()
        };
        self.open_social_record(did, manifest_address(), manifest_body(owner, name, meta));
    }

    pub fn make_public(&self, did: &RepoDid) {
        self.edit_manifest(did, |meta| {
            meta.visibility = Some(knot_types::Visibility::Public)
        });
    }

    pub fn set_policy(&self, did: &RepoDid, policy: ContributionPolicy) {
        self.edit_manifest(did, |meta| meta.contribution_policy = Some(policy));
    }

    pub fn deregister(&self, did: &RepoDid) {
        self.writer.delete_record(did, &manifest_address()).unwrap();
        self.state.index.forget_repo(did);
    }

    pub fn edit_manifest(&self, did: &RepoDid, edit: impl FnOnce(&mut ManifestMeta)) {
        let Resolved::Ready(Some(stored)) = self.state.index.manifest(did) else {
            panic!("{did} has no manifest to edit");
        };
        let mut meta = ManifestMeta {
            spindle: stored.spindle,
            contribution_policy: stored.contribution_policy,
            visibility: Some(stored.visibility),
            ..ManifestMeta::default()
        };
        edit(&mut meta);
        let body = manifest_body(&stored.declaration.owner, &stored.declaration.name, meta);
        self.open_social_record(did, manifest_address(), body);
        self.state.index.refresh_manifest(did);
    }

    pub fn add_member(&self, subject: &AccountDid, added_by: &AccountDid, at: UnixSeconds) {
        self.knot_grant(GrantCollection::Member, subject, Some((added_by, at)));
        self.state.index.refresh_members().unwrap();
    }

    pub fn remove_member(&self, subject: &AccountDid, _at: UnixSeconds) {
        self.knot_grant(GrantCollection::Member, subject, None);
        self.state.index.refresh_members().unwrap();
    }

    // like the knot's ban, it takes them off every repo's collaborators too
    pub fn ban(&self, subject: &AccountDid, at: UnixSeconds) {
        self.knot_grant(GrantCollection::Block, subject, Some((&owner(), at)));
        self.state.index.refresh_blocklist().unwrap();
        for repo in self.state.index.hosted_repos().unwrap() {
            if self.state.index.visibility_of(&repo) == Resolved::Ready(None) {
                continue;
            }
            self.state.index.ensure_collaborators(&repo).unwrap();
            if self.state.index.effective_collaborator(&repo, subject) == Resolved::Ready(true) {
                self.remove_collaborator(&repo, subject, at);
            }
        }
    }

    pub fn add_collaborator(
        &self,
        repo: &RepoDid,
        subject: &AccountDid,
        added_by: &AccountDid,
        at: UnixSeconds,
    ) {
        self.grant_on(
            repo,
            GrantCollection::Collaborator,
            subject,
            Some((added_by, at)),
        );
        self.state.index.refresh_collaborators(repo).unwrap();
    }

    pub fn remove_collaborator(&self, repo: &RepoDid, subject: &AccountDid, _at: UnixSeconds) {
        self.grant_on(repo, GrantCollection::Collaborator, subject, None);
        self.state.index.refresh_collaborators(repo).unwrap();
    }

    fn knot_grant(
        &self,
        collection: GrantCollection,
        subject: &AccountDid,
        granted: Option<(&AccountDid, UnixSeconds)>,
    ) {
        let knot = self.state.knot_repo.clone();
        self.grant_on(&knot, collection, subject, granted);
    }

    fn grant_on(
        &self,
        repo: &RepoDid,
        collection: GrantCollection,
        subject: &AccountDid,
        granted: Option<(&AccountDid, UnixSeconds)>,
    ) {
        let key = knot_record::grant::record_key(subject, collection).unwrap();
        let address = RecordAddress::parse_path(key.as_str()).unwrap();
        let body = match granted {
            Some((editor, at)) => {
                knot_record::grant::record_body(collection, at, Some(editor)).unwrap()
            }
            None => knot_types::RecordBody::tombstone(None),
        };
        self.open_social_record(repo, address, body);
    }

    pub fn publish_meta(&self, rkeys: &[DidRkey], at: UnixSeconds) {
        let did = self.state.knot_repo.clone();
        let rkeys = rkeys
            .iter()
            .map(|rkey| RecordRkey::Subject(rkey.clone()))
            .collect::<Vec<_>>();
        self.publish(&did, &rkeys, at);
    }

    pub fn publish(&self, did: &RepoDid, rkeys: &[RecordRkey], at: UnixSeconds) {
        let records = rkeys
            .iter()
            .map(|rkey| {
                (
                    RecordAddress::new(fixture_collection(), rkey.clone()),
                    fixture_record(at),
                )
            })
            .collect::<Vec<_>>();
        self.seed(did, &records, at);
    }

    pub fn retract(&self, did: &RepoDid, rkey: &RecordRkey) {
        self.seed(
            did,
            &[(
                RecordAddress::new(fixture_collection(), rkey.clone()),
                knot_types::RecordBody::tombstone(None),
            )],
            self.state.now(),
        );
    }

    fn seed(
        &self,
        did: &RepoDid,
        records: &[(RecordAddress, knot_types::RecordBody)],
        at: UnixSeconds,
    ) {
        let signer = self.state.secrets.signer(&self.state.knot_did).unwrap();
        let time = knot_types::Datetime::new(
            chrono::DateTime::from_timestamp(at.get(), 0)
                .unwrap()
                .fixed_offset(),
        );
        let knot = *did == self.state.knot_repo;
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let runtime = tokio::runtime::Runtime::new().unwrap();
                    let _runtime = runtime.enter();
                    let _guard = match knot {
                        true => self.state.cob_locks.meta(),
                        false => self.state.cob_locks.repo(did),
                    };
                    let handle = match knot {
                        true => self.state.repo_indexes.meta(),
                        false => self
                            .state
                            .repo_indexes
                            .of(&knot_acl::ReadGrant::internal(did.clone())),
                    }
                    .unwrap();
                    let mut guard = handle.lock().unwrap();
                    let knot_index::RepoIndex { store, mst, .. } = &mut *guard;
                    let feed = knot_xrpc::feed_of(&self.state, did);
                    let mut emit = feed.emit(did, at);
                    let mut tx = store.begin(mst).unwrap();
                    for (address, body) in records {
                        let address = knot_index::chain_address(address);
                        let prev = tx.cid_after_this_write(&address).unwrap();
                        tx.put_bytes(address, prev, body.as_bytes()).unwrap();
                    }
                    let committed = tx
                        .commit(
                            &did.into(),
                            &knot_record::CommitSigner::new(&signer),
                            |prev| knot_record::chain::Emit::rev(&mut *emit, prev),
                            &time,
                        )
                        .unwrap();
                    knot_xrpc::publish_commit(emit, did, &committed);
                    drop(guard);
                    for (address, body) in records {
                        self.state.index.record_written(did, address, body);
                    }
                })
                .join()
                .unwrap();
        });
    }
}

fn manifest_address() -> RecordAddress {
    RecordAddress::new(
        manifest_collection(),
        RecordRkey::new(MANIFEST_RKEY).unwrap(),
    )
}

fn manifest_body(owner: &OwnerDid, name: &RepoName, meta: ManifestMeta) -> knot_types::RecordBody {
    ManifestRecord::new(
        owner.clone(),
        name.clone(),
        meta,
        UnixSeconds::new(1_000),
        AccountDid::from(owner.clone()),
    )
    .unwrap()
    .body()
    .unwrap()
}

fn actor_key() -> SigningKey {
    SigningKey::from_bytes(&[9u8; 32].into()).unwrap()
}

fn pds_service(pds: Option<&KnotServiceUrl>) -> Vec<serde_json::Value> {
    pds.map(|pds| {
        serde_json::json!({
            "id": "#atproto_pds",
            "type": "AtprotoPersonalDataServer",
            "serviceEndpoint": pds.as_str()
        })
    })
    .into_iter()
    .collect()
}

fn did_doc(
    did: &Did,
    multikey: &ActorId,
    pds: Option<&KnotServiceUrl>,
    knot: Option<&str>,
    extra: &[(String, String)],
) -> serde_json::Value {
    let mut services = pds_service(pds);
    if let Some(knot) = knot {
        services.push(serde_json::json!({"id": "#tangled_knot",
            "type": "TangledKnot", "serviceEndpoint": knot}));
    }
    services.extend(extra.iter().map(|(id, endpoint)| {
        let kind = match id.as_str() {
            "#tangled_spindle" => "TangledSpindle",
            _ => "TangledIndexer",
        };
        serde_json::json!({ "id": id, "type": kind, "serviceEndpoint": endpoint })
    }));
    serde_json::json!({
        "id": did.as_str(),
        "alsoKnownAs": [],
        "verificationMethod": [{
            "id": format!("{}#atproto", did.as_str()),
            "type": "Multikey",
            "controller": did.as_str(),
            "publicKeyMultibase": multikey.as_str()
        }],
        "service": services
    })
}

fn did_doc_at(
    did: &Did,
    pds: Option<&KnotServiceUrl>,
    knot: Option<&str>,
    extra: &[(String, String)],
) -> Bytes {
    let sec1 = actor_key()
        .verifying_key()
        .to_encoded_point(true)
        .as_bytes()
        .to_vec();
    let multikey = ActorId::new(knot_types::crypto::multikey(0xe7, &sec1)).unwrap();
    let doc = did_doc(did, &multikey, pds, knot, extra);
    Bytes::from(serde_json::to_vec(&doc).unwrap())
}

fn default_pds() -> KnotServiceUrl {
    KnotServiceUrl::new("https://pds.oyster.cafe").unwrap()
}

static JTI: AtomicU64 = AtomicU64::new(0);

pub fn service_jwt(method: &Nsid, actor: &AccountDid) -> String {
    service_jwt_for(method, actor, &knot_service_did())
}

pub fn service_jwt_for(method: &Nsid, actor: &AccountDid, audience: &ServiceDid) -> String {
    service_jwt_at(method, actor, audience, UnixSeconds::new(1_000))
}

// the fixed tokens expire a second after the world starts so tests that move the clock need these
pub fn service_jwt_at(
    method: &Nsid,
    actor: &AccountDid,
    audience: &ServiceDid,
    now: UnixSeconds,
) -> String {
    let nonce = JTI.fetch_add(1, Ordering::SeqCst);
    let claims = serde_json::json!({
        "iss": actor.as_str(),
        "aud": audience.as_str(),
        "exp": now.get() + 1,
        "iat": now.get() - 1,
        "jti": format!("nonce-{nonce}"),
        "lxm": method.as_str(),
    });
    service_jwt::sign(&actor_key(), "JWT", &claims)
}

async fn oneshot_json(world: &World, request: Request<Body>) -> (StatusCode, serde_json::Value) {
    let response = world.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    match body.is_empty() {
        true => (status, serde_json::Value::Null),
        false => (status, serde_json::from_slice(&body).unwrap()),
    }
}

pub async fn post_authed(
    world: &World,
    method: &Nsid,
    actor: &AccountDid,
    value: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    post_as(world, method, actor, &knot_service_did(), value).await
}

pub async fn post_as(
    world: &World,
    method: &Nsid,
    actor: &AccountDid,
    audience: &ServiceDid,
    value: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let token = service_jwt_for(method, actor, audience);
    let request = http::Request::builder()
        .method("POST")
        .uri(format!("/xrpc/{}", method.as_str()))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::from(serde_json::to_vec(&value).unwrap()))
        .unwrap();
    oneshot_json(world, request).await
}

pub fn enable_chain(world: &World, did: &RepoDid) {
    world.publish(
        did,
        &[RecordRkey::new("self").unwrap()],
        UnixSeconds::new(1_000),
    );
}

pub fn repo_did_document(world: &World, did: &RepoDid) -> serde_json::Value {
    did_doc(
        &Did::new_owned(did.as_str()).unwrap(),
        &knot_multikey(world),
        Some(&world.state.knot_service_url),
        None,
        &[],
    )
}

pub async fn post_json(
    world: &World,
    path: &str,
    value: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let request = http::Request::builder()
        .method("POST")
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(serde_json::to_vec(&value).unwrap()))
        .unwrap();
    oneshot_json(world, request).await
}

pub fn git_run(cwd: &Path, when: &str, author: (&str, &str), args: &[&str]) -> String {
    let output = knot_fixtures::command_at(cwd, when)
        .args(args)
        .env("GIT_AUTHOR_NAME", author.0)
        .env("GIT_AUTHOR_EMAIL", author.1)
        .env("GIT_COMMITTER_NAME", author.0)
        .env("GIT_COMMITTER_EMAIL", author.1)
        .output()
        .expect("git is available");
    assert!(
        output.status.success(),
        "git {args:?} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

pub fn sh_git_at(cwd: &Path, when: &str, args: &[&str]) -> String {
    git_run(cwd, when, ("nel", "nel@oyster.cafe"), args)
}

pub fn sh_git(cwd: &Path, args: &[&str]) -> String {
    sh_git_at(cwd, "2026-06-01T12:30:00+02:00", args)
}

pub fn commit_file(work: &Path, file: &str, contents: &[u8], message: &str, when: &str) {
    let target = work.join(file);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(target, contents).unwrap();
    sh_git_at(work, when, &["add", "-A"]);
    sh_git_at(work, when, &["commit", "-q", "-m", message]);
}

pub fn seeded(world: &World, name: &RepoName) -> (RepoDid, tempfile::TempDir) {
    let did = RepoDid::new(format!("did:plc:{name}fixture")).unwrap();
    let object_format = world.layout.create(&did).unwrap().object_format();
    world.register(&did, name, &RepoRkey::new(name.as_str()).unwrap());
    let bare = world.layout.repo_path(&did).unwrap();
    let work_dir = tempfile::tempdir().unwrap();
    let work = work_dir.path();
    sh_git(work, &init_args(object_format));
    commit_file(
        work,
        "README.md",
        b"# coral\n\nhello\n",
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    commit_file(
        work,
        "src/main.rs",
        b"fn main() {\n    println!(\"reef\");\n}\n",
        "add main",
        "2026-06-01T12:31:00+02:00",
    );
    commit_file(
        work,
        "logo.png",
        b"\x89PNG\r\n\x1a\n0000binarybytes\x00\x01",
        "add logo",
        "2026-06-01T12:32:00+02:00",
    );
    sh_git(work, &["tag", "lightweight"]);
    sh_git_at(
        work,
        "2026-06-01T12:32:30+02:00",
        &["tag", "-a", "v1.0.0", "-m", "release one"],
    );
    commit_file(
        work,
        "README.md",
        b"# coral\n\nhello reef\n",
        "update readme",
        "2026-06-01T12:33:00+02:00",
    );
    sh_git(
        work,
        &["push", "-q", "--tags", bare.to_str().unwrap(), "main"],
    );
    (did, work_dir)
}

fn init_args(object_format: ObjectFormat) -> Vec<&'static str> {
    match object_format == ObjectFormat::SHA256 {
        true => vec!["init", "-q", "--object-format=sha256", "-b", "main"],
        false => vec!["init", "-q", "-b", "main"],
    }
}

pub fn committed_repo(
    world: &World,
    name: &str,
    visibility: knot_types::Visibility,
) -> (RepoDid, tempfile::TempDir, String) {
    let did = world.fixture_repo(name, visibility);
    let work = tempfile::tempdir().unwrap();
    sh_git(work.path(), &["init", "-q", "-b", "main"]);
    commit_file(
        work.path(),
        "README.md",
        name.as_bytes(),
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    let bare = world.layout.repo_path(&did).unwrap();
    sh_git(work.path(), &["push", "-q", bare.to_str().unwrap(), "main"]);
    sh_git(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    let head = sh_git(work.path(), &["rev-parse", "HEAD"])
        .trim()
        .to_string();
    (did, work, head)
}

pub fn name_spindle(world: &World, repo: &RepoDid, spindle: Option<&AccountDid>) {
    name_spindle_of(world, &owner(), repo, spindle)
}

pub fn name_spindle_of(
    world: &World,
    owner: &AccountDid,
    repo: &RepoDid,
    spindle: Option<&AccountDid>,
) {
    let Resolved::Ready(Some(stored)) = world.state.index.manifest(repo) else {
        panic!("{repo} has no manifest to name a spindle in");
    };
    assert_eq!(AccountDid::from(stored.declaration.owner), *owner);
    world.edit_manifest(repo, |meta| {
        meta.spindle = spindle.map(|did| ServiceDid::new(did.as_str()).unwrap());
    });
}

pub fn empty_repo(world: &World, name: &RepoName) -> (RepoDid, String, tempfile::TempDir) {
    let did = RepoDid::new(format!("did:plc:{name}fixture")).unwrap();
    let object_format = world.layout.create(&did).unwrap().object_format();
    world.register(&did, name, &RepoRkey::new(name.as_str()).unwrap());
    let bare = world
        .layout
        .repo_path(&did)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let work_dir = tempfile::tempdir().unwrap();
    sh_git(work_dir.path(), &init_args(object_format));
    (did, bare, work_dir)
}

pub fn staged_source() -> (tempfile::TempDir, String) {
    let work_dir = tempfile::tempdir().unwrap();
    let work = work_dir.path();
    sh_git(work, &init_args(ObjectFormat::SHA1));
    commit_file(
        work,
        "README.md",
        b"# boltfulboy\n\nhello\n",
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    commit_file(
        work,
        "src/main.rs",
        b"fn main() {\n    println!(\"reef\");\n}\n",
        "add main",
        "2026-06-01T12:31:00+02:00",
    );
    sh_git_at(
        work,
        "2026-06-01T12:32:30+02:00",
        &["tag", "-a", "v1.0.0", "-m", "release one"],
    );
    let tip = sh_git(work, &["rev-parse", "HEAD"]);
    (work_dir, tip)
}

fn shell_bytes(seed: u8) -> Vec<u8> {
    let stream = std::iter::successors(Some(seed as u32), |state| {
        Some(state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223))
    })
    .map(|state| (state >> 16) as u8);
    std::iter::once(0).chain(stream).take(4096).collect()
}

fn at(clock: &str) -> String {
    format!("2026-06-01T{clock}+02:00")
}

pub fn seeded_feature_branch(world: &World, name: &RepoName) -> (RepoDid, Oid, Oid) {
    let (did, bare, work_dir) = empty_repo(world, name);
    let work = work_dir.path();
    let commits = |list: Vec<(&str, Vec<u8>, &str, &str)>| {
        list.into_iter().for_each(|(file, bytes, message, minute)| {
            commit_file(work, file, &bytes, message, &at(minute))
        });
    };
    commits(vec![
        ("reef.txt", b"one\ntwo\n".into(), "base", "12:30:00"),
        ("shell.bin", shell_bytes(0), "add shell", "12:30:10"),
        ("anchor.bin", shell_bytes(211), "add anchor", "12:30:20"),
        ("hull.bin", shell_bytes(159), "add hull", "12:30:30"),
    ]);
    sh_git(work, &["checkout", "-q", "-b", "feature"]);
    std::fs::set_permissions(
        work.join("hull.bin"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    sh_git_at(work, &at("12:30:40"), &["add", "-A"]);
    sh_git_at(
        work,
        &at("12:30:40"),
        &["commit", "-q", "-m", "make hull runnable"],
    );
    commits(vec![
        (
            "reef.txt",
            b"one\nTWO\n".into(),
            "capitalize two\n\nbecause waves",
            "12:31:00",
        ),
        ("kelp.txt", b"frond\n".into(), "add kelp", "12:31:10"),
        ("shell.bin", shell_bytes(97), "reshape shell", "12:31:20"),
        ("pearl.bin", vec![0, 255, 12, 0, 9], "add pearl", "12:31:30"),
        (
            "deep water.bin",
            shell_bytes(43),
            "add deep water",
            "12:31:40",
        ),
    ]);
    std::fs::remove_file(work.join("anchor.bin")).unwrap();
    sh_git_at(work, &at("12:32:00"), &["add", "-A"]);
    sh_git_at(
        work,
        &at("12:32:00"),
        &["commit", "-q", "-m", "drop anchor"],
    );
    sh_git(work, &["push", "-q", &bare, "main", "feature"]);
    let tip = |name: &str| Oid::from_hex(&sh_git(work, &["rev-parse", name])).unwrap();
    (did, tip("main"), tip("feature"))
}

pub async fn oneshot(router: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, Bytes) {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, headers, body)
}

pub async fn get_with_headers(
    world: &World,
    path_and_query: &str,
    headers: HeaderMap,
) -> (StatusCode, HeaderMap, Bytes) {
    let mut request = http::Request::builder()
        .method("GET")
        .uri(path_and_query)
        .body(Body::empty())
        .unwrap();
    request.headers_mut().extend(headers);
    oneshot(&world.router, request).await
}

pub fn request(
    method: &str,
    uri: &str,
    auth: Option<&str>,
    content_type: Option<&str>,
    body: impl Into<Body>,
) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(auth) = auth {
        builder = builder.header(header::AUTHORIZATION, auth);
    }
    if let Some(content_type) = content_type {
        builder = builder.header(header::CONTENT_TYPE, content_type);
    }
    builder.body(body.into()).unwrap()
}

pub type Answer = (StatusCode, Vec<(String, String)>, String);

pub const NO_DATE: &[&str] = &["date"];
pub const NO_DATE_OR_LENGTH: &[&str] = &["date", "content-length"];

// swaps blank out what mentions the repo, which lets a hidden repo's answer be compared
// with a missing one
pub fn answer_of(
    status: StatusCode,
    headers: &HeaderMap,
    body: &[u8],
    swaps: &[(&str, &str)],
    skip: &[&str],
) -> Answer {
    let scrub = |text: &str| {
        swaps
            .iter()
            .fold(text.to_string(), |text, (from, to)| text.replace(from, to))
    };
    let mut headers: Vec<(String, String)> = headers
        .iter()
        .filter(|(name, _)| !skip.contains(&name.as_str()))
        .map(|(name, value)| {
            let value = String::from_utf8_lossy(value.as_bytes());
            (name.to_string(), scrub(&value))
        })
        .collect();
    headers.sort();
    let body = String::from_utf8(body.to_vec()).unwrap_or_else(|_| format!("<binary {body:02x?}>"));
    (status, headers, scrub(&body))
}

pub async fn answer_from(
    router: &Router,
    request: Request<Body>,
    swaps: &[(&str, &str)],
    skip: &[&str],
) -> Answer {
    let (status, headers, body) = oneshot(router, request).await;
    answer_of(status, &headers, &body, swaps, skip)
}

pub async fn get_answer(
    world: &World,
    path_and_query: &str,
    headers: HeaderMap,
    did: &RepoDid,
    skip: &[&str],
) -> Answer {
    let (status, headers, body) = get_with_headers(world, path_and_query, headers).await;
    answer_of(status, &headers, &body, &[(did.as_str(), "<repo>")], skip)
}

// the answer for the hidden repo has to be the one a missing repo gets, and it is handed back for further checks
pub async fn asked_as_missing<T: PartialEq + std::fmt::Debug>(
    hidden: &RepoDid,
    ask: impl AsyncFn(&RepoDid) -> T,
    what: &str,
) -> T {
    let private = ask(hidden).await;
    let missing = ask(&ghost()).await;
    assert_eq!(private, missing, "{what} vs a missing repo");
    private
}

pub async fn get(world: &World, path_and_query: &str) -> (StatusCode, HeaderMap, Bytes) {
    get_with_headers(world, path_and_query, HeaderMap::new()).await
}

pub async fn post_raw(
    world: &World,
    path: &str,
    headers: HeaderMap,
    body: serde_json::Value,
) -> (StatusCode, Bytes) {
    let mut request = http::Request::builder()
        .method("POST")
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap();
    request.headers_mut().extend(headers);
    let response = world.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    (
        status,
        to_bytes(response.into_body(), usize::MAX).await.unwrap(),
    )
}

pub fn basic_auth(user: &str, secret: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let encoded = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{secret}"));
    headers.insert(
        header::AUTHORIZATION,
        format!("Basic {encoded}").parse().unwrap(),
    );
    headers
}

pub async fn get_json(world: &World, path_and_query: &str) -> serde_json::Value {
    let (status, _, body) = get(world, path_and_query).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "GET {path_and_query} failed: {}",
        String::from_utf8_lossy(&body)
    );
    serde_json::from_slice(&body).unwrap()
}

pub async fn get_error(world: &World, path_and_query: &str) -> (StatusCode, String) {
    let (status, _, body) = get(world, path_and_query).await;
    assert!(!status.is_success(), "GET {path_and_query} unexpectedly ok");
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    (status, value["error"].as_str().unwrap().to_string())
}

pub fn ref_list(value: &serde_json::Value, key: &str) -> Vec<String> {
    value[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["ref"].as_str().unwrap().to_string())
        .collect()
}

pub fn repo_dids(value: &serde_json::Value) -> Vec<String> {
    value["repos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["did"].as_str().unwrap().to_string())
        .collect()
}

pub async fn archive_full(world: &World, did: &RepoDid, prefix: &str) -> (String, String, Bytes) {
    let (status, headers, body) = get(
        world,
        &format!("/xrpc/org.tangled.git.getArchive?repo={did}&ref=main&prefix={prefix}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let etag = headers
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let last_modified = headers
        .get(header::LAST_MODIFIED)
        .expect("the archive includes the commit's time for date revalidation")
        .to_str()
        .unwrap()
        .to_string();
    (etag, last_modified, body)
}

fn immutable_target<'a>(headers: &'a HeaderMap, origin: &KnotServiceUrl) -> &'a str {
    headers[header::LINK]
        .to_str()
        .unwrap()
        .trim_start_matches('<')
        .split('>')
        .next()
        .unwrap()
        .strip_prefix(origin.as_str())
        .expect("the immutable link points at this knot")
}

pub async fn assert_immutable_round_trip(
    world: &World,
    headers: &HeaderMap,
    full: &Bytes,
    etag: &str,
) {
    let immutable = immutable_target(headers, &world.state.knot_service_url);

    let (status, immutable_headers, immutable_body) = get(world, immutable).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        &immutable_body, full,
        "following the immutable link regenerates the very bytes it was attached to"
    );
    assert_eq!(
        immutable_headers[header::ETAG],
        etag,
        "the immutable link shares the etag of the response that advertised it"
    );
    assert_eq!(
        immutable_target(&immutable_headers, &world.state.knot_service_url),
        immutable,
        "the immutable response advertises the same link, so one commit has one archive URL"
    );
    assert_eq!(
        immutable_headers[header::CONTENT_DISPOSITION],
        headers[header::CONTENT_DISPOSITION],
        "the prefix in the URL shapes the filename on both responses"
    );

    let mut conditional = HeaderMap::new();
    conditional.insert(header::IF_NONE_MATCH, etag.parse().unwrap());
    let (status, revalidated, body) = get_with_headers(world, immutable, conditional).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(
        immutable_target(&revalidated, &world.state.knot_service_url),
        immutable,
        "the 304 advertises the immutable link too, because a proxy that only revalidates never sees the 200"
    );
}

pub async fn assert_warming(world: &World, path: &str, expected_error: Option<&str>) {
    let (status, error) = get_error(world, path).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "path {path}");
    if let Some(expected) = expected_error {
        assert_eq!(error, expected, "path {path}");
    }
}

pub async fn assert_post_rejected(
    world: &World,
    method: &Nsid,
    actor: &AccountDid,
    value: serde_json::Value,
) {
    let (status, body) = post_authed(world, method, actor, value).await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "{}: {body}",
        method.as_str()
    );
    assert_eq!(body["error"], "InvalidRequest", "{}", method.as_str());
}
