use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use bobbin_runtime::{OsEntropy, ReqwestHttp, SystemClock};
use jacquard_common::deps::fluent_uri::Uri as BaseUri;
use jacquard_common::service_auth::{PublicKey, parse_jwt, verify_signature};
use jacquard_identity::JacquardResolver;
use jacquard_identity::resolver::PlcSource;
use knotmirror_db::test_support::test_db;
use knotmirror_db::{GitRefs, RefsUpsert};
use knotmirror_types::{NotifyClient, REGISTER_NOTIFY};
use serde_json::{Value, json};

use super::*;

mod budget;
mod deputy;
mod discovery;
mod languages;
mod model;
mod recovery;

const GET_RECORD_LXM: &str = "com.atproto.repo.getRecord";

fn plc(name: &str) -> String {
    format!("did:plc:{name:x<24}")
}

fn did(name: &str) -> Did {
    Did::new_owned(plc(name)).unwrap()
}

async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });
    url
}

fn signer(name: &str, seed: u8) -> (String, ServiceSigner) {
    let did = plc(name);
    let mut key = vec![0x81, 0x26];
    key.extend_from_slice(&[seed; 32]);
    let encoded = format!("z{}", bs58::encode(key).into_string());
    let signer =
        ServiceSigner::new(Did::new_owned(did.as_str()).unwrap(), &encoded, &OsEntropy).unwrap();
    (did, signer)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn source_repo(root: &Path, name: &str) -> (PathBuf, String) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    let tip = commit(&dir);
    (dir, tip)
}

fn commit(dir: &Path) -> String {
    git(dir, &["commit", "-q", "--allow-empty", "-m", "work"]);
    git(dir, &["rev-parse", "HEAD"])
}

type Claims = (String, String, String);

#[derive(Clone, Debug)]
struct Heard {
    path: String,
    /// `None` also covers a bad signature or a missing `lxm`, not just no header
    claims: Option<Claims>,
}

struct Leased {
    git_dir: PathBuf,
    expires_at: Option<String>,
    listed: bool,
    allows_fetch: bool,
}

struct KnotState {
    did: String,
    document: Mutex<Value>,
    did_reads: AtomicUsize,
    did_outage: Outage,
    descriptions: AtomicUsize,
    described_as: Mutex<Option<String>>,
    mirror_did: String,
    mirror_key: PublicKey,
    repos: Mutex<HashMap<String, Leased>>,
    heard: Mutex<Vec<Heard>>,
    gate: tokio::sync::watch::Sender<bool>,
    /// each fetch that hits a closed gate uses one up, then the rest wait
    passing: AtomicUsize,
    fetches: tokio::sync::watch::Sender<usize>,
    list_gate: tokio::sync::watch::Sender<bool>,
    listings: tokio::sync::watch::Sender<usize>,
    listing_outage: Outage,
    registration: tokio::sync::watch::Sender<Option<Value>>,
    register_reply_outage: Outage,
    /// pack requests fail only once the fetch gate lets them through
    fails_packs: AtomicBool,
    /// every listSpaces page returns a cursor and the listing never ends
    endless: AtomicBool,
    extra_spaces: AtomicUsize,
    padding: AtomicUsize,
}

#[derive(Clone)]
struct TestKnot {
    url: String,
    state: Arc<KnotState>,
}

impl KnotState {
    fn claims(&self, token: &str) -> Option<Claims> {
        let jwt = parse_jwt(token).ok()?;
        verify_signature(&jwt, &self.mirror_key).ok()?;
        let claims = jwt.claims();
        Some((
            claims.iss.as_str().to_owned(),
            claims.aud.as_str().to_owned(),
            claims.lxm.as_ref()?.as_str().to_owned(),
        ))
    }

    fn bearer(&self, headers: &HeaderMap, path: &str) -> Option<Claims> {
        let claims = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .and_then(|token| self.claims(token));
        self.heard.lock().unwrap().push(Heard {
            path: path.to_owned(),
            claims: claims.clone(),
        });
        claims
    }

    fn basic(&self, headers: &HeaderMap, path: &str) -> Option<Claims> {
        let claims = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Basic "))
            .and_then(|value| base64::engine::general_purpose::STANDARD.decode(value).ok())
            .and_then(|value| String::from_utf8(value).ok())
            .and_then(|value| value.split_once(':').map(|(_, token)| token.to_owned()))
            .and_then(|token| self.claims(&token));
        self.heard.lock().unwrap().push(Heard {
            path: path.to_owned(),
            claims: claims.clone(),
        });
        claims
    }

    fn git_repo(&self, did: &str, headers: &HeaderMap, path: &str) -> Option<PathBuf> {
        let claims = self.basic(headers, path)?;
        let wanted = (self.mirror_did.clone(), did.to_owned(), FETCH.to_owned());
        let repos = self.repos.lock().unwrap();
        let repo = repos.get(did)?;
        (claims == wanted && repo.allows_fetch).then(|| repo.git_dir.clone())
    }
}

fn run_git(dir: &Path, args: &[&str], protocol: Option<String>, input: Bytes) -> Vec<u8> {
    let mut command = Command::new("git");
    command
        .args(args)
        .arg(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(protocol) = protocol {
        command.env("GIT_PROTOCOL", protocol);
    }
    let mut child = command.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        use std::io::Write as _;
        let _ = stdin.write_all(&input);
    });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    out.stdout
}

fn protocol(headers: &HeaderMap) -> Option<String> {
    headers
        .get("git-protocol")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "not found").into_response()
}

async fn info_refs(
    State(knot): State<Arc<KnotState>>,
    UrlPath(did): UrlPath<String>,
    headers: HeaderMap,
) -> Response {
    let Some(dir) = knot.git_repo(&did, &headers, "info/refs") else {
        return not_found();
    };
    let out = tokio::task::spawn_blocking(move || {
        run_git(
            &dir.join(".git"),
            &["upload-pack", "--stateless-rpc", "--advertise-refs"],
            protocol(&headers),
            Bytes::new(),
        )
    })
    .await
    .unwrap();
    (
        [(
            header::CONTENT_TYPE,
            "application/x-git-upload-pack-advertisement",
        )],
        out,
    )
        .into_response()
}

async fn upload_pack(
    State(knot): State<Arc<KnotState>>,
    UrlPath(did): UrlPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(dir) = knot.git_repo(&did, &headers, "git-upload-pack") else {
        return not_found();
    };
    knot.fetches.send_modify(|count| *count += 1);
    let closed = !*knot.gate.borrow();
    let waits = closed
        && knot
            .passing
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_err();
    if waits {
        let _ = knot.gate.subscribe().wait_for(|open| *open).await;
    }
    let wants_pack = body.windows(13).any(|window| window == b"command=fetch");
    if wants_pack && knot.fails_packs.load(Ordering::SeqCst) {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let out = tokio::task::spawn_blocking(move || {
        run_git(
            &dir.join(".git"),
            &["upload-pack", "--stateless-rpc"],
            protocol(&headers),
            body,
        )
    })
    .await
    .unwrap();
    (
        [(header::CONTENT_TYPE, "application/x-git-upload-pack-result")],
        out,
    )
        .into_response()
}

async fn describe_knot(State(knot): State<Arc<KnotState>>) -> axum::Json<Value> {
    knot.descriptions.fetch_add(1, Ordering::SeqCst);
    let did = knot.described_as.lock().unwrap().clone();
    axum::Json(json!({ "did": did.as_ref().unwrap_or(&knot.did) }))
}

async fn register_notify(
    State(knot): State<Arc<KnotState>>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    let wanted = (
        knot.mirror_did.clone(),
        knot.did.clone(),
        REGISTER_NOTIFY.to_owned(),
    );
    if knot.bearer(&headers, "registerNotify") != Some(wanted) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let created = knot.registration.send_if_modified(|registration| {
        if registration.as_ref() == Some(&body) {
            return false;
        }
        *registration = Some(body);
        true
    });
    let reply = if knot.register_reply_outage.respond_down() {
        json!({})
    } else {
        json!({ "created": created })
    };
    axum::Json(reply).into_response()
}

async fn list_spaces(State(knot): State<Arc<KnotState>>, headers: HeaderMap) -> Response {
    let wanted = (
        knot.mirror_did.clone(),
        knot.did.clone(),
        LIST_SPACES.to_owned(),
    );
    if knot.bearer(&headers, "listSpaces") != Some(wanted) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if knot.listing_outage.respond_down() {
        let _ = knot.list_gate.subscribe().wait_for(|open| *open).await;
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            [(axum::http::header::RETRY_AFTER, "60")],
            axum::Json(json!({ "error": "ProjectionWarming" })),
        )
            .into_response();
    }
    let mut spaces: Vec<_> = knot
        .repos
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, repo)| repo.listed)
        .map(|(did, repo)| match &repo.expires_at {
            Some(at) => json!({ "uri": did, "expiresAt": at }),
            None => json!({ "uri": did }),
        })
        .collect();
    spaces.sort_by_key(|space| space["uri"].as_str().unwrap().to_owned());
    spaces.extend((0..knot.extra_spaces.load(Ordering::SeqCst)).map(
        |n| json!({ "uri": format!("did:plc:pad{n:021}"), "expiresAt": "2999-01-01T00:00:00Z" }),
    ));
    knot.listings.send_modify(|count| *count += 1);
    let _ = knot.list_gate.subscribe().wait_for(|open| *open).await;
    let mut page = json!({ "spaces": spaces });
    if knot.endless.load(Ordering::SeqCst) {
        page["cursor"] = json!("more");
    }
    let padding = knot.padding.load(Ordering::SeqCst);
    if padding > 0 {
        page["padding"] = json!("a".repeat(padding));
    }
    axum::Json(page).into_response()
}

