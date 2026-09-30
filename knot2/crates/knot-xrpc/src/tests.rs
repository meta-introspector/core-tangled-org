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
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::StreamExt;
use http::{HeaderMap, HeaderValue, StatusCode, header::AUTHORIZATION};
use serde_json::json;
use tempfile::TempDir;

use knot_atproto::Atproto;
use knot_cobs::{CollaboratorsChange, CollaboratorsCob, Grant, MembersChange, MembersCob};
use knot_git::{Layout, Repo};
use knot_index::{Index, Resolved};
use knot_record::issue::IssueState;
use knot_runtime::{
    FakeHttp, HttpRequest, HttpResponse, HttpTransport, K256Signer, ManualClock, NetworkError,
    OsEntropy, SeededEntropy, Signer, UnixMicros,
};
use knot_secrets::{MasterKey, SealedStore};
use knot_types::{
    AccountDid, AdmissionPolicy, AtUri, AuthorName, ContributionPolicy, Email, KnotHostname,
    KnotId, OriginUrl, OwnerDid, RepoDid, RepoName, RepoRkey, UnixSeconds,
};

use crate::XrpcState;
use crate::collaborators::{add_collaborator, remove_collaborator};
use crate::members::{add_member, remove_member};

const KNOT_HOST: &str = "knot.nel.pet";
const ADMIN_HOST: &str = "admin.nel.pet";
const MEMBER_HOST: &str = "member.nel.pet";
const STRANGER_HOST: &str = "stranger.nel.pet";
const PASSERBY_HOST: &str = "passerby.nel.pet";

const ADD_MEMBER: &str = "sh.tangled.knot.addMember";
const REMOVE_MEMBER: &str = "sh.tangled.knot.removeMember";
const BAN: &str = "sh.tangled.knot.ban";
const UNBAN: &str = "sh.tangled.knot.unban";
const CREATE: &str = "sh.tangled.repo.create";
const RESERVE: &str = "sh.tangled.repo.reserveKey";
const DELETE: &str = "sh.tangled.repo.delete";
const RENAME: &str = "sh.tangled.repo.rename";
const SET_POLICY: &str = "sh.tangled.repo.setContributionPolicy";
const ADD_COLLAB: &str = "sh.tangled.repo.addCollaborator";
const REMOVE_COLLAB: &str = "sh.tangled.repo.removeCollaborator";
const SET_DEFAULT: &str = "sh.tangled.repo.setDefaultBranch";
const DELETE_BRANCH: &str = "sh.tangled.repo.deleteBranch";
const MERGE: &str = "sh.tangled.repo.merge";
const FORK_SYNC: &str = "sh.tangled.repo.forkSync";
const DESCRIBE_REPO: &str = "sh.tangled.repo.describeRepo";
const HIDDEN_REF: &str = "sh.tangled.repo.hiddenRef";

type Responder = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, NetworkError> + Send + Sync>;
type SharedState = Arc<XrpcState<FakeHttp<Responder>, Arc<ManualClock>>>;

static JTI: AtomicU64 = AtomicU64::new(0);

fn knot_did() -> KnotId {
    KnotId::new(format!("did:web:{KNOT_HOST}")).unwrap()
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

fn did_web_doc(did: &str, sec1: &[u8], pds: &str) -> Bytes {
    let multikey = knot_types::crypto::multikey(0xe7, sec1);
    Bytes::from(
        serde_json::to_vec(&json!({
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
                "serviceEndpoint": pds
            }]
        }))
        .unwrap(),
    )
}
fn repo_account_doc(did: &str, multikey: &str, pds: &str) -> Bytes {
    Bytes::from(
        serde_json::to_vec(&json!({
            "id": did,
            "verificationMethod": [{
                "id": format!("{did}#atproto"),
                "type": "Multikey",
                "controller": did,
                "publicKeyMultibase": multikey
            }],
            "service": [{
                "id": "#atproto_pds",
                "type": "AtprotoPersonalDataServer",
                "serviceEndpoint": pds
            }]
        }))
        .unwrap(),
    )
}

fn mint(actor: &Actor, nsid: &str) -> String {
    mint_for(actor, nsid, &format!("did:web:{KNOT_HOST}"))
}

