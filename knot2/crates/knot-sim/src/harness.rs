use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::{Json, Router, routing::get};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use serde_json::json;
use tempfile::TempDir;
use url::Url;

use knot_atproto::{Atproto, knot_did_document};
use knot_events::{EventLog, GlobalSubscriberLimit, PerPeerSubscriberLimit, SubscriberAdmission};
use knot_git::{
    EntryKind, Identity, Layout, NewCommit, RefUpdate, Repo, StagedAction, StagedChange,
};
use knot_index::{Index, Resolved};
use knot_runtime::{
    Clock, Entropy, FakeHttp, HttpRequest, HttpResponse, K256Signer, ManualClock, NetworkError,
    PublicKeyBytes, SeededEntropy, Signer, UnixMicros,
};
use knot_secrets::{MasterKey, SealedStore};
use knot_types::{
    AccountDid, AdmissionPolicy, AuthorName, Email, Indexers, KnotHostname, KnotId, KnotServiceUrl,
    Oid, OwnerDid, RecordRkey, RefName, RepoDid, RepoName, UnixSeconds,
};
use knot_xrpc::{
    BlobReadBudget, BodyLimit, Budgets, ByteLimits, CobLocks, GlobalInflight, GlobalQuota,
    LanguagesReadBudget, LimitConfig, MaxWireBytes, PerActorQuota, PerPeerInflight, PreAuthLimiter,
    ReadBudget, ReservationTtl, Reservations, ResponseLimit, TreeReadBudget, XrpcState,
};

use crate::realdata::{
    RealActors, SAMPLE_TAG, SAMPLED_REPOS, STRANGER_POOL, SUBJECT_POOL, admin_signer, owner_signer,
};
use crate::trace::{RepoCollaborators, RoundNumber, Snapshot};
use crate::workload::Rng;

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const KNOT_HOST: &str = "knot.nel.pet";
const ADMIN_HOST: &str = "admin.nel.pet";
const OPERATOR_SEED: u64 = 2;
const STRANGER_SEED_BASE: u64 = 1_000;
const INDEXER_SEED_BASE: u64 = 2_000;
const PDS_ENDPOINT: &str = "https://pds.nel.pet";
pub(crate) const START_MICROS: u64 = 1_000_000_000;
const CANARY_FLOOR_MICROS: u64 = 4_000_000_000_000_000;
const NO_REFLOG_EXPIRY_FLOOR_SECS: i64 = i64::MAX / 4;
const NO_PRUNE_EXPIRY_GRACE_SECS: u64 = (i64::MAX / 4) as u64;
const MAINTAIN_ATTEMPTS: usize = 4;

const SUBJECT_DIDS: [&str; 8] = [
    "did:plc:limpet",
    "did:plc:whelk",
    "did:plc:mussel",
    "did:plc:conch",
    "did:plc:scallop",
    "did:plc:cuttle",
    "did:plc:periwinkle",
    "did:plc:nautilus",
];

fn knot_host() -> KnotHostname {
    KnotHostname::new(KNOT_HOST).unwrap()
}

pub(crate) fn subject_dids() -> [AccountDid; 8] {
    SUBJECT_DIDS.map(|did| AccountDid::new(did).expect("subject did"))
}

pub(crate) type Responder =
    Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, NetworkError> + Send + Sync>;

pub(crate) struct Actor {
    pub host: KnotHostname,
    pub did: AccountDid,
    pub signer: K256Signer,
}

#[derive(Default)]
pub(crate) struct Faults {
    dropped: Mutex<HashSet<KnotHostname>>,
}

impl Faults {
    fn is_dropped(&self, host: &KnotHostname) -> bool {
        self.dropped.lock().expect("faults lock").contains(host)
    }

    pub(crate) fn drop_host(&self, host: &KnotHostname) {
        self.dropped
            .lock()
            .expect("faults lock")
            .insert(host.clone());
    }

