#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use knot_atproto::Atproto;
use knot_fixtures::UNSHARED_SSH;
use knot_git::{ArchiveLimit, Layout};
use knot_index::{Index, Resolved};
use knot_pack::MaxWireBytes;
use knot_runtime::{
    FakeDns, FakeHttp, HttpResponse, K256Signer, ManualClock, SeededEntropy, Signer, UnixMicros,
};
use knot_types::{AccountDid, Did, Indexers, KnotId, KnotServiceUrl, UnixSeconds};
use tokio::net::TcpListener;
use url::Url;

pub const OWNER_DID: &str = "did:plc:nel";
pub const OWNER_HANDLE: &str = "nel.pet";
pub const PRIVATE_DID: &str = "did:plc:clam";

pub fn owner() -> AccountDid {
    AccountDid::new(OWNER_DID).unwrap()
}

pub fn actor_for_seed(seed: u64) -> knot_types::ActorId {
    knot_types::ActorId::from_secp256k1(
        K256Signer::generate(&SeededEntropy::new(seed))
            .public_key()
            .as_bytes(),
    )
}

pub fn git(cwd: &Path, env: &[(&str, &str)], args: &[&str]) -> (bool, String) {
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

pub fn keygen(dir: &Path, name: &str) -> (String, String) {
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

pub fn did_document(signer: &K256Signer, did: &Did, pds: &KnotServiceUrl) -> Vec<u8> {
    let multikey = knot_types::crypto::multikey(0xe7, signer.public_key().as_bytes());
    serde_json::to_vec(&serde_json::json!({
        "id": did.as_str(),
        "alsoKnownAs": [format!("at://{OWNER_HANDLE}")],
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

pub fn with_indexer_service(document: &[u8]) -> Vec<u8> {
    let mut document: serde_json::Value = serde_json::from_slice(document).unwrap();
    document["service"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "#tangled_indexer",
            "type": "TangledIndexer",
            "serviceEndpoint": "https://indexer.test"
        }));
    serde_json::to_vec(&document).unwrap()
}

pub fn list_records_body(lines: &[impl AsRef<str>]) -> Vec<u8> {
    let records: Vec<_> = lines
        .iter()
        .map(|line| {
            serde_json::json!({
                "value": {
                    "$type": "org.tangled.key.sshKey",
                    "publicKey": line.as_ref(),
                    "name": "laptop",
                    "createdAt": "2026-06-08T00:00:00Z"
                }
            })
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({ "records": records })).unwrap()
}

pub fn ok_body(body: Vec<u8>) -> HttpResponse {
    HttpResponse {
        status: http::StatusCode::OK,
        headers: http::HeaderMap::new(),
        body: bytes::Bytes::from(body),
    }
}

pub fn not_found() -> HttpResponse {
    HttpResponse {
        status: http::StatusCode::NOT_FOUND,
        headers: http::HeaderMap::new(),
        body: bytes::Bytes::new(),
    }
}

pub fn server_error() -> HttpResponse {
    HttpResponse {
        status: http::StatusCode::INTERNAL_SERVER_ERROR,
        headers: http::HeaderMap::new(),
        body: bytes::Bytes::new(),
    }
}

pub fn fake_dns() -> impl knot_runtime::DnsTxtResolver {
    FakeDns::new(|name: &str| {
        Ok(match name {
            name if name == format!("_atproto.{OWNER_HANDLE}") => {
                vec![format!("did={}", owner())]
            }
            _ => Vec::new(),
        })
    })
}

pub fn claim_ready(index: &Index) {
    let now = UnixSeconds::new(0);
    let Resolved::Ready(work) = index.keys().work(now, knot_index::SweepInterval::DEFAULT) else {
        panic!("the registry is read");
    };
    assert!(
        index.keys().claim_ready(&work, now),
        "every pusher's keys are on file"
    );
}

pub fn forever() -> knot_index::KeyLease {
    knot_index::KeyTtl::from_secs(u32::MAX.into()).lease_from(UnixSeconds::new(0))
}

#[derive(Default, Clone)]
pub struct Accounts {
    identities: Arc<Mutex<HashMap<AccountDid, Vec<String>>>>,
    unreachable: Arc<Mutex<HashSet<AccountDid>>>,
    listings: Arc<AtomicUsize>,
    indexers: Arc<Mutex<HashSet<AccountDid>>>,
}

impl Accounts {
    pub fn publishing(identities: HashMap<AccountDid, Vec<String>>) -> Self {
        Self {
            identities: Arc::new(Mutex::new(identities)),
            ..Self::default()
        }
    }

    pub fn unreachable(self, dids: HashSet<AccountDid>) -> Self {
        *self.unreachable.lock().unwrap() = dids;
        self
    }

    pub fn listening_as_indexers(self, dids: HashSet<AccountDid>) -> Self {
        *self.indexers.lock().unwrap() = dids;
        self
    }

    pub fn restore(&self, did: &AccountDid) {
        self.unreachable.lock().unwrap().remove(did);
    }

    pub fn publish(&self, did: &AccountDid, line: String) {
        self.identities
            .lock()
            .unwrap()
            .entry(did.clone())
            .or_default()
            .push(line);
    }

    pub fn published_by(&self, did: &AccountDid) -> Vec<String> {
        self.identities
            .lock()
            .unwrap()
            .get(did)
            .cloned()
            .unwrap_or_default()
    }

    pub fn listings(&self) -> usize {
        self.listings.load(Ordering::SeqCst)
    }
}

pub fn multi_http(accounts: Accounts) -> impl knot_runtime::HttpTransport {
    let signer = K256Signer::generate(&SeededEntropy::new(77));
    let pds_test = KnotServiceUrl::new("https://pds.test").unwrap();
    FakeHttp::new(move |request| {
        let host = request.url.host_str().unwrap_or_default().to_string();
        if host == "plc.directory" {
            let Ok(did) = Did::new_owned(request.url.path().trim_start_matches('/')) else {
                return Ok(ok_body(Vec::new()));
            };
            let document = did_document(&signer, &did, &pds_test);
            let listens = AccountDid::new(did.as_str())
                .is_ok_and(|did| accounts.indexers.lock().unwrap().contains(&did));
            return Ok(ok_body(match listens {
                true => with_indexer_service(&document),
                false => document,
            }));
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

pub async fn launch(
    host_key_dir: &Path,
    layout: Layout,
    index: Arc<Index>,
    accounts: Accounts,
) -> u16 {
    launch_naming_indexers(host_key_dir, layout, index, accounts, Indexers::default()).await
}

pub async fn launch_naming_indexers(
    host_key_dir: &Path,
    layout: Layout,
    index: Arc<Index>,
    accounts: Accounts,
    indexers: Indexers,
) -> u16 {
    let atproto = Arc::new(
        Atproto::new(
            multi_http(accounts),
            ManualClock::new(UnixMicros::new(1_000_000_000)),
            KnotId::new("did:web:nel.pet").unwrap(),
            knot_atproto::PlcDirectory::new(Url::parse("https://plc.directory/").unwrap()).unwrap(),
            Some(
                knot_atproto::Slingshot::new("https://index.tangled.network".parse().unwrap())
                    .unwrap(),
            ),
        )
        .with_dns(Arc::new(fake_dns())),
    );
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
    let state = Arc::new(
        knot_ssh::SshState::new(knot_ssh::SshConfig {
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
        })
        .with_indexers(indexers),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = knot_ssh::serve_on_socket(listener, host_key, state).await;
    });
    port
}

pub fn ssh_command(key_path: &str) -> String {
    format!("ssh -i {key_path} {UNSHARED_SSH}")
}

pub async fn git_ssh(cwd: &Path, key: &str, args: &[&str]) -> (bool, String) {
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

pub async fn push(work: &Path, url: &str, key: &str, refspecs: &[&str]) -> (bool, String) {
    let args: Vec<&str> = std::iter::once("push")
        .chain(std::iter::once(url))
        .chain(refspecs.iter().copied())
        .collect();
    git_ssh(work, key, &args).await
}

pub fn seed_work(work: &Path) -> String {
    std::fs::create_dir_all(work).unwrap();
    git(work, &[], &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("README.md"), "hello over ssh\n").unwrap();
    git(work, &[], &["add", "-A"]);
    git(work, &[], &["commit", "-q", "-m", "initial"]);
    let (ok, head) = git(work, &[], &["rev-parse", "HEAD"]);
    assert!(ok);
    head.trim().to_string()
}

pub async fn ssh_exec(key: &str, port: u16, command: String) -> (Option<i32>, String, String) {
    ssh_exec_as("git", key, port, command).await
}

pub async fn ssh_exec_as(
    user: &str,
    key: &str,
    port: u16,
    command: String,
) -> (Option<i32>, String, String) {
    let key = key.to_string();
    let login = format!("{user}@127.0.0.1");
    tokio::task::spawn_blocking(move || {
        let out = Command::new("ssh")
            .args(["-i", &key])
            .args(UNSHARED_SSH.split_whitespace())
            .args(["-p", &port.to_string(), &login, &command])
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

pub fn url(port: u16, path: &str) -> String {
    format!("ssh://git@127.0.0.1:{port}/{path}")
}

struct TrustingClient;

impl russh::client::Handler for TrustingClient {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _key: &russh::keys::ssh_key::PublicKey,
    ) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

pub async fn held_receive(
    key_path: &str,
    port: u16,
    command: String,
    between: impl FnOnce(),
    body: Vec<u8>,
) -> (Option<i32>, String) {
    let (status, _, stderr) = held_session(key_path, port, command, between, body).await;
    (status, stderr)
}

// `between` runs while a client holds its push at the advertisement, before the body goes out
pub async fn held_session(
    key_path: &str,
    port: u16,
    command: String,
    between: impl FnOnce(),
    body: Vec<u8>,
) -> (Option<i32>, Vec<u8>, String) {
    use russh::ChannelMsg;
    let key = Arc::new(russh::keys::load_secret_key(key_path, None).unwrap());
    let config = Arc::new(russh::client::Config::default());
    let mut session = russh::client::connect(config, ("127.0.0.1", port), TrustingClient)
        .await
        .unwrap();
    let auth = session
        .authenticate_publickey("git", russh::keys::PrivateKeyWithHashAlg::new(key, None))
        .await
        .unwrap();
    assert!(auth.success(), "the key logs in");
    let mut channel = session.channel_open_session().await.unwrap();
    channel.exec(true, command).await.unwrap();
    let mut advert = Vec::new();
    while !advert.ends_with(b"0000") {
        match channel.wait().await {
            Some(ChannelMsg::Data { data }) => advert.extend_from_slice(&data),
            Some(_) => {}
            None => panic!("the channel closed before the advertisement ended"),
        }
    }
    between();
    channel.data(&body[..]).await.unwrap();
    let _ = channel.eof().await;
    let (mut stdout, mut stderr, mut status) = (Vec::new(), Vec::new(), None);
    while let Some(message) = channel.wait().await {
        match message {
            ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
            ChannelMsg::ExtendedData { data, ext: 1 } => stderr.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status as i32),
            _ => {}
        }
    }
    (
        status,
        stdout,
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

// a local ssh client may offer its agent's keys first, and a warming knot accepts
// whichever comes first
pub async fn exec_offering_only(
    user: &str,
    key_path: &str,
    port: u16,
    command: String,
) -> (Option<i32>, String, String) {
    use russh::ChannelMsg;
    let key = Arc::new(russh::keys::load_secret_key(key_path, None).unwrap());
    let config = Arc::new(russh::client::Config::default());
    let mut session = russh::client::connect(config, ("127.0.0.1", port), TrustingClient)
        .await
        .unwrap();
    let auth = session
        .authenticate_publickey(user, russh::keys::PrivateKeyWithHashAlg::new(key, None))
        .await
        .unwrap();
    if !auth.success() {
        return (None, String::new(), "auth refused".to_string());
    }
    let mut channel = session.channel_open_session().await.unwrap();
    channel.exec(true, command).await.unwrap();
    let _ = channel.eof().await;
    let (mut stdout, mut stderr, mut status) = (Vec::new(), Vec::new(), None);
    while let Some(message) = channel.wait().await {
        match message {
            ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
            ChannelMsg::ExtendedData { data, ext: 1 } => stderr.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status as i32),
            _ => {}
        }
    }
    (
        status,
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}
