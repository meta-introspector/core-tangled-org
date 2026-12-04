use parking_lot::Mutex;
use parking_lot::RwLock;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use base64::Engine;
use futures::StreamExt;
use http::{HeaderMap, HeaderValue, StatusCode, header::AUTHORIZATION};
use serde_json::json;
use tempfile::TempDir;

use knot_atproto::Atproto;
use knot_cobs::{CollaboratorsChange, CollaboratorsCob, Grant, MembersChange, MembersCob};
use knot_git::{Layout, Repo};
use knot_index::{Index, Resolved, SocialIndex};
use knot_record::ticket::TicketState;
use knot_runtime::{
    FakeHttp, HttpRequest, HttpResponse, HttpTransport, K256Signer, ManualClock, NetworkError,
    OsEntropy, SeededEntropy, Signer, UnixMicros,
};
use knot_secrets::{MasterKey, SealedStore};
use knot_types::{
    AccountDid, ActorId, AdmissionPolicy, AtUri, AuthorName, BranchName, ContributionPolicy, Did,
    Email, KnotHostname, KnotId, KnotServiceUrl, Nsid, OriginUrl, OwnerDid, RecordCollection,
    RecordRkey, RepoDid, RepoName, RepoRkey, ServiceDid, UnixSeconds,
};

use crate::{RepoMethod, XrpcState};

const KNOT_HOST: &str = "knot.nel.pet";
const ADMIN_HOST: &str = "admin.nel.pet";
const MEMBER_HOST: &str = "member.nel.pet";
const STRANGER_HOST: &str = "stranger.nel.pet";
const PASSERBY_HOST: &str = "passerby.nel.pet";

const CREATE: &str = "org.tangled.repo.createRepo";
const RESERVE: &str = "org.tangled.repo.reserveKey";
const DELETE: &str = "org.tangled.repo.deleteRepo";
const DELETE_BRANCH: &str = "org.tangled.git.deleteBranch";
const SET_DEFAULT_BRANCH: &str = "org.tangled.git.setDefaultBranch";
const MANIFEST: &str = "org.tangled.repo.manifest";
const MEMBER: &str = "org.tangled.knot.member";
const BLOCK: &str = "org.tangled.knot.block";
const COLLABORATOR: &str = "org.tangled.graph.collaborator";

fn tree_of_commit(repo: &knot_git::Repo, commit: knot_types::Oid) -> knot_types::Oid {
    repo.find_commit(repo.peel_to_commit(commit).unwrap())
        .unwrap()
        .tree
        .oid()
}

fn member_collection() -> RecordCollection {
    RecordCollection::new(MEMBER).unwrap()
}

fn block_collection() -> RecordCollection {
    RecordCollection::new(BLOCK).unwrap()
}

fn collaborator_collection() -> RecordCollection {
    RecordCollection::new(COLLABORATOR).unwrap()
}

type Responder = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, NetworkError> + Send + Sync>;
type SharedState = Arc<XrpcState<FakeHttp<Responder>, Arc<ManualClock>>>;

static JTI: AtomicU64 = AtomicU64::new(0);

fn knot_did() -> KnotId {
    KnotId::new(format!("did:web:{KNOT_HOST}")).unwrap()
}

fn knot_service_did() -> ServiceDid {
    ServiceDid::new(format!("did:web:{KNOT_HOST}")).unwrap()
}

fn account(host: &str) -> AccountDid {
    AccountDid::new(format!("did:web:{host}")).unwrap()
}

struct Actor {
    signer: K256Signer,
    did: AccountDid,
}

fn actor(seed: u64, host: &str) -> Actor {
    Actor {
        signer: signer(seed),
        did: account(host),
    }
}

fn signer(seed: u64) -> K256Signer {
    K256Signer::generate(&SeededEntropy::new(seed))
}

fn did_web_doc(did: &Did, sec1: &[u8], pds: &KnotServiceUrl) -> Bytes {
    let multikey = knot_types::crypto::multikey(0xe7, sec1);
    Bytes::from(
        serde_json::to_vec(&json!({
            "id": did.as_str(),
            "alsoKnownAs": [],
            "verificationMethod": [{
                "id": format!("{}#atproto", did.as_str()),
                "type": "Multikey",
                "controller": did.as_str(),
                "publicKeyMultibase": multikey
            }],
            "service": [{
                "id": "#atproto_pds",
                "type": "AtprotoPersonalDataServer",
                "serviceEndpoint": pds.as_str()
            }]
        }))
        .unwrap(),
    )
}
fn repo_account_doc(did: &Did, multikey: &ActorId, pds: &KnotServiceUrl) -> Bytes {
    Bytes::from(
        serde_json::to_vec(&json!({
            "id": did.as_str(),
            "verificationMethod": [{
                "id": format!("{}#atproto", did.as_str()),
                "type": "Multikey",
                "controller": did.as_str(),
                "publicKeyMultibase": multikey.as_str()
            }],
            "service": [{
                "id": "#atproto_pds",
                "type": "AtprotoPersonalDataServer",
                "serviceEndpoint": pds.as_str()
            }]
        }))
        .unwrap(),
    )
}

fn nsid(name: &str) -> Nsid {
    Nsid::new_owned(name).expect("the xrpc method is an NSID")
}

fn mint(actor: &Actor, nsid: &Nsid) -> String {
    mint_for(actor, nsid, &knot_service_did())
}

fn mint_for(actor: &Actor, nsid: &Nsid, audience: &ServiceDid) -> String {
    let jti = JTI.fetch_add(1, Ordering::Relaxed);
    knot_atproto::sign_jwt(
        &actor.signer,
        &json!({
            "iss": actor.did.as_str(),
            "aud": audience.as_str(),
            "exp": 1_100,
            "iat": 999,
            "jti": format!("nonce-{jti}"),
            "lxm": nsid.as_str(),
        }),
    )
    .to_string()
}

fn bearer(token: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
    );
    headers
}

fn body(value: serde_json::Value) -> Bytes {
    Bytes::from(serde_json::to_vec(&value).unwrap())
}

fn into_response(result: Result<Response, crate::XrpcError>) -> Response {
    match result {
        Ok(response) => response,
        Err(error) => error.into_response(),
    }
}

async fn json_of(response: Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

async fn repo_status_as(world: &World, did: &RepoDid, headers: HeaderMap) -> Response {
    into_response(
        crate::atproto::sync_get_repo_status(
            world.state(),
            headers,
            crate::Method::from_nsid("com.atproto.sync.getRepoStatus"),
            axum::extract::Query(crate::atproto::DidParams {
                did: crate::atproto::RepoSubject::Did(did.clone()),
            }),
        )
        .await,
    )
}

async fn repo_status(world: &World, did: &RepoDid) -> serde_json::Value {
    let response = repo_status_as(world, did, HeaderMap::new()).await;
    assert_eq!(response.status(), StatusCode::OK);
    json_of(response).await
}

async fn call<F, Fut, B>(
    world: &World,
    handler: F,
    actor: &Actor,
    nsid: &Nsid,
    value: serde_json::Value,
) -> Response
where
    F: FnOnce(State<SharedState>, HeaderMap, crate::Method, B) -> Fut,
    B: From<Bytes>,
    Fut: std::future::Future<Output = Result<Response, crate::XrpcError>>,
{
    let token = mint(actor, nsid);
    into_response(
        handler(
            world.state(),
            bearer(&token),
            crate::Method::from_nsid(nsid.as_str()),
            body(value).into(),
        )
        .await,
    )
}

async fn with_token<F, Fut>(
    world: &World,
    handler: F,
    method: &str,
    token: &str,
    value: serde_json::Value,
) -> StatusCode
where
    F: FnOnce(State<SharedState>, HeaderMap, crate::Method, Bytes) -> Fut,
    Fut: std::future::Future<Output = Result<Response, crate::XrpcError>>,
{
    let method = crate::Method::from_nsid(method);
    into_response(handler(world.state(), bearer(token), method, body(value)).await).status()
}

async fn as_member<F, Fut>(
    world: &World,
    handler: F,
    nsid: &Nsid,
    value: serde_json::Value,
) -> Response
where
    F: FnOnce(State<SharedState>, HeaderMap, crate::Method, Bytes) -> Fut,
    Fut: std::future::Future<Output = Result<Response, crate::XrpcError>>,
{
    call(world, handler, &world.member, nsid, value).await
}

async fn as_admin<F, Fut>(
    world: &World,
    handler: F,
    nsid: &Nsid,
    value: serde_json::Value,
) -> Response
where
    F: FnOnce(State<SharedState>, HeaderMap, crate::Method, Bytes) -> Fut,
    Fut: std::future::Future<Output = Result<Response, crate::XrpcError>>,
{
    call(world, handler, &world.admin, nsid, value).await
}

async fn as_stranger<F, Fut>(
    world: &World,
    handler: F,
    nsid: &Nsid,
    value: serde_json::Value,
) -> Response
where
    F: FnOnce(State<SharedState>, HeaderMap, crate::Method, Bytes) -> Fut,
    Fut: std::future::Future<Output = Result<Response, crate::XrpcError>>,
{
    call(world, handler, &world.stranger, nsid, value).await
}

fn member_owner() -> OwnerDid {
    OwnerDid::new(format!("did:web:{MEMBER_HOST}")).unwrap()
}

fn resolve(world: &World, name: &RepoName) -> Resolved<Option<RepoDid>> {
    world
        .state
        .index
        .resolve_repo(&member_owner(), &RepoRkey::new(name.as_str()).unwrap())
}

fn bootstrap(
    dir: &TempDir,
    rebuild: bool,
    object_format: knot_types::ObjectFormat,
) -> (Layout, Arc<Index>, SocialIndex, PathBuf) {
    let scan_path = dir.path().join("repos");
    std::fs::create_dir_all(&scan_path).unwrap();
    let knot = knot_did();
    let layout = Layout::new(&scan_path)
        .with_object_format(object_format)
        .reserving_meta(&knot)
        .unwrap();
    layout.bootstrap_meta(&knot).unwrap();
    let meta_path = layout.meta_path(&knot).unwrap();
    let (index, social) = Index::new(meta_path.clone(), layout.clone()).split_social();
    let index = Arc::new(index);
    if rebuild {
        index.rebuild().unwrap();
    }
    (layout, index, social, meta_path)
}

fn generous_writes() -> knot_resource::RateLimit {
    knot_resource::RateLimit {
        burst: crate::Burst::literal(1_000),
        refill: crate::RefillMicros::literal(1_000),
    }
}

struct WriteSide {
    rate: knot_resource::RateLimit,
    social_budget: knot_resource::SocialBudgetBytes,
}

fn state_from(
    dir: &TempDir,
    boot: (Layout, Arc<Index>, SocialIndex, PathBuf),
    responder: Responder,
    admission: AdmissionPolicy,
    reservations: Arc<crate::Reservations>,
    git_http: Arc<dyn HttpTransport>,
    WriteSide {
        rate: writes,
        social_budget,
    }: WriteSide,
) -> (
    SharedState,
    Arc<ManualClock>,
    tokio::sync::mpsc::UnboundedReceiver<crate::imports::ImportWake>,
) {
    let (layout, index, social, meta_path) = boot;
    let knot = knot_did();
    let knot_url = knot_types::KnotServiceUrl::new(format!("https://{KNOT_HOST}")).unwrap();
    let clock = Arc::new(ManualClock::new(UnixMicros::new(1_000_000_000)));
    let atproto = Arc::new(Atproto::new(
        FakeHttp::new(responder),
        Arc::clone(&clock),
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
    let lfs = {
        let lfs_dir = dir.path().join("lfs");
        std::fs::create_dir_all(&lfs_dir).unwrap();
        crate::LfsWeb::new(
            knot_acl::Lfs::new(
                knot_lfs::LfsHandle::open(
                    knot_lfs::LfsStorePath::new(&lfs_dir),
                    knot_lfs::LfsSize::new(64 * 1024 * 1024),
                    knot_lfs::FreeSpaceFloor::new(0),
                )
                .unwrap(),
            ),
            8,
        )
    };
    let outbox = crate::Outbox::open(&meta_path, Default::default());
    let (imports, import_wake) = crate::imports::ImportQueue::channel();
    let state = Arc::new(XrpcState {
        blobs: Default::default(),
        imports,
        handover_sessions: Arc::new(crate::handover::HandoverSessions::default()),
        repos: knot_acl::Repos::new(layout),
        index,
        social: knot_acl::Social::new(social),
        atproto,
        secrets,
        entropy: Arc::new(OsEntropy),
        invite_codes: Default::default(),
        admins: BTreeSet::from([account(ADMIN_HOST)]),
        admission,
        contribution_policy: knot_types::ContributionPolicy::Anyone,
        knot_repo: crate::knot_repo(&knot).unwrap(),
        knot_did: knot,
        knot_hostname: KnotHostname::new(KNOT_HOST).unwrap(),
        meta_path,
        knot_service_url: knot_url,
        writes: Arc::new(knot_resource::SubjectLimiter::new(writes)),
        social_budget,
        limiter: Arc::new(crate::PreAuthLimiter::default()),
        cob_locks: Arc::new(crate::CobLocks::default()),
        reservations,
        proxy_trust: knot_types::ProxyTrust::default(),
        byte_limits: crate::ByteLimits::default(),
        budgets: crate::Budgets::default(),
        git_http,
        pack_limits: knot_pack::PackLimits::default(),
        service_owner: account(ADMIN_HOST),
        legacy_admin_secret: None,
        description: Default::default(),
        subscriber_admission: Arc::new(knot_events::SubscriberAdmission::new(
            knot_events::GlobalSubscriberLimit::new(16),
            knot_events::PerPeerSubscriberLimit::new(8),
        )),
        maintenance: knot_maintenance::MaintenanceHandle::disabled(),
        appview: knot_types::AppviewEndpoint::new("https://tangled.test").unwrap(),
        slots: knot_resource::Slots::testing(8),
        lfs,
        catalog: Arc::new(knot_messages::Catalog::defaults()),
        firehose: Arc::new(knot_events::EventLog::new(
            Arc::clone(&clock),
            knot_events::ReplayBounds::new(
                knot_events::ReplayEvents::new(1024).unwrap(),
                knot_events::ReplayBytes::new(16 << 20).unwrap(),
            ),
        )),
        rkeys: Default::default(),
        outbox,
        indexers: Default::default(),
        notify: crate::notify::NotifyQueue::channel().0,
    });
    (state, clock, import_wake)
}

fn world_responder(
    pubkeys: HashMap<String, Vec<u8>>,
    repo_docs: Arc<Mutex<HashMap<String, String>>>,
    plc_docs: Arc<Mutex<HashMap<String, String>>>,
    pds_records: Arc<Mutex<HashMap<String, StatusCode>>>,
    reads: Arc<AtomicUsize>,
) -> Responder {
    let doc_url = KnotServiceUrl::new(format!("https://{KNOT_HOST}")).unwrap();
    let plc_key = ActorId::new(knot_types::crypto::multikey(0xe7, &pubkeys[MEMBER_HOST])).unwrap();
    Box::new(move |request: &HttpRequest| {
        if request.method == http::Method::POST {
            return Ok(HttpResponse {
                status: StatusCode::OK,
                headers: http::HeaderMap::new(),
                body: Bytes::new(),
            });
        }
        if request.url.path().ends_with("com.atproto.repo.getRecord") {
            reads.fetch_add(1, Ordering::Relaxed);
            let rkey = request
                .url
                .query_pairs()
                .find(|(key, _)| key == "rkey")
                .map(|(_, value)| value.into_owned())
                .unwrap_or_default();
            let answer = pds_records.lock().get(&rkey).copied();
            return Ok(HttpResponse {
                status: answer.unwrap_or(StatusCode::BAD_REQUEST),
                headers: http::HeaderMap::new(),
                body: match answer {
                    Some(_) => Bytes::new(),
                    None => Bytes::from_static(b"{\"error\":\"RecordNotFound\"}"),
                },
            });
        }
        let host = request.url.host_str().unwrap_or_default();
        if host == "plc.directory" {
            let did = request.url.path().trim_start_matches('/');
            return Ok(match plc_docs.lock().get(did) {
                Some(pds) => reply(
                    StatusCode::OK,
                    repo_account_doc(
                        &Did::new_owned(did).unwrap(),
                        &plc_key,
                        &KnotServiceUrl::new(pds.as_str()).unwrap(),
                    ),
                ),
                None => reply(StatusCode::NOT_FOUND, Bytes::new()),
            });
        }
        if let Some(multikey) = repo_docs.lock().get(host).cloned() {
            return Ok(HttpResponse {
                status: StatusCode::OK,
                headers: http::HeaderMap::new(),
                body: repo_account_doc(
                    &Did::new_owned(format!("did:web:{host}")).unwrap(),
                    &ActorId::new(multikey).unwrap(),
                    &doc_url,
                ),
            });
        }
        match pubkeys.get(host) {
            Some(sec1) => Ok(HttpResponse {
                status: StatusCode::OK,
                headers: http::HeaderMap::new(),
                body: did_web_doc(
                    &Did::new_owned(format!("did:web:{host}")).unwrap(),
                    sec1,
                    &doc_url,
                ),
            }),
            None => Ok(HttpResponse {
                status: StatusCode::NOT_FOUND,
                headers: http::HeaderMap::new(),
                body: Bytes::new(),
            }),
        }
    })
}

struct World {
    _dir: TempDir,
    layout: Layout,
    state: SharedState,
    import_wake: tokio::sync::mpsc::UnboundedReceiver<crate::imports::ImportWake>,
    admin: Actor,
    member: Actor,
    stranger: Actor,
    passerby: Actor,
    repo_docs: Arc<Mutex<HashMap<String, String>>>,
    plc_docs: Arc<Mutex<HashMap<String, String>>>,
    pds_records: Arc<Mutex<HashMap<String, StatusCode>>>,
    clock: Arc<ManualClock>,
    reads: Arc<AtomicUsize>,
}

impl World {
    fn new() -> Self {
        Self::build(
            256,
            256,
            AdmissionPolicy::Closed,
            None,
            knot_types::ObjectFormat::SHA1,
            generous_writes(),
        )
    }

    fn open() -> Self {
        Self::build(
            256,
            256,
            AdmissionPolicy::Open,
            None,
            knot_types::ObjectFormat::SHA1,
            generous_writes(),
        )
    }

    fn with_limits(global: usize, per_actor: usize) -> Self {
        Self::build(
            global,
            per_actor,
            AdmissionPolicy::Closed,
            None,
            knot_types::ObjectFormat::SHA1,
            generous_writes(),
        )
    }

    fn with_write_burst(burst: u32) -> Self {
        Self::build(
            256,
            256,
            AdmissionPolicy::Closed,
            None,
            knot_types::ObjectFormat::SHA1,
            knot_resource::RateLimit {
                burst: crate::Burst::of(burst).expect("Test burst allows at least one write"),
                refill: crate::RefillMicros::literal(1_000_000),
            },
        )
    }

    fn with_git_http(
        git_http: Arc<dyn HttpTransport>,
        object_format: knot_types::ObjectFormat,
    ) -> Self {
        Self::build(
            256,
            256,
            AdmissionPolicy::Closed,
            Some(git_http),
            object_format,
            generous_writes(),
        )
    }

    fn with_social_budget(social_budget: knot_resource::SocialBudgetBytes) -> Self {
        Self::assemble(
            256,
            256,
            AdmissionPolicy::Closed,
            None,
            knot_types::ObjectFormat::SHA1,
            generous_writes(),
            social_budget,
        )
    }

    fn build(
        global: usize,
        per_actor: usize,
        admission: AdmissionPolicy,
        git_http: Option<Arc<dyn HttpTransport>>,
        object_format: knot_types::ObjectFormat,
        writes: knot_resource::RateLimit,
    ) -> Self {
        Self::assemble(
            global,
            per_actor,
            admission,
            git_http,
            object_format,
            writes,
            knot_resource::SocialBudgetBytes::new(1 << 28),
        )
    }

    fn assemble(
        global: usize,
        per_actor: usize,
        admission: AdmissionPolicy,
        git_http: Option<Arc<dyn HttpTransport>>,
        object_format: knot_types::ObjectFormat,
        writes: knot_resource::RateLimit,
        social_budget: knot_resource::SocialBudgetBytes,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (layout, index, social, meta_path) = bootstrap(&dir, true, object_format);
        let admin = actor(1, ADMIN_HOST);
        let member = actor(2, MEMBER_HOST);
        let stranger = actor(3, STRANGER_HOST);
        let passerby = actor(4, PASSERBY_HOST);
        let repo_docs: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(HashMap::new()));
        let pds_records: Arc<Mutex<HashMap<String, StatusCode>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let pubkeys = [
            (ADMIN_HOST, &admin),
            (MEMBER_HOST, &member),
            (STRANGER_HOST, &stranger),
            (PASSERBY_HOST, &passerby),
        ]
        .into_iter()
        .map(|(host, actor)| {
            (
                host.to_string(),
                actor.signer.public_key().as_bytes().to_vec(),
            )
        })
        .collect();
        let reads = Arc::new(AtomicUsize::new(0));
        let plc_docs = Arc::new(Mutex::new(HashMap::new()));
        let responder = world_responder(
            pubkeys,
            Arc::clone(&repo_docs),
            Arc::clone(&plc_docs),
            Arc::clone(&pds_records),
            Arc::clone(&reads),
        );
        let (state, clock, import_wake) = state_from(
            &dir,
            (layout.clone(), index, social, meta_path),
            responder,
            admission,
            Arc::new(crate::Reservations::new(
                crate::ReservationTtl::new(1_000_000),
                crate::PerActorQuota::new(per_actor),
                crate::GlobalQuota::new(global),
            )),
            git_http.unwrap_or_else(no_git_upstream),
            WriteSide {
                rate: writes,
                social_budget,
            },
        );
        Self {
            _dir: dir,
            layout,
            state,
            import_wake,
            admin,
            member,
            stranger,
            passerby,
            repo_docs,
            plc_docs,
            pds_records,
            clock,
            reads,
        }
    }

    fn state(&self) -> State<SharedState> {
        State(Arc::clone(&self.state))
    }

    fn with_legacy_admin_secret(mut self, secret: &str) -> Self {
        Arc::get_mut(&mut self.state)
            .expect("za warudo does the only state handling at constructoin")
            .legacy_admin_secret =
            Some(crate::legacy_admin::LegacyAdminSecret::new(secret).unwrap());
        self
    }

    fn publish_pds_record(&self, rkey: &RecordRkey) {
        self.respond_pds_record(rkey, StatusCode::OK);
    }

    fn respond_pds_record(&self, rkey: &RecordRkey, status: StatusCode) {
        self.pds_records
            .lock()
            .insert(rkey.as_str().to_string(), status);
    }
    fn publish_repo_doc(&self, host: &str, multikey: &str) {
        self.repo_docs
            .lock()
            .insert(host.to_string(), multikey.to_string());
    }

    fn publish_plc_doc(&self, did: &Did, pds: &KnotServiceUrl) {
        self.plc_docs
            .lock()
            .insert(did.as_str().to_string(), pds.as_str().to_string());
    }

    fn advance(&self, secs: u64) {
        self.clock.advance(std::time::Duration::from_secs(secs));
    }

    fn record_reads(&self) -> usize {
        self.reads.load(Ordering::Relaxed)
    }

    fn migrated(&self, host: &str) -> Grant {
        Grant {
            subject: account(host),
            added_by: self.admin.did.clone(),
            created_at: UnixSeconds::new(1_000),
        }
    }

    fn append<E>(&self, repo: Option<&RepoDid>, change: &E::Change)
    where
        E: knot_cob::Evaluate<State = knot_cobs::GrantList>,
        E::Change: knot_cob::KnotAuthored,
    {
        let git = match repo {
            None => Repo::open(&self.state.meta_path).unwrap(),
            Some(repo) => self.layout.open(repo).unwrap(),
        };
        let home = match repo {
            None => knot_cob::CobHome::from(&self.state.knot_did),
            Some(repo) => knot_cob::CobHome::from(repo),
        };
        let store = knot_cob::CobStore::new(&git);
        let signer = self.state.secrets.signer(&self.state.knot_did).unwrap();
        let at = UnixSeconds::new(1_000);
        match store.list::<E>().unwrap().as_slice() {
            [] => _ = store.create(&home, change, &signer, at).unwrap(),
            [object] => _ = store.update(&home, *object, change, &signer, at).unwrap(),
            many => panic!(
                "{} grant list objects under namespace that allows one",
                many.len()
            ),
        }
    }

    fn grandfather(&self, host: &str) {
        self.append::<MembersCob>(None, &MembersChange::Add(self.migrated(host)));
        self.refresh(None);
    }

    fn grandfather_collaborator(&self, repo: &RepoDid, host: &str) {
        self.append::<CollaboratorsCob>(Some(repo), &CollaboratorsChange::Add(self.migrated(host)));
        self.refresh(Some(repo));
    }

    fn seed(&self, repo: Option<&RepoDid>, host: &str) {
        let grant = self.migrated(host);
        match repo {
            None => self.append::<MembersCob>(repo, &MembersChange::Add(grant)),
            Some(_) => self.append::<CollaboratorsCob>(repo, &CollaboratorsChange::Add(grant)),
        }
    }

    fn refresh(&self, repo: Option<&RepoDid>) {
        match repo {
            None => self.state.index.refresh_members().unwrap(),
            Some(repo) => self.state.index.refresh_collaborators(repo).unwrap(),
        }
    }

    fn on_grant_list(&self, repo: Option<&RepoDid>, subject: &AccountDid) -> Resolved<bool> {
        self.refresh(repo);
        match repo {
            None => self.state.index.effective_member(subject),
            Some(repo) => self.state.index.effective_collaborator(repo, subject),
        }
    }
}

fn build_state(responder: Responder, rebuild: bool) -> (TempDir, SharedState) {
    let (dir, state, _clock) = build_state_with_clock(responder, rebuild);
    (dir, state)
}

fn build_state_with_clock(
    responder: Responder,
    rebuild: bool,
) -> (TempDir, SharedState, Arc<ManualClock>) {
    let dir = tempfile::tempdir().unwrap();
    let boot = bootstrap(&dir, rebuild, knot_types::ObjectFormat::SHA1);
    let (state, clock, _) = state_from(
        &dir,
        boot,
        responder,
        AdmissionPolicy::Closed,
        Arc::new(crate::Reservations::new(
            crate::ReservationTtl::new(1_000_000),
            crate::PerActorQuota::new(256),
            crate::GlobalQuota::new(256),
        )),
        no_git_upstream(),
        WriteSide {
            rate: generous_writes(),
            social_budget: knot_resource::SocialBudgetBytes::new(1 << 28),
        },
    );
    (dir, state, clock)
}

fn member_world() -> World {
    let world = World::new();
    world.grandfather(MEMBER_HOST);
    world
}

fn no_git_upstream() -> Arc<dyn HttpTransport> {
    Arc::new(FakeHttp::new(|_request: &HttpRequest| {
        Err(NetworkError::Connect(
            "no git upstream is served in this test".to_string(),
        ))
    }))
}

fn doc_responder(
    sec1: Vec<u8>,
    post_status: impl Fn() -> StatusCode + Send + Sync + 'static,
) -> Responder {
    let pds = KnotServiceUrl::new(format!("https://{KNOT_HOST}")).unwrap();
    Box::new(move |request: &HttpRequest| {
        let post = request.method == http::Method::POST;
        let host = request.url.host_str().unwrap_or_default();
        Ok(HttpResponse {
            status: if post { post_status() } else { StatusCode::OK },
            headers: http::HeaderMap::new(),
            body: if post {
                Bytes::new()
            } else {
                did_web_doc(
                    &Did::new_owned(format!("did:web:{host}")).unwrap(),
                    &sec1,
                    &pds,
                )
            },
        })
    })
}

#[derive(Default)]
struct PlcFake {
    reject_posts: bool,
    ops: Vec<(String, serde_json::Value)>,
    post_count: usize,
    tombstones: std::collections::HashSet<String>,
    last_override: Option<serde_json::Value>,
}

fn reply(status: StatusCode, body: Bytes) -> HttpResponse {
    HttpResponse {
        status,
        headers: http::HeaderMap::new(),
        body,
    }
}

fn plc_stage(fake: Arc<Mutex<PlcFake>>, sec1: Vec<u8>) -> Responder {
    let pds = KnotServiceUrl::new(format!("https://{KNOT_HOST}")).unwrap();
    Box::new(move |request: &HttpRequest| {
        let host = request.url.host_str().unwrap_or_default();
        if host != "plc.directory" {
            return Ok(reply(
                StatusCode::OK,
                did_web_doc(
                    &Did::new_owned(format!("did:web:{host}")).unwrap(),
                    &sec1,
                    &pds,
                ),
            ));
        }
        let mut fake = fake.lock();
        if request.method == http::Method::POST {
            fake.post_count += 1;
            if fake.reject_posts {
                return Ok(reply(StatusCode::BAD_REQUEST, Bytes::new()));
            }
            let did = request.url.path().trim_start_matches('/').to_owned();
            let operation =
                serde_json::from_slice(request.body.as_ref().expect("Post body")).unwrap();
            fake.ops.push((did, operation));
            return Ok(reply(StatusCode::OK, Bytes::new()));
        }
        let path = request.url.path().to_owned();
        match path
            .strip_suffix("/log/last")
            .map(|did| did.trim_start_matches('/'))
        {
            None => Ok(reply(StatusCode::NOT_FOUND, Bytes::new())),
            Some(did) => {
                if fake.tombstones.contains(did) {
                    return Ok(reply(
                        StatusCode::OK,
                        Bytes::from(
                            serde_json::to_vec(&json!({
                                "type": "plc_tombstone",
                                "sig": "AAAA",
                            }))
                            .unwrap(),
                        ),
                    ));
                }
                let last = match &fake.last_override {
                    Some(op) => Some(op.clone()),
                    None => fake
                        .ops
                        .iter()
                        .rev()
                        .find(|(entry_did, _)| entry_did == did)
                        .map(|(_, op)| op.clone()),
                };
                match last {
                    None => Ok(reply(StatusCode::NOT_FOUND, Bytes::new())),
                    Some(op) => Ok(reply(
                        StatusCode::OK,
                        Bytes::from(serde_json::to_vec(&op).unwrap()),
                    )),
                }
            }
        }
    })
}

struct SweptRepo {
    _dir: TempDir,
    state: SharedState,
    clock: Arc<ManualClock>,
    did: RepoDid,
    fake: Arc<Mutex<PlcFake>>,
    create_status: StatusCode,
}

async fn minted_repo(fake: PlcFake) -> SweptRepo {
    let admin = actor(1, ADMIN_HOST);
    let key = admin.signer.public_key().as_bytes().to_vec();
    let fake = Arc::new(Mutex::new(fake));
    let responder = plc_stage(Arc::clone(&fake), key);
    let (_dir, state, clock) = build_state_with_clock(responder, true);
    let create_status = into_response(
        crate::repos::create_repo(
            State(Arc::clone(&state)),
            bearer(&mint(&admin, &nsid(CREATE))),
            crate::Method::from_nsid(CREATE),
            body(json!({ "name": "anemone" })),
        )
        .await,
    )
    .status();
    let owner = OwnerDid::new(format!("did:web:{ADMIN_HOST}")).unwrap();
    let did = match state
        .index
        .resolve_repo(&owner, &RepoRkey::new("anemone").unwrap())
    {
        Resolved::Ready(Some(did)) => did,
        other => panic!("Repo wasn't registered despite the queue: {other:?}"),
    };
    fake.lock().post_count = 0;
    SweptRepo {
        _dir,
        state,
        clock,
        did,
        fake,
        create_status,
    }
}

fn grant_body(
    repo: &RepoDid,
    collection: &RecordCollection,
    subject: &AccountDid,
) -> serde_json::Value {
    json!({
        "repo": repo,
        "collection": collection,
        "rkey": subject,
        "record": {
            "$type": collection,
            "createdAt": "2026-09-11T00:00:00Z",
        },
    })
}

async fn offer(world: &World, repo: Option<&RepoDid>, subject: &AccountDid) -> StatusCode {
    match repo {
        None => offer_grant(world, &world.admin, &member_collection(), subject).await,
        Some(repo) => offer_collaborator_as(world, &world.member, repo, subject).await,
    }
}

async fn offer_grant(
    world: &World,
    actor: &Actor,
    collection: &RecordCollection,
    subject: &AccountDid,
) -> StatusCode {
    let knot_repo = world.state.knot_repo.clone();
    call(
        world,
        crate::social::create_record,
        actor,
        &nsid(CREATE_RECORD),
        grant_body(&knot_repo, collection, subject),
    )
    .await
    .status()
}

async fn offer_block(world: &World, actor: &Actor, subject: &AccountDid) -> StatusCode {
    offer_grant(world, actor, &block_collection(), subject).await
}

async fn revoke(
    world: &World,
    actor: &Actor,
    collection: &RecordCollection,
    subject: &AccountDid,
) -> StatusCode {
    let knot_repo = world.state.knot_repo.clone();
    call(
        world,
        crate::social::delete_record,
        actor,
        &nsid(DELETE_RECORD),
        json!({ "repo": knot_repo, "collection": collection, "rkey": subject.as_str() }),
    )
    .await
    .status()
}

async fn offer_collaborator_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    subject: &AccountDid,
) -> StatusCode {
    on_repo(
        world,
        crate::social::create_record,
        actor,
        &nsid(CREATE_RECORD),
        repo,
        grant_body(repo, &collaborator_collection(), subject),
    )
    .await
    .0
}

async fn revoke_collaborator(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    subject: &AccountDid,
) -> StatusCode {
    on_repo(
        world,
        crate::social::delete_record,
        actor,
        &nsid(DELETE_RECORD),
        repo,
        json!({ "repo": repo, "collection": COLLABORATOR, "rkey": subject.as_str() }),
    )
    .await
    .0
}

async fn create_registered_repo(world: &World, name: &str) -> RepoDid {
    assert_eq!(
        as_member(
            world,
            crate::repos::create_repo,
            &nsid(CREATE),
            json!({ "name": name })
        )
        .await
        .status(),
        StatusCode::OK
    );
    match resolve(world, &RepoName::new(name).unwrap()) {
        Resolved::Ready(Some(did)) => did,
        other => panic!("Repo {name} wasn't registered: {other:?}"),
    }
}

async fn create_status(world: &World, actor: &Actor, value: serde_json::Value) -> StatusCode {
    call(
        world,
        crate::repos::create_repo,
        actor,
        &nsid(CREATE),
        value,
    )
    .await
    .status()
}

async fn reserve_status(world: &World, actor: &Actor, did: &RepoDid) -> StatusCode {
    call(
        world,
        crate::repos::reserve_key,
        actor,
        &nsid(RESERVE),
        json!({ "repo": did }),
    )
    .await
    .status()
}

async fn reserve_repo_key(world: &World, did: &RepoDid) -> String {
    let response = as_member(
        world,
        crate::repos::reserve_key,
        &nsid(RESERVE),
        json!({ "repo": did }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let key = json_of(response).await["key"].as_str().unwrap().to_string();
    let host = did.as_str().strip_prefix("did:web:").unwrap();
    world.publish_repo_doc(host, &key);
    key
}

fn manifest_collection() -> RecordCollection {
    RecordCollection::new(MANIFEST).unwrap()
}

fn manifest_rkey() -> RecordRkey {
    RecordRkey::new("self").unwrap()
}

async fn manifest_with(
    world: &World,
    headers: HeaderMap,
    repo: &RepoDid,
) -> (serde_json::Value, crate::out::CidString) {
    let uri = at_of(repo, manifest_collection(), &manifest_rkey());
    let (status, served) = record_with(world, headers, repo, &uri, None).await;
    assert_eq!(status, StatusCode::OK, "the manifest serves: {served}");
    (served["value"].clone(), cid_of(&served))
}

async fn live_manifest(
    world: &World,
    repo: &RepoDid,
) -> (serde_json::Value, crate::out::CidString) {
    manifest_with(world, HeaderMap::new(), repo).await
}

async fn manifest_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
) -> (serde_json::Value, crate::out::CidString) {
    let token = mint_for(
        actor,
        &nsid("com.atproto.repo.getRecord"),
        &ServiceDid::new(repo.as_str()).unwrap(),
    );
    manifest_with(world, bearer(&token), repo).await
}

async fn put_manifest_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    edit: impl FnOnce(&mut serde_json::Value),
) -> (StatusCode, serde_json::Value) {
    let (mut record, from) = manifest_as(world, actor, repo).await;
    edit(&mut record);
    put_as(
        world,
        actor,
        repo,
        &manifest_collection(),
        manifest_rkey(),
        json!({ "swapRecord": from }),
        record,
    )
    .await
}

async fn set_policy_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    policy: knot_types::ContributionPolicy,
) -> StatusCode {
    put_manifest_as(world, actor, repo, |record| {
        record["contributionPolicy"] = json!(policy);
    })
    .await
    .0
}