async fn get_record(
    State(knot): State<Arc<KnotState>>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let repo = query.get("repo").cloned().unwrap_or_default();
    let wanted = (
        knot.mirror_did.clone(),
        repo.clone(),
        GET_RECORD_LXM.to_owned(),
    );
    if knot.bearer(&headers, "getRecord") != Some(wanted)
        || !knot
            .repos
            .lock()
            .unwrap()
            .get(&repo)
            .is_some_and(|r| r.listed)
    {
        return not_found();
    }
    axum::Json(json!({ "value": { "defaultBranch": "main" } })).into_response()
}

impl TestKnot {
    async fn start(mirror_did: &str, mirror: &ServiceSigner) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{addr}");
        let did = format!("did:web:{}%3A{}", addr.ip(), addr.port());
        let document = mirror.did_document();
        let multikey = document["verificationMethod"][0]["publicKeyMultibase"]
            .as_str()
            .unwrap();
        let bytes = bs58::decode(multikey.strip_prefix('z').unwrap())
            .into_vec()
            .unwrap();
        let mirror_key =
            PublicKey::from_k256_bytes(bytes.strip_prefix(&[0xe7, 0x01]).unwrap()).unwrap();
        let state = Arc::new(KnotState {
            document: Mutex::new(json!({
                "id": did,
                "service": [{ "id": "#tangled_knot", "type": "TangledKnot", "serviceEndpoint": url }],
            })),
            did_reads: AtomicUsize::new(0),
            did_outage: Outage::default(),
            descriptions: AtomicUsize::new(0),
            described_as: Mutex::default(),
            did,
            mirror_did: mirror_did.to_owned(),
            mirror_key,
            repos: Mutex::default(),
            heard: Mutex::default(),
            gate: tokio::sync::watch::channel(true).0,
            passing: AtomicUsize::new(0),
            fetches: tokio::sync::watch::channel(0).0,
            list_gate: tokio::sync::watch::channel(true).0,
            listings: tokio::sync::watch::channel(0).0,
            listing_outage: Outage::default(),
            registration: tokio::sync::watch::channel(None).0,
            register_reply_outage: Outage::default(),
            fails_packs: AtomicBool::new(false),
            endless: AtomicBool::new(false),
            extra_spaces: AtomicUsize::new(0),
            padding: AtomicUsize::new(0),
        });
        let router = Router::new()
            .route(
                "/.well-known/did.json",
                get(|State(knot): State<Arc<KnotState>>| async move {
                    knot.did_reads.fetch_add(1, Ordering::SeqCst);
                    if knot.did_outage.respond_down() {
                        return StatusCode::SERVICE_UNAVAILABLE.into_response();
                    }
                    axum::Json(knot.document.lock().unwrap().clone()).into_response()
                }),
            )
            .route("/xrpc/org.tangled.knot.describeKnot", get(describe_knot))
            .route(&format!("/xrpc/{REGISTER_NOTIFY}"), post(register_notify))
            .route("/xrpc/org.tangled.space.listSpaces", get(list_spaces))
            .route("/xrpc/com.atproto.repo.getRecord", get(get_record))
            .route("/{did}/info/refs", get(info_refs))
            .route("/{did}/git-upload-pack", post(upload_pack))
            .with_state(state.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self { url, state }
    }

    fn lease(&self, did: &str, git_dir: &Path, expires_at: Option<&str>) {
        self.state.repos.lock().unwrap().insert(
            did.to_owned(),
            Leased {
                git_dir: git_dir.to_owned(),
                expires_at: expires_at.map(str::to_owned),
                listed: true,
                allows_fetch: true,
            },
        );
    }

    fn edit(&self, did: &str, change: impl FnOnce(&mut Leased)) {
        change(self.state.repos.lock().unwrap().get_mut(did).unwrap());
    }

    fn unlease(&self, did: &str) {
        self.state.repos.lock().unwrap().remove(did);
    }

    fn heard(&self) -> Vec<Heard> {
        std::mem::take(&mut *self.state.heard.lock().unwrap())
    }

    fn fetches(&self) -> usize {
        *self.state.fetches.borrow()
    }

    async fn fetch_after(&self, seen: usize) {
        let mut fetches = self.state.fetches.subscribe();
        tokio::time::timeout(
            std::time::Duration::from_secs(20),
            fetches.wait_for(|count| *count > seen),
        )
        .await
        .expect("the knot saw no fetch")
        .unwrap();
    }

    fn hold_fetches(&self) {
        self.hold_fetches_after(0);
    }

    fn hold_fetches_after(&self, passing: usize) {
        self.state.passing.store(passing, Ordering::SeqCst);
        self.state.gate.send_replace(false);
    }

    fn hold_listings(&self) {
        self.state.list_gate.send_replace(false);
    }

    fn release_listings(&self) {
        self.state.list_gate.send_replace(true);
    }

    fn listings(&self) -> usize {
        *self.state.listings.borrow()
    }

    async fn listing_after(&self, seen: usize) {
        let mut listings = self.state.listings.subscribe();
        tokio::time::timeout(
            std::time::Duration::from_secs(20),
            listings.wait_for(|count| *count > seen),
        )
        .await
        .expect("the knot saw no listing")
        .unwrap();
    }

    fn fail_packs(&self) {
        self.state.fails_packs.store(true, Ordering::SeqCst);
    }

    fn release_fetches(&self) {
        self.state.gate.send_replace(true);
    }

    fn host(&self) -> String {
        self.url.strip_prefix("http://").unwrap().to_owned()
    }
}

#[derive(Default)]
struct Outage {
    down: AtomicBool,
    failures: AtomicUsize,
}

impl Outage {
    fn set(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
    }

    fn failures(&self) -> usize {
        self.failures.load(Ordering::SeqCst)
    }

    fn respond_down(&self) -> bool {
        let down = self.down.load(Ordering::SeqCst);
        if down {
            self.failures.fetch_add(1, Ordering::SeqCst);
        }
        down
    }
}

struct World {
    worker: PrivateWorker,
    db: Db,
    knot: TestKnot,
    other_knot: TestKnot,
    hosts: Arc<Mutex<Vec<String>>>,
    host_statuses: Arc<Mutex<HashMap<String, &'static str>>>,
    host_outage: Arc<Outage>,
    plc_outage: Arc<Outage>,
    layout: PrivateLayout,
    mirror: String,
    sources: tempfile::TempDir,
    notices: mpsc::Sender<PrivateNotice>,
    docs: Arc<Mutex<HashMap<String, Value>>>,
    rig: Rig,
    _dirs: tempfile::TempDir,
}

/// the parts a worker is built from, which lets a test boot another over the same db and disk
struct Rig {
    db: Db,
    clock: Arc<dyn Clock>,
    http: reqwest::Client,
    hydrant: Url,
    directory: Arc<Directory>,
    policy: KnotPolicy,
    signer: Arc<ServiceSigner>,
    upstream: Option<Arc<NotifyUpstream>>,
    host_hints: Arc<HostHints>,
}

impl Rig {
    fn worker(&self, layout: PrivateLayout) -> (PrivateWorker, mpsc::Sender<PrivateNotice>) {
        let (notices, inbox) = mpsc::channel(16);
        let worker = PrivateWorker::new(
            PrivateRuntime {
                db: self.db.clone(),
                clock: self.clock.clone(),
                cancel: CancellationToken::new(),
                http: self.http.clone(),
                probe: self.http.clone(),
                host_hints: self.host_hints.clone(),
                ops: self.http.clone(),
                hydrant: self.hydrant.clone(),
                directory: self.directory.clone(),
                layout,
                knot_policy: self.policy,
                knot_scheme: "http",
                signer: self.signer.clone(),
                notify: self.upstream.clone(),
                notices: inbox,
                index_notify: Arc::default(),
            },
            SyncConfig::default(),
        );
        (worker, notices)
    }
}

