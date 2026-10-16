use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures::stream::StreamExt;
use knot_atproto::Atproto;
use knot_cob::{CobHome, CobStore};
use knot_cobs::{CollaboratorsChange, Grant, MembersChange, Registration, RegistryChange};
use knot_fixtures::UNSHARED_SSH;
use knot_git::{ArchiveLimit, Layout, Repo};
use knot_index::{Index, Resolved};
use knot_pack::MaxWireBytes;
use knot_runtime::{
    FakeDns, FakeHttp, HttpResponse, K256Signer, ManualClock, SeededEntropy, Signer, UnixMicros,
};
use knot_types::{
    AccountDid, Did, KnotId, KnotServiceUrl, Oid, OwnerDid, RefName, RepoDid, RepoName, RepoRkey,
    UnixSeconds,
};
use tempfile::TempDir;
use tokio::net::TcpListener;
use url::Url;

const REPO_DID: &str = "did:plc:squid";
const REPO_NAME: &str = "anemone";
const OWNER_DID: &str = "did:plc:nel";
const TID_REPO_DID: &str = "did:plc:limpet";
const TID_RKEY: &str = "3mizfnpxii522";
const TID_REPO_NAME: &str = "periwinkle.cloud";
const PDS_HOST: &str = "pds.oyster.cafe";

fn repo_did() -> RepoDid {
    RepoDid::new(REPO_DID).unwrap()
}

fn repo_name() -> RepoName {
    RepoName::new(REPO_NAME).unwrap()
}

fn owner() -> AccountDid {
    AccountDid::new(OWNER_DID).unwrap()
}

fn owner_did() -> OwnerDid {
    OwnerDid::new(OWNER_DID).unwrap()
}

fn tid_repo_did() -> RepoDid {
    RepoDid::new(TID_REPO_DID).unwrap()
}

fn tid_rkey() -> RepoRkey {
    RepoRkey::new(TID_RKEY).unwrap()
}

fn tid_repo_name() -> RepoName {
    RepoName::new(TID_REPO_NAME).unwrap()
}

fn pds_url() -> KnotServiceUrl {
    KnotServiceUrl::new(format!("https://{PDS_HOST}")).unwrap()
}

fn git(cwd: &Path, env: &[(&str, &str)], args: &[&str]) -> (bool, String) {
    let mut command = knot_fixtures::command(cwd);
    command.args(args);
    env.iter().for_each(|(key, value)| {
        command.env(key, value);
    });
    let out = command.output().expect("git runs");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), combined)
}