async fn rename_repo_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    rkey: &RepoRkey,
) -> StatusCode {
    put_manifest_as(world, actor, repo, |record| {
        record["declaration"]["name"] = json!(rkey.as_str());
    })
    .await
    .0
}

async fn set_default_branch_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    branch: &BranchName,
) -> StatusCode {
    on_repo(
        world,
        crate::branches::set_default_branch,
        actor,
        &nsid(SET_DEFAULT_BRANCH),
        repo,
        json!({ "repo": repo, "branch": branch }),
    )
    .await
    .0
}

#[tokio::test]
async fn a_repository_takes_the_knots_default_policy_and_its_owner_or_the_operator_moves_it() {
    let world = member_world();
    let repo = create_registered_repo(&world, "anemone").await;
    let policy_now = || {
        world
            .state
            .index
            .contribution_policy(&repo)
            .map(|found| found.map(|record| record.policy()))
    };

    assert_eq!(
        policy_now(),
        Resolved::Ready(Some(ContributionPolicy::Anyone)),
        "Fresh repository takes the policy the operator configured"
    );
    assert_eq!(
        set_policy_as(
            &world,
            &world.stranger,
            &repo,
            ContributionPolicy::Collaborators
        )
        .await,
        StatusCode::FORBIDDEN,
        "Stranger doesn't decide who may write to somebody else's repository"
    );
    assert_eq!(
        set_policy_as(
            &world,
            &world.member,
            &repo,
            ContributionPolicy::Collaborators
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        policy_now(),
        Resolved::Ready(Some(ContributionPolicy::Collaborators)),
        "Projection answers new policy on the very next read"
    );
    assert_eq!(
        set_policy_as(&world, &world.admin, &repo, ContributionPolicy::Anyone).await,
        StatusCode::FORBIDDEN,
        "settings are the manifest's, and the manifest belongs to the repository's owner alone"
    );
    assert_eq!(
        policy_now(),
        Resolved::Ready(Some(ContributionPolicy::Collaborators)),
        "a refused settings write doesn't move the policy"
    );
    assert_eq!(
        set_policy_as(&world, &world.member, &repo, ContributionPolicy::Anyone).await,
        StatusCode::OK,
        "re-sending the current policy doesn't write a change. It still returns 200"
    );
}

#[tokio::test]
async fn a_second_write_inside_one_account_s_burst_answers_429_named_by_bucket() {
    let world = World::with_write_burst(1);
    world.grandfather(MEMBER_HOST);
    let repo = create_registered_repo(&world, "anemone").await;
    let (status, body) = put_manifest_as(&world, &world.member, &repo, |record| {
        record["contributionPolicy"] = json!(ContributionPolicy::Collaborators);
    })
    .await;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "create spent member's one token: next write is over the burst: {body}"
    );
    assert_eq!(body["bucket"], "actor-writes");
    assert_eq!(
        create_status(&world, &world.admin, json!({ "name": "anemone2" })).await,
        StatusCode::OK,
        "The limit is the writer's, leaving another account's token untouched"
    );
}

const CREATE_RECORD: &str = "com.atproto.repo.createRecord";
const PUT_RECORD: &str = "com.atproto.repo.putRecord";
const DELETE_RECORD: &str = "com.atproto.repo.deleteRecord";
const TICKET: &str = "org.tangled.track.ticket";
const CLOSED: &str = "closed";

async fn on_repo<F, Fut, B>(
    world: &World,
    handler: F,
    actor: &Actor,
    nsid: &Nsid,
    repo: &RepoDid,
    value: serde_json::Value,
) -> (StatusCode, serde_json::Value)
where
    F: FnOnce(State<SharedState>, HeaderMap, crate::Method, B) -> Fut,
    B: From<Bytes>,
    Fut: Future<Output = Result<Response, crate::XrpcError>>,
{
    let token = mint_for(actor, nsid, &ServiceDid::new(repo.as_str()).unwrap());
    let response = into_response(
        handler(
            world.state(),
            bearer(&token),
            crate::Method::from_nsid(nsid.as_str()),
            body(value).into(),
        )
        .await,
    );
    let status = response.status();
    (status, json_of(response).await)
}

fn merged(mut base: serde_json::Value, extra: serde_json::Value) -> serde_json::Value {
    match (&mut base, extra) {
        (serde_json::Value::Object(fields), serde_json::Value::Object(extra)) => {
            fields.extend(extra);
            base
        }
        _ => base,
    }
}

fn retype(mut record: serde_json::Value, kind: &str) -> serde_json::Value {
    record["$type"] = json!(kind);
    record
}

fn ticket_record(repo: &RepoDid, title: &str, text: &str) -> serde_json::Value {
    json!({
        "$type": TICKET,
        "repo": repo,
        "title": title,
        "body": text,
        "createdAt": "2026-09-11T00:00:00Z"
    })
}

async fn create_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    collection: &RecordCollection,
    rkey: Option<RecordRkey>,
    record: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let mut value = json!({ "repo": repo, "collection": collection, "record": record });
    if let Some(rkey) = rkey {
        value["rkey"] = json!(rkey);
    }
    on_repo(
        world,
        crate::social::create_record,
        actor,
        &nsid(CREATE_RECORD),
        repo,
        value,
    )
    .await
}

async fn submit_patch_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    patch: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    on_repo(
        world,
        crate::social::submit_patch,
        actor,
        &nsid("org.tangled.review.submitPatch"),
        repo,
        json!({ "repo": repo, "patch": patch }),
    )
    .await
}

async fn put_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    collection: &RecordCollection,
    rkey: RecordRkey,
    swap: serde_json::Value,
    record: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let value = merged(
        json!({ "repo": repo, "collection": collection, "rkey": rkey, "record": record }),
        swap,
    );
    on_repo(
        world,
        crate::social::put_record,
        actor,
        &nsid(PUT_RECORD),
        repo,
        value,
    )
    .await
}

async fn delete_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    collection: &RecordCollection,
    rkey: RecordRkey,
    swap: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let value = merged(
        json!({ "repo": repo, "collection": collection, "rkey": rkey }),
        swap,
    );
    on_repo(
        world,
        crate::social::delete_record,
        actor,
        &nsid(DELETE_RECORD),
        repo,
        value,
    )
    .await
}

struct Ticket<'a> {
    world: &'a World,
    repo: &'a RepoDid,
}

impl<'a> Ticket<'a> {
    fn on(world: &'a World, repo: &'a RepoDid) -> Self {
        Self { world, repo }
    }

    async fn open(
        &self,
        actor: &Actor,
        title: &str,
        text: &str,
    ) -> (StatusCode, serde_json::Value) {
        create_as(
            self.world,
            actor,
            self.repo,
            &RecordCollection::new(TICKET).unwrap(),
            None,
            ticket_record(self.repo, title, text),
        )
        .await
    }

    async fn opened(&self, actor: &Actor, title: &str) -> (AtUri<String>, crate::out::CidString) {
        let written = ok(self.open(actor, title, "a forest").await);
        (uri_of(&written), cid_of(&written))
    }

    async fn create(
        &self,
        actor: &Actor,
        record: serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        create_as(
            self.world,
            actor,
            self.repo,
            &RecordCollection::new(TICKET).unwrap(),
            None,
            record,
        )
        .await
    }

    async fn refused_create(&self, record: serde_json::Value) -> serde_json::Value {
        failed(
            self.create(&self.world.stranger, record).await,
            StatusCode::BAD_REQUEST,
        )
    }

    async fn put(
        &self,
        actor: &Actor,
        uri: &AtUri<String>,
        from: &crate::out::CidString,
        record: serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        put_as(
            self.world,
            actor,
            self.repo,
            &RecordCollection::new(TICKET).unwrap(),
            rkey_of(uri),
            json!({ "swapRecord": from }),
            record,
        )
        .await
    }

    async fn edit(
        &self,
        actor: &Actor,
        uri: &AtUri<String>,
        from: &crate::out::CidString,
        title: &str,
    ) -> (StatusCode, serde_json::Value) {
        self.put(
            actor,
            uri,
            from,
            ticket_record(self.repo, title, "kelp forest"),
        )
        .await
    }

    async fn set_state(
        &self,
        actor: &Actor,
        uri: &AtUri<String>,
        from: &crate::out::CidString,
        state: TicketState,
    ) -> (StatusCode, serde_json::Value) {
        let mut record = ticket_record(self.repo, "kelp", "a forest");
        record["state"] = json!(state);
        self.put(actor, uri, from, record).await
    }

    async fn erase(
        &self,
        actor: &Actor,
        uri: &AtUri<String>,
        from: &crate::out::CidString,
    ) -> (StatusCode, serde_json::Value) {
        delete_as(
            self.world,
            actor,
            self.repo,
            &RecordCollection::new(TICKET).unwrap(),
            rkey_of(uri),
            json!({ "swapRecord": from }),
        )
        .await
    }
}

struct TicketDraft {
    record: serde_json::Value,
}

impl TicketDraft {
    fn fresh(repo: &RepoDid) -> Self {
        Self {
            record: ticket_record(repo, "kelp", "a forest"),
        }
    }

    fn labeled(mut self) -> Self {
        self.record["labels"] =
            json!({ "$type": "com.atproto.label.defs#selfLabels", "values": [] });
        self
    }

    fn misdeclared_title(mut self) -> Self {
        self.record["title"] = json!({ "$type": "org.tangled.markup.markdown", "text": "kelp" });
        self
    }

    fn flooded_body(mut self) -> Self {
        self.record["body"] = json!({
            "$type": "org.tangled.markup.markdown",
            "text": "k".repeat(knot_record::ticket::MAX_BODY_BYTES + 1),
        });
        self
    }

    fn dense_body(mut self) -> Self {
        self.record["body"] = json!({
            "$type": "org.tangled.markup.markdown",
            "text": "e\u{301}".repeat(knot_record::ticket::MAX_BODY_GRAPHEMES + 1),
        });
        self
    }

    fn citing(mut self, key: &str) -> Self {
        self.record["tangledLabels"] = json!([{ "key": key }]);
        self
    }

    fn on(mut self, branch: &str) -> Self {
        self.record["targetBranch"] = json!(branch);
        self
    }
}

fn rkey_of(uri: &AtUri<String>) -> RecordRkey {
    RecordRkey::new(uri.rkey().expect("An AT-URI ends in a record key").as_ref()).unwrap()
}

fn record_of(
    repo: &RepoDid,
    uri: &AtUri<String>,
    cid: Option<crate::out::CidString>,
) -> crate::atproto::RepoRecordParams {
    crate::atproto::RepoRecordParams {
        repo: crate::atproto::RepoSubject::Did(repo.clone()),
        collection: knot_types::RecordCollection::new(
            uri.collection()
                .expect("An AT-URI has a collection")
                .as_str(),
        )
        .unwrap(),
        rkey: knot_types::UriRkey::new(rkey_of(uri).as_str()).unwrap(),
        cid,
    }
}

async fn record_at(
    world: &World,
    repo: &RepoDid,
    uri: &AtUri<String>,
    cid: Option<&crate::out::CidString>,
) -> (StatusCode, serde_json::Value) {
    record_with(world, HeaderMap::new(), repo, uri, cid).await
}

async fn record_with(
    world: &World,
    headers: HeaderMap,
    repo: &RepoDid,
    uri: &AtUri<String>,
    cid: Option<&crate::out::CidString>,
) -> (StatusCode, serde_json::Value) {
    let response = into_response(
        crate::atproto::repo_get_record(
            world.state(),
            headers,
            crate::Method::from_nsid("com.atproto.repo.getRecord"),
            crate::query::ValidatedQuery(record_of(repo, uri, cid.cloned())),
        )
        .await,
    );
    let status = response.status();
    (status, json_of(response).await)
}