    pub(crate) fn clear_host(&self, host: &KnotHostname) {
        self.dropped.lock().expect("faults lock").remove(host);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SocialStage {
    Ticket,
    Patch,
}

#[derive(Clone)]
pub(crate) struct SocialProgress {
    pub(crate) stage: SocialStage,
    pub(crate) base: Oid,
    pub(crate) head: Oid,
    pub(crate) ticket: Option<RecordRkey>,
}

impl SocialProgress {
    pub(crate) fn new(base: Oid, head: Oid) -> Self {
        Self {
            stage: SocialStage::Ticket,
            base,
            head,
            ticket: None,
        }
    }

    pub(crate) fn record(&mut self, stage: SocialStage, rkey: Option<RecordRkey>) -> bool {
        match stage {
            SocialStage::Ticket => {
                self.ticket = rkey;
                self.stage = SocialStage::Patch;
                false
            }
            SocialStage::Patch => {
                self.ticket = None;
                self.stage = SocialStage::Ticket;
                true
            }
        }
    }
}

pub(crate) struct Harness {
    _dir: Option<TempDir>,
    pub clock: Arc<ManualClock>,
    pub faults: Arc<Faults>,
    pub layout: Layout,
    pub index: Arc<Index>,
    pub knot_aud: KnotId,
    router: Router,
    boot_state: Arc<XrpcState<FakeHttp<Responder>, Arc<ManualClock>>>,
    pub admin: Actor,
    pub operator: Option<Actor>,
    pub strangers: Vec<Actor>,
    pub indexers: Vec<Actor>,
    pub subjects: Vec<AccountDid>,
    pub seed_repo: RepoDid,
    pub social: Mutex<HashMap<RepoDid, SocialProgress>>,
    options: knot_maintenance::Options,
    maintain_lock: Mutex<()>,
    socket: tokio::sync::OnceCell<std::net::SocketAddr>,
}

impl Harness {
    pub(crate) fn build(seed: u64, stranger_pool: usize, private: bool) -> Self {
        let dir = tempfile::tempdir().expect("sim tempdir");
        let knot = knot_host().knot_did();
        let layout = Layout::new(dir.path().join("repos"))
            .reserving_meta(&knot)
            .expect("reserve meta");
        layout.bootstrap_meta(&knot).expect("bootstrap meta");
        let meta_path = layout.meta_path(&knot).expect("meta path");

        let entropy = Arc::new(SeededEntropy::new(seed ^ 0x5eed_0050));
        let secrets = Arc::new(
            SealedStore::open(
                dir.path().join("keys.sealed"),
                &MasterKey::new([7u8; 32]).unwrap(),
                Box::new(SeededEntropy::new(seed ^ 0x5ec0)),
            )
            .expect("sealed store"),
        );
        let knot_pubkey = secrets.ensure(&knot).expect("seal knot key");
        let knot_service_url = knot_host().service_url();

        let admin = actor(ADMIN_HOST, 1);
        let operator = private.then(|| actor(crate::private::OPERATOR_HOST, OPERATOR_SEED));
        let strangers: Vec<Actor> = (0..stranger_pool)
            .map(|index| {
                let host = format!("stranger{index}.nel.pet");
                actor(&host, STRANGER_SEED_BASE + index as u64)
            })
            .collect();
        let indexers: Vec<Actor> = match private {
            true => crate::private::INDEXER_HOSTS
                .iter()
                .enumerate()
                .map(|(index, host)| actor(host, INDEXER_SEED_BASE + index as u64))
                .collect(),
            false => Vec::new(),
        };
        let subjects: Vec<AccountDid> = subject_dids().into();

        let seed_repo = RepoDid::new("did:plc:squid").expect("seed repo did");
        seed_on_disk(&layout, &seed_repo);
        seed_manifest(
            &Index::new(meta_path.clone(), layout.clone())
                .split_repo_indexes()
                .1,
            &secrets,
            &knot,
            &admin.did,
            &seed_repo,
        );

        let (index, repo_indexes) =
            Index::new(meta_path.clone(), layout.clone()).split_repo_indexes();
        let index = Arc::new(index);
        index.rebuild().expect("rebuild index");
        index.warm_collaborators();

        let lfs = {
            let lfs_dir = dir.path().join("lfs");
            std::fs::create_dir_all(&lfs_dir).expect("sim lfs dir");
            knot_xrpc::LfsWeb::new(
                knot_acl::Lfs::new(
                    knot_lfs::LfsHandle::open(
                        knot_lfs::LfsStorePath::new(&lfs_dir),
                        knot_lfs::LfsSize::new(64 * 1024 * 1024),
                        knot_lfs::FreeSpaceFloor::new(0),
                    )
                    .expect("sim lfs store"),
                ),
                8,
            )
        };
        let clock = Arc::new(ManualClock::new(UnixMicros::new(START_MICROS)));
        let pubkeys = pubkey_map(&admin, operator.iter().chain(&strangers).chain(&indexers));
        let faults = Arc::new(Faults::default());
        let plc = Url::parse("https://plc.directory/").expect("plc url");
        let responder = build_responder(
            Arc::clone(&faults),
            pubkeys,
            HashMap::new(),
            plc.clone(),
            plc_signer().public_key(),
        );
        let knot_aud = knot.clone();
        let did_document = knot_did_document(&knot, &knot_pubkey, &knot_service_url);
        let admins = std::iter::once(admin.did.clone())
            .chain(operator.iter().map(|actor| actor.did.clone()))
            .collect();
        let (router, boot_state) = assemble_router(StateParts {
            layout: layout.clone(),
            index: Arc::clone(&index),
            repo_indexes: knot_acl::RepoIndexes::new(repo_indexes),
            responder,
            secrets,
            entropy: entropy as Arc<dyn Entropy>,
            admins,
            admission: AdmissionPolicy::Closed,
            knot: knot.clone(),
            knot_hostname: knot_host(),
            meta_path,
            knot_service_url,
            service_owner: admin.did.clone(),
            clock: Arc::clone(&clock),
            lfs,
            plc,
            did_document,
            indexers: crate::private::declared_indexers(&indexers),
        });
        let options = maintenance_options();

        Self {
            _dir: Some(dir),
            clock,
            faults,
            layout,
            index,
            knot_aud,
            router,
            boot_state,
            admin,
            operator,
            strangers,
            indexers,
            subjects,
            seed_repo,
            social: Mutex::new(HashMap::new()),
            options,
            maintain_lock: Mutex::new(()),
            socket: tokio::sync::OnceCell::new(),
        }
    }

    pub fn open(target: &Path, seed: u64) -> Result<(Self, RealActors), OpenError> {
        let config =
            knot_config::load(Some(&target.join("config.toml"))).map_err(OpenError::Config)?;
        let hostname = config.knot_hostname().clone();
        let knot = hostname.knot_did();
        let object_format = config.git.object_format;
        let default_branch = config.repo.default_branch.clone();
        let admin_did = config
            .server
            .admins
            .first()
            .cloned()
            .ok_or(OpenError::NoAdmin)?;
        let admission = config.acl.admission;
        let plc = config.atproto.plc_directory.clone();

        let master_key_env = config.secrets.master_key_env.clone();
        let master_key = MasterKey::new(
            STANDARD
                .decode(
                    std::env::var(&master_key_env)
                        .map_err(|_| OpenError::MasterKeyEnv(master_key_env.clone()))?
                        .trim(),
                )
                .map_err(|_| OpenError::MasterKeyDecode)?,
        )?;

        let root = target.to_path_buf();
        let layout = Layout::new(root.join("repos"))
            .with_default_branch(default_branch)
            .with_object_format(object_format)
            .reserving_meta(&knot)?;
        let meta_path = layout.meta_path(&knot)?;
        let secrets = Arc::new(SealedStore::open(
            root.join("sealed-keys"),
            &master_key,
            Box::new(SeededEntropy::new(seed ^ 0x5ec0)),
        )?);
        let knot_pubkey = secrets.ensure(&knot)?;
        let knot_service_url = hostname.service_url();

        let (index, repo_indexes) =
            Index::new(meta_path.clone(), layout.clone()).split_repo_indexes();
        let index = Arc::new(index);
        index.rebuild()?;
        index.warm_collaborators();

        let mut hosted = index.hosted_repos()?;
        hosted.sort();
        let rng = Rng::new(seed ^ SAMPLE_TAG);
        let owner_repos: Vec<(RepoDid, OwnerDid)> = SAMPLED_REPOS
            .sample(&hosted, &rng)
            .into_iter()
            .filter_map(|repo| match index.owner_of(&repo) {
                Resolved::Ready(Some(owner)) => Some((repo.clone(), owner)),
                _ => None,
            })
            .collect();
        let subjects = SUBJECT_POOL.sample(&distinct_members(&index), &rng);

        let admin = Actor {
            host: hostname.clone(),
            did: admin_did.clone(),
            signer: admin_signer(seed),
        };
        let strangers: Vec<Actor> = (0..STRANGER_POOL.count())
            .map(|index| {
                actor(
                    &format!("stranger{index}.nel.pet"),
                    STRANGER_SEED_BASE + index as u64,
                )
            })
            .collect();

        let mut did_overrides: HashMap<AccountDid, PublicKeyBytes> = HashMap::new();
        did_overrides.insert(admin_did.clone(), admin.signer.public_key());
        owner_repos.iter().for_each(|(_, owner)| {
            did_overrides
                .entry(AccountDid::from(owner.clone()))
                .or_insert_with(|| owner_signer(seed, owner).public_key());
        });

        let seed_repo = owner_repos
            .first()
            .map(|(repo, _)| repo.clone())
            .or_else(|| hosted.first().cloned())
            .ok_or(OpenError::NoRepos)?;

        let clock = Arc::new(ManualClock::new(UnixMicros::new(START_MICROS)));
        let faults = Arc::new(Faults::default());
        let responder = build_responder(
            Arc::clone(&faults),
            pubkey_map(&admin, strangers.iter()),
            did_overrides,
            plc.clone(),
            plc_signer().public_key(),
        );
        let entropy = Arc::new(SeededEntropy::new(seed ^ 0x5eed_0050));
        let lfs = knot_xrpc::LfsWeb::new(
            knot_acl::Lfs::new(knot_lfs::LfsHandle::open(
                knot_lfs::LfsStorePath::new(root.join("lfs")),
                knot_lfs::LfsSize::new(64 * 1024 * 1024),
                knot_lfs::FreeSpaceFloor::new(0),
            )?),
            8,
        );
        let knot_aud = knot.clone();
        let did_document = knot_did_document(&knot, &knot_pubkey, &knot_service_url);
        let (router, boot_state) = assemble_router(StateParts {
            layout: layout.clone(),
            index: Arc::clone(&index),
            repo_indexes: knot_acl::RepoIndexes::new(repo_indexes),
            responder,
            secrets,
            entropy: entropy as Arc<dyn Entropy>,
            admins: BTreeSet::from([admin_did.clone()]),
            admission,
            knot: knot.clone(),
            knot_hostname: hostname,
            meta_path,
            knot_service_url,
            service_owner: admin_did.clone(),
            clock: Arc::clone(&clock),
            lfs,
            plc,
            did_document,
            indexers: Indexers::default(),
        });

        let social: Mutex<HashMap<RepoDid, SocialProgress>> = Mutex::new(
            owner_repos
                .iter()
                .filter_map(|(repo, _)| {
                    let opened = layout.open(repo).ok()?;
                    let main = RefName::new("refs/heads/main").expect("main ref");
                    let pull = RefName::new("refs/heads/pull").expect("pull ref");
                    let base = opened.find_ref(&main).ok()??;
                    let head = opened.find_ref(&pull).ok()??;
                    Some((repo.clone(), SocialProgress::new(base, head)))
                })
                .collect(),
        );

        let harness = Self {
            _dir: None,
            clock,
            faults,
            layout,
            index,
            knot_aud,
            router,
            boot_state,
            admin,
            operator: None,
            strangers,
            indexers: Vec::new(),
            subjects,
            seed_repo,
            social,
            options: maintenance_options(),
            maintain_lock: Mutex::new(()),
            socket: tokio::sync::OnceCell::new(),
        };
        Ok((harness, RealActors { owner_repos, seed }))
    }

    pub(crate) async fn boot_surfaces(&self) {
        let boot = Arc::clone(&self.boot_state);
        let failed =
            tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&boot))
                .await
                .expect("enable_surfaces must finish");
        assert_eq!(failed, 0, "enable_surfaces must report zero failures");
    }

