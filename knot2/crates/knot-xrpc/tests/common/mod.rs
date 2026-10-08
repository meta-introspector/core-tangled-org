#![allow(dead_code)]

pub async fn serve(world: &World) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = world.router.clone();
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

async fn serve_router(router: axum::Router) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router.into_make_service()).await.unwrap();
    });
    addr
}

fn knot_multikey(world: &World) -> String {
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    let sec1 = knot_runtime::Signer::public_key(&signer).as_bytes().to_vec();
    knot_types::crypto::multikey(0xe7, &sec1)
}

pub async fn serve_local_plc(world: &World) -> std::net::SocketAddr {
    let multikey = knot_multikey(world);
    let endpoint = world.state.knot_service_url.as_str().to_string();
    serve_router(
        axum::Router::new().route(
            "/{did}",
            axum::routing::get(
                move |axum::extract::Path(did): axum::extract::Path<String>| {
                    let multikey = multikey.clone();
                    let endpoint = endpoint.clone();
                    async move {
                        let doc = did_doc(&did, &multikey, &endpoint);
                        let mut headers = axum::http::HeaderMap::new();
                        headers.insert(
                            axum::http::header::CONTENT_TYPE,
                            axum::http::HeaderValue::from_static("application/did+json"),
                        );
                        (headers, axum::Json(doc))
                    }
                },
            ),
        ),
    )
    .await
}

pub async fn serve_bob_pds(
    bob_did: &str,
    attestation_rkey: &str,
    subject_uri: &str,
    subject_cid: &str,
) -> std::net::SocketAddr {
    let collection = "org.tangled.graph.attestation";
    let uri = format!("at://{bob_did}/{collection}/{attestation_rkey}");
    let cid = subject_cid.to_string();
    let value = serde_json::json!({
        "$type": collection,
        "createdAt": "2026-09-11T00:00:00Z",
        "subject": { "uri": subject_uri, "cid": subject_cid }
    });
    serve_router(
        axum::Router::new().route(
            "/xrpc/com.atproto.repo.getRecord",
            axum::routing::get(move || {
                let uri = uri.clone();
                let cid = cid.clone();
                let value = value.clone();
                async move {
                    axum::Json(serde_json::json!({
                        "uri": uri,
                        "cid": cid,
                        "value": value,
                    }))
                }
            }),
        ),
    )
    .await
}