fn knot_doc(name: &str, home: &TestKnot) -> Value {
    json!({
        "@context": ["https://www.w3.org/ns/did/v1"],
        "id": plc(name),
        "service": [{
            "id": "#tangled_knot",
            "type": "TangledKnot",
            "serviceEndpoint": home.url,
        }],
    })
}

#[tokio::test]
async fn a_knot_whose_doc_declares_http_is_refused_when_https_is_required() {
    let (mirror, mirror_signer) = signer("mirror", 1);
    let knot = TestKnot::start(&mirror, &mirror_signer).await;
    let host = KnotHost::parse(&knot.url).unwrap();
    let http = reqwest::Client::new();
    let strict = KnotPolicy {
        allow_private: true,
        require_https: true,
    };
    assert!(KnotAdvertisement::read(&http, strict, &host).await.is_err());

    let permissive = KnotPolicy {
        require_https: false,
        ..strict
    };
    let knot = KnotAdvertisement::read(&http, permissive, &host)
        .await
        .unwrap()
        .vouch(&http)
        .await
        .unwrap();
    assert_eq!(knot.host(), &host);
}

async fn world() -> Option<World> {
    world_at(Arc::new(SystemClock::new())).await
}

async fn world_at(clock: Arc<dyn Clock>) -> Option<World> {
    world_at_with_notify(clock, None).await
}

async fn world_at_with_notify(
    clock: Arc<dyn Clock>,
    notify: Option<Arc<NotifyClient>>,
) -> Option<World> {
    let db = test_db().await?;
    let (mirror, signer) = signer("mirror", 1);
    let knot = TestKnot::start(&mirror, &signer).await;
    let other_knot = TestKnot::start(&mirror, &signer).await;

    let docs: Arc<Mutex<HashMap<String, Value>>> = Arc::default();
    let plc_outage = Arc::new(Outage::default());
    type Plc = (Arc<Mutex<HashMap<String, Value>>>, Arc<Outage>);
    let plc_url = serve(
        Router::new()
            .route(
                "/{did}",
                get(
                    |State((docs, outage)): State<Plc>, UrlPath(did): UrlPath<String>| async move {
                        if outage.respond_down() {
                            return Err(StatusCode::SERVICE_UNAVAILABLE);
                        }
                        docs.lock()
                            .unwrap()
                            .get(&did)
                            .cloned()
                            .map(axum::Json)
                            .ok_or(StatusCode::NOT_FOUND)
                    },
                ),
            )
            .with_state((docs.clone(), plc_outage.clone())),
    )
    .await;
    for (name, home) in [
        ("reef", &knot),
        ("kelp", &knot),
        ("tide", &knot),
        ("foreign", &other_knot),
        ("drift", &other_knot),
    ] {
        docs.lock().unwrap().insert(plc(name), knot_doc(name, home));
    }
    let hosts = Arc::new(Mutex::new(vec![knot.host(), other_knot.host()]));
    let host_outage = Arc::new(Outage::default());
    let host_statuses = Arc::new(Mutex::new(HashMap::new()));
    let hydrant = serve(
        Router::new()
            .route(
                "/xrpc/com.atproto.sync.listHosts",
                get({
                    let hosts = hosts.clone();
                    let outage = host_outage.clone();
                    let statuses = host_statuses.clone();
                    move || {
                        let hosts = hosts.clone();
                        let outage = outage.clone();
                        let statuses = statuses.clone();
                        async move {
                            if outage.respond_down() {
                                return StatusCode::SERVICE_UNAVAILABLE.into_response();
                            }
                            let hosts = hosts.lock().unwrap();
                            let statuses = statuses.lock().unwrap();
                            axum::Json(json!({
                                "hosts": hosts.iter().map(|host| json!({ "hostname": host, "status": statuses.get(host) })).collect::<Vec<_>>(),
                            })).into_response()
                        }
                    }
                }),
            ),
    )
    .await;

    let dirs = tempfile::tempdir().unwrap();
    let layout = PrivateLayout::new(dirs.path().join("private"));
    layout.create_root().unwrap();
    let http = reqwest::Client::new();
    let directory = Arc::new(
        JacquardResolver::new(ReqwestHttp::new(http.clone()), Default::default()).with_plc_source(
            PlcSource::PlcDirectory {
                base: BaseUri::parse(format!("{plc_url}/").as_str())
                    .unwrap()
                    .to_owned(),
            },
        ),
    );
    let policy = KnotPolicy {
        allow_private: true,
        require_https: false,
    };
    let signer = Arc::new(signer);
    let hydrant = Url::parse(&hydrant).unwrap();
    let host_hints = Arc::new(HostHints::default());
    let upstream = notify.map(|notify| {
        Arc::new(NotifyUpstream {
            http: http.clone(),
            probe: http.clone(),
            host_hints: host_hints.clone(),
            ops: http.clone(),
            hydrant: hydrant.clone(),
            clock: clock.clone(),
            policy,
            scheme: "http",
            signer: signer.clone(),
            notify,
        })
    });
    let rig = Rig {
        db: db.clone(),
        clock,
        http,
        hydrant,
        directory,
        policy,
        signer,
        upstream,
        host_hints,
    };
    let (worker, notices) = rig.worker(layout.clone());
    Some(World {
        worker,
        db,
        knot,
        other_knot,
        hosts,
        host_statuses,
        host_outage,
        plc_outage,
        layout,
        mirror,
        sources: tempfile::tempdir().unwrap(),
        notices,
        docs,
        rig,
        _dirs: dirs,
    })
}

impl Shared {
    async fn round(&self) {
        self.forget_orphans().await;
        self.sync_hosts().await;
    }

    async fn sync_host_at(
        &self,
        host: &KnotHost,
        held: &[PrivateRepoRow],
    ) -> Result<(), PrivateError> {
        let run = self.listings.begin_when_free(host.url().as_str()).await;
        let knot = KnotAdvertisement::read(&self.http, self.policy, host)
            .await?
            .vouch(&self.http)
            .await?;
        self.sync_host(&knot, held, &run).await
    }

    async fn tick(&self) {
        self.drop_pending().await;
        self.retire_published().await;
        self.refresh_expiring().await;
        self.take_wanted().await;
    }
}

impl PrivateWorker {
    async fn idle(&self) {
        self.runner.idle().await;
    }

    async fn step_once(&mut self) {
        assert!(
            tokio::time::timeout(Duration::from_secs(10), self.step())
                .await
                .expect("the loop is stuck"),
            "private worker stopped"
        );
    }

    async fn advance_tick(&mut self) {
        let due = self.shared.clock.now_instant();
        self.next_tick = due;
        while self.next_tick <= due {
            self.step_once().await;
        }
    }

    async fn tick(&mut self) {
        self.advance_tick().await;
        self.settled().await;
    }

    async fn settled(&self) {
        self.jobs.close();
        self.jobs.wait().await;
        self.jobs.reopen();
    }
}

fn live_lease() -> String {
    (Utc::now() + TimeDelta::days(1)).to_rfc3339()
}

impl World {
    fn leased(&self, name: &str) -> (Did, PathBuf, String) {
        let (dir, tip) = source_repo(self.sources.path(), name);
        self.knot.lease(&plc(name), &dir, Some(&live_lease()));
        (did(name), dir, tip)
    }

    fn knot_url(&self) -> String {
        format!("{}/", self.knot.url)
    }

    fn move_to(&self, name: &str, home: &TestKnot) {
        self.docs
            .lock()
            .unwrap()
            .insert(plc(name), knot_doc(name, home));
    }

    async fn expire(&self, repo: &Did) {
        let past = Utc::now() - TimeDelta::hours(2);
        self.db
            .renew_private_repo(repo, &self.knot_url(), Some(past))
            .await
            .unwrap();
    }

    async fn notify(&self, notice: PrivateNotice) {
        self.worker.handle(notice).await;
        self.worker.settled().await;
    }

    async fn synced(&mut self) {
        self.worker.runner.spawn_due().await.unwrap();
        self.worker.idle().await;
    }

    fn tip(&self, did: &Did, reference: &str) -> String {
        self.layout
            .open(did)
            .unwrap()
            .find_reference(reference)
            .unwrap()
            .id()
            .to_string()
    }