    pub(crate) fn router(&self) -> Router {
        self.router.clone()
    }

    pub(crate) async fn socket_addr(&self) -> std::net::SocketAddr {
        *self
            .socket
            .get_or_init(|| async {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                    .await
                    .expect("bind the sim socket");
                let addr = listener.local_addr().expect("sim socket address");
                let router = self.router();
                tokio::spawn(async move {
                    let _ = axum::serve(
                        listener,
                        router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
                    )
                    .await;
                });
                addr
            })
            .await
    }

    // this comes after every frame the stream can replay so seeing it means the replay is done
    pub(crate) fn publish_canary(&self, tag: &[u8]) {
        let log = &self.boot_state.firehose;
        log.raise_floor(UnixMicros::new(CANARY_FLOOR_MICROS));
        log.reserve()
            .fulfill_frame(self.knot_repo(), Bytes::copy_from_slice(tag));
    }

    pub(crate) fn now_seconds(&self) -> UnixSeconds {
        UnixSeconds::new((self.clock.now_unix_micros().get() / 1_000_000) as i64)
    }

    pub(crate) fn knot_repo(&self) -> &RepoDid {
        &self.boot_state.knot_repo
    }

    pub(crate) fn advance(&self, delta: std::time::Duration) {
        self.clock.advance(delta);
    }