pub async fn serve_pushes(world: &World) -> std::net::SocketAddr {
    let resolver: Arc<dyn knot_pack::RepoResolver> = {
        let index = Arc::clone(&world.state.index);
        Arc::new(move |target: &knot_pack::RepoTarget| match target {
            knot_pack::RepoTarget::Did(did) => {
                knot_pack::RepoLookup::from_resolved(index.owner_of(did), |_| did.clone())
            }
            knot_pack::RepoTarget::OwnerPath(owner, path) => knot_pack::RepoLookup::from_resolved(
                index.resolve_clone_path(owner, path),
                |found| found,
            ),
        })
    };
    let (_, advertisement) = knot_pack::edge_routes(knot_pack::EdgeConfig {
        receive: Some(knot_xrpc::receive_advertiser(Arc::clone(&world.state))),
        ..knot_pack::EdgeConfig::serving(
            world.layout.clone(),
            resolver,
            Arc::new(knot_runtime::SystemClock),
        )
    });
    let router = advertisement.into_router().merge(world.router.clone());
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

pub async fn http_push(
    work: &Path,
    addr: std::net::SocketAddr,
    did: &knot_types::RepoDid,
    actor: &str,
    refspecs: &[&str],
) -> (bool, String) {
    let header = format!(
        "http.extraHeader=Authorization: Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!(
            "x-tangled-token:{}",
            service_jwt("sh.tangled.repo.push", actor)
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
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::{HeaderMap, Request, StatusCode, header};
use k256::ecdsa::signature::Signer;
use k256::ecdsa::{Signature, SigningKey};
use tower::ServiceExt;

use knot_atproto::Atproto;
use knot_cob::{ChangePayload, CobHome, CobStore, Evaluate};
use knot_cobs::{
    BlocklistChange, BlocklistCob, CollaboratorsChange, CollaboratorsCob, Grant, MembersChange,
    MembersCob, Registration, RegistryChange, Removal, RepoRegistryCob, register_repo,
};
use knot_git::{Layout, Repo};
use knot_index::Index;
use knot_runtime::{
    FakeHttp, HttpRequest, HttpResponse, ManualClock, NetworkError, OsEntropy, UnixMicros,
};
use knot_secrets::{MasterKey, SealedStore};
use knot_types::{
    AccountDid, AuthorName, Email, KnotHostname, KnotId, ObjectFormat, Oid, OwnerDid, RecordRkey,
    RepoDid, RepoName, RepoRkey, UnixSeconds,
};
use knot_xrpc::{
    ArchiveLimit, Budgets, ByteLimits, CobLocks, GlobalQuota, LimitConfig, PerActorQuota,
    PreAuthLimiter, Reservations, ResponseLimit, XrpcState,
};

pub const KNOT_HOST: &str = "knot.nel.pet";
pub const FIXTURE_COLLECTION: &str = "sh.tangled.test.record";
pub const TICKET_COLLECTION: &str = "org.tangled.track.ticket";
pub const PATCH_COLLECTION: &str = "org.tangled.review.patch";

pub fn fixture_collection() -> knot_types::RecordCollection {
    knot_types::RecordCollection::new(FIXTURE_COLLECTION).unwrap()
}

pub fn blob_cid_of(value: &serde_json::Value) -> knot_types::BlobCid {
    let sent = value.as_str().expect("a blob CID is a string");
    knot_types::BlobCid::new(cid::Cid::try_from(sent).expect("the CID parses"))
        .expect("the CID is raw sha2-256")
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
) -> (RecordRkey, String) {
    let (status, written) = post_as(
        world,
        "/xrpc/com.atproto.repo.createRecord",
        OWNER,
        repo.as_str(),
        serde_json::json!({
            "repo": repo.as_str(),
            "collection": TICKET_COLLECTION,
            "record": {
                "$type": TICKET_COLLECTION,
                "repo": repo.as_str(),
                "title": title,
                "body": body,
                "state": "open",
                "createdAt": "2026-09-11T00:00:00Z"
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{written}");
    (
        rkey_of(&written),
        written["cid"].as_str().unwrap().to_owned(),
    )
}

pub async fn create_patch(
    world: &World,
    repo: &RepoDid,
    ticket: &RecordRkey,
    base: &Oid,
    head: &Oid,
) -> (RecordRkey, String) {
    let (status, written) = post_as(
        world,
        "/xrpc/com.atproto.repo.createRecord",
        OWNER,
        repo.as_str(),
        serde_json::json!({
            "repo": repo.as_str(),
            "collection": PATCH_COLLECTION,
            "record": {
                "$type": PATCH_COLLECTION,
                "ticket": ticket,
                "base": { "oid": base.to_hex() },
                "head": { "oid": head.to_hex() },
                "createdAt": "2026-09-11T00:00:00Z"
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{written}");
    (
        rkey_of(&written),
        written["cid"].as_str().unwrap().to_owned(),
    )
}

#[derive(serde::Serialize)]
struct FixtureRecord {
    #[serde(rename = "$type")]
    record_type: &'static str,
    #[serde(rename = "createdAt")]
    created_at: String,
    #[serde(rename = "x-tngl-editor")]
    editor: &'static str,
}

pub fn fixture_record(created_at: i64) -> knot_types::RecordBody {
    knot_types::RecordBody::new(
        serde_ipld_dagcbor::to_vec(&FixtureRecord {
            record_type: FIXTURE_COLLECTION,
            created_at: chrono::DateTime::from_timestamp(created_at, 0)
                .unwrap()
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            editor: OWNER,
        })
        .unwrap(),
    )
    .unwrap()
}
pub const OWNER: &str = "did:web:olaren.dev";

pub type Responder = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, NetworkError> + Send + Sync>;

pub struct World {
    _dir: tempfile::TempDir,
    // keeps the import runner's shutdown sender alive for as long as the world is
    _shutdown: tokio::sync::watch::Sender<bool>,
    pub layout: Layout,
    pub lfs_dir: std::path::PathBuf,
    pub router: Router,
    pub state: Arc<XrpcState<FakeHttp<Responder>, ManualClock>>,
    plc_pds: Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>,
}

impl World {
    pub fn publish_plc_pds(&self, did: &str, pds: &str) {
        self.plc_pds
            .lock()
            .unwrap()
            .insert(did.to_string(), pds.to_string());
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

    pub fn administered() -> Self {
        Self::assemble(
            true,
            ByteLimits::default(),
            ObjectFormat::SHA1,
            LimitConfig::default(),
            BTreeSet::from([AccountDid::new(OWNER).unwrap()]),
            true,
            knot_types::ContributionPolicy::Anyone,
        )
    }

    pub fn under(policy: knot_types::ContributionPolicy) -> Self {
        Self::assemble(
            true,
            ByteLimits::default(),
            ObjectFormat::SHA1,
            LimitConfig::default(),
            BTreeSet::new(),
            true,
            policy,
        )
    }

    fn build(rebuilt: bool, byte_limits: ByteLimits, object_format: ObjectFormat) -> Self {
        Self::build_with_limits(rebuilt, byte_limits, object_format, LimitConfig::default())
    }

    pub fn lfs_less() -> Self {
        Self::assemble(
            true,
            ByteLimits::default(),
            ObjectFormat::SHA1,
            LimitConfig::default(),
            BTreeSet::new(),
            false,
            knot_types::ContributionPolicy::Anyone,
        )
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
            BTreeSet::new(),
            true,
            knot_types::ContributionPolicy::Anyone,
        )
    }

    fn assemble(
        rebuilt: bool,
        byte_limits: ByteLimits,
        object_format: ObjectFormat,
        limits: LimitConfig,
        admins: BTreeSet<AccountDid>,
        lfs_enabled: bool,
        policy: knot_types::ContributionPolicy,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let scan_path = dir.path().join("repos");
        std::fs::create_dir_all(&scan_path).unwrap();
        let knot = KnotId::new(format!("did:web:{KNOT_HOST}")).unwrap();
        let layout = Layout::new(&scan_path)
            .with_object_format(object_format)
            .reserving_meta(&knot)
            .unwrap();
        layout.bootstrap_meta(&knot).unwrap();
        let meta_path = layout.meta_path(&knot).unwrap();
        let index = Arc::new(Index::new(meta_path.clone(), layout.clone()));
        if rebuilt {
            index.rebuild().unwrap();
        }

        let plc_pds = Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        let pds_of = Arc::clone(&plc_pds);
        let responder: Responder = Box::new(move |request| {
            let host = request.url.host_str().unwrap_or_default();
            let did = match host {
                "plc.directory" => request.url.path().trim_start_matches('/').to_string(),
                host if request.url.path().ends_with("/.well-known/did.json") => {
                    format!("did:web:{host}")
                }
                _ => String::new(),
            };
            let body = match did.starts_with("did:") {
                true => did_doc_at(
                    &did,
                    pds_of
                        .lock()
                        .unwrap()
                        .get(&did)
                        .map_or("https://pds.oyster.cafe", String::as_str),
                ),
                false => Bytes::new(),
            };
            Ok(HttpResponse {
                status: StatusCode::OK,
                headers: http::HeaderMap::new(),
                body,
            })
        });
        let atproto = Arc::new(Atproto::new(
            FakeHttp::new(responder),
            ManualClock::new(UnixMicros::new(1_000_000_000)),
            knot.clone(),
            knot_atproto::PlcDirectory::new(url::Url::parse("https://plc.directory/").unwrap())
                .unwrap(),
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
        let lfs = lfs_enabled.then(|| {
            std::fs::create_dir_all(&lfs_store).unwrap();
            knot_xrpc::LfsWeb::new(
                knot_lfs::LfsHandle::open(
                    knot_lfs::LfsStorePath::new(&lfs_store),
                    knot_lfs::LfsSize::new(64 * 1024 * 1024),
                    knot_lfs::FreeSpaceFloor::new(0),
                )
                .unwrap(),
                8,
            )
        });

        let (imports, import_jobs) = knot_xrpc::imports::ImportQueue::channel();
        let shutdown = tokio::sync::watch::channel(false);
        let state = Arc::new(XrpcState {
            imports,
            layout: layout.clone(),
            index,
            atproto,
            secrets,
            entropy: Arc::new(OsEntropy),
            invite_codes: Default::default(),
            ci_logs: None,
            admins,
            admission: knot_types::AdmissionPolicy::Closed,
            contribution_policy: policy,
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
            proxy_trust: knot_types::ProxyTrust::default(),
            committer: knot_xrpc::Committer {
                name: AuthorName::new("Tangled"),
                email: Email::new("noreply@tangled.sh"),
            },
            byte_limits,
            budgets: Budgets::default(),
            git_http: Arc::new(FakeHttp::new(|_request: &HttpRequest| {
                Err(NetworkError::Connect(
                    "no git upstream is served in this test".to_string(),
                ))
            })),
            pack_limits: knot_pack::PackLimits::default(),
            service_owner: AccountDid::new(OWNER).unwrap(),
            subscriber_gate: Arc::new(knot_events::SubscriberGate::new(
                knot_events::GlobalSubscriberLimit::new(16),
                knot_events::PerPeerSubscriberLimit::new(4),
            )),
            maintenance: knot_maintenance::MaintenanceHandle::disabled(),
            appview: knot_types::AppviewEndpoint::new("https://tangled.test").unwrap(),
            slots: knot_resource::Slots::testing(8),
            lfs,
            blobs: Default::default(),
            catalog: Arc::new(knot_messages::Catalog::defaults()),
            firehose: Arc::new(knot_events::EventLog::new(
                ManualClock::new(UnixMicros::new(1_000_000_000)),
                knot_events::ReplayBounds::new(
                    knot_events::ReplayEvents::new(8).unwrap(),
                    knot_events::ReplayBytes::new(16 << 20).unwrap(),
                ),
            )),
            rkeys: Default::default(),
        });
        // the runner lives like it does in the server, so wakes from tests are processed
        tokio::spawn(knot_xrpc::imports::run(
            Arc::clone(&state),
            import_jobs,
            shutdown.1,
        ));
        let did_document = knot_atproto::knot_did_document(
            &state.knot_did,
            &knot_runtime::Signer::public_key(&state.secrets.signer(&state.knot_did).unwrap()),
            &state.knot_service_url,
        );
        let router = knot_xrpc::router(Arc::clone(&state)).route(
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
            router,
            state,
            plc_pds,
        }
    }

    pub fn register(&self, did: &RepoDid, rkey: &str) {
        let meta = Repo::open(&self.state.meta_path).unwrap();
        let store = CobStore::new(&meta);
        let home = CobHome::from(&self.state.knot_did);
        let signer = self.state.secrets.signer(&self.state.knot_did).unwrap();
        let registration = Registration {
            owner: OwnerDid::new(OWNER).unwrap(),
            rkey: RepoRkey::new(rkey).unwrap(),
            name: RepoName::new(rkey).unwrap(),
            repo: did.clone(),
            created_at: UnixSeconds::new(1_000),
            policy: self.state.contribution_policy,
        };
        match store.list::<RepoRegistryCob>().unwrap().as_slice() {
            [] => {
                store
                    .create(
                        &home,
                        &RegistryChange::Register(registration),
                        &signer,
                        UnixSeconds::new(1_000),
                    )
                    .unwrap();
            }
            [object] => {
                register_repo(
                    &store,
                    &home,
                    *object,
                    registration,
                    &signer,
                    UnixSeconds::new(1_000),
                )
                .unwrap();
            }
            many => panic!("{} registry objects", many.len()),
        }
        self.state.index.refresh_registry().unwrap();
    }

    pub fn add_member(&self, subject: &str, added_by: &str, at: i64) {
        self.member(MembersChange::Add(grant(subject, added_by, at)), at);
    }

    pub fn remove_member(&self, subject: &str, at: i64) {
        let subject = AccountDid::new(subject).unwrap();
        self.member(MembersChange::Remove(Removal { subject }), at);
    }

    pub fn ban(&self, subject: &str, at: i64) {
        self.on_meta::<BlocklistCob>(BlocklistChange::Add(grant(subject, OWNER, at)), at);
        self.state.index.refresh_blocklist().unwrap();
    }

    pub fn add_collaborator(&self, repo: &RepoDid, subject: &str, added_by: &str, at: i64) {
        let change = CollaboratorsChange::Add(grant(subject, added_by, at));
        self.collaborator(repo, change, at);
    }

    pub fn remove_collaborator(&self, repo: &RepoDid, subject: &AccountDid, at: i64) {
        self.collaborator(
            repo,
            CollaboratorsChange::Remove(Removal {
                subject: subject.clone(),
            }),
            at,
        );
    }

    fn member(&self, change: MembersChange, at: i64) {
        self.on_meta::<MembersCob>(change, at);
        self.state.index.refresh_members().unwrap();
    }

    fn collaborator(&self, repo: &RepoDid, change: CollaboratorsChange, at: i64) {
        self.append::<CollaboratorsCob>(
            self.layout.open(repo).unwrap(),
            CobHome::from(repo),
            change,
            at,
        );
        self.state.index.refresh_collaborators(repo).unwrap();
    }

    pub fn publish_meta(&self, rkeys: &[&str], at: i64) {
        let did = RepoDid::new(self.state.knot_did.as_str()).unwrap();
        let path = self.state.meta_path.clone();
        self.publish(&did, &path, rkeys, at);
    }

    pub fn publish(&self, did: &RepoDid, path: &Path, rkeys: &[&str], at: i64) {
        let now = UnixSeconds::new(at);
        let records: std::collections::BTreeMap<knot_types::MstKey, knot_types::RecordBody> = rkeys
            .iter()
            .map(|rkey| {
                (
                    knot_types::MstKey::new(format!("{FIXTURE_COLLECTION}/{rkey}")).unwrap(),
                    fixture_record(at),
                )
            })
            .collect();
        let path = path.to_path_buf();
        std::thread::scope(|scope| {
            scope
                .spawn(move || {
                    let git = Repo::open(&path).unwrap();
                    let signer = self.state.secrets.signer(&self.state.knot_did).unwrap();
                    let mut emit = knot_xrpc::FirehoseEmit::new(&self.state.firehose, did, now);
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap();
                    match knot_record::chain::tip(&git).unwrap() {
                        None => runtime
                            .block_on(knot_record::chain::materialize(
                                &git, did, &records, &signer, &mut emit, now,
                            ))
                            .unwrap(),
                        Some(_) => runtime
                            .block_on(knot_record::chain::sync(
                                &git,
                                did,
                                std::slice::from_ref(&fixture_collection()),
                                &knot_record::chain::in_tree(records),
                                &signer,
                                &mut emit,
                                now,
                            ))
                            .unwrap(),
                    };
                    emit.finish().unwrap();
                })
                .join()
                .unwrap();
        });
    }

    fn on_meta<E: Evaluate>(&self, change: E::Change, at: i64)
    where
        E::Change: knot_cob::KnotAuthored,
    {
        let meta = Repo::open(&self.state.meta_path).unwrap();
        self.append::<E>(meta, CobHome::from(&self.state.knot_did), change, at);
    }

    fn append<E: Evaluate>(&self, git: Repo, home: CobHome, change: E::Change, at: i64)
    where
        E::Change: knot_cob::KnotAuthored,
    {
        let store = CobStore::new(&git);
        let signer = self.state.secrets.signer(&self.state.knot_did).unwrap();
        let kind = <E::Change as ChangePayload>::TYPE;
        let at = UnixSeconds::new(at);
        match store.list::<E>().unwrap().as_slice() {
            [] => _ = store.create(&home, &change, &signer, at).unwrap(),
            [object] => _ = store.update(&home, *object, &change, &signer, at).unwrap(),
            many => panic!("{} {kind} objects", many.len()),
        }
    }
}

fn grant(subject: &str, added_by: &str, at: i64) -> Grant {
    Grant {
        subject: AccountDid::new(subject).unwrap(),
        added_by: AccountDid::new(added_by).unwrap(),
        created_at: UnixSeconds::new(at),
    }
}

fn actor_key() -> SigningKey {
    SigningKey::from_bytes(&[9u8; 32].into()).unwrap()
}

fn did_doc(did: &str, multikey: &str, endpoint: &str) -> serde_json::Value {
    serde_json::json!({
        "id": did,
        "alsoKnownAs": [],
        "verificationMethod": [{
            "id": format!("{did}#atproto"),
            "type": "Multikey",
            "controller": did,
            "publicKeyMultibase": multikey
        }],
        "service": [{
            "id": "#atproto_pds",
            "type": "AtprotoPersonalDataServer",
            "serviceEndpoint": endpoint
        }]
    })
}

fn did_doc_at(did: &str, endpoint: &str) -> Bytes {
    let sec1 = actor_key()
        .verifying_key()
        .to_encoded_point(true)
        .as_bytes()
        .to_vec();
    let multikey = knot_types::crypto::multikey(0xe7, &sec1);
    let doc = did_doc(did, &multikey, endpoint);
    Bytes::from(serde_json::to_vec(&doc).unwrap())
}

static JTI: AtomicU64 = AtomicU64::new(0);

pub fn service_jwt(nsid: &str, actor: &str) -> String {
    service_jwt_for(nsid, actor, &format!("did:web:{KNOT_HOST}"))
}

pub fn service_jwt_for(nsid: &str, actor: &str, audience: &str) -> String {
    let nonce = JTI.fetch_add(1, Ordering::SeqCst);
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256K","typ":"JWT"}"#);
    let claims = serde_json::json!({
        "iss": actor,
        "aud": audience,
        "exp": 1_001,
        "iat": 999,
        "jti": format!("nonce-{nonce}"),
        "lxm": nsid,
    });
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap());
    let signing_input = format!("{header}.{payload}");
    let signature: Signature = actor_key().sign(signing_input.as_bytes());
    format!(
        "{signing_input}.{}",
        URL_SAFE_NO_PAD.encode(signature.to_bytes())
    )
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
    path: &str,
    actor: &str,
    value: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    post_as(world, path, actor, &format!("did:web:{KNOT_HOST}"), value).await
}

pub async fn post_as(
    world: &World,
    path: &str,
    actor: &str,
    audience: &str,
    value: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let nsid = path
        .strip_prefix("/xrpc/")
        .expect("post_authed path names an xrpc method");
    let token = service_jwt_for(nsid, actor, audience);
    let request = http::Request::builder()
        .method("POST")
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::from(serde_json::to_vec(&value).unwrap()))
        .unwrap();
    oneshot_json(world, request).await
}

pub fn enable_chain(world: &World, did: &RepoDid) {
    let now = UnixSeconds::new(1_000);
    let git = Repo::open(world.layout.repo_path(did).unwrap()).unwrap();
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    let mut emit = knot_xrpc::FirehoseEmit::new(&world.state.firehose, did, now);
    let chain = knot_record::chain::initialize(&git, did, &signer, &mut emit, now);
    futures::executor::block_on(chain).unwrap();
    emit.finish().unwrap();
}

pub fn repo_did_document(world: &World, did: &RepoDid) -> serde_json::Value {
    did_doc(
        did.as_str(),
        &knot_multikey(world),
        world.state.knot_service_url.as_str(),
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

pub fn seeded(world: &World, rkey: &str) -> (RepoDid, tempfile::TempDir) {
    let did = RepoDid::new(format!("did:plc:{rkey}fixture")).unwrap();
    let object_format = world.layout.create(&did).unwrap().object_format();
    world.register(&did, rkey);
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

pub fn empty_repo(world: &World, rkey: &str) -> (RepoDid, String, tempfile::TempDir) {
    let did = RepoDid::new(format!("did:plc:{rkey}fixture")).unwrap();
    let object_format = world.layout.create(&did).unwrap().object_format();
    world.register(&did, rkey);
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

pub fn seeded_feature_branch(world: &World, rkey: &str) -> (RepoDid, Oid, Oid) {
    let (did, bare, work_dir) = empty_repo(world, rkey);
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
    let response = world.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let response_headers = response.headers().clone();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, response_headers, body)
}

pub async fn get(world: &World, path_and_query: &str) -> (StatusCode, HeaderMap, Bytes) {
    get_with_headers(world, path_and_query, HeaderMap::new()).await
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

pub fn ref_names(value: &serde_json::Value, key: &str) -> Vec<String> {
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
        .map(|entry| entry["repo"].as_str().unwrap().to_string())
        .collect()
}

pub fn column<'p>(page: &'p serde_json::Value, field: &str) -> Vec<&'p str> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item[field].as_str().unwrap())
        .collect()
}

pub async fn archive_full(world: &World, did: &RepoDid) -> (String, String, Bytes) {
    let (status, headers, body) = get(
        world,
        &format!("/xrpc/sh.tangled.repo.archive?repo={did}&ref=main"),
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
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    (etag, last_modified, body)
}

fn immutable_target(headers: &HeaderMap) -> &str {
    headers[header::LINK]
        .to_str()
        .unwrap()
        .trim_start_matches('<')
        .split('>')
        .next()
        .unwrap()
        .strip_prefix(&format!("https://{KNOT_HOST}"))
        .expect("the immutable link points at this knot")
}

pub async fn assert_immutable_round_trip(
    world: &World,
    headers: &HeaderMap,
    full: &Bytes,
    etag: &str,
) {
    let immutable = immutable_target(headers);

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
        immutable_target(&immutable_headers),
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
        immutable_target(&revalidated),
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
    path: &str,
    actor: &str,
    value: serde_json::Value,
) {
    let (status, body) = post_authed(world, path, actor, value).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {body}");
    assert_eq!(body["error"], "InvalidRequest", "{path}");
}