    fn private_dirs(&self) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(self.layout.root())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn changed(name: &str) -> PrivateNotice {
    PrivateNotice::Changed(vec![did(name)])
}

fn gone(name: &str) -> PrivateNotice {
    PrivateNotice::Gone(vec![did(name)])
}

#[tokio::test]
async fn a_lease_notice_fetches_the_repo_with_a_token_into_the_private_root() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, _, tip) = world.leased("reef");

    world.notify(changed("reef")).await;
    world.synced().await;

    assert_eq!(world.tip(&reef, "refs/heads/main"), tip);
    let held = world.db.private_repos().await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].knot, format!("{}/", world.knot.url));
    assert!(
        world
            .db
            .pending_private_repos(i64::MAX, 10)
            .await
            .unwrap()
            .is_empty()
    );

    let signed_by_the_mirror =
        |lxm: &str, aud: &str| Some((world.mirror.clone(), aud.to_owned(), lxm.to_owned()));
    let heard = world.knot.heard();
    for (path, claims) in [
        (
            "listSpaces",
            signed_by_the_mirror(LIST_SPACES, &world.knot.state.did),
        ),
        (
            "getRecord",
            signed_by_the_mirror(GET_RECORD_LXM, reef.as_str()),
        ),
        ("info/refs", signed_by_the_mirror(FETCH, reef.as_str())),
        (
            "git-upload-pack",
            signed_by_the_mirror(FETCH, reef.as_str()),
        ),
    ] {
        assert!(
            heard.iter().any(|h| h.path == path && h.claims == claims),
            "{path} wasn't called with {claims:?}: {heard:?}"
        );
    }
    assert!(
        heard.iter().all(|h| h.claims.is_some()),
        "a request went out without a token: {heard:?}"
    );
}

#[tokio::test]
async fn a_repo_only_shows_up_once_it_is_fully_synced() {
    let Some(world) = world().await else {
        return;
    };
    world.leased("reef");
    // the first upload-pack post is ls-refs, the pack post is the one that waits
    world.knot.hold_fetches_after(1);

    world.notify(changed("reef")).await;
    world.worker.runner.spawn_due().await.unwrap();
    world.knot.fetch_after(1).await;
    assert!(
        world
            .private_dirs()
            .iter()
            .all(|name| name.starts_with('.')),
        "{:?}",
        world.private_dirs()
    );

    world.knot.release_fetches();
    world.worker.idle().await;
    assert_eq!(world.private_dirs(), vec![plc("reef")]);
}

#[tokio::test]
async fn a_mirror_the_knot_doesnt_lease_to_gets_nothing() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    world.knot.edit(&plc("reef"), |repo| repo.listed = false);

    world.notify(changed("reef")).await;
    world.synced().await;

    assert!(world.db.private_repos().await.unwrap().is_empty());
    assert!(world.private_dirs().is_empty());
    assert!(world.layout.open(&reef).is_err());
    assert!(world.worker.shared.wanted().is_empty());
}

#[tokio::test]
async fn an_entry_that_leaves_out_fetching_leaves_no_repo() {
    let Some(mut world) = world().await else {
        return;
    };
    world.leased("reef");
    world
        .knot
        .edit(&plc("reef"), |repo| repo.allows_fetch = false);

    world.notify(changed("reef")).await;
    world.synced().await;

    assert!(world.private_dirs().is_empty());
    let held = world.db.private_repos().await.unwrap();
    assert_eq!(held.len(), 1);
    let retry = world.db.pending_private_repos(i64::MAX, 10).await.unwrap();
    assert_eq!(retry[0].retry_count, 1);
}

#[tokio::test]
async fn a_push_notice_brings_new_commits() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, dir, first) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.synced().await;
    assert_eq!(world.tip(&reef, "refs/heads/main"), first);

    let second = commit(&dir);
    world.notify(changed("reef")).await;
    world.synced().await;

    assert_eq!(world.tip(&reef, "refs/heads/main"), second);
}

#[tokio::test]
async fn a_lapse_notice_removes_the_repo_and_its_row() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.synced().await;
    assert!(world.layout.open(&reef).is_ok());

    world.notify(gone("reef")).await;

    assert!(world.layout.open(&reef).is_err());
    assert!(world.private_dirs().is_empty());
    assert!(world.db.private_repos().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_lapse_during_the_first_sync_leaves_nothing_behind() {
    let Some(world) = world().await else {
        return;
    };
    world.leased("reef");
    world.notify(changed("reef")).await;
    world.knot.hold_fetches();
    world.worker.runner.spawn_due().await.unwrap();
    world.knot.fetch_after(0).await;

    world.notify(gone("reef")).await;
    world.knot.release_fetches();
    world.worker.idle().await;

    assert!(
        world.private_dirs().is_empty(),
        "{:?}",
        world.private_dirs()
    );
    assert!(world.db.private_repos().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_lapse_during_a_resync_that_then_fails_leaves_nothing_behind() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, dir, _) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.synced().await;
    commit(&dir);
    let seen = world.knot.fetches();
    world.knot.hold_fetches();
    world.knot.fail_packs();
    world.notify(changed("reef")).await;
    world.worker.runner.spawn_due().await.unwrap();
    world.knot.fetch_after(seen).await;

    world.notify(gone("reef")).await;
    world.knot.release_fetches();
    world.worker.idle().await;

    assert!(world.layout.open(&reef).is_err());
    assert!(
        world.private_dirs().is_empty(),
        "{:?}",
        world.private_dirs()
    );
    assert!(world.db.private_repos().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_repo_that_moved_during_its_first_sync_keeps_nothing_from_the_old_knot() {
    let Some(world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.knot.hold_fetches();
    world.worker.runner.spawn_due().await.unwrap();
    world.knot.fetch_after(0).await;

    let new_url = format!("{}/", world.other_knot.url);
    world
        .db
        .upsert_private_repo(&reef, &new_url, None)
        .await
        .unwrap();
    world.db.queue_private_repo(&reef).await.unwrap();
    world.knot.release_fetches();
    world.worker.idle().await;

    assert!(
        world.layout.open(&reef).is_err(),
        "the old knot's fetch landed: {:?}",
        world.private_dirs()
    );
    let pending = world.db.pending_private_repos(i64::MAX, 10).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].knot, new_url);
}

#[tokio::test]
async fn a_lapse_and_a_new_lease_during_a_resync_start_the_repo_over() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, dir, _) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.synced().await;
    let newer = commit(&dir);
    let seen = world.knot.fetches();
    world.knot.hold_fetches();
    world.notify(changed("reef")).await;
    world.worker.runner.spawn_due().await.unwrap();
    world.knot.fetch_after(seen).await;

    world.notify(gone("reef")).await;
    world.notify(changed("reef")).await;
    assert_eq!(world.db.private_repos().await.unwrap().len(), 1);
    world.knot.release_fetches();
    world.worker.idle().await;

    assert!(
        world.layout.open(&reef).is_err(),
        "a fetch into the dropped repo stayed: {:?}",
        world.private_dirs()
    );
    world.synced().await;
    assert_eq!(world.tip(&reef, "refs/heads/main"), newer);
}