    pub(crate) fn maintain(&self, repo: &RepoDid) -> Result<(), knot_maintenance::MaintError> {
        let _serialized = self.maintain_lock.lock().expect("maintenance lock");
        let now = self.now_seconds();
        let attempt = || -> Result<(), knot_maintenance::MaintError> {
            let opened = self
                .layout
                .open(repo)
                .map_err(knot_maintenance::MaintError::from)?;
            knot_maintenance::run_repo(&opened, now, &self.options).map(|_| ())
        };
        (1..MAINTAIN_ATTEMPTS).fold(attempt(), |result, _| result.or_else(|_| attempt()))
    }

    pub(crate) fn populate(&self, repo: &RepoDid) {
        let opened = self.layout.open(repo).expect("open created repo");
        write_history(&opened, repo);
    }

    pub(crate) fn seed_social(&self, repo: &RepoDid) {
        let opened = self.layout.open(repo).expect("open created repo");
        let (base, head) = write_pull(&opened, repo);
        self.social
            .lock()
            .expect("social lock")
            .insert(repo.clone(), SocialProgress::new(base, head));
    }

    pub(crate) fn snapshot(&self, round: RoundNumber, repos: &[RepoDid]) -> Snapshot {
        let collaborators = repos
            .iter()
            .map(|repo| {
                let _ = self.index.ensure_collaborators(repo);
                RepoCollaborators {
                    repo: repo.clone(),
                    subjects: subjects(self.index.effective_collaborators(repo)),
                }
            })
            .collect();
        let repo_list = {
            let mut repos = self
                .index
                .hosted_repos()
                .expect("the repo directories list");
            repos.sort();
            repos
        };
        let private = repo_list
            .iter()
            .filter(|repo| {
                self.index.visibility_of(repo)
                    == Resolved::Ready(Some(knot_types::Visibility::Private))
            })
            .cloned()
            .collect();
        let covered = match self.index.covered_pairs(self.now_seconds()) {
            Resolved::Ready(covered) => covered.live,
            Resolved::Warming => Vec::new(),
        };
        Snapshot {
            round,
            clock_micros: self.clock.now_unix_micros(),
            members: subjects(self.index.effective_members()),
            blocked: subjects(self.index.blocked()),
            repos: repo_list,
            collaborators,
            private,
            covered,
        }
    }
}