async fn records_in(world: &World, repo: &RepoDid, collection: &RecordCollection) -> Vec<String> {
    let params: crate::atproto::ListRecordsParams =
        serde_json::from_value(json!({ "repo": repo, "collection": collection })).unwrap();
    let listed = json_of(
        crate::atproto::repo_list_records(
            world.state(),
            HeaderMap::new(),
            crate::Method::from_nsid("com.atproto.repo.listRecords"),
            crate::query::ValidatedQuery(params),
        )
        .await
        .unwrap(),
    )
    .await;
    listed["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|record| record["uri"].as_str().unwrap().to_owned())
        .collect()
}

async fn block_served(world: &World, repo: &RepoDid, cid: &crate::out::CidString) -> bool {
    let response = crate::atproto::sync_get_blocks(
        world.state(),
        HeaderMap::new(),
        crate::Method::from_nsid("com.atproto.sync.getBlocks"),
        crate::atproto::BlocksQuery {
            did: crate::atproto::RepoSubject::Did(repo.clone()),
            cids: vec![cid.cid()],
        },
    )
    .await
    .unwrap();
    let car = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    knot_record::car_blocks(&car)
        .unwrap()
        .blocks
        .keys()
        .any(|block| block.to_string() == cid.to_string())
}

async fn versions_page(
    world: &World,
    uri: &AtUri<String>,
    paging: Option<(usize, usize)>,
) -> serde_json::Value {
    versions_ordered(world, uri, paging, Default::default()).await
}

const NEWEST_FIRST: crate::social::VersionOrder = crate::social::VersionOrder::NewestFirst;

async fn versions_ordered(
    world: &World,
    uri: &AtUri<String>,
    paging: Option<(usize, usize)>,
    order: crate::social::VersionOrder,
) -> serde_json::Value {
    let (limit, cursor) = paging.map_or_else(Default::default, |(limit, cursor)| {
        (
            crate::query::Limit::literal(limit),
            crate::query::Offset::new(cursor),
        )
    });
    json_of(into_response(
        crate::social::list_record_versions(
            world.state(),
            HeaderMap::new(),
            crate::Method::from_nsid("sh.tangled.repo.listCobVersions"),
            crate::query::ValidatedQuery(crate::social::VersionsQuery {
                uri: uri.clone(),
                limit,
                cursor,
                order,
            }),
        )
        .await,
    ))
    .await
}

async fn names_its_change(world: &World, written: &serde_json::Value) {
    let newest = versions_ordered(world, &uri_of(written), Some((1, 0)), NEWEST_FIRST).await;
    assert!(written["x-tngl-change"].is_string(), "{written}");
    assert_eq!(
        written["x-tngl-change"], newest["versions"][0]["changeId"],
        "a write ought to name the change the chain lists for the version it made"
    );
}

fn replayed_blocks(world: &World) -> BTreeSet<cid::Cid> {
    world
        .state
        .firehose
        .replay(
            knot_events::EventCursor::START,
            knot_events::ReplayBounds::new(
                knot_events::ReplayEvents::new(256).unwrap(),
                knot_events::ReplayBytes::new(16 << 20).unwrap(),
            ),
        )
        .events
        .into_iter()
        .flat_map(|event| crate::firehose::commit_blocks(&event.frame))
        .collect()
}

fn ok((status, body): (StatusCode, serde_json::Value)) -> serde_json::Value {
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

fn failed((status, body): (StatusCode, serde_json::Value), want: StatusCode) -> serde_json::Value {
    assert_eq!(status, want, "{body}");
    body
}

fn message_contains(body: &serde_json::Value, fragments: &[&str]) {
    let message = body["message"].as_str().unwrap_or_default();
    assert!(
        fragments.iter().all(|fragment| message.contains(fragment)),
        "The answer oughtn't miss any of {fragments:?}: {body}"
    );
}

async fn ticket_world() -> (World, RepoDid) {
    let world = member_world();
    let repo = create_registered_repo(&world, "anemone").await;
    (world, repo)
}

fn uri_of(body: &serde_json::Value) -> AtUri<String> {
    AtUri::new_owned(body["uri"].as_str().unwrap()).unwrap()
}

fn cid_of(body: &serde_json::Value) -> crate::out::CidString {
    serde_json::from_value(body["cid"].clone()).unwrap()
}

#[tokio::test]
async fn only_a_collaborator_erases_a_ticket() {
    let (world, repo) = ticket_world().await;
    let ticket = Ticket::on(&world, &repo);
    let written = ok(ticket.open(&world.stranger, "kelp", "a forest").await);
    let (uri, cid) = (uri_of(&written), cid_of(&written));

    let refused = failed(
        ticket.erase(&world.stranger, &uri, &cid).await,
        StatusCode::FORBIDDEN,
    );
    message_contains(&refused, &["only a collaborator can erase this ticket"]);
    ok(ticket.erase(&world.member, &uri, &cid).await);
}

#[tokio::test]
async fn stranger_opens_tickets_until_policy_closes_and_reads_collaborators_remedy() {
    let (world, repo) = ticket_world().await;
    let ticket = Ticket::on(&world, &repo);

    let written = ok(ticket.open(&world.stranger, "kelp", "a forest").await);
    let uri = uri_of(&written);
    assert!(
        uri.as_str()
            .starts_with(&format!("at://{}/{TICKET}/", repo.as_str()))
    );
    assert!(written["cid"].as_str().unwrap().starts_with("bafyrei"));
    assert!(
        written["commit"]["cid"]
            .as_str()
            .unwrap()
            .starts_with("bafyrei"),
        "The answer oughtta include the signed commit stock clients expect"
    );
    assert!(!written["commit"]["rev"].as_str().unwrap().is_empty());
    assert_eq!(written["validationStatus"], "valid");

    let record = ok(record_at(&world, &repo, &uri, None).await);
    assert_eq!(
        record["cid"], written["cid"],
        "getRecord answers the version createRecord wrote"
    );
    assert_eq!(record["value"]["$type"], TICKET);
    assert_eq!(record["value"]["title"]["text"], "kelp");
    assert_eq!(record["value"]["body"]["text"], "a forest");
    assert_eq!(
        record["value"]["x-tngl-editor"],
        world.stranger.did.as_str(),
        "the editor ought to be the authenticated writer, never the repo DID"
    );
    assert_eq!(
        records_in(&world, &repo, &RecordCollection::new(TICKET).unwrap()).await,
        vec![uri.as_str().to_owned()]
    );

    assert_eq!(
        set_policy_as(
            &world,
            &world.member,
            &repo,
            ContributionPolicy::Collaborators
        )
        .await,
        StatusCode::OK
    );
    let rejected = failed(
        ticket.open(&world.stranger, "urchin", "").await,
        StatusCode::FORBIDDEN,
    );
    message_contains(
        &rejected,
        &["stranger", "collaborators", "add you as a collaborator"],
    );
    ok(ticket.open(&world.member, "urchin", "").await);
}

#[tokio::test]
async fn stock_routes_dispatch_on_collection_and_reject_foreign_collections() {
    let (world, repo) = ticket_world().await;
    let (uri, cid) = Ticket::on(&world, &repo)
        .opened(&world.stranger, "kelp")
        .await;

    let minted = failed(
        create_as(
            &world,
            &world.stranger,
            &repo,
            &RecordCollection::new(TICKET).unwrap(),
            Some(rkey_of(&uri)),
            ticket_record(&repo, "again", ""),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&minted, &["mints the record key"]);

    futures::stream::iter([
        (
            "cafe.oyster.gripe",
            Some("3lubrptx57d22".to_owned()),
            StatusCode::BAD_REQUEST,
            vec!["isn't a collection this knot takes"],
        ),
        ("cafe.oyster.gripe", None, StatusCode::BAD_REQUEST, vec![]),
        (
            "org.tangled.knot.member",
            Some("did:plc:whelk".to_owned()),
            StatusCode::BAD_REQUEST,
            vec!["the write is for", "but the record's repo is"],
        ),
    ])
    .for_each(|(collection, rkey, want, fragments)| {
        let (world, repo) = (&world, &repo);
        async move {
            let record = match collection {
                "org.tangled.knot.member" => {
                    json!({ "$type": collection, "createdAt": "2026-09-11T00:00:00Z" })
                }
                other => retype(ticket_record(repo, "no", ""), other),
            };
            let rejected = failed(
                create_as(
                    world,
                    &world.stranger,
                    repo,
                    &RecordCollection::new(collection).unwrap(),
                    rkey.map(|rkey| RecordRkey::new(rkey).unwrap()),
                    record,
                )
                .await,
                want,
            );
            message_contains(&rejected, &fragments);
        }
    })
    .await;

    let refused = create_as(
        &world,
        &world.stranger,
        &repo,
        &RecordCollection::new(COLLABORATOR).unwrap(),
        Some(RecordRkey::new("did:plc:whelk").unwrap()),
        json!({ "$type": COLLABORATOR, "createdAt": "2026-09-11T00:00:00Z" }),
    )
    .await;
    assert_eq!(
        refused.0,
        StatusCode::FORBIDDEN,
        "a collaborator grant is the repository owner's to give: {refused:?}"
    );

    let wrong_type = failed(
        create_as(
            &world,
            &world.stranger,
            &repo,
            &RecordCollection::new(TICKET).unwrap(),
            None,
            retype(ticket_record(&repo, "kelp", ""), "org.tangled.review.patch"),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&wrong_type, &["$type"]);

    let swap_commit = failed(
        delete_as(
            &world,
            &world.stranger,
            &repo,
            &RecordCollection::new(TICKET).unwrap(),
            rkey_of(&uri),
            json!({ "swapCommit": cid }),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&swap_commit, &["swapRecord"]);

    let no_swap = failed(
        delete_as(
            &world,
            &world.stranger,
            &repo,
            &RecordCollection::new(TICKET).unwrap(),
            rkey_of(&uri),
            json!({}),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&no_swap, &["swapRecord"]);

    let edit_state = failed(
        put_as(
            &world,
            &world.member,
            &repo,
            &RecordCollection::new("org.tangled.feed.reaction").unwrap(),
            rkey_of(&uri),
            json!({ "swapRecord": cid }),
            json!({
                "$type": "org.tangled.feed.reaction",
                "subject": { "uri": uri, "cid": cid },
                "reaction": "❤️",
                "createdAt": "2026-09-11T00:00:00Z"
            }),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&edit_state, &["never edited"]);
}

#[tokio::test]
async fn a_record_with_one_version_lists_the_same_either_way() {
    let (world, repo) = ticket_world().await;
    let written = ok(Ticket::on(&world, &repo)
        .open(&world.stranger, "kelp", "a forest")
        .await);
    let uri = uri_of(&written);

    let oldest = versions_page(&world, &uri, None).await;
    let newest = versions_ordered(&world, &uri, None, NEWEST_FIRST).await;

    assert_eq!(oldest["versions"], newest["versions"]);
    assert_eq!(oldest["versions"].as_array().unwrap().len(), 1);
    assert_eq!(
        (oldest["total"].clone(), newest["total"].clone()),
        (1.into(), 1.into())
    );
    assert!(oldest.get("cursor").is_none() && newest.get("cursor").is_none());
    assert_eq!(oldest["versions"][0]["changeId"], written["x-tngl-change"]);
}

#[test]
fn versions_query_reads_oldest_first_unless_told_newest() {
    use crate::social::VersionOrder::{NewestFirst, OldestFirst};
    let order_of = |query: &str| {
        let uri = format!(
            "http://knot/xrpc/sh.tangled.repo.listCobVersions?uri=at://did:plc:ewvi7nxzyoun6zhxrhs64oiz/{TICKET}/3labc{query}"
        );
        axum::extract::Query::<crate::social::VersionsQuery>::try_from_uri(&uri.parse().unwrap())
            .map(|parsed| parsed.0.order)
    };

    assert_eq!(order_of("").unwrap(), OldestFirst);
    assert_eq!(order_of("&order=asc").unwrap(), OldestFirst);
    assert_eq!(order_of("&order=").unwrap(), OldestFirst);
    assert_eq!(order_of("&order=desc").unwrap(), NewestFirst);
    assert!(order_of("&order=sideways").is_err());
}

#[tokio::test]
async fn rewrites_chain_editors_and_erasure_tombstones_record_and_bytes() {
    let (world, repo) = ticket_world().await;
    let ticket = Ticket::on(&world, &repo);
    let first = ok(ticket.open(&world.stranger, "kelp", "a forest").await);
    let uri = uri_of(&first);
    let v1 = cid_of(&first);
    assert!(
        block_served(&world, &repo, &v1).await,
        "before the delete, getBlocks should serve the leaf from the tree"
    );
    assert!(
        replayed_blocks(&world).contains(&v1.cid()),
        "Before the delete, replay off the ring oughtta serve the leaf"
    );

    let second = ok(ticket.edit(&world.stranger, &uri, &v1, "kelp, again").await);
    let v2 = cid_of(&second);
    assert_ne!(v1, v2);

    let stale = failed(
        ticket
            .edit(&world.stranger, &uri, &v1, "kelp, thrice")
            .await,
        StatusCode::CONFLICT,
    );
    assert_eq!(stale["error"], "InvalidSwap");
    assert_eq!(stale["uri"], uri.as_str());
    assert_eq!(
        stale["cid"],
        v2.to_string(),
        "the 409 ought to return the version that stands"
    );
    failed(
        ticket
            .edit(&world.passerby, &uri, &v2, "kelp, by the passerby")
            .await,
        StatusCode::FORBIDDEN,
    );
    assert_eq!(
        records_in(&world, &repo, &RecordCollection::new(TICKET).unwrap())
            .await
            .len(),
        1
    );

    let same = ok(ticket.edit(&world.stranger, &uri, &v2, "kelp, again").await);
    assert_eq!(
        same["cid"],
        v2.to_string(),
        "Without writing, an edit that doesn't change anything oughtta answer the standing version"
    );
    assert_eq!(same["commit"], second["commit"]);
    assert!(
        same.get("x-tngl-change").is_none(),
        "An answer that replays a version, not writes one, has no change to name"
    );

    let third = ok(ticket
        .edit(&world.member, &uri, &v2, "kelp, by the owner")
        .await);
    let v3 = cid_of(&third);
    let record = ok(record_at(&world, &repo, &uri, None).await);
    assert_eq!(record["cid"], v3.to_string());
    assert_eq!(record["value"]["title"]["text"], "kelp, by the owner");
    assert_eq!(
        record["value"]["x-tngl-editor"],
        world.member.did.as_str(),
        "The version ought to answer with the maintainer who wrote it"
    );
    let requested = ok(record_at(&world, &repo, &uri, Some(&v3)).await);
    assert_eq!(
        requested["cid"],
        v3.to_string(),
        "A CID matching the standing version should serve it"
    );
    let superseded = failed(
        record_at(&world, &repo, &uri, Some(&v2)).await,
        StatusCode::BAD_REQUEST,
    );
    assert_eq!(
        superseded["error"], "RecordNotFound",
        "A CID from a superseded version must answer as a record that left"
    );

    failed(
        delete_as(
            &world,
            &world.admin,
            &repo,
            &RecordCollection::new(TICKET).unwrap(),
            rkey_of(&uri),
            json!({ "swapRecord": "bafyreidoesnotparse" }),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    let deleted = ok(ticket.erase(&world.member, &uri, &v3).await);
    assert!(
        deleted.get("uri").is_none() && deleted.get("cid").is_none(),
        "Tombstone answer oughtta be the stock commit alone"
    );
    assert!(
        deleted["commit"]["cid"]
            .as_str()
            .unwrap()
            .starts_with("bafyrei")
    );

    let (status, gone) = record_at(&world, &repo, &uri, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(gone["error"], "RecordNotFound");
    assert!(
        records_in(&world, &repo, &RecordCollection::new(TICKET).unwrap())
            .await
            .is_empty()
    );
    assert!(
        block_served(&world, &repo, &v1).await,
        "The block tree still keeps the prose git can't delete"
    );
    let versions = versions_page(&world, &uri, None).await;
    let chain = versions["versions"].as_array().unwrap();
    assert_eq!(
        chain.len(),
        4,
        "with the tombstone last, the chain must list every version"
    );
    assert_eq!(chain[0]["cid"], v1.to_string());
    assert_eq!(
        chain[0]["editor"],
        world.stranger.did.as_str(),
        "Chain lists the opener first"
    );
    assert_eq!(chain[1]["cid"], v2.to_string());
    assert_eq!(chain[1]["editor"], world.stranger.did.as_str());
    assert_eq!(chain[2]["cid"], v3.to_string());
    assert_eq!(chain[2]["editor"], world.member.did.as_str());
    assert!(chain[3].get("cid").is_none());
    assert_eq!(chain[3]["editor"], world.member.did.as_str());
    assert_eq!(versions["total"], 4);
    for (written, listed) in [
        (&first, &chain[0]),
        (&second, &chain[1]),
        (&third, &chain[2]),
    ] {
        assert_eq!(
            written["x-tngl-change"], listed["changeId"],
            "A write ought to name the change the chain lists for the version it made"
        );
    }

    let newest = versions_ordered(&world, &uri, Some((2, 0)), NEWEST_FIRST).await;
    let newest_chain = newest["versions"].as_array().unwrap();
    assert_eq!(
        (newest_chain[0].clone(), newest_chain[1].clone()),
        (chain[3].clone(), chain[2].clone()),
        "desc starts at the tombstone and walks back"
    );
    assert_eq!(
        (newest["total"].clone(), newest["cursor"].clone()),
        (4.into(), "2".into())
    );
    let oldest = versions_ordered(&world, &uri, Some((2, 2)), NEWEST_FIRST).await;
    assert_eq!(oldest["versions"][1], chain[0]);
    assert!(oldest.get("cursor").is_none());
    let beyond = versions_ordered(&world, &uri, Some((2, 9)), NEWEST_FIRST).await;
    assert_eq!(
        (
            beyond["versions"].as_array().unwrap().len(),
            beyond["total"].clone()
        ),
        (0, 4.into()),
        "a cursor past the end is an empty page that still says how many there are"
    );
    assert!(beyond.get("cursor").is_none());

    let first = versions_page(&world, &uri, Some((2, 0))).await;
    assert_eq!(first["versions"].as_array().unwrap().len(), 2);
    assert_eq!(first["cursor"], "2");
    let last = versions_page(&world, &uri, Some((2, 2))).await;
    assert_eq!(
        (
            last["versions"].as_array().unwrap().len(),
            last["cursor"].clone()
        ),
        (2, serde_json::Value::Null),
        "a paged chain ought to be the whole chain in the same order, and the last page hands \
            back no cursor"
    );

    let again = failed(
        ticket.erase(&world.member, &uri, &v1).await,
        StatusCode::NOT_FOUND,
    );
    assert_eq!(again["message"], format!("ticket at {uri} was deleted"));
    assert!(
        replayed_blocks(&world).contains(&v1.cid()),
        "Replay serves the stored frame, whose create commit still includes the leaf"
    );
}

async fn car_blocks_of(response: Response) -> std::collections::BTreeMap<String, Bytes> {
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    knot_record::car_blocks(&body)
        .unwrap()
        .blocks
        .into_iter()
        .map(|(cid, bytes)| (cid.to_string(), bytes))
        .collect()
}

async fn sync_record_blocks(
    world: &World,
    repo: &RepoDid,
    uri: &AtUri<String>,
) -> std::collections::BTreeMap<String, Bytes> {
    let response = crate::atproto::sync_get_record(
        world.state(),
        HeaderMap::new(),
        crate::Method::from_nsid("com.atproto.sync.getRecord"),
        crate::query::ValidatedQuery(crate::atproto::SyncRecordParams {
            did: crate::atproto::RepoSubject::Did(repo.clone()),
            collection: knot_types::RecordCollection::new(
                uri.collection()
                    .expect("An AT-URI has a collection")
                    .as_str(),
            )
            .unwrap(),
            rkey: knot_types::UriRkey::new(rkey_of(uri).as_str()).unwrap(),
        }),
    )
    .await
    .unwrap();
    car_blocks_of(response).await
}

async fn repo_export_blocks(
    world: &World,
    repo: &RepoDid,
    since: Option<String>,
) -> std::collections::BTreeMap<String, Bytes> {
    let since = since.map(|sent| {
        serde_json::from_value::<crate::query::Since>(serde_json::Value::String(sent))
            .expect("a rev string parses as a TID")
    });
    let response = crate::atproto::sync_get_repo(
        world.state(),
        HeaderMap::new(),
        crate::Method::from_nsid("com.atproto.sync.getRepo"),
        crate::query::ValidatedQuery(crate::atproto::RepoExportParams {
            did: crate::atproto::RepoSubject::Did(repo.clone()),
            since,
        }),
    )
    .await
    .unwrap();
    car_blocks_of(response).await
}

fn tip_rev(world: &World, repo: &RepoDid) -> String {
    let git = world.layout.open(repo).unwrap();
    knot_record::chain::tip(&git)
        .unwrap()
        .expect("ticket_world enables the chain")
        .rev
        .to_string()
}

fn cob_version_bytes(
    world: &World,
    repo: &RepoDid,
    uri: &AtUri<String>,
) -> Vec<(Option<String>, Option<Vec<u8>>)> {
    let git = world.layout.open(repo).unwrap();
    let address = knot_types::RecordAddress::new(
        knot_types::RecordCollection::new(
            uri.collection()
                .expect("An AT-URI has a collection")
                .as_str(),
        )
        .unwrap(),
        rkey_of(uri),
    );
    let object = match world
        .state
        .social
        .of(&knot_acl::ReadGrant::internal(repo.clone()))
        .object_at(&address)
    {
        knot_index::Resolved::Ready(Some(object)) => object,
        other => panic!("the written issue ought to project to an object, got {other:?}"),
    };
    let type_name = knot_types::TypeName::new(TICKET).unwrap();
    let delta = knot_cob::CobStore::new(&git)
        .changes_of(&type_name, object, knot_cob::HistoryModel::Convergent, None)
        .unwrap();
    delta
        .changes
        .iter()
        .map(|change| {
            let payload = knot_cobs::decode_social(change.payload()).unwrap();
            let emission = knot_cobs::Social::emission(&payload);
            (
                emission.produces().map(|cid| cid.to_string()),
                change.record.bytes().map(<[u8]>::to_vec),
            )
        })
        .collect()
}

#[tokio::test]
async fn deleted_prose_stays_off_every_presenting_route_and_reachable_from_history() {
    let (world, repo) = ticket_world().await;
    let before = tip_rev(&world, &repo);
    let ticket = Ticket::on(&world, &repo);
    let first = ok(ticket.open(&world.stranger, "kelp", "a forest").await);
    let uri = uri_of(&first);
    let v1 = cid_of(&first);
    let birth = first["commit"]["rev"].as_str().unwrap().to_owned();
    let second = ok(ticket.edit(&world.stranger, &uri, &v1, "kelp, again").await);
    let v2 = cid_of(&second);
    ok(ticket.erase(&world.member, &uri, &v2).await);

    let gone = failed(
        record_at(&world, &repo, &uri, None).await,
        StatusCode::BAD_REQUEST,
    );
    assert_eq!(gone["error"], "RecordNotFound");
    let by_old_cid = failed(
        record_at(&world, &repo, &uri, Some(&v1)).await,
        StatusCode::BAD_REQUEST,
    );
    assert_eq!(
        by_old_cid["error"], "RecordNotFound",
        "The deleted version's own CID mustn't resurrect it."
    );
    assert!(
        records_in(&world, &repo, &RecordCollection::new(TICKET).unwrap())
            .await
            .is_empty(),
        "listRecords must drop the row."
    );
    let proof = sync_record_blocks(&world, &repo, &uri).await;
    assert!(
        !proof.is_empty(),
        "sync.getRecord returns a proof of absence."
    );
    assert!(
        !proof.contains_key(&v1.to_string()) && !proof.contains_key(&v2.to_string()),
        "sync.getRecord mustn't return either version's block."
    );
    let chain = versions_page(&world, &uri, None).await;
    let rows = chain["versions"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "one create, one edit, one tombstone");
    rows.iter().for_each(|row| {
        let keys = row.as_object().unwrap();
        assert!(
            keys.keys().all(|key| key == "cid"
                || key == "changeId"
                || key == "editor"
                || key == "createdAt"),
            "Version row is metadata alone, not prose: {row}"
        );
    });
    assert!(
        rows[2].get("cid").is_none(),
        "The tombstone row has no `cid`."
    );

    let mut served = repo_export_blocks(&world, &repo, None).await;
    assert!(
        !served.contains_key(&v1.to_string()) && !served.contains_key(&v2.to_string()),
        "The current export omits the deleted blocks."
    );
    served = repo_export_blocks(&world, &repo, Some(before)).await;
    assert!(
        served.contains_key(&v1.to_string()) && served.contains_key(&v2.to_string()),
        "Diffing the export from before the create still returns both versions, the way \
         reflog keeps a reverted commit."
    );
    let replay_since_create = repo_export_blocks(&world, &repo, Some(birth)).await;
    assert!(
        !replay_since_create.contains_key(&v1.to_string()),
        "`since` at the create's own rev excludes that rev, matching the firehose cursor."
    );

    assert!(
        block_served(&world, &repo, &v1).await && block_served(&world, &repo, &v2).await,
        "getBlocks keeps serving both versions by CID."
    );
    let blocks = crate::atproto::sync_get_blocks(
        world.state(),
        HeaderMap::new(),
        crate::Method::from_nsid("com.atproto.sync.getBlocks"),
        crate::atproto::BlocksQuery {
            did: crate::atproto::RepoSubject::Did(repo.clone()),
            cids: vec![v1.cid()],
        },
    )
    .await
    .unwrap();
    let served_v1 = car_blocks_of(blocks).await;
    let change_tree_v1 = cob_version_bytes(&world, &repo, &uri)
        .into_iter()
        .find_map(|(cid, bytes)| (cid == Some(v1.to_string())).then_some(bytes))
        .flatten()
        .expect("the change graph keeps the version's record blob");
    assert_eq!(
        served_v1.get(&v1.to_string()).map(Bytes::as_ref),
        Some(change_tree_v1.as_slice()),
        "`refs/cobs/*` serves the same bytes `getBlocks` serves, so a mirror fetch reads them."
    );
    assert!(
        replayed_blocks(&world).contains(&v1.cid()),
        "Firehose replay from before the create still includes the leaf."
    );
}

#[tokio::test]
async fn an_edit_echoing_the_live_state_still_writes() {
    let (world, repo) = ticket_world().await;
    let ticket = Ticket::on(&world, &repo);
    let (uri, v1) = ticket.opened(&world.stranger, "kelp").await;
    let (_, _def) = wontfix(&world, &repo).await;

    let mut conformant = ticket_record(&repo, "kelp", "a forest");
    conformant["state"] = json!("open");
    conformant["tangledLabels"] = json!([{ "key": "wontfix" }]);
    let edited = ok(ticket
        .put(&world.stranger, &uri, &v1, conformant.clone())
        .await);
    let v2 = cid_of(&edited);
    let served = ok(record_at(&world, &repo, &uri, None).await);
    assert_eq!(
        served["value"]["tangledLabels"],
        json!([{ "$type": "org.tangled.label.defs#labelToken", "key": "wontfix" }]),
        "a record echoing the live state can still change the rest"
    );

    let refused = failed(
        ticket.put(&world.stranger, &uri, &v2, conformant).await,
        StatusCode::CONFLICT,
    );
    message_contains(&refused, &["already open"]);

    let mut without_repo = ticket_record(&repo, "urchin", "a shoal");
    without_repo
        .as_object_mut()
        .expect("a ticket draft is an object")
        .remove("repo");
    let bare = ok(ticket.create(&world.stranger, without_repo).await);
    let bare_uri = uri_of(&bare);
    assert!(
        bare_uri
            .collection()
            .is_some_and(|collection| collection.as_str() == TICKET),
        "a draft without the dropped repo field still opens a ticket"
    );
}

#[tokio::test]
async fn a_served_ticket_round_trips_through_put_record() {
    let (world, repo) = ticket_world().await;
    let ticket = Ticket::on(&world, &repo);
    let (uri, v1) = ticket.opened(&world.stranger, "kelp").await;
    let served = ok(record_at(&world, &repo, &uri, None).await);
    let echoed = served["value"].clone();
    assert_eq!(
        echoed["title"]["$type"], "org.tangled.markup.markdown#inline",
        "the served title is the lexicon's inline union"
    );
    let refused = failed(
        ticket.put(&world.stranger, &uri, &v1, echoed.clone()).await,
        StatusCode::CONFLICT,
    );
    message_contains(&refused, &["already open"]);

    let mut retitled = echoed;
    retitled["title"]["text"] = json!("kelp, again");
    ok(ticket.put(&world.stranger, &uri, &v1, retitled).await);
    assert_eq!(
        ok(record_at(&world, &repo, &uri, None).await)["value"]["title"]["text"],
        serde_json::json!("kelp, again"),
        "a ticket echoed back with a new title writes the new title"
    );

    let malformed = vec![
        (
            TicketDraft::fresh(&repo).labeled(),
            vec!["self-labels", "leave labels out"],
        ),
        (
            TicketDraft::fresh(&repo).misdeclared_title(),
            vec!["a ticket's title is org.tangled.markup.markdown#inline"],
        ),
        (
            TicketDraft::fresh(&repo).flooded_body(),
            vec!["Ticket body's text is unusable"],
        ),
        (
            TicketDraft::fresh(&repo).dense_body(),
            vec![
                "Ticket body's text is unusable",
                "graphemes is over the 65536 grapheme limit",
            ],
        ),
    ];
    for (draft, fragments) in malformed {
        message_contains(&ticket.refused_create(draft.record).await, &fragments);
    }
}

#[tokio::test]
async fn markdown_mentions_survive_ticket_and_comment_writes() {
    let (world, repo) = ticket_world().await;
    let (subject, subject_cid) = Ticket::on(&world, &repo)
        .opened(&world.stranger, "reference")
        .await;
    let mentions = json!([
        { "$type": "org.tangled.markup.markdown#mentionUser", "handle": "Nel.Pet", "did": world.member.did },
        { "$type": "org.tangled.markup.markdown#mentionRecord", "label": "issue/1", "record": { "uri": subject, "cid": subject_cid } }
    ]);
    for (collection, mut draft) in [
        (TICKET, ticket_record(&repo, "mentions", "unused")),
        (COMMENT, comment_record(&subject, &subject_cid, "unused")),
    ] {
        let collection = RecordCollection::new(collection).unwrap();
        draft["body"] =
            json!({ "$type": MARKUP, "text": "@Nel.Pet #issue/1", "mentions": mentions });
        let created = ok(create_as(&world, &world.stranger, &repo, &collection, None, draft).await);
        let uri = uri_of(&created);
        let cid = cid_of(&created);
        let served = ok(record_at(&world, &repo, &uri, None).await);
        assert_eq!(
            served["value"]["body"]["mentions"], mentions,
            "create must keep both kinds of binding"
        );

        let mut edited = served["value"].clone();
        edited["body"]["text"] = json!("still @Nel.Pet #issue/1");
        let written = ok(put_as(
            &world,
            &world.stranger,
            &repo,
            &collection,
            rkey_of(&uri),
            json!({ "swapRecord": cid }),
            edited,
        )
        .await);
        let served = ok(record_at(&world, &repo, &uri, None).await);
        assert_eq!(
            served["value"]["body"]["mentions"], mentions,
            "edits must keep the original DID, URI and CID"
        );

        let mut cleared = served["value"].clone();
        cleared["body"]["text"] = json!("plain text");
        cleared["body"]["mentions"] = json!([]);
        ok(put_as(
            &world,
            &world.stranger,
            &repo,
            &collection,
            rkey_of(&uri),
            json!({ "swapRecord": cid_of(&written) }),
            cleared,
        )
        .await);
        let served = ok(record_at(&world, &repo, &uri, None).await);
        assert!(
            served["value"]["body"]["mentions"]
                .as_array()
                .is_none_or(Vec::is_empty),
            "removed mentions must not be resurrected"
        );
    }
}

#[tokio::test]
async fn malformed_markdown_mentions_are_rejected_for_tickets_and_comments() {
    let (world, repo) = ticket_world().await;
    let (subject, subject_cid) = Ticket::on(&world, &repo)
        .opened(&world.stranger, "reference")
        .await;
    let record = json!({ "$type": "org.tangled.markup.markdown#mentionRecord", "label": "1", "record": { "uri": subject, "cid": subject_cid } });
    let user = json!({ "$type": "org.tangled.markup.markdown#mentionUser", "handle": "nel.pet", "did": world.member.did });
    let mut invalid = Vec::new();
    let mut bad = user.clone();
    bad["handle"] = json!("not a handle");
    invalid.push(bad);
    let mut bad = user.clone();
    bad["did"] = json!("not a DID");
    invalid.push(bad);
    let mut bad = record.clone();
    bad["label"] = json!("x".repeat(513));
    invalid.push(bad);
    let mut bad = record.clone();
    bad["record"]["uri"] = json!("https://example.com");
    invalid.push(bad);
    let mut bad = record.clone();
    bad["record"]["cid"] = json!("not-a-cid");
    invalid.push(bad);
    let mut bad = record.clone();
    bad["record"]["cid"] = json!("bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku");
    invalid.push(bad);
    let mut bad = user.clone();
    bad["$type"] = json!("org.tangled.markup.markdown#unknown");
    invalid.push(bad);
    let mut bad = record;
    bad["reason"] = json!("will-close");
    invalid.push(bad);
    for (collection, draft) in [
        (TICKET, ticket_record(&repo, "invalid", "unused")),
        (COMMENT, comment_record(&subject, &subject_cid, "unused")),
    ] {
        let collection = RecordCollection::new(collection).unwrap();
        for mention in &invalid {
            let mut draft = draft.clone();
            draft["body"] = json!({ "$type": MARKUP, "text": "a mention", "mentions": [mention] });
            failed(
                create_as(&world, &world.stranger, &repo, &collection, None, draft).await,
                StatusCode::BAD_REQUEST,
            );
        }
    }
}

#[tokio::test]
async fn markdown_mentions_are_capped_for_tickets_and_comments() {
    let (world, repo) = ticket_world().await;
    let (subject, subject_cid) = Ticket::on(&world, &repo)
        .opened(&world.stranger, "reference")
        .await;
    let user = json!({ "$type": "org.tangled.markup.markdown#mentionUser", "handle": "nel.pet", "did": world.member.did });
    for (collection, draft) in [
        (TICKET, ticket_record(&repo, "mentions", "unused")),
        (COMMENT, comment_record(&subject, &subject_cid, "unused")),
    ] {
        let collection = RecordCollection::new(collection).unwrap();
        let mut at_cap = draft.clone();
        at_cap["body"] =
            json!({ "$type": MARKUP, "text": "@nel.pet", "mentions": vec![user.clone(); 256] });
        ok(create_as(&world, &world.stranger, &repo, &collection, None, at_cap).await);
        let mut over_cap = draft;
        over_cap["body"] =
            json!({ "$type": MARKUP, "text": "@nel.pet", "mentions": vec![user.clone(); 257] });
        failed(
            create_as(&world, &world.stranger, &repo, &collection, None, over_cap).await,
            StatusCode::BAD_REQUEST,
        );
    }
}

#[tokio::test]
async fn assignees_belong_to_a_maintainer_and_round_trip() {
    let (world, repo) = ticket_world().await;
    let ticket = Ticket::on(&world, &repo);
    let assigned = |title: &str, assignees: serde_json::Value| {
        let mut record = ticket_record(&repo, title, "a shoal");
        record["assignees"] = assignees;
        record
    };

    let twice = json!([world.stranger.did, world.stranger.did]);
    message_contains(
        &ticket.refused_create(assigned("kelp", twice)).await,
        &["assignees lists someone twice"],
    );
    let crowd: Vec<String> = ('a'..='k')
        .map(|letter| format!("did:plc:{}", letter.to_string().repeat(24)))
        .collect();
    message_contains(
        &ticket.refused_create(assigned("kelp", json!(crowd))).await,
        &["11 assignees are over the 10 limit"],
    );

    let rejected = failed(
        ticket
            .create(
                &world.stranger,
                assigned("kelp", json!([world.stranger.did])),
            )
            .await,
        StatusCode::FORBIDDEN,
    );
    assert_eq!(rejected["message"], "Assignees belong to a maintainer");

    let emptied = ok(ticket
        .create(&world.stranger, assigned("kelp", json!([])))
        .await);
    let served = ok(record_at(&world, &repo, &uri_of(&emptied), None).await);
    assert_eq!(
        served["value"].get("assignees"),
        None,
        "an empty assignee list is stored as absent"
    );

    let both = json!([world.stranger.did, world.admin.did]);
    let opened = ok(ticket
        .create(&world.member, assigned("urchin", both.clone()))
        .await);
    let uri = uri_of(&opened);
    let served = ok(record_at(&world, &repo, &uri, None).await);
    assert_eq!(served["value"]["assignees"], both);

    let mut echoed = served["value"].clone();
    echoed["title"]["text"] = json!("urchin, again");
    echoed["assignees"] = json!([world.admin.did, world.stranger.did]);
    let retitled = ok(ticket
        .put(&world.member, &uri, &cid_of(&opened), echoed.clone())
        .await);

    echoed
        .as_object_mut()
        .expect("a ticket record is an object")
        .remove("assignees");
    let dropped = failed(
        ticket
            .put(&world.stranger, &uri, &cid_of(&retitled), echoed.clone())
            .await,
        StatusCode::FORBIDDEN,
    );
    assert_eq!(dropped["message"], "Assignees belong to a maintainer");

    ok(ticket
        .put(&world.member, &uri, &cid_of(&retitled), echoed)
        .await);
    assert_eq!(
        ok(record_at(&world, &repo, &uri, None).await)["value"].get("assignees"),
        None,
        "a maintainer can unassign everyone"
    );
}

#[tokio::test]
async fn state_transition_belongs_to_author_or_maintainer_and_a_repeat_gets_409() {
    let (world, repo) = ticket_world().await;
    let ticket = Ticket::on(&world, &repo);
    let (uri, v1) = ticket.opened(&world.stranger, "kelp").await;

    failed(
        ticket
            .set_state(&world.stranger, &uri, &v1, TicketState::Open)
            .await,
        StatusCode::CONFLICT,
    );

    let closed = ok(ticket
        .set_state(&world.stranger, &uri, &v1, TicketState::Closed)
        .await);
    let v2 = cid_of(&closed);
    let record = ok(record_at(&world, &repo, &uri, None).await);
    assert_eq!(record["value"]["state"], CLOSED);

    failed(
        ticket
            .set_state(&world.stranger, &uri, &v2, TicketState::Closed)
            .await,
        StatusCode::CONFLICT,
    );

    let reopened = ok(ticket
        .set_state(&world.admin, &uri, &v2, TicketState::Open)
        .await);
    let v3 = cid_of(&reopened);
    let reauthored = ok(ticket
        .set_state(&world.member, &uri, &v3, TicketState::Open)
        .await);
    assert_ne!(
        cid_of(&reauthored),
        v3,
        "a maintainer re-sending an open ticket's own state re-authors the record rather than \
             refusing the echo"
    );

    let (owners, owners_v1) = ticket.opened(&world.member, "urchin").await;
    let rejected = failed(
        ticket
            .set_state(&world.stranger, &owners, &owners_v1, TicketState::Closed)
            .await,
        StatusCode::FORBIDDEN,
    );
    assert_eq!(
        rejected["message"],
        "State changes belong to the ticket's author or a maintainer"
    );

    assert_eq!(
        set_policy_as(
            &world,
            &world.member,
            &repo,
            ContributionPolicy::Collaborators
        )
        .await,
        StatusCode::OK
    );
    let closed = ok(ticket
        .set_state(
            &world.member,
            &uri,
            &cid_of(&reauthored),
            TicketState::Closed,
        )
        .await);
    assert_eq!(
        ok(record_at(&world, &repo, &uri, None).await)["value"]["state"],
        CLOSED,
        "a maintainer's state write lands under a policy the owner closed"
    );
    let shut = failed(
        ticket
            .set_state(&world.stranger, &uri, &cid_of(&closed), TicketState::Open)
            .await,
        StatusCode::FORBIDDEN,
    );
    message_contains(
        &shut,
        &["stranger", "collaborators", "add you as a collaborator"],
    );
}

#[tokio::test]
async fn racing_creates_take_two_numbers_and_racing_closes_settle_one_state() {
    let (world, repo) = ticket_world().await;
    let ticket = Ticket::on(&world, &repo);
    let (kelp, kelp_v1) = ticket.opened(&world.stranger, "kelp").await;

    let (urchin, whelk) = tokio::join!(
        ticket.open(&world.stranger, "urchin", ""),
        ticket.open(&world.member, "whelk", ""),
    );
    assert_eq!(
        [urchin.0, whelk.0],
        [StatusCode::OK, StatusCode::OK],
        "{} / {}",
        urchin.1,
        whelk.1
    );
    assert_eq!(
        world
            .state
            .social
            .of(&knot_acl::ReadGrant::internal(repo.clone()))
            .next_subject_number(&knot_record::ticket::ticket_collection()),
        Resolved::Ready(knot_types::SubjectNumber::new(4)),
        "#2 and #3 both go because each create must read the number under the lock the other one \
            bumped"
    );

    let (left, right) = tokio::join!(
        ticket.set_state(&world.stranger, &kelp, &kelp_v1, TicketState::Closed),
        ticket.set_state(&world.member, &kelp, &kelp_v1, TicketState::Closed),
    );
    let mut statuses = [left.0, right.0];
    statuses.sort();
    assert_eq!(
        statuses,
        [StatusCode::OK, StatusCode::CONFLICT],
        "one close oughtta be stored and the other ought to read it under the lock: {} / {}",
        left.1,
        right.1
    );
    let settled = ok(record_at(&world, &repo, &kelp, None).await);
    assert_eq!(
        settled["value"]["state"], CLOSED,
        "the close that won the race is the state that stands"
    );
}

fn ticket_body_bytes(world: &World, actor: &Actor, title: &str, text: &str) -> u64 {
    let prose = knot_record::Prose::new(
        knot_record::ticket::TicketTitle::new(title).unwrap(),
        Some(knot_record::ticket::MarkdownBody::new(text).unwrap()),
    );
    let record = knot_record::ticket::TicketRecord::new(
        prose,
        knot_record::ticket::TicketState::Open,
        None,
        None,
        None,
        None,
        None,
        world.state.now(),
        actor.did.clone(),
    )
    .unwrap();
    record.body().unwrap().as_bytes().len() as u64
}

#[tokio::test]
async fn social_budget_429s_over_serving_bytes_and_edits_or_deletes_free_them() {
    let probe = World::new();
    probe.grandfather(MEMBER_HOST);
    let probed = create_registered_repo(&probe, "anemone").await;
    let manifest_bytes = match probe
        .state
        .social
        .of(&knot_acl::ReadGrant::internal(probed.clone()))
        .serving_bytes()
    {
        Resolved::Ready(bytes) => bytes.get(),
        Resolved::Warming => panic!("social projection is warm after create"),
    };
    let opened_bytes = ticket_body_bytes(&probe, &probe.member, "kelp", "a forest");
    let edited_bytes = ticket_body_bytes(&probe, &probe.member, "kelp", "kelp forest");
    assert!(opened_bytes < edited_bytes);

    let world = World::with_social_budget(knot_resource::SocialBudgetBytes::new(
        manifest_bytes + edited_bytes,
    ));
    world.grandfather(MEMBER_HOST);
    let repo = create_registered_repo(&world, "anemone").await;

    let ticket = Ticket::on(&world, &repo);
    let (uri, v1) = ticket.opened(&world.member, "kelp").await;
    let edited = ok(ticket.edit(&world.member, &uri, &v1, "kelp").await);
    let v2 = cid_of(&edited);
    assert_ne!(v1, v2, "a different body mints a different version");

    let rejected = failed(
        ticket.open(&world.member, "kelp", "a forest").await,
        StatusCode::TOO_MANY_REQUESTS,
    );
    assert_eq!(rejected["error"], "RateLimitExceeded");
    assert_eq!(
        rejected["bucket"], "repo-social",
        "The edited version still occupies the budget until it is freed"
    );
    let message = rejected["message"].as_str().unwrap();
    assert!(
        message.contains("serving record text")
            && message.contains("frees the bytes of the version it replaces")
            && !message.contains("pool"),
        "The 429 oughtta explain how to free the bytes: {rejected}"
    );

    ok(ticket.erase(&world.member, &uri, &v2).await);
    let reopened = ok(ticket.open(&world.member, "kelp", "a forest").await);
    assert!(
        reopened["uri"]
            .as_str()
            .unwrap()
            .contains("/org.tangled.track.ticket/"),
        "Erasure frees the bytes of the version it retracts"
    );
}
#[tokio::test]
async fn admission_screens_repo_creation() {
    let closed = World::new();
    let make = || json!({ "name": "anemone" });
    assert_eq!(
        create_status(&closed, &closed.stranger, make()).await,
        StatusCode::FORBIDDEN,
        "A closed knot denies a stranger"
    );

    let open = World::open();
    assert_eq!(
        create_status(&open, &open.stranger, make()).await,
        StatusCode::OK
    );
    assert!(
        matches!(
            open.state.index.resolve_repo(
                &OwnerDid::new(format!("did:web:{STRANGER_HOST}")).unwrap(),
                &RepoRkey::new("anemone").unwrap()
            ),
            Resolved::Ready(Some(_))
        ),
        "An open knot registers the stranger's repo without membership"
    );
}

#[tokio::test]
async fn blocklist_lifecycle() {
    let world = World::open();
    let subject = account(STRANGER_HOST);
    let make = || json!({ "name": "anemone" });

    assert_eq!(
        offer_block(&world, &world.admin, &subject).await,
        StatusCode::OK
    );
    assert!(matches!(
        world.state.index.is_blocked(&account(STRANGER_HOST)),
        Resolved::Ready(true)
    ));
    assert_eq!(
        create_status(&world, &world.stranger, make()).await,
        StatusCode::FORBIDDEN,
        "a banned account cannot create"
    );

    assert_eq!(
        revoke(&world, &world.admin, &block_collection(), &subject).await,
        StatusCode::OK
    );
    assert!(matches!(
        world.state.index.is_blocked(&account(STRANGER_HOST)),
        Resolved::Ready(false)
    ));
    assert_eq!(
        create_status(&world, &world.stranger, make()).await,
        StatusCode::OK,
        "an unban restores creation"
    );

    assert_eq!(
        offer_block(&world, &world.admin, &account(ADMIN_HOST)).await,
        StatusCode::FORBIDDEN,
        "an admin cannot be banned"
    );
    assert_eq!(
        offer_block(&world, &world.stranger, &account(MEMBER_HOST)).await,
        StatusCode::FORBIDDEN,
        "a non-admin cannot ban"
    );
}

#[tokio::test]
async fn member_lifecycle() {
    let world = World::new();
    let member = account(MEMBER_HOST);

    assert_eq!(offer(&world, None, &member).await, StatusCode::OK);
    assert_eq!(
        world.state.index.effective_member(&member),
        Resolved::Ready(true),
        "the knot holds the list, so adding is the whole membership"
    );
    assert_eq!(
        offer(&world, None, &member).await,
        StatusCode::OK,
        "the knot refused a second offer for a member it already added"
    );

    assert_eq!(
        revoke(&world, &world.admin, &member_collection(), &member).await,
        StatusCode::OK
    );
    assert_eq!(
        world.state.index.effective_member(&account(MEMBER_HOST)),
        Resolved::Ready(false),
        "removed member is gone on the very next read"
    );
    assert_eq!(
        revoke(&world, &world.admin, &member_collection(), &member).await,
        StatusCode::OK
    );
}

fn mint_invite(world: &World) -> String {
    let state = world.state();
    let (code, _) = state.invite_codes.mint(&*state.entropy, state.now());
    code
}

async fn redeem(world: &World, actor: &Actor, code: &str) -> StatusCode {
    call(
        world,
        crate::invite_codes::redeem_invite_code,
        actor,
        // derived, never spelled twice: these tests call the handler directly, so
        // a token minted for the wrong nsid would still agree with itself
        &nsid(
            crate::invite_codes::REDEEM_ROUTE
                .strip_prefix("/xrpc/")
                .expect("xrpc route paths are prefixed"),
        ),
        json!({ "code": code }),
    )
    .await
    .status()
}

#[tokio::test]
async fn redeeming_an_invite_link_admits_the_token_issuer_and_spends_the_code() {
    let world = World::new();
    let code = mint_invite(&world);
    let stranger = account(STRANGER_HOST);

    assert_eq!(
        world.state.index.effective_member(&stranger),
        Resolved::Ready(false),
        "the stranger starts outside the knot"
    );
    assert_eq!(redeem(&world, &world.stranger, &code).await, StatusCode::OK);
    assert_eq!(
        world.state.index.effective_member(&stranger),
        Resolved::Ready(true),
        "redeeming admits the account that signed the token, with no acceptance round trip"
    );

    assert_eq!(
        redeem(&world, &world.passerby, &code).await,
        StatusCode::BAD_REQUEST,
        "a spent code mustn't admit a second account"
    );
    assert_eq!(
        world.state.index.effective_member(&account(PASSERBY_HOST)),
        Resolved::Ready(false)
    );
}

#[tokio::test]
async fn an_unknown_code_admits_nobody() {
    let world = World::new();
    assert_eq!(
        redeem(&world, &world.stranger, "not-a-code").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        world.state.index.effective_member(&account(STRANGER_HOST)),
        Resolved::Ready(false)
    );
}

#[tokio::test]
async fn a_link_redeemed_by_a_member_the_admin_had_already_added_is_a_no_op() {
    let world = World::new();
    let member = account(MEMBER_HOST);
    assert_eq!(offer(&world, None, &member).await, StatusCode::OK);

    let code = mint_invite(&world);
    assert_eq!(
        redeem(&world, &world.member, &code).await,
        StatusCode::OK,
        "a redemption by an account already on the grant list must answer ok, not conflict"
    );
    assert_eq!(
        world.state.index.effective_member(&member),
        Resolved::Ready(true)
    );
}

#[tokio::test]
async fn redeeming_twice_as_an_existing_member_is_a_no_op() {
    let world = World::new();
    let first = mint_invite(&world);
    let second = mint_invite(&world);
    assert_eq!(
        redeem(&world, &world.stranger, &first).await,
        StatusCode::OK
    );
    assert_eq!(
        redeem(&world, &world.stranger, &second).await,
        StatusCode::OK,
        "an account already inside stays inside rather than conflicting"
    );
    assert_eq!(
        world.state.index.effective_member(&account(STRANGER_HOST)),
        Resolved::Ready(true)
    );
}

#[tokio::test]
async fn member_offer_auth_outcomes() {
    struct Case {
        headers: HeaderMap,
        subject: &'static str,
        status: StatusCode,
        why: &'static str,
    }

    let world = World::new();
    let knot_repo = world.state.knot_repo.clone();
    let lowercase = {
        let token = mint(&world.admin, &nsid(CREATE_RECORD));
        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("bearer {token}")).unwrap(),
        );
        headers
    };
    let cases = vec![
        Case {
            headers: bearer(&mint(&world.member, &nsid(CREATE_RECORD))),
            subject: "did:web:olaren.dev",
            status: StatusCode::FORBIDDEN,
            why: "a non-admin can't offer membership",
        },
        Case {
            headers: HeaderMap::new(),
            subject: "did:web:olaren.dev",
            status: StatusCode::UNAUTHORIZED,
            why: "a request without a token is unauthorized",
        },
        Case {
            headers: bearer(&mint(&world.admin, &nsid(CREATE_RECORD))),
            subject: "not-a-did",
            status: StatusCode::BAD_REQUEST,
            why: "a record key that isn't a DID is rejected before the grant runs",
        },
        Case {
            headers: lowercase,
            subject: "did:web:olaren.dev",
            status: StatusCode::OK,
            why: "the bearer scheme is matched case-insensitively per RFC 7235",
        },
    ];

    let world_ref = &world;
    futures::stream::iter(cases)
        .for_each(|case| {
            let knot_repo = knot_repo.clone();
            async move {
                let payload = match AccountDid::new(case.subject) {
                    Ok(subject) => grant_body(&knot_repo, &member_collection(), &subject),
                    Err(_) => json!({
                        "repo": knot_repo,
                        "collection": member_collection(),
                        "rkey": case.subject,
                        "record": {
                            "$type": member_collection(),
                            "createdAt": "2026-09-11T00:00:00Z",
                        },
                    }),
                };
                let status = into_response(
                    crate::social::create_record(
                        world_ref.state(),
                        case.headers,
                        crate::Method::from_nsid(CREATE_RECORD),
                        body(payload).into(),
                    )
                    .await,
                )
                .status();
                assert_eq!(status, case.status, "{}", case.why);
            }
        })
        .await;
}

#[tokio::test]
async fn a_transient_upstream_identity_failure_is_a_503_named_upstream_unavailable() {
    let responder: Responder = Box::new(|_request: &HttpRequest| {
        Ok(HttpResponse {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            headers: http::HeaderMap::new(),
            body: Bytes::new(),
        })
    });
    let (_dir, state) = build_state(responder, true);
    let admin = actor(1, ADMIN_HOST);
    let token = mint(&admin, &nsid(CREATE_RECORD));
    let knot_repo = crate::knot_repo(&state.knot_did).unwrap();
    let response = into_response(
        crate::social::create_record(
            State(state),
            bearer(&token),
            crate::Method::from_nsid(CREATE_RECORD),
            body(grant_body(
                &knot_repo,
                &member_collection(),
                &account(MEMBER_HOST),
            ))
            .into(),
        )
        .await,
    );
    assert_eq!(
        response.status(),
        StatusCode::SERVICE_UNAVAILABLE,
        "transient issuer-doc failure is 503, distinct from a bad token's 401"
    );
    assert_eq!(
        json_of(response).await["error"],
        "UpstreamUnavailable",
        "transient upstream identity failure is named distinctly from a warming projection"
    );
}

#[tokio::test]
async fn concurrent_first_member_adds_converge_to_a_single_cob_object() {
    use knot_cob::CobStore;
    use knot_cobs::MembersCob;
    use knot_git::Repo;

    let world = World::new();
    let first = account("witchcraft.systems");
    let second = account("isabelroses.com");
    let (left, right) = tokio::join!(offer(&world, None, &first), offer(&world, None, &second),);
    assert_eq!(left, StatusCode::OK);
    assert_eq!(right, StatusCode::OK);

    let meta = Repo::open(world.state.meta_path.clone()).unwrap();
    assert_eq!(
        CobStore::new(&meta).list::<MembersCob>().unwrap().len(),
        1,
        "concurrent first adds serialize onto one singleton members COB, never splitting it"
    );
    let hosts = ["witchcraft.systems", "isabelroses.com"];
    hosts.iter().for_each(|host| {
        assert_eq!(
            world.on_grant_list(None, &account(host)),
            Resolved::Ready(true),
            "both concurrent adds wrote to the same grant list, and {host} is on it"
        );
    });
}

#[tokio::test]
async fn re_adding_a_member_under_warming_appends_no_redundant_change() {
    use knot_cob::CobStore;
    use knot_cobs::{Grant, MembersChange, MembersCob};
    use knot_git::Repo;

    let admin = actor(1, ADMIN_HOST);
    let responder = doc_responder(admin.signer.public_key().as_bytes().to_vec(), || {
        StatusCode::OK
    });
    let (_dir, state) = build_state(responder, false);

    let now = state.now();
    let knot_signer = state.secrets.signer(&state.knot_did).unwrap();
    let subject = account(MEMBER_HOST);
    let meta = Repo::open(state.meta_path.clone()).unwrap();
    let created = CobStore::new(&meta)
        .create(
            &knot_cob::CobHome::from(&state.knot_did),
            &MembersChange::Add(Grant {
                subject: subject.clone(),
                added_by: account(ADMIN_HOST),
                created_at: now,
            }),
            &knot_signer,
            now,
        )
        .unwrap();

    let token = mint(&admin, &nsid(CREATE_RECORD));
    let knot_repo = crate::knot_repo(&state.knot_did).unwrap();
    assert_eq!(
        into_response(
            crate::social::create_record(
                State(Arc::clone(&state)),
                bearer(&token),
                crate::Method::from_nsid(CREATE_RECORD),
                body(grant_body(&knot_repo, &member_collection(), &subject)).into(),
            )
            .await
        )
        .status(),
        StatusCode::OK
    );

    let meta = Repo::open(state.meta_path.clone()).unwrap();
    let delta = CobStore::new(&meta)
        .changes_since::<MembersCob>(created.object, Some(created.tip))
        .unwrap();
    assert!(
        delta.changes.is_empty(),
        "re-adding existing member doesn't append change, even while projection is warming"
    );
}

#[tokio::test]
async fn create_mints_a_did_plc_repo_and_refuses_a_duplicate_name() {
    let world = member_world();

    let repo_did = create_registered_repo(&world, "anemone").await;
    assert!(
        repo_did.as_str().starts_with("did:plc:"),
        "knot minted a did:plc identity for the repo"
    );
    assert!(
        world.layout.open(&repo_did).is_ok(),
        "bare repo exists on disk under its minted DID"
    );
    assert_eq!(
        world.state.secrets.len(),
        1,
        "only the shared knot key is sealed"
    );

    assert_eq!(
        create_status(&world, &world.member, json!({ "name": "anemone" })).await,
        StatusCode::CONFLICT,
        "a second repo of the same name is refused, never silently overwritten"
    );
    assert_eq!(
        resolve(&world, &RepoName::new("anemone").unwrap()),
        Resolved::Ready(Some(repo_did.clone())),
        "the original repo still owns the name"
    );
    assert!(
        world.layout.open(&repo_did).is_ok(),
        "the original repo is untouched on disk"
    );
}

async fn create_private_repo_helper(world: &World, name: &str) -> RepoDid {
    assert_eq!(
        create_status(
            world,
            &world.member,
            json!({ "name": name, "private": true })
        )
        .await,
        StatusCode::OK
    );
    match resolve(world, &RepoName::new(name).unwrap()) {
        Resolved::Ready(Some(did)) => did,
        other => panic!("Private repo {name} wasn't registered: {other:?}"),
    }
}

async fn plainly(response: Response) -> (StatusCode, Vec<u8>) {
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, bytes.to_vec())
}

fn ghost() -> RepoDid {
    RepoDid::new("did:plc:aaaaaaaaaaaaaaaaaaaaaaaa").unwrap()
}

fn probed(
    what: &'static str,
    (status, body): (StatusCode, serde_json::Value),
) -> (&'static str, StatusCode, Vec<u8>) {
    (what, status, serde_json::to_vec(&body).unwrap())
}

async fn write_probes(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
) -> Vec<(&'static str, StatusCode, Vec<u8>)> {
    let ticket = Ticket::on(world, repo)
        .open(actor, "kelp", "a forest")
        .await;
    let grant = on_repo(
        world,
        crate::social::create_record,
        actor,
        &nsid(CREATE_RECORD),
        repo,
        grant_body(repo, &collaborator_collection(), &world.passerby.did),
    )
    .await;
    let erased = on_repo(
        world,
        crate::social::delete_record,
        actor,
        &nsid(DELETE_RECORD),
        repo,
        json!({ "repo": repo, "collection": COLLABORATOR, "rkey": world.passerby.did.as_str() }),
    )
    .await;
    let (status, body) = plainly(
        call(
            world,
            crate::repos::delete_repo,
            actor,
            &nsid(DELETE),
            json!({ "repo": repo }),
        )
        .await,
    )
    .await;
    vec![
        probed("ticket", ticket),
        probed("collaborator add", grant),
        probed("collaborator remove", erased),
        ("delete repo", status, body),
    ]
}

#[tokio::test]
async fn writes_to_a_private_repo_answer_a_stranger_like_a_missing_repo() {
    let world = member_world();
    let private = create_private_repo_helper(&world, "barnacle").await;
    for actor in [&world.stranger, &world.admin, &world.passerby] {
        let missing = write_probes(&world, actor, &ghost()).await;
        let hidden = write_probes(&world, actor, &private).await;
        assert_eq!(
            hidden, missing,
            "{} can tell a private repo from a missing one",
            actor.did
        );
    }
    let anonymous = |repo: RepoDid| {
        let world = &world;
        async move {
            plainly(into_response(
                crate::social::create_record(
                    world.state(),
                    HeaderMap::new(),
                    crate::Method::from_nsid(CREATE_RECORD),
                    body(json!({
                        "repo": repo,
                        "collection": TICKET,
                        "record": ticket_record(&repo, "kelp", "a forest"),
                    }))
                    .into(),
                )
                .await,
            ))
            .await
        }
    };
    assert_eq!(anonymous(private.clone()).await, anonymous(ghost()).await);
    assert!(
        world.layout.open(&private).is_ok(),
        "a stranger's delete left the private repo alone"
    );
}

#[tokio::test]
async fn only_the_owner_and_collaborators_contribute_to_a_private_repo() {
    let world = member_world();
    let private = create_private_repo_helper(&world, "barnacle").await;
    let ticket = Ticket::on(&world, &private);
    assert_eq!(
        set_policy_as(&world, &world.member, &private, ContributionPolicy::Anyone).await,
        StatusCode::OK
    );
    assert_eq!(
        ticket.open(&world.stranger, "kelp", "a forest").await.0,
        StatusCode::NOT_FOUND,
        "an open contribution policy doesn't let outsiders in"
    );
    ok(ticket.open(&world.member, "kelp", "a forest").await);
    assert_eq!(
        offer_collaborator_as(&world, &world.member, &private, &world.passerby.did).await,
        StatusCode::OK
    );
    ok(ticket.open(&world.passerby, "reef", "a shelf").await);
}

#[tokio::test]
async fn a_public_repo_still_answers_a_stranger_who_cannot_write_to_it() {
    let world = member_world();
    let public = create_registered_repo(&world, "anemone").await;
    let (status, _) = write_probes(&world, &world.passerby, &public)
        .await
        .into_iter()
        .find_map(|(what, status, body)| (what == "delete repo").then_some((status, body)))
        .unwrap();
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn deleting_a_repo_drops_its_blob_view() {
    let world = member_world();
    let repo = create_registered_repo(&world, "anemone").await;
    let git = world
        .state
        .repos
        .open(&knot_acl::ReadGrant::internal(repo.clone()))
        .unwrap();
    world.state.blobs.get(&git, &repo).unwrap();
    assert!(world.state.blobs.holds(&repo));
    assert_eq!(
        as_member(
            &world,
            crate::repos::delete_repo,
            &nsid(DELETE),
            json!({ "repo": repo })
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert!(!world.state.blobs.holds(&repo));
}

#[tokio::test]
async fn create_and_reserve_reject_bad_identities() {
    let world = member_world();

    assert_eq!(
        create_status(
            &world,
            &world.member,
            json!({ "name": "a", "did": "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa" })
        )
        .await,
        StatusCode::BAD_REQUEST,
        "a did:plc can't be brought; the knot mints those itself"
    );

    assert_eq!(
        create_status(
            &world,
            &world.member,
            json!({ "name": "evil", "did": format!("did:web:{KNOT_HOST}") })
        )
        .await,
        StatusCode::BAD_REQUEST,
        "the knot's own DID as a repoDid is a client error instead of a 500"
    );
    assert_eq!(
        world.state.index.effective_member(&account(MEMBER_HOST)),
        Resolved::Ready(true),
        "the meta-repo is intact"
    );

    assert_eq!(
        create_status(
            &world,
            &world.member,
            json!({ "name": "uni", "did": "did:web:uni.olaren.dev" })
        )
        .await,
        StatusCode::BAD_REQUEST,
        "a did:web create without a prior reserveKey is refused"
    );
    assert_eq!(
        resolve(&world, &RepoName::new("uni").unwrap()),
        Resolved::Ready(None),
        "nothing was registered for the unproven did:web"
    );

    assert_eq!(
        reserve_status(
            &world,
            &world.member,
            &RepoDid::new(format!("did:web:{KNOT_HOST}")).unwrap(),
        )
        .await,
        StatusCode::BAD_REQUEST,
        "the knot's own DID cannot have a repo key reserved against it"
    );

    let unpublished = RepoDid::new("did:web:conch.olaren.dev").unwrap();
    assert_eq!(
        reserve_status(&world, &world.member, &unpublished).await,
        StatusCode::OK
    );
    let impostor = knot_types::crypto::multikey(0xe7, signer(99).public_key().as_bytes());
    world.publish_repo_doc("conch.olaren.dev", &impostor);
    assert_eq!(
        create_status(
            &world,
            &world.member,
            json!({ "name": "conch", "did": &unpublished })
        )
        .await,
        StatusCode::BAD_REQUEST,
        "a did:web whose document publishes a different key fails the control proof"
    );
    assert!(
        world.layout.open(&unpublished).is_err(),
        "the repo was never created on disk"
    );

    let victim = RepoDid::new("did:web:victim.olaren.dev").unwrap();
    let reserved = reserve_repo_key(&world, &victim).await;
    assert_eq!(
        reserve_repo_key(&world, &victim).await,
        reserved,
        "re-reserving returns the same key so an already-published document stays valid"
    );
    assert_eq!(
        create_status(
            &world,
            &world.admin,
            json!({ "name": "victim", "did": &victim })
        )
        .await,
        StatusCode::BAD_REQUEST,
        "only the account that reserved the did:web may create it"
    );
    assert!(
        world.layout.open(&victim).is_err(),
        "the hijack attempt created no repo on disk"
    );

    let before = world.state.secrets.len();
    assert_eq!(
        create_status(
            &world,
            &world.member,
            json!({ "name": "doomed", "defaultBranch": "bad..name" })
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        world.state.secrets.len(),
        before,
        "an invalid branch is rejected before any key is minted, sealed, or DID submitted"
    );
}

#[tokio::test]
async fn a_byo_did_web_repo_is_accepted_and_its_key_is_returned() {
    let world = member_world();
    let did = "did:web:nautilus.olaren.dev";
    let reserved_key = reserve_repo_key(&world, &RepoDid::new(did).unwrap()).await;

    let response = as_member(
        &world,
        crate::repos::create_repo,
        &nsid(CREATE),
        json!({ "name": "nautilus", "did": did }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let output = json_of(response).await;
    assert_eq!(output["did"].as_str(), Some(did));

    let repo_did = RepoDid::new(did).unwrap();
    assert!(
        world.layout.open(&repo_did).is_ok(),
        "bring-your-own did:web repo is on disk"
    );
    let knot_public = world
        .state
        .secrets
        .public_key(&world.state.knot_did)
        .unwrap();
    let expected_key = knot_types::crypto::multikey(0xe7, knot_public.as_bytes());
    assert_eq!(
        expected_key, reserved_key,
        "reserve returns the knot key the owner publishes in their did:web document"
    );
    assert_eq!(
        output["key"].as_str(),
        Some(expected_key.as_str()),
        "create returns the knot-held key the owner published in their own did:web document"
    );

    assert_eq!(
        on_repo(
            &world,
            crate::social::create_record,
            &world.member,
            &nsid(CREATE_RECORD),
            &repo_did,
            grant_body(
                &repo_did,
                &collaborator_collection(),
                &account("witchcraft.systems")
            ),
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        world
            .state
            .index
            .effective_collaborator(&repo_did, &account("witchcraft.systems")),
        Resolved::Ready(true),
        "the collaborator COB signed by the knot-held repo key lands and is visible"
    );

    let squid = "did:web:squid.olaren.dev";
    let victim = RepoDid::new(squid).unwrap();
    world.layout.create(&victim).unwrap();
    reserve_repo_key(&world, &victim).await;
    assert_eq!(
        create_status(
            &world,
            &world.member,
            json!({ "name": "anemone", "did": squid })
        )
        .await,
        StatusCode::CONFLICT
    );
    assert!(
        world.layout.open(&victim).is_ok(),
        "a colliding create mustn't delete the repository already on disk"
    );
}

async fn byo_repo(world: &World, did: &RepoDid, name: &str, private: bool) {
    reserve_repo_key(world, did).await;
    assert_eq!(
        create_status(
            world,
            &world.member,
            json!({ "name": name, "did": did, "private": private })
        )
        .await,
        StatusCode::OK
    );
}

async fn delete_as_member(world: &World, did: &RepoDid) {
    let response = as_member(
        world,
        crate::repos::delete_repo,
        &nsid(DELETE),
        json!({ "repo": did }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
}

async fn assert_reuse_refused(world: &World, did: &RepoDid, name: &str) {
    let reserved = reserve_status(world, &world.member, did).await;
    let created = create_status(world, &world.member, json!({ "name": name, "did": did })).await;
    assert_eq!(
        (reserved, created),
        (StatusCode::CONFLICT, StatusCode::CONFLICT),
        "reserveKey and createRepo must both refuse {did}"
    );
    assert!(
        world.layout.open(did).is_err(),
        "a refused create leaves nothing on disk"
    );
}

#[tokio::test]
async fn a_deleted_repo_did_is_never_reserved_or_created_again() {
    let world = member_world();
    for (host, private) in [
        ("nautilus.olaren.dev", false),
        ("argonaut.olaren.dev", true),
    ] {
        let did = RepoDid::new(format!("did:web:{host}")).unwrap();
        byo_repo(&world, &did, "shell", private).await;
        delete_as_member(&world, &did).await;
        assert_reuse_refused(&world, &did, "shell").await;
    }
}

#[tokio::test]
async fn old_public_tombstones_still_prevent_did_reuse() {
    let world = member_world();
    let did = RepoDid::new("did:web:nautilus.olaren.dev").unwrap();
    let meta = world.state.repos.open_meta(&world.state.knot_did).unwrap();
    crate::plc::record_deletion(&meta, &did, world.state.atproto.now()).unwrap();
    assert_eq!(world.state.index.was_deleted(&did), Resolved::Ready(false));
    assert_reuse_refused(&world, &did, "shell").await;
}

#[tokio::test]
async fn a_fresh_did_and_a_minted_one_still_create_after_a_delete() {
    let world = member_world();
    let gone = RepoDid::new("did:web:nautilus.olaren.dev").unwrap();
    byo_repo(&world, &gone, "shell", true).await;
    delete_as_member(&world, &gone).await;

    byo_repo(
        &world,
        &RepoDid::new("did:web:argonaut.olaren.dev").unwrap(),
        "other",
        true,
    )
    .await;
    let minted = create_registered_repo(&world, "shell").await;
    assert_ne!(minted, gone, "the name is free again, under a new did");
}

#[tokio::test]
async fn create_posts_the_genesis_at_birth() {
    let repo = minted_repo(PlcFake::default()).await;
    let snapshot = repo.fake.lock();
    assert_eq!(snapshot.ops.len(), 1);
    assert_eq!(snapshot.ops[0].0, repo.did.as_str());
    assert!(snapshot.ops[0].1["prev"].is_null());
}

#[tokio::test]
async fn a_rejected_genesis_stays_queued_and_the_queue_lands_it() {
    let repo = minted_repo(PlcFake {
        reject_posts: true,
        ..PlcFake::default()
    })
    .await;
    assert_eq!(
        repo.create_status,
        StatusCode::OK,
        "a directory outage mustn't fail the create; submission is queued"
    );
    {
        let meta = Repo::open(&repo.state.meta_path).unwrap();
        let pending = crate::plc::pending_entries(&meta).unwrap();
        assert_eq!(pending.len(), 1, "the genesis op sits in the pending queue");
        assert_eq!(pending[0].did, repo.did);
    }

    let mut memory = crate::plc::SweepMemory::default();
    repo.fake.lock().reject_posts = false;
    for _ in 0..4 {
        repo.clock.advance(std::time::Duration::from_secs(31));
        crate::plc::sweep_tick(&repo.state, &mut memory, 1).await;
    }

    let snapshot = repo.fake.lock();
    assert_eq!(
        snapshot.post_count, 1,
        "only the genesis should POST; ops: {:?}",
        snapshot.ops
    );
    drop(snapshot);
    assert_eq!(memory.settled.len(), 1, "the document settles");
    let meta = Repo::open(&repo.state.meta_path).unwrap();
    let pending = crate::plc::pending_entries(&meta).unwrap();
    assert!(pending.is_empty(), "queue must drain; entries: {pending:?}");
}
#[tokio::test]
async fn deleting_a_repo_records_the_deactivation_for_get_repo_status() {
    let world = member_world();
    let repo = create_registered_repo(&world, "reef").await;

    let live = repo_status(&world, &repo).await;
    assert_eq!(live["active"], json!(true));
    assert!(live.get("status").is_none());

    as_member(
        &world,
        crate::repos::delete_repo,
        &nsid(DELETE),
        json!({ "repo": repo.as_str() }),
    )
    .await;

    let deleted = repo_status(&world, &repo).await;
    assert_eq!(deleted["did"], json!(repo.as_str()));
    assert_eq!(deleted["active"], json!(false));
    assert_eq!(deleted["status"], json!("deleted"));
}
#[tokio::test]
async fn resolve_by_name_matches_the_rkey_case_sensitively() {
    let admin = actor(1, ADMIN_HOST);
    let key = admin.signer.public_key().as_bytes().to_vec();
    let responder = doc_responder(key, || StatusCode::OK);
    let (_dir, state) = build_state(responder, true);
    let owner = OwnerDid::new(format!("did:web:{ADMIN_HOST}")).unwrap();

    assert_eq!(
        into_response(
            crate::repos::create_repo(
                State(Arc::clone(&state)),
                bearer(&mint(&admin, &nsid(CREATE))),
                crate::Method::from_nsid(CREATE),
                body(json!({ "name": "anemone" })),
            )
            .await
        )
        .status(),
        StatusCode::OK
    );

    assert!(
        crate::forks::resolve_by_name(
            &*state,
            &owner,
            &RepoName::new("anemone").unwrap(),
            &knot_acl::Viewer::anonymous(),
        )
        .is_ok(),
        "the exact rkey resolves"
    );
    assert!(
        crate::forks::resolve_by_name(
            &*state,
            &owner,
            &RepoName::new("Anemone").unwrap(),
            &knot_acl::Viewer::anonymous(),
        )
        .is_err(),
        "rkeys are case-sensitive, so a differently-cased name mustn't resolve at all"
    );
}

#[tokio::test]
async fn reserve_key_refuses_once_the_pending_limit_is_reached() {
    let world = World::with_limits(2, 2);
    world.grandfather(MEMBER_HOST);

    assert_eq!(
        reserve_status(
            &world,
            &world.member,
            &RepoDid::new("did:web:p0.olaren.dev").unwrap(),
        )
        .await,
        StatusCode::OK,
        "first reservation is within the limit"
    );
    assert_eq!(
        reserve_status(
            &world,
            &world.member,
            &RepoDid::new("did:web:p1.olaren.dev").unwrap(),
        )
        .await,
        StatusCode::OK,
        "second reservation reaches the limit"
    );
    assert_eq!(
        reserve_status(
            &world,
            &world.member,
            &RepoDid::new("did:web:p2.olaren.dev").unwrap(),
        )
        .await,
        StatusCode::TOO_MANY_REQUESTS,
        "member cannot grow the sealed store without bound past the pending-reservation limit"
    );
}

#[tokio::test]
async fn one_account_cannot_exhaust_the_global_reservation_budget() {
    let world = World::with_limits(256, 2);
    world.grandfather(MEMBER_HOST);

    let world_ref = &world;
    futures::stream::iter([
        RepoDid::new("did:web:m0.olaren.dev").unwrap(),
        RepoDid::new("did:web:m1.olaren.dev").unwrap(),
    ])
    .for_each(|did| async move {
        assert_eq!(
            reserve_status(world_ref, &world_ref.member, &did).await,
            StatusCode::OK
        );
    })
    .await;
    assert_eq!(
        reserve_status(
            &world,
            &world.member,
            &RepoDid::new("did:web:m2.olaren.dev").unwrap(),
        )
        .await,
        StatusCode::TOO_MANY_REQUESTS,
        "member is held to its per-actor reservation budget"
    );
    assert_eq!(
        reserve_status(
            &world,
            &world.admin,
            &RepoDid::new("did:web:admin0.olaren.dev").unwrap(),
        )
        .await,
        StatusCode::OK,
        "a different account keeps its own budget while global capacity remains"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_reserve_key_calls_all_succeed() {
    let world = member_world();

    let handles: Vec<_> = (0..24)
        .map(|i| {
            let state = world.state();
            let token = mint(&world.member, &nsid(RESERVE));
            let payload = body(json!({ "repo": format!("did:web:r{i}.olaren.dev") }));
            tokio::spawn(async move {
                into_response(
                    crate::repos::reserve_key(
                        state,
                        bearer(&token),
                        crate::Method::from_nsid(RESERVE),
                        payload,
                    )
                    .await,
                )
                .status()
            })
        })
        .collect();

    futures::future::join_all(handles)
        .await
        .into_iter()
        .for_each(|result| {
            assert_eq!(
                result.unwrap(),
                StatusCode::OK,
                "concurrent reserveKey mustn't race the in-memory reservation map"
            )
        });
}

#[tokio::test]
async fn collaborator_lifecycle() {
    let world = member_world();
    let repo_did = create_registered_repo(&world, "scallop").await;
    let collaborator = account(STRANGER_HOST);
    let repo = Some(&repo_did);

    assert_eq!(offer(&world, repo, &collaborator).await, StatusCode::OK);
    assert_eq!(
        world
            .state
            .index
            .effective_collaborator(&repo_did, &collaborator),
        Resolved::Ready(true)
    );
    assert_eq!(
        revoke_collaborator(&world, &world.member, &repo_did, &collaborator).await,
        StatusCode::OK
    );
    assert_eq!(
        world
            .state
            .index
            .effective_collaborator(&repo_did, &collaborator),
        Resolved::Ready(false),
        "removed collaborator is gone on the very next read"
    );
    assert_eq!(
        revoke_collaborator(&world, &world.member, &repo_did, &collaborator).await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn repo_management_is_owner_or_collaborator_gated() {
    let world = member_world();
    let repo_did = create_registered_repo(&world, "squid").await;

    assert_eq!(
        offer_collaborator_as(&world, &world.admin, &repo_did, &account("isabelroses.com")).await,
        StatusCode::FORBIDDEN,
        "collaborator management is the repo owner's right instead of a knot admin's"
    );
    assert_eq!(
        set_default_branch_as(
            &world,
            &world.stranger,
            &repo_did,
            &BranchName::new("trunk").unwrap()
        )
        .await,
        StatusCode::FORBIDDEN,
        "a stranger can't move the default branch"
    );
    assert_eq!(
        as_stranger(
            &world,
            crate::branches::delete_branch,
            &nsid(DELETE_BRANCH),
            json!({ "repo": repo_did, "branch": "trunk" })
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "a stranger cannot delete a branch"
    );
    assert_eq!(
        as_stranger(
            &world,
            crate::repos::delete_repo,
            &nsid(DELETE),
            json!({ "repo": repo_did })
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "neither owner nor a knot admin, so delete is refused"
    );

    assert_eq!(
        rename_repo_as(
            &world,
            &world.stranger,
            &repo_did,
            &RepoRkey::new("stolen").unwrap(),
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        world.state.index.rkey_of(&repo_did),
        Resolved::Ready(Some(RepoRkey::new("squid").unwrap())),
        "the canonical rkey is untouched by the rejected rename"
    );

    world.grandfather_collaborator(&repo_did, STRANGER_HOST);
    assert_eq!(
        rename_repo_as(
            &world,
            &world.stranger,
            &repo_did,
            &RepoRkey::new("periwinkle").unwrap(),
        )
        .await,
        StatusCode::FORBIDDEN,
        "a rename is a manifest write now, and the manifest is the owner's alone"
    );
    assert_eq!(
        rename_repo_as(
            &world,
            &world.member,
            &repo_did,
            &RepoRkey::new("periwinkle").unwrap(),
        )
        .await,
        StatusCode::OK,
        "the owner renames through the manifest"
    );
}

#[tokio::test]
async fn the_owner_moves_the_default_branch() {
    let world = member_world();
    let repo_did = create_registered_repo(&world, "mussel").await;

    assert_eq!(
        set_default_branch_as(
            &world,
            &world.member,
            &repo_did,
            &BranchName::new("trunk").unwrap()
        )
        .await,
        StatusCode::OK
    );

    let repo = world.layout.open(&repo_did).unwrap();
    assert_eq!(
        repo.default_branch()
            .ok()
            .map(|name| name.as_str().to_string()),
        Some("trunk".to_string()),
        "HEAD now points at the requested branch"
    );
}

#[tokio::test]
async fn the_manifest_moves_a_repos_spindle_in_the_index() {
    let world = member_world();
    let repo_did = create_registered_repo(&world, "mussel").await;
    let spindle = |name: &str| ServiceDid::new(format!("did:web:{name}.test")).unwrap();
    let named = |world: &World| world.state.index.spindle_of(&repo_did);

    assert_eq!(named(&world), Resolved::Ready(None));
    for next in [Some("ci"), Some("other"), None] {
        let (status, _) = put_manifest_as(&world, &world.member, &repo_did, |record| match next {
            Some(name) => record["spindle"] = json!(spindle(name)),
            None => {
                record.as_object_mut().unwrap().remove("spindle");
            }
        })
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(named(&world), Resolved::Ready(next.map(spindle)));
    }
}

#[tokio::test]
async fn a_push_event_claimed_before_a_spindle_switch_never_goes_out() {
    let world = member_world();
    let repo_did = create_registered_repo(&world, "mussel").await;
    let spindle = |name: &str| ServiceDid::new(format!("did:web:{name}.test")).unwrap();
    let name_spindle = |name: &'static str| {
        put_manifest_as(&world, &world.member, &repo_did, move |record| {
            record["spindle"] = json!(spindle(name))
        })
    };
    assert_eq!(name_spindle("ci").await.0, StatusCode::OK);
    let event = json!({"event": {"ref": "refs/heads/main"}});
    let outbox = &world.state.outbox;
    drop(outbox.enqueue_all(
        &spindle("ci"),
        &repo_did,
        vec![("refs/heads/main".to_string(), event)],
        world.state.now(),
    ));
    let claimed = outbox.claim_due(std::time::Instant::now(), world.state.now());
    assert_eq!(claimed.len(), 1);

    assert_eq!(name_spindle("other").await.0, StatusCode::OK);
    crate::outbox::attempt(Arc::clone(&world.state), claimed[0].clone()).await;
    assert!(
        outbox.queued().is_empty(),
        "the old spindle's event is dropped rather than delivered or retried"
    );
}

#[tokio::test]
async fn a_ban_takes_its_account_off_every_repo_it_can_even_past_one_that_fails() {
    let world = member_world();
    let mut repos = Vec::new();
    for name in ["kelp", "reef", "tide"] {
        let repo = create_registered_repo(&world, name).await;
        world.grandfather_collaborator(&repo, STRANGER_HOST);
        repos.push(repo);
    }
    // the cascade walks repos in did order. repos[0] is the one that fails
    repos.sort();
    let broken = &repos[0];
    let git = world.layout.open(broken).unwrap();
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    knot_cob::CobStore::new(&git)
        .create(
            &knot_cob::CobHome::from(broken),
            &CollaboratorsChange::Add(world.migrated(MEMBER_HOST)),
            &signer,
            UnixSeconds::new(1_000),
        )
        .unwrap();

    let banned = account(STRANGER_HOST);
    let ban = crate::blocklist::ban_account(&world.state, banned.clone(), world.admin.did.clone());
    assert!(ban.await.is_err(), "the repo it couldn't write is reported");
    for repo in &repos[1..] {
        assert_eq!(
            world.on_grant_list(Some(repo), &banned),
            Resolved::Ready(false),
            "a repo after the one that failed still loses the banned collaborator"
        );
    }
}

#[tokio::test]
async fn a_ban_whose_cascade_never_ran_is_finished_later() {
    let world = member_world();
    let repo = create_registered_repo(&world, "kelp").await;
    world.grandfather_collaborator(&repo, STRANGER_HOST);
    let banned = account(STRANGER_HOST);
    // the ban is committed, but the removal never ran, like after a restart
    world.append::<knot_cobs::BlocklistCob>(
        None,
        &knot_cobs::BlocklistChange::Add(world.migrated(STRANGER_HOST)),
    );
    world.state.index.refresh_blocklist().unwrap();
    assert_eq!(
        world.on_grant_list(Some(&repo), &banned),
        Resolved::Ready(true)
    );

    crate::blocklist::finish_bans(&world.state).await.unwrap();
    assert_eq!(
        world.on_grant_list(Some(&repo), &banned),
        Resolved::Ready(false)
    );
}

#[tokio::test]
async fn create_repo_registers_the_spindle_it_names() {
    let world = member_world();
    let spindle = ServiceDid::new("did:web:ci.test").unwrap();
    assert_eq!(
        as_member(
            &world,
            crate::repos::create_repo,
            &nsid(CREATE),
            json!({ "name": "mussel", "spindle": spindle })
        )
        .await
        .status(),
        StatusCode::OK
    );
    let Resolved::Ready(Some(did)) = resolve(&world, &RepoName::new("mussel").unwrap()) else {
        panic!("mussel wasn't registered");
    };
    assert_eq!(
        world.state.index.spindle_of(&did),
        Resolved::Ready(Some(spindle))
    );
}

#[tokio::test]
async fn set_default_branch_rejections() {
    use knot_cob::CobStore;
    use knot_cobs::{CollaboratorsChange, Grant};
    use knot_git::RefUpdate;
    use knot_types::RefName;

    let world = member_world();
    let repo_did = create_registered_repo(&world, "mussel").await;

    let git = world.layout.open(&repo_did).unwrap();
    let now = world.state.now();
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    let created = CobStore::new(&git)
        .create(
            &knot_cob::CobHome::from(&repo_did),
            &CollaboratorsChange::Add(Grant {
                subject: account("olaren.dev"),
                added_by: account("olaren.dev"),
                created_at: now,
            }),
            &signer,
            now,
        )
        .unwrap();
    git.update_ref(&RefUpdate::Create {
        name: RefName::new("refs/heads/main").unwrap(),
        new: created.tip.oid(),
    })
    .unwrap();

    let (live, from) = live_manifest(&world, &repo_did).await;
    let ghost_repo = RepoDid::new("did:web:squid.oyster.cafe").unwrap();
    assert_eq!(
        put_as(
            &world,
            &world.member,
            &ghost_repo,
            &manifest_collection(),
            manifest_rkey(),
            json!({ "swapRecord": from }),
            live,
        )
        .await
        .0,
        StatusCode::NOT_FOUND,
        "we'll reject a repo DID that this knot doesn't host"
    );
    assert_eq!(
        set_default_branch_as(
            &world,
            &world.member,
            &repo_did,
            &BranchName::new("ghost").unwrap()
        )
        .await,
        StatusCode::NOT_FOUND,
        "a populated repo rejects a default pointing at a branch that doesn't exist"
    );
}

#[tokio::test]
async fn delete_branch_removes_a_branch_and_refuses_the_default() {
    use knot_cob::CobStore;
    use knot_cobs::{CollaboratorsChange, Grant};
    use knot_git::RefUpdate;
    use knot_types::RefName;

    let world = member_world();
    let repo_did = create_registered_repo(&world, "periwinkle").await;
    let git = world.layout.open(&repo_did).unwrap();
    let now = world.state.now();
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    let created = CobStore::new(&git)
        .create(
            &knot_cob::CobHome::from(&repo_did),
            &CollaboratorsChange::Add(Grant {
                subject: account("olaren.dev"),
                added_by: account("olaren.dev"),
                created_at: now,
            }),
            &signer,
            now,
        )
        .unwrap();
    let oid = created.tip.oid();
    ["refs/heads/main", "refs/heads/trunk"]
        .into_iter()
        .for_each(|name| {
            git.update_ref(&RefUpdate::Create {
                name: RefName::new(name).unwrap(),
                new: oid,
            })
            .unwrap();
        });
    git.set_head(&knot_types::BranchName::new("main").unwrap())
        .unwrap();

    assert_eq!(
        as_member(
            &world,
            crate::branches::delete_branch,
            &nsid(DELETE_BRANCH),
            json!({ "repo": repo_did, "branch": "trunk" })
        )
        .await
        .status(),
        StatusCode::OK,
        "a non-default branch is deleted"
    );
    assert!(
        git.find_ref(&RefName::new("refs/heads/trunk").unwrap())
            .unwrap()
            .is_none(),
        "trunk is gone"
    );
    assert_eq!(
        as_member(
            &world,
            crate::branches::delete_branch,
            &nsid(DELETE_BRANCH),
            json!({ "repo": repo_did, "branch": "main" })
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST,
        "the current default branch cannot be deleted"
    );
}

#[tokio::test]
async fn a_delete_token_addressed_to_the_repo_works_once_and_for_that_repo_only() {
    use knot_cob::CobStore;
    use knot_git::RefUpdate;
    use knot_types::RefName;

    let world = member_world();
    let repo = create_registered_repo(&world, "cowrie").await;
    let other = create_registered_repo(&world, "conch").await;
    let git = world.layout.open(&repo).unwrap();
    let now = world.state.now();
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    let created = CobStore::new(&git)
        .create(
            &knot_cob::CobHome::from(&repo),
            &CollaboratorsChange::Add(Grant {
                subject: account("olaren.dev"),
                added_by: account("olaren.dev"),
                created_at: now,
            }),
            &signer,
            now,
        )
        .unwrap();
    ["refs/heads/main", "refs/heads/trunk"]
        .into_iter()
        .for_each(|name| {
            git.update_ref(&RefUpdate::Create {
                name: RefName::new(name).unwrap(),
                new: created.tip.oid(),
            })
            .unwrap();
        });
    git.set_head(&knot_types::BranchName::new("main").unwrap())
        .unwrap();
    let addressed_to = |repo: &RepoDid, method: &str| {
        mint_for(
            &world.member,
            &nsid(method),
            &ServiceDid::new(repo.as_str()).unwrap(),
        )
    };
    let trunk = json!({ "repo": repo, "branch": "trunk" });

    let elsewhere = addressed_to(&other, DELETE_BRANCH);
    assert_eq!(
        with_token(
            &world,
            crate::branches::delete_branch,
            DELETE_BRANCH,
            &elsewhere,
            trunk.clone()
        )
        .await,
        StatusCode::UNAUTHORIZED,
        "a token addressed to another repo deletes nothing here"
    );
    let token = addressed_to(&repo, DELETE_BRANCH);
    assert_eq!(
        with_token(
            &world,
            crate::branches::delete_branch,
            DELETE_BRANCH,
            &token,
            trunk.clone()
        )
        .await,
        StatusCode::OK
    );
    assert!(
        git.find_ref(&RefName::new("refs/heads/trunk").unwrap())
            .unwrap()
            .is_none()
    );
    assert_eq!(
        with_token(
            &world,
            crate::branches::delete_branch,
            DELETE_BRANCH,
            &token,
            trunk
        )
        .await,
        StatusCode::UNAUTHORIZED,
        "the same token can't be sent twice"
    );

    let token = addressed_to(&repo, DELETE);
    assert_eq!(
        with_token(
            &world,
            crate::repos::delete_repo,
            DELETE,
            &token,
            json!({ "repo": repo })
        )
        .await,
        StatusCode::OK
    );
    assert!(!matches!(
        world.state.index.owner_of(&repo),
        Resolved::Ready(Some(_))
    ));
    assert!(matches!(
        world.state.index.owner_of(&other),
        Resolved::Ready(Some(_))
    ));
}

#[tokio::test]
async fn delete_repo_lifecycle_and_guards() {
    let world = member_world();

    let plain = create_registered_repo(&world, "whelk").await;
    assert_eq!(
        as_member(
            &world,
            crate::repos::delete_repo,
            &nsid(DELETE),
            json!({ "repo": plain })
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert!(
        world.layout.open(&plain).is_err(),
        "bare repo is removed from disk"
    );
    assert_eq!(
        resolve(&world, &RepoName::new("whelk").unwrap()),
        Resolved::Ready(None),
        "repo is deregistered"
    );

    let guarded = create_registered_repo(&world, "conch").await;
    world.publish_pds_record(&RecordRkey::new("conch").unwrap());
    let delete_conch = || json!({ "repo": guarded });
    assert_eq!(
        as_member(
            &world,
            crate::repos::delete_repo,
            &nsid(DELETE),
            delete_conch()
        )
        .await
        .status(),
        StatusCode::CONFLICT,
        "the guard rejects the delete while the repo's declaration record is still on the owner's PDS"
    );
    assert!(
        world.layout.open(&guarded).is_ok(),
        "a refused delete left the repo intact on disk"
    );

    let force_conch = || json!({ "repo": guarded, "force": true });
    assert_eq!(
        as_member(
            &world,
            crate::repos::delete_repo,
            &nsid(DELETE),
            force_conch()
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "force is an admin-only escape hatch instead of the owner's"
    );
    assert_eq!(
        as_admin(
            &world,
            crate::repos::delete_repo,
            &nsid(DELETE),
            force_conch()
        )
        .await
        .status(),
        StatusCode::OK,
        "a knot admin forces the delete past the lingering PDS record"
    );
    assert!(
        world.layout.open(&guarded).is_err(),
        "forced delete removed the repo from disk"
    );
}

#[tokio::test]
async fn rename_alias_lifecycle() {
    let world = member_world();

    let repo_a = create_registered_repo(&world, "alpha").await;
    assert_eq!(
        rename_repo_as(
            &world,
            &world.member,
            &repo_a,
            &RepoRkey::new("alphanew").unwrap()
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        resolve(&world, &RepoName::new("alphanew").unwrap()),
        Resolved::Ready(Some(repo_a.clone())),
        "the new rkey resolves on the very next read"
    );
    assert_eq!(
        resolve(&world, &RepoName::new("alpha").unwrap()),
        Resolved::Ready(Some(repo_a.clone())),
        "the prior rkey keeps resolving as an alias"
    );
    assert_eq!(
        world.state.index.rkey_of(&repo_a),
        Resolved::Ready(Some(RepoRkey::new("alphanew").unwrap())),
        "the new rkey is canonical"
    );

    let repo_a2 = create_registered_repo(&world, "alpha").await;
    assert_ne!(repo_a2, repo_a, "a brand-new repo DID was minted");
    assert_eq!(
        resolve(&world, &RepoName::new("alpha").unwrap()),
        Resolved::Ready(Some(repo_a2.clone())),
        "the reused rkey now resolves to the new repo"
    );
    assert_eq!(
        resolve(&world, &RepoName::new("alphanew").unwrap()),
        Resolved::Ready(Some(repo_a.clone())),
        "the renamed repo keeps its canonical rkey"
    );

    let repo_b = create_registered_repo(&world, "beta").await;
    assert_eq!(
        rename_repo_as(
            &world,
            &world.member,
            &repo_b,
            &RepoRkey::new("alpha").unwrap()
        )
        .await,
        StatusCode::CONFLICT,
        "a rename cannot take the canonical rkey of another live repo"
    );
    assert_eq!(
        resolve(&world, &RepoName::new("alpha").unwrap()),
        Resolved::Ready(Some(repo_a2)),
        "the contested rkey still belongs to its original repo"
    );

    let repo_g = create_registered_repo(&world, "gamma").await;
    assert_eq!(
        rename_repo_as(
            &world,
            &world.member,
            &repo_g,
            &RepoRkey::new("gammanew").unwrap()
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        as_member(
            &world,
            crate::repos::delete_repo,
            &nsid(DELETE),
            json!({ "repo": repo_g })
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert!(
        world.layout.open(&repo_g).is_err(),
        "a renamed repo is deleted through its new rkey"
    );
    assert_eq!(
        resolve(&world, &RepoName::new("gamma").unwrap()),
        Resolved::Ready(None),
        "deletion drops the retained alias along with the repo"
    );

    let ghost = RepoDid::new("did:web:ghost.nel.pet").unwrap();
    let (live, from) = live_manifest(&world, &repo_a).await;
    let mut renamed = live;
    renamed["declaration"]["name"] = json!("kelp");
    assert_eq!(
        put_as(
            &world,
            &world.member,
            &ghost,
            &manifest_collection(),
            manifest_rkey(),
            json!({ "swapRecord": from }),
            renamed,
        )
        .await
        .0,
        StatusCode::NOT_FOUND,
        "renaming a repo this knot doesn't host is 404 instead of 403"
    );
}

#[tokio::test]
async fn a_manifest_write_against_a_warming_registry_is_unavailable_not_forbidden() {
    let admin = actor(1, ADMIN_HOST);
    let responder = doc_responder(admin.signer.public_key().as_bytes().to_vec(), || {
        StatusCode::OK
    });
    let (_dir, state) = build_state(responder, false);

    let ghost = RepoDid::new("did:web:squid.nel.pet").unwrap();
    let token = mint_for(
        &admin,
        &nsid(PUT_RECORD),
        &ServiceDid::new(ghost.as_str()).unwrap(),
    );
    let swap = crate::out::CidString::from(knot_types::dag_cbor_cid(b"warming"));
    assert_eq!(
        into_response(
            crate::social::put_record(
                State(Arc::clone(&state)),
                bearer(&token),
                crate::Method::from_nsid(PUT_RECORD),
                body(json!({
                    "repo": ghost,
                    "collection": MANIFEST,
                    "rkey": "self",
                    "swapRecord": swap,
                    "record": {
                        "$type": MANIFEST,
                        "declaration": { "owner": "did:web:squid.nel.pet", "name": "kelp" },
                        "createdAt": "2026-09-11T00:00:00Z",
                    },
                }))
                .into(),
            )
            .await
        )
        .status(),
        StatusCode::SERVICE_UNAVAILABLE,
        "a warming registry is a retryable 503, never a permanent 403"
    );
}

#[tokio::test]
async fn the_router_sheds_a_pre_auth_flood_from_one_peer() {
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;
    use tower::ServiceExt;

    let world = World::new();
    let app = crate::router(Arc::clone(&world.state));
    let peer = SocketAddr::from(([203, 0, 113, 7], 5555));

    let statuses: Vec<StatusCode> = futures::stream::iter(0..22)
        .then(|_| {
            let app = app.clone();
            async move {
                let mut request = http::Request::builder()
                    .method("POST")
                    .uri(crate::service::RECEIVE_PACK_ROUTE)
                    .body(Body::empty())
                    .unwrap();
                request.extensions_mut().insert(ConnectInfo(peer));
                app.oneshot(request).await.unwrap().status()
            }
        })
        .collect()
        .await;

    assert!(
        statuses[..20]
            .iter()
            .all(|status| *status == StatusCode::UNAUTHORIZED),
        "per-peer burst is admitted and then fails auth on the missing token, got {statuses:?}"
    );
    assert!(
        statuses[20..]
            .iter()
            .all(|status| *status == StatusCode::TOO_MANY_REQUESTS),
        "past the burst the router sheds the flood before it can reach the resolver, got {statuses:?}"
    );
}

#[tokio::test]
async fn the_router_binds_each_route_to_its_matched_method_scope() {
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;
    use tower::ServiceExt;

    let world = World::new();
    let app = crate::router(Arc::clone(&world.state));
    let peer = SocketAddr::from(([203, 0, 113, 23], 5555));

    let knot_repo = world.state.knot_repo.clone();
    let post = |token: String| {
        let mut request = http::Request::builder()
            .method("POST")
            .uri(crate::social::CREATE_RECORD_ROUTE)
            .header(http::header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(
                serde_json::to_vec(&grant_body(
                    &knot_repo,
                    &member_collection(),
                    &account(MEMBER_HOST),
                ))
                .unwrap(),
            ))
            .unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        request
    };

    let matched = mint(&world.admin, &nsid(CREATE_RECORD));
    assert_eq!(
        app.clone().oneshot(post(matched)).await.unwrap().status(),
        StatusCode::OK,
        "a token whose lxm is the route's own method authenticates"
    );

    let sibling = mint(&world.admin, &nsid(PUT_RECORD));
    assert_eq!(
        app.oneshot(post(sibling)).await.unwrap().status(),
        StatusCode::UNAUTHORIZED,
        "a token minted for a sibling method is rejected at the createRecord route"
    );
}

#[tokio::test]
async fn the_http_push_surface_sheds_a_bogus_credential_flood_from_one_peer() {
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use base64::Engine as _;
    use std::net::SocketAddr;
    use tower::ServiceExt;

    let world = member_world();
    let repo = create_registered_repo(&world, "kelp").await;
    let app = crate::router(Arc::clone(&world.state));
    let peer = SocketAddr::from(([203, 0, 113, 11], 5555));
    let credential = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode("git:not-a-service-jwt")
    );

    let statuses: Vec<StatusCode> = futures::stream::iter(0..22)
        .then(|_| {
            let app = app.clone();
            let uri = format!("/{}/git-receive-pack", repo.as_str());
            let credential = credential.clone();
            async move {
                let mut request = http::Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header(http::header::AUTHORIZATION, credential)
                    .body(Body::empty())
                    .unwrap();
                request.extensions_mut().insert(ConnectInfo(peer));
                app.oneshot(request).await.unwrap().status()
            }
        })
        .collect()
        .await;

    assert!(
        statuses[..20]
            .iter()
            .all(|status| *status == StatusCode::UNAUTHORIZED),
        "bogus credentials inside the burst fail authentication, got {statuses:?}"
    );
    assert!(
        statuses[20..]
            .iter()
            .all(|status| *status == StatusCode::TOO_MANY_REQUESTS),
        "past the burst the push surface sheds the flood before it can reach the resolver, got {statuses:?}"
    );
}

#[tokio::test]
async fn health_is_unauthenticated_and_exempt_from_shedding() {
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;
    use tower::ServiceExt;

    let world = World::new();
    let app = crate::router(Arc::clone(&world.state));
    let peer = SocketAddr::from(([203, 0, 113, 9], 5555));
    let health = || {
        let mut request = http::Request::builder()
            .method("GET")
            .uri(crate::service::HEALTH_ROUTE)
            .body(Body::empty())
            .unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        request
    };

    let statuses = futures::future::join_all((0..30).map(|_| {
        let app = app.clone();
        async move { app.oneshot(health()).await.unwrap() }
    }))
    .await;
    assert!(
        statuses
            .iter()
            .all(|response| response.status() == StatusCode::OK),
        "health stays 200 even past the pre-auth burst, got {:?}",
        statuses.iter().map(|r| r.status()).collect::<Vec<_>>()
    );

    let wire = json_of(app.oneshot(health()).await.unwrap()).await;
    assert!(
        wire["version"]
            .as_str()
            .is_some_and(|v| v.starts_with("knot ")),
        "health reports a knot version, got {wire}"
    );
}

mod patch_endpoints {
    use super::*;

    use knot_git::{EntryKind, Identity, NewCommit, RefUpdate, StagedAction, StagedChange};
    use knot_types::{Oid, RefName, UnixSeconds};

    const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

    fn seed_main(world: &World, repo_did: &RepoDid, files: &[(&str, &str)]) -> Oid {
        let repo = world.layout.open(repo_did).unwrap();
        let staged: Vec<StagedChange> = files
            .iter()
            .map(|(path, content)| StagedChange {
                path: knot_types::RepoPath::new(*path).unwrap(),
                action: StagedAction::Put {
                    content: content.as_bytes().to_vec(),
                    kind: EntryKind::Blob,
                },
            })
            .collect();
        let tree = repo
            .write_staged_tree(Oid::from_hex(EMPTY_TREE).unwrap(), &staged)
            .unwrap();
        let nel = Identity {
            name: AuthorName::new("nel"),
            email: Email::new("nel@oyster.cafe"),
            time: UnixSeconds::new(1_000),
            offset_seconds: 0,
        };
        let commit = repo
            .write_commit(&NewCommit {
                tree,
                parents: Vec::new(),
                author: nel.clone(),
                committer: nel,
                message: "base".to_string(),
                extra_headers: Vec::new(),
            })
            .unwrap();
        repo.update_ref(&RefUpdate::Create {
            name: RefName::new("refs/heads/main").unwrap(),
            new: commit,
        })
        .unwrap();
        commit
    }

    fn ident() -> Identity {
        Identity {
            name: AuthorName::new("nel"),
            email: Email::new("nel@oyster.cafe"),
            time: UnixSeconds::new(1_000),
            offset_seconds: 0,
        }
    }

    fn advance(world: &World, repo_did: &RepoDid, parent: Oid, path: &str, content: &str) -> Oid {
        let repo = world.layout.open(repo_did).unwrap();
        let base_tree = tree_of_commit(&repo, parent);
        let staged = vec![StagedChange {
            path: knot_types::RepoPath::new(path).unwrap(),
            action: StagedAction::Put {
                content: content.as_bytes().to_vec(),
                kind: EntryKind::Blob,
            },
        }];
        let tree = repo.write_staged_tree(base_tree, &staged).unwrap();
        repo.write_commit(&NewCommit {
            tree,
            parents: vec![parent],
            author: ident(),
            committer: ident(),
            message: "advance".to_string(),
            extra_headers: Vec::new(),
        })
        .unwrap()
    }

    #[tokio::test]
    async fn patch_keeps_its_source_and_refuses_a_bad_branch() {
        let world = member_world();
        let repo = create_registered_repo(&world, "scallop").await;
        let base = seed_main(&world, &repo, &[("reef.txt", "old line\n")]);
        let head = advance(&world, &repo, base, "reef.txt", "new line\n");
        let (ticket, _) = Ticket::on(&world, &repo)
            .opened(&world.member, "kelp")
            .await;
        let patch = |branch: &str| {
            json!({
                "ticket": rkey_of(&ticket),
                "base": { "oid": base.to_hex() },
                "head": { "oid": head.to_hex() },
                "sourceRepo": repo,
                "sourceBranch": branch
            })
        };

        let branch_at = |name: &str, tip: Oid| {
            world
                .layout
                .open(&repo)
                .unwrap()
                .update_ref(&RefUpdate::Create {
                    name: RefName::new(format!("refs/heads/{name}")).unwrap(),
                    new: tip,
                })
                .unwrap();
        };
        branch_at("feat/kelp", head);
        let written = ok(submit_patch_as(&world, &world.member, &repo, patch("feat/kelp")).await);
        let record = ok(record_at(&world, &repo, &uri_of(&written), None).await);
        assert_eq!(record["value"]["source"]["repo"], repo.as_str());
        assert_eq!(record["value"]["source"]["branch"], "feat/kelp");

        branch_at(
            "feat/moved-on",
            advance(&world, &repo, head, "reef.txt", "newer line\n"),
        );
        ok(submit_patch_as(&world, &world.member, &repo, patch("feat/moved-on")).await);

        for (branch, wants) in [
            ("a..b", "branch"),
            ("feat/nowhere", "isn't a branch of this repository"),
            ("main", "isn't on its source branch"),
        ] {
            let refused = failed(
                submit_patch_as(&world, &world.member, &repo, patch(branch)).await,
                StatusCode::BAD_REQUEST,
            );
            assert!(
                refused["message"].as_str().unwrap().contains(wants),
                "{branch}: expected {wants}, got {refused}"
            );
        }
    }

    #[tokio::test]
    async fn submit_patch_refuses_a_missing_ticket_base_or_head() {
        let world = member_world();
        let repo = create_registered_repo(&world, "scallop").await;
        let base = seed_main(&world, &repo, &[("reef.txt", "old line\n")]);
        let head = advance(&world, &repo, base, "reef.txt", "new line\n");
        let (ticket, _) = Ticket::on(&world, &repo)
            .opened(&world.member, "kelp")
            .await;
        let ghost = Oid::from_hex(&"e".repeat(40)).unwrap();
        let patch = |ticket: &str, base: Oid, head: Oid| {
            json!({
                "ticket": ticket,
                "base": { "oid": base.to_hex() },
                "head": { "oid": head.to_hex() },
                "sourceRepo": repo
            })
        };

        for (patch, wants) in [
            (
                patch("3lkelpkelpk22", base, head),
                "isn't a record on this knot",
            ),
            (patch(rkey_of(&ticket).as_str(), ghost, head), "base"),
            (patch(rkey_of(&ticket).as_str(), base, ghost), "head"),
            (
                patch(rkey_of(&ticket).as_str(), head, base),
                "isn't an ancestor",
            ),
        ] {
            let refused = failed(
                submit_patch_as(&world, &world.member, &repo, patch).await,
                StatusCode::BAD_REQUEST,
            );
            assert!(
                refused["message"].as_str().unwrap().contains(wants),
                "expected {wants}, got {refused}"
            );
        }
    }

    #[tokio::test]
    async fn submit_patch_belongs_to_the_ticket_author_or_a_moderator() {
        let world = member_world();
        let repo = create_registered_repo(&world, "scallop").await;
        let base = seed_main(&world, &repo, &[("reef.txt", "old line\n")]);
        let head = advance(&world, &repo, base, "reef.txt", "new line\n");
        let (ticket, _) = Ticket::on(&world, &repo)
            .opened(&world.stranger, "kelp")
            .await;
        let patch = |source: &str, head: Oid| {
            json!({
                "ticket": rkey_of(&ticket),
                "base": { "oid": base.to_hex() },
                "head": { "oid": head.to_hex() },
                "sourceRepo": source
            })
        };

        // an unfetchable fork head: refusal must come before any fork fetch
        let ghost = Oid::from_hex(&"e".repeat(40)).unwrap();
        let refused = failed(
            submit_patch_as(
                &world,
                &world.passerby,
                &repo,
                patch("did:plc:whelkwhelkwhelkwhelkwhel", ghost),
            )
            .await,
            StatusCode::FORBIDDEN,
        );
        assert_eq!(
            refused["message"],
            "Patches on a ticket belong to its author or a maintainer"
        );

        ok(submit_patch_as(&world, &world.stranger, &repo, patch(repo.as_str(), head)).await);
        ok(submit_patch_as(&world, &world.member, &repo, patch(repo.as_str(), head)).await);
        world.grandfather_collaborator(&repo, PASSERBY_HOST);
        ok(submit_patch_as(&world, &world.passerby, &repo, patch(repo.as_str(), head)).await);
    }

    #[tokio::test]
    async fn a_repo_did_addresses_a_repo_whose_rkey_is_its_lowercased_name() {
        let world = member_world();
        assert_eq!(
            as_member(
                &world,
                crate::repos::create_repo,
                &nsid(CREATE),
                json!({ "name": "Periwinkle" })
            )
            .await
            .status(),
            StatusCode::OK
        );
        assert!(matches!(
            resolve(&world, &RepoName::new("Periwinkle").unwrap()),
            Resolved::Ready(None)
        ));
        assert!(
            matches!(
                resolve(&world, &RepoName::new("periwinkle").unwrap()),
                Resolved::Ready(Some(_))
            ),
            "Repo wasn't registered under its lowercased name"
        );
    }
}

mod fork_endpoints {
    use super::*;

    use knot_git::{EntryKind, Identity, NewCommit, RefUpdate, Repo, StagedAction, StagedChange};
    use knot_runtime::HttpTransport;
    use knot_types::{Oid, RefName, UnixSeconds};

    const EMPTY_TREE_SHA1: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    const EMPTY_TREE_SHA256: &str =
        "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321";

    fn empty_tree(repo: &Repo) -> Oid {
        let hex = match repo.object_format() {
            knot_types::ObjectFormat::SHA256 => EMPTY_TREE_SHA256,
            _ => EMPTY_TREE_SHA1,
        };
        Oid::from_hex(hex).unwrap()
    }

    fn ident(time: i64) -> Identity {
        Identity {
            name: AuthorName::new("nel"),
            email: Email::new("nel@oyster.cafe"),
            time: UnixSeconds::new(time),
            offset_seconds: 0,
        }
    }

    fn put_commit(repo: &Repo, parent: Option<Oid>, path: &str, content: &str, time: i64) -> Oid {
        let base_tree = match parent {
            Some(parent) => tree_of_commit(repo, parent),
            None => empty_tree(repo),
        };
        let staged = vec![StagedChange {
            path: knot_types::RepoPath::new(path).unwrap(),
            action: StagedAction::Put {
                content: content.as_bytes().to_vec(),
                kind: EntryKind::Blob,
            },
        }];
        let tree = repo.write_staged_tree(base_tree, &staged).unwrap();
        repo.write_commit(&NewCommit {
            tree,
            parents: parent.into_iter().collect(),
            author: ident(time),
            committer: ident(time),
            message: format!("put {path}"),
            extra_headers: Vec::new(),
        })
        .unwrap()
    }

    fn advance(repo: &Repo, branch: &RefName, path: &str, content: &str, time: i64) -> Oid {
        let old = repo.find_ref(branch).unwrap();
        let new = put_commit(repo, old, path, content, time);
        let update = match old {
            Some(old) => RefUpdate::Update {
                name: branch.clone(),
                old,
                new,
            },
            None => RefUpdate::Create {
                name: branch.clone(),
                new,
            },
        };
        repo.update_ref(&update).unwrap();
        new
    }

    fn main_ref() -> RefName {
        RefName::new("refs/heads/main").unwrap()
    }

    fn master_ref() -> RefName {
        RefName::new("refs/heads/master").unwrap()
    }

    fn member_did() -> OwnerDid {
        OwnerDid::new(format!("did:web:{MEMBER_HOST}")).unwrap()
    }

    fn source_url(rkey: &RepoRkey) -> String {
        format!(
            "https://{KNOT_HOST}/did:web:{MEMBER_HOST}/{}",
            rkey.as_str()
        )
    }

    const IMPORT_STATUS: &str = "org.tangled.repo.getImportStatus";

    async fn import_status_as(
        world: &World,
        headers: HeaderMap,
        did: &RepoDid,
    ) -> Result<Response, crate::XrpcError> {
        crate::imports::import_status(
            State(Arc::clone(&world.state)),
            headers,
            crate::Method::from_nsid(IMPORT_STATUS),
            crate::query::ValidatedQuery(crate::imports::StatusParams { repo: did.clone() }),
        )
        .await
    }

    async fn import_status_for(world: &World, actor: &Actor, did: &RepoDid) -> serde_json::Value {
        let audience = ServiceDid::new(did.as_str()).unwrap();
        let token = mint_for(actor, &nsid(IMPORT_STATUS), &audience);
        json_of(import_status_as(world, bearer(&token), did).await.unwrap()).await
    }

    async fn anonymous_import_status(world: &World, did: &RepoDid) -> serde_json::Value {
        json_of(
            import_status_as(world, HeaderMap::new(), did)
                .await
                .unwrap(),
        )
        .await
    }

    async fn described_content(world: &World, did: &RepoDid) -> Option<String> {
        anonymous_import_status(world, did).await["status"]
            .as_str()
            .map(str::to_string)
    }

    async fn failed_import(world: &World) -> RepoDid {
        let _ = kelp_source(world, &[]).await;
        let did = import_of(world, &source_url(&RepoRkey::new("kelp").unwrap())).await;
        rewrite_sidecar(world, &did, |job| {
            job["source"] = json!("https://barnacle.nel.pet/did:plc:nowhere/uni");
            job["refs"] = serde_json::Value::Null;
        });
        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        did
    }

    async fn create_repo_from(world: &World, source: serde_json::Value, name: &str) -> RepoDid {
        assert_eq!(
            as_member(
                world,
                crate::repos::create_repo,
                &nsid(CREATE),
                json!({ "name": name, "source": source })
            )
            .await
            .status(),
            StatusCode::OK
        );
        match world
            .state
            .index
            .resolve_repo(&member_did(), &RepoRkey::new(name.to_lowercase()).unwrap())
        {
            Resolved::Ready(Some(did)) => did,
            other => panic!("{name} wasn't registered under its lowercased name: {other:?}"),
        }
    }

    fn tangled(did: &Did) -> serde_json::Value {
        json!({ "$type": knot_record::manifest::SOURCE_TANGLED, "did": did.as_str() })
    }

    fn external(uri: &str) -> serde_json::Value {
        json!({ "$type": knot_record::manifest::SOURCE_EXTERNAL, "uri": uri })
    }

    async fn fork_repo(world: &World, source: &Did, pds: &KnotServiceUrl, name: &str) -> RepoDid {
        world.publish_plc_doc(source, pds);
        let did = create_repo_from(world, tangled(source), name).await;
        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        did
    }

    fn import_world() -> World {
        member_world()
    }

    // the kelp source repo every import test fetches from, with the commits on main
    async fn kelp_source(world: &World, commits: &[(&str, &str)]) -> (RepoDid, Vec<Oid>) {
        let did = create_registered_repo(world, "kelp").await;
        let repo = world.layout.open(&did).unwrap();
        let tips = commits
            .iter()
            .enumerate()
            .map(|(i, (path, content))| {
                advance(&repo, &main_ref(), path, content, 1_000 + i as i64)
            })
            .collect();
        (did, tips)
    }

    async fn import_of(world: &World, source: &str) -> RepoDid {
        create_repo_from(world, external(source), "uni").await
    }

    fn read_job(world: &World, did: &RepoDid) -> crate::imports::ImportJob {
        crate::imports::ImportJob::read(
            &world
                .state
                .repo_kv(&knot_acl::ReadGrant::internal(did.clone()))
                .unwrap(),
        )
        .unwrap()
        .unwrap()
    }

    fn rewrite_sidecar(world: &World, did: &RepoDid, edit: impl FnOnce(&mut serde_json::Value)) {
        let sidecar = world
            .layout
            .repo_path(did)
            .unwrap()
            .join("tangled.import.json");
        let mut job: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
        edit(&mut job);
        std::fs::write(&sidecar, serde_json::to_vec(&job).unwrap()).unwrap();
    }

    async fn recreate_import(world: &World, source: &str) -> StatusCode {
        as_member(
            world,
            crate::repos::create_repo,
            &nsid(CREATE),
            json!({ "name": "uni", "source": external(source) }),
        )
        .await
        .status()
    }

    #[tokio::test]
    async fn an_import_lands_after_create_answers_and_says_so() {
        let world = import_world();
        let (_, tips) = kelp_source(
            &world,
            &[("reef.txt", "kelp forest\n"), ("tide.txt", "rock pool\n")],
        )
        .await;
        let tip = tips[1];

        let did = import_of(&world, &source_url(&RepoRkey::new("kelp").unwrap())).await;
        let job = read_job(&world, &did);
        assert_eq!(
            job.state,
            crate::imports::ImportState::Queued,
            "create answers before the fetch"
        );
        assert_eq!(
            world
                .layout
                .open(&did)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            None,
            "nothing has arrived yet"
        );
        assert_eq!(
            described_content(&world, &did).await.as_deref(),
            Some("fetching")
        );

        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        assert_eq!(
            world
                .layout
                .open(&did)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            Some(tip)
        );
        assert_eq!(
            described_content(&world, &did).await.as_deref(),
            Some("present")
        );
    }

    #[tokio::test]
    async fn an_import_without_an_advertised_symref_uses_the_upstream_head_target() {
        let world = import_world();
        let (source_did, _) = kelp_source(&world, &[]).await;
        let source = world.layout.open(&source_did).unwrap();
        source
            .set_head(
                &master_ref()
                    .branch_name()
                    .expect("master becomes a branch name"),
            )
            .unwrap();
        let tip = advance(&source, &master_ref(), "reef.txt", "kelp forest\n", 1_000);

        let did = import_of(&world, &source_url(&RepoRkey::new("kelp").unwrap())).await;
        rewrite_sidecar(&world, &did, |job| {
            job["refs"]["head_symref"] = serde_json::Value::Null;
        });

        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        let imported = world.layout.open(&did).unwrap();
        assert_eq!(
            imported.head().unwrap().name,
            master_ref()
                .branch_name()
                .expect("master becomes a branch name")
        );
        assert_eq!(imported.find_ref(&master_ref()).unwrap(), Some(tip));
    }

    #[tokio::test]
    async fn import_replay_keeps_the_existing_did() {
        let world = import_world();
        kelp_source(&world, &[("reef.txt", "kelp forest\n")]).await;
        let source = source_url(&RepoRkey::new("kelp").unwrap());
        let did = import_of(&world, &source).await;

        for state in ["queued", "fetching", "present"] {
            rewrite_sidecar(&world, &did, |job| job["state"] = json!(state));
            let response = as_member(
                &world,
                crate::repos::create_repo,
                &nsid(CREATE),
                json!({ "name": "UNi", "source": external(&format!("{source}.git")) }),
            )
            .await;
            assert_eq!(response.status(), StatusCode::OK, "replaying {state}");
            assert_eq!(json_of(response).await["did"], did.as_str());
            assert_eq!(
                serde_json::to_value(read_job(&world, &did).state).unwrap(),
                json!(state),
                "replay should not restage {state} imports"
            );
        }
    }

    #[tokio::test]
    async fn an_import_replay_cannot_change_visibility_or_source() {
        let world = import_world();
        kelp_source(&world, &[("reef.txt", "kelp forest\n")]).await;
        let source = source_url(&RepoRkey::new("kelp").unwrap());
        let did = import_of(&world, &source).await;

        for (state, uri, private) in [
            ("failed", source.as_str(), true),
            ("present", "https://elsewhere.example/another.git", false),
        ] {
            rewrite_sidecar(&world, &did, |job| job["state"] = json!(state));
            let response = as_member(
                &world,
                crate::repos::create_repo,
                &nsid(CREATE),
                json!({ "name": "uni", "private": private, "source": external(uri) }),
            )
            .await;
            assert_eq!(response.status(), StatusCode::CONFLICT, "private={private}");
            assert_eq!(
                serde_json::to_value(read_job(&world, &did).state).unwrap(),
                json!(state)
            );
        }
    }

    #[tokio::test]
    async fn a_failed_import_replay_accepts_a_new_source() {
        let world = import_world();
        kelp_source(&world, &[("reef.txt", "kelp forest\n")]).await;
        create_registered_repo(&world, "urchin").await;
        let source = source_url(&RepoRkey::new("kelp").unwrap());
        let replacement = source_url(&RepoRkey::new("urchin").unwrap());
        let did = import_of(&world, &source).await;
        rewrite_sidecar(&world, &did, |job| job["state"] = json!("failed"));

        let response = as_member(
            &world,
            crate::repos::create_repo,
            &nsid(CREATE),
            json!({ "name": "uni", "source": external(&replacement) }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(json_of(response).await["did"], did.as_str());
        let job = read_job(&world, &did);
        assert_eq!(job.source.unwrap().as_str(), replacement);
        assert_eq!(job.state, crate::imports::ImportState::Queued);
    }

    #[tokio::test]
    async fn a_failed_import_can_be_recreated_and_updates_existing_refs() {
        let world = import_world();
        let (source_did, _) = kelp_source(&world, &[("reef.txt", "kelp forest\n")]).await;
        let source = world.layout.open(&source_did).unwrap();
        let source_url = source_url(&RepoRkey::new("kelp").unwrap());
        let did = import_of(&world, &source_url).await;
        let old = world
            .layout
            .open(&did)
            .unwrap()
            .find_ref(&main_ref())
            .unwrap();
        let new = advance(&source, &main_ref(), "tide.txt", "rock pool\n", 1_001);
        assert_ne!(old, Some(new));

        rewrite_sidecar(&world, &did, |job| {
            job["state"] = json!("failed");
            job["error"] = json!("upstream disconnected");
        });

        assert_eq!(
            as_member(
                &world,
                crate::repos::create_repo,
                &nsid(CREATE),
                json!({ "name": "uni", "source": external(&source_url) })
            )
            .await
            .status(),
            StatusCode::OK
        );
        assert_eq!(
            read_job(&world, &did).state,
            crate::imports::ImportState::Queued
        );

        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        assert_eq!(
            world
                .layout
                .open(&did)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            Some(new)
        );
        assert_eq!(
            described_content(&world, &did).await.as_deref(),
            Some("present")
        );
    }

    #[tokio::test]
    async fn a_partial_import_can_be_recreated_and_re_stages_the_fetch() {
        let world = import_world();
        let (_, tips) = kelp_source(
            &world,
            &[("reef.txt", "kelp forest\n"), ("tide.txt", "rock pool\n")],
        )
        .await;
        let new = tips[1];
        let source_url = source_url(&RepoRkey::new("kelp").unwrap());
        let did = import_of(&world, &source_url).await;

        rewrite_sidecar(&world, &did, |job| {
            job["state"] = json!("partial");
            job["error"] = json!("3 lfs objects are still missing");
        });

        assert_eq!(
            recreate_import(&world, &source_url).await,
            StatusCode::OK,
            "a partial import is retryable, not a conflict"
        );
        assert_eq!(
            read_job(&world, &did).state,
            crate::imports::ImportState::Queued
        );

        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        assert_eq!(
            world
                .layout
                .open(&did)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            Some(new)
        );
        assert_eq!(
            described_content(&world, &did).await.as_deref(),
            Some("present")
        );
    }

    #[tokio::test]
    async fn import_status_hides_the_reason_from_anyone_but_the_owner_and_admins() {
        let world = import_world();
        let did = failed_import(&world).await;

        let anonymous = anonymous_import_status(&world, &did).await;
        assert_eq!(anonymous["status"], json!("failed"));
        assert_eq!(
            anonymous["reason"],
            json!(crate::imports::GENERIC_REASON),
            "an anonymous caller gets the stable reason, never the raw import error"
        );
        let stranger = import_status_for(&world, &world.stranger, &did).await;
        assert_eq!(stranger["reason"], json!(crate::imports::GENERIC_REASON));

        let raw = read_job(&world, &did).error.unwrap();
        assert_ne!(raw, crate::imports::GENERIC_REASON);
        for (who, actor) in [("owner", &world.member), ("admin", &world.admin)] {
            let seen = import_status_for(&world, actor, &did).await;
            assert_eq!(seen["status"], json!("failed"), "{who}");
            assert_eq!(
                seen["reason"],
                json!(raw),
                "the {who} reads the reason verbatim"
            );
        }
    }

    #[tokio::test]
    async fn import_status_refuses_credentials_that_dont_verify() {
        let world = import_world();
        let did = failed_import(&world).await;
        let mut malformed = HeaderMap::new();
        malformed.insert(AUTHORIZATION, HeaderValue::from_static("Basic nope"));
        let error = import_status_as(&world, malformed, &did).await.unwrap_err();
        assert_eq!(error.into_response().status(), StatusCode::UNAUTHORIZED);

        let elsewhere = mint_for(
            &world.member,
            &nsid(IMPORT_STATUS),
            &ServiceDid::new("did:web:elsewhere.nel.pet").unwrap(),
        );
        let error = import_status_as(&world, bearer(&elsewhere), &did)
            .await
            .unwrap_err();
        assert_eq!(
            error.into_response().status(),
            StatusCode::UNAUTHORIZED,
            "the token is addressed to someone else"
        );
    }

    #[tokio::test]
    async fn import_status_folds_queued_into_fetching_and_keeps_a_partial_reason() {
        let world = import_world();
        let _ = kelp_source(&world, &[]).await;
        let did = import_of(&world, &source_url(&RepoRkey::new("kelp").unwrap())).await;
        assert_eq!(
            read_job(&world, &did).state,
            crate::imports::ImportState::Queued
        );
        let queued = anonymous_import_status(&world, &did).await;
        assert_eq!(queued, json!({ "status": "fetching" }));

        rewrite_sidecar(&world, &did, |job| {
            job["state"] = json!("partial");
            job["error"] = json!("3 lfs objects are still missing");
        });
        let owner = import_status_for(&world, &world.member, &did).await;
        assert_eq!(
            owner,
            json!({ "status": "partial", "reason": "3 lfs objects are still missing" })
        );
    }

    #[tokio::test]
    async fn an_import_of_a_source_without_commits_lands_present_and_empty() {
        let world = import_world();
        let _ = kelp_source(&world, &[]).await;
        let did = import_of(&world, &source_url(&RepoRkey::new("kelp").unwrap())).await;

        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        assert_eq!(
            import_status_for(&world, &world.member, &did).await,
            json!({ "status": "present" })
        );
        let imported = world.layout.open(&did).unwrap();
        assert_eq!(imported.find_ref(&main_ref()).unwrap(), None);
        knot_pack::advertise_upload_v0(&imported).unwrap();
        knot_pack::advertise_upload(&imported).unwrap();
    }

    #[tokio::test]
    async fn an_import_of_lfs_pointers_the_source_cant_serve_is_partial() {
        let world = import_world();
        let pointer = |digit: char| {
            format!(
                "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 12\n",
                digit.to_string().repeat(64)
            )
        };
        let (first, second) = (pointer('a'), pointer('b'));
        let (_, tips) = kelp_source(&world, &[("reef.bin", &first), ("tide.bin", &second)]).await;
        let did = import_of(&world, &source_url(&RepoRkey::new("kelp").unwrap())).await;

        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        assert_eq!(
            world
                .layout
                .open(&did)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            Some(tips[1])
        );
        assert_eq!(
            import_status_for(&world, &world.member, &did).await,
            json!({
                "status": "partial",
                "reason": "2 lfs objects are still missing"
            })
        );
    }

    #[tokio::test]
    async fn import_status_omits_both_for_a_repo_not_made_from_a_source() {
        let world = import_world();
        let did = create_registered_repo(&world, "kelp").await;
        assert_eq!(anonymous_import_status(&world, &did).await, json!({}));
        assert_eq!(
            import_status_for(&world, &world.member, &did).await,
            json!({})
        );
    }

    #[tokio::test]
    async fn import_status_of_an_unknown_repo_is_repo_not_found() {
        let world = import_world();
        let ghost = RepoDid::new("did:web:squid.nel.pet").unwrap();
        let response = import_status_as(&world, HeaderMap::new(), &ghost)
            .await
            .unwrap_err()
            .into_response();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(json_of(response).await["error"], json!("RepoNotFound"));
    }

    #[tokio::test]
    async fn an_import_refuses_a_plain_http_source() {
        let world = import_world();
        assert_eq!(
            as_member(
                &world,
                crate::repos::create_repo,
                &nsid(CREATE),
                json!({ "name": "uni", "source": external("http://kelp.example/uni") })
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn queued_imports_are_recovered_without_scanning_git_internals() {
        let world = import_world();
        let _ = kelp_source(&world, &[]).await;
        let did = import_of(&world, &source_url(&RepoRkey::new("kelp").unwrap())).await;
        let repo_path = world.layout.repo_path(&did).unwrap();
        let nested = repo_path.join("objects/aa");
        std::fs::create_dir_all(&nested).unwrap();
        let mut decoy = read_job(&world, &did);
        decoy.state = crate::imports::ImportState::Fetching;
        std::fs::write(
            nested.join("tangled.import.json"),
            serde_json::to_vec(&decoy).unwrap(),
        )
        .unwrap();

        assert_eq!(crate::imports::recover_jobs(&world.state), vec![did]);
        assert_eq!(
            crate::imports::ImportJob::read(&knot_git::SidecarKv::new(&nested))
                .unwrap()
                .unwrap()
                .state,
            crate::imports::ImportState::Fetching,
            "fixed-depth recovery must not descend into bare git storage"
        );
    }

    #[tokio::test]
    async fn a_failed_fetch_stays_on_the_record() {
        let world = import_world();
        let did = failed_import(&world).await;
        let after = read_job(&world, &did);
        assert_eq!(after.state, crate::imports::ImportState::Failed);
        assert!(
            after.error.is_some(),
            "the reason has to survive the worker"
        );
        assert_eq!(
            described_content(&world, &did).await.as_deref(),
            Some("failed")
        );
    }

    #[tokio::test]
    async fn a_fetch_interrupted_by_a_restart_is_reported_not_resumed() {
        let world = import_world();
        let _ = kelp_source(&world, &[]).await;
        let did = import_of(&world, &source_url(&RepoRkey::new("kelp").unwrap())).await;
        rewrite_sidecar(&world, &did, |job| job["state"] = json!("fetching"));

        crate::imports::recover(&world.state);

        let after = read_job(&world, &did);
        assert_eq!(
            after.state,
            crate::imports::ImportState::Failed,
            "a fetch this process did not finish is not resumed later"
        );
        assert!(
            after.error.is_some(),
            "the reason has to say the knot restarted"
        );
        assert_eq!(
            described_content(&world, &did).await.as_deref(),
            Some("failed")
        );
        assert_eq!(
            world
                .layout
                .open(&did)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            None,
            "nothing may arrive from a run that never finished"
        );
    }

    #[tokio::test]
    async fn an_import_takes_the_source_refs_but_keeps_no_origin() {
        let world = import_world();
        let (_, tips) = kelp_source(
            &world,
            &[("reef.txt", "kelp forest\n"), ("tide.txt", "rock pool\n")],
        )
        .await;
        let tip = tips[1];

        let imported_did = import_of(&world, &source_url(&RepoRkey::new("kelp").unwrap())).await;
        crate::imports::run_one(
            &world.state,
            &knot_acl::ReadGrant::internal(imported_did.clone()),
        )
        .await;
        let imported = world.layout.open(&imported_did).unwrap();
        assert_eq!(
            imported.find_ref(&main_ref()).unwrap(),
            Some(tip),
            "an import takes the source's refs"
        );
        assert_eq!(
            imported.origin_url(),
            None,
            "an import must keep no upstream, or it reads as a fork everywhere"
        );
    }

    async fn private_fork_source(world: &World) -> (RepoDid, Oid) {
        let did = create_private_repo_helper(world, "private-kelp").await;
        world.publish_plc_doc(
            &Did::new_owned(did.as_str()).unwrap(),
            &world.state.knot_service_url,
        );
        let repo = world.layout.open(&did).unwrap();
        let tip = advance(&repo, &main_ref(), "reef.txt", "kelp forest\n", 1_000);
        (did, tip)
    }

    async fn create_fork_as(
        world: &World,
        actor: &Actor,
        name: &str,
        source: serde_json::Value,
    ) -> Response {
        call(
            world,
            crate::repos::create_repo,
            actor,
            &nsid(CREATE),
            json!({ "name": name, "private": true, "source": source }),
        )
        .await
    }

    async fn queue_private_fork(
        world: &World,
        actor: &Actor,
        name: &str,
        source: &RepoDid,
    ) -> RepoDid {
        let response = create_fork_as(
            world,
            actor,
            name,
            tangled(&Did::new_owned(source.as_str()).unwrap()),
        )
        .await;
        let status = response.status();
        let value = json_of(response).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let did = RepoDid::new(value["did"].as_str().unwrap()).unwrap();
        let job = read_job(world, &did);
        assert_eq!(job.state, crate::imports::ImportState::Queued);
        assert_eq!(
            serde_json::to_value(job).unwrap()["private_source"],
            json!(source)
        );
        did
    }

    async fn assert_private_copy(world: &World, actor: &Actor, did: &RepoDid, tip: Oid) {
        let fork = world.layout.open(did).unwrap();
        assert_eq!(fork.find_ref(&main_ref()).unwrap(), Some(tip));
        assert_eq!(fork.origin_url(), None);
        let (manifest, _) = manifest_as(world, actor, did).await;
        assert!(manifest.get("source").is_none(), "{manifest}");
        let job = read_job(world, did);
        assert_eq!(job.state, crate::imports::ImportState::Present);
        let job = serde_json::to_value(job).unwrap();
        assert!(job.get("source").is_none(), "{job}");
        assert!(job.get("private_source").is_none(), "{job}");
        assert_eq!(
            import_status_for(world, actor, did).await,
            json!({"status": "present"})
        );
    }

    #[tokio::test]
    async fn an_owner_can_fork_their_own_private_repo_without_recording_the_source() {
        let world = import_world();
        let (source, tip) = private_fork_source(&world).await;
        let actor = &world.member;
        let did = queue_private_fork(&world, actor, "uni", &source).await;
        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        assert_private_copy(&world, actor, &did, tip).await;
    }

    #[tokio::test]
    async fn queued_private_forks_fail_the_same_way_after_revocation_or_deletion() {
        let world = import_world();
        let (source, tip) = private_fork_source(&world).await;
        let actor = &world.stranger;
        world.grandfather(STRANGER_HOST);
        world.grandfather_collaborator(&source, STRANGER_HOST);
        let revoked = queue_private_fork(&world, actor, "revoked", &source).await;
        let deleted = queue_private_fork(&world, actor, "deleted", &source).await;

        assert_eq!(
            revoke_collaborator(&world, &world.member, &source, &actor.did).await,
            StatusCode::OK
        );
        crate::imports::run_one(
            &world.state,
            &knot_acl::ReadGrant::internal(revoked.clone()),
        )
        .await;
        assert_eq!(
            as_member(
                &world,
                crate::repos::delete_repo,
                &nsid(DELETE),
                json!({ "repo": source }),
            )
            .await
            .status(),
            StatusCode::OK
        );
        crate::imports::run_one(
            &world.state,
            &knot_acl::ReadGrant::internal(deleted.clone()),
        )
        .await;

        for did in [revoked, deleted] {
            let job = read_job(&world, &did);
            assert_eq!(job.state, crate::imports::ImportState::Failed);
            assert_eq!(job.error, Some(crate::reads::repo_not_found().to_string()));
            assert_eq!(
                import_status_for(&world, actor, &did).await,
                json!({"status": "failed", "reason": crate::imports::GENERIC_REASON})
            );
            let repo = world.layout.open(&did).unwrap();
            assert_eq!(repo.find_ref(&main_ref()).unwrap(), None);
            assert!(!repo.contains(tip));
        }
    }

    fn before_attach(hook: impl FnOnce() + 'static) {
        crate::repos::BEFORE_ATTACH.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
    }

    fn before_lfs_copy(hook: impl FnOnce() + 'static) {
        crate::repos::BEFORE_LFS_COPY.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
    }

    fn publish_now(state: &SharedState, repo: &RepoDid) {
        let meta = Repo::open(&state.meta_path).unwrap();
        let owner = state.index.owner_of(repo).ready_or_default().unwrap();
        let signer = state.secrets.signer(&state.knot_did).unwrap();
        let home = knot_cob::CobHome::from(&state.knot_did);
        crate::repos::publish_in_registry(&meta, &home, owner, repo, &signer, state.now()).unwrap();
        state.index.refresh_registry().unwrap();
    }

    fn remove_collaborator_now(state: &SharedState, repo: &RepoDid, subject: &AccountDid) {
        let git = state
            .repos
            .open(&knot_acl::ReadGrant::internal(repo.clone()))
            .unwrap();
        let store = knot_cob::CobStore::new(&git);
        let [object] = store.list::<CollaboratorsCob>().unwrap()[..] else {
            panic!("one collaborator list per repo");
        };
        let removal = CollaboratorsChange::Remove(knot_cobs::Removal {
            subject: subject.clone(),
        });
        let signer = state.secrets.signer(&state.knot_did).unwrap();
        store
            .update(
                &knot_cob::CobHome::from(repo),
                object,
                &removal,
                &signer,
                state.now(),
            )
            .unwrap();
        state.index.refresh_collaborators(repo).unwrap();
    }

    async fn assert_nothing_attached(world: &World, did: &RepoDid, tip: Oid) {
        let job = read_job(world, did);
        assert_eq!(job.state, crate::imports::ImportState::Failed);
        let repo = world.layout.open(did).unwrap();
        assert_eq!(repo.find_ref(&main_ref()).unwrap(), None);
        assert!(!repo.contains(tip), "no private object lands in the fork");
    }

    #[tokio::test]
    async fn a_private_fork_published_while_it_fetches_attaches_nothing() {
        let world = import_world();
        let (source, tip) = private_fork_source(&world).await;
        let did = queue_private_fork(&world, &world.member, "published", &source).await;
        let (state, fork) = (Arc::clone(&world.state), did.clone());
        before_attach(move || publish_now(&state, &fork));
        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        assert_nothing_attached(&world, &did, tip).await;
    }

    #[tokio::test]
    async fn a_cross_knot_private_fork_published_while_it_fetches_attaches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("upstream.git");
        let upstream = Repo::create(&path).unwrap();
        upstream
            .set_head(&main_ref().branch_name().unwrap())
            .unwrap();
        let tip = advance(&upstream, &main_ref(), "reef.txt", "kelp forest\n", 1_000);
        let transport = Arc::new(FakeHttp::new(move |request: &HttpRequest| {
            let repo = Repo::open(&path).unwrap();
            let body = match request.url.path().ends_with("/info/refs") {
                true => knot_pack::advertise_upload(&repo).unwrap(),
                false => knot_pack::upload_pack(&repo, request.body.as_deref().unwrap()).unwrap(),
            };
            Ok(HttpResponse {
                status: StatusCode::OK,
                headers: HeaderMap::new(),
                body: body.into(),
            })
        }));
        let mut world = World::with_git_http(transport, knot_types::ObjectFormat::SHA1);
        world.grandfather(MEMBER_HOST);
        let reply = as_member(&world, crate::repos::create_repo, &nsid(CREATE), json!({
            "name": "copy",
            "private": true,
            "source": external("https://x-access-token:first.link.jwt@barnacle.nel.pet/did:plc:source.git"),
        }))
        .await;
        assert_eq!(reply.status(), StatusCode::OK);
        let did = RepoDid::new(json_of(reply).await["did"].as_str().unwrap()).unwrap();
        let (state, fork) = (Arc::clone(&world.state), did.clone());
        before_attach(move || publish_now(&state, &fork));
        crate::imports::run_job(&world.state, world.import_wake.try_recv().unwrap()).await;
        assert_nothing_attached(&world, &did, tip).await;
    }

    #[tokio::test]
    async fn a_private_fork_whose_forker_is_removed_while_it_fetches_attaches_nothing() {
        let world = import_world();
        let (source, tip) = private_fork_source(&world).await;
        let actor = &world.stranger;
        world.grandfather(STRANGER_HOST);
        world.grandfather_collaborator(&source, STRANGER_HOST);
        let did = queue_private_fork(&world, actor, "removed", &source).await;
        let (state, forker) = (Arc::clone(&world.state), actor.did.clone());
        let from = source.clone();
        before_attach(move || remove_collaborator_now(&state, &from, &forker));
        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        assert_nothing_attached(&world, &did, tip).await;
        assert_eq!(
            import_status_for(&world, actor, &did).await,
            json!({"status": "failed", "reason": crate::imports::GENERIC_REASON})
        );
    }

    #[tokio::test]
    async fn a_private_fork_whose_forker_is_removed_before_its_lfs_copy_copies_nothing() {
        let world = import_world();
        let (source, _) = private_fork_source(&world).await;
        let data = b"private media";
        let oid = knot_lfs::LfsOid::from_digest(knot_types::Sha256Digest::hash(data));
        let pointer = format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
            data.len()
        );
        let repo = world.layout.open(&source).unwrap();
        advance(&repo, &main_ref(), "media.bin", &pointer, 1_001);
        world
            .state
            .lfs
            .store()
            .open_internal(&knot_acl::ReadGrant::internal(source.clone()))
            .put(
                knot_lfs::Pool::Lfs,
                &oid,
                knot_lfs::ClaimedSize::new(data.len() as u64),
                &mut &data[..],
            )
            .unwrap();
        let actor = &world.stranger;
        world.grandfather(STRANGER_HOST);
        world.grandfather_collaborator(&source, STRANGER_HOST);
        let did = queue_private_fork(&world, actor, "removed", &source).await;
        let (state, forker) = (Arc::clone(&world.state), actor.did.clone());
        let from = source.clone();
        before_lfs_copy(move || remove_collaborator_now(&state, &from, &forker));
        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;

        let copied = world
            .state
            .lfs
            .store()
            .open(&knot_acl::ReadGrant::internal(did.clone()))
            .probe(knot_lfs::Pool::Lfs, &oid)
            .unwrap();
        assert_eq!(copied, None, "no private lfs object lands in the fork");
        assert_eq!(
            import_status_for(&world, actor, &did).await,
            json!({"status": "failed", "reason": crate::imports::GENERIC_REASON})
        );
    }

    #[tokio::test]
    async fn restart_recovers_a_queued_private_fork_and_a_sidecar_without_the_private_source_field()
    {
        let mut world = import_world();
        let (private, tip) = private_fork_source(&world).await;
        world.grandfather(STRANGER_HOST);
        world.grandfather_collaborator(&private, STRANGER_HOST);
        let fork = queue_private_fork(&world, &world.stranger, "private-fork", &private).await;
        let (public, tips) = kelp_source(&world, &[("tide.txt", "rock pool\n")]).await;
        let import = import_of(&world, &format!("https://{KNOT_HOST}/{public}")).await;
        rewrite_sidecar(&world, &import, |job| {
            assert!(
                job.as_object_mut()
                    .unwrap()
                    .remove("private_source")
                    .is_none()
            );
        });

        let (index, social) =
            Index::new(&world.state.meta_path, world.layout.clone()).split_social();
        index.rebuild().unwrap();
        assert_eq!(
            index.can_access(&private, &world.stranger.did),
            Resolved::Warming
        );
        let (imports, wake) = crate::imports::ImportQueue::channel();
        let state = Arc::get_mut(&mut world.state).unwrap();
        state.index = Arc::new(index);
        state.social = knot_acl::Social::new(social);
        state.imports = Arc::clone(&imports);
        let (stop, shutdown) = tokio::sync::watch::channel(false);
        let runner = tokio::spawn(crate::imports::run(
            Arc::clone(&world.state),
            wake,
            shutdown,
        ));
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while imports.processed() < 2 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("both queued jobs were recovered");
        stop.send(true).unwrap();
        runner.await.unwrap();

        assert_private_copy(&world, &world.stranger, &fork, tip).await;
        assert_eq!(
            read_job(&world, &import).state,
            crate::imports::ImportState::Present
        );
        assert_eq!(
            world
                .layout
                .open(&import)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            Some(tips[0])
        );
    }

    #[tokio::test]
    async fn a_failed_private_fork_restages_only_as_the_same_authorized_fork() {
        let world = import_world();
        let (source, tip) = private_fork_source(&world).await;
        let actor = &world.stranger;
        world.grandfather(STRANGER_HOST);
        world.grandfather_collaborator(&source, STRANGER_HOST);
        let did = queue_private_fork(&world, actor, "uni", &source).await;
        let url = read_job(&world, &did).source.unwrap();
        let fork = tangled(&Did::new_owned(source.as_str()).unwrap());

        assert_eq!(
            revoke_collaborator(&world, &world.member, &source, &actor.did).await,
            StatusCode::OK
        );
        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        assert_eq!(
            read_job(&world, &did).state,
            crate::imports::ImportState::Failed
        );
        let missing = plainly(crate::reads::repo_not_found().into_response()).await;
        assert_eq!(
            plainly(create_fork_as(&world, actor, "uni", fork.clone()).await).await,
            missing
        );

        assert_eq!(
            offer_collaborator_as(&world, &world.member, &source, &actor.did).await,
            StatusCode::OK
        );
        let external = external(url.as_str());
        assert_eq!(
            create_fork_as(&world, actor, "uni", external.clone())
                .await
                .status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            plainly(create_fork_as(&world, actor, "other", external).await).await,
            missing
        );
        assert_eq!(
            read_job(&world, &did).state,
            crate::imports::ImportState::Failed
        );

        let restaged = queue_private_fork(&world, actor, "uni", &source).await;
        assert_eq!(restaged, did);
        assert_eq!(
            read_job(&world, &did).source.unwrap().as_str(),
            url.as_str()
        );
        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        assert_private_copy(&world, actor, &did, tip).await;
    }

    #[tokio::test]
    async fn an_unreadable_private_fork_source_answers_like_a_missing_repo() {
        let world = import_world();
        let (source, _) = private_fork_source(&world).await;
        let actor = &world.member;
        let did = queue_private_fork(&world, actor, "uni", &source).await;
        world.layout.remove(&source).unwrap();

        let response = create_fork_as(
            &world,
            actor,
            "other",
            tangled(&Did::new_owned(source.as_str()).unwrap()),
        )
        .await;
        assert_eq!(
            plainly(response).await,
            plainly(crate::reads::repo_not_found().into_response()).await
        );
        crate::imports::run_one(&world.state, &knot_acl::ReadGrant::internal(did.clone())).await;
        let job = read_job(&world, &did);
        assert_eq!(job.state, crate::imports::ImportState::Failed);
        assert_eq!(job.error, Some(crate::reads::repo_not_found().to_string()));
    }

    struct ForkWorld {
        world: World,
        source_did: RepoDid,
        fork_did: RepoDid,
        tip: Oid,
    }

    async fn forked_world() -> ForkWorld {
        let world = member_world();
        let source_did = create_registered_repo(&world, "kelp").await;
        let source = world.layout.open(&source_did).unwrap();
        advance(&source, &main_ref(), "reef.txt", "kelp forest\n", 1_000);
        let tip = advance(&source, &main_ref(), "tide.txt", "rock pool\n", 1_001);
        [
            "refs/tags/v1",
            "refs/cobs/org.tangled.graph.collaborator/limpet",
            "refs/hidden/feature/main",
        ]
        .into_iter()
        .for_each(|name| {
            source
                .update_ref(&RefUpdate::Create {
                    name: RefName::new(name).unwrap(),
                    new: tip,
                })
                .unwrap();
        });
        let fork_did = fork_repo(
            &world,
            &Did::new_owned(source_did.as_str()).unwrap(),
            &KnotServiceUrl::new(format!("https://{KNOT_HOST}")).unwrap(),
            "uni",
        )
        .await;
        ForkWorld {
            world,
            source_did,
            fork_did,
            tip,
        }
    }

    #[tokio::test]
    async fn a_member_forks_a_repo_hosted_on_this_knot() {
        let setup = forked_world().await;
        assert_ne!(setup.fork_did, setup.source_did);

        let fork = setup.world.layout.open(&setup.fork_did).unwrap();
        assert_eq!(fork.find_ref(&main_ref()).unwrap(), Some(setup.tip));
        assert_eq!(
            fork.find_ref(&RefName::new("refs/tags/v1").unwrap())
                .unwrap(),
            Some(setup.tip)
        );
        assert_eq!(fork.default_branch().unwrap().as_str(), "main");
        assert_eq!(
            fork.origin_url(),
            Some(OriginUrl::new(format!(
                "https://{KNOT_HOST}/{}",
                setup.source_did
            )))
        );
        assert!(
            fork.references().unwrap().iter().all(|record| {
                (!record.name.as_str().starts_with("refs/cobs/")
                    || record
                        .name
                        .as_str()
                        .starts_with("refs/cobs/org.tangled.repo.manifest/"))
                    && !record.name.as_str().starts_with("refs/hidden/")
            }),
            "a fork must copy only heads and tags, never cob or hidden refs"
        );

        let entry = fork
            .entry_at(
                fork.peel_to_commit(setup.tip).unwrap(),
                &knot_types::RepoPath::new("tide.txt").unwrap(),
            )
            .unwrap()
            .unwrap();
        assert_eq!(fork.read_blob(entry.oid).unwrap(), b"rock pool\n");
    }

    #[tokio::test]
    async fn a_fork_stores_the_empty_tree_its_first_commit_names() {
        let world = member_world();
        let source_did = create_registered_repo(&world, "kelp").await;
        let source = world.layout.open(&source_did).unwrap();
        let tree =
            knot_git::ObjectStore::put(&source.object_store(), knot_git::ObjectType::Tree, b"")
                .unwrap();
        let root = source
            .write_commit(&NewCommit {
                tree,
                parents: Vec::new(),
                author: ident(1_000),
                committer: ident(1_000),
                message: "init".to_string(),
                extra_headers: Vec::new(),
            })
            .unwrap();
        source
            .update_ref(&RefUpdate::Create {
                name: main_ref(),
                new: root,
            })
            .unwrap();

        let fork_did = fork_repo(
            &world,
            &Did::new_owned(source_did.as_str()).unwrap(),
            &KnotServiceUrl::new(format!("https://{KNOT_HOST}")).unwrap(),
            "uni",
        )
        .await;
        let fork = world.layout.open(&fork_did).unwrap();
        assert_eq!(fork.find_ref(&main_ref()).unwrap(), Some(root));
        knot_fixtures::fsck(fork.path()).expect("the fork must store the empty tree");
    }

    #[tokio::test]
    async fn submit_patch_fetches_the_head_from_a_fork() {
        let setup = forked_world().await;
        let world = &setup.world;
        world.publish_plc_doc(
            &Did::new_owned(setup.fork_did.as_str()).unwrap(),
            &KnotServiceUrl::new(format!("https://{KNOT_HOST}")).unwrap(),
        );
        let fork = world.layout.open(&setup.fork_did).unwrap();
        let head = advance(&fork, &main_ref(), "kelp.txt", "holdfast\n", 2_000);
        assert!(!world.layout.open(&setup.source_did).unwrap().contains(head));
        let (ticket, _) = Ticket::on(world, &setup.source_did)
            .opened(&world.member, "kelp")
            .await;

        let written = ok(submit_patch_as(
            world,
            &world.member,
            &setup.source_did,
            json!({
                "ticket": rkey_of(&ticket),
                "base": { "oid": setup.tip.to_hex() },
                "head": { "oid": head.to_hex() },
                "sourceRepo": setup.fork_did,
                "sourceBranch": "main"
            }),
        )
        .await);
        assert!(world.layout.open(&setup.source_did).unwrap().contains(head));
        let record = ok(record_at(world, &setup.source_did, &uri_of(&written), None).await);
        assert_eq!(record["value"]["source"]["repo"], setup.fork_did.as_str());
    }

    #[tokio::test]
    async fn forking_a_source_this_knot_does_not_host_is_not_found() {
        const GHOST: &str = "did:plc:whelkwhelkwhelkwhelkwhel";
        let ghost = Did::new_owned(GHOST).unwrap();
        let world = member_world();
        world.publish_plc_doc(
            &ghost,
            &KnotServiceUrl::new(format!("https://{KNOT_HOST}")).unwrap(),
        );
        assert_eq!(
            as_member(
                &world,
                crate::repos::create_repo,
                &nsid(CREATE),
                json!({ "name": "uni", "source": tangled(&ghost) })
            )
            .await
            .status(),
            StatusCode::NOT_FOUND
        );
        assert!(matches!(
            world
                .state
                .index
                .resolve_repo(&member_did(), &RepoRkey::new("uni").unwrap()),
            Resolved::Ready(None)
        ));
    }

    #[tokio::test]
    async fn a_private_repo_can_fork_a_public_source() {
        let setup = forked_world().await;
        let source = Did::new_owned(setup.source_did.as_str()).unwrap();
        assert_eq!(
            as_member(
                &setup.world,
                crate::repos::create_repo,
                &nsid(CREATE),
                json!({ "name": "tidepool", "private": true, "source": tangled(&source) })
            )
            .await
            .status(),
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn a_private_cross_knot_fork_fetches_without_recording_its_link() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("upstream.git");
        let repo = Repo::create(&path).unwrap();
        repo.set_head(&main_ref().branch_name().unwrap()).unwrap();
        let data = b"private media";
        let oid = knot_lfs::LfsOid::from_digest(knot_types::Sha256Digest::hash(data));
        let tip = advance(
            &repo,
            &main_ref(),
            "media.bin",
            &format!(
                "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
                data.len()
            ),
            1_000,
        );
        const FIRST_BASIC: &str = "Basic eC1hY2Nlc3MtdG9rZW46Zmlyc3QubGluay5qd3Q=";
        const FRESH_BASIC: &str = "Basic eC1hY2Nlc3MtdG9rZW46ZnJlc2gubGluay5qd3Q=";
        let remote = "https://barnacle.nel.pet/did:plc:source";
        let calls = Arc::new(AtomicUsize::new(0));
        let requests = Arc::clone(&calls);
        let accepts = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let accepted = Arc::clone(&accepts);
        let fault_on_batch = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let echo = Arc::clone(&fault_on_batch);
        let lfs_oid = oid.clone();
        let transport = Arc::new(FakeHttp::new(move |request: &HttpRequest| {
            requests.fetch_add(1, Ordering::SeqCst);
            assert_eq!(request.url.host_str(), Some("barnacle.nel.pet"));
            assert!(request.url.fragment().is_none());
            assert!(request.url.username().is_empty());
            assert!(request.url.password().is_none());
            let token = request.headers[http::header::AUTHORIZATION]
                .to_str()
                .unwrap();
            assert!(matches!(token, FIRST_BASIC | FRESH_BASIC));
            let (status, body) = if token == FIRST_BASIC && !accepted.load(Ordering::SeqCst) {
                (StatusCode::UNAUTHORIZED, b"first.link.jwt".to_vec())
            } else if request.url.path().ends_with("/info/refs") {
                (
                    StatusCode::OK,
                    knot_pack::advertise_upload(&Repo::open(&path).unwrap()).unwrap(),
                )
            } else if request.url.path().ends_with("/git-upload-pack") {
                (
                    StatusCode::OK,
                    knot_pack::upload_pack(
                        &Repo::open(&path).unwrap(),
                        request.body.as_deref().unwrap(),
                    )
                    .unwrap(),
                )
            } else if request.url.path().ends_with("/objects/batch") {
                if echo.load(Ordering::SeqCst) {
                    return Err(NetworkError::Request(format!(
                        "echo: fresh.link.jwt {token}"
                    )));
                }
                (StatusCode::OK, serde_json::to_vec(&json!({"transfer":"basic","objects":[{
                    "oid": lfs_oid,
                    "size": data.len(),
                    "actions":{"download":{"href":format!("{remote}/info/lfs/objects/{lfs_oid}")}},
                }]})).unwrap())
            } else {
                assert!(request.url.path().ends_with(lfs_oid.as_str()));
                (StatusCode::OK, data.to_vec())
            };
            Ok(HttpResponse {
                status,
                headers: HeaderMap::new(),
                body: body.into(),
            })
        }));
        let mut world = World::with_git_http(transport, knot_types::ObjectFormat::SHA1);
        world.grandfather(MEMBER_HOST);
        async fn create(world: &World, private: bool, userinfo: &str, retry: bool) -> Response {
            as_member(world, crate::repos::create_repo, &nsid(CREATE), json!({
                "name": "copy",
                "private": private,
                "retryImport": retry,
                "source": external(&format!("https://{userinfo}@barnacle.nel.pet/did:plc:source")),
            })).await
        }
        const FIRST: &str = "x-access-token:first.link.jwt";
        const FRESH: &str = "x-access-token:fresh.link.jwt";
        for userinfo in [FIRST, "first.link.jwt", ":first.link.jwt"] {
            let denied = create(&world, false, userinfo, false).await;
            assert_eq!(denied.status(), StatusCode::BAD_REQUEST);
            let body = json_of(denied).await.to_string();
            assert!(body.contains("requires private: true"));
            assert!(!body.contains("first.link.jwt"));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            world.state.index.resolve_repo(
                &OwnerDid::from(world.member.did.clone()),
                &RepoRkey::new("copy").unwrap(),
            ),
            Resolved::Ready(None)
        );
        assert_eq!(
            create(&world, true, FIRST, true).await.status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let reply = create(&world, true, FIRST, false).await;
        assert_eq!(reply.status(), StatusCode::OK);
        let data_out = json_of(reply).await;
        let did = RepoDid::new(data_out["did"].as_str().unwrap()).unwrap();
        let grant = knot_acl::ReadGrant::internal(did.clone());
        let queued = read_job(&world, &did);
        assert_eq!(queued.state, crate::imports::ImportState::Queued);
        assert_eq!(queued.source.as_ref().unwrap().as_str(), remote);
        let sidecar = world
            .layout
            .repo_path(&did)
            .unwrap()
            .join("tangled.import.json");
        assert!(
            !std::fs::read_to_string(sidecar)
                .unwrap()
                .contains("first.link.jwt")
        );
        accepts.store(false, Ordering::SeqCst);
        crate::imports::run_job(&world.state, world.import_wake.try_recv().unwrap()).await;
        let failed = read_job(&world, &did);
        assert_eq!(failed.state, crate::imports::ImportState::Failed);
        assert_eq!(failed.source.as_ref().unwrap().as_str(), remote);
        assert!(!failed.error.as_deref().unwrap().contains("first.link.jwt"));
        assert!(
            !import_status_for(&world, &world.member, &did)
                .await
                .to_string()
                .contains("first.link.jwt")
        );

        assert_eq!(
            create(&world, true, FRESH, true).await.status(),
            StatusCode::OK
        );
        let output = tempfile::NamedTempFile::new().unwrap();
        let writer = output.as_file().try_clone().unwrap();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.try_clone().unwrap())
            .finish();
        use tracing::instrument::WithSubscriber as _;
        crate::imports::run_job(&world.state, world.import_wake.try_recv().unwrap())
            .with_subscriber(subscriber)
            .await;
        let log = std::fs::read_to_string(output.path()).unwrap();
        assert!(log.contains("upstream lfs batch failed"));
        assert!(!log.contains("fresh.link.jwt"));
        assert!(!log.contains(FRESH_BASIC));
        assert_eq!(
            read_job(&world, &did).state,
            crate::imports::ImportState::Partial
        );

        assert_eq!(
            create(&world, true, FRESH, true).await.status(),
            StatusCode::OK
        );
        let _ = world.import_wake.try_recv().unwrap();
        assert!(crate::imports::recover_jobs(&world.state).is_empty());
        let restarted = read_job(&world, &did);
        assert_eq!(restarted.state, crate::imports::ImportState::Failed);
        assert!(
            restarted
                .error
                .unwrap()
                .contains("retry the import with fresh credentials")
        );

        fault_on_batch.store(false, Ordering::SeqCst);
        assert_eq!(
            create(&world, true, FRESH, true).await.status(),
            StatusCode::OK
        );
        crate::imports::run_job(&world.state, world.import_wake.try_recv().unwrap()).await;
        let job = read_job(&world, &did);
        assert_eq!(job.state, crate::imports::ImportState::Present);
        assert!(job.source.is_none());
        let copy = world.layout.open(&did).unwrap();
        assert_eq!(copy.find_ref(&main_ref()).unwrap(), Some(tip));
        assert_eq!(copy.origin_url(), None);
        let records = crate::atproto::records_in(
            &crate::atproto::AtprotoRepo {
                did,
                repo: copy,
                grant: Some(grant.clone()),
            },
            "org.tangled.repo.manifest",
        )
        .unwrap();
        let [(_, manifest)] = records.as_slice() else {
            panic!("expected one manifest: {records:?}");
        };
        assert!(manifest.get("source").is_none(), "{manifest}");
        let mut media = world
            .state
            .lfs
            .open(&grant)
            .read(knot_lfs::Pool::Lfs, &oid)
            .unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut media, &mut bytes).unwrap();
        assert_eq!(bytes, data);
    }

    #[tokio::test]
    async fn a_fork_over_http_takes_the_upstream_object_format() {
        let upstream_dir = tempfile::tempdir().unwrap();
        let upstream_path = upstream_dir.path().join("uni.git");
        let upstream =
            Repo::create_with_format(&upstream_path, knot_types::ObjectFormat::SHA1).unwrap();
        upstream
            .set_head(
                &main_ref()
                    .branch_name()
                    .expect("main becomes a branch name"),
            )
            .unwrap();
        advance(&upstream, &main_ref(), "reef.txt", "kelp forest\n", 1_000);
        let tip = advance(&upstream, &main_ref(), "tide.txt", "rock pool\n", 1_001);

        let served = Arc::new(RwLock::new(upstream_path.clone()));
        let path = Arc::clone(&served);
        let discoveries = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&discoveries);
        let git_http: Arc<dyn HttpTransport> =
            Arc::new(FakeHttp::new(move |request: &HttpRequest| {
                let repo = Repo::open(path.read().clone()).unwrap();
                let body = if request.url.path().ends_with("/info/refs") {
                    counted.fetch_add(1, Ordering::SeqCst);
                    knot_pack::advertise_upload(&repo).unwrap()
                } else {
                    knot_pack::upload_pack(&repo, request.body.as_deref().unwrap_or_default())
                        .unwrap()
                };
                Ok(HttpResponse {
                    status: StatusCode::OK,
                    headers: http::HeaderMap::new(),
                    body: body.into(),
                })
            }));

        let world = World::with_git_http(git_http, knot_types::ObjectFormat::SHA256);
        world.grandfather(MEMBER_HOST);
        let plain = create_registered_repo(&world, "kelp").await;
        assert_eq!(
            world.layout.open(&plain).unwrap().object_format(),
            knot_types::ObjectFormat::SHA256,
            "a repo with no upstream still uses this knot's configured format"
        );

        let squid = Did::new_owned("did:plc:squidsquidsquidsquidsqui").unwrap();
        let remote = format!("https://barnacle.nel.pet/{}", squid.as_str());
        let fork_did = fork_repo(
            &world,
            &squid,
            &KnotServiceUrl::new("https://barnacle.nel.pet").unwrap(),
            "uni",
        )
        .await;
        let fork = world.layout.open(&fork_did).unwrap();
        assert_eq!(
            fork.object_format(),
            knot_types::ObjectFormat::SHA1,
            "a fork of a sha1 upstream must be sha1 so the upstream's objects ingest"
        );
        assert_eq!(fork.find_ref(&main_ref()).unwrap(), Some(tip));
        assert_eq!(
            discoveries.load(Ordering::SeqCst),
            1,
            "create and its worker share one upstream ref discovery"
        );
        assert_eq!(fork.origin_url(), Some(OriginUrl::new(remote)));
        assert_eq!(
            fork.read_blob(
                fork.entry_at(
                    fork.peel_to_commit(tip).unwrap(),
                    &knot_types::RepoPath::new("tide.txt").unwrap(),
                )
                .unwrap()
                .unwrap()
                .oid
            )
            .unwrap(),
            b"rock pool\n"
        );
    }
}

mod legacy_admin_route {
    use super::*;
    use crate::legacy_admin::CREATE_INVITE_CODE_ROUTE;
    use tower::ServiceExt;

    const SECRET: &str = "nekomilk2";

    fn basic(user: &str, password: &str) -> String {
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD
                .encode(format!("{user}:{password}").as_bytes())
        )
    }

    fn router(world: &World) -> axum::Router {
        crate::router(Arc::clone(&world.state))
            .merge(crate::legacy_admin::router(Arc::clone(&world.state)))
    }

    async fn invite(router: &axum::Router, user: &str, password: &str) -> StatusCode {
        let request = http::Request::builder()
            .method("POST")
            .uri(CREATE_INVITE_CODE_ROUTE)
            .header(AUTHORIZATION, basic(user, password))
            .body(axum::body::Body::empty())
            .unwrap();
        router.clone().oneshot(request).await.unwrap().status()
    }

    async fn grant(
        world: &World,
        method: RepoMethod,
        collection: &RecordCollection,
        user: &str,
        password: &str,
        subject: &AccountDid,
    ) -> StatusCode {
        let body = match method {
            RepoMethod::Create => grant_body(&world.state.knot_repo, collection, subject),
            RepoMethod::Delete => json!({
                "repo": world.state.knot_repo,
                "collection": collection,
                "rkey": subject,
            }),
        };
        let request = http::Request::builder()
            .method("POST")
            .uri(method.route())
            .header(AUTHORIZATION, basic(user, password))
            .header(http::header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        router(world).oneshot(request).await.unwrap().status()
    }

    #[tokio::test]
    async fn the_invite_code_route_admits_only_the_configured_credentials() {
        let world = World::new().with_legacy_admin_secret(SECRET);
        let router = router(&world);

        assert_eq!(invite(&router, "admin", SECRET).await, StatusCode::OK);
        assert_eq!(
            invite(&router, "admin", "nope").await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            invite(&router, "root", SECRET).await,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn create_record_admits_the_shared_secret_for_members() {
        let world = World::new().with_legacy_admin_secret(SECRET);
        let subject = account(MEMBER_HOST);

        assert_eq!(
            grant(
                &world,
                RepoMethod::Create,
                &member_collection(),
                "admin",
                "nope",
                &subject
            )
            .await,
            StatusCode::UNAUTHORIZED,
            "the knot 401s a wrong secret before the grant runs"
        );
        assert_eq!(
            world.state.index.effective_member(&subject),
            Resolved::Ready(false),
            "a refused call grants nothing"
        );

        assert_eq!(
            grant(
                &world,
                RepoMethod::Create,
                &member_collection(),
                "admin",
                SECRET,
                &subject
            )
            .await,
            StatusCode::OK
        );
        assert_eq!(
            world.state.index.effective_member(&subject),
            Resolved::Ready(true)
        );
        let Resolved::Ready(members) = world.state.index.member_entries() else {
            panic!("The member grant list is warm in this test");
        };
        assert_eq!(
            members
                .iter()
                .find(|(who, _)| *who == subject)
                .expect("Member is on the grant list")
                .1
                .added_by,
            world.state.service_owner,
            "the shared secret doesn't take an actor, so `added_by` is the service owner"
        );

        assert_eq!(
            grant(
                &world,
                RepoMethod::Delete,
                &member_collection(),
                "admin",
                SECRET,
                &subject
            )
            .await,
            StatusCode::OK
        );
        assert_eq!(
            world.state.index.effective_member(&subject),
            Resolved::Ready(false)
        );
    }

    #[tokio::test]
    async fn create_record_admits_the_shared_secret_for_blocks() {
        let world = World::open().with_legacy_admin_secret(SECRET);
        let stranger = account(STRANGER_HOST);

        assert_eq!(
            grant(
                &world,
                RepoMethod::Create,
                &block_collection(),
                "admin",
                SECRET,
                &stranger
            )
            .await,
            StatusCode::OK
        );
        assert_eq!(
            world.state.index.is_blocked(&stranger),
            Resolved::Ready(true)
        );
        assert_eq!(
            grant(
                &world,
                RepoMethod::Delete,
                &block_collection(),
                "admin",
                SECRET,
                &stranger
            )
            .await,
            StatusCode::OK
        );
        assert_eq!(
            world.state.index.is_blocked(&stranger),
            Resolved::Ready(false)
        );
        assert_eq!(
            grant(
                &world,
                RepoMethod::Create,
                &block_collection(),
                "admin",
                SECRET,
                &account(ADMIN_HOST)
            )
            .await,
            StatusCode::FORBIDDEN,
            "the secret doesn't lift the admin carve-out"
        );
    }

    #[tokio::test]
    async fn the_legacy_route_sheds_a_pre_auth_flood_from_one_peer() {
        use axum::extract::ConnectInfo;
        use std::net::SocketAddr;

        let world = World::new().with_legacy_admin_secret(SECRET);
        let router = crate::legacy_admin::router(Arc::clone(&world.state));
        let peer = SocketAddr::from(([203, 0, 113, 9], 5555));

        let statuses: Vec<StatusCode> = futures::stream::iter(0..22)
            .then(|_| {
                let router = router.clone();
                async move {
                    let mut request = http::Request::builder()
                        .method("POST")
                        .uri(CREATE_INVITE_CODE_ROUTE)
                        .body(axum::body::Body::empty())
                        .unwrap();
                    request.extensions_mut().insert(ConnectInfo(peer));
                    router.oneshot(request).await.unwrap().status()
                }
            })
            .collect()
            .await;

        assert!(
            statuses[..20]
                .iter()
                .all(|status| *status == StatusCode::UNAUTHORIZED),
            "the knot admits the per-peer burst and then fails it on the missing credentials, got {statuses:?}"
        );
        assert!(
            statuses[20..]
                .iter()
                .all(|status| *status == StatusCode::TOO_MANY_REQUESTS),
            "past the burst the knot sheds the guess flood before it reaches the secret comparison, got {statuses:?}"
        );
    }

    #[test]
    fn every_wire_copy_of_an_embedded_payload_fits_a_quarter_of_the_response() {
        let limits = crate::ByteLimits::default();
        assert_eq!(limits.response.get(), 10 * 1024 * 1024);
        let response = limits.response.get() as u64;
        assert_eq!(
            limits.binary_patch(),
            knot_git::BinaryBudget::new(response / 4 / 3),
            "a compare serialises the series twice and the combined patch once"
        );
        let per_pass = match limits.binary_patch() {
            knot_git::BinaryBudget::Spend { remaining, .. } => remaining,
            knot_git::BinaryBudget::Omit => panic!("binary_patch spends, it doesn't omit"),
        };
        assert!(
            per_pass * 3 <= response / 4,
            "three copies of {per_pass} bytes must stay inside a quarter of {response}"
        );
    }
}

mod grant_lists {
    use super::*;

    const DENIED: &str = "you don't have a live collaboration on this repository";
    const GRACE: u64 = 21_600;

    #[derive(Debug, Clone, Copy)]
    enum WhichGrantList {
        Knot,
        Repository,
    }

    struct Fixture {
        world: World,
        from: String,
        repo: Option<RepoDid>,
        subject: AccountDid,
    }

    impl Fixture {
        async fn opened(which: WhichGrantList) -> Self {
            let world = World::new();
            let repo = match which {
                WhichGrantList::Knot => None,
                WhichGrantList::Repository => {
                    world.grandfather(MEMBER_HOST);
                    Some(create_registered_repo(&world, "nautilus").await)
                }
            };
            let subject = account(STRANGER_HOST);
            world.seed(repo.as_ref(), STRANGER_HOST);
            let fixture = Self {
                world,
                from: format!("{which:?}"),
                repo,
                subject,
            };
            assert_eq!(
                fixture.on_grant_list(),
                Resolved::Ready(true),
                "{}: the fixture must open on the grant list",
                fixture.from
            );
            fixture
        }

        fn repo(&self) -> Option<&RepoDid> {
            self.repo.as_ref()
        }

        fn on_grant_list(&self) -> Resolved<bool> {
            self.world.on_grant_list(self.repo(), &self.subject)
        }

        async fn allowed(&self) -> bool {
            let state = &self.world.state;
            match self.repo() {
                Some(repo) => {
                    let read = knot_acl::ReadGrant::internal(repo.clone());
                    crate::authorize_push(state, &self.subject, &read, DENIED)
                        .await
                        .map(drop)
                }
                None => crate::authorize_create(state, &self.subject, DENIED).await,
            }
            .is_ok()
        }
    }

    async fn every_grant_list(check: impl AsyncFn(Fixture)) {
        check(Fixture::opened(WhichGrantList::Knot).await).await;
        check(Fixture::opened(WhichGrantList::Repository).await).await;
    }

    #[tokio::test]
    async fn a_second_add_leaves_the_entry_and_the_admins_revocation_clears_it() {
        every_grant_list(async |fixture: Fixture| {
            let from = &fixture.from;
            let world = &fixture.world;

            let repeated = offer(world, fixture.repo(), &fixture.subject).await;
            assert_eq!(
                repeated,
                StatusCode::OK,
                "{from}: an operator adding again keeps the entry it already made rather \
                    than appending another"
            );
            assert_eq!(
                fixture.on_grant_list(),
                Resolved::Ready(true),
                "{from}: a second add leaves the entry alone"
            );

            let revoked = match fixture.repo() {
                None => revoke(world, &world.admin, &member_collection(), &fixture.subject).await,
                Some(repo) => {
                    revoke_collaborator(world, &world.member, repo, &fixture.subject).await
                }
            };
            assert_eq!(
                revoked,
                StatusCode::OK,
                "{from}: a revocation is one of the two changes an acl consumer reads"
            );
            assert_eq!(
                fixture.on_grant_list(),
                Resolved::Ready(false),
                "{from}: the revocation has to leave a Removal behind"
            );
        })
        .await;
    }

    #[tokio::test]
    async fn the_knot_authorizes_from_the_grant_list_and_never_a_pds() {
        every_grant_list(async |fixture: Fixture| {
            let from = &fixture.from;
            assert_eq!(
                (fixture.allowed().await, fixture.world.record_reads()),
                (true, 0),
                "{from}: the knot authorizes from the grant list with zero pds reads"
            );
            fixture.world.advance(GRACE * 2);
            assert_eq!(
                (fixture.allowed().await, fixture.world.record_reads()),
                (true, 0),
                "{from}: an entry never expires, and the knot still hasn't read a pds"
            );
        })
        .await;
    }

    mod materialization {
        use super::*;
        use knot_cob::CobStore;

        fn members_changes(world: &World) -> Vec<knot_cob::Change> {
            let meta = Repo::open(world.state.meta_path.clone()).unwrap();
            let store = CobStore::new(&meta);
            let object = store.list::<MembersCob>().unwrap()[0];
            store
                .changes_since::<MembersCob>(object, None)
                .unwrap()
                .changes
        }

        #[tokio::test]
        async fn an_offered_member_becomes_a_record_on_the_knot_account() {
            let world = World::new();
            let state = world.state();
            let (code, _) = state.invite_codes.mint(&*state.entropy, state.now());
            assert_eq!(
                offer(&world, None, &account(MEMBER_HOST)).await,
                StatusCode::OK
            );
            assert_eq!(redeem(&world, &world.stranger, &code).await, StatusCode::OK);

            let meta_path = world.state.meta_path.clone();
            let mut leaves = leaves_at(move || Repo::open(meta_path).unwrap()).await;
            leaves.sort();
            assert_eq!(
                leaves,
                vec![
                    format!("org.tangled.knot.member/{}", account(MEMBER_HOST).as_str()),
                    format!("org.tangled.knot.member/{}", world.stranger.did.as_str()),
                ],
                "both the offer and the redemption become member records on the knot account"
            );
            assert!(
                members_changes(&world)
                    .iter()
                    .all(|change| change.record.bytes().is_none()),
                "the record is a projection, and the member change log doesn't store it"
            );
        }

        const FIXTURE_COLLECTION: &str = "org.tangled.track.ticket";

        #[derive(serde::Serialize)]
        struct Fixture {
            #[serde(rename = "$type")]
            record_type: &'static str,
            #[serde(rename = "createdAt")]
            created_at: i64,
        }

        async fn materialize_meta(world: &World, rkeys: &[&str]) {
            let meta = Repo::open(world.state.meta_path.clone()).unwrap();
            let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
            let did = knot_types::RepoDid::new(world.state.knot_did.as_str()).unwrap();
            let records: std::collections::BTreeMap<knot_types::MstKey, knot_types::RecordBody> =
                rkeys
                    .iter()
                    .map(|rkey| {
                        (
                            knot_types::MstKey::new(format!("{FIXTURE_COLLECTION}/{rkey}"))
                                .unwrap(),
                            knot_types::RecordBody::new(
                                serde_ipld_dagcbor::to_vec(&Fixture {
                                    record_type: FIXTURE_COLLECTION,
                                    created_at: 1_000,
                                })
                                .unwrap(),
                            )
                            .unwrap(),
                        )
                    })
                    .collect();
            knot_record::chain::materialize(
                &meta,
                &did,
                &knot_record::chain::in_tree(records),
                &signer,
                &mut jacquard_common::types::tid::Ticker::new(),
                UnixSeconds::new(2_000),
            )
            .await
            .unwrap();
        }

        fn framed_events(world: &World) -> Vec<Arc<knot_events::Event>> {
            world
                .state
                .firehose
                .replay(
                    knot_events::EventCursor::START,
                    knot_events::ReplayBounds::new(
                        knot_events::ReplayEvents::new(64).unwrap(),
                        knot_events::ReplayBytes::new(16 << 20).unwrap(),
                    ),
                )
                .events
        }

        async fn leaves_at(open: impl FnOnce() -> Repo + Send + 'static) -> Vec<String> {
            tokio::task::spawn_blocking(move || {
                futures::executor::block_on(knot_record::chain::leaves(&open()))
                    .unwrap()
                    .into_keys()
                    .map(|key| key.as_str().to_owned())
                    .collect()
            })
            .await
            .unwrap()
        }

        #[tokio::test]
        async fn boot_gives_an_empty_knot_account_a_signed_chain() {
            use jacquard_common::types::crypto::PublicKey;
            use jacquard_repo::commit::Commit;

            let world = World::new();
            crate::materialize::enable_surfaces(&world.state);
            let did = world.state.knot_repo.clone();

            assert!(
                records_in(&world, &did, &member_collection())
                    .await
                    .is_empty()
            );

            let response = crate::atproto::sync_get_repo(
                world.state(),
                HeaderMap::new(),
                crate::Method::from_nsid("com.atproto.sync.getRepo"),
                crate::query::ValidatedQuery(crate::atproto::RepoExportParams {
                    did: crate::atproto::RepoSubject::Did(did.clone()),
                    since: None,
                }),
            )
            .await
            .unwrap();
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let car = knot_record::car_blocks(&body).unwrap();
            let [root] = car.roots.as_slice() else {
                panic!("the export has one commit root")
            };
            let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
            let key = knot_types::ActorId::from_secp256k1(signer.public_key().as_bytes());
            Commit::<String>::from_cbor(&car.blocks[root])
                .unwrap()
                .verify(&PublicKey::decode(key.as_str()).unwrap())
                .unwrap();

            let listed = json_of(
                crate::atproto::sync_list_repos(
                    world.state(),
                    axum::extract::Query(serde_json::from_value(serde_json::json!({})).unwrap()),
                )
                .await
                .unwrap(),
            )
            .await;
            assert_eq!(listed["repos"][0]["did"], did.as_str());

            let meta = Repo::open(world.state.meta_path.clone()).unwrap();
            let first = knot_record::chain::tip(&meta).unwrap().unwrap().git;
            crate::materialize::enable_surfaces(&world.state);
            assert_eq!(knot_record::chain::tip(&meta).unwrap().unwrap().git, first);
        }

        #[tokio::test]
        async fn every_member_of_the_grant_list_gets_a_record_on_the_knot_account() {
            let world = World::new();
            world.seed(None, "limpet.nel.pet");
            world.seed(None, "whelk.nel.pet");
            world.refresh(None);
            let surfaces = world.state.clone();
            tokio::task::spawn_blocking(move || crate::materialize::enable_surfaces(&surfaces))
                .await
                .unwrap();
            let meta_path = world.state.meta_path.clone();
            assert_eq!(
                leaves_at(move || Repo::open(meta_path).unwrap())
                    .await
                    .len(),
                2,
                "each member of the grant list gets one record on the knot account"
            );
        }

        #[tokio::test]
        async fn a_failed_chain_sync_still_announces_and_refreshes() {
            use axum::body::Body;
            use axum::extract::ConnectInfo;
            use std::net::SocketAddr;
            use tower::ServiceExt;

            let world = World::new();
            let app = crate::router(Arc::clone(&world.state));
            let knot_repo = world.state.knot_repo.clone();
            let post = |method: &'static str, subject: &AccountDid| {
                let mut request = http::Request::builder()
                    .method("POST")
                    .uri(match method {
                        CREATE_RECORD => crate::social::CREATE_RECORD_ROUTE,
                        _ => crate::social::DELETE_RECORD_ROUTE,
                    })
                    .header(
                        http::header::AUTHORIZATION,
                        format!("Bearer {}", mint(&world.admin, &nsid(method))),
                    )
                    .body(Body::from(
                        serde_json::to_vec(&match method {
                            CREATE_RECORD => grant_body(&knot_repo, &member_collection(), subject),
                            _ => json!({
                                "repo": knot_repo,
                                "collection": MEMBER,
                                "rkey": subject.as_str(),
                            }),
                        })
                        .unwrap(),
                    ))
                    .unwrap();
                request
                    .extensions_mut()
                    .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 31], 5555))));
                app.clone().oneshot(request)
            };

            let holds =
                |world: &World, subject: &AccountDid| match world.state.index.member_entries() {
                    knot_index::Resolved::Ready(entries) => entries
                        .iter()
                        .any(|(did, _)| did.as_str() == subject.as_str()),
                    knot_index::Resolved::Warming => panic!("The members projection is warming"),
                };
            let limpet = AccountDid::new("did:plc:limpet").unwrap();
            let response = post(CREATE_RECORD, &limpet).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "the healthy add lands");
            assert!(holds(&world, &limpet));

            let meta = Repo::open(world.state.meta_path.clone()).unwrap();
            let junk = meta.git().write_blob(b"not a commit").unwrap().detach();
            let chain_ref = knot_types::RefName::new(knot_record::chain::CHAIN_REF).unwrap();
            let healthy = knot_record::chain::tip(&meta).unwrap().unwrap().git;
            meta.update_ref(&knot_git::RefUpdate::Update {
                name: chain_ref,
                old: healthy,
                new: knot_types::Oid::from(junk),
            })
            .unwrap();

            let whelk = AccountDid::new("did:plc:whelk").unwrap();
            let response = post(CREATE_RECORD, &whelk).await.unwrap();
            assert_eq!(
                response.status(),
                StatusCode::OK,
                "an add stands even when the chain is unreadable"
            );
            assert!(
                holds(&world, &whelk),
                "the projection refreshes even with a broken chain ref"
            );

            let response = post(DELETE_RECORD, &whelk).await.unwrap();
            assert_eq!(
                response.status(),
                StatusCode::OK,
                "the removal stands even when the chain is unreadable"
            );
            assert!(
                !holds(&world, &whelk),
                "the projection drops the removed member"
            );
        }
        #[tokio::test]
        async fn a_legacy_repository_with_social_records_gets_its_chain_at_boot() {
            let world = member_world();
            let repo = create_registered_repo(&world, "anemone").await;
            let ticket = Ticket::on(&world, &repo);
            let (uri, _version) = ticket.opened(&world.member, "kelp").await;

            let git = world.layout.open(&repo).unwrap();
            let chain_ref = knot_types::RefName::new(knot_record::chain::CHAIN_REF).unwrap();
            let healthy = knot_record::chain::tip(&git).unwrap().unwrap().git;
            git.update_ref(&knot_git::RefUpdate::Delete {
                name: chain_ref,
                old: healthy,
            })
            .unwrap();
            assert!(
                knot_record::chain::tip(&git).unwrap().is_none(),
                "the fixture now matches a repository from before chains existed"
            );

            let surfaces = world.state.clone();
            tokio::task::spawn_blocking(move || crate::materialize::enable_surfaces(&surfaces))
                .await
                .unwrap();

            let leaves = leaves_at(move || world.layout.open(&repo).unwrap()).await;
            let record = uri.as_str().rsplit('/').next().unwrap().to_owned();
            assert!(
                leaves
                    .iter()
                    .any(|key| key == &format!("{TICKET}/{record}")),
                "boot materializes the repository's record chain, and the social record that \
                 predates chains is on it, among {leaves:?}"
            );
        }

        #[tokio::test]
        async fn a_frameless_tip_from_before_the_upgrade_gets_a_sync_frame_at_boot() {
            let world = World::new();
            materialize_meta(&world, &["did:plc:limpet"]).await;
            let meta = Repo::open(world.state.meta_path.clone()).unwrap();
            let tip = knot_record::chain::tip(&meta).unwrap().unwrap();
            assert!(
                knot_record::chain::unframed_tip(&meta).unwrap().is_some(),
                "the enable helper writes its chain with no frame blobs"
            );
            crate::materialize::enable_surfaces(&world.state);
            let frames = framed_events(&world);
            let [event] = &frames[..] else {
                panic!("A single sync frame covers the frameless tip");
            };
            let mut read = &event.frame[..];
            let header: serde_json::Value =
                serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
            assert_eq!(header["t"], "#sync");
            #[derive(serde::Deserialize)]
            struct SyncProbe {
                did: String,
                rev: String,
                #[serde(with = "serde_bytes")]
                blocks: Vec<u8>,
            }
            let payload: SyncProbe = serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
            assert_eq!(
                payload.rev,
                tip.rev.to_string(),
                "the sync frame asserts the tip the upgrade inherited"
            );
            assert_eq!(payload.did, world.state.knot_did.as_str());
            assert!(
                !payload.blocks.is_empty(),
                "the sync frame carries the commit block in its CAR"
            );
            crate::materialize::enable_surfaces(&world.state);
            assert_eq!(
                framed_events(&world).len(),
                2,
                "each boot reasserts an unframed tip, and no commit accompanies it"
            );
        }
    }
}

#[tokio::test]
async fn sweep_gives_up_on_tombstoned_repository_before_first_post() {
    let repo = minted_repo(PlcFake::default()).await;
    repo.fake
        .lock()
        .tombstones
        .insert(repo.did.as_str().to_owned());

    let mut memory = crate::plc::SweepMemory::default();
    repo.clock.advance(std::time::Duration::from_secs(31));
    crate::plc::sweep_tick(&repo.state, &mut memory, 1).await;

    assert_eq!(
        repo.fake.lock().post_count,
        0,
        "the sweep reads the tombstone and stops before posting"
    );
    assert_eq!(memory.settled.len(), 0);
    assert!(memory.is_given_up(repo.did.as_str()));
}

#[tokio::test]
async fn sweep_gives_up_on_legacy_rotation_missing_from_sealed_archive() {
    let foreign_rotation = "did:key:z6MkhaXgBZDvotDkL5257faiztiGiC2QtKLGpbnnEGta2doK";
    let legacy = json!({
        "type": "plc_operation",
        "rotationKeys": [foreign_rotation],
        "verificationMethods": {"atproto": foreign_rotation},
        "alsoKnownAs": [],
        "services": {"atproto_pds": {
            "type": "AtprotoPersonalDataServer",
            "endpoint": format!("https://{KNOT_HOST}"),
        }},
        "prev": null,
        "sig": "AAAA",
    });
    let repo = minted_repo(PlcFake {
        last_override: Some(legacy),
        ..PlcFake::default()
    })
    .await;

    let mut memory = crate::plc::SweepMemory::default();
    repo.clock.advance(std::time::Duration::from_secs(31));
    crate::plc::sweep_tick(&repo.state, &mut memory, 1).await;

    assert_eq!(
        repo.fake.lock().post_count,
        0,
        "the sweep signs only from the sealed archive"
    );
    assert_eq!(memory.settled.len(), 0);
    assert!(memory.is_given_up(repo.did.as_str()));
}

#[tokio::test]
async fn sweep_gives_up_on_a_permanently_rejected_repository_after_one_post() {
    let repo = minted_repo(PlcFake {
        reject_posts: true,
        ..PlcFake::default()
    })
    .await;

    let mut memory = crate::plc::SweepMemory::default();
    for _ in 0..2 {
        repo.clock.advance(std::time::Duration::from_secs(31));
        crate::plc::sweep_tick(&repo.state, &mut memory, 1).await;
    }

    assert_eq!(
        repo.fake.lock().post_count,
        1,
        "Sweep gives up at first permanent rejection. Second due pass skips that repository"
    );
    assert_eq!(memory.settled.len(), 0);
    assert!(memory.is_given_up(repo.did.as_str()));
}

#[tokio::test]
async fn a_sweep_as_wide_as_the_candidates_lands_every_genesis_in_one_pass() {
    let admin = actor(1, ADMIN_HOST);
    let key = admin.signer.public_key().as_bytes().to_vec();
    let fake = Arc::new(Mutex::new(PlcFake {
        reject_posts: true,
        ..PlcFake::default()
    }));
    let responder = plc_stage(Arc::clone(&fake), key);
    let (_dir, state, clock) = build_state_with_clock(responder, true);
    let owner = OwnerDid::new(format!("did:web:{ADMIN_HOST}")).unwrap();
    let mut dids = Vec::new();
    for name in ["anemone", "conch", "scallop"] {
        let status = into_response(
            crate::repos::create_repo(
                State(Arc::clone(&state)),
                bearer(&mint(&admin, &nsid(CREATE))),
                crate::Method::from_nsid(CREATE),
                body(json!({ "name": name })),
            )
            .await,
        )
        .status();
        assert_eq!(
            status,
            StatusCode::OK,
            "{name} registers despite the outage"
        );
        match state
            .index
            .resolve_repo(&owner, &RepoRkey::new(name).unwrap())
        {
            Resolved::Ready(Some(did)) => dids.push(did),
            other => panic!("Repo wasn't registered despite the queue: {other:?}"),
        }
    }
    fake.lock().reject_posts = false;
    fake.lock().post_count = 0;

    let mut memory = crate::plc::SweepMemory::default();
    clock.advance(std::time::Duration::from_secs(31));
    crate::plc::sweep_tick(&state, &mut memory, dids.len()).await;
    assert_eq!(
        fake.lock().post_count,
        dids.len(),
        "a sweep as wide as the candidates posts every genesis in the first pass"
    );

    clock.advance(std::time::Duration::from_secs(31));
    crate::plc::sweep_tick(&state, &mut memory, dids.len()).await;
    assert_eq!(
        memory.settled.len(),
        dids.len(),
        "every wide-sweep submission settles on the next pass"
    );
}

const COMMENT: &str = "org.tangled.feed.comment";

const LEGACY_COMMENT: &str = "sh.tangled.repo.issue.comment";

const MARKUP: &str = "org.tangled.markup.markdown";

const REACTION: &str = "org.tangled.feed.reaction";

fn comment_record(
    subject: &AtUri<String>,
    cid: &crate::out::CidString,
    text: &str,
) -> serde_json::Value {
    json!({
        "$type": COMMENT,
        "subject": { "uri": subject, "cid": cid },
        "body": { "$type": MARKUP, "text": text },
        "createdAt": "2026-09-11T00:00:00Z"
    })
}

fn comment_record_replying(
    subject: &AtUri<String>,
    cid: &crate::out::CidString,
    reply: &AtUri<String>,
    reply_cid: &crate::out::CidString,
    text: &str,
) -> serde_json::Value {
    let mut record = comment_record(subject, cid, text);
    record["replyTo"] = json!({ "uri": reply, "cid": reply_cid });
    record
}

struct Contribution<'a> {
    world: &'a World,
    repo: &'a RepoDid,
}

impl<'a> Contribution<'a> {
    fn on(world: &'a World, repo: &'a RepoDid) -> Self {
        Self { world, repo }
    }

    async fn opened(&self, actor: &Actor, title: &str) -> Opened<'_> {
        let (uri, cid) = Ticket::on(self.world, self.repo).opened(actor, title).await;
        Opened {
            contribution: self,
            uri,
            cid,
        }
    }

    async fn comment(
        &self,
        actor: &Actor,
        subject: &AtUri<String>,
        cid: &crate::out::CidString,
        text: &str,
    ) -> (StatusCode, serde_json::Value) {
        self.create(actor, comment_record(subject, cid, text)).await
    }

    async fn replying(
        &self,
        actor: &Actor,
        subject: &AtUri<String>,
        cid: &crate::out::CidString,
        reply: &AtUri<String>,
        reply_cid: &crate::out::CidString,
        text: &str,
    ) -> (StatusCode, serde_json::Value) {
        self.create(
            actor,
            comment_record_replying(subject, cid, reply, reply_cid, text),
        )
        .await
    }

    async fn create(
        &self,
        actor: &Actor,
        record: serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        create_as(
            self.world,
            actor,
            self.repo,
            &RecordCollection::new(COMMENT).unwrap(),
            None,
            record,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn edit(
        &self,
        actor: &Actor,
        uri: &AtUri<String>,
        from: &crate::out::CidString,
        subject: &AtUri<String>,
        subject_cid: &crate::out::CidString,
        text: &str,
    ) -> (StatusCode, serde_json::Value) {
        self.put(actor, uri, from, comment_record(subject, subject_cid, text))
            .await
    }

    async fn put(
        &self,
        actor: &Actor,
        uri: &AtUri<String>,
        from: &crate::out::CidString,
        record: serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        put_as(
            self.world,
            actor,
            self.repo,
            &RecordCollection::new(COMMENT).unwrap(),
            rkey_of(uri),
            json!({ "swapRecord": from }),
            record,
        )
        .await
    }

    async fn react(
        &self,
        actor: &Actor,
        subject: &AtUri<String>,
        subject_cid: &crate::out::CidString,
        kind: &str,
    ) -> (StatusCode, serde_json::Value) {
        create_as(
            self.world,
            actor,
            self.repo,
            &RecordCollection::new(REACTION).unwrap(),
            None,
            json!({
                "$type": REACTION,
                "subject": { "uri": subject, "cid": subject_cid },
                "reaction": kind,
                "createdAt": "2026-09-11T00:00:00Z"
            }),
        )
        .await
    }

    async fn erase(
        &self,
        actor: &Actor,
        collection: &RecordCollection,
        uri: &AtUri<String>,
        from: &crate::out::CidString,
    ) -> (StatusCode, serde_json::Value) {
        delete_as(
            self.world,
            actor,
            self.repo,
            collection,
            rkey_of(uri),
            json!({ "swapRecord": from }),
        )
        .await
    }
}

struct Opened<'a> {
    contribution: &'a Contribution<'a>,
    uri: AtUri<String>,
    cid: crate::out::CidString,
}

impl<'a> Opened<'a> {
    async fn comment(&self, actor: &Actor, text: &str) -> (StatusCode, serde_json::Value) {
        self.contribution
            .comment(actor, &self.uri, &self.cid, text)
            .await
    }

    async fn replying(
        &self,
        actor: &Actor,
        reply: &AtUri<String>,
        reply_cid: &crate::out::CidString,
        text: &str,
    ) -> (StatusCode, serde_json::Value) {
        self.contribution
            .replying(actor, &self.uri, &self.cid, reply, reply_cid, text)
            .await
    }

    async fn react(&self, actor: &Actor, kind: &str) -> (StatusCode, serde_json::Value) {
        self.contribution
            .react(actor, &self.uri, &self.cid, kind)
            .await
    }

    async fn edit(
        &self,
        actor: &Actor,
        uri: &AtUri<String>,
        from: &crate::out::CidString,
        text: &str,
    ) -> (StatusCode, serde_json::Value) {
        self.contribution
            .edit(actor, uri, from, &self.uri, &self.cid, text)
            .await
    }
}

#[tokio::test]
async fn comment_opens_edits_and_deletes_along_its_version_chain() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;

    let written = ok(issue.comment(&world.stranger, "a drifter").await);
    names_its_change(&world, &written).await;
    let comment_uri = uri_of(&written);
    let v1 = cid_of(&written);
    assert!(
        comment_uri
            .as_str()
            .starts_with(&format!("at://{}/{COMMENT}/", repo.as_str()))
    );
    assert_eq!(
        records_in(&world, &repo, &RecordCollection::new(COMMENT).unwrap()).await,
        vec![comment_uri.as_str().to_owned()]
    );
    let record = ok(record_at(&world, &repo, &comment_uri, None).await);
    assert_eq!(record["value"]["$type"], COMMENT);
    assert_eq!(record["value"]["subject"]["uri"], issue.uri.as_str());
    assert_eq!(
        record["value"]["subject"]["cid"],
        issue.cid.to_string(),
        "subject strongRef must name the exact issue versoon the comment was made on"
    );
    assert_eq!(record["value"]["body"]["$type"], MARKUP);
    assert_eq!(record["value"]["body"]["text"], "a drifter");
    assert_eq!(
        record["value"]["x-tngl-editor"],
        world.stranger.did.as_str()
    );
    assert!(record["value"].get("replyTo").is_none());
    let versions = versions_page(&world, &comment_uri, None).await;
    assert_eq!(versions["versions"].as_array().unwrap().len(), 1);

    let reply = ok(issue
        .replying(&world.stranger, &comment_uri, &v1, "on the drifter")
        .await);
    let reply_uri = uri_of(&reply);
    let reply_record = ok(record_at(&world, &repo, &reply_uri, None).await);
    assert_eq!(
        reply_record["value"]["replyTo"]["uri"],
        comment_uri.as_str()
    );

    let edited = ok(issue
        .edit(&world.stranger, &comment_uri, &v1, "the drifter")
        .await);
    names_its_change(&world, &edited).await;
    let v2 = cid_of(&edited);
    assert_ne!(v1, v2);

    let stale = failed(
        issue
            .edit(&world.stranger, &comment_uri, &v1, "the late drifter")
            .await,
        StatusCode::CONFLICT,
    );
    assert_eq!(stale["error"], "InvalidSwap");

    let maintained = ok(issue
        .edit(&world.member, &comment_uri, &v2, "the drifter, kept")
        .await);
    let v3 = cid_of(&maintained);
    assert_eq!(
        ok(record_at(&world, &repo, &comment_uri, None).await)["value"]["x-tngl-editor"],
        world.member.did.as_str()
    );

    let owned_by_member = ok(issue.comment(&world.member, "owner's note").await);
    let owned_uri = uri_of(&owned_by_member);
    let owned_v1 = cid_of(&owned_by_member);
    let denied = failed(
        issue
            .edit(&world.stranger, &owned_uri, &owned_v1, "rewritten")
            .await,
        StatusCode::FORBIDDEN,
    );
    assert!(denied["message"].as_str().unwrap().contains("author"));

    let deleted = ok(contribution
        .erase(
            &world.member,
            &RecordCollection::new(COMMENT).unwrap(),
            &comment_uri,
            &v3,
        )
        .await);
    assert!(
        deleted.get("uri").is_none() && deleted.get("cid").is_none(),
        "the delete response should probably be the commit alone, without uri or cid"
    );
    let (status, gone) = record_at(&world, &repo, &comment_uri, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(gone["error"], "RecordNotFound");
    assert!(
        block_served(&world, &repo, &v1).await,
        "the old version's block oughtta stay in storage after the api stops returning it"
    );
    let versions = versions_page(&world, &comment_uri, None).await;
    let chain = versions["versions"].as_array().unwrap();
    assert_eq!(chain.len(), 4);
    assert_eq!(chain[0]["cid"], v1.to_string());
    assert_eq!(chain[2]["cid"], v3.to_string());
    assert!(chain[3].get("cid").is_none());
}

#[tokio::test]
async fn a_served_comment_round_trips_through_put_record() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;
    let written = ok(issue.comment(&world.stranger, "a drifter").await);
    let comment_uri = uri_of(&written);
    let v1 = cid_of(&written);
    let served = ok(record_at(&world, &repo, &comment_uri, None).await);
    let echoed = served["value"].clone();
    assert_eq!(
        echoed["body"]["$type"], MARKUP,
        "the served body is the lexicon's markdown union"
    );
    let verbatim = ok(contribution
        .put(&world.stranger, &comment_uri, &v1, echoed.clone())
        .await);
    assert_eq!(
        cid_of(&verbatim),
        v1,
        "a comment echoed back verbatim serves the record that already exists"
    );

    let mut rewritten = echoed;
    rewritten["body"]["text"] = json!("the drifter");
    ok(contribution
        .put(&world.stranger, &comment_uri, &v1, rewritten)
        .await);
    assert_eq!(
        ok(record_at(&world, &repo, &comment_uri, None).await)["value"]["body"]["text"],
        serde_json::json!("the drifter"),
        "a comment echoed back with the union shape kept writes the new text"
    );
}

#[tokio::test]
async fn comment_rejects_subjects_this_knot_doesnt_serve() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;
    let ticket = Ticket::on(&world, &repo);

    let missing = at_of(
        &repo,
        knot_types::RecordCollection::new(TICKET).unwrap(),
        &RecordRkey::new("3lubrptx57d33").unwrap(),
    );
    let rejected = failed(
        contribution
            .comment(&world.stranger, &missing, &issue.cid, "nope")
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&rejected, &["isn't a record on this knot"]);

    let edited_issue = ok(ticket
        .edit(&world.stranger, &issue.uri, &issue.cid, "kelp, again")
        .await);
    let current = cid_of(&edited_issue);
    let stale_subject = failed(
        issue.comment(&world.stranger, "nope").await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&stale_subject, &["strongRef CID is", "now has version"]);
    assert!(
        stale_subject["message"]
            .as_str()
            .unwrap()
            .contains(&current.to_string())
    );

    let on_state = at_of(
        &repo,
        knot_types::RecordCollection::new("cafe.oyster.gripe").unwrap(),
        &RecordRkey::new("3lubrptx57d44").unwrap(),
    );
    let wrong_collection = failed(
        contribution
            .comment(&world.stranger, &on_state, &current, "nope")
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(
        &wrong_collection,
        &["takes tickets and patches as comment subjects"],
    );

    let legacy = failed(
        create_as(
            &world,
            &world.stranger,
            &repo,
            &RecordCollection::new(LEGACY_COMMENT).unwrap(),
            None,
            retype(
                comment_record(&issue.uri, &current, "old world"),
                LEGACY_COMMENT,
            ),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&legacy, &["isn't a collection this knot takes"]);

    let minted = failed(
        create_as(
            &world,
            &world.stranger,
            &repo,
            &RecordCollection::new(COMMENT).unwrap(),
            Some(RecordRkey::new("3lubrptx57d55").unwrap()),
            comment_record(&issue.uri, &current, "mine"),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&minted, &["mints the record key"]);

    let empty = failed(
        contribution
            .comment(&world.stranger, &issue.uri, &current, "")
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&empty, &["unusable"]);

    let replied_wrong = failed(
        contribution
            .replying(
                &world.stranger,
                &issue.uri,
                &current,
                &issue.uri,
                &current,
                "nope",
            )
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&replied_wrong, &["the uri's collection is", "takes"]);

    let closed = ok(ticket
        .set_state(&world.stranger, &issue.uri, &current, TicketState::Closed)
        .await);
    let closed_cid = cid_of(&closed);
    ok(contribution
        .comment(&world.stranger, &issue.uri, &closed_cid, "still fine")
        .await);
}

fn at_of(repo: &RepoDid, collection: RecordCollection, rkey: &RecordRkey) -> AtUri<String> {
    knot_types::RecordAddress::new(collection, rkey.clone()).at_uri(repo)
}

#[tokio::test]
async fn reaction_answers_one_live_record_per_actor_subject_and_kind() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;

    let liked = ok(issue.react(&world.stranger, "❤️").await);
    names_its_change(&world, &liked).await;
    let like_uri = uri_of(&liked);
    let like_v1 = cid_of(&liked);
    assert!(
        like_uri
            .as_str()
            .starts_with(&format!("at://{}/{REACTION}/", repo.as_str()))
    );
    let record = ok(record_at(&world, &repo, &like_uri, None).await);
    assert_eq!(record["value"]["$type"], REACTION);
    assert_eq!(record["value"]["subject"]["uri"], issue.uri.as_str());
    assert_eq!(record["value"]["reaction"], "❤️");
    assert_eq!(
        record["value"]["x-tngl-editor"],
        world.stranger.did.as_str()
    );

    let again = ok(issue.react(&world.stranger, "❤️").await);
    assert!(
        again.get("x-tngl-change").is_none(),
        "a deduped reaction replays the first one, so no change was made"
    );
    assert_eq!(again["uri"], like_uri.as_str());
    assert_eq!(again["cid"], like_v1.to_string());
    assert_eq!(
        again["commit"]["rev"], liked["commit"]["rev"],
        "the second identical react should return the first commit"
    );
    assert_eq!(
        records_in(&world, &repo, &RecordCollection::new(REACTION).unwrap())
            .await
            .len(),
        1
    );

    let rocket = ok(issue.react(&world.stranger, "🚀").await);
    let rocket_uri = uri_of(&rocket);
    assert_ne!(rocket_uri, like_uri);
    let members = ok(issue.react(&world.member, "❤️").await);
    let members_uri = uri_of(&members);
    assert_ne!(members_uri, like_uri);
    assert_ne!(members_uri, rocket_uri);
    assert_eq!(
        records_in(&world, &repo, &RecordCollection::new(REACTION).unwrap())
            .await
            .len(),
        3
    );

    let put = failed(
        put_as(
            &world,
            &world.stranger,
            &repo,
            &RecordCollection::new(REACTION).unwrap(),
            rkey_of(&like_uri),
            json!({ "swapRecord": like_v1 }),
            json!({
                "$type": REACTION,
                "subject": { "uri": issue.uri, "cid": issue.cid },
                "reaction": "🚀"
            }),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&put, &["never edited"]);

    let erased = ok(contribution
        .erase(
            &world.member,
            &RecordCollection::new(REACTION).unwrap(),
            &like_uri,
            &like_v1,
        )
        .await);
    assert!(erased.get("uri").is_none());
    let (status, gone) = record_at(&world, &repo, &like_uri, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(gone["error"], "RecordNotFound");

    let reminted = ok(issue.react(&world.stranger, "❤️").await);
    assert_ne!(
        uri_of(&reminted),
        like_uri,
        "creating again after a delete has to produce a new record"
    );

    let denied = failed(
        contribution
            .erase(
                &world.stranger,
                &RecordCollection::new(REACTION).unwrap(),
                &members_uri,
                &cid_of(&members),
            )
            .await,
        StatusCode::FORBIDDEN,
    );
    assert!(denied["message"].as_str().unwrap().contains("author"));
}

#[tokio::test]
async fn reaction_opens_only_on_live_subjects() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;
    let ticket = Ticket::on(&world, &repo);
    let liked = ok(issue.react(&world.member, "❤️").await);
    let like_uri = uri_of(&liked);

    let edited = ok(ticket
        .edit(&world.stranger, &issue.uri, &issue.cid, "kelp, again")
        .await);
    let v2 = cid_of(&edited);
    let stale = failed(
        issue.react(&world.stranger, "👍").await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&stale, &["strongRef CID", &format!("now has version {v2}")]);

    let missing = at_of(
        &repo,
        knot_types::RecordCollection::new(TICKET).unwrap(),
        &RecordRkey::new("3lubrptx57d33").unwrap(),
    );
    let rejected = failed(
        contribution
            .react(&world.stranger, &missing, &v2, "👍")
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&rejected, &["isn't a record on this knot"]);

    ok(ticket.erase(&world.member, &issue.uri, &v2).await);
    let erased = failed(
        contribution
            .react(&world.member, &issue.uri, &v2, "❤️")
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&erased, &["was deleted"]);
    assert_eq!(
        ok(record_at(&world, &repo, &like_uri, None).await)["cid"],
        cid_of(&liked).to_string(),
        "the reaction should stay readable after its issue is deleted"
    );
}

#[tokio::test]
async fn comment_outlives_its_subject_on_record_reads() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;

    let written = ok(issue.comment(&world.stranger, "a drifter").await);
    let comment_uri = uri_of(&written);
    let comment_v1 = cid_of(&written);
    let (_, ticket_address) = knot_types::RecordAddress::parse_at_uri(&issue.uri).unwrap();

    ok(Ticket::on(&world, &repo)
        .erase(&world.member, &issue.uri, &issue.cid)
        .await);

    assert_eq!(
        ok(record_at(&world, &repo, &comment_uri, None).await)["cid"],
        comment_v1.to_string(),
        "the comment must stay readable after its issue is deleted"
    );
    assert_eq!(
        records_in(&world, &repo, &RecordCollection::new(COMMENT).unwrap()).await,
        vec![comment_uri.as_str().to_owned()]
    );
    assert!(
        records_in(&world, &repo, &RecordCollection::new(TICKET).unwrap())
            .await
            .is_empty()
    );
    assert_eq!(
        versions_page(&world, &comment_uri, None).await["versions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        world
            .state
            .social
            .of(&knot_acl::ReadGrant::internal(repo.clone()))
            .children_of(&ticket_address),
        knot_index::Resolved::Ready(Vec::new()),
        "the index shouldn't list children of a deleted issue"
    );
}

#[tokio::test]
async fn comment_embeds_a_commit_in_its_repo() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;

    let embed = json!({
        "$type": "org.tangled.embed.commit",
        "repo": repo.as_str(),
        "commit": { "$type": "org.tangled.git.oid", "oid": "a".repeat(40) },
    });
    let mut pinned = comment_record(&issue.uri, &issue.cid, "on this commit");
    pinned["embed"] = embed;
    let written = ok(contribution.create(&world.stranger, pinned).await);
    let record = ok(record_at(&world, &repo, &uri_of(&written), None).await);
    assert_eq!(
        record["value"]["embed"],
        json!({
            "$type": "org.tangled.embed.commit",
            "repo": repo.as_str(),
            "commit": { "$type": "org.tangled.git.oid", "oid": "a".repeat(40) },
        })
    );
}

#[tokio::test]
async fn comment_rejects_extras_it_cant_store() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;

    let rejected_with = |record: serde_json::Value| {
        let world = &world;
        let contribution = &contribution;
        async move {
            failed(
                contribution.create(&world.stranger, record).await,
                StatusCode::BAD_REQUEST,
            )
        }
    };

    let mut elsewhere = comment_record(&issue.uri, &issue.cid, "on a foreign commit");
    elsewhere["embed"] = json!({
        "$type": "org.tangled.embed.commit",
        "repo": "did:plc:elsewhere",
        "commit": { "oid": "a".repeat(40) },
    });
    message_contains(&rejected_with(elsewhere).await, &["embedded commit"]);

    let mut malformed = comment_record(&issue.uri, &issue.cid, "with a malformed blob");
    malformed["body"]["blobs"] = json!([{
        "$type": "org.tangled.markup.embed.image",
        "image": {
            "ref": { "$link": "not-a-cid" },
            "mimeType": "image/png",
            "size": 5
        }
    }]);
    message_contains(&rejected_with(malformed).await, &["unusable"]);
}

#[tokio::test]
async fn comment_subject_and_reply_are_fixed_at_open() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;

    let drifter = ok(issue.comment(&world.stranger, "a drifter").await);
    let drifter_uri = uri_of(&drifter);
    let drifter_v1 = cid_of(&drifter);
    let reply = ok(issue
        .replying(&world.stranger, &drifter_uri, &drifter_v1, "on the drifter")
        .await);
    let reply_uri = uri_of(&reply);
    let reply_v1 = cid_of(&reply);
    let never: crate::out::CidString =
        serde_json::from_value(json!(knot_types::dag_cbor_cid(b"never minted").to_string()))
            .unwrap();

    for (uri, from, record, want) in [
        (
            &reply_uri,
            &reply_v1,
            {
                let mut record = comment_record(&issue.uri, &issue.cid, "on the drifter, kept");
                record["subject"]["cid"] = json!(never.to_string());
                record
            },
            "subject is set at creation",
        ),
        (
            &reply_uri,
            &reply_v1,
            comment_record_replying(
                &issue.uri,
                &issue.cid,
                &drifter_uri,
                &never,
                "on the drifter, kept",
            ),
            "reply is set at creation",
        ),
        (
            &reply_uri,
            &reply_v1,
            comment_record(&issue.uri, &issue.cid, "on the drifter, kept"),
            "reply is set at creation",
        ),
        (
            &drifter_uri,
            &drifter_v1,
            comment_record_replying(
                &issue.uri,
                &issue.cid,
                &reply_uri,
                &reply_v1,
                "the drifter, kept",
            ),
            "reply is set at creation",
        ),
    ] {
        message_contains(
            &failed(
                contribution.put(&world.stranger, uri, from, record).await,
                StatusCode::BAD_REQUEST,
            ),
            &[want],
        );
    }

    let kept = ok(contribution
        .put(
            &world.stranger,
            &reply_uri,
            &reply_v1,
            comment_record_replying(
                &issue.uri,
                &issue.cid,
                &drifter_uri,
                &drifter_v1,
                "on the drifter, kept",
            ),
        )
        .await);
    assert_ne!(cid_of(&kept), reply_v1);

    let drifter_v2 = cid_of(&ok(issue
        .edit(
            &world.stranger,
            &drifter_uri,
            &drifter_v1,
            "the drifter, kept",
        )
        .await));
    let stale = failed(
        issue
            .replying(&world.stranger, &drifter_uri, &drifter_v1, "on the drifter")
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&stale, &["reply's strongRef CID is", "now has version"]);
    assert!(
        stale["message"]
            .as_str()
            .unwrap()
            .contains(&drifter_v2.to_string())
    );

    ok(issue
        .replying(&world.stranger, &drifter_uri, &drifter_v2, "on the drifter")
        .await);
}

#[tokio::test]
async fn reaction_accepts_any_live_record_as_subject() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;

    let drifter = ok(issue.comment(&world.stranger, "a drifter").await);
    let drifter_uri = uri_of(&drifter);
    let drifter_cid = cid_of(&drifter);

    ok(contribution
        .react(&world.member, &drifter_uri, &drifter_cid, "👀")
        .await);
    let on_comment = ok(contribution
        .react(&world.stranger, &drifter_uri, &drifter_cid, "👍")
        .await);
    let reaction_uri = uri_of(&on_comment);
    let reaction_cid = cid_of(&on_comment);
    ok(contribution
        .react(&world.member, &reaction_uri, &reaction_cid, "❤️")
        .await);

    assert_eq!(
        records_in(&world, &repo, &RecordCollection::new(REACTION).unwrap())
            .await
            .len(),
        3
    );
    assert_eq!(
        ok(record_at(&world, &repo, &reaction_uri, None).await)["value"]["subject"]["uri"],
        drifter_uri.as_str(),
        "a reaction can target any existing record in the repository"
    );
}

#[tokio::test]
async fn no_op_edit_by_stranger_is_still_forbidden() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;

    let owned = ok(issue.comment(&world.member, "owner's note").await);
    let owned_uri = uri_of(&owned);
    let owned_v1 = cid_of(&owned);

    let denied = failed(
        issue
            .edit(&world.stranger, &owned_uri, &owned_v1, "owner's note")
            .await,
        StatusCode::FORBIDDEN,
    );
    assert!(denied["message"].as_str().unwrap().contains("author"));
    assert_eq!(
        versions_page(&world, &owned_uri, None).await["versions"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "the rejected edit shouldn't add a version"
    );

    let minted = ok(issue
        .edit(&world.member, &owned_uri, &owned_v1, "owner's note")
        .await);
    assert_eq!(cid_of(&minted), owned_v1);
    let page = versions_page(&world, &owned_uri, None).await;
    let chain = page["versions"].as_array().unwrap();
    assert_eq!(chain.len(), 2);
    assert_eq!(
        chain[1]["cid"],
        owned_v1.to_string(),
        "an edit that doesn't change anything still adds a version with the same bytes"
    );
}

#[tokio::test]
async fn reaction_dedup_wont_answer_when_policy_rejects() {
    let (world, repo) = ticket_world().await;
    let contribution = Contribution::on(&world, &repo);
    let issue = contribution.opened(&world.stranger, "kelp").await;

    let liked = ok(issue.react(&world.stranger, "❤️").await);
    let like_uri = uri_of(&liked);

    assert_eq!(
        set_policy_as(
            &world,
            &world.member,
            &repo,
            ContributionPolicy::Collaborators
        )
        .await,
        StatusCode::OK
    );
    let shut_out = failed(
        issue.react(&world.stranger, "❤️").await,
        StatusCode::FORBIDDEN,
    );
    assert!(
        shut_out["message"]
            .as_str()
            .unwrap()
            .contains("contribution policy is collaborators")
    );

    assert_eq!(
        set_policy_as(&world, &world.member, &repo, ContributionPolicy::Anyone).await,
        StatusCode::OK
    );
    let again = ok(issue.react(&world.stranger, "❤️").await);
    assert_eq!(again["uri"], like_uri.as_str());
    assert_eq!(
        records_in(&world, &repo, &RecordCollection::new(REACTION).unwrap())
            .await
            .len(),
        1,
        "the rejected second react shouldn't create a duplicate"
    );
}

const LABEL_DEF: &str = "org.tangled.label.definition";

fn def_body(name: &str, color: Option<&str>) -> serde_json::Value {
    let mut body = json!({
        "$type": LABEL_DEF,
        "name": name,
        "createdAt": "2026-09-01T00:00:00Z",
    });
    if let Some(color) = color {
        body["color"] = json!(color);
    }
    body
}

async fn define_label(
    world: &World,
    repo: &RepoDid,
    slug: &str,
    name: &str,
    color: Option<&str>,
) -> (AtUri<String>, crate::out::CidString) {
    let written = ok(create_as(
        world,
        &world.member,
        repo,
        &RecordCollection::new(LABEL_DEF).unwrap(),
        Some(RecordRkey::new(slug).unwrap()),
        def_body(name, color),
    )
    .await);
    names_its_change(world, &written).await;
    (uri_of(&written), cid_of(&written))
}

async fn wontfix(world: &World, repo: &RepoDid) -> (AtUri<String>, crate::out::CidString) {
    define_label(world, repo, "wontfix", "wontfix", Some("#79ffe1")).await
}

#[tokio::test]
async fn label_defs_belong_to_the_owner_and_go_by_their_slug() {
    let (world, repo) = ticket_world().await;

    let refused = failed(
        create_as(
            &world,
            &world.stranger,
            &repo,
            &RecordCollection::new(LABEL_DEF).unwrap(),
            Some(RecordRkey::new("wontfix").unwrap()),
            def_body("wontfix", Some("#79ffe1")),
        )
        .await,
        StatusCode::FORBIDDEN,
    );
    message_contains(
        &refused,
        &["owner and collaborators can add, change or remove label defs"],
    );

    let refused_policy = failed(
        create_as(
            &world,
            &world.admin,
            &repo,
            &RecordCollection::new(LABEL_DEF).unwrap(),
            Some(RecordRkey::new("wontfix").unwrap()),
            def_body("wontfix", Some("#79ffe1")),
        )
        .await,
        StatusCode::FORBIDDEN,
    );
    message_contains(
        &refused_policy,
        &["owner and collaborators can add, change or remove label defs"],
    );

    let no_slug = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            &RecordCollection::new(LABEL_DEF).unwrap(),
            None,
            def_body("wontfix", Some("#79ffe1")),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&no_slug, &["slug"]);

    let (uri, cid) = wontfix(&world, &repo).await;
    assert_eq!(
        uri.as_str(),
        format!("at://{repo}/{LABEL_DEF}/wontfix"),
        "the def's record key is the slug the owner sent"
    );
    assert_eq!(
        records_in(&world, &repo, &RecordCollection::new(LABEL_DEF).unwrap()).await,
        vec![uri.as_str().to_owned()]
    );
    let served = ok(record_at(&world, &repo, &uri, None).await);
    assert_eq!(served["value"]["name"], "wontfix");
    assert_eq!(served["value"]["color"], "#79FFE1");
    assert_eq!(served["value"]["x-tngl-editor"], world.member.did.as_str());

    let duplicate = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            &RecordCollection::new(LABEL_DEF).unwrap(),
            Some(RecordRkey::new("wontfix").unwrap()),
            def_body("wontfix2", Some("#79ffe1")),
        )
        .await,
        StatusCode::CONFLICT,
    );
    message_contains(&duplicate, &["already stands"]);

    let edited = ok(put_as(
        &world,
        &world.member,
        &repo,
        &RecordCollection::new(LABEL_DEF).unwrap(),
        RecordRkey::new("wontfix").unwrap(),
        json!({ "swapRecord": cid }),
        def_body("never_happening", Some("#ff0000")),
    )
    .await);
    assert_eq!(uri_of(&edited).as_str(), uri.as_str());
    let renamed = ok(record_at(&world, &repo, &uri, None).await);
    assert_eq!(renamed["value"]["name"], "never_happening");

    let outsider = failed(
        put_as(
            &world,
            &world.stranger,
            &repo,
            &RecordCollection::new(LABEL_DEF).unwrap(),
            RecordRkey::new("wontfix").unwrap(),
            json!({ "swapRecord": cid_of(&edited) }),
            def_body("taken_over", Some("#79ffe1")),
        )
        .await,
        StatusCode::FORBIDDEN,
    );
    message_contains(
        &outsider,
        &["owner and collaborators can add, change or remove"],
    );

    ok(delete_as(
        &world,
        &world.member,
        &repo,
        &RecordCollection::new(LABEL_DEF).unwrap(),
        RecordRkey::new("wontfix").unwrap(),
        json!({ "swapRecord": cid_of(&edited) }),
    )
    .await);
    assert_eq!(
        records_in(&world, &repo, &RecordCollection::new(LABEL_DEF).unwrap()).await,
        Vec::<String>::new(),
        "the erased def stops serving, the way every social record does"
    );
}

#[tokio::test]
async fn collaborators_add_change_and_remove_label_defs() {
    let (world, repo) = ticket_world().await;
    let collection = RecordCollection::new(LABEL_DEF).unwrap();
    world.grandfather_collaborator(&repo, STRANGER_HOST);

    let written = ok(create_as(
        &world,
        &world.stranger,
        &repo,
        &collection,
        Some(RecordRkey::new("wontfix").unwrap()),
        def_body("wontfix", Some("#79ffe1")),
    )
    .await);
    let uri = uri_of(&written);
    assert_eq!(uri.as_str(), format!("at://{repo}/{LABEL_DEF}/wontfix"));
    let served = ok(record_at(&world, &repo, &uri, None).await);
    assert_eq!(
        served["value"]["x-tngl-editor"],
        world.stranger.did.as_str()
    );

    let renamed = ok(put_as(
        &world,
        &world.stranger,
        &repo,
        &collection,
        RecordRkey::new("wontfix").unwrap(),
        json!({ "swapRecord": cid_of(&written) }),
        def_body("renamed", None),
    )
    .await);
    let served = ok(record_at(&world, &repo, &uri, None).await);
    assert_eq!(served["value"]["name"], "renamed");

    ok(delete_as(
        &world,
        &world.stranger,
        &repo,
        &collection,
        RecordRkey::new("wontfix").unwrap(),
        json!({ "swapRecord": cid_of(&renamed) }),
    )
    .await);
    assert_eq!(
        records_in(&world, &repo, &collection).await,
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn erased_def_slug_stays_retired() {
    let (world, repo) = ticket_world().await;
    let (_, cid) = wontfix(&world, &repo).await;
    ok(delete_as(
        &world,
        &world.member,
        &repo,
        &RecordCollection::new(LABEL_DEF).unwrap(),
        RecordRkey::new("wontfix").unwrap(),
        json!({ "swapRecord": cid }),
    )
    .await);
    let refused = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            &RecordCollection::new(LABEL_DEF).unwrap(),
            Some(RecordRkey::new("wontfix").unwrap()),
            def_body("wontfix", Some("#79ffe1")),
        )
        .await,
        StatusCode::CONFLICT,
    );
    message_contains(&refused, &["was erased at", "slug stays retired"]);
    assert_eq!(
        records_in(&world, &repo, &RecordCollection::new(LABEL_DEF).unwrap()).await,
        Vec::<String>::new(),
        "the erased def doesn't serve, and the slug stays retired: one record address is \
         one object for life"
    );
}
#[tokio::test]
async fn tickets_cite_label_defs_the_repository_actually_serves() {
    let (world, repo) = ticket_world().await;
    let ticket = Ticket::on(&world, &repo);
    let (uri, v1) = ticket.opened(&world.stranger, "kelp").await;

    message_contains(
        &ticket
            .refused_create(TicketDraft::fresh(&repo).citing("wontfix").record)
            .await,
        &["wontfix", "isn't a label def on this repository"],
    );

    let refused = failed(
        ticket
            .put(
                &world.stranger,
                &uri,
                &v1,
                TicketDraft::fresh(&repo).citing("ghost").record,
            )
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&refused, &["ghost", "isn't a label def on this repository"]);

    let (_, def_cid) = wontfix(&world, &repo).await;
    ok(delete_as(
        &world,
        &world.member,
        &repo,
        &RecordCollection::new(LABEL_DEF).unwrap(),
        RecordRkey::new("wontfix").unwrap(),
        json!({ "swapRecord": def_cid }),
    )
    .await);
    message_contains(
        &ticket
            .refused_create(TicketDraft::fresh(&repo).citing("wontfix").record)
            .await,
        &["wontfix", "whose label def was deleted"],
    );
}

#[tokio::test]
async fn a_stranger_probing_a_taken_slug_hears_ownership_first() {
    let (world, repo) = ticket_world().await;
    wontfix(&world, &repo).await;
    let response = create_as(
        &world,
        &world.stranger,
        &repo,
        &RecordCollection::new(LABEL_DEF).unwrap(),
        Some(RecordRkey::new("wontfix").unwrap()),
        def_body("wontfix", Some("#79ffe1")),
    )
    .await;
    assert_eq!(response.0, StatusCode::FORBIDDEN);
    message_contains(
        &response.1,
        &["owner and collaborators can add, change or remove label defs"],
    );
}

mod pulls {
    use super::*;
    use knot_git::{EntryKind, NewCommit, RefUpdate, StagedAction, StagedChange};
    use knot_types::{Oid, RefName, UnixSeconds};

    const PULL: &str = "org.tangled.review.patch";
    const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

    fn main_ref() -> RefName {
        RefName::new("refs/heads/main").unwrap()
    }

    struct Pulls<'a> {
        world: &'a World,
        repo: &'a RepoDid,
    }

    impl<'a> Pulls<'a> {
        fn on(world: &'a World, repo: &'a RepoDid) -> Self {
            Self { world, repo }
        }

        fn git(&self) -> knot_git::Repo {
            self.world.layout.open(self.repo).unwrap()
        }

        fn set_main(&self, tip: Oid) {
            self.git()
                .update_ref(&RefUpdate::Create {
                    name: main_ref(),
                    new: tip,
                })
                .unwrap();
        }

        fn commit(&self, parents: &[Oid], staged: &[StagedChange], message: &str) -> Oid {
            let repo = self.git();
            let base_tree = parents
                .last()
                .map(|parent| tree_of_commit(&repo, *parent))
                .unwrap_or_else(|| Oid::from_hex(EMPTY_TREE).unwrap());
            let who = knot_git::Identity {
                name: knot_types::AuthorName::new("nel"),
                email: knot_types::Email::new("nel@oyster.cafe"),
                time: UnixSeconds::new(1_000),
                offset_seconds: 0,
            };
            repo.write_commit(&NewCommit {
                tree: repo.write_staged_tree(base_tree, staged).unwrap(),
                parents: parents.to_vec(),
                author: who.clone(),
                committer: who,
                message: message.to_string(),
                extra_headers: Vec::new(),
            })
            .unwrap()
        }

        fn commit_with(&self, parents: &[Oid], files: &[(&str, &str)], message: &str) -> Oid {
            let staged: Vec<StagedChange> = files
                .iter()
                .map(|(path, content)| StagedChange {
                    path: knot_types::RepoPath::new(*path).unwrap(),
                    action: StagedAction::Put {
                        content: content.as_bytes().to_vec(),
                        kind: EntryKind::Blob,
                    },
                })
                .collect();
            self.commit(parents, &staged, message)
        }

        async fn ticket(
            &self,
            actor: &Actor,
            title: &str,
        ) -> (AtUri<String>, crate::out::CidString) {
            let written = ok(Ticket::on(self.world, self.repo)
                .open(actor, title, "a forest")
                .await);
            (uri_of(&written), cid_of(&written))
        }

        fn record(&self, ticket: &AtUri<String>, base: Oid, head: Oid) -> serde_json::Value {
            json!({
                "ticket": rkey_of(ticket),
                "base": { "oid": base.to_hex() },
                "head": { "oid": head.to_hex() },
                "sourceRepo": self.repo
            })
        }

        async fn open(
            &self,
            actor: &Actor,
            record: serde_json::Value,
        ) -> (StatusCode, serde_json::Value) {
            submit_patch_as(self.world, actor, self.repo, record).await
        }

        async fn refused_open(&self, record: serde_json::Value) -> serde_json::Value {
            failed(
                self.open(&self.world.stranger, record).await,
                StatusCode::BAD_REQUEST,
            )
        }

        async fn at(&self, uri: &AtUri<String>) -> serde_json::Value {
            ok(record_at(self.world, self.repo, uri, None).await)
        }
    }

    async fn kelp_patch() -> (
        World,
        RepoDid,
        Oid,
        Oid,
        AtUri<String>,
        AtUri<String>,
        crate::out::CidString,
    ) {
        let (world, repo) = ticket_world().await;
        let pulls = Pulls::on(&world, &repo);
        let base = pulls.commit_with(&[], &[("kelp.txt", "forest")], "base");
        let head = pulls.commit_with(&[base], &[("kelp.txt", "reef")], "head");
        pulls.set_main(base);
        let (ticket, _) = pulls.ticket(&world.stranger, "kelp").await;
        let written = ok(pulls
            .open(&world.stranger, pulls.record(&ticket, base, head))
            .await);
        (
            world,
            repo,
            base,
            head,
            ticket,
            uri_of(&written),
            cid_of(&written),
        )
    }

    #[tokio::test]
    async fn opened_patch_writes_keep_refs_for_its_commits() {
        let (world, repo, base, head, _ticket, uri, _) = kelp_patch().await;
        let pulls = Pulls::on(&world, &repo);
        let record = pulls.at(&uri).await;
        assert_eq!(record["value"]["base"]["oid"], base.to_hex());
        assert_eq!(record["value"]["head"]["oid"], head.to_hex());
        assert_eq!(
            record["value"]["x-tngl-editor"],
            world.stranger.did.as_str()
        );
        let address = knot_types::RecordAddress::new(
            knot_types::RecordCollection::new(PULL).unwrap(),
            rkey_of(&uri),
        );
        for pinned in [base, head] {
            let keep = crate::git::keep_ref(&repo, &address, pinned).unwrap();
            assert_eq!(
                pulls.git().find_ref(&keep).unwrap(),
                Some(pinned),
                "an accepted patch's commits stay pinned by a keep ref"
            );
        }
    }

    #[tokio::test]
    async fn opening_rejects_ghost_heads_crossed_ranges_and_non_tickets() {
        let (world, repo) = ticket_world().await;
        let pulls = Pulls::on(&world, &repo);
        let base = pulls.commit_with(&[], &[("kelp.txt", "forest")], "base");
        pulls.set_main(base);
        let (ticket, _) = pulls.ticket(&world.stranger, "kelp").await;

        let ghost = Oid::from_hex(&"f".repeat(40)).unwrap();
        let refused = pulls.refused_open(pulls.record(&ticket, base, ghost)).await;
        message_contains(
            &refused,
            &["head", &ghost.to_hex(), "isn't a commit in this repository"],
        );

        let right = pulls.commit_with(&[], &[("rock.txt", "grey")], "right");
        let refused = pulls.refused_open(pulls.record(&ticket, base, right)).await;
        message_contains(
            &refused,
            &["isn't an ancestor of its head", &right.to_hex()],
        );

        let missing = AtUri::new_owned(format!("at://{repo}/{TICKET}/3lubrptx5zzzz")).unwrap();
        let refused = pulls.refused_open(pulls.record(&missing, base, base)).await;
        message_contains(&refused, &["isn't a record on this knot"]);

        let mut with_blobs = pulls.record(&ticket, base, base);
        with_blobs["blobs"] = json!([]);
        message_contains(
            &pulls.refused_open(with_blobs).await,
            &["unknown field", "blobs"],
        );
    }

    #[tokio::test]
    async fn a_patch_is_keyed_by_its_own_record_and_never_edited() {
        let (world, repo, base, head, ticket, uri, cid) = kelp_patch().await;
        let pulls = Pulls::on(&world, &repo);
        assert_eq!(
            rkey_of(&uri).as_str(),
            cid.to_string(),
            "the patch's record key is the CID of its own record"
        );

        let again = pulls.commit_with(&[head], &[("kelp.txt", "atoll")], "again");
        let refused = failed(
            put_as(
                &world,
                &world.stranger,
                &repo,
                &RecordCollection::new(PULL).unwrap(),
                rkey_of(&uri),
                json!({ "swapRecord": cid }),
                pulls.record(&ticket, base, again),
            )
            .await,
            StatusCode::BAD_REQUEST,
        );
        message_contains(&refused, &["a patch is immutable"]);

        let refused = failed(
            create_as(
                &world,
                &world.stranger,
                &repo,
                &RecordCollection::new(PULL).unwrap(),
                None,
                json!({
                    "$type": PULL,
                    "ticket": rkey_of(&ticket),
                    "base": { "oid": base.to_hex() },
                    "head": { "oid": again.to_hex() },
                    "createdAt": "2026-09-11T00:00:00Z"
                }),
            )
            .await,
            StatusCode::BAD_REQUEST,
        );
        message_contains(&refused, &["isn't a collection this knot takes"]);

        let resubmitted = ok(pulls
            .open(&world.stranger, pulls.record(&ticket, base, again))
            .await);
        let resubmitted_uri = uri_of(&resubmitted);
        let resubmitted_cid = cid_of(&resubmitted);
        assert_ne!(
            resubmitted_uri, uri,
            "resubmission is a new patch record, not an edit"
        );
        assert_eq!(
            rkey_of(&resubmitted_uri).as_str(),
            resubmitted_cid.to_string(),
            "the new patch is keyed by its own CID too"
        );
        assert_eq!(
            pulls.at(&resubmitted_uri).await["value"]["head"]["oid"],
            again.to_hex()
        );

        let repeated = ok(pulls
            .open(&world.stranger, pulls.record(&ticket, base, again))
            .await);
        assert_eq!(
            uri_of(&repeated),
            resubmitted_uri,
            "creating the same patch twice serves the one record both times"
        );
    }

    #[tokio::test]
    async fn a_ticket_targets_a_branch_that_exists() {
        let (world, repo) = ticket_world().await;
        let pulls = Pulls::on(&world, &repo);
        let base = pulls.commit_with(&[], &[("kelp.txt", "forest")], "base");
        pulls.set_main(base);
        pulls
            .git()
            .update_ref(&RefUpdate::Create {
                name: RefName::new("refs/heads/reef").unwrap(),
                new: base,
            })
            .unwrap();

        let tickets = Ticket::on(&world, &repo);
        let ticket = uri_of(&ok(tickets
            .create(&world.stranger, TicketDraft::fresh(&repo).on("reef").record)
            .await));
        let created = ok(record_at(&world, &repo, &ticket, None).await);
        assert_eq!(created["value"]["targetBranch"], "reef");

        for (draft, fragments) in [
            (
                TicketDraft::fresh(&repo).on("refs/heads/reef").record,
                vec!["without the refs/ prefix"],
            ),
            (
                TicketDraft::fresh(&repo).on("ghost").record,
                vec!["opens onto a branch", "ghost isn't one"],
            ),
        ] {
            message_contains(&tickets.refused_create(draft).await, &fragments);
        }
        let retargeted = failed(
            tickets
                .put(
                    &world.stranger,
                    &ticket,
                    &cid_of(&created),
                    TicketDraft::fresh(&repo).on("no-such-branch").record,
                )
                .await,
            StatusCode::BAD_REQUEST,
        );
        message_contains(
            &retargeted,
            &["targetBranch opens onto a branch", "no-such-branch"],
        );
    }
}

#[tokio::test]
async fn a_read_takes_a_good_token_or_none_and_refuses_a_bad_one() {
    let world = member_world();
    let repo = create_registered_repo(&world, "anemone").await;
    let method = nsid("com.atproto.sync.getRepoStatus");

    let anonymous = repo_status_as(&world, &repo, HeaderMap::new()).await;
    assert_eq!(anonymous.status(), StatusCode::OK);

    let token = mint(&world.stranger, &method);
    let credentialed = repo_status_as(&world, &repo, bearer(&token)).await;
    assert_eq!(credentialed.status(), StatusCode::OK);
    let again = repo_status_as(&world, &repo, bearer(&token)).await;
    assert_eq!(
        again.status(),
        StatusCode::OK,
        "a read token isn't single use"
    );

    let garbage = repo_status_as(&world, &repo, bearer("not.a.jwt")).await;
    assert_eq!(garbage.status(), StatusCode::UNAUTHORIZED);

    let wrong_method = mint(&world.stranger, &nsid("com.atproto.sync.getLatestCommit"));
    let misbound = repo_status_as(&world, &repo, bearer(&wrong_method)).await;
    assert_eq!(misbound.status(), StatusCode::UNAUTHORIZED);
}

// git and lfs paths look the repo up again after admission, so that second lookup has to stay on
// the repo the token was bound to
#[tokio::test]
async fn a_git_token_for_one_private_repo_finds_no_other_after_admission() {
    use axum::extract::FromRequestParts;

    let world = member_world();
    let squid = create_private_repo_helper(&world, "squid").await;
    let urchin = create_private_repo_helper(&world, "urchin").await;
    let State(state) = world.state();
    let (mut parts, _) = http::Request::new(()).into_parts();
    let peer = knot_pack::SocketPeer::from_request_parts(&mut parts, &())
        .await
        .unwrap();
    let finds = |viewer: &knot_acl::Viewer, repo: &RepoDid| {
        crate::resolve_repo_did(&*state, &crate::RepoDidSegment(repo.to_string()), viewer)
            .map(|grant| grant.repo().clone())
            .map_err(|error| error.status())
    };

    let fetch = nsid("org.tangled.git.uploadPack");
    let token = mint_for(
        &world.member,
        &fetch,
        &ServiceDid::new(squid.as_str()).unwrap(),
    );
    let bound = state
        .git_reader(
            peer,
            &bearer(&token),
            &crate::GitTarget::Did(squid.clone()),
            knot_pack::ReadKind::Fetch,
        )
        .await
        .unwrap();
    assert_eq!(finds(&bound, &squid), Ok(squid.clone()));
    assert_eq!(
        finds(&bound, &urchin),
        finds(&bound, &ghost()),
        "the owner's token for squid finds urchin like a missing repo"
    );

    let push = mint(&world.member, &nsid("org.tangled.git.receivePack"));
    let (_, knot_wide) = crate::authenticate_pusher(&*state, peer, &bearer(&push), None)
        .await
        .unwrap();
    assert_eq!(finds(&knot_wide, &squid), Ok(squid));
    assert_eq!(finds(&knot_wide, &urchin), Ok(urchin));
}