#[tokio::test]
async fn a_notice_during_a_sync_gets_another_sync() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, dir, _) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.knot.hold_fetches();
    world.worker.runner.spawn_due().await.unwrap();
    world.knot.fetch_after(0).await;

    let newer = commit(&dir);
    world.notify(changed("reef")).await;
    world.knot.release_fetches();
    world.worker.idle().await;
    assert_eq!(
        world
            .db
            .pending_private_repos(i64::MAX, 10)
            .await
            .unwrap()
            .len(),
        1
    );

    world.synced().await;
    assert_eq!(world.tip(&reef, "refs/heads/main"), newer);
    assert!(
        world
            .db
            .pending_private_repos(i64::MAX, 10)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_published_repo_drops_its_private_copy() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.synced().await;

    world
        .db
        .upsert_refs(RefsUpsert {
            did: &reef,
            refs_cid: "bafyrefs",
            refs: &GitRefs {
                default_branch: "main".into(),
                refs: Default::default(),
            },
        })
        .await
        .unwrap();
    world.worker.shared.tick().await;

    assert!(world.layout.open(&reef).is_err());
    assert!(world.db.private_repos().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_restart_takes_what_the_knots_still_lease() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    let (kelp, ..) = world.leased("kelp");
    world.notify(changed("reef")).await;
    world.notify(changed("kelp")).await;
    world.synced().await;
    world.knot.unlease(&plc("reef"));
    world.leased("tide");

    world.worker.shared.round().await;
    world.synced().await;

    assert!(
        world.layout.open(&reef).is_err(),
        "a repo the knot dropped stayed"
    );
    assert!(world.layout.open(&kelp).is_ok());
    assert!(world.layout.open(&did("tide")).is_ok());
}

#[tokio::test]
async fn a_knot_can_only_lease_repos_its_did_document_gives_it() {
    let Some(mut world) = world().await else {
        return;
    };
    // `foreign`'s did doc points to the other knot, but this one leases it
    let (dir, _) = source_repo(world.sources.path(), "foreign");
    world.knot.lease(&plc("foreign"), &dir, Some(&live_lease()));

    world.worker.shared.round().await;
    assert!(world.db.private_repos().await.unwrap().is_empty());
    world.notify(changed("foreign")).await;
    assert!(world.db.private_repos().await.unwrap().is_empty());

    world.synced().await;
    assert!(world.private_dirs().is_empty());
}

#[tokio::test]
async fn a_repo_that_moved_to_another_knot_is_taken_from_the_new_one() {
    let Some(mut world) = world().await else {
        return;
    };
    let (dir, tip) = source_repo(world.sources.path(), "foreign");
    world
        .db
        .upsert_private_repo(&did("foreign"), &world.knot_url(), None)
        .await
        .unwrap();
    world.db.queue_private_repo(&did("foreign")).await.unwrap();
    world.knot.lease(&plc("foreign"), &dir, Some(&live_lease()));
    world
        .other_knot
        .lease(&plc("foreign"), &dir, Some(&live_lease()));

    world.synced().await;
    assert!(world.db.private_repos().await.unwrap().is_empty());
    assert!(world.private_dirs().is_empty());
    assert!(
        world
            .knot
            .heard()
            .iter()
            .all(|h| h.path != "git-upload-pack")
    );

    world.worker.shared.tick().await;
    let held = world.db.private_repos().await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].knot, format!("{}/", world.other_knot.url));
    world.synced().await;
    assert_eq!(world.tip(&did("foreign"), "refs/heads/main"), tip);
}

#[tokio::test]
async fn a_restart_drops_files_nothing_holds() {
    let Some(world) = world().await else { return };
    let stray = did("stray");
    gix::init_bare(world.layout.repo_path(&stray)).unwrap();

    world.worker.shared.round().await;

    assert!(world.layout.open(&stray).is_err());
    assert!(world.private_dirs().is_empty());
}

#[tokio::test]
async fn a_lease_the_knot_renewed_stays_and_one_it_didnt_goes() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    let (kelp, ..) = world.leased("kelp");
    world.notify(changed("reef")).await;
    world.notify(changed("kelp")).await;
    world.synced().await;
    for repo in [&reef, &kelp] {
        world.expire(repo).await;
    }
    let renewed = (Utc::now() + TimeDelta::days(3)).to_rfc3339();
    world
        .knot
        .edit(&plc("reef"), |repo| repo.expires_at = Some(renewed.clone()));
    world.knot.unlease(&plc("kelp"));

    world.worker.shared.tick().await;

    assert!(world.layout.open(&reef).is_ok());
    assert!(world.layout.open(&kelp).is_err());
    let held = world.db.private_repos().await.unwrap();
    assert_eq!(held.len(), 1);
    assert!(held[0].lease_expires_at.unwrap() > Utc::now());
}

#[tokio::test]
async fn a_lease_about_to_run_out_is_renewed_before_it_does() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.synced().await;
    let soon = Utc::now() + TimeDelta::seconds(30);
    world
        .db
        .renew_private_repo(&reef, &world.knot_url(), Some(soon))
        .await
        .unwrap();
    let renewed = (Utc::now() + TimeDelta::days(3)).to_rfc3339();
    world
        .knot
        .edit(&plc("reef"), |repo| repo.expires_at = Some(renewed.clone()));

    world.worker.shared.tick().await;

    let held = world.db.private_repos().await.unwrap();
    assert!(
        held[0].lease_expires_at.unwrap() > Utc::now() + TimeDelta::days(1),
        "the lease still ends at {:?}",
        held[0].lease_expires_at
    );
}

#[tokio::test]
async fn a_take_waits_for_a_lease_refresh_listing_the_same_knot() {
    let Some(mut world) = world().await else {
        return;
    };
    world.worker.start().await;
    world.worker.settled().await;
    let (reef, ..) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.synced().await;
    let soon = Utc::now() + TimeDelta::seconds(30);
    world
        .db
        .renew_private_repo(&reef, &world.knot_url(), Some(soon))
        .await
        .unwrap();
    let (kelp, _, tip) = world.leased("kelp");
    world.knot.hold_listings();
    let seen = world.knot.listings();
    let shared = world.worker.shared.clone();
    let refreshing = tokio::spawn({
        let shared = shared.clone();
        async move { shared.refresh_expiring().await }
    });
    world.knot.listing_after(seen).await;

    let take = shared.take(vec![kelp.clone()]);
    tokio::pin!(take);
    let gave_up = tokio::time::timeout(Duration::from_millis(500), &mut take)
        .await
        .is_ok();
    world.knot.release_listings();
    if !gave_up {
        take.await;
    }
    refreshing.await.unwrap();
    world.synced().await;

    assert!(
        !gave_up,
        "the take gave up on a knot the refresh was listing"
    );
    assert_eq!(world.tip(&kelp, "refs/heads/main"), tip);
}

#[tokio::test]
async fn a_renewal_from_a_knot_the_repo_moved_off_takes_it_from_its_new_knot() {
    let Some(mut world) = world().await else {
        return;
    };
    world.worker.start().await;
    world.worker.settled().await;
    // foreign's did doc already points to the other knot, but the old one still leases it
    let foreign = did("foreign");
    let (dir, tip) = source_repo(world.sources.path(), "foreign");
    world.knot.lease(&plc("foreign"), &dir, Some(&live_lease()));
    world
        .other_knot
        .lease(&plc("foreign"), &dir, Some(&live_lease()));
    let soon = Utc::now() + TimeDelta::seconds(30);
    world
        .db
        .upsert_private_repo(&foreign, &world.knot_url(), Some(soon))
        .await
        .unwrap();
    let row = world.db.private_repos().await.unwrap().remove(0);
    world
        .db
        .mark_private_synced(&row, "main", None)
        .await
        .unwrap();

    for _ in 0..2 {
        world.worker.tick().await;
        world.synced().await;
    }

    let held = world.db.private_repos().await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].knot, format!("{}/", world.other_knot.url));
    assert_eq!(world.tip(&foreign, "refs/heads/main"), tip);
}

#[tokio::test]
async fn a_host_round_doesnt_renew_a_repo_from_a_knot_it_moved_off() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.synced().await;
    let soon = DateTime::from_timestamp(Utc::now().timestamp() + 30, 0).unwrap();
    world
        .db
        .renew_private_repo(&reef, &world.knot_url(), Some(soon))
        .await
        .unwrap();
    world.layout.set_lease(&reef, Some(soon));
    world.move_to("reef", &world.other_knot);

    world.worker.shared.round().await;

    let held = world.db.private_repos().await.unwrap();
    assert_eq!(
        held[0].lease_expires_at,
        Some(soon),
        "the old knot renewed reef"
    );
    assert!(!world.layout.leased(&reef, soon + TimeDelta::seconds(1)));
}

#[tokio::test]
async fn a_listing_too_long_to_finish_still_renews_what_it_listed() {
    let Some(mut world) = world().await else {
        return;
    };
    world.worker.start().await;
    world.worker.settled().await;
    let (reef, ..) = world.leased("reef");
    let (kelp, ..) = world.leased("kelp");
    for name in ["reef", "kelp"] {
        world.notify(changed(name)).await;
    }
    world.synced().await;
    let soon = DateTime::from_timestamp(Utc::now().timestamp() + 30, 0).unwrap();
    for repo in [&reef, &kelp] {
        world
            .db
            .renew_private_repo(repo, &world.knot_url(), Some(soon))
            .await
            .unwrap();
    }
    // kelp's lease runs out on its own because a listing that never ends can't say it's gone
    world.knot.unlease(&plc("kelp"));
    world.knot.state.endless.store(true, Ordering::SeqCst);

    world.worker.tick().await;

    let held: HashMap<Did, Option<DateTime<Utc>>> = world
        .db
        .private_repos()
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.did, row.lease_expires_at))
        .collect();
    assert!(
        held[&reef].unwrap() > Utc::now() + TimeDelta::hours(12),
        "the listed lease wasn't renewed: {held:?}"
    );
    assert_eq!(held[&kelp], Some(soon));
    assert!(world.layout.open(&reef).is_ok() && world.layout.open(&kelp).is_ok());
}