fn actor(host: &str, seed: u64) -> Actor {
    Actor {
        host: KnotHostname::new(host).expect("actor hostname"),
        did: AccountDid::new(format!("did:web:{host}")).expect("actor did"),
        signer: K256Signer::generate(&SeededEntropy::new(seed)),
    }
}

fn pubkey_map<'a>(
    admin: &Actor,
    others: impl Iterator<Item = &'a Actor>,
) -> HashMap<KnotHostname, PublicKeyBytes> {
    std::iter::once((admin.host.clone(), admin.signer.public_key()))
        .chain(others.map(|actor| (actor.host.clone(), actor.signer.public_key())))
        .collect()
}

pub(crate) fn plc_signer() -> K256Signer {
    K256Signer::generate(&SeededEntropy::new(7))
}

fn build_responder(
    faults: Arc<Faults>,
    pubkeys: HashMap<KnotHostname, PublicKeyBytes>,
    did_overrides: HashMap<AccountDid, PublicKeyBytes>,
    plc: Url,
    plc_pubkey: PublicKeyBytes,
) -> Responder {
    Box::new(move |request: &HttpRequest| {
        let not_found = || HttpResponse {
            status: http::StatusCode::NOT_FOUND,
            headers: http::HeaderMap::new(),
            body: Bytes::new(),
        };
        let Ok(host) = KnotHostname::new(request.url.host_str().unwrap_or_default()) else {
            return Ok(not_found());
        };
        if faults.is_dropped(&host) {
            return Err(NetworkError::Timeout(
                "identity resolution dropped by simulation".to_string(),
            ));
        }
        if request.method == http::Method::POST {
            return Ok(ok_body(Bytes::new()));
        }
        let is_plc = request.url.host() == plc.host();
        let requested_did = if is_plc {
            request
                .url
                .path_segments()
                .and_then(|mut segments| segments.rfind(|segment| !segment.is_empty()))
                .and_then(|segment| AccountDid::new(segment).ok())
        } else {
            AccountDid::new(format!("did:web:{host}")).ok()
        };
        let Some(requested_did) = requested_did else {
            return Ok(not_found());
        };
        if let Some(sec1) = did_overrides.get(&requested_did) {
            return Ok(ok_body(did_doc(&requested_did, sec1)));
        }
        if is_plc {
            return Ok(ok_body(did_doc(&requested_did, &plc_pubkey)));
        }
        match pubkeys.get(&host) {
            Some(sec1) => Ok(ok_body(did_doc(&requested_did, sec1))),
            None => Ok(not_found()),
        }
    })
}