fn mint_for(actor: &Actor, nsid: &str, audience: &str) -> String {
    let jti = JTI.fetch_add(1, Ordering::Relaxed);
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256K","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(
        serde_json::to_vec(&json!({
            "iss": actor.did.as_str(),
            "aud": audience,
            "exp": 1_100,
            "iat": 999,
            "jti": format!("nonce-{jti}"),
            "lxm": nsid,
        }))
        .unwrap(),
    );
    let signing_input = format!("{header}.{payload}");
    let signature = actor.signer.sign(signing_input.as_bytes());
    format!(
        "{signing_input}.{}",
        URL_SAFE_NO_PAD.encode(signature.as_bytes())
    )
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

async fn repo_status(world: &World, did: &RepoDid) -> serde_json::Value {
    json_of(
        crate::atproto::sync_get_repo_status(
            State(Arc::clone(&world.state)),
            axum::extract::Query(crate::atproto::DidParams {
                did: crate::atproto::RepoSubject::Did(did.clone()),
            }),
        )
        .await
        .unwrap(),
    )
    .await
}

async fn call<F, Fut>(
    world: &World,
    handler: F,
    actor: &Actor,
    nsid: &str,
    value: serde_json::Value,
) -> Response
where
    F: FnOnce(State<SharedState>, HeaderMap, crate::Method, Bytes) -> Fut,
    Fut: std::future::Future<Output = Result<Response, crate::XrpcError>>,
{
    let token = mint(actor, nsid);
    into_response(
        handler(
            world.state(),
            bearer(&token),
            crate::Method::from_nsid(nsid),
            body(value),
        )
        .await,
    )
}

async fn as_member<F, Fut>(
    world: &World,
    handler: F,
    nsid: &str,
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
    nsid: &str,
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
    nsid: &str,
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

fn resolve(world: &World, rkey: &str) -> Resolved<Option<RepoDid>> {
    world
        .state
        .index
        .resolve_repo(&member_owner(), &RepoRkey::new(rkey).unwrap())
}

fn bootstrap(
    dir: &TempDir,
    rebuild: bool,
    object_format: knot_types::ObjectFormat,
) -> (Layout, Arc<Index>, PathBuf) {
    let scan_path = dir.path().join("repos");
    std::fs::create_dir_all(&scan_path).unwrap();
    let knot = knot_did();
    let layout = Layout::new(&scan_path)
        .with_object_format(object_format)
        .reserving_meta(&knot)
        .unwrap();
    layout.bootstrap_meta(&knot).unwrap();
    let meta_path = layout.meta_path(&knot).unwrap();
    let index = Arc::new(Index::new(meta_path.clone(), layout.clone()));
    if rebuild {
        index.rebuild().unwrap();
    }
    (layout, index, meta_path)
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
    boot: (Layout, Arc<Index>, PathBuf),
    responder: Responder,
    admission: AdmissionPolicy,
    reservations: Arc<crate::Reservations>,
    git_http: Arc<dyn HttpTransport>,
    WriteSide {
        rate: writes,
        social_budget,
    }: WriteSide,
) -> (SharedState, Arc<ManualClock>) {
    let (layout, index, meta_path) = boot;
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
    let state = Arc::new(XrpcState {
        blobs: Default::default(),
        imports: crate::imports::ImportQueue::channel().0,
        layout,
        index,
        atproto,
        secrets,
        entropy: Arc::new(OsEntropy),
        invite_codes: Default::default(),
        ci_logs: None,
        admins: BTreeSet::from([account(ADMIN_HOST)]),
        admission,
        contribution_policy: knot_types::ContributionPolicy::Anyone,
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
        committer: crate::Committer {
            name: AuthorName::new("Tangled"),
            email: Email::new("noreply@tangled.sh"),
        },
        byte_limits: crate::ByteLimits::default(),
        budgets: crate::Budgets::default(),
        git_http,
        pack_limits: knot_pack::PackLimits::default(),
        service_owner: account(ADMIN_HOST),
        subscriber_gate: Arc::new(knot_events::SubscriberGate::new(
            knot_events::GlobalSubscriberLimit::new(16),
            knot_events::PerPeerSubscriberLimit::new(8),
        )),
        maintenance: knot_maintenance::MaintenanceHandle::disabled(),
        appview: knot_types::AppviewEndpoint::new("https://tangled.test").unwrap(),
        slots: knot_resource::Slots::testing(8),
        lfs: None,
        catalog: Arc::new(knot_messages::Catalog::defaults()),
        firehose: Arc::new(knot_events::EventLog::new(
            Arc::clone(&clock),
            knot_events::ReplayBounds::new(
                knot_events::ReplayEvents::new(1024).unwrap(),
                knot_events::ReplayBytes::new(16 << 20).unwrap(),
            ),
        )),
        rkeys: Default::default(),
    });
    (state, clock)
}

fn world_responder(
    pubkeys: HashMap<String, Vec<u8>>,
    repo_docs: Arc<Mutex<HashMap<String, String>>>,
    pds_records: Arc<Mutex<HashMap<String, StatusCode>>>,
    pds_bodies: Arc<Mutex<HashMap<String, Bytes>>>,
    reads: Arc<AtomicUsize>,
) -> Responder {
    let doc_url = format!("https://{KNOT_HOST}");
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
            if let Some(body) = pds_bodies.lock().get(&rkey).cloned() {
                return Ok(HttpResponse {
                    status: StatusCode::OK,
                    headers: http::HeaderMap::new(),
                    body,
                });
            }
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
        if let Some(multikey) = repo_docs.lock().get(host).cloned() {
            return Ok(HttpResponse {
                status: StatusCode::OK,
                headers: http::HeaderMap::new(),
                body: repo_account_doc(
                    &format!("did:web:{host}"),
                    &multikey,
                    &format!("https://{KNOT_HOST}"),
                ),
            });
        }
        match pubkeys.get(host) {
            Some(sec1) => Ok(HttpResponse {
                status: StatusCode::OK,
                headers: http::HeaderMap::new(),
                body: did_web_doc(&format!("did:web:{host}"), sec1, &doc_url),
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
    admin: Actor,
    member: Actor,
    stranger: Actor,
    passerby: Actor,
    repo_docs: Arc<Mutex<HashMap<String, String>>>,
    pds_records: Arc<Mutex<HashMap<String, StatusCode>>>,
    pds_bodies: Arc<Mutex<HashMap<String, Bytes>>>,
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

    fn with_pending_limit(limit: usize) -> Self {
        Self::build(
            limit,
            limit,
            AdmissionPolicy::Closed,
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
        let (layout, index, meta_path) = bootstrap(&dir, true, object_format);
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
        let pds_bodies: Arc<Mutex<HashMap<String, Bytes>>> = Arc::new(Mutex::new(HashMap::new()));
        let reads = Arc::new(AtomicUsize::new(0));
        let responder = world_responder(
            pubkeys,
            Arc::clone(&repo_docs),
            Arc::clone(&pds_records),
            Arc::clone(&pds_bodies),
            Arc::clone(&reads),
        );
        let (state, clock) = state_from(
            &dir,
            (layout.clone(), index, meta_path),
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
            admin,
            member,
            stranger,
            passerby,
            repo_docs,
            pds_records,
            pds_bodies,
            clock,
            reads,
        }
    }

    fn state(&self) -> State<SharedState> {
        State(Arc::clone(&self.state))
    }

    fn publish_pds_record(&self, rkey: &str) {
        self.respond_pds_record(rkey, StatusCode::OK);
    }

    fn respond_pds_record(&self, rkey: &str, status: StatusCode) {
        self.pds_records.lock().insert(rkey.to_string(), status);
    }
    fn publish_repo_doc(&self, host: &str, multikey: &str) {
        self.repo_docs
            .lock()
            .insert(host.to_string(), multikey.to_string());
    }

    fn publish_remote_def(&self, rkey: &str, value: serde_json::Value) {
        self.pds_bodies.lock().insert(
            rkey.to_string(),
            Bytes::from(
                serde_json::to_vec(&json!({
                    "uri": format!("at://did/sh.tangled.label.definition/{rkey}"),
                    "cid": "bafyreihdwdhef9h1o6xtmxpgpkwp0shftvtjhu2suxcbhelperphpriljku",
                    "value": value
                }))
                .unwrap(),
            ),
        );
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
        E: knot_cob::Evaluate<State = knot_cobs::Roll>,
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
                "{} roll objects under namespace that allows one",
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

    fn on_roll(&self, repo: Option<&RepoDid>, subject: &AccountDid) -> Resolved<bool> {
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
    let (state, clock) = state_from(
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
    let pds = format!("https://{KNOT_HOST}");
    Box::new(move |request: &HttpRequest| {
        let post = request.method == http::Method::POST;
        let host = request.url.host_str().unwrap_or_default();
        Ok(HttpResponse {
            status: if post { post_status() } else { StatusCode::OK },
            headers: http::HeaderMap::new(),
            body: if post {
                Bytes::new()
            } else {
                did_web_doc(&format!("did:web:{host}"), &sec1, &pds)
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
    let pds = format!("https://{KNOT_HOST}");
    Box::new(move |request: &HttpRequest| {
        let host = request.url.host_str().unwrap_or_default();
        if host != "plc.directory" {
            return Ok(reply(
                StatusCode::OK,
                did_web_doc(&format!("did:web:{host}"), &sec1, &pds),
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
            bearer(&mint(&admin, CREATE)),
            crate::Method::from_nsid(CREATE),
            body(json!({ "rkey": "anemone", "name": "anemone" })),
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
    SweptRepo {
        _dir,
        state,
        clock,
        did,
        fake,
        create_status,
    }
}

fn subject_body(repo: Option<&RepoDid>, subject: &AccountDid) -> serde_json::Value {
    match repo {
        None => json!({ "subject": subject.as_str() }),
        Some(repo) => json!({ "repo": repo.as_str(), "subject": subject.as_str() }),
    }
}

async fn offer(world: &World, repo: Option<&RepoDid>, subject: &AccountDid) -> StatusCode {
    let body = subject_body(repo, subject);
    match repo {
        None => as_admin(world, add_member, ADD_MEMBER, body).await,
        Some(_) => as_member(world, add_collaborator, ADD_COLLAB, body).await,
    }
    .status()
}

async fn create_repo_helper(world: &World, name: &str) -> RepoDid {
    assert_eq!(
        as_member(
            world,
            crate::repos::create_repo,
            CREATE,
            json!({ "rkey": name, "name": name })
        )
        .await
        .status(),
        StatusCode::OK
    );
    match resolve(world, name) {
        Resolved::Ready(Some(did)) => did,
        other => panic!("Repo {name} wasn't registered: {other:?}"),
    }
}

async fn create_status(world: &World, actor: &Actor, value: serde_json::Value) -> StatusCode {
    call(world, crate::repos::create_repo, actor, CREATE, value)
        .await
        .status()
}

async fn reserve_status(world: &World, actor: &Actor, did: &str) -> StatusCode {
    call(
        world,
        crate::repos::reserve_key,
        actor,
        RESERVE,
        json!({ "repoDid": did }),
    )
    .await
    .status()
}

async fn reserve_repo_key(world: &World, did_web: &str) -> String {
    let response = as_member(
        world,
        crate::repos::reserve_key,
        RESERVE,
        json!({ "repoDid": did_web }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let key = json_of(response).await["key"].as_str().unwrap().to_string();
    let host = did_web.strip_prefix("did:web:").unwrap();
    world.publish_repo_doc(host, &key);
    key
}

async fn rename_repo_as(world: &World, actor: &Actor, repo: &RepoDid, rkey: &str) -> StatusCode {
    call(
        world,
        crate::repos::rename_repo,
        actor,
        RENAME,
        json!({ "repo": repo, "rkey": rkey, "name": rkey }),
    )
    .await
    .status()
}

async fn set_policy_response(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    policy: knot_types::ContributionPolicy,
) -> axum::response::Response {
    call(
        world,
        crate::repos::set_contribution_policy,
        actor,
        SET_POLICY,
        json!({ "repo": repo, "contributionPolicy": policy }),
    )
    .await
}

async fn set_policy_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    policy: knot_types::ContributionPolicy,
) -> StatusCode {
    set_policy_response(world, actor, repo, policy)
        .await
        .status()
}

#[tokio::test]
async fn a_repository_takes_the_knots_default_policy_and_its_owner_or_the_operator_moves_it() {
    let world = World::new();
    world.grandfather(MEMBER_HOST);
    let repo = create_repo_helper(&world, "anemone").await;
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
        StatusCode::OK,
        "Operator answers for text this knot serves; policy is the operator's to move"
    );
    assert_eq!(
        policy_now(),
        Resolved::Ready(Some(ContributionPolicy::Anyone))
    );
    assert_eq!(
        set_policy_as(&world, &world.admin, &repo, ContributionPolicy::Anyone).await,
        StatusCode::OK,
        "setting the same policy again doesn't write change. It still answers 200"
    );
}

#[tokio::test]
async fn a_second_write_inside_one_account_s_burst_answers_429_named_by_bucket() {
    let world = World::with_write_burst(1);
    world.grandfather(MEMBER_HOST);
    let repo = create_repo_helper(&world, "anemone").await;
    let response = set_policy_response(
        &world,
        &world.member,
        &repo,
        ContributionPolicy::Collaborators,
    )
    .await;
    assert_eq!(
        response.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "create spent member's one token: next write is over the burst"
    );
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["bucket"], "actor-writes");
    assert_eq!(
        set_policy_as(
            &world,
            &world.admin,
            &repo,
            ContributionPolicy::Collaborators
        )
        .await,
        StatusCode::OK,
        "The limit is the writer's, leaving another account's token untouched"
    );
}

const CREATE_RECORD: &str = "com.atproto.repo.createRecord";
const PUT_RECORD: &str = "com.atproto.repo.putRecord";
const DELETE_RECORD: &str = "com.atproto.repo.deleteRecord";
const ISSUE: &str = "sh.tangled.repo.issue";
const ISSUE_STATE: &str = "sh.tangled.repo.issue.state";
const OPEN: &str = "sh.tangled.repo.issue.state.open";
const CLOSED: &str = "sh.tangled.repo.issue.state.closed";

async fn on_repo<F, Fut>(
    world: &World,
    handler: F,
    actor: &Actor,
    nsid: &str,
    repo: &RepoDid,
    value: serde_json::Value,
) -> (StatusCode, serde_json::Value)
where
    F: FnOnce(State<SharedState>, HeaderMap, crate::Method, Bytes) -> Fut,
    Fut: Future<Output = Result<Response, crate::XrpcError>>,
{
    let token = mint_for(actor, nsid, repo.as_str());
    let response = into_response(
        handler(
            world.state(),
            bearer(&token),
            crate::Method::from_nsid(nsid),
            body(value),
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

fn issue_record(repo: &RepoDid, title: &str, text: &str) -> serde_json::Value {
    json!({
        "$type": ISSUE,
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
    collection: &str,
    rkey: Option<String>,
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
        CREATE_RECORD,
        repo,
        value,
    )
    .await
}

async fn put_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    collection: &str,
    rkey: String,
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
        PUT_RECORD,
        repo,
        value,
    )
    .await
}

async fn delete_as(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    collection: &str,
    rkey: String,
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
        DELETE_RECORD,
        repo,
        value,
    )
    .await
}

async fn open_issue(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    title: &str,
    text: &str,
) -> (StatusCode, serde_json::Value) {
    create_as(
        world,
        actor,
        repo,
        ISSUE,
        None,
        issue_record(repo, title, text),
    )
    .await
}

async fn edit_issue(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    uri: &AtUri<String>,
    from: &crate::out::CidString,
    title: &str,
) -> (StatusCode, serde_json::Value) {
    put_as(
        world,
        actor,
        repo,
        ISSUE,
        rkey_of(uri),
        json!({ "swapRecord": from }),
        issue_record(repo, title, "kelp forest"),
    )
    .await
}

async fn transition(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    uri: &AtUri<String>,
    state: IssueState,
) -> (StatusCode, serde_json::Value) {
    create_as(
        world,
        actor,
        repo,
        ISSUE_STATE,
        None,
        json!({
            "$type": ISSUE_STATE,
            "issue": uri,
            "state": state,
            "createdAt": "2026-09-11T00:00:00Z"
        }),
    )
    .await
}

async fn delete_issue(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    uri: &AtUri<String>,
    from: &crate::out::CidString,
) -> (StatusCode, serde_json::Value) {
    delete_as(
        world,
        actor,
        repo,
        ISSUE,
        rkey_of(uri),
        json!({ "swapRecord": from }),
    )
    .await
}

fn rkey_of(uri: &AtUri<String>) -> String {
    uri.rkey()
        .expect("An AT-URI ends in a record key")
        .as_ref()
        .to_owned()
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
        rkey: knot_types::UriRkey::new(rkey_of(uri)).unwrap(),
        cid,
    }
}

async fn record_at(
    world: &World,
    repo: &RepoDid,
    uri: &AtUri<String>,
    cid: Option<&crate::out::CidString>,
) -> (StatusCode, serde_json::Value) {
    let response = into_response(
        crate::atproto::repo_get_record(
            world.state(),
            crate::query::ValidatedQuery(record_of(repo, uri, cid.cloned())),
        )
        .await,
    );
    let status = response.status();
    (status, json_of(response).await)
}

async fn records_in(world: &World, repo: &RepoDid, collection: &str) -> Vec<String> {
    let params: crate::atproto::ListRecordsParams =
        serde_json::from_value(json!({ "repo": repo, "collection": collection })).unwrap();
    let listed = json_of(
        crate::atproto::repo_list_records(world.state(), crate::query::ValidatedQuery(params))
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
    let (limit, cursor) = paging.map_or_else(Default::default, |(limit, cursor)| {
        (
            crate::query::Limit::literal(limit),
            crate::query::Offset::new(cursor),
        )
    });
    json_of(into_response(
        crate::social::list_cob_versions(
            world.state(),
            crate::query::ValidatedQuery(crate::social::VersionsQuery {
                uri: uri.clone(),
                limit,
                cursor,
            }),
        )
        .await,
    ))
    .await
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

async fn issue_world() -> (World, RepoDid) {
    let world = World::new();
    world.grandfather(MEMBER_HOST);
    let repo = create_repo_helper(&world, "anemone").await;
    (world, repo)
}

async fn opened(
    world: &World,
    actor: &Actor,
    repo: &RepoDid,
    title: &str,
) -> (AtUri<String>, crate::out::CidString) {
    let written = ok(open_issue(world, actor, repo, title, "a forest").await);
    (uri_of(&written), cid_of(&written))
}

fn uri_of(body: &serde_json::Value) -> AtUri<String> {
    AtUri::new_owned(body["uri"].as_str().unwrap()).unwrap()
}

fn cid_of(body: &serde_json::Value) -> crate::out::CidString {
    serde_json::from_value(body["cid"].clone()).unwrap()
}

#[tokio::test]
async fn stranger_opens_issues_until_policy_closes_and_reads_collaborators_remedy() {
    let (world, repo) = issue_world().await;

    let written = ok(open_issue(&world, &world.stranger, &repo, "kelp", "a forest").await);
    let uri = uri_of(&written);
    assert!(
        uri.as_str()
            .starts_with(&format!("at://{}/{ISSUE}/", repo.as_str()))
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
    assert_eq!(record["value"]["$type"], ISSUE);
    assert_eq!(record["value"]["repo"], repo.as_str());
    assert_eq!(record["value"]["title"], "kelp");
    assert_eq!(record["value"]["body"], "a forest");
    assert_eq!(
        record["value"]["x-tngl-editor"],
        world.stranger.did.as_str(),
        "the editor ought to be the authenticated writer, never the repo DID"
    );
    assert_eq!(
        records_in(&world, &repo, ISSUE).await,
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
        open_issue(&world, &world.stranger, &repo, "urchin", "").await,
        StatusCode::FORBIDDEN,
    );
    message_contains(
        &rejected,
        &["stranger", "collaborators", "add you as a collaborator"],
    );
    ok(open_issue(&world, &world.member, &repo, "urchin", "").await);
}

#[tokio::test]
async fn stock_routes_dispatch_on_collection_and_reject_foreign_collections() {
    let (world, repo) = issue_world().await;
    let (uri, cid) = opened(&world, &world.stranger, &repo, "kelp").await;

    let minted = failed(
        create_as(
            &world,
            &world.stranger,
            &repo,
            ISSUE,
            Some(rkey_of(&uri)),
            issue_record(&repo, "again", ""),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&minted, &["mints the record key"]);

    futures::stream::iter([Some("3lubrptx57d22".to_owned()), None])
        .for_each(|rkey| {
            let (world, repo) = (&world, &repo);
            async move {
                let rejected = failed(
                    create_as(
                        world,
                        &world.stranger,
                        repo,
                        "com.example.gripe",
                        rkey,
                        retype(issue_record(repo, "no", ""), "com.example.gripe"),
                    )
                    .await,
                    StatusCode::BAD_REQUEST,
                );
                message_contains(&rejected, &["isn't a collection this knot takes"]);
            }
        })
        .await;

    let wrong_type = failed(
        create_as(
            &world,
            &world.stranger,
            &repo,
            ISSUE,
            None,
            retype(issue_record(&repo, "kelp", ""), "sh.tangled.repo.pull"),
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
            ISSUE,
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
            ISSUE,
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
            ISSUE_STATE,
            rkey_of(&uri),
            json!({ "swapRecord": cid }),
            json!({
                "$type": ISSUE_STATE,
                "issue": uri,
                "state": OPEN,
                "createdAt": "2026-09-11T00:00:00Z"
            }),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&edit_state, &["never edited"]);
}

#[tokio::test]
async fn rewrites_chain_editors_and_erasure_tombstones_record_and_bytes() {
    let (world, repo) = issue_world().await;
    let first = ok(open_issue(&world, &world.stranger, &repo, "kelp", "a forest").await);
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

    let second = ok(edit_issue(&world, &world.stranger, &repo, &uri, &v1, "kelp, again").await);
    let v2 = cid_of(&second);
    assert_ne!(v1, v2);

    let stale = failed(
        edit_issue(&world, &world.stranger, &repo, &uri, &v1, "kelp, thrice").await,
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
        edit_issue(
            &world,
            &world.passerby,
            &repo,
            &uri,
            &v2,
            "kelp, by the passerby",
        )
        .await,
        StatusCode::FORBIDDEN,
    );
    assert_eq!(records_in(&world, &repo, ISSUE).await.len(), 1);

    let same = ok(edit_issue(&world, &world.stranger, &repo, &uri, &v2, "kelp, again").await);
    assert_eq!(
        same["cid"],
        v2.to_string(),
        "Without writing, an edit that doesn't change anything oughtta answer the standing version"
    );
    assert_eq!(same["commit"], second["commit"]);

    let third = ok(edit_issue(
        &world,
        &world.member,
        &repo,
        &uri,
        &v2,
        "kelp, by the owner",
    )
    .await);
    let v3 = cid_of(&third);
    let record = ok(record_at(&world, &repo, &uri, None).await);
    assert_eq!(record["cid"], v3.to_string());
    assert_eq!(record["value"]["title"], "kelp, by the owner");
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
            ISSUE,
            rkey_of(&uri),
            json!({ "swapRecord": "bafyreidoesnotparse" }),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    let deleted = ok(delete_issue(&world, &world.member, &repo, &uri, &v3).await);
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
    assert!(records_in(&world, &repo, ISSUE).await.is_empty());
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
        delete_issue(&world, &world.member, &repo, &uri, &v1).await,
        StatusCode::NOT_FOUND,
    );
    assert_eq!(again["message"], format!("issue at {uri} was deleted"));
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
        crate::query::ValidatedQuery(crate::atproto::SyncRecordParams {
            did: crate::atproto::RepoSubject::Did(repo.clone()),
            collection: knot_types::RecordCollection::new(
                uri.collection()
                    .expect("An AT-URI has a collection")
                    .as_str(),
            )
            .unwrap(),
            rkey: knot_types::UriRkey::new(rkey_of(uri)).unwrap(),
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
        .expect("issue_world enables the chain")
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
        knot_types::RecordRkey::new(rkey_of(uri)).unwrap(),
    );
    let object = match world.state.index.social_object_at(repo, &address) {
        knot_index::Resolved::Ready(Some(object)) => object,
        other => panic!("the written issue ought to project to an object, got {other:?}"),
    };
    let type_name = knot_types::TypeName::new(ISSUE).unwrap();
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
    let (world, repo) = issue_world().await;
    let before = tip_rev(&world, &repo);
    let first = ok(open_issue(&world, &world.stranger, &repo, "kelp", "a forest").await);
    let uri = uri_of(&first);
    let v1 = cid_of(&first);
    let birth = first["commit"]["rev"].as_str().unwrap().to_owned();
    let second = ok(edit_issue(&world, &world.stranger, &repo, &uri, &v1, "kelp, again").await);
    let v2 = cid_of(&second);
    ok(delete_issue(&world, &world.stranger, &repo, &uri, &v2).await);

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
        records_in(&world, &repo, ISSUE).await.is_empty(),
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
async fn state_transition_belongs_to_author_or_maintainer_and_repeat_answers_409() {
    let (world, repo) = issue_world().await;
    let (uri, _) = opened(&world, &world.stranger, &repo, "kelp").await;

    failed(
        transition(&world, &world.stranger, &repo, &uri, IssueState::Open).await,
        StatusCode::CONFLICT,
    );

    let closed = ok(transition(&world, &world.stranger, &repo, &uri, IssueState::Closed).await);
    let state_uri = closed["uri"].as_str().unwrap().to_owned();
    assert!(state_uri.starts_with(&format!("at://{}/{ISSUE_STATE}/", repo.as_str())));
    let state = AtUri::<String>::new_owned(state_uri).unwrap();
    let record = ok(record_at(&world, &repo, &state, None).await);
    assert_eq!(record["value"]["$type"], ISSUE_STATE);
    assert_eq!(record["value"]["issue"], uri.as_str());
    assert_eq!(record["value"]["state"], CLOSED);

    failed(
        transition(&world, &world.stranger, &repo, &uri, IssueState::Closed).await,
        StatusCode::CONFLICT,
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
    ok(transition(&world, &world.admin, &repo, &uri, IssueState::Open).await);
    failed(
        transition(&world, &world.member, &repo, &uri, IssueState::Open).await,
        StatusCode::CONFLICT,
    );
    assert_eq!(records_in(&world, &repo, ISSUE_STATE).await.len(), 2);
    let shut_out = failed(
        transition(&world, &world.stranger, &repo, &uri, IssueState::Closed).await,
        StatusCode::FORBIDDEN,
    );
    assert!(
        shut_out["message"]
            .as_str()
            .unwrap()
            .ends_with("or to open the contribution policy to members or anyone, thanks."),
        "{shut_out}"
    );
    assert_eq!(
        set_policy_as(&world, &world.member, &repo, ContributionPolicy::Anyone).await,
        StatusCode::OK
    );

    let (owners, _) = opened(&world, &world.member, &repo, "urchin").await;
    let rejected = failed(
        transition(&world, &world.stranger, &repo, &owners, IssueState::Closed).await,
        StatusCode::FORBIDDEN,
    );
    assert_eq!(
        rejected["message"],
        "State changes belong to the issue's author or a maintainer"
    );
}

#[tokio::test]
async fn racing_creates_take_two_numbers_and_racing_closes_leave_one_transition() {
    let (world, repo) = issue_world().await;
    let (kelp, _) = opened(&world, &world.stranger, &repo, "kelp").await;

    let (urchin, whelk) = tokio::join!(
        open_issue(&world, &world.stranger, &repo, "urchin", ""),
        open_issue(&world, &world.member, &repo, "whelk", ""),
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
            .index
            .next_subject_number(&repo, &knot_record::issue::issue_collection()),
        Resolved::Ready(knot_types::SubjectNumber::new(4)),
        "#2 and #3 both go because each create must read the number under the lock the other one \
            bumped"
    );

    let uri = kelp;
    let (left, right) = tokio::join!(
        transition(&world, &world.stranger, &repo, &uri, IssueState::Closed),
        transition(&world, &world.member, &repo, &uri, IssueState::Closed),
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
    assert_eq!(records_in(&world, &repo, ISSUE_STATE).await.len(), 1);
}

fn issue_body_bytes(world: &World, actor: &Actor, repo: &RepoDid, title: &str, text: &str) -> u64 {
    let prose = knot_record::Prose::new(
        knot_record::issue::IssueTitle::new(title).unwrap(),
        Some(knot_record::issue::MarkdownBody::new(text).unwrap()),
        None,
        None,
    )
    .unwrap();
    let record = knot_record::issue::IssueRecord::new(
        repo.clone(),
        prose,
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
    let repo = create_repo_helper(&probe, "anemone").await;
    let opened_bytes = issue_body_bytes(&probe, &probe.member, &repo, "kelp", "a forest");
    let edited_bytes = issue_body_bytes(&probe, &probe.member, &repo, "kelp", "kelp forest");
    assert!(opened_bytes < edited_bytes);

    let world = World::with_social_budget(knot_resource::SocialBudgetBytes::new(edited_bytes));
    world.grandfather(MEMBER_HOST);
    let repo = create_repo_helper(&world, "anemone").await;

    let (uri, v1) = opened(&world, &world.member, &repo, "kelp").await;
    let edited = ok(edit_issue(&world, &world.member, &repo, &uri, &v1, "kelp").await);
    let v2 = cid_of(&edited);
    assert_ne!(v1, v2, "a different body mints a different version");

    let rejected = failed(
        open_issue(&world, &world.member, &repo, "kelp", "a forest").await,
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

    ok(delete_issue(&world, &world.member, &repo, &uri, &v2).await);
    let reopened = ok(open_issue(&world, &world.member, &repo, "kelp", "a forest").await);
    assert!(
        reopened["uri"]
            .as_str()
            .unwrap()
            .contains("/sh.tangled.repo.issue/"),
        "Erasure frees the bytes of the version it retracts"
    );
}
#[tokio::test]
async fn admission_screens_repo_creation() {
    let closed = World::new();
    let make = || json!({ "rkey": "anemone", "name": "anemone" });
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
    let subject = format!("did:web:{STRANGER_HOST}");
    let make = || json!({ "rkey": "anemone", "name": "anemone" });

    assert_eq!(
        as_admin(
            &world,
            crate::blocklist::ban,
            BAN,
            json!({ "subject": subject })
        )
        .await
        .status(),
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
        as_admin(
            &world,
            crate::blocklist::unban,
            UNBAN,
            json!({ "subject": subject })
        )
        .await
        .status(),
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
        as_admin(
            &world,
            crate::blocklist::ban,
            BAN,
            json!({ "subject": format!("did:web:{ADMIN_HOST}") })
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "an admin cannot be banned"
    );
    assert_eq!(
        as_stranger(
            &world,
            crate::blocklist::ban,
            BAN,
            json!({ "subject": format!("did:web:{MEMBER_HOST}") })
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "a non-admin cannot ban"
    );
}

#[tokio::test]
async fn member_lifecycle() {
    let world = World::new();
    let subject = json!({ "subject": format!("did:web:{MEMBER_HOST}") });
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
        as_admin(
            &world,
            crate::members::remove_member,
            REMOVE_MEMBER,
            subject.clone()
        )
        .await
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        world.state.index.effective_member(&account(MEMBER_HOST)),
        Resolved::Ready(false),
        "removed member is gone on the very next read"
    );
    assert_eq!(
        as_admin(
            &world,
            crate::members::remove_member,
            REMOVE_MEMBER,
            subject
        )
        .await
        .status(),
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
        crate::invite_codes::REDEEM_ROUTE
            .strip_prefix("/xrpc/")
            .expect("xrpc route paths are prefixed"),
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
        "a spent code must not admit a second account"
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
        "a redemption by an account already on the roll must answer ok, not conflict"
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
async fn add_member_auth_outcomes() {
    struct Case {
        headers: HeaderMap,
        body: serde_json::Value,
        status: StatusCode,
        why: &'static str,
    }

    let world = World::new();
    let lowercase = {
        let token = mint(&world.admin, ADD_MEMBER);
        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("bearer {token}")).unwrap(),
        );
        headers
    };
    let cases = vec![
        Case {
            headers: bearer(&mint(&world.member, ADD_MEMBER)),
            body: json!({ "subject": "did:web:olaren.dev" }),
            status: StatusCode::FORBIDDEN,
            why: "a non-admin cannot add a member",
        },
        Case {
            headers: HeaderMap::new(),
            body: json!({ "subject": format!("did:web:{MEMBER_HOST}") }),
            status: StatusCode::UNAUTHORIZED,
            why: "a request without a token is unauthorized",
        },
        Case {
            headers: bearer(&mint(&world.admin, ADD_MEMBER)),
            body: json!({ "subject": "not-a-did" }),
            status: StatusCode::BAD_REQUEST,
            why: "an invalid DID is rejected at decode by the newtype Deserialize, never reaching a handler",
        },
        Case {
            headers: lowercase,
            body: json!({ "subject": "did:web:olaren.dev" }),
            status: StatusCode::OK,
            why: "the bearer scheme is matched case-insensitively per RFC 7235",
        },
    ];

    let world_ref = &world;
    futures::stream::iter(cases)
        .for_each(|case| async move {
            let status = into_response(
                crate::members::add_member(
                    world_ref.state(),
                    case.headers,
                    crate::Method::from_nsid(ADD_MEMBER),
                    body(case.body),
                )
                .await,
            )
            .status();
            assert_eq!(status, case.status, "{}", case.why);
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
    let token = mint(&admin, ADD_MEMBER);
    let response = into_response(
        crate::members::add_member(
            State(state),
            bearer(&token),
            crate::Method::from_nsid(ADD_MEMBER),
            body(json!({ "subject": format!("did:web:{MEMBER_HOST}") })),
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
    let (left, right) = tokio::join!(
        as_admin(
            &world,
            crate::members::add_member,
            ADD_MEMBER,
            json!({ "subject": "did:web:witchcraft.systems" })
        ),
        as_admin(
            &world,
            crate::members::add_member,
            ADD_MEMBER,
            json!({ "subject": "did:web:isabelroses.com" })
        ),
    );
    assert_eq!(left.status(), StatusCode::OK);
    assert_eq!(right.status(), StatusCode::OK);

    let meta = Repo::open(world.state.meta_path.clone()).unwrap();
    assert_eq!(
        CobStore::new(&meta).list::<MembersCob>().unwrap().len(),
        1,
        "concurrent first adds serialize onto one singleton members COB, never splitting it"
    );
    let hosts = ["witchcraft.systems", "isabelroses.com"];
    hosts.iter().for_each(|host| {
        assert_eq!(
            world.on_roll(None, &account(host)),
            Resolved::Ready(true),
            "both concurrent adds reached the one roll, and {host} is on it"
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

    let token = mint(&admin, ADD_MEMBER);
    assert_eq!(
        into_response(
            crate::members::add_member(
                State(Arc::clone(&state)),
                bearer(&token),
                crate::Method::from_nsid(ADD_MEMBER),
                body(json!({ "subject": subject.as_str() })),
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
    let world = World::new();
    world.grandfather(MEMBER_HOST);

    let repo_did = create_repo_helper(&world, "anemone").await;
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
        create_status(
            &world,
            &world.member,
            json!({ "rkey": "anemone", "name": "anemone" })
        )
        .await,
        StatusCode::CONFLICT,
        "a second repo of the same name is refused, never silently overwritten"
    );
    assert_eq!(
        resolve(&world, "anemone"),
        Resolved::Ready(Some(repo_did.clone())),
        "the original repo still owns the name"
    );
    assert!(
        world.layout.open(&repo_did).is_ok(),
        "the original repo is untouched on disk"
    );
}

#[tokio::test]
async fn create_and_reserve_reject_bad_identities() {
    let world = World::new();
    world.grandfather(MEMBER_HOST);

    assert_eq!(
        create_status(
            &world,
            &world.member,
            json!({ "rkey": "a", "name": "a", "repoDid": "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa" })
        )
        .await,
        StatusCode::BAD_REQUEST,
        "a did:plc can't be brought; the knot mints those itself"
    );

    assert_eq!(
        create_status(
            &world,
            &world.member,
            json!({ "rkey": "evil", "name": "evil", "repoDid": format!("did:web:{KNOT_HOST}") })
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
            json!({ "rkey": "uni", "name": "uni", "repoDid": "did:web:uni.olaren.dev" })
        )
        .await,
        StatusCode::BAD_REQUEST,
        "a did:web create without a prior reserveKey is refused"
    );
    assert_eq!(
        resolve(&world, "uni"),
        Resolved::Ready(None),
        "nothing was registered for the unproven did:web"
    );

    assert_eq!(
        reserve_status(&world, &world.member, &format!("did:web:{KNOT_HOST}")).await,
        StatusCode::BAD_REQUEST,
        "the knot's own DID cannot have a repo key reserved against it"
    );

    let unpublished = "did:web:conch.olaren.dev";
    assert_eq!(
        reserve_status(&world, &world.member, unpublished).await,
        StatusCode::OK
    );
    let impostor = knot_types::crypto::multikey(0xe7, signer(99).public_key().as_bytes());
    world.publish_repo_doc("conch.olaren.dev", &impostor);
    assert_eq!(
        create_status(
            &world,
            &world.member,
            json!({ "rkey": "conch", "name": "conch", "repoDid": unpublished })
        )
        .await,
        StatusCode::BAD_REQUEST,
        "a did:web whose document publishes a different key fails the control proof"
    );
    assert!(
        world
            .layout
            .open(&RepoDid::new(unpublished).unwrap())
            .is_err(),
        "the repo was never created on disk"
    );

    let victim = "did:web:victim.olaren.dev";
    let reserved = reserve_repo_key(&world, victim).await;
    assert_eq!(
        reserve_repo_key(&world, victim).await,
        reserved,
        "re-reserving returns the same key so an already-published document stays valid"
    );
    assert_eq!(
        create_status(
            &world,
            &world.admin,
            json!({ "rkey": "victim", "name": "victim", "repoDid": victim })
        )
        .await,
        StatusCode::BAD_REQUEST,
        "only the account that reserved the did:web may create it"
    );
    assert!(
        world.layout.open(&RepoDid::new(victim).unwrap()).is_err(),
        "the hijack attempt created no repo on disk"
    );

    let before = world.state.secrets.len();
    assert_eq!(
        create_status(
            &world,
            &world.member,
            json!({ "rkey": "doomed", "name": "doomed", "defaultBranch": "bad..name" })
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
    let world = World::new();
    world.grandfather(MEMBER_HOST);
    let did = "did:web:nautilus.olaren.dev";
    let reserved_key = reserve_repo_key(&world, did).await;

    let response = as_member(
        &world,
        crate::repos::create_repo,
        CREATE,
        json!({ "rkey": "nautilus", "name": "nautilus", "repoDid": did }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let output = json_of(response).await;
    assert_eq!(output["repoDid"].as_str(), Some(did));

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
        as_member(
            &world,
            crate::collaborators::add_collaborator,
            ADD_COLLAB,
            json!({ "repo": did, "subject": "did:web:witchcraft.systems" })
        )
        .await
        .status(),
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
    reserve_repo_key(&world, squid).await;
    assert_eq!(
        create_status(
            &world,
            &world.member,
            json!({ "rkey": "anemone", "name": "anemone", "repoDid": squid })
        )
        .await,
        StatusCode::CONFLICT
    );
    assert!(
        world.layout.open(&victim).is_ok(),
        "a colliding create mustn't delete the repository already on disk"
    );
}

#[tokio::test]
async fn a_rejected_genesis_stays_queued_and_the_queue_lands_both_operations() {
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
        assert_eq!(pending[0].did, repo.did.as_str());
    }

    let mut memory = crate::plc::SweepMemory::default();
    repo.fake.lock().reject_posts = false;
    for _ in 0..4 {
        repo.clock.advance(std::time::Duration::from_secs(31));
        crate::plc::sweep_tick(&repo.state, &mut memory).await;
    }

    let snapshot = repo.fake.lock();
    assert_eq!(
        snapshot.post_count, 2,
        "exactly genesis and update should POST; ops: {:?}",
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
    let world = World::new();
    world.grandfather(MEMBER_HOST);
    let repo = create_repo_helper(&world, "reef").await;

    let live = repo_status(&world, &repo).await;
    assert_eq!(live["active"], json!(true));
    assert!(live.get("status").is_none());

    as_member(
        &world,
        crate::repos::delete_repo,
        DELETE,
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
                bearer(&mint(&admin, CREATE)),
                crate::Method::from_nsid(CREATE),
                body(json!({ "rkey": "anemone", "name": "anemone" })),
            )
            .await
        )
        .status(),
        StatusCode::OK
    );

    assert!(
        crate::merge::resolve_by_name(&*state, &owner, &RepoName::new("anemone").unwrap()).is_ok(),
        "the exact rkey resolves"
    );
    assert!(
        crate::merge::resolve_by_name(&*state, &owner, &RepoName::new("Anemone").unwrap()).is_err(),
        "rkeys are case-sensitive, so a differently-cased name mustn't resolve at all"
    );
}

#[tokio::test]
async fn reserve_key_refuses_once_the_pending_limit_is_reached() {
    let world = World::with_pending_limit(2);
    world.grandfather(MEMBER_HOST);

    assert_eq!(
        reserve_status(&world, &world.member, "did:web:p0.olaren.dev").await,
        StatusCode::OK,
        "first reservation is within the limit"
    );
    assert_eq!(
        reserve_status(&world, &world.member, "did:web:p1.olaren.dev").await,
        StatusCode::OK,
        "second reservation reaches the limit"
    );
    assert_eq!(
        reserve_status(&world, &world.member, "did:web:p2.olaren.dev").await,
        StatusCode::TOO_MANY_REQUESTS,
        "member cannot grow the sealed store without bound past the pending-reservation limit"
    );
}

#[tokio::test]
async fn one_account_cannot_exhaust_the_global_reservation_budget() {
    let world = World::with_limits(256, 2);
    world.grandfather(MEMBER_HOST);

    let world_ref = &world;
    futures::stream::iter(["did:web:m0.olaren.dev", "did:web:m1.olaren.dev"])
        .for_each(|did| async move {
            assert_eq!(
                reserve_status(world_ref, &world_ref.member, did).await,
                StatusCode::OK
            );
        })
        .await;
    assert_eq!(
        reserve_status(&world, &world.member, "did:web:m2.olaren.dev").await,
        StatusCode::TOO_MANY_REQUESTS,
        "member is held to its per-actor reservation budget"
    );
    assert_eq!(
        reserve_status(&world, &world.admin, "did:web:admin0.olaren.dev").await,
        StatusCode::OK,
        "a different account keeps its own budget while global capacity remains"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_reserve_key_calls_all_succeed() {
    let world = World::new();
    world.grandfather(MEMBER_HOST);

    let handles: Vec<_> = (0..24)
        .map(|i| {
            let state = world.state();
            let token = mint(&world.member, RESERVE);
            let payload = body(json!({ "repoDid": format!("did:web:r{i}.olaren.dev") }));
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
    let world = World::new();
    world.grandfather(MEMBER_HOST);
    let repo_did = create_repo_helper(&world, "scallop").await;
    let collaborator = account(STRANGER_HOST);
    let subject = || json!({ "repo": repo_did, "subject": collaborator.as_str() });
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
        as_member(
            &world,
            crate::collaborators::remove_collaborator,
            REMOVE_COLLAB,
            subject()
        )
        .await
        .status(),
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
        as_member(
            &world,
            crate::collaborators::remove_collaborator,
            REMOVE_COLLAB,
            subject()
        )
        .await
        .status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn repo_management_is_owner_or_collaborator_gated() {
    let world = World::new();
    world.grandfather(MEMBER_HOST);
    let repo_did = create_repo_helper(&world, "squid").await;

    assert_eq!(
        as_admin(
            &world,
            crate::collaborators::add_collaborator,
            ADD_COLLAB,
            json!({ "repo": repo_did, "subject": "did:web:isabelroses.com" })
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "collaborator management is the repo owner's right instead of a knot admin's"
    );
    assert_eq!(
        as_stranger(
            &world,
            crate::branches::set_default_branch,
            SET_DEFAULT,
            json!({ "repo": repo_did, "defaultBranch": "trunk" })
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "a stranger cannot set the default branch"
    );
    assert_eq!(
        as_stranger(
            &world,
            crate::branches::delete_branch,
            DELETE_BRANCH,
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
            DELETE,
            json!({ "repo": repo_did })
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "neither owner nor a knot admin, so delete is refused"
    );

    assert_eq!(
        rename_repo_as(&world, &world.stranger, &repo_did, "stolen").await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        world.state.index.rkey_of(&repo_did),
        Resolved::Ready(Some(RepoRkey::new("squid").unwrap())),
        "the canonical rkey is untouched by the rejected rename"
    );

    world.grandfather_collaborator(&repo_did, STRANGER_HOST);
    assert_eq!(
        rename_repo_as(&world, &world.stranger, &repo_did, "periwinkle").await,
        StatusCode::OK,
        "rename is gated by can_push, so a collaborator may rename"
    );
}

#[tokio::test]
async fn the_owner_sets_the_default_branch_by_repo_did() {
    let world = World::new();
    world.grandfather(MEMBER_HOST);
    let repo_did = create_repo_helper(&world, "mussel").await;

    assert_eq!(
        as_member(
            &world,
            crate::branches::set_default_branch,
            SET_DEFAULT,
            json!({ "repo": repo_did, "defaultBranch": "trunk" })
        )
        .await
        .status(),
        StatusCode::OK
    );

    let repo = world.layout.open(&repo_did).unwrap();
    assert_eq!(
        repo.default_branch().map(|name| name.as_str().to_string()),
        Some("refs/heads/trunk".to_string()),
        "HEAD now points at the requested default branch"
    );
}

#[tokio::test]
async fn set_default_branch_rejections() {
    use knot_cob::CobStore;
    use knot_cobs::{CollaboratorsChange, Grant};
    use knot_git::RefUpdate;
    use knot_types::RefName;

    let world = World::new();
    world.grandfather(MEMBER_HOST);
    let repo_did = create_repo_helper(&world, "mussel").await;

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

    assert_eq!(
        as_member(
            &world,
            crate::branches::set_default_branch,
            SET_DEFAULT,
            json!({ "repo": "did:web:squid.oyster.cafe", "defaultBranch": "trunk" })
        )
        .await
        .status(),
        StatusCode::NOT_FOUND,
        "we'll reject a repo DID that this knot doesn't host"
    );
    assert_eq!(
        as_member(
            &world,
            crate::branches::set_default_branch,
            SET_DEFAULT,
            json!({ "repo": repo_did, "defaultBranch": "ghost" })
        )
        .await
        .status(),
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

    let world = World::new();
    world.grandfather(MEMBER_HOST);
    let repo_did = create_repo_helper(&world, "periwinkle").await;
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
    git.set_head(&RefName::new("refs/heads/main").unwrap())
        .unwrap();

    assert_eq!(
        as_member(
            &world,
            crate::branches::delete_branch,
            DELETE_BRANCH,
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
            DELETE_BRANCH,
            json!({ "repo": repo_did, "branch": "main" })
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST,
        "the current default branch cannot be deleted"
    );
}

#[tokio::test]
async fn delete_repo_lifecycle_and_guards() {
    let world = World::new();
    world.grandfather(MEMBER_HOST);

    let plain = create_repo_helper(&world, "whelk").await;
    assert_eq!(
        as_member(
            &world,
            crate::repos::delete_repo,
            DELETE,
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
        resolve(&world, "whelk"),
        Resolved::Ready(None),
        "repo is deregistered"
    );

    let guarded = create_repo_helper(&world, "conch").await;
    world.publish_pds_record("conch");
    let delete_conch = || json!({ "repo": guarded });
    assert_eq!(
        as_member(&world, crate::repos::delete_repo, DELETE, delete_conch())
            .await
            .status(),
        StatusCode::CONFLICT,
        "the guard refuses while the sh.tangled.repo record is still on the owner's PDS"
    );
    assert!(
        world.layout.open(&guarded).is_ok(),
        "a refused delete left the repo intact on disk"
    );

    let force_conch = || json!({ "repo": guarded, "force": true });
    assert_eq!(
        as_member(&world, crate::repos::delete_repo, DELETE, force_conch())
            .await
            .status(),
        StatusCode::FORBIDDEN,
        "force is an admin-only escape hatch instead of the owner's"
    );
    assert_eq!(
        as_admin(&world, crate::repos::delete_repo, DELETE, force_conch())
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
    let world = World::new();
    world.grandfather(MEMBER_HOST);

    let repo_a = create_repo_helper(&world, "alpha").await;
    assert_eq!(
        rename_repo_as(&world, &world.member, &repo_a, "alphanew").await,
        StatusCode::OK
    );
    assert_eq!(
        resolve(&world, "alphanew"),
        Resolved::Ready(Some(repo_a.clone())),
        "the new rkey resolves on the very next read"
    );
    assert_eq!(
        resolve(&world, "alpha"),
        Resolved::Ready(Some(repo_a.clone())),
        "the prior rkey keeps resolving as an alias"
    );
    assert_eq!(
        world.state.index.rkey_of(&repo_a),
        Resolved::Ready(Some(RepoRkey::new("alphanew").unwrap())),
        "the new rkey is canonical"
    );

    let repo_a2 = create_repo_helper(&world, "alpha").await;
    assert_ne!(repo_a2, repo_a, "a brand-new repo DID was minted");
    assert_eq!(
        resolve(&world, "alpha"),
        Resolved::Ready(Some(repo_a2.clone())),
        "the reused rkey now resolves to the new repo"
    );
    assert_eq!(
        resolve(&world, "alphanew"),
        Resolved::Ready(Some(repo_a.clone())),
        "the renamed repo keeps its canonical rkey"
    );

    let repo_b = create_repo_helper(&world, "beta").await;
    assert_eq!(
        rename_repo_as(&world, &world.member, &repo_b, "alpha").await,
        StatusCode::CONFLICT,
        "a rename cannot take the canonical rkey of another live repo"
    );
    assert_eq!(
        resolve(&world, "alpha"),
        Resolved::Ready(Some(repo_a2)),
        "the contested rkey still belongs to its original repo"
    );

    let repo_g = create_repo_helper(&world, "gamma").await;
    assert_eq!(
        rename_repo_as(&world, &world.member, &repo_g, "gammanew").await,
        StatusCode::OK
    );
    assert_eq!(
        as_member(
            &world,
            crate::repos::delete_repo,
            DELETE,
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
        resolve(&world, "gamma"),
        Resolved::Ready(None),
        "deletion drops the retained alias along with the repo"
    );

    let ghost = RepoDid::new("did:web:ghost.nel.pet").unwrap();
    assert_eq!(
        rename_repo_as(&world, &world.member, &ghost, "kelp").await,
        StatusCode::NOT_FOUND,
        "renaming a repo this knot doesn't host is 404 instead of 403"
    );
}

#[tokio::test]
async fn a_rename_against_a_warming_registry_is_unavailable_not_forbidden() {
    let admin = actor(1, ADMIN_HOST);
    let responder = doc_responder(admin.signer.public_key().as_bytes().to_vec(), || {
        StatusCode::OK
    });
    let (_dir, state) = build_state(responder, false);

    let token = mint(&admin, RENAME);
    assert_eq!(
        into_response(
            crate::repos::rename_repo(
                State(Arc::clone(&state)),
                bearer(&token),
                crate::Method::from_nsid(RENAME),
                body(json!({ "repo": "did:web:squid.nel.pet", "rkey": "kelp", "name": "kelp" })),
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
                    .uri(crate::members::ADD_ROUTE)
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

    let post = |token: String| {
        let mut request = http::Request::builder()
            .method("POST")
            .uri(crate::members::ADD_ROUTE)
            .header(http::header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(
                serde_json::to_vec(&json!({ "subject": format!("did:web:{MEMBER_HOST}") }))
                    .unwrap(),
            ))
            .unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        request
    };

    let matched = mint(&world.admin, ADD_MEMBER);
    assert_eq!(
        app.clone().oneshot(post(matched)).await.unwrap().status(),
        StatusCode::OK,
        "a token whose lxm is the route's own method authenticates"
    );

    let sibling = mint(&world.admin, REMOVE_MEMBER);
    assert_eq!(
        app.oneshot(post(sibling)).await.unwrap().status(),
        StatusCode::UNAUTHORIZED,
        "a token minted for a sibling method is rejected at the addMember route"
    );
}

#[tokio::test]
async fn the_http_push_surface_sheds_a_bogus_credential_flood_from_one_peer() {
    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use base64::Engine as _;
    use std::net::SocketAddr;
    use tower::ServiceExt;

    let world = World::new();
    world.grandfather(MEMBER_HOST);
    let repo = create_repo_helper(&world, "kelp").await;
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

mod merge_endpoints {
    use super::*;
    use std::path::Path;

    use knot_git::{EntryKind, Identity, NewCommit, RefUpdate, StagedAction, StagedChange};
    use knot_types::{Oid, RefName, UnixSeconds};

    const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

    const UNIFIED_PATCH: &str = concat!(
        "diff --git a/reef.txt b/reef.txt\n",
        "index 1111111..2222222 100644\n",
        "--- a/reef.txt\n",
        "+++ b/reef.txt\n",
        "@@ -1 +1 @@\n",
        "-old line\n",
        "+new line\n",
    );

    const CONFLICTING_PATCH: &str = concat!(
        "diff --git a/reef.txt b/reef.txt\n",
        "index 1111111..2222222 100644\n",
        "--- a/reef.txt\n",
        "+++ b/reef.txt\n",
        "@@ -1 +1 @@\n",
        "-something else entirely\n",
        "+new line\n",
    );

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

    fn main_tip(world: &World, repo_did: &RepoDid) -> Oid {
        world
            .layout
            .open(repo_did)
            .unwrap()
            .find_ref(&RefName::new("refs/heads/main").unwrap())
            .unwrap()
            .unwrap()
    }

    fn file_count(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| match entry.file_type() {
                        Ok(kind) if kind.is_dir() => file_count(&entry.path()),
                        _ => 1,
                    })
                    .sum()
            })
            .unwrap_or(0)
    }

    fn blob_at(repo: &knot_git::Repo, commit: Oid, path: &str) -> Vec<u8> {
        let entry = repo
            .entry_at(commit, &knot_types::RepoPath::new(path).unwrap())
            .unwrap()
            .unwrap();
        repo.read_blob(entry.oid).unwrap()
    }

    #[tokio::test]
    async fn the_owner_merges_a_unified_patch_natively_and_cleans_up() {
        let world = World::new();
        world.grandfather(MEMBER_HOST);
        let repo_did = create_repo_helper(&world, "kelp").await;
        let base = seed_main(&world, &repo_did, &[("reef.txt", "old line\n")]);

        assert_eq!(
            as_member(
                &world,
                crate::merge::merge,
                MERGE,
                json!({
                    "repo": repo_did,
                    "branch": "main",
                    "patch": UNIFIED_PATCH,
                    "commitMessage": "Merge tide",
                    "commitBody": "body text",
                    "authorName": "bailey",
                    "authorEmail": "bailey@nel.pet",
                })
            )
            .await
            .status(),
            StatusCode::OK
        );

        let repo = world.layout.open(&repo_did).unwrap();
        let tip = main_tip(&world, &repo_did);
        assert_ne!(tip, base);
        let commit = repo.find_commit(tip).unwrap();
        assert_eq!(commit.parents, vec![base]);
        assert_eq!(commit.author.name.as_str(), "bailey");
        assert_eq!(commit.author.email.as_str(), "bailey@nel.pet");
        assert_eq!(commit.committer.name.as_str(), "Tangled");
        assert_eq!(commit.committer.email.as_str(), "noreply@tangled.sh");
        assert_eq!(commit.message, "Merge tide\n\nbody text\n");
        assert_eq!(blob_at(&repo, tip, "reef.txt"), b"new line\n");

        let staging = std::fs::read_dir(repo.path())
            .unwrap()
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with(knot_git::INCOMING_PREFIX))
            })
            .count();
        assert_eq!(
            staging, 0,
            "a completed merge cleans up its staging directory"
        );
    }

    #[tokio::test]
    async fn a_native_merge_advances_the_branch_without_a_pipeline_event() {
        let world = World::new();
        world.grandfather(MEMBER_HOST);
        let repo_did = create_repo_helper(&world, "kelp").await;
        seed_main(
            &world,
            &repo_did,
            &[
                ("reef.txt", "old line\n"),
                (
                    ".tangled/workflows/ci.yml",
                    "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: ['**']\n",
                ),
            ],
        );

        assert_eq!(
            as_member(
                &world,
                crate::merge::merge,
                MERGE,
                json!({
                    "repo": repo_did,
                    "branch": "main",
                    "patch": UNIFIED_PATCH,
                    "commitMessage": "Merge tide",
                    "authorName": "bailey",
                    "authorEmail": "bailey@nel.pet",
                })
            )
            .await
            .status(),
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn a_format_patch_merge_creates_one_commit_per_patch_with_change_id() {
        let world = World::new();
        world.grandfather(MEMBER_HOST);
        let repo_did = create_repo_helper(&world, "limpet").await;
        let base = seed_main(&world, &repo_did, &[("reef.txt", "one\n")]);

        let mbox = concat!(
            "From 1111111111111111111111111111111111111111 Mon Sep 17 00:00:00 2001\n",
            "From: olaren <olaren@olaren.dev>\n",
            "Date: Tue, 5 Sep 2023 12:00:00 +0530\n",
            "Subject: [PATCH 1/2] first step\n",
            "\n",
            "step one body\n",
            "---\n",
            " reef.txt | 2 +-\n",
            "\n",
            "diff --git a/reef.txt b/reef.txt\n",
            "index 1111111..2222222 100644\n",
            "--- a/reef.txt\n",
            "+++ b/reef.txt\n",
            "@@ -1 +1 @@\n",
            "-one\n",
            "+two\n",
            "-- \n2.43.0\n\n",
            "From 2222222222222222222222222222222222222222 Mon Sep 17 00:00:00 2001\n",
            "From: olaren <olaren@olaren.dev>\n",
            "Date: Tue, 5 Sep 2023 13:00:00 +0530\n",
            "Subject: [PATCH 2/2] second step\n",
            "Change-Id: Ifeedfacecafe\n",
            "\n",
            "---\n",
            "diff --git a/reef.txt b/reef.txt\n",
            "index 2222222..3333333 100644\n",
            "--- a/reef.txt\n",
            "+++ b/reef.txt\n",
            "@@ -1 +1 @@\n",
            "-two\n",
            "+three\n",
        );

        assert_eq!(
            as_member(
                &world,
                crate::merge::merge,
                MERGE,
                json!({
                    "repo": repo_did,
                    "branch": "main",
                    "patch": mbox,
                })
            )
            .await
            .status(),
            StatusCode::OK
        );

        let repo = world.layout.open(&repo_did).unwrap();
        let tip = main_tip(&world, &repo_did);
        let second = repo.find_commit(tip).unwrap();
        assert_eq!(second.message, "second step\n");
        assert_eq!(
            second.change_id(),
            Some(knot_git::CommitChangeId::new("Ifeedfacecafe").unwrap())
        );
        assert_eq!(second.author.name.as_str(), "olaren");
        assert_eq!(second.author.email.as_str(), "olaren@olaren.dev");
        assert_eq!(second.author.time.get(), 1_693_899_000);
        assert_eq!(second.author.offset_seconds, 19_800);
        assert_eq!(second.committer.name.as_str(), "Tangled");
        assert_eq!(second.committer.email.as_str(), "noreply@tangled.sh");

        let first = repo.find_commit(second.parents[0]).unwrap();
        assert_eq!(first.message, "first step\n\nstep one body\n");
        assert_eq!(first.author.time.get(), 1_693_895_400);
        assert_eq!(first.parents, vec![base]);
        assert_eq!(blob_at(&repo, tip, "reef.txt"), b"three\n");
    }

    #[tokio::test]
    async fn merge_rejections_move_nothing() {
        let world = World::new();
        world.grandfather(MEMBER_HOST);
        let repo_did = create_repo_helper(&world, "scallop").await;
        let base = seed_main(&world, &repo_did, &[("reef.txt", "old line\n")]);

        assert_eq!(
            as_stranger(
                &world,
                crate::merge::merge,
                MERGE,
                json!({ "repo": repo_did, "branch": "main", "patch": UNIFIED_PATCH })
            )
            .await
            .status(),
            StatusCode::FORBIDDEN,
            "a stranger cannot merge"
        );

        assert_eq!(
            as_member(
                &world,
                crate::merge::merge,
                MERGE,
                json!({ "repo": repo_did, "branch": "main", "patch": UNIFIED_PATCH })
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST,
            "a merge without a commit message is rejected"
        );
        assert_eq!(
            main_tip(&world, &repo_did),
            base,
            "rejected merge mustn't move the branch"
        );

        assert_eq!(
            as_member(&world, crate::merge::merge, MERGE, json!({ "repo": repo_did, "branch": "driftwood", "patch": UNIFIED_PATCH, "commitMessage": "tide" })).await.status(),
            StatusCode::BAD_REQUEST,
            "merging into a branch the repo lacks is an invalid request"
        );

        let response = as_member(&world, crate::merge::merge, MERGE, json!({ "repo": repo_did, "branch": "main", "patch": CONFLICTING_PATCH, "commitMessage": "tide" })).await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let json = json_of(response).await;
        assert_eq!(json["error"], "MergeConflict");
        assert!(
            json["message"]
                .as_str()
                .unwrap()
                .starts_with("Merge failed due to conflicts"),
        );
        assert_eq!(
            main_tip(&world, &repo_did),
            base,
            "a conflicted merge mustn't move the branch"
        );
    }

    #[tokio::test]
    async fn merge_check_is_open_and_reports_clean_conflicted_and_broken() {
        let world = World::new();
        world.grandfather(MEMBER_HOST);
        let repo_did = create_repo_helper(&world, "scallop").await;
        let base = seed_main(&world, &repo_did, &[("reef.txt", "old line\n")]);

        let repo = world.layout.open(&repo_did).unwrap();
        let objects_before = file_count(&repo.objects_dir());

        let input = |patch: &str| {
            body(json!({
                "repo": repo_did,
                "branch": "main",
                "patch": patch,
            }))
        };

        let clean = json_of(
            crate::merge::merge_check(world.state(), input(UNIFIED_PATCH))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(clean["is_conflicted"], false);
        assert!(clean.get("conflicts").is_none());

        let conflicted = json_of(
            crate::merge::merge_check(world.state(), input(CONFLICTING_PATCH))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(conflicted["is_conflicted"], true);
        assert_eq!(conflicted["conflicts"][0]["filename"], "reef.txt");
        assert_eq!(conflicted["conflicts"][0]["reason"], "patch doesn't apply");
        assert_eq!(conflicted["message"], "patch can't be applied cleanly");

        let broken = json_of(
            crate::merge::merge_check(world.state(), input("hello world\n"))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(broken["is_conflicted"], true);
        assert!(broken["error"].as_str().is_some());

        assert_eq!(
            file_count(&repo.objects_dir()),
            objects_before,
            "merge check must write nothing into the object database"
        );
        assert_eq!(main_tip(&world, &repo_did), base);
    }

    #[tokio::test]
    async fn a_repo_did_addresses_a_repo_whose_rkey_differs_from_its_name() {
        let world = World::new();
        world.grandfather(MEMBER_HOST);
        assert_eq!(
            as_member(
                &world,
                crate::repos::create_repo,
                CREATE,
                json!({ "rkey": "3mjmslfzgwb22", "name": "periwinkle" })
            )
            .await
            .status(),
            StatusCode::OK
        );
        let repo_did = match resolve(&world, "3mjmslfzgwb22") {
            Resolved::Ready(Some(did)) => did,
            other => panic!("Repo wasn't registered: {other:?}"),
        };
        let base = seed_main(&world, &repo_did, &[("reef.txt", "old line\n")]);

        let rejections = [
            (
                json!({ "did": format!("did:web:{MEMBER_HOST}"), "name": "periwinkle", "branch": "main", "patch": UNIFIED_PATCH }),
                StatusCode::BAD_REQUEST,
                "we'll 400 an owner and a name instead of a repo DID",
            ),
            (
                json!({ "repo": "did:plc:limpet", "branch": "main", "patch": UNIFIED_PATCH }),
                StatusCode::NOT_FOUND,
                "we'll 404 a repo DID that this knot doesn't host",
            ),
            (
                json!({ "repo": "periwinkle", "branch": "main", "patch": UNIFIED_PATCH }),
                StatusCode::BAD_REQUEST,
                "we'll 400 a repo that isn't a DID",
            ),
        ];
        for (input, want, why) in rejections {
            let response =
                into_response(crate::merge::merge_check(world.state(), body(input)).await);
            assert_eq!(response.status(), want, "{why}");
        }

        assert_eq!(
            as_member(
                &world,
                crate::merge::merge,
                MERGE,
                json!({ "repo": repo_did, "branch": "main", "patch": UNIFIED_PATCH, "commitMessage": "tide" })
            )
            .await
            .status(),
            StatusCode::OK
        );
        assert_ne!(main_tip(&world, &repo_did), base);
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
            Some(parent) => repo.find_commit(parent).unwrap().tree,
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

    fn source_url(rkey: &str) -> String {
        format!("https://{KNOT_HOST}/did:web:{MEMBER_HOST}/{rkey}")
    }

    fn described_content(world: &World, did: &RepoDid) -> Option<String> {
        crate::reads::import_content(&world.state, did).map(|(content, _)| content)
    }

    async fn create_repo_from(
        world: &World,
        source: &str,
        kind: &str,
        rkey: &str,
        name: &str,
    ) -> RepoDid {
        assert_eq!(
            as_member(
                world,
                crate::repos::create_repo,
                CREATE,
                json!({ "rkey": rkey, "name": name, "source": { "url": source, "kind": kind } })
            )
            .await
            .status(),
            StatusCode::OK
        );
        match world
            .state
            .index
            .resolve_repo(&member_did(), &RepoRkey::new(rkey).unwrap())
        {
            Resolved::Ready(Some(did)) => did,
            other => panic!("{kind} {rkey} wasn't registered: {other:?}"),
        }
    }

    async fn fork_repo(world: &World, source: &str, rkey: &str, name: &str) -> RepoDid {
        let did = create_repo_from(world, source, "fork", rkey, name).await;
        crate::imports::run_one(&world.state, &did).await;
        did
    }

    fn import_world() -> World {
        let world = World::new();
        world.grandfather(MEMBER_HOST);
        world
    }

    // the kelp source repo every import test fetches from, with the commits on main
    async fn kelp_source(world: &World, commits: &[(&str, &str)]) -> (RepoDid, Vec<Oid>) {
        let did = create_repo_helper(world, "kelp").await;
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
        create_repo_from(world, source, "import", "uni", "uni").await
    }

    fn read_job(world: &World, did: &RepoDid) -> crate::imports::ImportJob {
        crate::imports::ImportJob::read(&world.state.layout.repo_path(did).unwrap())
            .unwrap()
            .unwrap()
    }

    fn rewrite_sidecar(world: &World, did: &RepoDid, edit: impl FnOnce(&mut serde_json::Value)) {
        let sidecar = world
            .state
            .layout
            .repo_path(did)
            .unwrap()
            .join(crate::imports::SIDECAR);
        let mut job: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
        edit(&mut job);
        std::fs::write(&sidecar, serde_json::to_vec(&job).unwrap()).unwrap();
    }

    async fn recreate_import(world: &World, source: &str) -> StatusCode {
        as_member(
            world,
            crate::repos::create_repo,
            CREATE,
            json!({
                "rkey": "uni",
                "name": "uni",
                "source": { "url": source, "kind": "import" }
            }),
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

        let did = import_of(&world, &source_url("kelp")).await;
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
        assert_eq!(described_content(&world, &did).as_deref(), Some("fetching"));

        crate::imports::run_one(&world.state, &did).await;
        assert_eq!(
            world
                .layout
                .open(&did)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            Some(tip)
        );
        assert_eq!(described_content(&world, &did).as_deref(), Some("present"));
    }

    #[tokio::test]
    async fn an_import_without_an_advertised_symref_uses_the_upstream_head_target() {
        let world = import_world();
        let (source_did, _) = kelp_source(&world, &[]).await;
        let source = world.layout.open(&source_did).unwrap();
        source.set_head(&master_ref()).unwrap();
        let tip = advance(&source, &master_ref(), "reef.txt", "kelp forest\n", 1_000);

        let did = import_of(&world, &source_url("kelp")).await;
        rewrite_sidecar(&world, &did, |job| {
            job["refs"]["head_symref"] = serde_json::Value::Null;
        });

        crate::imports::run_one(&world.state, &did).await;
        let imported = world.layout.open(&did).unwrap();
        assert_eq!(imported.head().unwrap().name, master_ref());
        assert_eq!(imported.find_ref(&master_ref()).unwrap(), Some(tip));
    }

    #[tokio::test]
    async fn a_failed_import_can_be_recreated_and_updates_existing_refs() {
        let world = import_world();
        let (source_did, _) = kelp_source(&world, &[("reef.txt", "kelp forest\n")]).await;
        let source = world.layout.open(&source_did).unwrap();
        let source_url = source_url("kelp");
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
                CREATE,
                json!({
                    "rkey": "uni",
                    "name": "uni",
                    "source": { "url": source_url, "kind": "import" }
                })
            )
            .await
            .status(),
            StatusCode::OK
        );
        assert_eq!(
            read_job(&world, &did).state,
            crate::imports::ImportState::Queued
        );

        crate::imports::run_one(&world.state, &did).await;
        assert_eq!(
            world
                .layout
                .open(&did)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            Some(new)
        );
        assert_eq!(described_content(&world, &did).as_deref(), Some("present"));
    }

    async fn described_repo(world: &World, headers: HeaderMap, did: &RepoDid) -> serde_json::Value {
        json_of(
            crate::reads::repo_describe_repo(
                State(Arc::clone(&world.state)),
                headers,
                crate::Method::from_nsid(DESCRIBE_REPO),
                crate::query::ValidatedQuery(crate::reads::DescribeRepoParams {
                    repo_did: did.clone(),
                }),
            )
            .await
            .unwrap(),
        )
        .await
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
        let source_url = source_url("kelp");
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

        crate::imports::run_one(&world.state, &did).await;
        assert_eq!(
            world
                .layout
                .open(&did)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            Some(new)
        );
        assert_eq!(described_content(&world, &did).as_deref(), Some("present"));
    }

    #[tokio::test]
    async fn describe_repo_hides_the_import_reason_from_anonymous_callers() {
        let world = import_world();
        let _ = kelp_source(&world, &[]).await;
        let did = import_of(&world, &source_url("kelp")).await;
        // point the stored source at a host that never answers, so the fetch fails
        rewrite_sidecar(&world, &did, |job| {
            job["source"] = json!("https://barnacle.nel.pet/did:plc:nowhere/uni");
            job["refs"] = serde_json::Value::Null;
        });
        crate::imports::run_one(&world.state, &did).await;
        assert_eq!(described_content(&world, &did).as_deref(), Some("failed"));

        let mut malformed = HeaderMap::new();
        malformed.insert(AUTHORIZATION, HeaderValue::from_static("Basic nope"));
        let error = crate::reads::repo_describe_repo(
            State(Arc::clone(&world.state)),
            malformed,
            crate::Method::from_nsid(DESCRIBE_REPO),
            crate::query::ValidatedQuery(crate::reads::DescribeRepoParams {
                repo_did: did.clone(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(error.into_response().status(), StatusCode::UNAUTHORIZED);

        let anonymous = described_repo(&world, HeaderMap::new(), &did).await;
        assert_eq!(anonymous["content"], json!("failed"));
        assert_eq!(
            anonymous["reason"],
            json!(crate::reads::GENERIC_IMPORT_REASON),
            "an anonymous caller gets the stable reason, never the raw import error"
        );

        let owner_token = mint(&world.member, DESCRIBE_REPO);
        let owner = described_repo(&world, bearer(&owner_token), &did).await;
        assert_eq!(owner["content"], json!("failed"));
        let raw_reason = owner["reason"]
            .as_str()
            .expect("the owner reads the reason verbatim");
        assert!(!raw_reason.is_empty());
        assert_ne!(raw_reason, crate::reads::GENERIC_IMPORT_REASON);
    }

    #[tokio::test]
    async fn an_import_refuses_a_plain_http_source() {
        let world = import_world();
        assert_eq!(
            as_member(
                &world,
                crate::repos::create_repo,
                CREATE,
                json!({
                    "rkey": "uni",
                    "name": "uni",
                    "source": { "url": "http://kelp.example/uni", "kind": "import" }
                })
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
        let did = import_of(&world, &source_url("kelp")).await;
        let repo_path = world.state.layout.repo_path(&did).unwrap();
        let nested = repo_path.join("objects/aa");
        std::fs::create_dir_all(&nested).unwrap();
        let mut decoy = read_job(&world, &did);
        decoy.state = crate::imports::ImportState::Fetching;
        std::fs::write(
            nested.join(crate::imports::SIDECAR),
            serde_json::to_vec(&decoy).unwrap(),
        )
        .unwrap();

        assert_eq!(crate::imports::recover_jobs(&world.state), vec![did]);
        assert_eq!(
            crate::imports::ImportJob::read(&nested)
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
        let _ = kelp_source(&world, &[]).await;
        let did = import_of(&world, &source_url("kelp")).await;
        // point the stored source at a host that never answers, so the fetch fails
        rewrite_sidecar(&world, &did, |job| {
            job["source"] = json!("https://barnacle.nel.pet/did:plc:nowhere/uni");
            job["refs"] = serde_json::Value::Null;
        });

        crate::imports::run_one(&world.state, &did).await;
        let after = read_job(&world, &did);
        assert_eq!(after.state, crate::imports::ImportState::Failed);
        assert!(
            after.error.is_some(),
            "the reason has to survive the worker"
        );
        assert_eq!(described_content(&world, &did).as_deref(), Some("failed"));
    }

    #[tokio::test]
    async fn a_fetch_interrupted_by_a_restart_is_reported_not_resumed() {
        let world = import_world();
        let _ = kelp_source(&world, &[]).await;
        let did = import_of(&world, &source_url("kelp")).await;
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
        assert_eq!(described_content(&world, &did).as_deref(), Some("failed"));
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

        let imported_did = import_of(&world, &source_url("kelp")).await;
        crate::imports::run_one(&world.state, &imported_did).await;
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
        assert_eq!(
            sync_fork(&world, &world.member, &imported_did, "main").await,
            StatusCode::BAD_REQUEST,
            "fork sync refuses a repo that isn't a fork"
        );
    }

    struct ForkWorld {
        world: World,
        source_did: RepoDid,
        fork_did: RepoDid,
        tip: Oid,
    }

    async fn forked_world() -> ForkWorld {
        let world = World::new();
        world.grandfather(MEMBER_HOST);
        let source_did = create_repo_helper(&world, "kelp").await;
        let source = world.layout.open(&source_did).unwrap();
        advance(&source, &main_ref(), "reef.txt", "kelp forest\n", 1_000);
        let tip = advance(&source, &main_ref(), "tide.txt", "rock pool\n", 1_001);
        [
            "refs/tags/v1",
            "refs/cobs/sh.tangled.repo.collaborator/limpet",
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
        let fork_did = fork_repo(&world, &source_url("kelp"), "uni", "uni").await;
        ForkWorld {
            world,
            source_did,
            fork_did,
            tip,
        }
    }

    async fn sync_fork(
        world: &World,
        actor: &Actor,
        fork_did: &RepoDid,
        branch: &str,
    ) -> StatusCode {
        call(
            world,
            crate::forks::fork_sync,
            actor,
            FORK_SYNC,
            json!({ "repo": fork_did, "branch": branch }),
        )
        .await
        .status()
    }

    async fn track_hidden(
        world: &World,
        fork_did: &RepoDid,
        fork_ref: &str,
        remote_ref: &str,
    ) -> StatusCode {
        as_member(
            world,
            crate::forks::hidden_ref,
            HIDDEN_REF,
            json!({
                "repo": fork_did,
                "forkRef": fork_ref,
                "remoteRef": remote_ref,
            }),
        )
        .await
        .status()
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
        assert_eq!(fork.default_branch().unwrap().as_str(), "refs/heads/main");
        assert_eq!(fork.origin_url(), Some(OriginUrl::new(source_url("kelp"))));
        assert!(
            fork.references().unwrap().iter().all(|record| {
                !record.name.as_str().starts_with("refs/cobs/")
                    && !record.name.as_str().starts_with("refs/hidden/")
            }),
            "a fork must copy only heads and tags, never cob or hidden refs"
        );

        let entry = fork
            .entry_at(setup.tip, &knot_types::RepoPath::new("tide.txt").unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(fork.read_blob(entry.oid).unwrap(), b"rock pool\n");
    }

    #[tokio::test]
    async fn forking_a_source_this_knot_does_not_host_is_not_found() {
        let world = World::new();
        world.grandfather(MEMBER_HOST);
        assert_eq!(
            as_member(&world, crate::repos::create_repo, CREATE, json!({ "rkey": "uni", "name": "uni", "source": format!("https://{KNOT_HOST}/did:plc:whelk/ghost") })).await.status(),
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
    async fn fork_sync_lifecycle() {
        let setup = forked_world().await;
        let source = setup.world.layout.open(&setup.source_did).unwrap();
        let new_tip = advance(&source, &main_ref(), "spray.txt", "salt\n", 1_002);

        assert_eq!(
            sync_fork(&setup.world, &setup.world.member, &setup.fork_did, "main").await,
            StatusCode::OK
        );
        let fork = setup.world.layout.open(&setup.fork_did).unwrap();
        assert_eq!(fork.find_ref(&main_ref()).unwrap(), Some(new_tip));

        assert_eq!(
            sync_fork(&setup.world, &setup.world.member, &setup.fork_did, "main").await,
            StatusCode::OK,
            "an up-to-date sync is a no-op"
        );
        let fork_after = setup.world.layout.open(&setup.fork_did).unwrap();
        assert_eq!(
            fork_after.find_ref(&main_ref()).unwrap(),
            Some(new_tip),
            "an up-to-date sync moves nothing"
        );

        assert_eq!(
            sync_fork(&setup.world, &setup.world.stranger, &setup.fork_did, "main").await,
            StatusCode::FORBIDDEN,
            "a stranger cannot sync a fork"
        );
        assert_eq!(
            sync_fork(
                &setup.world,
                &setup.world.member,
                &setup.fork_did,
                "driftwood"
            )
            .await,
            StatusCode::NOT_FOUND,
            "syncing a branch the upstream lacks isn't found"
        );
    }

    #[tokio::test]
    async fn a_repo_did_addresses_a_fork_whose_rkey_differs_from_its_name() {
        let world = World::new();
        world.grandfather(MEMBER_HOST);
        let source_did = create_repo_helper(&world, "kelp").await;
        let source = world.layout.open(&source_did).unwrap();
        advance(&source, &main_ref(), "reef.txt", "kelp forest\n", 1_000);

        let fork_did = fork_repo(&world, &source_url("kelp"), "3mjmslfzgwb22", "nautilus").await;

        let new_tip = advance(&source, &main_ref(), "spray.txt", "salt\n", 1_001);
        assert_eq!(
            sync_fork(&world, &world.member, &fork_did, "main").await,
            StatusCode::OK
        );
        assert_eq!(
            world
                .layout
                .open(&fork_did)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            Some(new_tip),
            "the fork will sync by repo DID, which the name never has to match"
        );
    }

    #[tokio::test]
    async fn hidden_ref_tracks_the_upstream_branch_and_stays_hidden() {
        let setup = forked_world().await;
        let source = setup.world.layout.open(&setup.source_did).unwrap();
        let new_tip = advance(&source, &main_ref(), "spray.txt", "salt\n", 1_002);

        assert_eq!(
            track_hidden(&setup.world, &setup.fork_did, "feature", "main").await,
            StatusCode::OK
        );

        let fork = setup.world.layout.open(&setup.fork_did).unwrap();
        let hidden = RefName::new("refs/hidden/feature/main").unwrap();
        assert_eq!(fork.find_ref(&hidden).unwrap(), Some(new_tip));
        assert!(
            fork.advertised_refs()
                .unwrap()
                .iter()
                .all(|record| !record.name.as_str().starts_with("refs/hidden/")),
            "a hidden ref must stay out of the public advertisement"
        );
        assert_eq!(
            track_hidden(&setup.world, &setup.fork_did, "feature", "main").await,
            StatusCode::OK,
            "tracking an already-tracked ref is idempotent"
        );
    }

    #[tokio::test]
    async fn hidden_ref_resolves_a_file_origin_by_trailing_segments() {
        let setup = forked_world().await;
        let source = setup.world.layout.open(&setup.source_did).unwrap();
        let hidden = RefName::new("refs/hidden/feature/main").unwrap();

        setup
            .world
            .layout
            .open(&setup.fork_did)
            .unwrap()
            .set_origin_url(&OriginUrl::new(format!(
                "file:///home/git/{}",
                setup.source_did.as_str()
            )))
            .unwrap();
        let did_tip = advance(&source, &main_ref(), "spray.txt", "salt\n", 1_002);
        assert_eq!(
            track_hidden(&setup.world, &setup.fork_did, "feature", "main").await,
            StatusCode::OK
        );
        assert_eq!(
            setup
                .world
                .layout
                .open(&setup.fork_did)
                .unwrap()
                .find_ref(&hidden)
                .unwrap(),
            Some(did_tip),
            "a trailing repo did resolves to the source repo"
        );

        setup
            .world
            .layout
            .open(&setup.fork_did)
            .unwrap()
            .set_origin_url(&OriginUrl::new(format!(
                "file:///home/git/did:web:{MEMBER_HOST}/kelp"
            )))
            .unwrap();
        let named_tip = advance(&source, &main_ref(), "swell.txt", "tide\n", 1_003);
        assert_eq!(
            track_hidden(&setup.world, &setup.fork_did, "feature", "main").await,
            StatusCode::OK
        );
        assert_eq!(
            setup
                .world
                .layout
                .open(&setup.fork_did)
                .unwrap()
                .find_ref(&hidden)
                .unwrap(),
            Some(named_tip),
            "a trailing owner and name resolves to the source repo"
        );
    }

    #[tokio::test]
    async fn hidden_ref_rejects_a_stale_or_non_http_stored_origin() {
        let setup = forked_world().await;
        let fork = setup.world.layout.open(&setup.fork_did).unwrap();

        fork.set_origin_url(&OriginUrl::new("file:///home/git/did:plc:whelk"))
            .unwrap();
        assert_eq!(
            track_hidden(&setup.world, &setup.fork_did, "feature", "main").await,
            StatusCode::NOT_FOUND,
            "The knot reports not found for a file origin with an unknown repo DID"
        );

        fork.set_origin_url(&OriginUrl::new("ssh://knot.nel.pet/did:plc:whelk/ghost"))
            .unwrap();
        assert_eq!(
            track_hidden(&setup.world, &setup.fork_did, "feature", "main").await,
            StatusCode::INTERNAL_SERVER_ERROR,
            "the knot reports an internal error for a stored origin scheme other than http, https, or file"
        );

        fork.set_origin_url(&OriginUrl::new("file:///kelp"))
            .unwrap();
        assert_eq!(
            track_hidden(&setup.world, &setup.fork_did, "feature", "main").await,
            StatusCode::INTERNAL_SERVER_ERROR,
            "the knot reports an internal error for a file origin whose only path segment isn't a DID"
        );
    }

    #[test]
    fn parse_trailing_resolves_each_stored_path_shape() {
        let shape = |raw: &str| {
            let url = url::Url::parse(raw).unwrap();
            match crate::forks::LocalPath::parse_trailing(&url) {
                Ok(crate::forks::LocalPath::Did(did)) => format!("did {did}"),
                Ok(crate::forks::LocalPath::Named { owner, name }) => {
                    format!("named {owner} {name}")
                }
                Err(reason) => format!("err {reason}"),
            }
        };
        [
            (
                "file:///home/git/did:web:oyster.cafe/kelp",
                "named did:web:oyster.cafe kelp",
            ),
            (
                "file:///home/git/did:web:oyster.cafe/kelp.git",
                "named did:web:oyster.cafe kelp",
            ),
            (
                "file:///home/git/did:web:oyster.cafe/did:plc:squid",
                "named did:web:oyster.cafe did:plc:squid",
            ),
            ("file:///data/repos/did:plc:squid", "did did:plc:squid"),
            ("file:///did:plc:squid", "did did:plc:squid"),
            (
                "file:///home/git/kelp",
                "err path ends in neither /owner-did/name or /repo-did",
            ),
            ("file:///kelp", "err path isn't a DID"),
            ("file:///", "err path must be /did or /owner/name"),
        ]
        .into_iter()
        .for_each(|(raw, expected)| assert_eq!(shape(raw), expected, "{raw}"));
    }

    #[tokio::test]
    async fn a_fork_over_http_takes_the_upstream_object_format_and_conflicts_when_it_changes() {
        let upstream_dir = tempfile::tempdir().unwrap();
        let upstream_path = upstream_dir.path().join("uni.git");
        let upstream =
            Repo::create_with_format(&upstream_path, knot_types::ObjectFormat::SHA1).unwrap();
        upstream.set_head(&main_ref()).unwrap();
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
        let plain = create_repo_helper(&world, "kelp").await;
        assert_eq!(
            world.layout.open(&plain).unwrap().object_format(),
            knot_types::ObjectFormat::SHA256,
            "a repo with no upstream still uses this knot's configured format"
        );

        let remote = "https://barnacle.nel.pet/did:plc:squid/uni";
        let fork_did = fork_repo(&world, remote, "uni", "uni").await;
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
                fork.entry_at(tip, &knot_types::RepoPath::new("tide.txt").unwrap())
                    .unwrap()
                    .unwrap()
                    .oid
            )
            .unwrap(),
            b"rock pool\n"
        );

        let new_tip = advance(
            &Repo::open(&upstream_path).unwrap(),
            &main_ref(),
            "spray.txt",
            "salt\n",
            1_002,
        );
        assert_eq!(
            sync_fork(&world, &world.member, &fork_did, "main").await,
            StatusCode::OK
        );
        assert_eq!(
            world
                .layout
                .open(&fork_did)
                .unwrap()
                .find_ref(&main_ref())
                .unwrap(),
            Some(new_tip)
        );

        let replaced = upstream_dir.path().join("replaced.git");
        let sha256 = Repo::create_with_format(&replaced, knot_types::ObjectFormat::SHA256).unwrap();
        sha256.set_head(&main_ref()).unwrap();
        advance(&sha256, &main_ref(), "reef.txt", "kelp forest\n", 1_000);
        *served.write() = replaced;
        assert_eq!(
            sync_fork(&world, &world.member, &fork_did, "main").await,
            StatusCode::CONFLICT,
            "the fork reports a format mismatch as a conflict"
        );
    }
}

mod legacy_admin_route {
    use super::*;
    use crate::legacy_admin::{ADD_MEMBER_ROUTE, LegacyAdminSecret};
    use tower::ServiceExt;

    const SECRET: &str = "nekomilk2";

    async fn call(router: &axum::Router, user: &str, password: &str, subject: &str) -> StatusCode {
        call_at(router, ADD_MEMBER_ROUTE, user, password, subject).await
    }

    async fn call_at(
        router: &axum::Router,
        route: &str,
        user: &str,
        password: &str,
        subject: &str,
    ) -> StatusCode {
        let encoded = base64::engine::general_purpose::STANDARD
            .encode(format!("{user}:{password}").as_bytes());
        let request = http::Request::builder()
            .method("POST")
            .uri(route)
            .header(AUTHORIZATION, format!("Basic {encoded}"))
            .header(http::header::CONTENT_TYPE, "application/json")
            .body(axum::body::Body::from(
                json!({ "subject": subject }).to_string(),
            ))
            .unwrap();
        router.clone().oneshot(request).await.unwrap().status()
    }

    #[tokio::test]
    async fn the_legacy_route_admits_a_member_only_with_the_configured_credentials() {
        let world = World::new();
        let router = crate::router(Arc::clone(&world.state)).merge(crate::legacy_admin::router(
            Arc::clone(&world.state),
            LegacyAdminSecret::new(SECRET).unwrap(),
        ));
        let subject = format!("did:web:{MEMBER_HOST}");

        let version = http::Request::builder()
            .method("GET")
            .uri(crate::service::VERSION_ROUTE)
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(
            router.clone().oneshot(version).await.unwrap().status(),
            StatusCode::OK,
            "merging the legacy route leaves the xrpc routes reachable"
        );

        let refused = futures::future::join_all(
            [("admin", "nope"), ("root", SECRET), ("admin", "")]
                .map(|(user, password)| call(&router, user, password, &subject)),
        )
        .await;
        assert!(
            refused
                .iter()
                .all(|status| *status == StatusCode::UNAUTHORIZED),
            "the knot refuses a wrong user or secret, got {refused:?}"
        );
        assert_eq!(
            call(
                &router,
                "admin",
                SECRET,
                &"n".repeat(world.state.byte_limits.body.get() + 1)
            )
            .await,
            StatusCode::PAYLOAD_TOO_LARGE
        );
        assert_eq!(
            world.state.index.effective_member(&account(MEMBER_HOST)),
            Resolved::Ready(false),
            "a refused call grants nothing"
        );

        assert_eq!(
            call(&router, "admin", SECRET, &subject).await,
            StatusCode::OK
        );
        assert_eq!(
            world.state.index.effective_member(&account(MEMBER_HOST)),
            Resolved::Ready(true),
            "the legacy route adds a member outright, the same as the xrpc one"
        );
        let Resolved::Ready(members) = world.state.index.member_entries() else {
            panic!("Member roll is warm in this test");
        };
        assert_eq!(
            members
                .iter()
                .find(|(subject, _)| *subject == account(MEMBER_HOST))
                .expect("Member is on roll")
                .1
                .added_by,
            world.state.service_owner,
            "the legacy route has no actor of its own, so `added_by` is the service owner"
        );

        assert_eq!(
            call(&router, "admin", SECRET, &subject).await,
            StatusCode::OK,
            "the legacy route is idempotent, matching the Go knot"
        );
    }

    #[tokio::test]
    async fn the_temp_server_routes_ban_unban_and_remove_with_the_configured_credentials() {
        use crate::legacy_admin::{
            BAN_USER_ROUTE, REMOVE_MEMBER_ROUTE, TEMP_ADD_MEMBER_ROUTE, UNBAN_USER_ROUTE,
        };

        let world = World::open();
        let router = crate::legacy_admin::router(
            Arc::clone(&world.state),
            LegacyAdminSecret::new(SECRET).unwrap(),
        );
        let stranger = format!("did:web:{STRANGER_HOST}");
        let blocked = || world.state.index.is_blocked(&account(STRANGER_HOST));

        assert_eq!(
            call_at(&router, BAN_USER_ROUTE, "admin", "nope", &stranger).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            blocked(),
            Resolved::Ready(false),
            "a refused call bans nobody"
        );
        assert_eq!(
            call_at(&router, BAN_USER_ROUTE, "admin", SECRET, &stranger).await,
            StatusCode::OK
        );
        assert_eq!(blocked(), Resolved::Ready(true));
        assert_eq!(
            call_at(&router, UNBAN_USER_ROUTE, "admin", SECRET, &stranger).await,
            StatusCode::OK
        );
        assert_eq!(blocked(), Resolved::Ready(false));
        assert_eq!(
            call_at(
                &router,
                BAN_USER_ROUTE,
                "admin",
                SECRET,
                &format!("did:web:{ADMIN_HOST}")
            )
            .await,
            StatusCode::FORBIDDEN,
            "the secret doesn't lift the admin carve-out"
        );

        let member = format!("did:web:{MEMBER_HOST}");
        assert_eq!(
            call_at(&router, TEMP_ADD_MEMBER_ROUTE, "admin", SECRET, &member).await,
            StatusCode::OK
        );
        assert_eq!(
            world.state.index.effective_member(&account(MEMBER_HOST)),
            Resolved::Ready(true)
        );
        assert_eq!(
            call_at(&router, REMOVE_MEMBER_ROUTE, "admin", SECRET, &member).await,
            StatusCode::OK
        );
        assert_eq!(
            world.state.index.effective_member(&account(MEMBER_HOST)),
            Resolved::Ready(false)
        );
    }

    #[tokio::test]
    async fn the_legacy_route_sheds_a_pre_auth_flood_from_one_peer() {
        use axum::extract::ConnectInfo;
        use std::net::SocketAddr;

        let world = World::new();
        let router = crate::legacy_admin::router(
            Arc::clone(&world.state),
            LegacyAdminSecret::new(SECRET).unwrap(),
        );
        let peer = SocketAddr::from(([203, 0, 113, 9], 5555));

        let statuses: Vec<StatusCode> = futures::stream::iter(0..22)
            .then(|_| {
                let router = router.clone();
                async move {
                    let mut request = http::Request::builder()
                        .method("POST")
                        .uri(ADD_MEMBER_ROUTE)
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
        assert_eq!(limits.response.get(), 5 * 1024 * 1024);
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

mod rolls {
    use super::*;

    const DENIED: &str = "you have no live collaboration on this repository";
    const GRACE: u64 = 21_600;

    #[derive(Debug, Clone, Copy)]
    enum WhichRoll {
        Knot,
        Repository,
    }

    struct Seat {
        world: World,
        from: String,
        repo: Option<RepoDid>,
        subject: AccountDid,
    }

    impl Seat {
        async fn opened(which: WhichRoll) -> Self {
            let world = World::new();
            let repo = match which {
                WhichRoll::Knot => None,
                WhichRoll::Repository => {
                    world.grandfather(MEMBER_HOST);
                    Some(create_repo_helper(&world, "nautilus").await)
                }
            };
            let subject = account(STRANGER_HOST);
            world.seed(repo.as_ref(), STRANGER_HOST);
            let seat = Self {
                world,
                from: format!("{which:?}"),
                repo,
                subject,
            };
            assert_eq!(
                seat.on_roll(),
                Resolved::Ready(true),
                "{}: the fixture must open on the roll",
                seat.from
            );
            seat
        }

        fn repo(&self) -> Option<&RepoDid> {
            self.repo.as_ref()
        }

        fn on_roll(&self) -> Resolved<bool> {
            self.world.on_roll(self.repo(), &self.subject)
        }

        async fn allowed(&self) -> bool {
            let state = &self.world.state;
            match self.repo() {
                Some(repo) => crate::authorize_push(state, &self.subject, repo, DENIED).await,
                None => crate::authorize_create(state, &self.subject, DENIED).await,
            }
            .is_ok()
        }
    }

    async fn every_roll(check: impl AsyncFn(Seat)) {
        check(Seat::opened(WhichRoll::Knot).await).await;
        check(Seat::opened(WhichRoll::Repository).await).await;
    }

    #[tokio::test]
    async fn a_second_add_leaves_the_entry_and_the_admins_revocation_clears_it() {
        every_roll(async |seated: Seat| {
            let from = &seated.from;
            let world = &seated.world;

            let repeated = offer(world, seated.repo(), &seated.subject).await;
            assert_eq!(
                repeated,
                StatusCode::OK,
                "{from}: an operator adding again keeps the entry it already made rather \
                    than appending another"
            );
            assert_eq!(
                seated.on_roll(),
                Resolved::Ready(true),
                "{from}: a second add leaves the entry alone"
            );

            let body = subject_body(seated.repo(), &seated.subject);
            let revoked = match seated.repo() {
                None => as_admin(world, remove_member, REMOVE_MEMBER, body).await,
                Some(_) => as_member(world, remove_collaborator, REMOVE_COLLAB, body).await,
            }
            .status();
            assert_eq!(
                revoked,
                StatusCode::OK,
                "{from}: a revocation is one of the two changes an acl consumer reads"
            );
            assert_eq!(
                seated.on_roll(),
                Resolved::Ready(false),
                "{from}: the revocation has to leave a Removal behind"
            );
        })
        .await;
    }

    #[tokio::test]
    async fn the_roll_alone_decides_every_gated_call_and_never_reads_a_pds() {
        every_roll(async |seated: Seat| {
            let from = &seated.from;
            assert_eq!(
                (seated.allowed().await, seated.world.record_reads()),
                (true, 0),
                "{from}: the roll says this account is seated, and that is the whole answer"
            );
            seated.world.advance(GRACE * 2);
            assert_eq!(
                (seated.allowed().await, seated.world.record_reads()),
                (true, 0),
                "{from}: an entry never expires, so no amount of time sends the knot to a pds"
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
        async fn no_roll_change_ever_publishes_a_record() {
            let world = World::new();
            let state = world.state();
            let (code, _) = state.invite_codes.mint(&*state.entropy, state.now());
            assert_eq!(
                offer(&world, None, &account(MEMBER_HOST)).await,
                StatusCode::OK
            );
            assert_eq!(redeem(&world, &world.stranger, &code).await, StatusCode::OK);

            assert!(
                members_changes(&world)
                    .iter()
                    .all(|change| change.record.bytes().is_none()),
                "the knot holds the list and nothing about it reaches atproto"
            );
        }

        const FIXTURE_COLLECTION: &str = "sh.tangled.git.ref";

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
                &records,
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

        #[tokio::test]
        async fn a_roll_never_puts_a_chain_on_the_knots_own_repository() {
            let world = World::new();
            world.seed(None, "limpet.nel.pet");
            world.seed(None, "whelk.nel.pet");
            let meta = Repo::open(world.state.meta_path.clone()).unwrap();
            crate::materialize::enable_surfaces(&world.state);
            assert!(
                knot_record::chain::tip(&meta).unwrap().is_none(),
                "the roll is the knot's own truth, and none of it is mirrored to atproto"
            );
            assert!(
                framed_events(&world).is_empty(),
                "a roll write reaches no firehose consumer"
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
            let post = |nsid: &'static str, subject: &str| {
                let mut request = http::Request::builder()
                    .method("POST")
                    .uri(match nsid {
                        ADD_MEMBER => crate::members::ADD_ROUTE,
                        _ => crate::members::REMOVE_ROUTE,
                    })
                    .header(
                        http::header::AUTHORIZATION,
                        format!("Bearer {}", mint(&world.admin, nsid)),
                    )
                    .body(Body::from(
                        serde_json::to_vec(&json!({ "subject": subject })).unwrap(),
                    ))
                    .unwrap();
                request
                    .extensions_mut()
                    .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 31], 5555))));
                app.clone().oneshot(request)
            };

            let holds = |world: &World, subject: &str| match world.state.index.member_entries() {
                knot_index::Resolved::Ready(entries) => {
                    entries.iter().any(|(did, _)| did.as_str() == subject)
                }
                knot_index::Resolved::Warming => panic!("The members projection is warming"),
            };
            let response = post(ADD_MEMBER, "did:plc:limpet").await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "the healthy add lands");
            assert!(holds(&world, "did:plc:limpet"));

            let meta = Repo::open(world.state.meta_path.clone()).unwrap();
            let junk = meta.git().write_blob(b"not a commit").unwrap().detach();
            meta.update_ref(&knot_git::RefUpdate::Create {
                name: knot_types::RefName::new(knot_record::chain::CHAIN_REF).unwrap(),
                new: knot_types::Oid::from(junk),
            })
            .unwrap();

            let response = post(ADD_MEMBER, "did:plc:whelk").await.unwrap();
            assert_eq!(
                response.status(),
                StatusCode::OK,
                "an add stands even when the chain is unreadable"
            );
            assert!(
                holds(&world, "did:plc:whelk"),
                "the projection refreshes even with a broken chain ref"
            );

            let response = post(REMOVE_MEMBER, "did:plc:whelk").await.unwrap();
            assert_eq!(
                response.status(),
                StatusCode::OK,
                "the removal stands even when the chain is unreadable"
            );
            assert!(
                !holds(&world, "did:plc:whelk"),
                "the projection drops the removed member"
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
    crate::plc::sweep_tick(&repo.state, &mut memory).await;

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
    crate::plc::sweep_tick(&repo.state, &mut memory).await;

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
        crate::plc::sweep_tick(&repo.state, &mut memory).await;
    }

    assert_eq!(
        repo.fake.lock().post_count,
        1,
        "Sweep gives up at first permanent rejection. Second due pass skips that repository"
    );
    assert_eq!(memory.settled.len(), 0);
    assert!(memory.is_given_up(repo.did.as_str()));
}

const COMMENT: &str = "sh.tangled.feed.comment";

const LEGACY_COMMENT: &str = "sh.tangled.repo.issue.comment";

const MARKUP: &str = "sh.tangled.markup.markdown";

const REACTION: &str = "sh.tangled.feed.reaction";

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
        create_as(self.world, actor, self.repo, COMMENT, None, record).await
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
            COMMENT,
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
        kind: &str,
    ) -> (StatusCode, serde_json::Value) {
        create_as(
            self.world,
            actor,
            self.repo,
            REACTION,
            None,
            json!({
                "$type": REACTION,
                "subject": subject,
                "reaction": kind,
                "createdAt": "2026-09-11T00:00:00Z"
            }),
        )
        .await
    }

    async fn erase(
        &self,
        actor: &Actor,
        collection: &str,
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

#[tokio::test]
async fn comment_opens_edits_and_deletes_along_its_version_chain() {
    let (world, repo) = issue_world().await;
    let (issue_uri, issue_cid) = opened(&world, &world.stranger, &repo, "kelp").await;
    let contribution = Contribution::on(&world, &repo);

    let written = ok(contribution
        .comment(&world.stranger, &issue_uri, &issue_cid, "a drifter")
        .await);
    let comment_uri = uri_of(&written);
    let v1 = cid_of(&written);
    assert!(
        comment_uri
            .as_str()
            .starts_with(&format!("at://{}/{COMMENT}/", repo.as_str()))
    );
    assert_eq!(
        records_in(&world, &repo, COMMENT).await,
        vec![comment_uri.as_str().to_owned()]
    );
    let record = ok(record_at(&world, &repo, &comment_uri, None).await);
    assert_eq!(record["value"]["$type"], COMMENT);
    assert_eq!(record["value"]["subject"]["uri"], issue_uri.as_str());
    assert_eq!(
        record["value"]["subject"]["cid"]["$link"],
        issue_cid.to_string(),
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

    let reply = ok(contribution
        .replying(
            &world.stranger,
            &issue_uri,
            &issue_cid,
            &comment_uri,
            &v1,
            "on the drifter",
        )
        .await);
    let reply_uri = uri_of(&reply);
    let reply_record = ok(record_at(&world, &repo, &reply_uri, None).await);
    assert_eq!(
        reply_record["value"]["replyTo"]["uri"],
        comment_uri.as_str()
    );

    let edited = ok(contribution
        .edit(
            &world.stranger,
            &comment_uri,
            &v1,
            &issue_uri,
            &issue_cid,
            "the drifter",
        )
        .await);
    let v2 = cid_of(&edited);
    assert_ne!(v1, v2);

    let stale = failed(
        contribution
            .edit(
                &world.stranger,
                &comment_uri,
                &v1,
                &issue_uri,
                &issue_cid,
                "the late drifter",
            )
            .await,
        StatusCode::CONFLICT,
    );
    assert_eq!(stale["error"], "InvalidSwap");

    let maintained = ok(contribution
        .edit(
            &world.member,
            &comment_uri,
            &v2,
            &issue_uri,
            &issue_cid,
            "the drifter, kept",
        )
        .await);
    let v3 = cid_of(&maintained);
    assert_eq!(
        ok(record_at(&world, &repo, &comment_uri, None).await)["value"]["x-tngl-editor"],
        world.member.did.as_str()
    );

    let owned_by_member = ok(contribution
        .comment(&world.member, &issue_uri, &issue_cid, "owner's note")
        .await);
    let owned_uri = uri_of(&owned_by_member);
    let owned_v1 = cid_of(&owned_by_member);
    let denied = failed(
        contribution
            .edit(
                &world.stranger,
                &owned_uri,
                &owned_v1,
                &issue_uri,
                &issue_cid,
                "rewritten",
            )
            .await,
        StatusCode::FORBIDDEN,
    );
    assert!(denied["message"].as_str().unwrap().contains("author"));

    let deleted = ok(contribution
        .erase(&world.member, COMMENT, &comment_uri, &v3)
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
async fn comment_rejects_subjects_this_knot_doesnt_serve() {
    let (world, repo) = issue_world().await;
    let (issue_uri, v1) = opened(&world, &world.stranger, &repo, "kelp").await;
    let contribution = Contribution::on(&world, &repo);

    let missing = at_of(
        &repo,
        knot_types::RecordCollection::new(ISSUE).unwrap(),
        "3lubrptx57d33",
    );
    let rejected = failed(
        contribution
            .comment(&world.stranger, &missing, &v1, "nope")
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&rejected, &["isn't a record on this knot"]);

    let edited_issue = ok(edit_issue(
        &world,
        &world.stranger,
        &repo,
        &issue_uri,
        &v1,
        "kelp, again",
    )
    .await);
    let standing = cid_of(&edited_issue);
    let stale_subject = failed(
        contribution
            .comment(&world.stranger, &issue_uri, &v1, "nope")
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&stale_subject, &["strongRef CID is", "now has version"]);
    assert!(
        stale_subject["message"]
            .as_str()
            .unwrap()
            .contains(&standing.to_string())
    );

    let on_state = at_of(
        &repo,
        knot_types::RecordCollection::new(ISSUE_STATE).unwrap(),
        "3lubrptx57d44",
    );
    let wrong_collection = failed(
        contribution
            .comment(&world.stranger, &on_state, &standing, "nope")
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(
        &wrong_collection,
        &["takes issues and pulls as comment subjects"],
    );

    let legacy = failed(
        create_as(
            &world,
            &world.stranger,
            &repo,
            LEGACY_COMMENT,
            None,
            retype(
                comment_record(&issue_uri, &standing, "old world"),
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
            COMMENT,
            Some("3lubrptx57d55".to_owned()),
            comment_record(&issue_uri, &standing, "mine"),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&minted, &["mints the record key"]);

    let empty = failed(
        contribution
            .comment(&world.stranger, &issue_uri, &standing, "")
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&empty, &["unusable"]);

    let replied_wrong = failed(
        contribution
            .replying(
                &world.stranger,
                &issue_uri,
                &standing,
                &issue_uri,
                &standing,
                "nope",
            )
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&replied_wrong, &["the uri's collection is", "takes"]);

    ok(transition(
        &world,
        &world.stranger,
        &repo,
        &issue_uri,
        IssueState::Closed,
    )
    .await);
    ok(contribution
        .comment(&world.stranger, &issue_uri, &standing, "still fine")
        .await);
}

fn at_of(repo: &RepoDid, collection: knot_types::RecordCollection, rkey: &str) -> AtUri<String> {
    knot_types::RecordAddress::new(collection, knot_types::RecordRkey::new(rkey).unwrap())
        .at_uri(repo)
}

#[tokio::test]
async fn reaction_answers_one_live_record_per_actor_subject_and_kind() {
    let (world, repo) = issue_world().await;
    let (issue_uri, _) = opened(&world, &world.stranger, &repo, "kelp").await;
    let contribution = Contribution::on(&world, &repo);

    let liked = ok(contribution.react(&world.stranger, &issue_uri, "❤️").await);
    let like_uri = uri_of(&liked);
    let like_v1 = cid_of(&liked);
    assert!(
        like_uri
            .as_str()
            .starts_with(&format!("at://{}/{REACTION}/", repo.as_str()))
    );
    let record = ok(record_at(&world, &repo, &like_uri, None).await);
    assert_eq!(record["value"]["$type"], REACTION);
    assert_eq!(record["value"]["subject"], issue_uri.as_str());
    assert_eq!(record["value"]["reaction"], "❤️");
    assert_eq!(
        record["value"]["x-tngl-editor"],
        world.stranger.did.as_str()
    );

    let again = ok(contribution.react(&world.stranger, &issue_uri, "❤️").await);
    assert_eq!(again["uri"], like_uri.as_str());
    assert_eq!(again["cid"], like_v1.to_string());
    assert_eq!(
        again["commit"]["rev"], liked["commit"]["rev"],
        "the second identical react should return the first commit"
    );
    assert_eq!(records_in(&world, &repo, REACTION).await.len(), 1);

    let rocket = ok(contribution.react(&world.stranger, &issue_uri, "🚀").await);
    let rocket_uri = uri_of(&rocket);
    assert_ne!(rocket_uri, like_uri);
    let members = ok(contribution.react(&world.member, &issue_uri, "❤️").await);
    let members_uri = uri_of(&members);
    assert_ne!(members_uri, like_uri);
    assert_ne!(members_uri, rocket_uri);
    assert_eq!(records_in(&world, &repo, REACTION).await.len(), 3);

    let put = failed(
        put_as(
            &world,
            &world.stranger,
            &repo,
            REACTION,
            rkey_of(&like_uri),
            json!({ "swapRecord": like_v1 }),
            json!({ "$type": REACTION, "subject": issue_uri, "reaction": "🚀" }),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&put, &["never edited"]);

    let erased = ok(contribution
        .erase(&world.member, REACTION, &like_uri, &like_v1)
        .await);
    assert!(erased.get("uri").is_none());
    let (status, gone) = record_at(&world, &repo, &like_uri, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(gone["error"], "RecordNotFound");

    let reminted = ok(contribution.react(&world.stranger, &issue_uri, "❤️").await);
    assert_ne!(
        uri_of(&reminted),
        like_uri,
        "creating again after a delete has to produce a new record"
    );

    let denied = failed(
        contribution
            .erase(&world.stranger, REACTION, &members_uri, &cid_of(&members))
            .await,
        StatusCode::FORBIDDEN,
    );
    assert!(denied["message"].as_str().unwrap().contains("author"));
}

#[tokio::test]
async fn reaction_opens_only_on_live_subjects() {
    let (world, repo) = issue_world().await;
    let (issue_uri, v1) = opened(&world, &world.stranger, &repo, "kelp").await;
    let contribution = Contribution::on(&world, &repo);
    let liked = ok(contribution.react(&world.member, &issue_uri, "❤️").await);
    let like_uri = uri_of(&liked);

    let missing = at_of(
        &repo,
        knot_types::RecordCollection::new(ISSUE).unwrap(),
        "3lubrptx57d33",
    );
    let rejected = failed(
        contribution.react(&world.stranger, &missing, "👍").await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&rejected, &["isn't a record on this knot"]);

    ok(delete_issue(&world, &world.stranger, &repo, &issue_uri, &v1).await);
    let erased = failed(
        contribution.react(&world.member, &issue_uri, "❤️").await,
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
    let (world, repo) = issue_world().await;
    let (issue_uri, issue_v1) = opened(&world, &world.stranger, &repo, "kelp").await;
    let contribution = Contribution::on(&world, &repo);

    let written = ok(contribution
        .comment(&world.stranger, &issue_uri, &issue_v1, "a drifter")
        .await);
    let comment_uri = uri_of(&written);
    let comment_v1 = cid_of(&written);
    let (_, issue_address) = knot_types::RecordAddress::parse_at_uri(&issue_uri).unwrap();

    ok(delete_issue(&world, &world.stranger, &repo, &issue_uri, &issue_v1).await);

    assert_eq!(
        ok(record_at(&world, &repo, &comment_uri, None).await)["cid"],
        comment_v1.to_string(),
        "the comment must stay readable after its issue is deleted"
    );
    assert_eq!(
        records_in(&world, &repo, COMMENT).await,
        vec![comment_uri.as_str().to_owned()]
    );
    assert!(records_in(&world, &repo, ISSUE).await.is_empty());
    assert_eq!(
        versions_page(&world, &comment_uri, None).await["versions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        world.state.index.social_children_of(&repo, &issue_address),
        knot_index::Resolved::Ready(Vec::new()),
        "the index shouldn't list children of a deleted issue"
    );
}

#[tokio::test]
async fn comment_rejects_extras_it_cant_store() {
    let (world, repo) = issue_world().await;
    let (issue_uri, issue_cid) = opened(&world, &world.stranger, &repo, "kelp").await;
    let contribution = Contribution::on(&world, &repo);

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

    let mut rounded = comment_record(&issue_uri, &issue_cid, "with a round");
    rounded["pullRoundIdx"] = json!(0);
    message_contains(
        &rejected_with(rounded).await,
        &["pullRoundIdx", "this subject is an issue"],
    );

    let mut blank = comment_record(&issue_uri, &issue_cid, "kelp");
    blank["body"]["original"] = json!("   ");
    message_contains(&rejected_with(blank).await, &["original is unusable"]);

    let mut embedded = comment_record(&issue_uri, &issue_cid, "with an embed");
    embedded["embed"] = json!({ "$type": "sh.tangled.embed.commit", "commit": {} });
    message_contains(
        &rejected_with(embedded).await,
        &["embed is an attachment", "leave embed out"],
    );

    let mut malformed = comment_record(&issue_uri, &issue_cid, "with a malformed blob");
    malformed["body"]["blobs"] = json!([{
        "$type": "blob",
        "ref": { "$link": "not-a-cid" },
        "mimeType": "image/png",
        "size": 5
    }]);
    message_contains(&rejected_with(malformed).await, &["unusable"]);
}

#[tokio::test]
async fn comment_subject_and_reply_are_fixed_at_open() {
    let (world, repo) = issue_world().await;
    let (issue_uri, issue_cid) = opened(&world, &world.stranger, &repo, "kelp").await;
    let contribution = Contribution::on(&world, &repo);

    let drifter = ok(contribution
        .comment(&world.stranger, &issue_uri, &issue_cid, "a drifter")
        .await);
    let drifter_uri = uri_of(&drifter);
    let drifter_v1 = cid_of(&drifter);
    let reply = ok(contribution
        .replying(
            &world.stranger,
            &issue_uri,
            &issue_cid,
            &drifter_uri,
            &drifter_v1,
            "on the drifter",
        )
        .await);
    let reply_uri = uri_of(&reply);
    let reply_v1 = cid_of(&reply);
    let never: crate::out::CidString =
        serde_json::from_value(json!(knot_types::dag_cbor_cid(b"never minted").to_string()))
            .unwrap();

    let swapped_subject = failed(
        contribution
            .put(&world.stranger, &reply_uri, &reply_v1, {
                let mut record = comment_record(&issue_uri, &issue_cid, "on the drifter, kept");
                record["subject"]["cid"] = json!(never.to_string());
                record
            })
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&swapped_subject, &["subject is set at creation"]);

    let swapped_reply = failed(
        contribution
            .put(
                &world.stranger,
                &reply_uri,
                &reply_v1,
                comment_record_replying(
                    &issue_uri,
                    &issue_cid,
                    &drifter_uri,
                    &never,
                    "on the drifter, kept",
                ),
            )
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&swapped_reply, &["reply is set at creation"]);

    let dropped_reply = failed(
        contribution
            .put(
                &world.stranger,
                &reply_uri,
                &reply_v1,
                comment_record(&issue_uri, &issue_cid, "on the drifter, kept"),
            )
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&dropped_reply, &["reply is set at creation"]);

    let gained_reply = failed(
        contribution
            .put(
                &world.stranger,
                &drifter_uri,
                &drifter_v1,
                comment_record_replying(
                    &issue_uri,
                    &issue_cid,
                    &reply_uri,
                    &reply_v1,
                    "the drifter, kept",
                ),
            )
            .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&gained_reply, &["reply is set at creation"]);

    let kept = ok(contribution
        .put(
            &world.stranger,
            &reply_uri,
            &reply_v1,
            comment_record_replying(
                &issue_uri,
                &issue_cid,
                &drifter_uri,
                &drifter_v1,
                "on the drifter, kept",
            ),
        )
        .await);
    assert_ne!(cid_of(&kept), reply_v1);

    let drifter_v2 = cid_of(&ok(contribution
        .edit(
            &world.stranger,
            &drifter_uri,
            &drifter_v1,
            &issue_uri,
            &issue_cid,
            "the drifter, kept",
        )
        .await));
    let stale = failed(
        contribution
            .replying(
                &world.stranger,
                &issue_uri,
                &issue_cid,
                &drifter_uri,
                &drifter_v1,
                "on the drifter",
            )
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

    ok(contribution
        .replying(
            &world.stranger,
            &issue_uri,
            &issue_cid,
            &drifter_uri,
            &drifter_v2,
            "on the drifter",
        )
        .await);
}

#[tokio::test]
async fn reaction_accepts_any_live_record_as_subject() {
    let (world, repo) = issue_world().await;
    let (issue_uri, issue_cid) = opened(&world, &world.stranger, &repo, "kelp").await;
    let contribution = Contribution::on(&world, &repo);

    let drifter = ok(contribution
        .comment(&world.stranger, &issue_uri, &issue_cid, "a drifter")
        .await);
    let drifter_uri = uri_of(&drifter);
    let closed = ok(transition(
        &world,
        &world.stranger,
        &repo,
        &issue_uri,
        IssueState::Closed,
    )
    .await);
    let state_uri = uri_of(&closed);

    ok(contribution.react(&world.member, &drifter_uri, "👀").await);
    ok(contribution.react(&world.member, &state_uri, "🚀").await);
    let on_comment = ok(contribution
        .react(&world.stranger, &drifter_uri, "👍")
        .await);
    let reaction_uri = uri_of(&on_comment);
    ok(contribution.react(&world.member, &reaction_uri, "❤️").await);

    assert_eq!(records_in(&world, &repo, REACTION).await.len(), 4);
    assert_eq!(
        ok(record_at(&world, &repo, &reaction_uri, None).await)["value"]["subject"],
        drifter_uri.as_str(),
        "a reaction can target any existing record in the repository"
    );
}

#[tokio::test]
async fn no_op_edit_by_stranger_is_still_forbidden() {
    let (world, repo) = issue_world().await;
    let (issue_uri, issue_cid) = opened(&world, &world.stranger, &repo, "kelp").await;
    let contribution = Contribution::on(&world, &repo);

    let owned = ok(contribution
        .comment(&world.member, &issue_uri, &issue_cid, "owner's note")
        .await);
    let owned_uri = uri_of(&owned);
    let owned_v1 = cid_of(&owned);

    let denied = failed(
        contribution
            .edit(
                &world.stranger,
                &owned_uri,
                &owned_v1,
                &issue_uri,
                &issue_cid,
                "owner's note",
            )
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

    let minted = ok(contribution
        .edit(
            &world.member,
            &owned_uri,
            &owned_v1,
            &issue_uri,
            &issue_cid,
            "owner's note",
        )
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
    let (world, repo) = issue_world().await;
    let (issue_uri, _) = opened(&world, &world.stranger, &repo, "kelp").await;
    let contribution = Contribution::on(&world, &repo);

    let liked = ok(contribution.react(&world.stranger, &issue_uri, "❤️").await);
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
        contribution.react(&world.stranger, &issue_uri, "❤️").await,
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
    let again = ok(contribution.react(&world.stranger, &issue_uri, "❤️").await);
    assert_eq!(again["uri"], like_uri.as_str());
    assert_eq!(
        records_in(&world, &repo, REACTION).await.len(),
        1,
        "the rejected second react shouldn't create a duplicate"
    );
}

const LABEL_DEF: &str = "sh.tangled.label.definition";
const LABEL_OP: &str = "sh.tangled.label.op";

fn def_body(name: &str, scope: &[&str], value_type: serde_json::Value) -> serde_json::Value {
    json!({
        "$type": LABEL_DEF,
        "name": name,
        "scope": scope,
        "multiple": false,
        "createdAt": "2026-09-01T00:00:00Z",
        "valueType": value_type,
    })
}

fn null_type() -> serde_json::Value {
    json!({"type": "null", "format": "any"})
}

fn assignee_type() -> serde_json::Value {
    json!({"type": "string", "format": "did"})
}

fn op_body(
    subject: &AtUri<String>,
    add: serde_json::Value,
    delete: serde_json::Value,
) -> serde_json::Value {
    json!({
        "$type": LABEL_OP,
        "subject": subject.as_str(),
        "add": add,
        "delete": delete,
        "performedAt": "2026-09-01T00:00:00Z",
    })
}

fn operand(key: &str, value: &str) -> serde_json::Value {
    json!({ "key": key, "value": value })
}

async fn define_label(
    world: &World,
    repo: &RepoDid,
    slug: &str,
    name: &str,
    scope: &[&str],
    value_type: serde_json::Value,
    multiple: bool,
) -> (AtUri<String>, crate::out::CidString) {
    let mut body = def_body(name, scope, value_type);
    body["multiple"] = json!(multiple);
    let written = ok(create_as(
        world,
        &world.member,
        repo,
        LABEL_DEF,
        Some(slug.to_owned()),
        body,
    )
    .await);
    (uri_of(&written), cid_of(&written))
}

async fn wontfix(world: &World, repo: &RepoDid) -> (AtUri<String>, crate::out::CidString) {
    define_label(
        world,
        repo,
        "wontfix",
        "wontfix",
        &["sh.tangled.repo.issue"],
        null_type(),
        false,
    )
    .await
}

fn remote_triage(world: &World, rkey: &str) -> String {
    world.publish_remote_def(
        rkey,
        json!({
            "name": rkey,
            "scope": ["sh.tangled.repo.issue"],
            "multiple": true,
            "createdAt": "2026-09-01T00:00:00Z",
            "valueType": {"type": "string", "format": "any"}
        }),
    );
    format!("at://{}/{LABEL_DEF}/{rkey}", world.stranger.did.as_str())
}

#[tokio::test]
async fn label_defs_belong_to_the_owner_and_go_by_their_slug() {
    let (world, repo) = issue_world().await;

    let refused = failed(
        create_as(
            &world,
            &world.stranger,
            &repo,
            LABEL_DEF,
            Some("wontfix".to_owned()),
            def_body("wontfix", &["sh.tangled.repo.issue"], null_type()),
        )
        .await,
        StatusCode::FORBIDDEN,
    );
    message_contains(&refused, &["label defs belong to the repository's owner"]);

    let refused_policy = failed(
        create_as(
            &world,
            &world.admin,
            &repo,
            LABEL_DEF,
            Some("wontfix".to_owned()),
            def_body("wontfix", &["sh.tangled.repo.issue"], null_type()),
        )
        .await,
        StatusCode::FORBIDDEN,
    );
    message_contains(
        &refused_policy,
        &["label defs belong to the repository's owner"],
    );

    let no_slug = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_DEF,
            None,
            def_body("wontfix", &["sh.tangled.repo.issue"], null_type()),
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
        records_in(&world, &repo, LABEL_DEF).await,
        vec![uri.as_str().to_owned()]
    );
    let served = ok(record_at(&world, &repo, &uri, None).await);
    assert_eq!(served["value"]["name"], "wontfix");
    assert_eq!(served["value"]["x-tngl-editor"], world.member.did.as_str());

    let duplicate = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_DEF,
            Some("wontfix".to_owned()),
            def_body("wontfix2", &["sh.tangled.repo.issue"], null_type()),
        )
        .await,
        StatusCode::CONFLICT,
    );
    message_contains(&duplicate, &["already stands"]);

    let edited = ok(put_as(
        &world,
        &world.member,
        &repo,
        LABEL_DEF,
        "wontfix".to_owned(),
        json!({ "swapRecord": cid }),
        def_body("never_happening", &["sh.tangled.repo.issue"], null_type()),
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
            LABEL_DEF,
            "wontfix".to_owned(),
            json!({ "swapRecord": cid_of(&edited) }),
            def_body("taken_over", &["sh.tangled.repo.issue"], null_type()),
        )
        .await,
        StatusCode::FORBIDDEN,
    );
    message_contains(
        &outsider,
        &["label defs belong to the repository's owner alone"],
    );

    ok(delete_as(
        &world,
        &world.member,
        &repo,
        LABEL_DEF,
        "wontfix".to_owned(),
        json!({ "swapRecord": cid_of(&edited) }),
    )
    .await);
    assert_eq!(
        records_in(&world, &repo, LABEL_DEF).await,
        Vec::<String>::new(),
        "the erased def stops serving, the way every social record does"
    );
}

#[tokio::test]
async fn label_ops_require_triage_and_vet_their_operands() {
    let (world, repo) = issue_world().await;
    let (issue, _) = opened(&world, &world.stranger, &repo, "kelp").await;
    let (assignee, _) = define_label(
        &world,
        &repo,
        "assignee",
        "assignee",
        &["sh.tangled.repo.issue", "sh.tangled.repo.pull"],
        assignee_type(),
        true,
    )
    .await;
    let (wontfix, _) = wontfix(&world, &repo).await;

    let refused = failed(
        create_as(
            &world,
            &world.stranger,
            &repo,
            LABEL_OP,
            None,
            op_body(
                &issue,
                json!([operand(wontfix.as_str(), "null")]),
                json!([]),
            ),
        )
        .await,
        StatusCode::FORBIDDEN,
    );
    message_contains(
        &refused,
        &[
            "labels belong to the repository's owner and collaborators",
            "add you as a collaborator",
        ],
    );

    let wrong_value = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_OP,
            None,
            op_body(
                &issue,
                json!([operand(assignee.as_str(), "squid")]),
                json!([]),
            ),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&wrong_value, &["did-typed label's value is a DID"]);

    let missing_subject = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_OP,
            None,
            op_body(
                &AtUri::new_owned(format!("at://{repo}/{ISSUE}/3lubrptx5zzzz")).unwrap(),
                json!([operand(wontfix.as_str(), "null")]),
                json!([]),
            ),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&missing_subject, &["isn't a record on this knot"]);

    let gone_def = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_OP,
            None,
            op_body(
                &issue,
                json!([operand(&format!("at://{repo}/{LABEL_DEF}/absent"), "null")]),
                json!([]),
            ),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&gone_def, &["doesn't have a label def at"]);

    let first = ok(create_as(
        &world,
        &world.member,
        &repo,
        LABEL_OP,
        None,
        op_body(
            &issue,
            json!([
                operand(assignee.as_str(), "did:plc:abalone"),
                operand(wontfix.as_str(), "null"),
            ]),
            json!([]),
        ),
    )
    .await);
    let op_uri = uri_of(&first);
    assert_eq!(
        op_uri.as_str(),
        format!("at://{repo}/{LABEL_OP}/{}", rkey_of(&op_uri)),
        "the op's record key is the minted TID, like every social record but the def"
    );

    let second = ok(create_as(
        &world,
        &world.member,
        &repo,
        LABEL_OP,
        None,
        op_body(
            &issue,
            json!([operand(assignee.as_str(), "did:plc:conch")]),
            json!([]),
        ),
    )
    .await);
    let third = ok(create_as(
        &world,
        &world.member,
        &repo,
        LABEL_OP,
        None,
        op_body(
            &issue,
            json!([]),
            json!([operand(assignee.as_str(), "did:plc:abalone")]),
        ),
    )
    .await);
    assert_ne!(cid_of(&second), cid_of(&third));

    let labels = labels_on(&world, &repo, &issue);
    assert_eq!(
        labels,
        std::collections::BTreeMap::from([
            (
                format!("at://{repo}/{LABEL_DEF}/assignee"),
                vec!["did:plc:conch".to_owned()]
            ),
            (
                format!("at://{repo}/{LABEL_DEF}/wontfix"),
                vec!["null".to_owned()]
            ),
        ]),
        "multiple accumulates then a delete removes one value, and single keeps one standing value"
    );

    let not_edited = failed(
        put_as(
            &world,
            &world.member,
            &repo,
            LABEL_OP,
            rkey_of(&op_uri),
            json!({ "swapRecord": cid_of(&first) }),
            op_body(
                &issue,
                json!([operand(wontfix.as_str(), "null")]),
                json!([]),
            ),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&not_edited, &["putRecord can't edit"]);

    ok(delete_as(
        &world,
        &world.member,
        &repo,
        LABEL_OP,
        rkey_of(&op_uri),
        json!({ "swapRecord": cid_of(&first) }),
    )
    .await);
    let after_erase = labels_on(&world, &repo, &issue);
    assert_eq!(
        after_erase,
        std::collections::BTreeMap::from([(
            format!("at://{repo}/{LABEL_DEF}/assignee"),
            vec!["did:plc:conch".to_owned()]
        ),]),
        "erasing the first op removes the two applications, and the standing set is what the \
         surviving ops fold to"
    );

    let mut echoed = op_body(
        &issue,
        json!([operand(wontfix.as_str(), "null")]),
        json!([]),
    );
    echoed["x-tngl-editor"] = json!("did:plc:system");
    let response = create_as(&world, &world.member, &repo, LABEL_OP, None, echoed).await;
    assert_eq!(
        response.0,
        StatusCode::OK,
        "the server stamps the editor, and a client echoing the field back is heard and \
         overwritten: {response:?}"
    );
}

#[tokio::test]
async fn remote_def_reads_through_getrecord_and_an_unreadable_def_rejects_the_op() {
    let (world, repo) = issue_world().await;
    let (issue, _) = opened(&world, &world.stranger, &repo, "kelp").await;

    let remote = remote_triage(&world, "triage");

    ok(create_as(
        &world,
        &world.member,
        &repo,
        LABEL_OP,
        None,
        op_body(
            &issue,
            json!([
                operand(&remote, "needs-a-look"),
                operand(&remote, "next-up")
            ]),
            json!([]),
        ),
    )
    .await);
    let reads_after_first = world.record_reads();
    ok(create_as(
        &world,
        &world.member,
        &repo,
        LABEL_OP,
        None,
        op_body(&issue, json!([]), json!([operand(&remote, "needs-a-look")])),
    )
    .await);
    assert!(
        world.record_reads() <= reads_after_first + 1,
        "the def caches the way public keys do, so a second op costs at most one more \
         getRecord"
    );

    let labels = labels_on(&world, &repo, &issue);
    assert_eq!(
        labels,
        std::collections::BTreeMap::from([(remote.clone(), vec!["next-up".to_owned()])])
    );

    let unreadable = format!("at://{}/{LABEL_DEF}/gone", world.stranger.did.as_str());
    let refused = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_OP,
            None,
            op_body(&issue, json!([operand(&unreadable, "null")]), json!([])),
        )
        .await,
        StatusCode::BAD_GATEWAY,
    );
    message_contains(&refused, &["didn't serve", "won't store"]);
    assert_eq!(
        records_in(&world, &repo, LABEL_OP).await.len(),
        2,
        "the refused op doesn't leave a record behind"
    );
}

#[tokio::test]
async fn refused_label_ops_leave_the_defs_unread() {
    let (world, repo) = issue_world().await;
    let (issue, _) = opened(&world, &world.stranger, &repo, "kelp").await;

    let remote = remote_triage(&world, "triage");
    let before = world.record_reads();
    let refused = failed(
        create_as(
            &world,
            &world.stranger,
            &repo,
            LABEL_OP,
            None,
            op_body(&issue, json!([operand(&remote, "needs-a-look")]), json!([])),
        )
        .await,
        StatusCode::FORBIDDEN,
    );
    message_contains(
        &refused,
        &["labels belong to the repository's owner and collaborators"],
    );
    assert_eq!(
        world.record_reads(),
        before,
        "the triage rule rejects the write before any def is read, so a stranger's write \
         costs zero getRecord calls"
    );

    let bogus = AtUri::new_owned(format!("at://{repo}/{ISSUE}/3lubrptx5zzzz")).unwrap();
    let before = world.record_reads();
    let refused = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_OP,
            None,
            op_body(&bogus, json!([operand(&remote, "needs-a-look")]), json!([])),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&refused, &["isn't a record on this knot"]);
    assert_eq!(
        world.record_reads(),
        before,
        "the knot rejects an unknown subject before fetching any def"
    );
}

#[tokio::test]
async fn an_op_citing_an_erased_def_is_refused() {
    let (world, repo) = issue_world().await;
    let (issue, _) = opened(&world, &world.stranger, &repo, "kelp").await;
    let (wontfix, cid) = wontfix(&world, &repo).await;
    ok(delete_as(
        &world,
        &world.member,
        &repo,
        LABEL_DEF,
        "wontfix".to_owned(),
        json!({ "swapRecord": cid }),
    )
    .await);
    let refused = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_OP,
            None,
            op_body(
                &issue,
                json!([operand(wontfix.as_str(), "null")]),
                json!([]),
            ),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&refused, &["was deleted from this repository"]);
    assert_eq!(
        records_in(&world, &repo, LABEL_OP).await,
        Vec::<String>::new(),
        "an op citing a deleted def is rejected without a record"
    );
}

#[tokio::test]
async fn remote_def_with_unknown_fields_still_validates() {
    let (world, repo) = issue_world().await;
    let (issue, _) = opened(&world, &world.stranger, &repo, "kelp").await;

    let triage = format!("at://{}/{LABEL_DEF}/triage", world.stranger.did.as_str());
    let blocker = format!("at://{}/{LABEL_DEF}/blocker", world.stranger.did.as_str());
    world.publish_remote_def(
        "triage",
        json!({
            "name": "triage",
            "scope": ["sh.tangled.repo.issue"],
            "multiple": false,
            "createdAt": "2026-09-01T00:00:00Z",
            "futureField": {"note": "a lexicon revision this knot doesn't know"},
            "valueType": {"type": "string", "format": "any", "anotherFutureField": true}
        }),
    );
    world.publish_remote_def(
        "blocker",
        json!({
            "name": "blocker",
            "scope": ["sh.tangled.repo.issue"],
            "multiple": false,
            "createdAt": "2026-09-01T00:00:00Z",
            "valueType": {"type": "null", "format": "any"}
        }),
    );
    ok(create_as(
        &world,
        &world.member,
        &repo,
        LABEL_OP,
        None,
        op_body(
            &issue,
            json!([operand(&triage, "needs-a-look"), operand(&blocker, "null")]),
            json!([]),
        ),
    )
    .await);
    let labels = labels_on(&world, &repo, &issue);
    assert_eq!(
        labels,
        std::collections::BTreeMap::from([
            (triage, vec!["needs-a-look".to_owned()]),
            (blocker, vec!["null".to_owned()]),
        ]),
        "a PDS def with fields this knot doesn't know still validates the op, the way \
         every atproto consumer tolerates a lexicon revision that the consumer hasn't met"
    );
}

fn labels_on(
    world: &World,
    repo: &RepoDid,
    subject: &AtUri<String>,
) -> std::collections::BTreeMap<String, Vec<String>> {
    match world.state.index.social_labels_of(
        repo,
        &match knot_types::RecordAddress::parse_at_uri(subject) {
            Ok((_, address)) => address,
            Err(_) => panic!("The subject URI parses"),
        },
    ) {
        knot_index::Resolved::Ready(labels) => labels
            .into_iter()
            .map(|(def, values)| {
                (
                    def.to_string(),
                    values
                        .into_iter()
                        .map(|value| value.as_str().to_owned())
                        .collect(),
                )
            })
            .collect(),
        knot_index::Resolved::Warming => panic!("The projection was warmed by the writes"),
    }
}

#[tokio::test]
async fn null_def_with_a_declared_format_is_refused_locally_and_remotely() {
    let (world, repo) = issue_world().await;
    let (issue, _) = opened(&world, &world.stranger, &repo, "kelp").await;

    let refused = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_DEF,
            Some("bent".to_owned()),
            def_body(
                "bent",
                &["sh.tangled.repo.issue"],
                json!({"type": "null", "format": "did"}),
            ),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&refused, &["format"]);

    let remote = format!("at://{}/{LABEL_DEF}/bent", world.stranger.did.as_str());
    world.publish_remote_def(
        "bent",
        json!({
            "name": "bent",
            "scope": ["sh.tangled.repo.issue"],
            "multiple": false,
            "createdAt": "2026-09-01T00:00:00Z",
            "valueType": {"type": "null", "format": "did"}
        }),
    );
    let refused_remote = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_OP,
            None,
            op_body(&issue, json!([operand(&remote, "null")]), json!([])),
        )
        .await,
        StatusCode::BAD_GATEWAY,
    );
    message_contains(&refused_remote, &["doesn't parse"]);
    assert_eq!(
        records_in(&world, &repo, LABEL_OP).await,
        Vec::<String>::new(),
        "the knot doesn't store an op citing a malformed def"
    );
}

#[tokio::test]
async fn erased_def_slug_stays_retired() {
    let (world, repo) = issue_world().await;
    let (_, cid) = wontfix(&world, &repo).await;
    ok(delete_as(
        &world,
        &world.member,
        &repo,
        LABEL_DEF,
        "wontfix".to_owned(),
        json!({ "swapRecord": cid }),
    )
    .await);
    let refused = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_DEF,
            Some("wontfix".to_owned()),
            def_body("wontfix", &["sh.tangled.repo.issue"], null_type()),
        )
        .await,
        StatusCode::CONFLICT,
    );
    message_contains(&refused, &["was erased at", "slug stays retired"]);
    assert_eq!(
        records_in(&world, &repo, LABEL_DEF).await,
        Vec::<String>::new(),
        "the erased def doesn't serve, and the slug stays retired: one record address is \
         one object for life"
    );
}

#[tokio::test]
async fn an_out_of_scope_operand_rejects_the_op() {
    let (world, repo) = issue_world().await;
    let (issue, cid) = opened(&world, &world.stranger, &repo, "kelp").await;
    let comment = ok(create_as(
        &world,
        &world.member,
        &repo,
        COMMENT,
        None,
        comment_record(&issue, &cid, "kelp"),
    )
    .await);
    let (issue_only, _) = wontfix(&world, &repo).await;
    let refused = failed(
        create_as(
            &world,
            &world.member,
            &repo,
            LABEL_OP,
            None,
            op_body(
                &uri_of(&comment),
                json!([operand(issue_only.as_str(), "null")]),
                json!([]),
            ),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    message_contains(&refused, &["outside this def's scope"]);
}

#[tokio::test]
async fn a_def_flip_leaves_each_op_under_the_flag_in_force_at_write_time() {
    let (world, repo) = issue_world().await;
    let (second, _) = opened(&world, &world.stranger, &repo, "urchin").await;
    let text_type = json!({"type": "string", "format": "any"});
    let (reviewer, cid) = define_label(
        &world,
        &repo,
        "reviewer",
        "reviewer",
        &["sh.tangled.repo.issue"],
        text_type.clone(),
        true,
    )
    .await;
    ok(create_as(
        &world,
        &world.member,
        &repo,
        LABEL_OP,
        None,
        op_body(
            &second,
            json!([
                operand(reviewer.as_str(), "conch"),
                operand(reviewer.as_str(), "limpet")
            ]),
            json!([]),
        ),
    )
    .await);
    assert_eq!(
        labels_on(&world, &repo, &second),
        std::collections::BTreeMap::from([(
            reviewer.as_str().to_owned(),
            vec!["conch".to_owned(), "limpet".to_owned()]
        )]),
        "under multiple the two adds accumulate"
    );

    ok(put_as(
        &world,
        &world.member,
        &repo,
        LABEL_DEF,
        "reviewer".to_owned(),
        json!({ "swapRecord": cid }),
        def_body("reviewer", &["sh.tangled.repo.issue"], text_type),
    )
    .await);
    ok(create_as(
        &world,
        &world.member,
        &repo,
        LABEL_OP,
        None,
        op_body(
            &second,
            json!([]),
            json!([operand(reviewer.as_str(), "conch")]),
        ),
    )
    .await);
    assert_eq!(
        labels_on(&world, &repo, &second),
        std::collections::BTreeMap::new(),
        "a single delete written after the flip spells the standing first value and clears \
         limpet too, which was added under the multiple the def doesn't declare anymore"
    );
}

#[tokio::test]
async fn a_def_on_another_repo_reads_from_that_repo_s_store() {
    let (world, repo) = issue_world().await;
    let (issue, _) = opened(&world, &world.stranger, &repo, "kelp").await;
    let other = create_repo_helper(&world, "barnacle").await;
    let (reviewer, _) = define_label(
        &world,
        &other,
        "reviewer",
        "reviewer",
        &["sh.tangled.repo.issue"],
        json!({"type": "string", "format": "any"}),
        false,
    )
    .await;

    let before = world.record_reads();
    ok(create_as(
        &world,
        &world.member,
        &repo,
        LABEL_OP,
        None,
        op_body(
            &issue,
            json!([operand(reviewer.as_str(), "nel")]),
            json!([]),
        ),
    )
    .await);
    assert_eq!(
        world.record_reads(),
        before,
        "a def this knot hosts is read from that repo's store, without a getRecord \
         against the knot's public endpoint"
    );
}

#[tokio::test]
async fn a_stranger_probing_a_taken_slug_hears_ownership_first() {
    let (world, repo) = issue_world().await;
    wontfix(&world, &repo).await;
    let response = create_as(
        &world,
        &world.stranger,
        &repo,
        LABEL_DEF,
        Some("wontfix".to_owned()),
        def_body("wontfix", &["sh.tangled.repo.issue"], null_type()),
    )
    .await;
    assert_eq!(response.0, StatusCode::FORBIDDEN);
    message_contains(
        &response.1,
        &["label defs belong to the repository's owner alone"],
    );
}

mod pulls {
    use super::*;
    use knot_git::{EntryKind, NewCommit, RefUpdate, StagedAction, StagedChange};
    use knot_types::{Oid, RefName, UnixSeconds};

    const PULL: &str = "sh.tangled.repo.pull";
    const PULL_STATUS: &str = "sh.tangled.repo.pull.status";
    const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    const OPEN: &str = "sh.tangled.repo.pull.status.open";
    const CLOSED: &str = "sh.tangled.repo.pull.status.closed";
    const MERGED: &str = "sh.tangled.repo.pull.status.merged";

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

        fn tip(&self) -> Oid {
            self.git().find_ref(&main_ref()).unwrap().unwrap()
        }

        fn set_main(&self, tip: Oid) {
            self.git()
                .update_ref(&RefUpdate::Create {
                    name: main_ref(),
                    new: tip,
                })
                .unwrap();
        }

        fn move_main(&self, old: Oid, new: Oid) {
            self.git()
                .update_ref(&RefUpdate::Update {
                    name: main_ref(),
                    old,
                    new,
                })
                .unwrap();
        }

        fn drop_main(&self, old: Oid) {
            self.git()
                .update_ref(&RefUpdate::Delete {
                    name: main_ref(),
                    old,
                })
                .unwrap();
        }

        fn has(&self, tip: Oid, path: &str) -> bool {
            self.git()
                .entry_at(tip, &knot_types::RepoPath::new(path).unwrap())
                .unwrap()
                .is_some()
        }

        fn commit(&self, parents: &[Oid], staged: &[StagedChange], message: &str) -> Oid {
            let repo = self.git();
            let base_tree = parents
                .last()
                .map(|parent| repo.find_commit(*parent).unwrap().tree)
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

        fn record(&self, title: &str, base: Oid, head: Oid) -> serde_json::Value {
            json!({
                "$type": PULL,
                "target": { "repo": self.repo, "branch": "main" },
                "title": title,
                "rounds": [],
                "versions": [{ "base": base.to_hex(), "head": head.to_hex() }],
                "createdAt": "2026-09-11T00:00:00Z"
            })
        }

        fn with_versions(&self, title: &str, pairs: &[(Oid, Oid)]) -> serde_json::Value {
            let mut record = self.record(title, pairs[0].0, pairs[0].1);
            record["versions"] = json!(
                pairs
                    .iter()
                    .map(|(base, head)| json!({ "base": base.to_hex(), "head": head.to_hex() }))
                    .collect::<Vec<_>>()
            );
            record
        }

        fn stacked(
            &self,
            title: &str,
            base: Oid,
            head: Oid,
            dependency: &AtUri<String>,
        ) -> serde_json::Value {
            let mut record = self.record(title, base, head);
            record["dependentOn"] = json!(dependency);
            record
        }

        async fn open(
            &self,
            actor: &Actor,
            record: serde_json::Value,
        ) -> (StatusCode, serde_json::Value) {
            create_as(self.world, actor, self.repo, PULL, None, record).await
        }

        async fn opened(&self, actor: &Actor, record: serde_json::Value) -> AtUri<String> {
            uri_of(&ok(self.open(actor, record).await))
        }

        async fn refused_open(&self, record: serde_json::Value) -> serde_json::Value {
            failed(
                self.open(&self.world.stranger, record).await,
                StatusCode::BAD_REQUEST,
            )
        }

        async fn status(
            &self,
            actor: &Actor,
            pull: &AtUri<String>,
            status: &str,
        ) -> (StatusCode, serde_json::Value) {
            create_as(
                self.world,
                actor,
                self.repo,
                PULL_STATUS,
                None,
                json!({
                    "$type": PULL_STATUS,
                    "pull": pull,
                    "status": status,
                    "createdAt": "2026-09-11T00:00:00Z"
                }),
            )
            .await
        }

        async fn set_status(&self, actor: &Actor, pull: &AtUri<String>, status: &str) {
            ok(self.status(actor, pull, status).await);
        }

        async fn refused_status(
            &self,
            actor: &Actor,
            pull: &AtUri<String>,
            status: &str,
            want: StatusCode,
        ) -> serde_json::Value {
            failed(self.status(actor, pull, status).await, want)
        }

        async fn merge(&self, actor: &Actor, rkey: &str) -> (StatusCode, serde_json::Value) {
            on_repo(
                self.world,
                crate::social::merge_pull,
                actor,
                "sh.tangled.repo.pull.merge",
                self.repo,
                json!({ "repo": self.repo, "rkey": rkey }),
            )
            .await
        }

        async fn merged(&self, rkey: &str) -> serde_json::Value {
            ok(self.merge(&self.world.member, rkey).await)
        }

        async fn refused_merge(&self, rkey: &str) -> serde_json::Value {
            failed(
                self.merge(&self.world.member, rkey).await,
                StatusCode::CONFLICT,
            )
        }

        async fn refused_put(
            &self,
            rkey: String,
            swap: serde_json::Value,
            record: serde_json::Value,
        ) -> serde_json::Value {
            failed(
                put_as(
                    self.world,
                    &self.world.stranger,
                    self.repo,
                    PULL,
                    rkey,
                    swap,
                    record,
                )
                .await,
                StatusCode::BAD_REQUEST,
            )
        }

        async fn erase(
            &self,
            actor: &Actor,
            collection: &str,
            uri: &AtUri<String>,
        ) -> (StatusCode, serde_json::Value) {
            let cid = self.at(uri).await["cid"].clone();
            delete_as(
                self.world,
                actor,
                self.repo,
                collection,
                rkey_of(uri),
                json!({ "swapRecord": cid }),
            )
            .await
        }

        async fn at(&self, uri: &AtUri<String>) -> serde_json::Value {
            ok(record_at(self.world, self.repo, uri, None).await)
        }

        async fn standing_status(&self) -> String {
            let mut newest = None;
            for uri in records_in(self.world, self.repo, PULL_STATUS).await {
                let at = AtUri::new_owned(uri).unwrap();
                let rkey = at.rkey().unwrap().as_str().to_owned();
                let record = ok(record_at(self.world, self.repo, &at, None).await);
                if newest
                    .as_ref()
                    .is_none_or(|(kept, _): &(String, serde_json::Value)| rkey > *kept)
                {
                    newest = Some((rkey, record));
                }
            }
            newest
                .map(|(_, record)| record["value"]["status"].as_str().unwrap().to_owned())
                .expect("a pull with a status transition has a status record")
        }
    }

    async fn kelp_pull() -> (
        World,
        RepoDid,
        Oid,
        Oid,
        AtUri<String>,
        crate::out::CidString,
    ) {
        let (world, repo) = issue_world().await;
        let pulls = Pulls::on(&world, &repo);
        let base = pulls.commit_with(&[], &[("kelp.txt", "forest")], "base");
        let head = pulls.commit_with(&[base], &[("kelp.txt", "reef")], "head");
        pulls.set_main(base);
        let written = ok(pulls
            .open(&world.stranger, pulls.record("kelp", base, head))
            .await);
        (world, repo, base, head, uri_of(&written), cid_of(&written))
    }

    async fn stacked_pulls() -> (World, RepoDid, Oid, Oid, AtUri<String>, AtUri<String>) {
        let (world, repo) = issue_world().await;
        let pulls = Pulls::on(&world, &repo);
        let base = pulls.commit_with(&[], &[("kelp.txt", "forest")], "base");
        let head = pulls.commit_with(&[base], &[("kelp.txt", "reef")], "head");
        pulls.set_main(base);
        let below = pulls
            .opened(&world.stranger, pulls.record("below", base, head))
            .await;
        let above = pulls
            .opened(&world.stranger, pulls.stacked("above", base, head, &below))
            .await;
        (world, repo, base, head, below, above)
    }

    #[tokio::test]
    async fn opened_pull_writes_keep_refs_for_its_versions() {
        let (world, repo, base, head, uri, _) = kelp_pull().await;
        let pulls = Pulls::on(&world, &repo);
        let record = pulls.at(&uri).await;
        assert_eq!(record["value"]["versions"][0]["base"], base.to_hex());
        assert_eq!(record["value"]["versions"][0]["head"], head.to_hex());
        assert_eq!(
            record["value"]["x-tngl-editor"],
            world.stranger.did.as_str()
        );
        let address = knot_types::RecordAddress::new(
            knot_types::RecordCollection::new(PULL).unwrap(),
            knot_types::RecordRkey::new(rkey_of(&uri)).unwrap(),
        );
        for pinned in [base, head] {
            let keep = crate::git::keep_ref(repo.as_str(), &address, pinned).unwrap();
            assert_eq!(
                pulls.git().find_ref(&keep).unwrap(),
                Some(pinned),
                "an accepted version's commits stay pinned by a keep ref"
            );
        }
    }

    #[tokio::test]
    async fn opening_rejects_ghost_heads_crossed_ranges_missing_branches_and_floods() {
        let (world, repo) = issue_world().await;
        let pulls = Pulls::on(&world, &repo);
        let base = pulls.commit_with(&[], &[("kelp.txt", "forest")], "base");
        pulls.set_main(base);

        let ghost = Oid::from_hex(&"f".repeat(40)).unwrap();
        let refused = pulls.refused_open(pulls.record("kelp", base, ghost)).await;
        message_contains(
            &refused,
            &["head", &ghost.to_hex(), "isn't a commit in this repository"],
        );

        let right = pulls.commit_with(&[], &[("rock.txt", "grey")], "right");
        let refused = pulls
            .refused_open(pulls.record("crossed", base, right))
            .await;
        message_contains(
            &refused,
            &["isn't an ancestor of its head", &right.to_hex()],
        );

        let mut ghost_branch = pulls.record("kelp", base, base);
        ghost_branch["target"]["branch"] = json!("ghost");
        let refused = pulls.refused_open(ghost_branch).await;
        message_contains(&refused, &["opens onto a branch", "ghost isn't one"]);

        let mut flooded = pulls.record("flood", base, base);
        flooded["versions"] = json!(
            (0..=knot_record::pull::MAX_VERSIONS)
                .map(|at| json!({ "base": base.to_hex(), "head": format!("{:040}", at) }))
                .collect::<Vec<_>>()
        );
        let refused = pulls.refused_open(flooded).await;
        message_contains(
            &refused,
            &[
                &format!("stops at {} versions", knot_record::pull::MAX_VERSIONS),
                "sends 257",
            ],
        );
    }

    #[tokio::test]
    async fn versions_append_only_and_a_repeated_put_doesnt_append() {
        let (world, repo, base, head, uri, cid) = kelp_pull().await;
        let pulls = Pulls::on(&world, &repo);
        let again = pulls.commit_with(&[head], &[("kelp.txt", "atoll")], "again");
        let appended = ok(put_as(
            &world,
            &world.stranger,
            &repo,
            PULL,
            rkey_of(&uri),
            json!({ "swapRecord": cid }),
            pulls.with_versions("kelp", &[(base, head), (base, again)]),
        )
        .await);
        assert_eq!(
            pulls.at(&uri).await["value"]["versions"]
                .as_array()
                .unwrap()
                .len(),
            2,
            "{appended}"
        );

        let rewritten = pulls
            .refused_put(
                rkey_of(&uri),
                json!({ "swapRecord": cid_of(&appended) }),
                pulls.record("kelp", again, again),
            )
            .await;
        message_contains(&rewritten, &["only append"]);

        let repeated = pulls
            .refused_put(
                rkey_of(&uri),
                json!({ "swapRecord": cid_of(&appended) }),
                pulls.with_versions("kelp", &[(base, head), (base, again), (base, again)]),
            )
            .await;
        message_contains(
            &repeated,
            &["repeats a version", "a resubmission has a new head"],
        );

        ok(put_as(
            &world,
            &world.stranger,
            &repo,
            PULL,
            rkey_of(&uri),
            json!({ "swapRecord": cid_of(&appended) }),
            pulls.with_versions("kelp", &[(base, head), (base, again)]),
        )
        .await);
        assert_eq!(
            pulls.at(&uri).await["value"]["versions"]
                .as_array()
                .unwrap()
                .len(),
            2,
            "an idempotent re-put doesn't append a version"
        );
    }

    #[tokio::test]
    async fn a_pull_allows_one_dependent_until_it_goes() {
        let (world, repo, base, head, below, above) = stacked_pulls().await;
        let pulls = Pulls::on(&world, &repo);
        let dag = pulls
            .refused_open(pulls.stacked("third", base, head, &below))
            .await;
        message_contains(
            &dag,
            &["another pull already depends on", "only one dependent"],
        );
        ok(pulls.erase(&world.stranger, PULL, &above).await);
        ok(pulls
            .open(
                &world.stranger,
                pulls.stacked("restacked", base, head, &below),
            )
            .await);
    }

    #[tokio::test]
    async fn status_writes_mirror_issue_states_and_a_closed_pull_isnt_merged() {
        let (world, repo, base, _, uri, _) = kelp_pull().await;
        let pulls = Pulls::on(&world, &repo);
        let refused = pulls
            .refused_status(&world.stranger, &uri, MERGED, StatusCode::BAD_REQUEST)
            .await;
        message_contains(&refused, &["comes from the merge endpoint"]);

        pulls.set_status(&world.stranger, &uri, CLOSED).await;
        let repeat = pulls
            .refused_status(&world.stranger, &uri, CLOSED, StatusCode::CONFLICT)
            .await;
        message_contains(&repeat, &["already"]);

        let meddler = pulls
            .refused_status(&world.passerby, &uri, OPEN, StatusCode::FORBIDDEN)
            .await;
        message_contains(&meddler, &["author or a maintainer"]);

        let shut = pulls.refused_merge(&rkey_of(&uri)).await;
        message_contains(&shut, &["is closed, and a closed pull isn't merged"]);
        assert_eq!(pulls.tip(), base);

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
        let shut_out = pulls
            .refused_status(&world.stranger, &uri, OPEN, StatusCode::FORBIDDEN)
            .await;
        message_contains(
            &shut_out,
            &["may not open", "contribution policy is collaborators"],
        );
    }

    #[tokio::test]
    async fn merged_pull_rejects_further_merges_and_transitions() {
        let (world, repo, _base, head, uri, _) = kelp_pull().await;
        let pulls = Pulls::on(&world, &repo);
        let merged = pulls.merged(&rkey_of(&uri)).await;
        assert_eq!(merged["tip"], head.to_hex());
        assert_eq!(pulls.tip(), head);
        assert_eq!(pulls.standing_status().await, MERGED);

        for token in [OPEN, CLOSED] {
            let refused = pulls
                .refused_status(&world.stranger, &uri, token, StatusCode::CONFLICT)
                .await;
            message_contains(
                &refused,
                &["is merged, and a merged pull doesn't transition"],
            );
        }
        let again = pulls.refused_merge(&rkey_of(&uri)).await;
        message_contains(&again, &["already merged"]);

        pulls.drop_main(head);
        let again = pulls.refused_merge(&rkey_of(&uri)).await;
        message_contains(&again, &["already merged"]);
    }

    #[tokio::test]
    async fn diverged_pull_replays_and_conflicts_show_the_file() {
        let (world, repo) = issue_world().await;
        let pulls = Pulls::on(&world, &repo);
        let base = pulls.commit_with(&[], &[("kelp.txt", "forest"), ("rock.txt", "grey")], "base");
        let side = pulls.commit_with(&[base], &[("kelp.txt", "tide")], "side");
        pulls.set_main(side);
        let touching = pulls.commit_with(&[base], &[("kelp.txt", "reef")], "touch");
        let clean = pulls.commit_with(&[base], &[("sand.txt", "warm")], "clean");

        let clash = pulls
            .opened(&world.stranger, pulls.record("clash", base, touching))
            .await;
        let refused = pulls.refused_merge(&rkey_of(&clash)).await;
        message_contains(&refused, &["Merge failed due to conflicts", "kelp.txt"]);

        let neat = pulls
            .opened(&world.stranger, pulls.record("neat", base, clean))
            .await;
        let merged = pulls.merged(&rkey_of(&neat)).await;
        let tip = pulls.tip();
        assert_ne!(tip, clean, "a replayed merge writes new commits");
        assert_ne!(merged["tip"], serde_json::json!(""));
        assert!(pulls.has(tip, "sand.txt"));
        assert!(pulls.has(tip, "rock.txt"));
    }

    #[tokio::test]
    async fn a_stack_merges_bottom_first_and_rejects_a_closed_dependency() {
        let (world, repo) = issue_world().await;
        let pulls = Pulls::on(&world, &repo);
        let base = pulls.commit_with(&[], &[("kelp.txt", "forest")], "base");
        let middle = pulls.commit_with(&[base], &[("kelp.txt", "reef")], "middle");
        let top = pulls.commit_with(&[middle], &[("kelp.txt", "atoll")], "top");
        pulls.set_main(base);
        let below = pulls
            .opened(&world.stranger, pulls.record("below", base, middle))
            .await;
        let above = pulls
            .opened(&world.stranger, pulls.stacked("above", middle, top, &below))
            .await;

        let merged = pulls.merged(&rkey_of(&above)).await;
        assert_eq!(pulls.tip(), top);
        assert_eq!(
            merged["merged"].as_array().unwrap().len(),
            2,
            "the dependency merges first, in the same call"
        );
        assert_eq!(pulls.standing_status().await, MERGED);

        let fresh_base = pulls.commit_with(&[top], &[("new.txt", "y")], "fresh");
        let fresh_head = pulls.commit_with(&[fresh_base], &[("new.txt", "z")], "fh");
        let shut = pulls
            .opened(
                &world.stranger,
                pulls.record("shut", fresh_base, fresh_head),
            )
            .await;
        pulls.set_status(&world.stranger, &shut, CLOSED).await;
        let late = pulls
            .opened(
                &world.stranger,
                pulls.stacked("late", fresh_base, fresh_head, &shut),
            )
            .await;
        let refused = pulls.refused_merge(&rkey_of(&late)).await;
        message_contains(&refused, &["closed", "dependency"]);
    }

    #[tokio::test]
    async fn boot_mends_a_rolled_back_move_and_leaves_an_advanced_branch_alone() {
        let (world, repo, base, head, uri, _) = kelp_pull().await;
        let pulls = Pulls::on(&world, &repo);
        pulls.merged(&rkey_of(&uri)).await;
        assert_eq!(pulls.tip(), head);

        pulls.move_main(head, base);
        let finished = crate::social::seal_pending_merges(&world.state).await;
        assert_eq!(
            finished, 1,
            "the boot pass finishes the branch move the merged status recorded"
        );
        assert_eq!(pulls.tip(), head);

        let onward = pulls.commit_with(&[head], &[("kelp.txt", "atoll")], "onward");
        pulls.move_main(head, onward);
        let mended = crate::social::seal_pending_merges(&world.state).await;
        assert_eq!(
            mended, 0,
            "a branch the merge already moved past isn't mended"
        );
        assert_eq!(pulls.tip(), onward);
    }

    #[tokio::test]
    async fn pull_comments_require_a_round_index() {
        let (world, repo, _, _, uri, cid) = kelp_pull().await;
        let with_round =
            |subject: &AtUri<String>, cid: &crate::out::CidString, text: &str, round: u32| {
                let mut record = comment_record(subject, cid, text);
                record["pullRoundIdx"] = json!(round);
                record
            };
        let bare = failed(
            create_as(
                &world,
                &world.stranger,
                &repo,
                COMMENT,
                None,
                comment_record(&uri, &cid, "which round?"),
            )
            .await,
            StatusCode::BAD_REQUEST,
        );
        message_contains(&bare, &["pullRoundIdx is required"]);

        let past = failed(
            create_as(
                &world,
                &world.stranger,
                &repo,
                COMMENT,
                None,
                with_round(&uri, &cid, "later", 1),
            )
            .await,
            StatusCode::BAD_REQUEST,
        );
        message_contains(
            &past,
            &["1 submission rounds", "pullRoundIdx 1 is past them"],
        );

        let spoken = ok(create_as(
            &world,
            &world.stranger,
            &repo,
            COMMENT,
            None,
            with_round(&uri, &cid, "this one", 0),
        )
        .await);
        let comment = ok(record_at(&world, &repo, &uri_of(&spoken), None).await);
        assert_eq!(comment["value"]["pullRoundIdx"], serde_json::json!(0));

        let (issue_uri, issue_cid) = opened(&world, &world.stranger, &repo, "an issue").await;
        let stray = failed(
            create_as(
                &world,
                &world.stranger,
                &repo,
                COMMENT,
                None,
                with_round(&issue_uri, &issue_cid, "stray", 0),
            )
            .await,
            StatusCode::BAD_REQUEST,
        );
        message_contains(&stray, &["this subject is an issue"]);
    }

    #[tokio::test]
    async fn the_pulls_author_cant_merge_it() {
        let (world, repo, _, _, uri, _) = kelp_pull().await;
        let pulls = Pulls::on(&world, &repo);
        let rkey = rkey_of(&uri);
        for outsider in [&world.stranger, &world.passerby] {
            let refused = failed(pulls.merge(outsider, &rkey).await, StatusCode::FORBIDDEN);
            message_contains(&refused, &["merging belongs to"]);
        }
    }

    #[tokio::test]
    async fn the_replay_stages_a_renamed_file_at_its_new_path() {
        let (world, repo) = issue_world().await;
        let pulls = Pulls::on(&world, &repo);
        let base = pulls.commit_with(&[], &[("kelp.txt", "forest"), ("rock.txt", "grey")], "base");
        let side = pulls.commit_with(&[base], &[("rock.txt", "warm")], "side");
        pulls.set_main(side);
        let moved = pulls.commit(
            &[base],
            &[
                StagedChange {
                    path: knot_types::RepoPath::new("kelp.txt").unwrap(),
                    action: StagedAction::Remove,
                },
                StagedChange {
                    path: knot_types::RepoPath::new("reef.txt").unwrap(),
                    action: StagedAction::Put {
                        content: b"atoll".to_vec(),
                        kind: EntryKind::Blob,
                    },
                },
            ],
            "rename kelp",
        );
        let uri = pulls
            .opened(&world.stranger, pulls.record("kelp", base, moved))
            .await;
        pulls.merged(&rkey_of(&uri)).await;

        let git = pulls.git();
        let tip = pulls.tip();
        let expected = git
            .entry_at(moved, &knot_types::RepoPath::new("reef.txt").unwrap())
            .unwrap()
            .expect("the renamed file exists at its new path in the pull's own commit");
        assert_eq!(
            git.entry_at(tip, &knot_types::RepoPath::new("reef.txt").unwrap())
                .unwrap()
                .expect("the renamed file is at its new path after the merge")
                .oid,
            expected.oid,
            "the renamed file keeps its own content"
        );
        assert!(
            !pulls.has(tip, "kelp.txt"),
            "the renamed-away path doesn't survive the merge"
        );
        assert!(
            pulls.has(tip, "rock.txt"),
            "the target branch's own change stays"
        );
    }

    #[tokio::test]
    async fn pull_status_records_reject_edits_and_erasure() {
        let (world, repo, _, _, uri, _) = kelp_pull().await;
        let pulls = Pulls::on(&world, &repo);
        pulls.set_status(&world.stranger, &uri, CLOSED).await;

        let standing = records_in(&world, &repo, PULL_STATUS)
            .await
            .into_iter()
            .next()
            .expect("the closed transition has a record");
        let at = AtUri::new_owned(standing).unwrap();
        let record = pulls.at(&at).await;
        let edited = failed(
            put_as(
                &world,
                &world.stranger,
                &repo,
                PULL_STATUS,
                rkey_of(&at),
                json!({ "swapRecord": record["cid"].clone() }),
                json!({
                    "$type": PULL_STATUS,
                    "pull": uri,
                    "status": OPEN,
                    "createdAt": "2026-09-11T00:00:00Z"
                }),
            )
            .await,
            StatusCode::BAD_REQUEST,
        );
        message_contains(&edited, &["can't edit a pull status"]);
        let erased = failed(
            pulls.erase(&world.stranger, PULL_STATUS, &at).await,
            StatusCode::BAD_REQUEST,
        );
        message_contains(&erased, &["won't erase a pull status"]);
        assert_eq!(
            pulls.standing_status().await,
            CLOSED,
            "the rejected edit and erase left the standing transition alone"
        );
    }

    #[tokio::test]
    async fn erasing_the_bottom_of_a_stack_is_rejected_until_the_top_goes() {
        let (world, repo, _, _, below, above) = stacked_pulls().await;
        let pulls = Pulls::on(&world, &repo);
        let stranded = failed(
            pulls.erase(&world.stranger, PULL, &below).await,
            StatusCode::BAD_REQUEST,
        );
        message_contains(
            &stranded,
            &["has a pull depending on it", "erase the dependent first"],
        );
        ok(pulls.erase(&world.stranger, PULL, &above).await);
        ok(pulls.erase(&world.stranger, PULL, &below).await);
    }

    #[tokio::test]
    async fn a_merge_commit_replays_after_its_parents() {
        let (world, repo) = issue_world().await;
        let pulls = Pulls::on(&world, &repo);
        let base = pulls.commit_with(&[], &[("kelp.txt", "forest"), ("rock.txt", "grey")], "base");
        let left = pulls.commit_with(&[base], &[("a.txt", "left")], "left");
        let right = pulls.commit_with(&[base], &[("b.txt", "right")], "right");
        let joined = pulls.commit_with(
            &[left, right],
            &[("a.txt", "left"), ("b.txt", "right")],
            "join the sides",
        );
        let side = pulls.commit_with(&[base], &[("rock.txt", "warm")], "side");
        pulls.set_main(side);
        let uri = pulls
            .opened(&world.stranger, pulls.record("join", base, joined))
            .await;
        pulls.merged(&rkey_of(&uri)).await;
        let tip = pulls.tip();
        assert_ne!(tip, joined, "a replayed merge writes new commits");
        assert!(pulls.has(tip, "a.txt"));
        assert!(pulls.has(tip, "b.txt"));
        assert!(
            pulls.has(tip, "rock.txt"),
            "the target branch's own change stays"
        );
    }

    #[tokio::test]
    async fn a_merge_into_a_deleted_branch_identifies_the_branch() {
        let (world, repo, base, _head, uri, _) = kelp_pull().await;
        let pulls = Pulls::on(&world, &repo);
        pulls.drop_main(base);
        let refused = pulls.refused_merge(&rkey_of(&uri)).await;
        message_contains(
            &refused,
            &["target branch refs/heads/main was deleted before the merge began"],
        );
    }
}