#[tokio::test]
async fn a_listing_too_long_to_finish_drops_what_it_never_reached_once_its_lease_ends() {
    let Some(mut world) = world().await else {
        return;
    };
    world.worker.start().await;
    world.worker.settled().await;
    let (reef, ..) = world.leased("reef");
    let (kelp, ..) = world.leased("kelp");
    for name in ["reef", "kelp"] {
        world.notify(changed(name)).await;
    }
    world.synced().await;
    world.knot.unlease(&plc("kelp"));
    world.knot.state.endless.store(true, Ordering::SeqCst);
    let ended = Utc::now() - TimeDelta::minutes(1);
    world
        .db
        .renew_private_repo(&kelp, &world.knot_url(), Some(ended))
        .await
        .unwrap();

    world.worker.tick().await;

    let held: Vec<Did> = world
        .db
        .private_repos()
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.did)
        .collect();
    assert_eq!(held, vec![reef]);
    assert!(
        world.layout.open(&kelp).is_err(),
        "kelp's copy outlived its lease"
    );
}

#[tokio::test]
async fn a_listing_too_long_to_finish_isnt_repeated_every_tick() {
    let Some(mut world) = world().await else {
        return;
    };
    world.worker.start().await;
    world.worker.settled().await;
    let (reef, ..) = world.leased("reef");
    let (kelp, ..) = world.leased("kelp");
    for name in ["reef", "kelp"] {
        world.notify(changed(name)).await;
    }
    world.synced().await;
    world.knot.unlease(&plc("kelp"));
    world.knot.state.endless.store(true, Ordering::SeqCst);
    let soon = Utc::now() + TimeDelta::minutes(2);
    world
        .db
        .renew_private_repo(&kelp, &world.knot_url(), Some(soon))
        .await
        .unwrap();
    world.worker.tick().await;

    let seen = world.knot.listings();
    world.worker.tick().await;
    assert_eq!(
        world.knot.listings(),
        seen,
        "a cut-off listing was repeated for a repo it never reaches"
    );

    let ended = Utc::now() - TimeDelta::minutes(1);
    world
        .db
        .renew_private_repo(&kelp, &world.knot_url(), Some(ended))
        .await
        .unwrap();
    world.worker.tick().await;
    assert!(
        world.layout.open(&kelp).is_err(),
        "kelp's copy outlived its lease"
    );
    assert!(world.layout.open(&reef).is_ok());
}

#[tokio::test]
async fn a_publish_lets_running_reads_finish_and_a_lapse_ends_them() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    let (kelp, ..) = world.leased("kelp");
    for name in ["reef", "kelp"] {
        world.notify(changed(name)).await;
    }
    world.synced().await;
    let (reading_reef, reading_kelp) = (
        world.layout.lease(&reef).unwrap(),
        world.layout.lease(&kelp).unwrap(),
    );
    world
        .db
        .upsert_refs(RefsUpsert {
            did: &reef,
            refs_cid: "bafyrefs",
            refs: &GitRefs {
                default_branch: "main".into(),
                refs: Default::default(),
            },
        })
        .await
        .unwrap();
    world.worker.tick().await;
    world.notify(gone("kelp")).await;

    assert!(!world.layout.leased(&reef, Utc::now()));
    assert!(
        reading_reef.live(Utc::now()),
        "a publish ended a running read"
    );
    assert!(
        !reading_kelp.live(Utc::now()),
        "a lapse left a running read going"
    );
}

#[tokio::test]
async fn the_layout_knows_a_held_repos_lease_until_it_is_dropped() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    let until = Utc::now() + TimeDelta::days(3);
    world.knot.edit(&plc("reef"), |repo| {
        repo.expires_at = Some(until.to_rfc3339())
    });
    world.notify(changed("reef")).await;
    world.synced().await;
    assert!(world.layout.leased(&reef, Utc::now()));
    assert!(!world.layout.leased(&reef, until + TimeDelta::seconds(1)));

    world.layout.set_lease(&reef, None);
    world.worker.shared.remember_leases().await;
    assert!(
        world.layout.leased(&reef, Utc::now()),
        "a restart forgot the lease"
    );

    world.notify(gone("reef")).await;
    assert!(!world.layout.leased(&reef, Utc::now()));
}

#[tokio::test]
async fn an_expired_lease_in_the_listing_drops_the_repo() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, dir, _) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.synced().await;
    let past = (Utc::now() - TimeDelta::hours(1)).to_rfc3339();
    world.knot.lease(&plc("reef"), &dir, Some(past.as_str()));

    world.worker.shared.round().await;

    assert!(world.layout.open(&reef).is_err());
    assert!(world.db.private_repos().await.unwrap().is_empty());
}

#[tokio::test]
async fn the_notice_queue_reaches_the_running_worker() {
    let Some(world) = world().await else { return };
    let (reef, ..) = world.leased("reef");
    let World {
        worker,
        layout,
        notices,
        ..
    } = world;
    let cancel = worker.shared.cancel.clone();
    let task = tokio::spawn(worker.run());

    notices.send(changed("reef")).await.unwrap();
    eventually(|| layout.open(&reef).is_ok()).await;
    notices.send(gone("reef")).await.unwrap();
    eventually(|| layout.open(&reef).is_err()).await;

    cancel.cancel();
    task.await.unwrap();
}

async fn eventually(mut done: impl FnMut() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("didn't happen in 10 seconds");
}

#[tokio::test]
async fn a_drop_waits_for_a_sync_that_is_moving_its_repo_into_place() {
    let Some(world) = world().await else { return };
    let commit = world.worker.shared.commit.lock().await;

    let reef = did("reef");
    let retire = world.worker.shared.retire(&reef);
    let waited = tokio::time::timeout(std::time::Duration::from_millis(200), retire).await;
    assert!(
        waited.is_err(),
        "the drop went ahead while a sync held the lock"
    );
    drop(commit);

    world.worker.shared.retire(&reef).await;
}

#[tokio::test]
async fn a_repo_that_moved_during_the_round_stays_with_its_new_knot() {
    let Some(world) = world().await else {
        return;
    };
    for name in ["foreign", "drift"] {
        let (dir, _) = source_repo(world.sources.path(), name);
        world
            .other_knot
            .lease(&plc(name), &dir, Some(&live_lease()));
        if name == "foreign" {
            world.knot.lease(&plc(name), &dir, Some(&live_lease()));
        }
        world
            .db
            .upsert_private_repo(&did(name), &world.knot_url(), None)
            .await
            .unwrap();
    }
    let held = world.db.private_repos().await.unwrap();

    // the new knot's move has to survive a stale old-knot sync
    let shared = &world.worker.shared;
    shared
        .sync_host_at(&KnotHost::parse(&world.other_knot.url).unwrap(), &held)
        .await
        .unwrap();
    shared
        .sync_host_at(&KnotHost::parse(&world.knot.url).unwrap(), &held)
        .await
        .unwrap();

    let rows = world.db.private_repos().await.unwrap();
    let knots: Vec<_> = rows
        .iter()
        .map(|row| (row.did.as_str(), &*row.knot))
        .collect();
    let new_url = format!("{}/", world.other_knot.url);
    assert_eq!(
        knots,
        vec![
            (plc("drift").as_str(), &*new_url),
            (plc("foreign").as_str(), &*new_url)
        ]
    );
}

#[tokio::test]
async fn a_repo_that_moved_during_a_lease_check_stays_with_its_new_knot() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.synced().await;
    world.expire(&reef).await;
    world.knot.unlease(&plc("reef"));
    world.knot.hold_listings();
    let seen = world.knot.listings();
    let new_url = format!("{}/", world.other_knot.url);

    let check = world.worker.shared.refresh_expiring();
    let moved = async {
        world.knot.listing_after(seen).await;
        let future = Utc::now() + TimeDelta::days(3);
        world
            .db
            .upsert_private_repo(&reef, &new_url, Some(future))
            .await
            .unwrap();
        world.knot.release_listings();
    };
    tokio::join!(check, moved);

    let rows = world.db.private_repos().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].knot, new_url);
    assert!(world.layout.open(&reef).is_ok());
}

async fn drive(worker: &mut PrivateWorker, mut done: impl FnMut() -> bool) {
    while !done() {
        worker.step_once().await;
    }
}

#[tokio::test]
async fn a_database_error_in_a_pass_leaves_the_loop_running_for_the_next_pass() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, ..) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.worker.poll_interval = std::time::Duration::from_millis(10);

    sqlx::query("alter table private_repos rename to private_repos_away")
        .execute(world.db.pool())
        .await
        .unwrap();
    let running = tokio::time::timeout(std::time::Duration::from_secs(10), world.worker.step())
        .await
        .expect("the loop is stuck");
    assert!(running);

    sqlx::query("alter table private_repos_away rename to private_repos")
        .execute(world.db.pool())
        .await
        .unwrap();
    let layout = world.layout.clone();
    drive(&mut world.worker, || layout.open(&reef).is_ok()).await;
}