fn did_doc(did: &AccountDid, sec1: &PublicKeyBytes) -> Bytes {
    let multikey = knot_types::crypto::multikey(0xe7, sec1.as_bytes());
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
                "serviceEndpoint": PDS_ENDPOINT
            }]
        }))
        .expect("did doc serializes"),
    )
}

fn ok_body(body: Bytes) -> HttpResponse {
    HttpResponse {
        status: http::StatusCode::OK,
        headers: http::HeaderMap::new(),
        body,
    }
}

fn seed_on_disk(layout: &Layout, did: &RepoDid) {
    let repo = layout.create(did).expect("create seed repo");
    write_history(&repo, did);
}

fn identity() -> Identity {
    Identity {
        name: AuthorName::new("nel"),
        email: Email::new("nel@oyster.cafe"),
        time: UnixSeconds::new(1_700_000_000),
        offset_seconds: 0,
    }
}

fn write_history(repo: &Repo, did: &RepoDid) {
    let identity = identity();
    let main = RefName::new("refs/heads/main").expect("main ref");
    let first_tree = repo
        .write_staged_tree(
            Oid::from_hex(EMPTY_TREE).expect("empty tree"),
            &[StagedChange {
                path: knot_types::RepoPath::new("README.md").unwrap(),
                action: StagedAction::Put {
                    content: format!("# {did}\n").into_bytes(),
                    kind: EntryKind::Blob,
                },
            }],
        )
        .expect("first tree");
    let root = repo
        .write_commit(&NewCommit {
            tree: first_tree,
            parents: Vec::new(),
            author: identity.clone(),
            committer: identity.clone(),
            message: "root".to_string(),
            extra_headers: Vec::new(),
        })
        .expect("root commit");
    let second_tree = repo
        .write_staged_tree(
            first_tree,
            &[StagedChange {
                path: knot_types::RepoPath::new("src/main.rs").unwrap(),
                action: StagedAction::Put {
                    content: b"fn main() {}\n".to_vec(),
                    kind: EntryKind::Blob,
                },
            }],
        )
        .expect("second tree");
    let tip = repo
        .write_commit(&NewCommit {
            tree: second_tree,
            parents: vec![root],
            author: identity.clone(),
            committer: identity,
            message: "add main".to_string(),
            extra_headers: Vec::new(),
        })
        .expect("second commit");
    repo.update_ref(&RefUpdate::Create {
        name: main.clone(),
        new: tip,
    })
    .expect("create main");
    repo.set_head(&main.branch_name().expect("main becomes a branch name"))
        .expect("set head");
}

pub fn write_pull(repo: &Repo, did: &RepoDid) -> (Oid, Oid) {
    let main = RefName::new("refs/heads/main").expect("main ref");
    if repo.find_ref(&main).ok().flatten().is_none() {
        write_history(repo, did);
    }
    let pull = RefName::new("refs/heads/pull").expect("pull ref");
    let base = repo
        .find_ref(&main)
        .expect("main exists")
        .expect("main tip");
    let base_tree = repo
        .find_commit(repo.peel_to_commit(base).unwrap())
        .expect("base commit")
        .tree
        .oid();
    let identity = identity();
    let head_tree = repo
        .write_staged_tree(
            base_tree,
            &[StagedChange {
                path: knot_types::RepoPath::new("feature.txt").unwrap(),
                action: StagedAction::Put {
                    content: b"feature\n".to_vec(),
                    kind: EntryKind::Blob,
                },
            }],
        )
        .expect("head tree");
    let head = repo
        .write_commit(&NewCommit {
            tree: head_tree,
            parents: vec![base],
            author: identity.clone(),
            committer: identity,
            message: "feature".to_string(),
            extra_headers: Vec::new(),
        })
        .expect("head commit");
    repo.set_reference(&pull, head).expect("set pull");
    (base, head)
}

fn seed_manifest(
    repo_indexes: &knot_index::RepoIndexes,
    secrets: &SealedStore,
    knot: &KnotId,
    owner: &AccountDid,
    repo: &RepoDid,
) {
    use knot_record::manifest::{MANIFEST_RKEY, ManifestMeta, ManifestRecord, manifest_collection};

    let body = ManifestRecord::new(
        OwnerDid::from(owner.clone()),
        RepoName::new("anemone").expect("name"),
        ManifestMeta::default(),
        UnixSeconds::new(1),
        owner.clone(),
    )
    .expect("manifest")
    .body()
    .expect("manifest body");
    let address = knot_types::RecordAddress::new(
        manifest_collection(),
        RecordRkey::new(MANIFEST_RKEY).expect("manifest rkey"),
    );
    let signer = secrets.signer(knot).expect("knot signer");
    repo_indexes
        .seed_record(
            repo,
            &address,
            &body,
            &knot_record::CommitSigner::new(&signer),
        )
        .expect("seed manifest");
}