fn keygen(dir: &Path, name: &str) -> (String, String) {
    let path = dir.join(name);
    let out = Command::new("ssh-keygen")
        .args([
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            "nel@oyster.cafe",
            "-f",
            path.to_str().unwrap(),
        ])
        .output()
        .expect("ssh-keygen runs");
    assert!(
        out.status.success(),
        "ssh-keygen failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let public_line = std::fs::read_to_string(dir.join(format!("{name}.pub")))
        .unwrap()
        .trim()
        .to_string();
    (path.to_str().unwrap().to_string(), public_line)
}

fn did_document(signer: &K256Signer, did: &Did, pds: &KnotServiceUrl) -> Vec<u8> {
    let multikey = knot_types::crypto::multikey(0xe7, signer.public_key().as_bytes());
    serde_json::to_vec(&serde_json::json!({
        "id": did.as_str(),
        "alsoKnownAs": ["at://nel.pet"],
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
    .unwrap()
}

fn list_records_body(lines: &[&str]) -> Vec<u8> {
    let records: Vec<_> = lines
        .iter()
        .map(|line| {
            serde_json::json!({
                "value": {
                    "$type": "org.tangled.key.sshKey",
                    "publicKey": line,
                    "name": "laptop",
                    "createdAt": "2026-06-08T00:00:00Z"
                }
            })
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({ "records": records })).unwrap()
}

fn ok_body(body: Vec<u8>) -> HttpResponse {
    HttpResponse {
        status: http::StatusCode::OK,
        headers: http::HeaderMap::new(),
        body: bytes::Bytes::from(body),
    }
}

fn fake_dns() -> impl knot_runtime::DnsTxtResolver {
    FakeDns::new(|name: &str| {
        Ok(match name {
            "_atproto.nel.pet" => vec![format!("did={}", owner())],
            _ => Vec::new(),
        })
    })
}

fn not_found() -> HttpResponse {
    HttpResponse {
        status: http::StatusCode::NOT_FOUND,
        headers: http::HeaderMap::new(),
        body: bytes::Bytes::new(),
    }
}

fn forever() -> knot_index::KeyLease {
    knot_index::KeyTtl::from_secs(u32::MAX.into()).lease_from(UnixSeconds::new(0))
}

fn server_error() -> HttpResponse {
    HttpResponse {
        status: http::StatusCode::INTERNAL_SERVER_ERROR,
        headers: http::HeaderMap::new(),
        body: bytes::Bytes::new(),
    }
}

fn fake_http(published_line: String) -> impl knot_runtime::HttpTransport {
    let signer = K256Signer::generate(&SeededEntropy::new(1));
    let pds = pds_url();
    let repo = Did::new_owned(REPO_DID).unwrap();
    let tid_repo = Did::new_owned(TID_REPO_DID).unwrap();
    let owner = Did::new_owned(OWNER_DID).unwrap();
    FakeHttp::new(move |request| {
        let host = request.url.host_str().unwrap_or_default().to_string();
        let path = request.url.path().to_string();
        let body = if host == pds.authority() {
            list_records_body(&[&published_line])
        } else if path.ends_with(repo.as_str()) {
            did_document(&signer, &repo, &pds)
        } else if path.ends_with(tid_repo.as_str()) {
            did_document(&signer, &tid_repo, &pds)
        } else if path.ends_with(owner.as_str()) {
            did_document(&signer, &owner, &pds)
        } else {
            return Ok(not_found());
        };
        Ok(ok_body(body))
    })
}

#[derive(Default, Clone)]
struct Accounts {
    identities: Arc<Mutex<HashMap<AccountDid, Vec<String>>>>,
    unreachable: Arc<Mutex<HashSet<AccountDid>>>,
    listings: Arc<AtomicUsize>,
}

impl Accounts {
    fn publishing(identities: HashMap<AccountDid, Vec<String>>) -> Self {
        Self {
            identities: Arc::new(Mutex::new(identities)),
            ..Self::default()
        }
    }

    fn unreachable(self, dids: HashSet<AccountDid>) -> Self {
        *self.unreachable.lock().unwrap() = dids;
        self
    }

    fn restore(&self, did: &AccountDid) {
        self.unreachable.lock().unwrap().remove(did);
    }

    fn publish(&self, did: &AccountDid, line: String) {
        self.identities
            .lock()
            .unwrap()
            .entry(did.clone())
            .or_default()
            .push(line);
    }

    fn published_by(&self, did: &AccountDid) -> Vec<String> {
        self.identities
            .lock()
            .unwrap()
            .get(did)
            .cloned()
            .unwrap_or_default()
    }

    fn listings(&self) -> usize {
        self.listings.load(Ordering::SeqCst)
    }
}

fn multi_http(accounts: Accounts) -> impl knot_runtime::HttpTransport {
    let signer = K256Signer::generate(&SeededEntropy::new(77));
    let pds_test = KnotServiceUrl::new("https://pds.test").unwrap();
    FakeHttp::new(move |request| {
        let host = request.url.host_str().unwrap_or_default().to_string();
        if host == "plc.directory" {
            let did = Did::new_owned(request.url.path().trim_start_matches('/'))
                .map(|did| did_document(&signer, &did, &pds_test))
                .unwrap_or_default();
            return Ok(ok_body(did));
        }
        if host == "pds.test" {
            let repo = request
                .url
                .query_pairs()
                .find(|(key, _)| key == "repo")
                .and_then(|(_, value)| AccountDid::new(value).ok());
            accounts.listings.fetch_add(1, Ordering::SeqCst);
            if repo
                .as_ref()
                .is_some_and(|did| accounts.unreachable.lock().unwrap().contains(did))
            {
                return Ok(server_error());
            }
            let lines = repo
                .as_ref()
                .map(|did| accounts.published_by(did))
                .unwrap_or_default();
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            return Ok(ok_body(list_records_body(&refs)));
        }
        Ok(not_found())
    })
}

fn actor_for_seed(seed: u64) -> knot_types::ActorId {
    knot_types::ActorId::from_secp256k1(
        K256Signer::generate(&SeededEntropy::new(seed))
            .public_key()
            .as_bytes(),
    )
}

struct Server {
    _scan: TempDir,
    layout: Layout,
    repo_did: RepoDid,
    lfs: knot_lfs::LfsHandle,
    port: u16,
}

async fn spawn_server(
    published_line: String,
    max_pack_bytes: MaxWireBytes,
) -> (Server, Arc<Index>) {
    spawn_server_with(published_line, max_pack_bytes, true).await
}

async fn spawn_server_with(
    published_line: String,
    max_pack_bytes: MaxWireBytes,
    warm: bool,
) -> (Server, Arc<Index>) {
    let (server, index, _, _, _) = spawn_server_core(
        published_line,
        max_pack_bytes,
        ArchiveLimit::default(),
        warm,
        false,
        None,
    )
    .await;
    (server, index)
}

async fn spawn_server_core(
    published_line: String,
    max_pack_bytes: MaxWireBytes,
    archive_limit: ArchiveLimit,
    warm: bool,
    projection: bool,
    surface: Option<Arc<dyn knot_receive::RefSurface>>,
) -> (
    Server,
    Arc<Index>,
    tokio_util::sync::CancellationToken,
    tokio::task::JoinHandle<()>,
    Option<Arc<knot_events::EventLog<ManualClock>>>,
) {
    let scan = tempfile::tempdir().unwrap();
    let lfs = {
        let lfs_dir = scan.path().join("lfs");
        std::fs::create_dir_all(&lfs_dir).unwrap();
        knot_lfs::LfsHandle::open(
            knot_lfs::LfsStorePath::new(&lfs_dir),
            knot_lfs::LfsSize::new(1 << 30),
            knot_lfs::FreeSpaceFloor::new(0),
        )
        .unwrap()
    };
    let meta_path = scan.path().join("meta");
    Repo::create(&meta_path).unwrap();
    let layout = Layout::new(scan.path().join("repos"));
    let repo_did = repo_did();
    layout.create(&repo_did).unwrap();

    let signer = K256Signer::generate(&SeededEntropy::new(2));
    let meta = Repo::open(&meta_path).unwrap();
    let store = CobStore::new(&meta);
    let home = CobHome::from(&KnotId::new("did:web:nel.pet").unwrap());
    let registry = store
        .create(
            &home,
            &RegistryChange::Register(Registration {
                owner: owner_did(),
                rkey: RepoRkey::new(REPO_NAME).unwrap(),
                name: repo_name(),
                repo: repo_did.clone(),
                created_at: UnixSeconds::new(1),
                policy: knot_types::ContributionPolicy::default(),
                fostered: false,
                retired_at: None,
                visibility: knot_types::Visibility::default(),
                spindle: None,
            }),
            &signer,
            UnixSeconds::new(1),
        )
        .unwrap()
        .object;

    let tid_repo_did = tid_repo_did();
    layout.create(&tid_repo_did).unwrap();
    store
        .update(
            &home,
            registry,
            &RegistryChange::Register(Registration {
                owner: owner_did(),
                rkey: tid_rkey(),
                name: tid_repo_name(),
                repo: tid_repo_did,
                created_at: UnixSeconds::new(2),
                policy: knot_types::ContributionPolicy::default(),
                fostered: false,
                retired_at: None,
                visibility: knot_types::Visibility::default(),
                spindle: None,
            }),
            &signer,
            UnixSeconds::new(2),
        )
        .unwrap();

    let (index, social) = Index::new(meta_path, layout.clone()).split_social();
    let index = Arc::new(index);
    if warm {
        index.rebuild().unwrap();
    }

    let atproto = Arc::new(
        Atproto::new(
            fake_http(published_line),
            ManualClock::new(UnixMicros::new(1_000_000_000)),
            KnotId::new("did:web:nel.pet").unwrap(),
            knot_atproto::PlcDirectory::new(Url::parse("https://plc.directory/").unwrap()).unwrap(),
        )
        .with_dns(Arc::new(fake_dns())),
    );

    let key_dir = scan.path().join("hostkey");
    std::fs::create_dir_all(&key_dir).unwrap();
    let host_key = knot_ssh::load_or_create_host_key(&key_dir.join("host")).unwrap();

    let (xrpc_state, firehose) = if projection {
        let knot = KnotId::new("did:web:nel.pet").unwrap();
        let secrets = Arc::new(
            knot_secrets::SealedStore::open(
                scan.path().join("keys.sealed"),
                &knot_secrets::MasterKey::new([7u8; 32]).unwrap(),
                Box::new(knot_runtime::OsEntropy),
            )
            .unwrap(),
        );
        secrets.ensure(&knot).unwrap();
        let outbox = knot_xrpc::Outbox::open(&scan.path().join("meta"), Default::default());
        let state = Arc::new(knot_xrpc::XrpcState {
            imports: knot_xrpc::imports::ImportQueue::channel().0,
            handover_sessions: Arc::new(knot_xrpc::handover::HandoverSessions::default()),
            repos: knot_acl::Repos::new(layout.clone()),
            index: Arc::clone(&index),
            social: knot_acl::Social::new(social),
            atproto: Arc::clone(&atproto),
            secrets,
            entropy: Arc::new(knot_runtime::OsEntropy),
            invite_codes: Default::default(),
            admins: std::collections::BTreeSet::new(),
            admission: knot_types::AdmissionPolicy::Closed,
            contribution_policy: knot_types::ContributionPolicy::Anyone,
            writes: Arc::new(knot_resource::SubjectLimiter::new(
                knot_resource::RateLimit {
                    burst: knot_xrpc::Burst::literal(1_000),
                    refill: knot_xrpc::RefillMicros::literal(1_000),
                },
            )),
            social_budget: knot_resource::SocialBudgetBytes::new(1 << 28),
            knot_repo: knot_xrpc::knot_repo(&knot).unwrap(),
            knot_did: knot,
            knot_hostname: knot_types::KnotHostname::new("knot.test").unwrap(),
            meta_path: scan.path().join("meta"),
            knot_service_url: knot_types::KnotServiceUrl::new("https://knot.test".to_string())
                .unwrap(),
            limiter: Arc::new(knot_xrpc::PreAuthLimiter::with_config(
                knot_xrpc::LimitConfig::default(),
            )),
            cob_locks: Arc::new(knot_xrpc::CobLocks::default()),
            reservations: Arc::new(knot_xrpc::Reservations::new(
                knot_xrpc::ReservationTtl::new(1_000_000),
                knot_xrpc::PerActorQuota::new(16),
                knot_xrpc::GlobalQuota::new(16),
            )),
            proxy_trust: knot_types::ProxyTrust::default(),
            byte_limits: knot_xrpc::ByteLimits::default(),
            budgets: knot_xrpc::Budgets::default(),
            git_http: Arc::new(knot_runtime::FakeHttp::new(
                |_request: &knot_runtime::HttpRequest| Ok(not_found()),
            )),
            pack_limits: knot_pack::PackLimits::default(),
            service_owner: owner(),
            legacy_admin_secret: None,
            description: Default::default(),
            subscriber_admission: Arc::new(knot_events::SubscriberAdmission::new(
                knot_events::GlobalSubscriberLimit::new(16),
                knot_events::PerPeerSubscriberLimit::new(4),
            )),
            maintenance: knot_maintenance::MaintenanceHandle::disabled(),
            appview: knot_types::AppviewEndpoint::new("https://tangled.test").unwrap(),
            slots: knot_resource::Slots::testing(8),
            lfs: knot_xrpc::LfsWeb::new(knot_acl::Lfs::new(lfs.clone()), 8),
            blobs: Default::default(),
            catalog: Arc::new(knot_messages::Catalog::defaults()),
            firehose: Arc::new(knot_events::EventLog::new(
                ManualClock::new(UnixMicros::new(1_000_000_000)),
                knot_events::ReplayBounds::new(
                    knot_events::ReplayEvents::new(4096).unwrap(),
                    knot_events::ReplayBytes::new(16 << 20).unwrap(),
                ),
            )),
            rkeys: Default::default(),
            outbox,
            syncers: Default::default(),
            notify: knot_xrpc::notify::NotifyQueue::channel(&Default::default()).0,
        });
        let firehose = Arc::clone(&state.firehose);
        (Some(state), Some(firehose))
    } else {
        (None, None)
    };
    let base = knot_ssh::SshState::new(knot_ssh::SshConfig {
        repos: knot_acl::Repos::new(layout.clone()),
        index: Arc::clone(&index),
        atproto,
        knot_actor: actor_for_seed(1),
        hostname: knot_types::KnotHostname::new("knot.test").unwrap(),
        appview: knot_types::AppviewEndpoint::new("https://tangled.test").unwrap(),
        admins: std::collections::BTreeSet::new(),
        admission: knot_types::AdmissionPolicy::Closed,
        max_pack_bytes,
        archive_limit,
        lfs: lfs.clone(),
        lfs_max_transfers: 2,
        max_inflight_per_peer: 4,
    });
    let base = match (surface, xrpc_state) {
        (Some(surface), _) => base.with_ref_surface(surface),
        (None, Some(xrpc)) => {
            base.with_ref_surface(Arc::new(knot_xrpc::RefProjection { state: xrpc }))
        }
        (None, None) => base,
    };
    let state = Arc::new(base);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let shutdown = tokio_util::sync::CancellationToken::new();
    let serve_task = tokio::spawn({
        let shutdown = shutdown.clone();
        async move {
            let _ = knot_ssh::serve_drained(listener, host_key, state, shutdown).await;
        }
    });

    (
        Server {
            _scan: scan,
            layout,
            repo_did,
            lfs,
            port,
        },
        index,
        shutdown,
        serve_task,
        firehose,
    )
}

fn ssh_command(key_path: &str) -> String {
    format!("ssh -i {key_path} {UNSHARED_SSH}")
}

async fn git_ssh(cwd: &Path, key: &str, args: &[&str]) -> (bool, String) {
    let ssh = ssh_command(key);
    let cwd = cwd.to_path_buf();
    let owned: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    tokio::task::spawn_blocking(move || {
        let argv: Vec<&str> = owned.iter().map(String::as_str).collect();
        git(&cwd, &[("GIT_SSH_COMMAND", &ssh)], &argv)
    })
    .await
    .unwrap()
}

async fn push(work: &Path, url: &str, key: &str, refspecs: &[&str]) -> (bool, String) {
    let args: Vec<&str> = std::iter::once("push")
        .chain(std::iter::once(url))
        .chain(refspecs.iter().copied())
        .collect();
    git_ssh(work, key, &args).await
}

async fn clone(url: &str, key: &str, dest: &Path) -> (bool, String) {
    git_ssh(
        Path::new("/tmp"),
        key,
        &["clone", "-q", url, dest.to_str().unwrap()],
    )
    .await
}

fn seed_work(work: &Path) -> String {
    std::fs::create_dir_all(work).unwrap();
    git(work, &[], &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("README.md"), "hello over ssh\n").unwrap();
    git(work, &[], &["add", "-A"]);
    git(work, &[], &["commit", "-q", "-m", "initial"]);
    let (ok, head) = git(work, &[], &["rev-parse", "HEAD"]);
    assert!(ok);
    head.trim().to_string()
}

fn seed_commits(work: &Path, count: usize) {
    std::fs::create_dir_all(work).unwrap();
    git(work, &[], &["init", "-q", "-b", "main"]);
    (0..count).for_each(|i| {
        std::fs::write(work.join("log.txt"), format!("line {i}\n")).unwrap();
        git(work, &[], &["add", "-A"]);
        git(work, &[], &["commit", "-q", "-m", &format!("c{i}")]);
    });
}

fn seed_cob(
    work: &Path,
    signer_seed: u64,
    subject: &AccountDid,
    home: &CobHome,
) -> (Oid, String, String) {
    let repo = Repo::open(work).unwrap();
    let signer = K256Signer::generate(&SeededEntropy::new(signer_seed));
    let created = CobStore::new(&repo)
        .create(
            home,
            &MembersChange::Add(Grant {
                subject: subject.clone(),
                added_by: owner(),
                created_at: UnixSeconds::new(1),
            }),
            &signer,
            UnixSeconds::new(1),
        )
        .unwrap();
    let cob_ref = format!(
        "refs/cobs/org.tangled.knot.member/{}",
        created.object.oid().to_hex()
    );
    let spec = format!("{cob_ref}:{cob_ref}");
    (created.tip.oid(), cob_ref, spec)
}

fn main_tip(layout: &Layout, repo: &RepoDid) -> Option<Oid> {
    layout
        .open(repo)
        .unwrap()
        .find_ref(&RefName::new("refs/heads/main").unwrap())
        .unwrap()
}

fn ref_names(server: &Server) -> Vec<String> {
    server
        .layout
        .open(&server.repo_did)
        .unwrap()
        .references()
        .unwrap()
        .iter()
        .map(|record| record.name.as_str().to_string())
        .collect()
}

struct Fixture {
    scratch: TempDir,
    server: Server,
    index: Arc<Index>,
    key_path: String,
    url: String,
    work: PathBuf,
}

async fn fixture() -> Fixture {
    fixture_with_archive_limit(ArchiveLimit::default()).await
}

async fn fixture_with_archive_limit(archive_limit: ArchiveLimit) -> Fixture {
    let scratch = tempfile::tempdir().unwrap();
    let (key_path, public_line) = keygen(scratch.path(), "client");
    let (server, index, _, _, _) = spawn_server_core(
        public_line,
        MaxWireBytes::new(1 << 30),
        archive_limit,
        true,
        false,
        None,
    )
    .await;
    let url = format!(
        "ssh://git@127.0.0.1:{}/{}/{}",
        server.port,
        owner(),
        repo_name()
    );
    let work = scratch.path().join("work");
    Fixture {
        scratch,
        server,
        index,
        key_path,
        url,
        work,
    }
}

fn fetch_main_exit(clone_dir: &Path, ssh: &str, extra_git: &[&str]) -> Option<i32> {
    let mut args = vec!["-k", "3", "20", "git"];
    args.extend_from_slice(extra_git);
    args.extend_from_slice(&["fetch", "origin", "main"]);
    Command::new("timeout")
        .args(&args)
        .current_dir(clone_dir)
        .env("GIT_SSH_COMMAND", ssh)
        .status()
        .expect("timeout/git runs")
        .code()
}

async fn incremental_fetch_exit(
    seed_count: usize,
    extra_git: &'static [&'static str],
) -> Option<i32> {
    let scratch = tempfile::tempdir().unwrap();
    let (key_path, public_line) = keygen(scratch.path(), "client");
    let (server, _index) = spawn_server(public_line, MaxWireBytes::new(1 << 30)).await;
    let url = format!(
        "ssh://git@127.0.0.1:{}/{}/{}",
        server.port,
        owner(),
        repo_name()
    );

    let work = scratch.path().join("work");
    seed_commits(&work, seed_count);
    let (ok, out) = push(&work, &url, &key_path, &["main"]).await;
    assert!(ok, "seeding push must land:\n{out}");

    let clone_dir = scratch.path().join("clone");
    let (ok, out) = clone(&url, &key_path, &clone_dir).await;
    assert!(ok, "clone over ssh must succeed:\n{out}");

    git(
        &work,
        &[],
        &["commit", "-q", "--allow-empty", "-m", "advance"],
    );
    let (ok, out) = push(&work, &url, &key_path, &["main"]).await;
    assert!(ok, "advancing server tip must succeed:\n{out}");

    let ssh = ssh_command(&key_path);
    let exit = tokio::task::spawn_blocking(move || fetch_main_exit(&clone_dir, &ssh, extra_git))
        .await
        .unwrap();
    drop(server);
    exit
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn incremental_fetch_over_ssh_completes() {
    let cases: [(&'static [&'static str], &str); 2] = [
        (
            &["-c", "protocol.version=0"],
            "diverged v0 fetch sends more than 32 haves and blocks on an ACK/NAK. Upload loop \
             answers each have-batch flush with a NAK instead of waiting for done, so it never \
             hangs",
        ),
        (
            &[],
            "git forwards GIT_PROTOCOL over ssh, so default fetch path negotiates with the v2 loop",
        ),
    ];
    futures::stream::iter(cases)
        .for_each(|(extra, rationale)| async move {
            assert_eq!(
                incremental_fetch_exit(50, extra).await,
                Some(0),
                "{rationale}"
            );
        })
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn addressing_variants_land_for_rkey_and_tid_repos() {
    let fx = fixture().await;
    let head = seed_work(&fx.work);
    let head_oid = Oid::from_hex(&head).unwrap();
    let port = fx.server.port;
    let tid_target = tid_repo_did();
    let rkey_variants = [
        format!("ssh://git@127.0.0.1:{port}/{}/{}", owner(), repo_name()),
        format!("ssh://git@127.0.0.1:{port}/{}/{}.git", owner(), repo_name()),
        format!("ssh://git@127.0.0.1:{port}/nel.pet/{}", repo_name()),
        format!("ssh://git@127.0.0.1:{port}/{}", repo_did()),
    ];
    let tid_variants = [
        format!("ssh://git@127.0.0.1:{port}/{}/{}", owner(), tid_repo_name()),
        format!(
            "ssh://git@127.0.0.1:{port}/{}/{}.git",
            owner(),
            tid_repo_name()
        ),
        format!("ssh://git@127.0.0.1:{port}/nel.pet/{}", tid_repo_name()),
        format!("ssh://git@127.0.0.1:{port}/{}/{}", owner(), tid_rkey()),
    ];
    let fx = &fx;
    let rkey_target = &fx.server.repo_did;
    futures::stream::iter(rkey_variants)
        .for_each(|url| async move {
            let (ok, out) = push(&fx.work, &url, &fx.key_path, &["main"]).await;
            assert!(ok, "addressing {url} must resolve and push:\n{out}");
            assert_eq!(
                main_tip(&fx.server.layout, rkey_target),
                Some(head_oid),
                "{url}: pushed commit must be the repository's main tip"
            );
        })
        .await;
    let tid_target = &tid_target;
    futures::stream::iter(tid_variants)
        .for_each(|url| async move {
            let (ok, out) = push(&fx.work, &url, &fx.key_path, &["main"]).await;
            assert!(
                ok,
                "a PDS-minted record key leaves the display name as the only human \
                 path, so {url} must resolve and push:\n{out}"
            );
            assert_eq!(
                main_tip(&fx.server.layout, tid_target),
                Some(head_oid),
                "{url}: pushed commit must be that repository's main tip"
            );
        })
        .await;

    let (ok, out) = push(
        &fx.work,
        &format!("ssh://git@127.0.0.1:{port}/{}/whelk", owner()),
        &fx.key_path,
        &["main"],
    )
    .await;
    assert!(
        !ok,
        "a segment that matches no record key and no name stays unresolvable:\n{out}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_while_the_index_is_warming_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let (key_path, public_line) = keygen(scratch.path(), "client");
    let (server, _index) = spawn_server_with(public_line, MaxWireBytes::new(1 << 30), false).await;
    let url = format!(
        "ssh://git@127.0.0.1:{}/{}/{}",
        server.port,
        owner(),
        repo_name()
    );

    let work = scratch.path().join("work");
    seed_work(&work);
    let (ok, out) = push(&work, &url, &key_path, &["main"]).await;
    assert!(
        !ok,
        "warming index must fail closed at the SSH boundary:\n{out}"
    );
    assert_eq!(
        main_tip(&server.layout, &server.repo_did),
        None,
        "no ref lands while index is warming"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unresolvable_targets_refused() {
    let fx = fixture().await;
    seed_work(&fx.work);
    let port = fx.server.port;

    let bad_name = format!("ssh://git@127.0.0.1:{port}/{}/conch", owner());
    let (ok, out) = push(&fx.work, &bad_name, &fx.key_path, &["main"]).await;
    assert!(
        !ok,
        "owner/name with no registry entry must be rejected, not silently routed:\n{out}"
    );

    fx.server
        .layout
        .create(&RepoDid::new("did:plc:clam").unwrap())
        .unwrap();
    let ghost_url = format!("ssh://git@127.0.0.1:{port}/did:plc:clam");
    let dest = fx.scratch.path().join("ghost");
    let (ok, out) = clone(&ghost_url, &fx.key_path, &dest).await;
    assert!(
        !ok,
        "repo present on disk but absent from registry mustn't be served by bare DID:\n{out}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_authorized_push_over_ssh_succeeds_and_a_clone_reads_it_back() {
    let fx = fixture().await;
    let head = seed_work(&fx.work);

    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["main"]).await;
    assert!(ok, "authorized push over ssh must succeed:\n{out}");
    assert_eq!(
        main_tip(&fx.server.layout, &fx.server.repo_did),
        Some(Oid::from_hex(&head).unwrap()),
        "pushed commit must be the repository's main tip"
    );

    let clone_dir = fx.scratch.path().join("clone");
    let (ok, out) = clone(&fx.url, &fx.key_path, &clone_dir).await;
    assert!(ok, "clone over ssh must succeed:\n{out}");
    assert!(
        clone_dir.join("README.md").exists(),
        "clone must check out the pushed file"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_requesting_ssh_compression_clones_an_incompressible_pack() {
    let fx = fixture().await;
    std::fs::create_dir_all(&fx.work).unwrap();
    git(&fx.work, &[], &["init", "-q", "-b", "main"]);
    let mut state = 0x9e3779b97f4a7c15u64;
    let payload: Vec<u8> = std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state.to_le_bytes()
    })
    .take(32 * 1024)
    .flatten()
    .collect();
    std::fs::write(fx.work.join("noise.bin"), &payload).unwrap();
    git(&fx.work, &[], &["add", "-A"]);
    git(&fx.work, &[], &["commit", "-q", "-m", "noise"]);

    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["main"]).await;
    assert!(ok, "push must succeed:\n{out}");

    let dest = fx.scratch.path().join("compressed-clone");
    let ssh = format!("{} -o Compression=yes", ssh_command(&fx.key_path));
    let url = fx.url.clone();
    let dest_arg = dest.to_str().unwrap().to_string();
    let (ok, out) = tokio::task::spawn_blocking(move || {
        git(
            Path::new("/tmp"),
            &[("GIT_SSH_COMMAND", &ssh)],
            &["clone", "-q", &url, &dest_arg],
        )
    })
    .await
    .unwrap();
    assert!(
        ok,
        "clone with ssh compression requested must succeed:\n{out}"
    );
    assert_eq!(std::fs::read(dest.join("noise.bin")).unwrap(), payload);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_oversized_push_is_refused_at_the_ssh_boundary() {
    let scratch = tempfile::tempdir().unwrap();
    let (key_path, public_line) = keygen(scratch.path(), "client");
    let (server, _index) = spawn_server(public_line, MaxWireBytes::new(64)).await;
    let url = format!(
        "ssh://git@127.0.0.1:{}/{}/{}",
        server.port,
        owner(),
        repo_name()
    );

    let work = scratch.path().join("work");
    seed_work(&work);
    let (ok, out) = push(&work, &url, &key_path, &["main"]).await;
    assert!(
        !ok,
        "push larger than the configured limit must be refused:\n{out}"
    );
    assert!(
        ref_names(&server).is_empty(),
        "oversized push mustn't land any ref"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_up_to_date_push_over_ssh_is_accepted() {
    let fx = fixture().await;
    seed_work(&fx.work);

    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["main"]).await;
    assert!(ok, "first push must land:\n{out}");

    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["main"]).await;
    assert!(
        ok,
        "up-to-date no-op push must succeed instead of failing with a stream error:\n{out}"
    );
    assert!(
        out.contains("up-to-date") || out.contains("up to date"),
        "git must report branch is up to date:\n{out}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_denied_push_over_ssh_leaves_no_objects_in_the_live_odb() {
    let scratch = tempfile::tempdir().unwrap();
    let (_registered_path, registered_line) = keygen(scratch.path(), "registered");
    let (attacker_path, _attacker_line) = keygen(scratch.path(), "attacker");
    let (server, _index) = spawn_server(registered_line, MaxWireBytes::new(1 << 30)).await;
    let url = format!(
        "ssh://git@127.0.0.1:{}/{}/{}",
        server.port,
        owner(),
        repo_name()
    );

    let work = scratch.path().join("work");
    let head = seed_work(&work);
    let (ok, out) = push(&work, &url, &attacker_path, &["main"]).await;
    assert!(!ok, "unauthorized push must be rejected:\n{out}");

    let repo = server.layout.open(&server.repo_did).unwrap();
    assert!(
        repo.references().unwrap().is_empty(),
        "denied push must create no ref"
    );
    assert!(
        !repo.contains(Oid::from_hex(&head).unwrap()),
        "denied push must migrate no objects into the live odb"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ref_namespace_policy() {
    let fx = fixture().await;
    seed_work(&fx.work);

    for (spec, names_itself) in [
        ("main:refs/hidden/feature/main", "refs/hidden/* is reserved"),
        ("main:refs/atproto/commit", "atproto commit chain"),
        (
            "main:refs/cob-checkpoints/org.tangled.knot.member/beef",
            "knot-written collaborative-object snapshots",
        ),
    ] {
        let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &[spec]).await;
        assert!(
            !ok,
            "the ssh path screens namespaces too, so {spec} must be refused:\n{out}"
        );
        assert!(
            out.contains(names_itself),
            "git must show the pusher which namespace refused {spec}:\n{out}"
        );
        assert!(
            ref_names(&fx.server).is_empty(),
            "a push refused by policy must leave the ref store empty"
        );
    }

    let (ok, out) = push(
        &fx.work,
        &fx.url,
        &fx.key_path,
        &["main:refs/notes/commits"],
    )
    .await;
    assert!(
        ok,
        "push to any non-reserved namespace must be accepted:\n{out}"
    );
    assert!(
        ref_names(&fx.server)
            .iter()
            .any(|name| name == "refs/notes/commits"),
        "pushed ref must land"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cob_ref_guard_lifecycle() {
    let fx = fixture().await;
    seed_work(&fx.work);
    let home = CobHome::from(&repo_did());
    let foreign = CobHome::from(&RepoDid::new("did:plc:whelk").unwrap());

    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["main"]).await;
    assert!(ok, "head must land for the advertisement check:\n{out}");

    let (owned_tip, owned_ref, owned_spec) = seed_cob(
        &fx.work,
        1,
        &AccountDid::new("did:plc:limpet").unwrap(),
        &home,
    );
    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &[owned_spec.as_str()]).await;
    assert!(
        ok,
        "COB ref signed by the repository key must verify and land over ssh:\n{out}"
    );

    let (_forged_tip, forged_ref, forged_spec) = seed_cob(
        &fx.work,
        9,
        &AccountDid::new("did:plc:whelk").unwrap(),
        &home,
    );
    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &[forged_spec.as_str()]).await;
    assert!(
        !ok,
        "COB ref signed by a stranger must be refused at the receive boundary:\n{out}"
    );

    let (_transplant_tip, transplant_ref, transplant_spec) = seed_cob(
        &fx.work,
        1,
        &AccountDid::new("did:plc:mussel").unwrap(),
        &foreign,
    );
    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &[transplant_spec.as_str()]).await;
    assert!(
        !ok,
        "same key signing for another repo's home must be refused on transplant:\n{out}"
    );

    let landed = ref_names(&fx.server);
    assert!(
        landed.contains(&owned_ref),
        "owner-signed COB ref must be stored: {landed:?}"
    );
    assert!(
        !landed.contains(&forged_ref),
        "stranger-signed COB ref must be absent: {landed:?}"
    );
    assert!(
        !landed.contains(&transplant_ref),
        "transplanted COB ref must be absent: {landed:?}"
    );

    let cob_name = RefName::new(&owned_ref).unwrap();
    let del = format!(":{owned_ref}");
    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &[del.as_str()]).await;
    assert!(!ok, "deleting a COB ref must be refused:\n{out}");
    assert!(
        out.contains("append-only"),
        "rejection must name the append-only rule:\n{out}"
    );
    assert!(
        ref_names(&fx.server).contains(&owned_ref),
        "COB ref must survive the refused delete"
    );

    let repo = Repo::open(&fx.work).unwrap();
    CobStore::new(&repo)
        .update(
            &home,
            knot_types::CobId::new(owned_tip),
            &MembersChange::Add(Grant {
                subject: AccountDid::new("did:plc:bailey").unwrap(),
                added_by: owner(),
                created_at: UnixSeconds::new(2),
            }),
            &K256Signer::generate(&SeededEntropy::new(1)),
            UnixSeconds::new(2),
        )
        .unwrap();
    assert_ne!(
        repo.find_ref(&cob_name).unwrap(),
        Some(owned_tip),
        "local COB ref now points at a new, equally valid tip"
    );
    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &[owned_spec.as_str()]).await;
    assert!(
        !ok,
        "re-pushing a moved COB ref must be refused instead of silently clobbered:\n{out}"
    );
    assert_eq!(
        fx.server
            .layout
            .open(&fx.server.repo_did)
            .unwrap()
            .find_ref(&cob_name)
            .unwrap(),
        Some(owned_tip),
        "live COB ref must still point at the original tip"
    );

    let (ok, advert) = git_ssh(Path::new("/tmp"), &fx.key_path, &["ls-remote", &fx.url]).await;
    assert!(ok, "ls-remote over ssh must succeed:\n{advert}");
    assert!(
        advert.contains("refs/heads/main"),
        "head must be advertised:\n{advert}"
    );
    assert!(
        !advert.contains("refs/cobs/"),
        "no refs/cobs/* may leak into the ssh advertisement:\n{advert}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_filled_key_set_refuses_an_unregistered_key_and_an_acl_write_reopens_the_check() {
    let fx = fixture().await;
    let head = seed_work(&fx.work);
    let head_oid = Oid::from_hex(&head).unwrap();

    fx.index.keys().mark_ready(fx.index.grant_generation());
    fx.index.refresh_members().unwrap();
    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["main"]).await;
    assert!(
        ok,
        "a grant written after the key set was read must reopen the check, or whoever it \
         grants is refused at the handshake until the next fill pass:\n{out}"
    );
    assert_eq!(
        main_tip(&fx.server.layout, &fx.server.repo_did),
        Some(head_oid)
    );

    fx.index.keys().record(
        &owner(),
        vec![knot_types::OfferedKey::from_bytes(registered_blob(&fx))],
        forever(),
    );
    fx.index.keys().mark_ready(fx.index.grant_generation());

    let (unregistered_path, _unregistered_line) = keygen(fx.scratch.path(), "unregistered");
    let two_ids = format!(
        "ssh -i {unregistered_path} -i {} {UNSHARED_SSH}",
        fx.key_path
    );
    let (ok, out) = {
        let (work, url) = (fx.work.clone(), fx.url.clone());
        tokio::task::spawn_blocking(move || {
            git(
                &work,
                &[("GIT_SSH_COMMAND", &two_ids)],
                &["push", "-q", &url, "main:refs/heads/second"],
            )
        })
        .await
        .unwrap()
    };
    assert!(
        ok,
        "a filled key set refuses the unregistered key, so the client offers its registered key \
         without the url identifying anybody:\n{out}"
    );
    assert_eq!(
        fx.server
            .layout
            .open(&fx.server.repo_did)
            .unwrap()
            .find_ref(&RefName::new("refs/heads/second").unwrap())
            .unwrap(),
        Some(head_oid)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn key_recognition_edge_cases() {
    let fx = fixture().await;
    let head = seed_work(&fx.work);
    let head_oid = Oid::from_hex(&head).unwrap();

    let (unregistered_path, _unregistered_line) = keygen(fx.scratch.path(), "unregistered");
    let two_ids = format!(
        "ssh -i {unregistered_path} -i {} {UNSHARED_SSH}",
        fx.key_path
    );
    let (ok, out) = {
        let (work, url) = (fx.work.clone(), fx.url.clone());
        tokio::task::spawn_blocking(move || {
            git(
                &work,
                &[("GIT_SSH_COMMAND", &two_ids)],
                &["push", "-q", &url, "main"],
            )
        })
        .await
        .unwrap()
    };
    assert!(
        !ok,
        "with the key set still filling, the push is checked against whichever key the client \
         offers first:\n{out}"
    );
    assert!(
        out.contains("@nel.pet"),
        "refusal lists who may push, so the pusher knows which key to offer:\n{out}"
    );
    assert!(
        out.contains("IdentitiesOnly"),
        "refusal states how a multi-key client can offer its registered key:\n{out}"
    );
    assert_eq!(
        main_tip(&fx.server.layout, &fx.server.repo_did),
        None,
        "the refused push leaves the repo empty"
    );

    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["main"]).await;
    assert!(ok, "offering only the registered key must succeed:\n{out}");
    assert_eq!(
        main_tip(&fx.server.layout, &fx.server.repo_did),
        Some(head_oid)
    );

    let blob = russh::keys::ssh_key::PublicKey::from_openssh(
        &std::fs::read_to_string(fx.scratch.path().join("client.pub")).unwrap(),
    )
    .unwrap()
    .to_bytes()
    .unwrap();
    fx.index.keys().record(
        &AccountDid::new("did:plc:cuttle").unwrap(),
        vec![knot_types::OfferedKey::from_bytes(blob)],
        forever(),
    );
    let (ok, out) = push(
        &fx.work,
        &fx.url,
        &fx.key_path,
        &["main:refs/heads/squat-check"],
    )
    .await;
    assert!(
        ok,
        "stranger who published the owner's key mustn't deny the owner's push:\n{out}"
    );
    assert_eq!(
        fx.server
            .layout
            .open(&fx.server.repo_did)
            .unwrap()
            .find_ref(&RefName::new("refs/heads/squat-check").unwrap())
            .unwrap(),
        Some(head_oid)
    );
}

#[test]
fn a_group_or_other_readable_host_key_is_refused_on_load() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("host");
    knot_ssh::load_or_create_host_key(&path).unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600,
        "freshly created host key is 0600"
    );

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let refused = knot_ssh::load_or_create_host_key(&path);
    assert!(
        matches!(refused, Err(knot_ssh::SshError::HostKey { .. })),
        "world-readable existing host key must be refused on load: {refused:?}"
    );
}

async fn launch(host_key_dir: &Path, layout: Layout, index: Arc<Index>, accounts: Accounts) -> u16 {
    let atproto = Arc::new(Atproto::new(
        multi_http(accounts),
        ManualClock::new(UnixMicros::new(1_000_000_000)),
        KnotId::new("did:web:nel.pet").unwrap(),
        knot_atproto::PlcDirectory::new(Url::parse("https://plc.directory/").unwrap()).unwrap(),
    ));
    std::fs::create_dir_all(host_key_dir).unwrap();
    let host_key = knot_ssh::load_or_create_host_key(&host_key_dir.join("host")).unwrap();
    let lfs = {
        let lfs_dir = host_key_dir.join("lfs");
        std::fs::create_dir_all(&lfs_dir).unwrap();
        knot_lfs::LfsHandle::open(
            knot_lfs::LfsStorePath::new(&lfs_dir),
            knot_lfs::LfsSize::new(64 * 1024 * 1024),
            knot_lfs::FreeSpaceFloor::new(0),
        )
        .unwrap()
    };
    let state = Arc::new(knot_ssh::SshState::new(knot_ssh::SshConfig {
        repos: knot_acl::Repos::new(layout),
        index,
        atproto,
        knot_actor: actor_for_seed(77),
        hostname: knot_types::KnotHostname::new("knot.test").unwrap(),
        appview: knot_types::AppviewEndpoint::new("https://tangled.test").unwrap(),
        admins: std::collections::BTreeSet::new(),
        admission: knot_types::AdmissionPolicy::Closed,
        max_pack_bytes: MaxWireBytes::new(1 << 30),
        archive_limit: ArchiveLimit::default(),
        lfs,
        lfs_max_transfers: 2,
        max_inflight_per_peer: 4,
    }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = knot_ssh::serve_on_socket(listener, host_key, state).await;
    });
    port
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_handle_in_the_url_identifies_a_visitor_and_lets_a_multi_key_client_find_its_key() {
    let fx = fixture().await;
    let head = seed_work(&fx.work);
    let head_oid = Oid::from_hex(&head).unwrap();

    let port = fx.server.port;
    let greeted_key = fx.key_path.clone();
    let (_ok, out) =
        tokio::task::spawn_blocking(move || ssh_bare_as(&greeted_key, "nel.pet", port))
            .await
            .unwrap();
    assert!(
        out.contains("@nel.pet"),
        "an asserted handle identifies the visitor on first contact, with an empty cache:\n{out}"
    );

    let (unregistered_path, _unregistered_line) = keygen(fx.scratch.path(), "unregistered");
    let two_ids = format!(
        "ssh -i {unregistered_path} -i {} {UNSHARED_SSH}",
        fx.key_path
    );
    let identified = format!("ssh://nel.pet@127.0.0.1:{}/{}", fx.server.port, repo_did());
    let (ok, out) = {
        let (work, url) = (fx.work.clone(), identified.clone());
        tokio::task::spawn_blocking(move || {
            git(
                &work,
                &[("GIT_SSH_COMMAND", &two_ids)],
                &["push", "-q", &url, "main"],
            )
        })
        .await
        .unwrap()
    };
    assert!(
        ok,
        "a handle in the url lets the knot refuse the unregistered key so the client offers the \
         next key:\n{out}"
    );
    assert_eq!(
        main_tip(&fx.server.layout, &fx.server.repo_did),
        Some(head_oid)
    );
    assert_eq!(
        fx.index.owner_of_key(
            &knot_types::OfferedKey::from_bytes(registered_blob(&fx)),
            UnixSeconds::new(0),
        ),
        Resolved::Ready(None),
        "an asserted handle is whatever the client typed, so the keys read for it mustn't enter \
         the set, or anyone can fill the key budget by asserting handles"
    );
}

// every miss spends a lookup token, and with the clock frozen the budget never refills
const LOOKUP_BURST: usize = 8;

struct Drained {
    scratch: TempDir,
    layout: Layout,
    repo_did: RepoDid,
    accounts: Accounts,
    port: u16,
    owner_key: String,
    late_key: String,
}

// git mangles a did's colons in an ssh url, so the user goes in through -l instead
async fn push_as(work: &Path, fx: &Drained, user: &AccountDid, key: &str) -> (bool, String) {
    let ssh = format!("ssh -i {key} -l {user} {UNSHARED_SSH}");
    let url = format!("ssh://127.0.0.1:{}/{}", fx.port, fx.repo_did);
    let work = work.to_path_buf();
    tokio::task::spawn_blocking(move || {
        git(&work, &[("GIT_SSH_COMMAND", &ssh)], &["push", &url, "main"])
    })
    .await
    .unwrap()
}

fn late_did() -> AccountDid {
    AccountDid::new("did:plc:late").unwrap()
}

// the owner's keys get cached, then other accounts use up the peer's budget. the key set
// doesn't have either published key, so a push can only get in through its claim
async fn drained_peer() -> Drained {
    let scratch = tempfile::tempdir().unwrap();
    let (owner_key, owner_line) = keygen(scratch.path(), "owner");
    let (late_key, late_line) = keygen(scratch.path(), "late");
    let (_, other_line) = keygen(scratch.path(), "other");
    let (layout, repo_did, index) = registered_index(&scratch, knot_index::KeyBudget::DEFAULT);
    let other_blob = russh::keys::ssh_key::PublicKey::from_openssh(&other_line)
        .unwrap()
        .to_bytes()
        .unwrap();
    index.keys().record(
        &owner(),
        vec![knot_types::OfferedKey::from_bytes(other_blob)],
        forever(),
    );
    index.keys().mark_ready(index.grant_generation());

    let accounts = Accounts::publishing(HashMap::from([
        (owner(), vec![owner_line]),
        (late_did(), vec![late_line]),
    ]));
    let port = launch(
        &scratch.path().join("hostkey"),
        layout.clone(),
        Arc::clone(&index),
        accounts.clone(),
    )
    .await;
    let mut users = vec![owner().to_string()];
    users.extend((0..LOOKUP_BURST).map(|n| format!("did:plc:stranger{n}")));
    for user in users {
        let key = owner_key.clone();
        tokio::task::spawn_blocking(move || ssh_bare_as(&key, &user, port))
            .await
            .unwrap();
    }
    Drained {
        scratch,
        layout,
        repo_did,
        accounts,
        port,
        owner_key,
        late_key,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cached_claim_still_pushes_when_the_lookup_budget_is_empty() {
    let fx = drained_peer().await;
    let before = fx.accounts.listings();

    let work = fx.scratch.path().join("work");
    let head = seed_work(&work);
    let (ok, out) = push_as(&work, &fx, &owner(), &fx.owner_key).await;
    assert!(
        ok,
        "the owner's keys are cached, so the claim needs no lookup and no token, and an empty \
         budget mustn't refuse a key the key set hasn't indexed yet:\n{out}"
    );
    assert_eq!(
        main_tip(&fx.layout, &fx.repo_did),
        Some(Oid::from_hex(&head).unwrap())
    );
    assert_eq!(
        fx.accounts.listings(),
        before,
        "a cache hit must not reach the pds"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_uncached_claim_over_budget_is_refused_without_a_lookup() {
    let fx = drained_peer().await;
    let before = fx.accounts.listings();

    let work = fx.scratch.path().join("work");
    seed_work(&work);
    let (ok, out) = push_as(&work, &fx, &late_did(), &fx.late_key).await;
    assert!(
        !ok,
        "a claim that would need a lookup the budget can't pay for mustn't be answered:\n{out}"
    );
    assert_eq!(
        fx.accounts.listings(),
        before,
        "an over-budget peer must not get a lookup"
    );
}

fn registered_blob(fx: &Fixture) -> Vec<u8> {
    russh::keys::ssh_key::PublicKey::from_openssh(
        &std::fs::read_to_string(fx.scratch.path().join("client.pub")).unwrap(),
    )
    .unwrap()
    .to_bytes()
    .unwrap()
}

fn registered_index(
    scratch: &TempDir,
    budget: knot_index::KeyBudget,
) -> (Layout, RepoDid, Arc<Index>) {
    let meta_path = scratch.path().join("meta");
    Repo::create(&meta_path).unwrap();
    let layout = Layout::new(scratch.path().join("repos"));
    let repo_did = repo_did();
    layout.create(&repo_did).unwrap();

    let signer = K256Signer::generate(&SeededEntropy::new(2));
    let meta = Repo::open(&meta_path).unwrap();
    CobStore::new(&meta)
        .create(
            &CobHome::from(&KnotId::new("did:web:nel.pet").unwrap()),
            &RegistryChange::Register(Registration {
                owner: owner_did(),
                rkey: RepoRkey::new(REPO_NAME).unwrap(),
                name: repo_name(),
                repo: repo_did.clone(),
                created_at: UnixSeconds::new(1),
                policy: knot_types::ContributionPolicy::default(),
                fostered: false,
                retired_at: None,
                visibility: knot_types::Visibility::default(),
                spindle: None,
            }),
            &signer,
            UnixSeconds::new(1),
        )
        .unwrap();

    let index = Arc::new(Index::with_key_budget(meta_path, layout.clone(), budget));
    index.rebuild().unwrap();
    index.warm_collaborators();
    (layout, repo_did, index)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unreachable_pds_reads_as_transient_and_its_keys_get_in_once_it_recovers() {
    let scratch = tempfile::tempdir().unwrap();
    let (stale_key, stale_line) = keygen(scratch.path(), "stale");
    let (fresh_key, fresh_line) = keygen(scratch.path(), "fresh");
    let (layout, repo_did, index) = registered_index(&scratch, knot_index::KeyBudget::DEFAULT);

    let accounts = Accounts::publishing(HashMap::from([(owner(), vec![stale_line])]))
        .unreachable(HashSet::from([owner()]));
    let port = launch(
        &scratch.path().join("hostkey"),
        layout.clone(),
        Arc::clone(&index),
        accounts.clone(),
    )
    .await;
    let url = format!("ssh://git@127.0.0.1:{port}/{}", repo_did);

    let work = scratch.path().join("work");
    let head = seed_work(&work);
    let (ok, out) = push(&work, &url, &stale_key, &["main"]).await;
    assert!(
        !ok,
        "a push mustn't be accepted while the owner's records are unreadable:\n{out}"
    );
    assert!(
        out.contains("retry shortly"),
        "an unreadable PDS must read as transient:\n{out}"
    );
    assert!(
        !out.contains("doesn't match"),
        "a transient failure mustn't be reported to the pusher as a wrong key:\n{out}"
    );
    assert_eq!(
        main_tip(&layout, &repo_did),
        None,
        "the refused push leaves the repo empty"
    );

    accounts.restore(&owner());
    let (ok, out) = push(&work, &url, &stale_key, &["main"]).await;
    assert!(
        ok,
        "the key the owner publishes must push once its PDS answers again:\n{out}"
    );

    accounts.publish(&owner(), fresh_line);
    let (ok, out) = push(&work, &url, &fresh_key, &["main", "--force"]).await;
    assert!(
        ok,
        "a key the owner published after the knot last read the account must get in on the next \
         push, or publishing a second key locks its owner out until a fill pass catches up:\n{out}"
    );
    assert_eq!(
        main_tip(&layout, &repo_did),
        Some(Oid::from_hex(&head).unwrap())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_the_budget_couldnt_fit_still_clears_the_handshake_and_pushes() {
    let scratch = tempfile::tempdir().unwrap();
    let (owner_key, owner_line) = keygen(scratch.path(), "owner");
    let (layout, repo_did, index) =
        registered_index(&scratch, knot_index::KeyBudget::from_bytes(200));

    let blob = russh::keys::ssh_key::PublicKey::from_openssh(&owner_line)
        .unwrap()
        .to_bytes()
        .unwrap();
    assert_eq!(
        index.keys().record(
            &owner(),
            vec![knot_types::OfferedKey::from_bytes(blob)],
            forever(),
        ),
        knot_index::KeyRecord::Unheld,
        "a 200-byte budget records the read without keeping the key"
    );
    index.keys().mark_ready(index.grant_generation());

    let port = launch(
        &scratch.path().join("hostkey"),
        layout.clone(),
        Arc::clone(&index),
        Accounts::publishing(HashMap::from([(owner(), vec![owner_line])])),
    )
    .await;
    let url = format!("ssh://git@127.0.0.1:{port}/{}", repo_did);

    let work = scratch.path().join("work");
    let head = seed_work(&work);
    let (ok, out) = push(&work, &url, &owner_key, &["main"]).await;
    assert!(
        ok,
        "the set can't fit the owner's keys, so the handshake must defer to the push check \
         instead of refusing a key the accounts on file don't publish:\n{out}"
    );
    assert_eq!(
        main_tip(&layout, &repo_did),
        Some(Oid::from_hex(&head).unwrap())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_collaborator_pushes_its_repo_but_is_denied_on_a_repo_it_doesnt_collaborate_on() {
    let scratch = tempfile::tempdir().unwrap();
    let (owner_key, owner_line) = keygen(scratch.path(), "owner");
    let (collab_key, collab_line) = keygen(scratch.path(), "collab");

    let meta_path = scratch.path().join("meta");
    Repo::create(&meta_path).unwrap();
    let layout = Layout::new(scratch.path().join("repos"));
    let repo_a = repo_did();
    let repo_b = RepoDid::new("did:plc:clam").unwrap();
    let git_a = layout.create(&repo_a).unwrap();
    layout.create(&repo_b).unwrap();

    let signer = K256Signer::generate(&SeededEntropy::new(2));
    let meta = Repo::open(&meta_path).unwrap();
    let store = CobStore::new(&meta);
    let knot_home = CobHome::from(&KnotId::new("did:web:nel.pet").unwrap());
    let reg = store
        .create(
            &knot_home,
            &RegistryChange::Register(Registration {
                owner: owner_did(),
                rkey: RepoRkey::new("anemone").unwrap(),
                name: RepoName::new("anemone").unwrap(),
                repo: repo_a.clone(),
                created_at: UnixSeconds::new(1),
                policy: knot_types::ContributionPolicy::default(),
                fostered: false,
                retired_at: None,
                visibility: knot_types::Visibility::default(),
                spindle: None,
            }),
            &signer,
            UnixSeconds::new(1),
        )
        .unwrap();
    store
        .update(
            &knot_home,
            reg.object,
            &RegistryChange::Register(Registration {
                owner: owner_did(),
                rkey: RepoRkey::new("barnacle").unwrap(),
                name: RepoName::new("barnacle").unwrap(),
                repo: repo_b.clone(),
                created_at: UnixSeconds::new(2),
                policy: knot_types::ContributionPolicy::default(),
                fostered: false,
                retired_at: None,
                visibility: knot_types::Visibility::default(),
                spindle: None,
            }),
            &signer,
            UnixSeconds::new(2),
        )
        .unwrap();
    store
        .create(
            &knot_home,
            &MembersChange::Add(Grant {
                subject: new_collab(),
                added_by: owner(),
                created_at: UnixSeconds::new(1),
            }),
            &signer,
            UnixSeconds::new(1),
        )
        .unwrap();
    CobStore::new(&git_a)
        .create(
            &CobHome::from(&repo_a),
            &CollaboratorsChange::Add(Grant {
                subject: new_collab(),
                added_by: owner(),
                created_at: UnixSeconds::new(1),
            }),
            &signer,
            UnixSeconds::new(1),
        )
        .unwrap();

    let index = Arc::new(Index::new(meta_path, layout.clone()));
    index.rebuild().unwrap();
    index.warm_collaborators();

    let identities = HashMap::from([
        (owner(), vec![owner_line]),
        (new_collab(), vec![collab_line]),
    ]);
    let accounts = Accounts::publishing(identities);
    let port = launch(
        &scratch.path().join("hostkey"),
        layout.clone(),
        Arc::clone(&index),
        accounts.clone(),
    )
    .await;

    let work_a = scratch.path().join("work_a");
    let head_a = seed_work(&work_a);
    let url_a = format!("ssh://git@127.0.0.1:{port}/{}", repo_a);
    let (ok, out) = push(&work_a, &url_a, &collab_key, &["main"]).await;
    assert!(
        ok,
        "collaborator must push the repo it collaborates on:\n{out}"
    );
    assert_eq!(
        main_tip(&layout, &repo_a),
        Some(Oid::from_hex(&head_a).unwrap()),
        "collaborator's commit must be repo A's main tip"
    );

    let work_b = scratch.path().join("work_b");
    seed_work(&work_b);
    let url_b = format!("ssh://git@127.0.0.1:{port}/{}", repo_b);
    let (denied, out) = push(&work_b, &url_b, &collab_key, &["main"]).await;
    assert!(
        !denied,
        "a key that pushes repo A must be denied on repo B, where its owner was never granted:\n{out}"
    );
    assert!(
        main_tip(&layout, &repo_b).is_none(),
        "denied cross-repo push must land nothing on repo B"
    );

    let after_first_denial = accounts.listings();
    let (denied, out) = push(&work_b, &url_b, &collab_key, &["main"]).await;
    assert!(!denied, "the second attempt is denied the same way:\n{out}");
    assert_eq!(
        accounts.listings(),
        after_first_denial,
        "repo B's owner was read during the first denial and is on file, so retrying mustn't \
         read that PDS again, or anyone with a key can make the knot fetch from a third party \
         at will:\n{out}"
    );

    let work_owner = scratch.path().join("work_owner_b");
    let head_owner = seed_work(&work_owner);
    let (ok, out) = push(&work_owner, &url_b, &owner_key, &["main"]).await;
    assert!(ok, "owner must push to repo B:\n{out}");
    assert_eq!(
        main_tip(&layout, &repo_b),
        Some(Oid::from_hex(&head_owner).unwrap()),
        "owner's push to repo B must land, isolating the collaborator's denial as authorization"
    );
}

const NEW_COLLAB: &str = "did:plc:olaren";
const COLLAB_BYSTANDER: &str = "did:plc:bailey";

fn new_collab() -> AccountDid {
    AccountDid::new(NEW_COLLAB).unwrap()
}

fn collab_bystander() -> AccountDid {
    AccountDid::new(COLLAB_BYSTANDER).unwrap()
}

struct Invitation {
    scratch: TempDir,
    layout: Layout,
    url: String,
    head: Oid,
    collab_key: String,
    bystander_key: String,
    accounts: Accounts,
}

impl Invitation {
    fn tip(&self) -> Option<Oid> {
        main_tip(&self.layout, &repo_did())
    }
    async fn push(&self, key: &str) -> (bool, String) {
        let work = self.scratch.path().join("work");
        push(&work, &self.url, key, &["main"]).await
    }
}

async fn a_new_collaborator(pds_down: bool) -> Invitation {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let (_owner_key, owner_line) = keygen(dir, "owner");
    let (collab_key, collab_line) = keygen(dir, "collab");
    let (bystander_key, bystander_line) = keygen(dir, "bystander");
    let (layout, repo, index) = registered_index(&scratch, knot_index::KeyBudget::DEFAULT);
    let head = Oid::from_hex(&seed_work(&dir.join("work"))).unwrap();
    let now = UnixSeconds::new(1);
    let invited = CollaboratorsChange::Add(Grant {
        subject: new_collab(),
        added_by: owner(),
        created_at: now,
    });
    let signer = K256Signer::generate(&SeededEntropy::new(2));
    CobStore::new(&layout.open(&repo).unwrap())
        .create(&CobHome::from(&repo), &invited, &signer, now)
        .unwrap();
    index.refresh_collaborators(&repo).unwrap();

    let held = |line: &str| {
        let key = russh::keys::ssh_key::PublicKey::from_openssh(line).unwrap();
        vec![knot_types::OfferedKey::from_bytes(key.to_bytes().unwrap())]
    };
    let bystander = collab_bystander();
    let keys = index.keys();
    keys.record(&owner(), held(&owner_line), forever());
    keys.record(&bystander, held(&bystander_line), forever());

    let records = Accounts::publishing(HashMap::from([
        (owner(), vec![owner_line]),
        (new_collab(), vec![collab_line]),
    ]));
    let accounts = match pds_down {
        false => records,
        true => records.unreachable(HashSet::from([new_collab()])),
    };
    let port = launch(dir, layout.clone(), Arc::clone(&index), accounts.clone()).await;
    Invitation {
        url: format!("ssh://git@127.0.0.1:{port}/{REPO_DID}"),
        scratch,
        layout,
        head,
        collab_key,
        bystander_key,
        accounts,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_collaborator_pushes_once_the_knot_reads_their_keys() {
    let invitation = a_new_collaborator(false).await;
    let (ok, out) = invitation.push(&invitation.collab_key).await;
    assert!(
        ok,
        "the grant list admits this account and the push is what makes the knot read their keys, \
         so the client doesn't need a second call:\n{out}"
    );
    assert_eq!(invitation.tip(), Some(invitation.head));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wide_door_admits_whichever_key_a_new_collaborator_offers_first() {
    let invitation = a_new_collaborator(false).await;
    let (decoy, _line) = keygen(invitation.scratch.path(), "decoy");
    let offered = format!("{decoy} -i {}", invitation.collab_key);
    let (ok, out) = invitation.push(&offered).await;
    assert!(
        !ok,
        "the ssh username is git and the repository arrives in the exec command, so at key \
         identification the knot can't know which grant list to weigh a key against:\n{out}"
    );
    assert!(
        out.contains("IdentitiesOnly"),
        "accepting the offer ends the client's key search, so the refusal has to tell a \
         collaborator holding two keys how to offer their registered one:\n{out}"
    );
    assert!(
        invitation.tip().is_none(),
        "main moved, so the decoy key pushed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_collaborators_first_push_survives_a_strangers_failed_one() {
    let invitation = a_new_collaborator(true).await;
    let (ok, out) = invitation.push(&invitation.bystander_key).await;
    assert!(
        !ok,
        "bystander's push is refused, and the grant list doesn't list their key anywhere"
    );
    assert!(
        out.contains("couldn't read the account records"),
        "key is on file: session doesn't cost a miss reservation, and fan-out runs, which is what spends the collaborator's pacer while their pds is down:\n{out}"
    );

    invitation.accounts.restore(&new_collab());
    let (ok, out) = invitation.push(&invitation.collab_key).await;
    assert!(
        ok,
        "a collaborator with no keys on file is read on every attempt, so a pacer somebody else \
         spent can't turn their first push into an unregistered key:\n{out}"
    );
    assert_eq!(invitation.tip(), Some(invitation.head));
}

fn ssh_bare(key_path: &str, port: u16) -> (bool, String) {
    ssh_bare_as(key_path, "git", port)
}

fn ssh_bare_as(key_path: &str, user: &str, port: u16) -> (bool, String) {
    let out = Command::new("ssh")
        .args(["-i", key_path])
        .args(UNSHARED_SSH.split_whitespace())
        .args(["-p", &port.to_string(), &format!("{user}@127.0.0.1")])
        .output()
        .expect("ssh runs");
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bare_ssh_session_greets_a_visitor_then_identifies_them_once_they_have_pushed() {
    let fx = fixture().await;
    let port = fx.server.port;

    let key_path = fx.key_path.clone();
    let (_ok, out) = tokio::task::spawn_blocking(move || ssh_bare(&key_path, port))
        .await
        .unwrap();
    assert!(out.contains("knot.test"), "greeting names the knot:\n{out}");
    assert!(
        out.contains("ssh key"),
        "a visitor the knot can't identify yet learns what a push needs:\n{out}"
    );

    seed_work(&fx.work);
    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["main"]).await;
    assert!(ok, "seeding main must succeed:\n{out}");

    let key_path = fx.key_path.clone();
    let (_ok, out) = tokio::task::spawn_blocking(move || ssh_bare(&key_path, port))
        .await
        .unwrap();
    assert!(
        out.contains("@nel.pet"),
        "a push teaches the knot the key, so the next greeting uses the handle:\n{out}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_to_a_new_branch_offers_a_pull_request_link() {
    let fx = fixture().await;
    seed_work(&fx.work);

    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["main"]).await;
    assert!(ok, "seeding main must land:\n{out}");

    git(&fx.work, &[], &["checkout", "-q", "-b", "feature"]);
    std::fs::write(fx.work.join("feature.txt"), "work\n").unwrap();
    git(&fx.work, &[], &["add", "-A"]);
    git(&fx.work, &[], &["commit", "-q", "-m", "feature work"]);

    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["feature"]).await;
    assert!(ok, "feature-branch push must land:\n{out}");
    assert!(
        out.contains("https://tangled.test/nel.pet/anemone/pulls/new"),
        "new non-default branch is answered with a pull-request link:\n{out}"
    );
    assert!(
        out.contains("sourceBranch=feature") && out.contains("targetBranch=main"),
        "link points the new branch at the default:\n{out}"
    );
}

struct SpindleStub {
    options: Mutex<Vec<Vec<String>>>,
    reply: &'static str,
}

impl knot_receive::RefSurface for SpindleStub {
    fn project(
        &self,
        _repo: &Repo,
        _repo_did: &RepoDid,
        _applied: &[knot_git::RefUpdate],
        _pusher: &AccountDid,
        options: &knot_types::PushOptions,
    ) -> Vec<knot_receive::SpindleReply> {
        self.options.lock().unwrap().push(
            options
                .as_slice()
                .iter()
                .map(|option| option.as_str().to_string())
                .collect(),
        );
        let (answer, reply) = tokio::sync::oneshot::channel();
        answer.send(Some(self.reply.to_string())).unwrap();
        vec![reply]
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_verbose_ci_push_option_reaches_the_spindle_and_its_reply_reaches_the_pusher() {
    let scratch = tempfile::tempdir().unwrap();
    let (key_path, public_line) = keygen(scratch.path(), "client");
    let spindle = Arc::new(SpindleStub {
        options: Mutex::new(Vec::new()),
        reply: "pipeline compiled with no diagnostics\n-> Browse CI logs in your terminal:\n   ssh -t -p 3333 logs.test did:plc:squid abc",
    });
    let (server, _index, _shutdown, _serve_task, _) = spawn_server_core(
        public_line,
        MaxWireBytes::new(1 << 30),
        ArchiveLimit::default(),
        true,
        false,
        Some(spindle.clone()),
    )
    .await;
    let url = format!(
        "ssh://git@127.0.0.1:{}/{}/{}",
        server.port,
        owner(),
        repo_name()
    );
    let work = scratch.path().join("work");
    seed_work(&work);

    let (ok, out) = push(
        &work,
        &url,
        &key_path,
        &["--push-option=verbose-ci", "main"],
    )
    .await;
    assert!(ok, "push with a push option must land:\n{out}");
    assert!(
        out.contains("pipeline compiled with no diagnostics") && out.contains("ssh -t -p 3333"),
        "the spindle's reply reaches the pusher over the sideband:\n{out}"
    );
    assert_eq!(
        *spindle.options.lock().unwrap(),
        [["verbose-ci"]],
        "the knot hands the push option to the spindle instead of acting on it"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn git_archive_remote_over_ssh_streams_a_tar_of_the_tree() {
    let fx = fixture().await;
    seed_work(&fx.work);
    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["main"]).await;
    assert!(ok, "the seeding push must succeed before archiving:\n{out}");

    let out_tar = fx.scratch.path().join("archive.tar");
    let (ok, out) = git_ssh(
        &fx.work,
        &fx.key_path,
        &[
            "archive",
            "--format=tar",
            "--remote",
            &fx.url,
            "-o",
            out_tar.to_str().unwrap(),
            "HEAD",
        ],
    )
    .await;
    assert!(ok, "git archive --remote over ssh must succeed:\n{out}");

    let tar = std::fs::read(&out_tar).unwrap();
    assert!(
        knot_fixtures::contains(&tar, b"README.md"),
        "archived tar must contain the README.md entry"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn git_archive_remote_over_ssh_honors_the_configured_archive_limit() {
    let fx = fixture_with_archive_limit(ArchiveLimit::new(512)).await;
    seed_work(&fx.work);
    let (ok, out) = push(&fx.work, &fx.url, &fx.key_path, &["main"]).await;
    assert!(ok, "the seeding push must succeed before archiving:\n{out}");

    let out_tar = fx.scratch.path().join("archive.tar");
    let (ok, out) = git_ssh(
        &fx.work,
        &fx.key_path,
        &[
            "archive",
            "--format=tar",
            "--remote",
            &fx.url,
            "-o",
            out_tar.to_str().unwrap(),
            "HEAD",
        ],
    )
    .await;
    assert!(!ok, "git archive --remote past the limit must fail:\n{out}");
    assert!(
        out.contains("archive exceeds the 512 byte limit"),
        "the refusal must reach the client over the ssh channel:\n{out}"
    );
}

fn pkt(payload: &[u8]) -> Vec<u8> {
    let mut framed = format!("{:04x}", payload.len() + 4).into_bytes();
    framed.extend_from_slice(payload);
    framed
}

fn pkt_text(line: &str) -> Vec<u8> {
    pkt(format!("{line}\n").as_bytes())
}

fn read_until(reader: &mut impl std::io::Read, needle: &[u8], buffer: &mut Vec<u8>) {
    std::iter::from_fn(|| {
        let mut byte = [0u8; 1];
        match reader.read(&mut byte) {
            Ok(0) | Err(_) => None,
            Ok(_) => {
                buffer.push(byte[0]);
                Some(buffer.ends_with(needle))
            }
        }
    })
    .find(|done| *done)
    .expect("the session must answer before closing the stream");
}

fn trickled_lfs_upload(
    key_path: &str,
    port: u16,
    body: &[u8],
    oid: &str,
    midway: std::sync::mpsc::Sender<()>,
) -> (bool, String) {
    use std::io::Write;
    let mut child = Command::new("ssh")
        .args(["-i", key_path])
        .args(UNSHARED_SSH.split_whitespace())
        .args([
            "-p",
            &port.to_string(),
            "git@127.0.0.1",
            &format!("git-lfs-transfer '{}/{}' upload", owner(), repo_name()),
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("ssh runs");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut transcript = Vec::new();

    read_until(&mut stdout, b"version=1\n0000", &mut transcript);

    let (first, second) = body.split_at(body.len() / 2);
    stdin
        .write_all(&pkt_text(&format!("put-object {oid}")))
        .unwrap();
    stdin
        .write_all(&pkt_text(&format!("size={}", body.len())))
        .unwrap();
    stdin.write_all(b"0001").unwrap();
    first.chunks(32 * 1024).for_each(|chunk| {
        stdin.write_all(&pkt(chunk)).unwrap();
    });
    stdin.flush().unwrap();
    midway.send(()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(900));

    second.chunks(32 * 1024).for_each(|chunk| {
        stdin.write_all(&pkt(chunk)).unwrap();
    });
    stdin.write_all(b"0000").unwrap();
    stdin.flush().unwrap();
    read_until(&mut stdout, b"status 200\n0000", &mut transcript);

    stdin.write_all(&pkt_text("quit")).unwrap();
    stdin.write_all(b"0000").unwrap();
    stdin.flush().unwrap();
    drop(stdin);
    use std::io::Read;
    let _ = stdout.read_to_end(&mut transcript);
    let status = child.wait().expect("ssh exits");
    (
        status.success(),
        String::from_utf8_lossy(&transcript).into_owned(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shutdown_drains_an_in_flight_lfs_transfer_before_exit() {
    use knot_lfs::{LfsStore, Pool};
    let scratch = tempfile::tempdir().unwrap();
    let (key_path, public_line) = keygen(scratch.path(), "drain");
    let (server, _index, shutdown, serve_task, _) = spawn_server_core(
        public_line,
        MaxWireBytes::new(1 << 20),
        ArchiveLimit::default(),
        true,
        false,
        None,
    )
    .await;

    let body: Vec<u8> = (0..1_048_576u32).map(|n| (n % 251) as u8).collect();
    let oid = knot_lfs::LfsOid::from_digest(knot_types::Sha256Digest::hash(&body));
    let (midway_tx, midway_rx) = std::sync::mpsc::channel();

    let client = {
        let key_path = key_path.clone();
        let oid = oid.clone();
        let port = server.port;
        tokio::task::spawn_blocking(move || {
            trickled_lfs_upload(&key_path, port, &body, oid.as_str(), midway_tx)
        })
    };

    tokio::task::spawn_blocking(move || {
        midway_rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("the upload must reach its midway point")
    })
    .await
    .unwrap();

    shutdown.cancel();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert!(
        !serve_task.is_finished(),
        "the listener must keep draining while a transfer is in flight"
    );

    let (ok, transcript) = client.await.unwrap();
    assert!(
        ok,
        "the in-flight upload must finish cleanly across the shutdown:\n{transcript}"
    );
    assert!(
        transcript.contains("status 200"),
        "the server must acknowledge the drained upload:\n{transcript}"
    );

    tokio::time::timeout(std::time::Duration::from_secs(10), serve_task)
        .await
        .expect("the drained listener must exit promptly once transfers finish")
        .unwrap();

    let repo_did = repo_did();
    assert_eq!(
        server
            .lfs
            .store
            .probe(Pool::Lfs, &repo_did, &oid)
            .unwrap()
            .map(|size| size.get()),
        Some(1_048_576),
        "the drained upload must be durable"
    );

    let (connected, _) = {
        let key_path = key_path.clone();
        let port = server.port;
        tokio::task::spawn_blocking(move || ssh_bare(&key_path, port))
            .await
            .unwrap()
    };
    assert!(
        !connected,
        "a connection after shutdown must be refused, the drain only covers in-flight work"
    );
}

#[derive(serde::Deserialize)]
struct OpProbe {
    path: String,
}

#[derive(serde::Deserialize)]
struct CommitProbe {
    ops: Vec<OpProbe>,
}

fn frame_kind_and_ops(frame: &[u8]) -> (&'static str, Vec<String>) {
    let mut read = frame;
    let header: serde_json::Value = serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
    match header["t"].as_str().unwrap_or_default() {
        "#commit" => {
            let payload: CommitProbe = serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
            let ops = payload.ops.into_iter().map(|op| op.path).collect();
            ("#commit", ops)
        }
        "#sync" => ("#sync", Vec::new()),
        _ => ("#ignored", Vec::new()),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_authorized_ssh_push_projects_the_ref_records_the_http_push_projects() {
    let scratch = tempfile::tempdir().unwrap();
    let (key_path, public_line) = keygen(scratch.path(), "client");
    let (server, _index, _shutdown, _serve_task, firehose) = spawn_server_core(
        public_line,
        MaxWireBytes::new(1 << 30),
        ArchiveLimit::default(),
        true,
        true,
        None,
    )
    .await;
    let firehose = firehose.expect("the projection fixture serves a firehose");

    let url = format!(
        "ssh://git@127.0.0.1:{}/{}/{}",
        server.port,
        owner(),
        repo_name()
    );
    let work = scratch.path().join("work");
    let head = seed_work(&work);

    let (ok, out) = push(&work, &url, &key_path, &["main"]).await;
    assert!(ok, "authorized ssh push must succeed:\n{out}");
    assert_eq!(
        main_tip(&server.layout, &server.repo_did),
        Some(Oid::from_hex(&head).unwrap()),
        "pushed commit must be the repository's main tip"
    );

    let ref_ops: Vec<String> = firehose
        .replay(
            knot_events::EventCursor::START,
            knot_events::ReplayBounds::new(
                knot_events::ReplayEvents::new(4096).unwrap(),
                knot_events::ReplayBytes::new(16 << 20).unwrap(),
            ),
        )
        .events
        .iter()
        .flat_map(|event| frame_kind_and_ops(&event.frame).1)
        .filter(|path| path.starts_with("org.tangled.git.refs/"))
        .collect();
    assert_eq!(
        ref_ops,
        vec!["org.tangled.git.refs/self".to_string()],
        "the ssh push projected its ref into an atproto record, exactly as the http push does"
    );
}

const PRIVATE_DID: &str = "did:plc:clam";

struct Reefs {
    scratch: TempDir,
    layout: Layout,
    port: u16,
    owner_key: String,
    collab_key: String,
    stranger_key: String,
    ghost_key: String,
}

async fn reefs() -> Reefs {
    let scratch = tempfile::tempdir().unwrap();
    let (owner_key, owner_line) = keygen(scratch.path(), "owner");
    let (collab_key, collab_line) = keygen(scratch.path(), "collab");
    let (stranger_key, stranger_line) = keygen(scratch.path(), "stranger");
    let (ghost_key, _) = keygen(scratch.path(), "ghost");

    let meta_path = scratch.path().join("meta");
    Repo::create(&meta_path).unwrap();
    let layout = Layout::new(scratch.path().join("repos"));
    let public = repo_did();
    let private = RepoDid::new(PRIVATE_DID).unwrap();
    layout.create(&public).unwrap();
    let git_private = layout.create(&private).unwrap();

    let signer = K256Signer::generate(&SeededEntropy::new(2));
    let meta = Repo::open(&meta_path).unwrap();
    let store = CobStore::new(&meta);
    let knot_home = CobHome::from(&KnotId::new("did:web:nel.pet").unwrap());
    let registration = |rkey: &str, repo: &RepoDid, visibility| Registration {
        owner: owner_did(),
        rkey: RepoRkey::new(rkey).unwrap(),
        name: RepoName::new(rkey).unwrap(),
        repo: repo.clone(),
        created_at: UnixSeconds::new(1),
        policy: knot_types::ContributionPolicy::default(),
        fostered: false,
        retired_at: None,
        visibility,
        spindle: None,
    };
    let registry = store
        .create(
            &knot_home,
            &RegistryChange::Register(registration(
                REPO_NAME,
                &public,
                knot_types::Visibility::Public,
            )),
            &signer,
            UnixSeconds::new(1),
        )
        .unwrap();
    store
        .update(
            &knot_home,
            registry.object,
            &RegistryChange::Register(registration(
                "barnacle",
                &private,
                knot_types::Visibility::Private,
            )),
            &signer,
            UnixSeconds::new(2),
        )
        .unwrap();
    let grant = |subject: AccountDid| Grant {
        subject,
        added_by: owner(),
        created_at: UnixSeconds::new(1),
    };
    store
        .create(
            &knot_home,
            &MembersChange::Add(grant(new_collab())),
            &signer,
            UnixSeconds::new(1),
        )
        .unwrap();
    CobStore::new(&git_private)
        .create(
            &CobHome::from(&private),
            &CollaboratorsChange::Add(grant(new_collab())),
            &signer,
            UnixSeconds::new(1),
        )
        .unwrap();

    let index = Arc::new(Index::new(meta_path, layout.clone()));
    index.rebuild().unwrap();
    index.warm_collaborators();
    // reads never fetch keys themselves so the test records them first
    let offered = |line: &str| {
        knot_types::OfferedKey::from_bytes(
            russh::keys::ssh_key::PublicKey::from_openssh(line)
                .unwrap()
                .to_bytes()
                .unwrap(),
        )
    };
    index
        .keys()
        .record(&owner(), vec![offered(&owner_line)], forever());
    index
        .keys()
        .record(&new_collab(), vec![offered(&collab_line)], forever());
    index.keys().record(
        &collab_bystander(),
        vec![offered(&stranger_line), offered(&owner_line)],
        forever(),
    );
    index.keys().mark_ready(index.grant_generation());

    let accounts = Accounts::publishing(HashMap::from([
        (owner(), vec![owner_line.clone()]),
        (new_collab(), vec![collab_line]),
        (collab_bystander(), vec![stranger_line, owner_line]),
    ]));
    let port = launch(
        &scratch.path().join("hostkey"),
        layout.clone(),
        index,
        accounts,
    )
    .await;
    Reefs {
        scratch,
        layout,
        port,
        owner_key,
        collab_key,
        stranger_key,
        ghost_key,
    }
}

impl Reefs {
    fn url(&self, repo: &str) -> String {
        format!("ssh://git@127.0.0.1:{}/{repo}", self.port)
    }

    async fn seed(&self, repo: &str) -> String {
        let work = self
            .scratch
            .path()
            .join(format!("work_{}", repo.replace(':', "_")));
        let head = seed_work(&work);
        let (ok, out) = push(&work, &self.url(repo), &self.owner_key, &["main"]).await;
        assert!(ok, "the owner seeds {repo}:\n{out}");
        head
    }
}

async fn ssh_exec(key: &str, port: u16, command: String) -> (Option<i32>, String, String) {
    let key = key.to_string();
    tokio::task::spawn_blocking(move || {
        let out = Command::new("ssh")
            .args(["-i", &key])
            .args(UNSHARED_SSH.split_whitespace())
            .args(["-p", &port.to_string(), "git@127.0.0.1", &command])
            .stdin(std::process::Stdio::null())
            .output()
            .expect("ssh runs");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn members_clone_a_private_repo_over_ssh_and_nobody_else_can_tell_it_exists() {
    let reefs = reefs().await;
    let head = reefs.seed(PRIVATE_DID).await;

    for (who, key) in [
        ("owner", &reefs.owner_key),
        ("collaborator", &reefs.collab_key),
    ] {
        let dest = reefs.scratch.path().join(format!("clone_{who}"));
        let (ok, out) = clone(&reefs.url(PRIVATE_DID), key, &dest).await;
        assert!(
            ok,
            "the {who} clones the private repo, even though a stranger publishes the owner's key too:\n{out}"
        );
        let (_, cloned) = git(&dest, &[], &["rev-parse", "HEAD"]);
        assert_eq!(cloned.trim(), head);
    }

    let missing_url = reefs.url("did:plc:nope");
    let gone = reefs.scratch.path().join("gone");
    for key in [&reefs.stranger_key, &reefs.ghost_key] {
        let (ok, missing) = clone(&missing_url, key, &gone).await;
        assert!(!ok);
        let (ok, out) = clone(&reefs.url(PRIVATE_DID), key, &gone).await;
        assert!(!ok);
        assert_eq!(
            out, missing,
            "a clone a key can't read looks like a missing repo"
        );
    }

    for service in [
        "git-upload-pack",
        "git-upload-archive",
        "git-receive-pack",
        "git-lfs-transfer",
    ] {
        let suffix = if service == "git-lfs-transfer" {
            " download"
        } else {
            ""
        };
        let ask = |repo: &str| format!("{service} '/{repo}'{suffix}");
        for key in [&reefs.stranger_key, &reefs.ghost_key] {
            let missing = ssh_exec(key, reefs.port, ask("did:plc:nope")).await;
            assert_ne!(missing.0, Some(0), "{service} on a missing repo fails");
            let denied = ssh_exec(key, reefs.port, ask(PRIVATE_DID)).await;
            assert_eq!(
                denied, missing,
                "{service} output and exit are the missing repo's"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_nobody_may_read_names_no_one_while_a_public_repo_still_says_who_can_push() {
    let reefs = reefs().await;
    let head = reefs.seed(REPO_DID).await;
    reefs.seed(PRIVATE_DID).await;

    let work = reefs.scratch.path().join("stranger_work");
    seed_work(&work);
    for key in [&reefs.stranger_key, &reefs.ghost_key] {
        let (ok, missing) = push(&work, &reefs.url("did:plc:nope"), key, &["main"]).await;
        assert!(!ok);
        let (ok, out) = push(&work, &reefs.url(PRIVATE_DID), key, &["main"]).await;
        assert!(!ok);
        assert_eq!(
            out, missing,
            "a push to a private repo looks like a push to a missing one"
        );
        assert!(
            !out.contains("Authorized") && !out.contains("@nel.pet") && !out.contains("did:plc:"),
            "{out}"
        );
    }

    let (ok, out) = push(&work, &reefs.url(REPO_DID), &reefs.stranger_key, &["main"]).await;
    assert!(!ok);
    assert!(
        out.contains("Authorized: @nel.pet"),
        "a public repo still tells a refused pusher who may push:\n{out}"
    );

    for (repo, key) in [
        (REPO_DID, &reefs.stranger_key),
        (PRIVATE_DID, &reefs.stranger_key),
    ] {
        let (_, stdout, _) = ssh_exec(key, reefs.port, format!("git-receive-pack '/{repo}'")).await;
        assert!(
            !stdout.contains("refs/heads/main") && !stdout.contains(&head),
            "a refused pusher never sees the ref advertisement of {repo}:\n{stdout}"
        );
    }
    assert!(main_tip(&reefs.layout, &RepoDid::new(PRIVATE_DID).unwrap()).is_some());
}