/// only start lists the hanging knot in hydrant, the other two reach it later
#[derive(Clone, Copy, PartialEq)]
enum Hang {
    Start,
    Notice,
    Tick,
}

async fn serve_around_a_hanging_knot(hang: Hang) {
    let Some(mut world) = world().await else {
        return;
    };
    let (kelp, ..) = world.leased("kelp");
    let (reef, ..) = world.leased("reef");
    let (tide, ..) = world.leased("tide");
    let (dir, _) = source_repo(world.sources.path(), "drift");
    world
        .other_knot
        .lease(&plc("drift"), &dir, Some(&live_lease()));
    world.notify(changed("kelp")).await;
    world.synced().await;
    world
        .db
        .upsert_private_repo(&tide, &world.knot_url(), None)
        .await
        .unwrap();
    if hang == Hang::Tick {
        let (dir, _) = source_repo(world.sources.path(), "foreign");
        world
            .other_knot
            .lease(&plc("foreign"), &dir, Some(&live_lease()));
        let lapsed = Utc::now() - TimeDelta::hours(2);
        let other = format!("{}/", world.other_knot.url);
        world
            .db
            .upsert_private_repo(&did("foreign"), &other, Some(lapsed))
            .await
            .unwrap();
    }

    *world.hosts.lock().unwrap() = match hang {
        Hang::Start => vec![world.other_knot.host()],
        _ => vec![],
    };
    world.other_knot.hold_listings();
    let (layout, db, notices) = (
        world.layout.clone(),
        world.db.clone(),
        world.notices.clone(),
    );
    let other_knot = world.other_knot.clone();
    let mut worker = world.worker;
    worker.poll_interval = std::time::Duration::from_secs(3600);
    if hang == Hang::Tick {
        worker.next_tick = tokio::time::Instant::now();
    }
    tokio::time::timeout(std::time::Duration::from_secs(10), worker.start())
        .await
        .expect("starting waits on a knot");

    if hang != Hang::Tick {
        notices.send(changed("drift")).await.unwrap();
    }
    notices.send(changed("reef")).await.unwrap();
    notices.send(gone("kelp")).await.unwrap();
    drive(&mut worker, || {
        layout.open(&reef).is_ok() && layout.open(&tide).is_ok() && layout.open(&kelp).is_err()
    })
    .await;

    let held = db.private_repos().await.unwrap();
    assert!(held.iter().any(|row| row.did == reef), "{held:?}");
    other_knot.release_listings();
    worker.settled().await;
}

#[tokio::test]
async fn a_hanging_knot_doesnt_stop_other_notices_or_syncs() {
    for hang in [Hang::Start, Hang::Notice, Hang::Tick] {
        serve_around_a_hanging_knot(hang).await;
    }
}

#[tokio::test]
async fn a_listing_that_began_before_a_drop_cant_take_the_repo_back() {
    let Some(world) = world().await else {
        return;
    };
    world.leased("reef");
    world.knot.hold_listings();
    let seen = world.knot.listings();
    world.worker.handle(changed("reef")).await;
    world.knot.listing_after(seen).await;

    world.worker.handle(gone("reef")).await;
    world.knot.release_listings();
    world.worker.settled().await;

    assert!(world.db.private_repos().await.unwrap().is_empty());
    assert!(world.private_dirs().is_empty());
    assert!(world.worker.shared.wanted().is_empty());
}

#[test]
fn a_knot_is_listed_one_run_at_a_time() {
    let listings = Arc::new(Listings::default());
    let first = listings.begin("https://a.example/").unwrap();

    assert!(listings.begin("https://a.example/").is_none());
    assert!(listings.begin("https://b.example/").is_some());
    drop(first);
    assert!(listings.begin("https://a.example/").is_some());
}

#[test]
fn a_drop_is_only_remembered_for_the_listings_that_began_before_it() {
    let listings = Arc::new(Listings::default());
    let (reef, kelp) = (did("reef"), did("kelp"));
    listings.dropped(&reef);
    let early = listings.begin("https://a.example/").unwrap();
    listings.dropped(&kelp);
    let late = listings.begin("https://b.example/").unwrap();
    listings.dropped(&reef);

    assert!(listings.dropped_since(&kelp, early.started));
    assert!(!listings.dropped_since(&kelp, late.started));
    drop(early);
    assert!(listings.dropped_since(&reef, late.started));
    assert_eq!(listings.state().dropped.len(), 1);
}

#[test]
fn drops_are_forgotten_once_no_listing_is_running() {
    let listings = Arc::new(Listings::default());
    let run = listings.begin("https://a.example/").unwrap();
    listings.dropped(&did("reef"));
    listings.named(&did("kelp"));
    assert!(listings.named_since(&did("kelp"), run.started));
    assert!(!listings.state().dropped.is_empty());

    drop(run);
    assert!(listings.state().dropped.is_empty());
    assert!(listings.state().named.is_empty());
    listings.dropped(&did("reef"));
    listings.named(&did("kelp"));
    assert!(listings.state().dropped.is_empty());
    assert!(listings.state().named.is_empty());
}

#[tokio::test]
async fn the_host_round_waits_for_a_knot_already_being_listed() {
    let Some(mut world) = world().await else {
        return;
    };
    let (kelp, ..) = world.leased("kelp");
    let (reef, ..) = world.leased("reef");
    world.notify(changed("kelp")).await;
    world.synced().await;
    world.knot.unlease(&plc("kelp"));
    world.knot.hold_listings();
    let seen = world.knot.listings();
    world.worker.handle(changed("reef")).await;
    world.knot.listing_after(seen).await;

    let shared = world.worker.shared.clone();
    let round = tokio::spawn(async move { shared.round().await });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!round.is_finished());
    world.knot.release_listings();
    round.await.unwrap();
    world.worker.settled().await;

    let held: Vec<_> = world
        .db
        .private_repos()
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.did)
        .collect();
    assert_eq!(held, vec![reef]);
    assert!(world.layout.open(&kelp).is_err());
}

#[derive(Clone, Copy)]
enum Case {
    LeaseCheck,
    Stopped,
    ExpiredEntry,
}

/// the listing was built before the lease came back, which is why it misses reef
async fn a_notice_during_a_listing(case: Case) {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, dir, tip) = world.leased("reef");
    world.notify(changed("reef")).await;
    world.synced().await;
    match case {
        Case::LeaseCheck => world.expire(&reef).await,
        Case::Stopped => {}
        Case::ExpiredEntry => world.knot.edit(&plc("reef"), |repo| {
            repo.expires_at = Some((Utc::now() - TimeDelta::hours(2)).to_rfc3339())
        }),
    }
    if !matches!(case, Case::ExpiredEntry) {
        world.knot.unlease(&plc("reef"));
    }
    world.knot.hold_listings();
    let seen = world.knot.listings();
    let held = world.db.private_repos().await.unwrap();
    let shared = &world.worker.shared;

    let check = async {
        match case {
            Case::LeaseCheck => shared.refresh_expiring().await,
            _ => shared
                .sync_host_at(&KnotHost::parse(&world.knot.url).unwrap(), &held)
                .await
                .unwrap(),
        }
    };
    let meanwhile = async {
        world.knot.listing_after(seen).await;
        world.worker.handle(changed("reef")).await;
        world.knot.lease(&plc("reef"), &dir, Some(&live_lease()));
        world.knot.release_listings();
    };
    tokio::join!(check, meanwhile);
    assert_eq!(world.db.private_repos().await.unwrap().len(), 1);
    assert!(world.layout.open(&reef).is_ok());
    assert!(world.worker.shared.wanted().contains(&reef));

    world.worker.shared.take_wanted().await;
    world.synced().await;
    assert!(world.worker.shared.wanted().is_empty());
    let held = world.db.private_repos().await.unwrap();
    assert_eq!(held.len(), 1);
    assert!(held[0].lease_expires_at.is_some());
    assert_eq!(world.tip(&reef, "refs/heads/main"), tip);
}

#[tokio::test]
async fn a_notice_during_a_stale_listing_keeps_the_repo_for_a_fresh_round() {
    for case in [Case::LeaseCheck, Case::Stopped, Case::ExpiredEntry] {
        a_notice_during_a_listing(case).await;
    }
}