fn subjects(resolved: Resolved<Vec<AccountDid>>) -> Vec<AccountDid> {
    match resolved {
        Resolved::Ready(subjects) => subjects,
        Resolved::Warming => Vec::new(),
    }
}

fn distinct_members(index: &Index) -> Vec<AccountDid> {
    subjects(index.effective_members())
}

fn maintenance_options() -> knot_maintenance::Options {
    knot_maintenance::Options {
        repack_max_objects: knot_types::ObjectCount::new(1_000_000),
        geometric_factor: knot_maintenance::GeometricFactor::full_repack(),
        loose_threshold: knot_types::ObjectCount::new(0),
        prune_grace: knot_maintenance::PruneGrace::from_secs(NO_PRUNE_EXPIRY_GRACE_SECS),
        full_repack_interval: knot_maintenance::FullRepackInterval::from_secs(432_000),
        reflog_floor: knot_maintenance::ReflogRetention::from_secs(
            NO_REFLOG_EXPIRY_FLOOR_SECS as u64,
        ),
        commit_graph: true,
        multi_pack_index: true,
        bitmap: true,
    }
}

struct StateParts {
    layout: Layout,
    index: Arc<Index>,
    repo_indexes: knot_acl::RepoIndexes,
    responder: Responder,
    secrets: Arc<SealedStore>,
    entropy: Arc<dyn Entropy>,
    admins: BTreeSet<AccountDid>,
    admission: AdmissionPolicy,
    knot: KnotId,
    knot_hostname: KnotHostname,
    meta_path: PathBuf,
    knot_service_url: KnotServiceUrl,
    service_owner: AccountDid,
    clock: Arc<ManualClock>,
    lfs: knot_xrpc::LfsWeb,
    plc: Url,
    did_document: serde_json::Value,
    indexers: Indexers,
}

type FakeState = Arc<XrpcState<FakeHttp<Responder>, Arc<ManualClock>>>;