#[tokio::test]
async fn a_notice_takes_a_repo_an_earlier_take_left_wanted() {
    let Some(mut world) = world().await else {
        return;
    };
    world.worker.start().await;
    world.worker.settled().await;
    world.knot.state.listing_outage.set(true);
    world.notify(changed("kelp")).await;
    world.synced().await;

    world.knot.state.listing_outage.set(false);
    let (kelp, ..) = world.leased("kelp");
    world.notify(changed("kelp")).await;
    world.synced().await;
    assert!(
        world.layout.open(&kelp).is_ok(),
        "a notice for a repo that was still wanted waited for a tick"
    );
}

#[tokio::test]
async fn a_notice_during_a_stale_take_listing_keeps_the_repo_wanted() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, dir, tip) = world.leased("reef");
    world.knot.unlease(&plc("reef"));
    // only the stale pickup can clear reef, because the second one gives up on the busy knot
    world.worker.shared.listings.state().patience = Duration::ZERO;
    world.knot.hold_listings();
    let seen = world.knot.listings();

    world.worker.handle(changed("reef")).await;
    world.knot.listing_after(seen).await;

    world.knot.lease(&plc("reef"), &dir, Some(&live_lease()));
    world.worker.handle(changed("reef")).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    world.knot.release_listings();
    world.worker.settled().await;

    assert!(
        world.worker.shared.wanted().contains(&reef),
        "stale take_from cleared a repo named after the listing began"
    );
    world.worker.shared.take_wanted().await;
    world.synced().await;
    assert_eq!(world.tip(&reef, "refs/heads/main"), tip);
}

#[tokio::test]
async fn a_stale_lease_refresh_does_not_overwrite_a_drop_and_new_lease() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, dir, _) = world.leased("reef");
    let soon = (Utc::now() + TimeDelta::minutes(5)).to_rfc3339();
    world.knot.lease(&plc("reef"), &dir, Some(&soon));
    world.notify(changed("reef")).await;
    world.synced().await;

    let stale_long = Utc::now() + TimeDelta::hours(24);
    let stale_long_str = stale_long.to_rfc3339();
    world.knot.lease(&plc("reef"), &dir, Some(&stale_long_str));
    world.knot.hold_listings();
    let seen = world.knot.listings();

    let shared = &world.worker.shared;
    let newer_short = Utc::now() + TimeDelta::minutes(20);
    let newer_short_truncated = DateTime::from_timestamp(newer_short.timestamp(), 0).unwrap();
    let check = async { shared.refresh_expiring().await };
    let meanwhile = async {
        world.knot.listing_after(seen).await;
        world.worker.handle(gone("reef")).await;
        world
            .db
            .upsert_private_repo(&reef, &world.knot_url(), Some(newer_short_truncated))
            .await
            .unwrap();
        world.layout.set_lease(&reef, Some(newer_short_truncated));
        world.knot.release_listings();
    };
    tokio::join!(check, meanwhile);

    let rows = world.db.private_repos().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].lease_expires_at, Some(newer_short_truncated));
}

#[tokio::test]
async fn missing_or_malformed_lease_expiry_is_ignored() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, dir, _) = world.leased("reef");
    let (kelp, kelp_dir, _) = world.leased("kelp");
    world.knot.lease(&plc("reef"), &dir, None);
    world
        .knot
        .lease(&plc("kelp"), &kelp_dir, Some("not-a-timestamp"));
    world
        .notify(PrivateNotice::Changed(vec![reef.clone(), kelp.clone()]))
        .await;
    world.synced().await;

    assert!(
        world.db.private_repos().await.unwrap().is_empty(),
        "entries with missing or malformed expiresAt should be ignored"
    );
    assert!(world.layout.open(&reef).is_err());
    assert!(world.layout.open(&kelp).is_err());
}

#[tokio::test]
async fn a_retire_whose_db_drop_fails_retries_on_the_next_tick() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, dir, _) = world.leased("reef");
    let later = (Utc::now() + TimeDelta::hours(24)).to_rfc3339();
    world.knot.lease(&plc("reef"), &dir, Some(&later));
    world.notify(changed("reef")).await;
    world.synced().await;
    assert_eq!(world.db.private_repos().await.unwrap().len(), 1);

    world.knot.unlease(&plc("reef"));
    sqlx::query("alter table private_repos rename to private_repos_hidden")
        .execute(world.db.pool())
        .await
        .unwrap();
    world.worker.handle(gone("reef")).await;
    sqlx::query("alter table private_repos_hidden rename to private_repos")
        .execute(world.db.pool())
        .await
        .unwrap();

    world.worker.tick().await;
    assert!(
        world.db.private_repos().await.unwrap().is_empty(),
        "failed retire left a stale row in private_repos"
    );
    assert!(!world.layout.leased(&reef, Utc::now()));
    assert!(world.layout.open(&reef).is_err());
}

#[tokio::test]
async fn a_failed_startup_host_round_retries_on_the_next_tick() {
    let Some(mut world) = world().await else {
        return;
    };
    let (reef, _, tip) = world.leased("reef");

    sqlx::query("alter table private_repos rename to private_repos_hidden")
        .execute(world.db.pool())
        .await
        .unwrap();
    world.worker.start().await;
    world.worker.settled().await;
    sqlx::query("alter table private_repos_hidden rename to private_repos")
        .execute(world.db.pool())
        .await
        .unwrap();
    assert!(world.db.private_repos().await.unwrap().is_empty());

    world.worker.tick().await;
    world.synced().await;

    assert_eq!(
        world.db.private_repos().await.unwrap().len(),
        1,
        "startup sync_hosts did not retry on the next tick after failing at boot"
    );
    assert_eq!(world.tip(&reef, "refs/heads/main"), tip);

    let listings = world.knot.listings();
    world.worker.tick().await;
    assert_eq!(world.knot.listings(), listings);
}

#[tokio::test]
async fn startup_registers_and_a_lost_registration_reply_catches_up_on_the_next_tick() {
    let endpoint = knotmirror_types::OpsEndpoint::parse("https://mirror.example").unwrap();
    let notify = Arc::new(NotifyClient::new(endpoint, &OsEntropy));
    let Some(mut world) =
        world_at_with_notify(Arc::new(SystemClock::new()), Some(notify.clone())).await
    else {
        return;
    };
    *world.hosts.lock().unwrap() = vec![world.knot.host()];
    let heard = || {
        world
            .knot
            .heard()
            .into_iter()
            .map(|request| request.path)
            .collect::<Vec<_>>()
    };

    world.worker.start().await;
    world.worker.settled().await;
    assert_eq!(heard(), ["registerNotify", "listSpaces"]);
    assert_eq!(
        *world.knot.state.registration.borrow(),
        Some(json!({
            "endpoint": notify.endpoint(), "token": notify.token(&world.knot.state.did),
        }))
    );
    world.worker.tick().await;
    assert_eq!(heard(), ["registerNotify"]);

    let (reef, _, _) = world.leased("reef");
    let knot = &world.knot.state;
    assert!(knot.registration.send_replace(None).is_some());
    knot.register_reply_outage.set(true);
    world.worker.tick().await;
    assert!(knot.registration.borrow().is_some());
    assert_eq!(heard(), ["registerNotify"]);
    assert!(
        !world
            .db
            .has_private_repo_from(&reef, &world.knot_url())
            .await
            .unwrap()
    );

    knot.register_reply_outage.set(false);
    world.worker.tick().await;
    assert_eq!(heard(), ["registerNotify", "listSpaces"]);
    assert!(
        world
            .db
            .has_private_repo_from(&reef, &world.knot_url())
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn an_upstream_only_worker_registers_without_listing_private_repos() {
    let endpoint = knotmirror_types::OpsEndpoint::parse("https://mirror.example").unwrap();
    let notify = Arc::new(NotifyClient::new(endpoint, &OsEntropy));
    let Some(world) =
        world_at_with_notify(Arc::new(SystemClock::new()), Some(notify.clone())).await
    else {
        return;
    };
    let World {
        worker,
        knot,
        hosts,
        ..
    } = world;
    *hosts.lock().unwrap() = vec![knot.host()];
    let upstream = worker.shared.notify.clone().unwrap();
    drop(worker);
    let cancel = CancellationToken::new();
    let task = tokio::spawn(upstream.run(cancel.clone()));
    let mut registrations = knot.state.registration.subscribe();
    let registered = tokio::time::timeout(
        Duration::from_secs(5),
        registrations.wait_for(Option::is_some),
    )
    .await
    .map(|result| result.map(|value| value.clone()));
    cancel.cancel();
    task.await.unwrap();
    assert_eq!(
        registered.unwrap().unwrap(),
        Some(json!({
            "endpoint": notify.endpoint(), "token": notify.token(&knot.state.did),
        }))
    );
    let [heard]: [Heard; 1] = knot.heard().try_into().expect("only registration is sent");
    assert_eq!(heard.path, "registerNotify");
}