fn assemble_router(parts: StateParts) -> (Router, FakeState) {
    let StateParts {
        layout,
        index,
        repo_indexes,
        responder,
        secrets,
        entropy,
        admins,
        admission,
        knot,
        knot_hostname,
        meta_path,
        knot_service_url,
        service_owner,
        clock,
        lfs,
        plc,
        did_document,
        indexers,
    } = parts;
    let atproto = Arc::new(Atproto::new(
        FakeHttp::new(responder),
        Arc::clone(&clock),
        knot.clone(),
        knot_atproto::PlcDirectory::new(plc).expect("plc directory"),
        Some(
            knot_atproto::Slingshot::new("https://index.tangled.network".parse().unwrap()).unwrap(),
        ),
    ));
    let outbox = knot_xrpc::Outbox::open(&meta_path, Default::default());
    let state = Arc::new(XrpcState {
        imports: knot_xrpc::imports::ImportQueue::channel().0,
        handover_sessions: Arc::new(knot_xrpc::handover::HandoverSessions::default()),
        repos: knot_acl::Repos::new(layout.clone()),
        index: Arc::clone(&index),
        repo_indexes,
        atproto,
        secrets,
        entropy,
        invite_codes: Default::default(),
        admins,
        admission,
        contribution_policy: knot_types::ContributionPolicy::Anyone,
        knot_repo: knot_xrpc::knot_repo(&knot).unwrap(),
        knot_did: knot,
        knot_hostname,
        meta_path,
        knot_service_url,
        writes: Arc::new(knot_resource::SubjectLimiter::new(
            knot_resource::RateLimit {
                burst: knot_xrpc::Burst::literal(1_000),
                refill: knot_xrpc::RefillMicros::literal(1_000),
            },
        )),
        social_budget: knot_resource::SocialBudgetBytes::new(1 << 28),
        limiter: Arc::new(PreAuthLimiter::with_config(LimitConfig {
            rate: None,
            per_peer_inflight: Some(PerPeerInflight::new(4096)),
            global_inflight: Some(GlobalInflight::new(4096)),
        })),
        cob_locks: Arc::new(CobLocks::default()),
        reservations: Arc::new(Reservations::new(
            ReservationTtl::new(1_000_000),
            PerActorQuota::new(256),
            GlobalQuota::new(256),
        )),
        proxy_trust: knot_types::ProxyTrust::default(),
        byte_limits: ByteLimits {
            body: BodyLimit::new(256 * 1024),
            response: ResponseLimit::new(8 * 1024 * 1024),
            pack: MaxWireBytes::new(1024 * 1024 * 1024),
            ..ByteLimits::default()
        },
        budgets: Budgets {
            tree_last_commit: TreeReadBudget::new(ReadBudget::Unbounded),
            blob_last_commit: BlobReadBudget::new(ReadBudget::Unbounded),
            languages: LanguagesReadBudget::new(ReadBudget::Unbounded),
        },
        git_http: Arc::new(FakeHttp::new(|_request: &HttpRequest| {
            Err(NetworkError::Connect(
                "simulation serves no git upstream".to_string(),
            ))
        })),
        pack_limits: knot_pack::PackLimits::default(),
        service_owner,
        legacy_admin_secret: None,
        description: Default::default(),
        firehose: Arc::new(EventLog::new(
            Arc::clone(&clock),
            knot_events::ReplayBounds::new(
                knot_events::ReplayEvents::new(4096).expect("replay event maximum is nonzero"),
                knot_events::ReplayBytes::new(64 << 20).expect("replay byte maximum is nonzero"),
            ),
        )),
        subscriber_admission: Arc::new(SubscriberAdmission::new(
            GlobalSubscriberLimit::new(256),
            PerPeerSubscriberLimit::new(64),
        )),
        maintenance: knot_maintenance::MaintenanceHandle::disabled(),
        appview: knot_types::AppviewEndpoint::new("https://tangled.test").unwrap(),
        slots: knot_resource::Slots::testing(8),
        lfs,
        catalog: Arc::new(knot_messages::Catalog::defaults()),
        rkeys: Default::default(),
        read_only: false,
        outbox,
        indexers,
        notify: knot_xrpc::notify::NotifyQueue::channel().0,
    });
    let resolver = knot_pack::index_resolver(Arc::clone(&index));
    let (pack_write, pack_adv) = knot_pack::edge_routes(knot_pack::EdgeConfig {
        authenticator: Some(knot_xrpc::read_authenticator(Arc::clone(&state))),
        ..knot_pack::EdgeConfig::serving(
            knot_acl::Repos::new(layout),
            resolver,
            Arc::clone(&clock) as Arc<dyn Clock>,
        )
    });
    (
        pack_write
            .merge(pack_adv.into_router())
            .merge(knot_xrpc::router(Arc::clone(&state)))
            .route(
                "/.well-known/did.json",
                get(move || {
                    let document = did_document.clone();
                    async move { Json(document) }
                }),
            ),
        state,
    )
}

#[derive(Debug)]
pub enum OpenError {
    MasterKeyEnv(String),
    MasterKeyDecode,
    NoAdmin,
    NoRepos,
    Config(knot_config::LoadError),
    Git(knot_git::GitError),
    Secrets(knot_secrets::SecretsError),
    Lfs(knot_lfs::LfsError),
    Index(knot_index::IndexError),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MasterKeyEnv(name) => write!(f, "{name} is not set"),
            Self::MasterKeyDecode => write!(f, "master key is not valid base64"),
            Self::NoAdmin => write!(f, "config lists no admin"),
            Self::NoRepos => write!(f, "target hosts no repos to sample"),
            Self::Config(error) => write!(f, "read config: {error}"),
            Self::Git(error) => write!(f, "open target repos: {error}"),
            Self::Secrets(error) => write!(f, "open sealed key store: {error}"),
            Self::Index(error) => write!(f, "rebuild index: {error}"),
            Self::Lfs(error) => write!(f, "open lfs store: {error}"),
        }
    }
}

impl std::error::Error for OpenError {}

impl From<knot_git::GitError> for OpenError {
    fn from(error: knot_git::GitError) -> Self {
        Self::Git(error)
    }
}

impl From<knot_secrets::SecretsError> for OpenError {
    fn from(error: knot_secrets::SecretsError) -> Self {
        Self::Secrets(error)
    }
}

impl From<knot_lfs::LfsError> for OpenError {
    fn from(error: knot_lfs::LfsError) -> Self {
        Self::Lfs(error)
    }
}
impl From<knot_index::IndexError> for OpenError {
    fn from(error: knot_index::IndexError) -> Self {
        Self::Index(error)
    }
}
