use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD};
use bobbin_edge_index::ClaimIndex;
use bobbin_knot_proxy::KnotHost;
use bobbin_knot_proxy::KnotProxy;
use bobbin_knot_proxy::KnotProxyError;
use bobbin_knot_proxy::MirrorProxy;
use bobbin_knot_proxy::ProxyResponse;
use bobbin_knot_proxy::Scheme;
use bobbin_languages::{MirrorSource, run_live};
use bobbin_resolver::{HydrantClient, HydrantError, KnotIdentity as RepoKnotIdentity, MiniDoc};
use bobbin_runtime::HttpRequest;
use bobbin_runtime::HttpTransport;
use bobbin_runtime::NetworkError;
use bobbin_runtime::ReqwestHttp;
use bobbin_runtime::{Clock, Entropy, OsEntropy};
use bobbin_types::record::RecordBody;
use bytes::Bytes;
use chrono::{DateTime, TimeDelta, Utc};
use futures::{StreamExt, TryStreamExt};
use http::HeaderMap;
use jacquard_common::deps::fluent_uri::Uri;
use jacquard_common::types::did::Did;
use jacquard_common::types::did_doc::DidDocument;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::AtUri;
use jacquard_common::types::string::Cid;
use jacquard_common::types::string::Handle;
use jacquard_common::types::tid::Tid;
use jacquard_common::types::value::Data;
use jacquard_common::{DefaultStr, IntoStatic};
use jacquard_identity::JacquardResolver;
use jacquard_identity::resolver::{DidStep, IdentityError, PlcSource, ResolverOptions};
use parking_lot::Mutex;
use replicas::{Listener, Sealed, TopicError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{Instrument as _, debug, info, warn};
use url::Url;

use crate::car::{Car, CarError, MAX_CAR_BYTES, Records};
use crate::index::{BootstrapPending, Claims, MAX_RECORDS_PER_SPACE, MEMBERSHIP, PrivateIndex};
use crate::signer::ServiceSigner;

const REGISTER_NOTIFY: &str = "org.tangled.space.registerNotify";
const NOTIFY_WRITE: &str = "org.tangled.space.notifyWrite";
const NOTIFY_LEASE_GRANTED: &str = "org.tangled.knot.notifyLeaseGranted";
const NOTIFY_SPACE_DELETED: &str = "org.tangled.space.notifySpaceDeleted";
const NOTIFY_LEASE_LAPSED: &str = "org.tangled.knot.notifyLeaseLapsed";
pub const NOTICE_METHODS: [&str; 4] = [
    NOTIFY_WRITE,
    NOTIFY_LEASE_GRANTED,
    NOTIFY_SPACE_DELETED,
    NOTIFY_LEASE_LAPSED,
];
const LIST_SPACES: &str = "org.tangled.space.listSpaces";
const LIST_REPO_OPS: &str = "org.tangled.space.listRepoOps";
const DESCRIBE_KNOT: &str = "org.tangled.knot.describeKnot";
const LIST_RECORDS: &str = "com.atproto.repo.listRecords";
const DESCRIBE_REPO: &str = "com.atproto.repo.describeRepo";
const GET_LATEST_COMMIT: &str = "com.atproto.sync.getLatestCommit";
const GET_REPO: &str = "com.atproto.sync.getRepo";
const GET_RECORD: &str = "com.atproto.repo.getRecord";
const RECORD_FETCH_CONCURRENCY: usize = 8;
const LIST_PRIVATE_REPOS: &str = "org.tangled.temp.repo.listPrivateRepos";
const PAGE_LIMIT: usize = 100;
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
const HOST_CONCURRENCY: usize = 4;
const KNOT_RETRY_TTL: Duration = Duration::from_secs(600);
const OVERFLOW_BACKOFF: Duration = Duration::from_secs(3600);
const NOT_HERE_CACHE_SIZE: usize = 65_536;
const NOT_HERE_FIRST: Duration = Duration::from_secs(600);
const NOT_HERE_MAX: Duration = Duration::from_secs(3600);
const PROXY_HEADER: &str = "atproto-proxy";
const NOTIFY_TOKEN_LABEL: &str = "org.tangled.space.confirmNotify";
const NOTICE_QUEUE: usize = 1024;
const MAX_NOTICE_PAYLOAD_BYTES: usize = 64 * 1024;
const MAX_NOTICE_OPS: usize = 1024;
const LOOKUP_CONCURRENCY: usize = 16;
const POCKET_GET_RECORD: &str = "com.bad-example.pocket.getRecord";
const DECLARATION: &str = "org.tangled.repo.declaration";
const COLLABORATOR: &str = "org.tangled.graph.collaborator";
const POCKET_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_POCKET_BODY_BYTES: u64 = 64 * 1024;
const NOT_DECLARED_FIRST: Duration = Duration::from_secs(60);
const NOT_DECLARED_MAX: Duration = Duration::from_secs(3600);
// recheck proven claims this often because pocket doesn't push deletes
const REPROVE: Duration = NOT_DECLARED_MAX;
// a renewal has to be seen before the index stops reading a space at its lease end
const RENEW_AHEAD: TimeDelta = TimeDelta::minutes(10);
const TICK: Duration = Duration::from_secs(60);
// every space is pulled again this often because a lost notice hides a write
const RESYNC: Duration = Duration::from_secs(3600);
const REGISTER_TIMEOUT: Duration = Duration::from_secs(15);
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(16);

#[derive(Debug, thiserror::Error)]
enum SyncError {
    #[error("upstream returned {status}: {error:?}")]
    Upstream {
        status: http::StatusCode,
        error: Option<String>,
        retry_after: Option<Duration>,
    },
    #[error("body too large, {MAX_BODY_BYTES} bytes")]
    TooLarge,
    #[error("pagination didn't finish in {0} pages")]
    Truncated(usize),
    #[error("body read has failed: {0}")]
    Read(String),
    #[error("decode has failed: {0}")]
    Decode(String),
    #[error("no room for the space's records")]
    SpaceTooLarge,
    #[error("host isn't a knot as far as we can see, retrying later")]
    KnotRefused,
    #[error("couldn't look up which knot the space lives on")]
    HomeUnknown,
    #[error(transparent)]
    Proxy(#[from] KnotProxyError),
    #[error(transparent)]
    Car(#[from] CarError),
    #[error(transparent)]
    Hydrant(#[from] HydrantError),
}

impl SyncError {
    fn repo_size_refused(&self) -> bool {
        matches!(self, Self::TooLarge) || self.error_name() == Some("RequestTooLarge")
    }

    fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::Upstream { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    fn error_name(&self) -> Option<&str> {
        match self {
            SyncError::Upstream { error, .. } => error.as_deref(),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct RegisteredNotify {
    created: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpacesPage {
    #[serde(default)]
    spaces: Vec<SpaceView>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpaceView {
    #[serde(rename = "uri")]
    did: Did<DefaultStr>,
    expires_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpsPage {
    #[serde(default)]
    ops: Vec<OpEntry>,
    cursor: Option<Tid>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpEntry {
    rev: Tid,
    #[serde(flatten)]
    change: Change,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Create,
    Update,
    Delete,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct LatestCommit {
    rev: Tid,
}

#[derive(Deserialize)]
struct DescribedRepo {
    collections: Vec<Nsid<DefaultStr>>,
}

#[derive(Deserialize)]
struct DescribedKnot {
    did: Did<DefaultStr>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordsPage {
    #[serde(default)]
    records: Vec<RecordEntry>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct RecordEntry {
    uri: AtUri<DefaultStr>,
    cid: Cid<DefaultStr>,
    value: Value,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: String,
}

#[derive(Deserialize)]
struct DeclarationRecord {
    value: Declaration,
}

#[derive(Deserialize)]
struct Declaration {
    repo: Did<DefaultStr>,
}

#[derive(Clone, Debug)]
enum KnotIdentity {
    Known(Did<DefaultStr>),
    RefusedUntil(Instant),
}

struct Knot {
    host: KnotHost,
    did: Did<DefaultStr>,
}

impl Knot {
    fn auth<'a>(&'a self, audience: &'a Did<DefaultStr>) -> Auth<'a> {
        Auth {
            knot: &self.did,
            audience,
        }
    }
}

// via the mirror our token is for the mirror, and it signs a new one for the knot
struct Auth<'a> {
    knot: &'a Did<DefaultStr>,
    audience: &'a Did<DefaultStr>,
}

struct NotHere {
    until: tokio::time::Instant,
    backoff: Duration,
}

#[derive(Serialize)]
pub struct NotifyRegistration {
    endpoint: Url,
    token: String,
}

impl NotifyRegistration {
    /// every instance with the key gets the same token, and any can answer confirmNotify
    pub fn new(endpoint: Url, signer: &ServiceSigner) -> Self {
        Self {
            endpoint,
            token: signer.shared_token(NOTIFY_TOKEN_LABEL),
        }
    }

    pub fn token(&self) -> &str {
        &self.token
    }
}

struct Mirror {
    proxy: Arc<MirrorProxy>,
    did: Did<DefaultStr>,
    registration: Arc<NotifyRegistration>,
    register_http: reqwest::Client,
    registration_uncertain: AtomicBool,
}

struct Pocket {
    http: Arc<dyn HttpTransport>,
    origin: Url,
    audience: Did<DefaultStr>,
}

struct Undeclared {
    manifest: (Did<DefaultStr>, String),
    until: Instant,
    backoff: Duration,
}

/// a knot notice the mirror passed on, by what it means for the spaces it mentions
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceNotice {
    LeaseGranted(Vec<Did<DefaultStr>>, Box<LeaseGrant>),
    Changed(Vec<Did<DefaultStr>>),
    /// a commit that touched the manifest or collaborators. this and `Gone` lock the space
    /// as soon as they're heard
    Members(Vec<Did<DefaultStr>>, Option<Tid>),
    Gone(Vec<Did<DefaultStr>>),
    Write(Box<WriteNotice>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseGrant {
    origin: Url,
    expiries: HashMap<Did<DefaultStr>, DateTime<Utc>>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct WriteNotice {
    repo: Did<DefaultStr>,
    origin: Url,
    rev: Tid,
    prev_rev: Tid,
    ops: Vec<Change>,
    encoded_car: String,
    membership: bool,
}

impl std::fmt::Debug for WriteNotice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WriteNotice")
            .field("repo", &self.repo)
            .field("rev", &self.rev)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct Change {
    action: Action,
    collection: Nsid<DefaultStr>,
    rkey: Rkey<DefaultStr>,
    cid: Option<Cid<DefaultStr>>,
}

impl Change {
    fn membership(&self) -> bool {
        MEMBERSHIP.contains(&self.collection.as_str())
    }

    fn prepare(
        self,
        repo: &Did<DefaultStr>,
        records: &mut Records<'_, '_>,
    ) -> Result<Mutation, SyncError> {
        let body = match self.action {
            Action::Create | Action::Update => {
                let cid = self
                    .cid
                    .and_then(|cid| cid.to_ipld().ok())
                    .ok_or_else(|| SyncError::Decode("write op has no valid CID".to_owned()))?;
                Some(records.record(repo, &self.collection, &self.rkey, cid)?)
            }
            Action::Delete => None,
            Action::Other => return Err(SyncError::Decode("unknown write action".to_owned())),
        };
        Ok(Mutation {
            collection: self.collection,
            rkey: self.rkey,
            body,
        })
    }
}

#[derive(PartialEq, Eq)]
enum Bootstrap {
    Snapshot,
    Paged,
}

struct Mutation {
    collection: Nsid<DefaultStr>,
    rkey: Rkey<DefaultStr>,
    body: Option<RecordBody>,
}

impl Mutation {
    fn membership(&self) -> bool {
        MEMBERSHIP.contains(&self.collection.as_str())
    }
}

impl SpaceNotice {
    fn bootstrap_candidates(&self) -> &[Did<DefaultStr>] {
        match self {
            Self::LeaseGranted(repos, _) | Self::Changed(repos) | Self::Members(repos, _) => repos,
            Self::Write(write) => std::slice::from_ref(&write.repo),
            Self::Gone(_) => &[],
        }
    }

    /// a commit whose ops can't be read counts as a membership change
    pub fn write(repos: Vec<Did<DefaultStr>>, body: &Value, origin: Option<&str>) -> Self {
        let membership = !body["ops"].as_array().is_some_and(|ops| {
            ops.iter().all(|op| {
                op["collection"]
                    .as_str()
                    .is_some_and(|c| !MEMBERSHIP.contains(&c))
            })
        });
        let rev = body["rev"].as_str().and_then(|rev| Tid::new(rev).ok());
        let write = (|| {
            let [repo] = repos.as_slice() else {
                return None;
            };
            // the mirror checked the knot signed this, so only the space gets checked here
            if body["space"].as_str() != Some(repo.as_str()) || !body["spaces"].is_null() {
                return None;
            }
            let origin = Url::parse(origin?).ok()?;
            let rev = rev.clone()?;
            let prev_rev = Tid::new(body["prevRev"].as_str()?).ok()?;
            if !prev_rev.older_than(&rev) {
                return None;
            }
            let encoded_car = body["blocks"]["$bytes"].as_str()?;
            let raw_ops = body["ops"].as_array()?;
            if raw_ops.len() > MAX_NOTICE_OPS {
                return None;
            }
            let mut left = MAX_NOTICE_PAYLOAD_BYTES.checked_sub(encoded_car.len())?;
            for op in raw_ops {
                for field in ["collection", "rkey", "cid", "action"] {
                    left = left.checked_sub(op[field].as_str().map_or(0, str::len))?;
                }
            }
            let ops = Vec::<Change>::deserialize(&body["ops"]).ok()?;
            Some(WriteNotice {
                repo: repo.clone(),
                origin,
                rev,
                prev_rev,
                ops,
                encoded_car: encoded_car.to_owned(),
                membership,
            })
        })();
        match write {
            Some(write) => Self::Write(Box::new(write)),
            None if membership => Self::Members(repos, rev),
            None => Self::Changed(repos),
        }
    }
}

/// the notice as the mirror sent it, so instances on different revisions read each other's
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MirrorNotice {
    method: String,
    body: Value,
    origin: Option<String>,
}

impl MirrorNotice {
    pub fn new(method: &str, body: Value, origin: Option<&str>) -> Self {
        Self {
            method: method.to_owned(),
            body,
            origin: origin.map(str::to_owned),
        }
    }

    pub fn spaces(&self) -> Vec<Did<DefaultStr>> {
        match (&self.body["space"], &self.body["spaces"]) {
            (space @ Value::String(_), _) => vec![space],
            (_, Value::Array(spaces)) => spaces.iter().collect(),
            _ => Vec::new(),
        }
        .into_iter()
        .filter_map(|space| Did::new_owned(space.as_str()?).ok())
        .collect()
    }

    fn lease_granted(&self, repos: Vec<Did<DefaultStr>>) -> SpaceNotice {
        let Some(origin) = self.origin.as_deref().and_then(|raw| Url::parse(raw).ok()) else {
            return SpaceNotice::Changed(repos);
        };
        let expiries: HashMap<_, _> = self.body["leases"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|lease| {
                let repo = Did::new_owned(lease["space"].as_str()?).ok()?;
                let expiry = DateTime::parse_from_rfc3339(lease["expiresAt"].as_str()?).ok()?;
                Some((repo, expiry.to_utc()))
            })
            .collect();
        if expiries.is_empty() {
            SpaceNotice::Changed(repos)
        } else {
            SpaceNotice::LeaseGranted(repos, Box::new(LeaseGrant { origin, expiries }))
        }
    }

    fn decode(&self) -> SpaceNotice {
        let spaces = self.spaces();
        match self.method.as_str() {
            NOTIFY_WRITE => SpaceNotice::write(spaces, &self.body, self.origin.as_deref()),
            NOTIFY_LEASE_GRANTED => self.lease_granted(spaces),
            NOTIFY_SPACE_DELETED | NOTIFY_LEASE_LAPSED => SpaceNotice::Gone(spaces),
            // unknown methods come from a newer instance and count as a roster change
            _ => SpaceNotice::Members(spaces, None),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RelayError {
    #[error("private sync is behind on notices")]
    Full,
    #[error(transparent)]
    Topic(#[from] TopicError),
}

/// a space stops being readable when its notice goes in, not when the worker gets to it
#[derive(Clone)]
pub struct Notices {
    inbox: mpsc::Sender<QueuedNotice>,
    index: Arc<PrivateIndex>,
    topic: Option<Sealed>,
}

struct QueuedNotice {
    notice: SpaceNotice,
    pending: Option<Arc<BootstrapPending>>,
}

pub struct NoticeInbox(mpsc::Receiver<QueuedNotice>);

impl NoticeInbox {
    pub fn try_recv(&mut self) -> Option<SpaceNotice> {
        self.0.try_recv().ok().map(|queued| queued.notice)
    }
}

impl Notices {
    pub fn channel(capacity: usize, index: Arc<PrivateIndex>) -> (Self, NoticeInbox) {
        let (inbox, receiver) = mpsc::channel(capacity);
        (
            Self {
                inbox,
                index,
                topic: None,
            },
            NoticeInbox(receiver),
        )
    }

    pub fn with_topic(mut self, topic: Sealed) -> Self {
        self.topic = Some(topic);
        self
    }

    /// with a topic, this instance gets the notice back from the topic, not directly
    pub async fn relay(&self, notice: MirrorNotice) -> Result<(), RelayError> {
        match &self.topic {
            Some(topic) => {
                let data = serde_json::to_vec(&notice).expect("a notice is json");
                Ok(topic.publish(&data).await?)
            }
            None => self.send(notice.decode()).map_err(|_| RelayError::Full),
        }
    }

    fn relock(&self) {
        let repos = self.index.hear_again();
        // a full inbox drops these, and the next tick marks the unsettled spaces for a pull
        let _ = self.send(SpaceNotice::Changed(repos));
    }

    pub fn public_claimed(&self, repo: &Did<DefaultStr>) {
        if self.index.contains(repo) {
            let _ = self.send(SpaceNotice::Gone(vec![repo.clone()]));
        }
    }

    pub fn send(&self, notice: SpaceNotice) -> Result<(), SpaceNotice> {
        match &notice {
            SpaceNotice::Members(repos, rev) => self.index.notice(repos, rev.as_ref()),
            SpaceNotice::Write(write) if write.membership => {
                self.index
                    .notice(std::slice::from_ref(&write.repo), Some(&write.rev));
            }
            SpaceNotice::Gone(repos) => self.index.gone(repos),
            SpaceNotice::LeaseGranted(..) | SpaceNotice::Changed(_) | SpaceNotice::Write(_) => {}
        }
        let Ok(permit) = self.inbox.try_reserve() else {
            return Err(notice);
        };
        let pending = notice
            .bootstrap_candidates()
            .iter()
            .any(|repo| self.index.watermark(repo).is_none())
            .then(|| self.index.bootstrap_pending());
        permit.send(QueuedNotice { notice, pending });
        Ok(())
    }
}

impl Listener for Notices {
    fn heard(&self, data: &[u8]) -> bool {
        match serde_json::from_slice::<MirrorNotice>(data) {
            Ok(notice) => self.send(notice.decode()).is_ok(),
            Err(error) => {
                warn!(%error, "a notice on the topic didn't decode, so it could have named any space");
                self.relock();
                true
            }
        }
    }

    fn deaf(&self) {
        self.index.deafen();
    }

    fn hearing(&self) {
        self.relock();
    }
}

type Manifest = (Did<DefaultStr>, String);

#[derive(Default)]
struct Dirty {
    retry: Option<Retry>,
    pending: Option<Arc<BootstrapPending>>,
    lease: Option<(Url, DateTime<Utc>)>,
}

#[derive(Clone, Copy)]
struct Retry {
    at: Instant,
    backoff: Duration,
    cause: RetryCause,
}

#[derive(Clone, Copy)]
enum RetryCause {
    LeaseGrant,
    Home,
    Bootstrap(Option<Duration>),
}

struct RepoHome {
    host: KnotHost,
    doc: MiniDoc,
}

fn repo_minidoc(doc: DidDocument) -> MiniDoc {
    MiniDoc {
        handle: Handle::new_static("handle.invalid").expect("handle.invalid is a valid handle"),
        pds: doc
            .pds_endpoint()
            .and_then(|uri| Url::parse(uri.as_str()).ok()),
        signing_key: doc.atproto_public_key().ok().flatten(),
        did: doc.id,
    }
}

// uncached so the next sync uses a moved repo's new knot
struct HomeDirectory(JacquardResolver<ReqwestHttp>);

impl HomeDirectory {
    fn new(plc: &Url, allow_private: bool) -> anyhow::Result<Self> {
        anyhow::ensure!(
            matches!(plc.scheme(), "http" | "https")
                && plc.query().is_none()
                && plc.fragment().is_none(),
            "invalid private sync PLC directory URL"
        );
        let base = Uri::parse(format!("{}/", plc.as_str().trim_end_matches('/'))).map_err(
            |(error, _)| anyhow::anyhow!("invalid private sync PLC directory URL: {error}"),
        )?;
        let mut http = ReqwestHttp::new(
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
        );
        if !allow_private {
            http = http.public_only(&[])?;
        }
        let options = ResolverOptions {
            plc_source: PlcSource::PlcDirectory { base },
            did_order: vec![DidStep::DidWebHttps, DidStep::PlcHttp],
            ..Default::default()
        };
        Ok(Self(JacquardResolver::new(http, options)))
    }

    async fn resolve(&self, did: &Did) -> Result<DidDocument, Box<IdentityError>> {
        let document = tangled_axum::atproto::resolve_did_doc(&self.0, did).await?;
        if &document.id != did {
            return Err(Box::new(IdentityError::doc_id_mismatch(
                did.clone(),
                document,
            )));
        }
        Ok(document)
    }
}

pub struct SyncWorker {
    hydrant: HydrantClient,
    homes: HomeDirectory,
    proxy: Arc<KnotProxy>,
    signer: Arc<ServiceSigner>,
    index: Arc<PrivateIndex>,
    claims: Arc<ClaimIndex>,
    clock: Arc<dyn Clock>,
    entropy: Arc<dyn Entropy>,
    poll_interval: Duration,
    scheme: Scheme,
    knot_dids: Mutex<HashMap<KnotHost, KnotIdentity>>,
    overflows: Mutex<HashMap<Did<DefaultStr>, Instant>>,
    not_here: Mutex<HashMap<(KnotHost, Did<DefaultStr>), NotHere>>,
    mirror: Option<Mirror>,
    pocket: Option<Pocket>,
    undeclared: Mutex<HashMap<Did<DefaultStr>, Undeclared>>,
    proven: Mutex<HashMap<Did<DefaultStr>, Instant>>,
    bootstrap_proofs: Mutex<HashMap<Did<DefaultStr>, Manifest>>,
    notices: Notices,
    inbox: Option<NoticeInbox>,
    dirty: Mutex<HashMap<Did<DefaultStr>, Dirty>>,
    /// the last time the mirror listed its held repos, which catches a grant with a lost notice
    recalled: Mutex<Option<Instant>>,
}

impl SyncWorker {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        hydrant: HydrantClient,
        plc_url: &Url,
        proxy: Arc<KnotProxy>,
        signer: Arc<ServiceSigner>,
        index: Arc<PrivateIndex>,
        claims: Arc<ClaimIndex>,
        clock: Arc<dyn Clock>,
        poll_interval: Duration,
        scheme: Scheme,
    ) -> anyhow::Result<Self> {
        let homes = HomeDirectory::new(plc_url, proxy.allows_private_hosts())?;
        let (notices, inbox) = Notices::channel(NOTICE_QUEUE, Arc::clone(&index));
        Ok(Self {
            hydrant,
            homes,
            proxy,
            signer,
            index,
            claims,
            clock,
            entropy: Arc::new(OsEntropy),
            poll_interval,
            scheme,
            knot_dids: Mutex::new(HashMap::new()),
            overflows: Mutex::new(HashMap::new()),
            not_here: Mutex::new(HashMap::new()),
            mirror: None,
            pocket: None,
            undeclared: Mutex::new(HashMap::new()),
            proven: Mutex::new(HashMap::new()),
            bootstrap_proofs: Mutex::new(HashMap::new()),
            notices,
            inbox: Some(inbox),
            dirty: Mutex::new(HashMap::new()),
            recalled: Mutex::new(None),
        })
    }

    pub fn with_entropy(mut self, entropy: Arc<dyn Entropy>) -> Self {
        self.entropy = entropy;
        self
    }

    pub fn with_mirror(
        mut self,
        proxy: Arc<MirrorProxy>,
        did: Did<DefaultStr>,
        registration: Arc<NotifyRegistration>,
    ) -> Result<Self, reqwest::Error> {
        // failed registrations must not trip `proxy`'s read breaker
        let register_http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(REGISTER_TIMEOUT)
            .build()?;
        self.index.enable_languages();
        self.mirror = Some(Mirror {
            proxy,
            did,
            registration,
            register_http,
            registration_uncertain: AtomicBool::new(false),
        });
        Ok(self)
    }

    pub fn with_pocket(
        mut self,
        http: Arc<dyn HttpTransport>,
        origin: Url,
        audience: Did<DefaultStr>,
    ) -> Self {
        self.pocket = Some(Pocket {
            http,
            origin,
            audience,
        });
        self
    }

    pub fn notices(&self) -> Notices {
        self.notices.clone()
    }

    pub fn spawn(mut self, cancel: CancellationToken) -> JoinHandle<()> {
        let inbox = self.inbox.take().filter(|_| self.mirror.is_some());
        let span = tracing::info_span!("space_sync", tangled.visibility = "private");
        tokio::spawn(
            async move {
                let language_cancel = cancel.child_token();
                let sync = async {
                    match inbox {
                        Some(inbox) => self.follow(inbox, cancel).await,
                        None => self.poll(cancel).await,
                    }
                    language_cancel.cancel();
                };
                tokio::join!(sync, self.sync_languages(&language_cancel));
            }
            .instrument(span),
        )
    }

    async fn sync_languages(&self, cancel: &CancellationToken) {
        let (Some(mirror), Some(heads)) = (&self.mirror, self.index.language_heads()) else {
            return;
        };
        let (signer, clock, audience) =
            (self.signer.clone(), self.clock.clone(), mirror.did.clone());
        let source = MirrorSource::new(mirror.proxy.clone()).with_bearer(move |nsid, repo| {
            let now = clock.now_unix_micros().raw() / 1_000_000;
            let token = signer.repo_token(&audience, nsid, now, repo, None);
            header_value(format!("Bearer {token}")).map_err(|err| err.to_string())
        });
        run_live(&source, &self.index.language_rows(), heads, cancel).await;
    }

    async fn poll(&self, cancel: CancellationToken) {
        info!(did = %self.signer.did(), interval = ?self.poll_interval, "polling knots for private spaces");
        loop {
            self.round().await;
            let next_round = self.clock.now_instant() + self.poll_interval;
            loop {
                let wake = self.next_wake(next_round);
                tokio::select! {
                    _ = cancel.cancelled() => return,
                    _ = self.clock.sleep_until(wake) => {}
                }
                let now = self.clock.now_instant();
                if now >= next_round {
                    break;
                }
                self.retry_due(now).await;
            }
        }
    }

    async fn follow(&self, NoticeInbox(mut inbox): NoticeInbox, cancel: CancellationToken) {
        info!(did = %self.signer.did(), "syncing private spaces from the mirror's notices");
        self.register_with_mirror().await;
        self.recall().await;
        let mut next_tick = self.clock.now_instant() + TICK;
        loop {
            let wake = self.next_wake(next_tick);
            tokio::select! {
                _ = cancel.cancelled() => break,
                notice = inbox.recv() => match notice {
                    Some(QueuedNotice { notice, pending }) => {
                        self.note(notice, pending);
                        while let Ok(QueuedNotice { notice, pending }) = inbox.try_recv() {
                            self.note(notice, pending);
                        }
                        self.catch_up().await;
                    }
                    None => break,
                },
                _ = self.clock.sleep_until(wake) => {
                    let now = self.clock.now_instant();
                    if now >= next_tick {
                        self.tick().await;
                        next_tick = self.clock.now_instant() + TICK;
                    } else {
                        self.retry_due(now).await;
                    }
                }
            }
        }
    }

    pub async fn handle(&self, notice: SpaceNotice) {
        self.note(notice, None);
        self.catch_up().await;
    }

    fn note(&self, notice: SpaceNotice, pending: Option<Arc<BootstrapPending>>) {
        let pending = pending.as_ref();
        match notice {
            SpaceNotice::LeaseGranted(repos, grant) => self.mark_granted(repos, pending, &grant),
            SpaceNotice::Changed(repos) | SpaceNotice::Members(repos, _) => {
                self.mark_noticed(repos, pending)
            }
            SpaceNotice::Write(write) => {
                let repo = write.repo.clone();
                if !self.try_write(*write) {
                    self.mark_noticed(std::iter::once(repo), pending);
                }
            }
            SpaceNotice::Gone(repos) => repos.iter().for_each(|repo| {
                self.dirty.lock().remove(repo);
                self.retire(repo);
            }),
        }
    }

    fn try_write(&self, write: WriteNotice) -> bool {
        let WriteNotice {
            repo,
            origin,
            rev,
            prev_rev,
            ops,
            encoded_car,
            ..
        } = write;
        if self.claims.repo(&repo).is_some() {
            self.retire(&repo);
            return true;
        }
        if self.dirty.lock().contains_key(&repo) || self.backing_off(&repo) {
            return false;
        }
        if self.index.origin(&repo).as_ref() == Some(&origin)
            && self
                .index
                .watermark(&repo)
                .is_some_and(|tip| !tip.older_than(&rev))
        {
            return true;
        }
        let Some(noticed) = self.index.notice_base(&repo, &origin, &prev_rev) else {
            return false;
        };
        let applied = (|| {
            let bytes = STANDARD_NO_PAD
                .decode(encoded_car)
                .map_err(|error| SyncError::Decode(error.to_string()))?;
            let car = Car::read(&bytes)?;
            if car.commit(&repo)?.rev != rev {
                return Err(CarError::Commit.into());
            }
            let mut records = car.records();
            let mutations = ops
                .into_iter()
                .map(|op| op.prepare(&repo, &mut records))
                .collect::<Result<Vec<_>, _>>()?;
            self.apply_batch(&repo, rev, mutations)
        })();
        match applied {
            Ok(()) => {
                self.index.caught_up(&repo, noticed);
                true
            }
            Err(error) => {
                debug!(%repo, %error, "couldn't apply write notice, pulling instead");
                false
            }
        }
    }

    fn apply_batch(
        &self,
        repo: &Did<DefaultStr>,
        rev: Tid,
        mut mutations: Vec<Mutation>,
    ) -> Result<(), SyncError> {
        if self.claims.repo(repo).is_some() {
            self.retire(repo);
            return Ok(());
        }
        if mutations.iter().any(Mutation::membership) {
            self.index.notice(std::slice::from_ref(repo), Some(&rev));
        }
        mutations.sort_by_key(|mutation| !mutation.membership());
        for mutation in mutations {
            self.apply_mutation(repo, mutation)?;
        }
        self.finish_batch(repo, rev)
    }

    fn put_record(&self, repo: &Did<DefaultStr>, body: RecordBody) -> Result<(), SyncError> {
        self.index
            .put_record(repo, body)
            .map_err(|_| self.over_capacity(repo))
    }

    fn apply_mutation(&self, repo: &Did<DefaultStr>, mutation: Mutation) -> Result<(), SyncError> {
        if let Some(body) = mutation.body {
            self.put_record(repo, body)?;
        } else {
            self.index
                .delete_record(repo, &mutation.collection, &mutation.rkey);
        }
        Ok(())
    }

    fn finish_batch(&self, repo: &Did<DefaultStr>, rev: Tid) -> Result<(), SyncError> {
        if self.claims.repo(repo).is_some() || self.index.lease_expired(repo) {
            self.retire(repo);
        } else {
            self.index.set_watermark(repo, rev);
        }
        Ok(())
    }

    pub async fn tick(&self) {
        let due = self
            .recalled
            .lock()
            .is_none_or(|recalled| self.clock.now_instant() >= recalled + RESYNC);
        if self.register_with_mirror().await || due {
            self.recall().await;
        }
        self.retire_published();
        self.refresh_expired().await;
        // unsettled spaces get marked, because a notice dropped on a full queue still locked them
        self.mark_dirty(self.index.unsettled());
        self.mark_dirty(self.index.due_for_sync(RESYNC));
        self.catch_up().await;
    }

    fn mark_dirty(&self, repos: Vec<Did<DefaultStr>>) {
        let mut dirty = self.dirty.lock();
        repos.into_iter().for_each(|repo| {
            dirty.entry(repo).or_default();
        });
    }

    fn mark_granted(
        &self,
        repos: Vec<Did<DefaultStr>>,
        pending: Option<&Arc<BootstrapPending>>,
        grant: &LeaseGrant,
    ) {
        let mut dirty = self.dirty.lock();
        let mut scheduled = None;
        for repo in repos {
            let bootstrapped = self.index.watermark(&repo).is_some();
            let lease = grant
                .expiries
                .get(&repo)
                .map(|&expiry| (grant.origin.clone(), expiry));
            let entry = dirty.entry(repo).or_default();
            if lease.is_some() {
                entry.lease = lease;
            }
            if !bootstrapped && entry.pending.is_none() {
                entry.pending = pending.cloned();
            }
            if entry
                .retry
                .is_some_and(|retry| !matches!(retry.cause, RetryCause::Home))
            {
                continue;
            }
            entry.retry = (!bootstrapped).then(|| {
                *scheduled.get_or_insert_with(|| Retry {
                    at: self.clock.now_instant()
                        + Duration::from_millis(self.entropy.next_u64() % 2_001),
                    backoff: Duration::ZERO,
                    cause: RetryCause::LeaseGrant,
                })
            });
        }
    }

    fn mark_noticed(
        &self,
        repos: impl IntoIterator<Item = Did<DefaultStr>>,
        pending: Option<&Arc<BootstrapPending>>,
    ) {
        let mut dirty = self.dirty.lock();
        for repo in repos {
            let pending = pending.filter(|_| self.index.watermark(&repo).is_none());
            let entry = dirty.entry(repo).or_default();
            if entry.pending.is_none() {
                entry.pending = pending.cloned();
            }
            if entry
                .retry
                .is_some_and(|retry| matches!(retry.cause, RetryCause::Home))
            {
                entry.retry = None;
            }
        }
    }

    async fn register_with_mirror(&self) -> bool {
        let Some(mirror) = &self.mirror else {
            return false;
        };
        let nsid = Nsid::new_static(REGISTER_NOTIFY).expect("literal is a valid NSID");
        let response = mirror
            .register_http
            .post(mirror.proxy.host().xrpc_url(&nsid))
            .bearer_auth(self.token(&mirror.did, &nsid))
            .json(&*mirror.registration)
            .send()
            .await;
        let created = match response {
            Ok(response) if response.status() == http::StatusCode::OK => response
                .json::<RegisteredNotify>()
                .await
                .inspect_err(
                    |error| warn!(%error, "couldn't read mirror notice registration response"),
                )
                .ok()
                .map(|registered| registered.created),
            Ok(response) => {
                warn!(status = %response.status(), "mirror refused notice registration");
                None
            }
            Err(error) => {
                warn!(%error, "couldn't register for mirror notices");
                None
            }
        };
        // the mirror may have stored the registration before its answer was lost
        let uncertain = mirror
            .registration_uncertain
            .swap(created.is_none(), Ordering::Relaxed);
        created.is_some_and(|created| created || uncertain)
    }

    // the index is in memory and empty after a restart, but the mirror still leases what we read
    pub async fn recall(&self) {
        match self.held_by_mirror().await {
            Ok(repos) => {
                *self.recalled.lock() = Some(self.clock.now_instant());
                self.note(SpaceNotice::Changed(repos), None);
                self.catch_up().await;
            }
            Err(error) => {
                *self.recalled.lock() = None;
                warn!(%error, "the mirror didn't list its private repos, asking again next tick")
            }
        }
    }

    async fn held_by_mirror(&self) -> Result<Vec<Did<DefaultStr>>, SyncError> {
        let Some(mirror) = &self.mirror else {
            return Ok(Vec::new());
        };
        let nsid = Nsid::<DefaultStr>::new_owned(LIST_PRIVATE_REPOS)
            .map_err(|e| SyncError::Decode(e.to_string()))?;
        let mut repos = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..PAGE_LIMIT {
            let mut query = vec![("limit", "1000")];
            if let Some(cursor) = cursor.as_deref() {
                query.push(("cursor", cursor));
            }
            let mut headers = HeaderMap::new();
            headers.insert(
                http::header::AUTHORIZATION,
                self.bearer(&mirror.did, &nsid)?,
            );
            let response = mirror.proxy.forward_raw(&nsid, &query, headers).await?;
            let page = self.read_json::<SpacesPage>(response).await?;
            repos.extend(page.spaces.into_iter().map(|space| space.did));
            cursor = page.cursor;
            if cursor.is_none() {
                return Ok(repos);
            }
        }
        Err(SyncError::Truncated(PAGE_LIMIT))
    }

    pub async fn round(&self) {
        let now = self.now();
        self.index.sweep_expired(now).into_iter().for_each(|repo| {
            debug!(repo = %repo, "lease expired according to our clock, dropping the space");
            self.retire(&repo);
        });
        let instant = self.clock.now_instant();
        self.not_here
            .lock()
            .retain(|_, entry| entry.until + NOT_HERE_MAX > instant);
        let hosts = match self.hydrant.list_hosts().await {
            Ok(hosts) => hosts,
            Err(error) => {
                warn!(%error, "host discovery failed");
                return;
            }
        };
        futures::stream::iter(hosts)
            .for_each_concurrent(HOST_CONCURRENCY, |host| self.sync_host(host))
            .await;
        self.retire_published();
        self.prove_all().await;
    }

    fn retire_published(&self) {
        self.index.space_dids().into_iter().for_each(|repo| {
            if self.claims.repo(&repo).is_some() {
                info!(repo = %repo, "space ended up being published publicly, nuking the outdated private version");
                self.retire(&repo);
            }
        });
    }

    fn next_wake(&self, tick: Instant) -> Instant {
        self.dirty
            .lock()
            .values()
            .filter_map(|entry| entry.retry.map(|retry| retry.at))
            .min()
            .map_or(tick, |retry| retry.min(tick))
    }

    async fn retry_due(&self, now: Instant) {
        let due = self
            .dirty
            .lock()
            .iter()
            .filter(|(_, entry)| entry.retry.is_some_and(|retry| retry.at <= now))
            .map(|(repo, _)| repo.clone())
            .collect();
        let taken = self.sync_dirty(due).await;
        futures::stream::iter(taken)
            .for_each_concurrent(LOOKUP_CONCURRENCY, |repo| async move {
                if self.proof_due(&repo) {
                    self.prove(&repo).await;
                }
            })
            .await;
    }

    // a space stays dirty until a sync of it works, which is how a failed one gets retried
    async fn catch_up(&self) {
        let now = self.clock.now_instant();
        let dirty: Vec<_> = self
            .dirty
            .lock()
            .iter()
            .filter(|(_, entry)| entry.retry.is_none_or(|retry| retry.at <= now))
            .map(|(repo, _)| repo.clone())
            .collect();
        self.sync_dirty(dirty).await;
        self.prove_all().await;
    }

    async fn sync_dirty(&self, repos: Vec<Did<DefaultStr>>) -> Vec<Did<DefaultStr>> {
        let unknown: Vec<_> = futures::stream::iter(repos)
            .map(|repo| async move {
                if self.backing_off(&repo) {
                    self.dirty.lock().insert(repo, Dirty::default());
                    return None;
                }
                let Some(origin) = self.index.origin(&repo) else {
                    return Some(repo);
                };
                self.resync(&origin, &repo).await.then_some(repo)
            })
            .buffer_unordered(HOST_CONCURRENCY)
            .filter_map(std::future::ready)
            .collect()
            .await;
        self.take(unknown).await
    }

    async fn resync(&self, origin: &Url, repo: &Did<DefaultStr>) -> bool {
        let synced = match self.knot_at(origin).await {
            Ok(knot) => match self.document_on(&knot.host, repo).await {
                Ok(Some(doc)) => {
                    self.index.refresh_document(knot.host.url(), doc);
                    self.fill(&knot, repo).await
                }
                Ok(None) => {
                    self.retire(repo);
                    return true;
                }
                Err(_) => Err(SyncError::HomeUnknown),
            },
            Err(error) => Err(error),
        };
        match synced {
            Ok(()) => {
                self.dirty.lock().remove(repo);
            }
            Err(error) => self.sync_failed(repo, &error),
        }
        false
    }

    // bobbin only picks up a new space from the knot its did doc points to
    async fn take(&self, repos: Vec<Did<DefaultStr>>) -> Vec<Did<DefaultStr>> {
        let homes: Vec<_> = futures::stream::iter(repos)
            .map(|repo| async move {
                let home = self.home_of(&repo).await;
                (repo, home)
            })
            .buffer_unordered(LOOKUP_CONCURRENCY)
            .collect()
            .await;
        let mut by_knot: HashMap<KnotHost, HashMap<Did<DefaultStr>, MiniDoc>> = HashMap::new();
        for (repo, home) in homes {
            match home {
                Ok(Some(RepoHome { host, doc })) => {
                    if let Some(entry) = self.dirty.lock().get_mut(&repo)
                        && entry
                            .retry
                            .is_some_and(|retry| matches!(retry.cause, RetryCause::Home))
                    {
                        entry.retry = None;
                    }
                    by_knot.entry(host).or_default().insert(repo, doc);
                }
                Ok(None) => {
                    self.dirty.lock().remove(&repo);
                }
                Err(_) => {
                    self.schedule_retry(&repo, RetryCause::Home);
                }
            }
        }
        let mut taken = Vec::new();
        for (host, mut wanted) in by_knot {
            let knot = match self.knot(host).await {
                Ok(knot) => knot,
                Err(error) => {
                    self.retry_bootstraps(wanted.keys(), &error);
                    continue;
                }
            };
            let mut grants: HashMap<_, _> = {
                let dirty = self.dirty.lock();
                wanted
                    .keys()
                    .filter_map(|repo| {
                        let (origin, expiry) = dirty.get(repo)?.lease.as_ref()?;
                        (origin == knot.host.url()).then_some((repo.clone(), *expiry))
                    })
                    .collect()
            };
            let mut spaces = Vec::new();
            if grants.len() < wanted.len() {
                match self.list_spaces(&knot).await {
                    Ok(listed) => spaces.extend(
                        listed
                            .into_iter()
                            .filter(|space| !grants.contains_key(&space.did)),
                    ),
                    Err(error) => {
                        self.retry_bootstraps(
                            wanted.keys().filter(|repo| !grants.contains_key(*repo)),
                            &error,
                        );
                        wanted.retain(|repo, _| grants.contains_key(repo));
                    }
                }
            }
            spaces.extend(grants.drain().map(|(did, expiry)| SpaceView {
                did,
                expires_at: Some(expiry),
            }));
            for space in &spaces {
                let Some(doc) = wanted.remove(&space.did) else {
                    continue;
                };
                if let Err(error) = self.sync_space(&knot, space, doc).await {
                    self.sync_failed(&space.did, &error);
                    continue;
                }
                self.dirty.lock().remove(&space.did);
                taken.push(space.did.clone());
            }
            let mut dirty = self.dirty.lock();
            for repo in wanted.keys() {
                dirty.remove(repo);
            }
        }
        taken
    }

    fn retry_bootstraps<'a>(
        &self,
        repos: impl Iterator<Item = &'a Did<DefaultStr>>,
        error: &SyncError,
    ) {
        let cause = RetryCause::Bootstrap(error.retry_after());
        for repo in repos {
            self.schedule_retry(repo, cause);
            info!(%repo, %error, "couldn't discover space");
        }
    }

    fn sync_failed(&self, repo: &Did<DefaultStr>, error: &SyncError) {
        if self.index.contains(repo) && self.index.watermark(repo).is_none() {
            self.schedule_retry(repo, RetryCause::Bootstrap(error.retry_after()));
        } else if let Some(entry) = self.dirty.lock().get_mut(repo) {
            *entry = Dirty::default();
        }
        info!(%repo, %error, "space sync incomplete");
    }

    fn schedule_retry(&self, repo: &Did<DefaultStr>, cause: RetryCause) {
        let mut dirty = self.dirty.lock();
        let retry = &mut dirty.entry(repo.clone()).or_default().retry;
        let backoff = retry.map_or(RETRY_FIRST, |last| {
            (last.backoff * 2).clamp(RETRY_FIRST, RETRY_MAX)
        });
        let (retry_after, jitter) = match cause {
            RetryCause::Home | RetryCause::LeaseGrant => (Duration::ZERO, Duration::ZERO),
            RetryCause::Bootstrap(after) => (
                after.unwrap_or_default(),
                Duration::from_millis(self.entropy.next_u64() % 1000),
            ),
        };
        let now = self.clock.now_instant();
        let delay = backoff.max(retry_after).saturating_add(jitter);
        let at = now
            .checked_add(delay)
            .unwrap_or_else(|| now + backoff + jitter);
        *retry = Some(Retry { at, backoff, cause });
    }

    // renewals never reach us, but the knot's listing has the new expiry
    async fn refresh_expired(&self) {
        let now = self.now();
        type Lapsed = Vec<(Did<DefaultStr>, DateTime<Utc>)>;
        let mut by_origin: HashMap<Url, Lapsed> = HashMap::new();
        for (repo, origin, expiry) in self.index.expired(now + RENEW_AHEAD) {
            by_origin.entry(origin).or_default().push((repo, expiry));
        }
        for (origin, repos) in by_origin {
            let listing = match self.knot_at(&origin).await {
                Ok(knot) => self.list_spaces(&knot).await,
                Err(error) => Err(error),
            };
            let listed: HashMap<_, _> = match listing {
                Ok(spaces) => spaces
                    .into_iter()
                    .map(|space| (space.did, space.expires_at))
                    .collect(),
                Err(error) => {
                    debug!(origin = %origin, %error, "no spaces listing for expired leases, will try again next tick");
                    // stays dirty so `catch_up` picks it back up once the knot returns
                    repos
                        .iter()
                        .filter(|(_, expiry)| *expiry <= now)
                        .for_each(|(repo, _)| {
                            self.retire(repo);
                            self.dirty.lock().entry(repo.clone()).or_default();
                        });
                    continue;
                }
            };
            for (repo, _) in repos {
                match listed.get(&repo) {
                    Some(&expires_at) if expires_at.is_none_or(|expiry| expiry > now) => {
                        self.index.note_space(origin.clone(), &repo, expires_at)
                    }
                    _ => {
                        debug!(repo = %repo, "lease ran out and its knot didn't renew it, dropping the space");
                        self.retire(&repo);
                    }
                }
            }
        }
    }

    async fn prove_all(&self) {
        let unclaimed: HashSet<_> = self.index.unclaimed().into_iter().collect();
        self.undeclared
            .lock()
            .retain(|repo, _| unclaimed.contains(repo));
        let mut bootstrap = std::mem::take(&mut *self.bootstrap_proofs.lock());
        futures::stream::iter(
            unclaimed
                .into_iter()
                .filter(|repo| bootstrap.remove(repo) != self.index.unclaimed_manifest(repo)),
        )
        .for_each_concurrent(
            LOOKUP_CONCURRENCY,
            |repo| async move { self.prove(&repo).await },
        )
        .await;
        let stale = self.stale_claims();
        futures::stream::iter(stale)
            .for_each_concurrent(LOOKUP_CONCURRENCY, |(repo, name)| async move {
                self.reprove(&repo, name).await
            })
            .await;
    }

    fn stale_claims(&self) -> Claims {
        let claimed = self.index.claimed();
        let now = self.clock.now_instant();
        let mut proven = self.proven.lock();
        proven.retain(|repo, _| claimed.iter().any(|(claimed, _)| claimed == repo));
        claimed
            .into_iter()
            .filter(|(repo, _)| proven.get(repo).is_none_or(|at| *at + REPROVE <= now))
            .collect()
    }

    async fn reprove(&self, repo: &Did<DefaultStr>, name: (Did<DefaultStr>, String)) {
        let Some(pocket) = &self.pocket else {
            return;
        };
        match self.declared(pocket, &name.0, &name.1).await {
            Ok(Some(declared)) if &declared == repo => {
                self.proven
                    .lock()
                    .insert(repo.clone(), self.clock.now_instant());
            }
            Ok(_) => {
                info!(repo = %repo, "the owner's declaration no longer names the space, dropping its claim");
                self.index.unclaim(repo, &name);
                self.note_undeclared(repo, name);
            }
            Err(error) => {
                debug!(repo = %repo, %error, "pocket or hydrant didn't answer for a claimed space, keeping the claim and asking again next tick")
            }
        }
    }

    fn proof_due(&self, repo: &Did<DefaultStr>) -> bool {
        self.bootstrap_proofs.lock().remove(repo) != self.index.unclaimed_manifest(repo)
    }

    async fn prove_bootstrap(&self, repo: &Did<DefaultStr>) {
        let Some(manifest) = self.index.unclaimed_manifest(repo) else {
            return;
        };
        if self.bootstrap_proofs.lock().get(repo) == Some(&manifest) {
            return;
        }
        self.bootstrap_proofs.lock().insert(repo.clone(), manifest);
        self.prove(repo).await;
    }

    // only sync asks pocket because read requests must not let strangers trigger lookups
    async fn prove(&self, repo: &Did<DefaultStr>) {
        let Some(pocket) = &self.pocket else {
            return;
        };
        let Some(manifest) = self.index.unclaimed_manifest(repo) else {
            return;
        };
        if self.waiting_on_declaration(repo, &manifest) {
            return;
        }
        let (owner, slug) = manifest;
        match self.declared(pocket, &owner, &slug).await {
            Ok(Some(declared)) if &declared == repo => {
                self.undeclared.lock().remove(repo);
                self.proven
                    .lock()
                    .insert(repo.clone(), self.clock.now_instant());
                self.index.claim(repo, owner, slug);
            }
            Ok(_) => self.note_undeclared(repo, (owner, slug)),
            Err(error) => {
                debug!(repo = %repo, %error, "pocket or hydrant didn't answer for the declaration, will try again next tick")
            }
        }
    }

    fn waiting_on_declaration(
        &self,
        repo: &Did<DefaultStr>,
        manifest: &(Did<DefaultStr>, String),
    ) -> bool {
        self.undeclared.lock().get(repo).is_some_and(|entry| {
            entry.manifest == *manifest && self.clock.now_instant() < entry.until
        })
    }

    fn note_undeclared(&self, repo: &Did<DefaultStr>, manifest: (Did<DefaultStr>, String)) {
        let mut undeclared = self.undeclared.lock();
        let backoff = match undeclared.get(repo) {
            Some(last) if last.manifest == manifest => (last.backoff * 2).min(NOT_DECLARED_MAX),
            _ => NOT_DECLARED_FIRST,
        };
        let until = self.clock.now_instant() + backoff;
        undeclared.insert(
            repo.clone(),
            Undeclared {
                manifest,
                until,
                backoff,
            },
        );
    }

    async fn declared(
        &self,
        pocket: &Pocket,
        owner: &Did<DefaultStr>,
        slug: &str,
    ) -> Result<Option<Did<DefaultStr>>, SyncError> {
        if Rkey::new(slug).is_err() {
            return Ok(None);
        }
        let nsid = Nsid::<DefaultStr>::new_owned(POCKET_GET_RECORD)
            .map_err(|e| SyncError::Decode(e.to_string()))?;
        let mut url = Url::parse(&format!(
            "{}/xrpc/{nsid}",
            pocket.origin.as_str().trim_end_matches('/')
        ))
        .map_err(|e| SyncError::Decode(e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("repo", owner.as_str())
            .append_pair("collection", DECLARATION)
            .append_pair("rkey", slug);
        let mut headers = HeaderMap::new();
        headers.insert(
            http::header::AUTHORIZATION,
            self.bearer(&pocket.audience, &nsid)?,
        );
        let ask = async {
            let head = pocket
                .http
                .execute(HttpRequest { url, headers })
                .await
                .map_err(|e| SyncError::Read(e.to_string()))?;
            let status = head.status;
            let body = head
                .body
                .try_fold(Vec::new(), |mut body, chunk| async move {
                    body.extend_from_slice(&chunk);
                    match body.len() as u64 > MAX_POCKET_BODY_BYTES {
                        true => Err(NetworkError::Body("pocket body too large".into())),
                        false => Ok(body),
                    }
                })
                .await
                .map_err(|e| SyncError::Read(e.to_string()))?;
            Ok::<_, SyncError>((status, body))
        };
        let (status, body) = tokio::time::timeout(POCKET_TIMEOUT, ask)
            .await
            .map_err(|_| SyncError::Read("pocket timed out".into()))??;
        if status.is_success() {
            let record = serde_json::from_slice::<DeclarationRecord>(&body)
                .map_err(|e| SyncError::Decode(e.to_string()))?;
            // pocket still serves records for a deleted account
            if self.hydrant.account_deleted(owner).await? {
                return Ok(None);
            }
            return Ok(Some(record.value.repo));
        }
        let error = serde_json::from_slice::<ErrorBody>(&body)
            .ok()
            .map(|known| known.error);
        match (status, error.as_deref()) {
            (http::StatusCode::NOT_FOUND, _)
            | (_, Some("NotFound" | "RecordNotFound" | "Forbidden")) => Ok(None),
            _ => Err(SyncError::Upstream {
                status,
                error,
                retry_after: None,
            }),
        }
    }

    async fn knot_at(&self, origin: &Url) -> Result<Knot, SyncError> {
        let host =
            KnotHost::parse(origin.as_str()).map_err(|e| SyncError::Decode(e.to_string()))?;
        self.knot(host).await
    }

    async fn knot(&self, host: KnotHost) -> Result<Knot, SyncError> {
        let did = self.knot_did(&host).await?;
        Ok(Knot { host, did })
    }

    async fn sync_host(&self, hostname: String) {
        let Ok(host) = KnotHost::from_parts(self.scheme, &hostname) else {
            debug!(
                hostname,
                "host (via listHosts) doesn't look like a knot origin host"
            );
            return;
        };
        let knot = match self.knot(host).await {
            Ok(knot) => knot,
            Err(error) => {
                debug!(hostname, %error, "no knot identity, skipping");
                return;
            }
        };
        let spaces = match self.list_spaces(&knot).await {
            Ok(spaces) => spaces,
            Err(error) => {
                self.knot_dids.lock().remove(&knot.host);
                debug!(hostname, %error, "no spaces listing, maybe that'll change later so queueing it for next round to poll again");
                return;
            }
        };
        let checked: HashSet<_> = self.index.spaces_on(knot.host.url()).into_iter().collect();
        let mut present = HashSet::new();
        for space in &spaces {
            let doc = match self.document_on(&knot.host, &space.did).await {
                Ok(Some(doc)) => doc,
                // keep held spaces if their home couldn't be checked
                Err(_) if checked.contains(&space.did) => {
                    present.insert(space.did.clone());
                    continue;
                }
                _ => continue,
            };
            present.insert(space.did.clone());
            let deferred = self.dirty.lock().get(&space.did).is_some_and(|entry| {
                entry
                    .retry
                    .is_some_and(|retry| retry.at > self.clock.now_instant())
            });
            if !deferred {
                match self.sync_space(&knot, space, doc).await {
                    Ok(()) => {
                        self.dirty.lock().remove(&space.did);
                    }
                    Err(error) => self.sync_failed(&space.did, &error),
                }
            }
        }
        for repo in self.index.spaces_on(knot.host.url()) {
            if !present.contains(&repo) {
                debug!(repo = %repo, "space has been removed from knot listing, probably deleted, so we delete it on our side");
                self.dirty.lock().remove(&repo);
                self.retire(&repo);
            }
        }
    }

    async fn home_of(&self, repo: &Did) -> Result<Option<RepoHome>, Box<IdentityError>> {
        let doc = self.homes.resolve(repo).await.inspect_err(|error| {
            warn!(%repo, %error, "couldn't look up the space's knot");
        })?;
        let services = doc.service.iter().flatten().map(|service| {
            let endpoint = match service.service_endpoint.as_ref() {
                Some(Data::String(endpoint)) => Some(endpoint.as_ref()),
                _ => None,
            };
            (service.id.as_str(), endpoint)
        });
        let home = RepoKnotIdentity::from_services(repo, services)
            .host
            .and_then(|authority| KnotHost::from_parts(self.scheme, &authority).ok());
        if let Some(host) = &home {
            self.not_here.lock().remove(&(host.clone(), repo.clone()));
        }
        Ok(home.map(|host| RepoHome {
            host,
            doc: repo_minidoc(doc),
        }))
    }

    // any knot can list any repo, but only the one its did doc points to may fill or drop the space
    async fn document_on(
        &self,
        host: &KnotHost,
        repo: &Did<DefaultStr>,
    ) -> Result<Option<MiniDoc>, Box<IdentityError>> {
        let key = (host.clone(), repo.clone());
        let now = self.clock.now_instant();
        if self
            .not_here
            .lock()
            .get(&key)
            .is_some_and(|entry| entry.until > now)
        {
            return Ok(None);
        }
        match self.home_of(repo).await? {
            Some(home) if &home.host == host => Ok(Some(home.doc)),
            home => {
                let other = home.map(|home| home.host);
                debug!(repo = %repo, knot = %host.url(), ?other, "a knot listed a space its did doc puts elsewhere, skipping");
                let mut not_here = self.not_here.lock();
                let backoff = not_here
                    .get(&key)
                    .map_or(NOT_HERE_FIRST, |last| (last.backoff * 2).min(NOT_HERE_MAX));
                // at the cap a bogus listing costs a lookup per round instead of growing the map
                if not_here.len() < NOT_HERE_CACHE_SIZE || not_here.contains_key(&key) {
                    not_here.insert(
                        key,
                        NotHere {
                            until: now + backoff,
                            backoff,
                        },
                    );
                }
                Ok(None)
            }
        }
    }

    async fn sync_space(
        &self,
        knot: &Knot,
        space: &SpaceView,
        doc: MiniDoc,
    ) -> Result<(), SyncError> {
        let repo = &space.did;
        if self.backing_off(repo) {
            debug!(repo = %repo, "still backing off after hitting a record limit");
            return Ok(());
        }
        if space.expires_at.is_some_and(|expiry| expiry <= self.now()) {
            debug!(repo = %repo, "lease expired according to our clock, so we oughtn't have this space no more");
            self.retire(repo);
            return Ok(());
        }
        self.index
            .note_verified_space(knot.host.url().clone(), doc, space.expires_at);
        // a public claim can land before the space does, so check for it here
        if self.claims.repo(repo).is_some() {
            self.retire(repo);
            return Ok(());
        }
        self.fill(knot, repo).await
    }

    // a SinceTooOld whose bootstrap failed leaves a space without a watermark
    async fn fill(&self, knot: &Knot, repo: &Did<DefaultStr>) -> Result<(), SyncError> {
        let noticed = self.index.noticed(repo);
        let needs_ops = if self.index.watermark(repo).is_none() {
            self.bootstrap_space(knot, repo).await? == Bootstrap::Paged
        } else {
            true
        };
        if self.index.watermark(repo).is_some() {
            if needs_ops {
                self.pull_ops(knot, repo).await?;
            }
            self.index.caught_up(repo, noticed);
        }
        Ok(())
    }

    fn now(&self) -> DateTime<Utc> {
        DateTime::from_timestamp_micros(self.clock.now_unix_micros().raw() as i64)
            .expect("unix micros should fit into a datetime")
    }

    fn retire(&self, repo: &Did<DefaultStr>) {
        self.index.drop_space(repo);
        self.overflows.lock().remove(repo);
    }

    fn backing_off(&self, repo: &Did<DefaultStr>) -> bool {
        let mut overflows = self.overflows.lock();
        match overflows.get(repo) {
            Some(retry_at) if self.clock.now_instant() < *retry_at => true,
            Some(_) => {
                overflows.remove(repo);
                false
            }
            None => false,
        }
    }

    fn over_capacity(&self, repo: &Did<DefaultStr>) -> SyncError {
        warn!(
            repo = %repo,
            backoff_secs = OVERFLOW_BACKOFF.as_secs(),
            "no room for the space's records, dropping it and backing off"
        );
        self.index.drop_space(repo);
        self.overflows
            .lock()
            .insert(repo.clone(), self.clock.now_instant() + OVERFLOW_BACKOFF);
        SyncError::SpaceTooLarge
    }

    async fn bootstrap_space(
        &self,
        knot: &Knot,
        repo: &Did<DefaultStr>,
    ) -> Result<Bootstrap, SyncError> {
        self.bootstrap_proofs.lock().remove(repo);
        self.index.begin_bootstrap(repo);
        let bytes = match self.get_repo(knot, repo, None).await {
            Ok(bytes) => bytes,
            Err(error) if error.repo_size_refused() => {
                self.bootstrap_paged(knot, repo).await?;
                return Ok(Bootstrap::Paged);
            }
            Err(error) => return Err(error),
        };
        let car = Car::read(&bytes)?;
        let commit = car.commit(repo)?;
        let leaves = match car.leaves(commit.data) {
            Err(CarError::RecordLimit) => return Err(self.over_capacity(repo)),
            result => result?,
        };
        let mut records = car.records();
        let mut roster = Vec::new();
        let mut content = Vec::new();
        for leaf in leaves {
            let body = records.record(repo, &leaf.collection, &leaf.rkey, leaf.cid)?;
            if MEMBERSHIP.contains(&leaf.collection.as_str()) {
                roster.push(body);
            } else {
                content.push(body);
            }
        }
        self.replace_roster(repo, roster).await?;
        self.prove_bootstrap(repo).await;
        for body in content {
            self.put_record(repo, body)?;
        }
        self.finish_batch(repo, commit.rev)?;
        Ok(Bootstrap::Snapshot)
    }

    async fn bootstrap_paged(&self, knot: &Knot, repo: &Did<DefaultStr>) -> Result<(), SyncError> {
        let tip: LatestCommit = self
            .call_json(
                &knot.host,
                GET_LATEST_COMMIT,
                Some(knot.auth(repo)),
                &[("did", repo.as_str())],
            )
            .await?;
        let described: DescribedRepo = self
            .call_json(
                &knot.host,
                DESCRIBE_REPO,
                Some(knot.auth(repo)),
                &[("repo", repo.as_str())],
            )
            .await?;
        self.bootstrap_roster(knot, repo).await?;
        self.prove_bootstrap(repo).await;
        for collection in described.collections {
            if !MEMBERSHIP.contains(&collection.as_str()) {
                self.list_collection(knot, repo, collection.as_str(), |_, _, body| {
                    self.put_record(repo, body)
                })
                .await?;
            }
        }
        self.finish_batch(repo, tip.rev)
    }

    async fn bootstrap_roster(&self, knot: &Knot, repo: &Did<DefaultStr>) -> Result<(), SyncError> {
        let mut records = Vec::new();
        let mut remaining = MAX_BODY_BYTES;
        for collection in MEMBERSHIP {
            self.list_collection(knot, repo, collection, |_, _, body| {
                remaining = remaining
                    .checked_sub(body.value.len())
                    .ok_or_else(|| self.over_capacity(repo))?;
                if records.len() == MAX_RECORDS_PER_SPACE {
                    return Err(self.over_capacity(repo));
                }
                records.push(body);
                Ok(())
            })
            .await?;
        }
        self.replace_roster(repo, records).await
    }

    async fn replace_roster(
        &self,
        repo: &Did<DefaultStr>,
        records: Vec<RecordBody>,
    ) -> Result<(), SyncError> {
        // the knot keeps a deleted collaborator's record, so the account gets checked
        let collaborators: Vec<_> = records
            .iter()
            .filter(|body| {
                body.uri
                    .collection()
                    .is_some_and(|c| c.as_str() == COLLABORATOR)
            })
            .filter_map(|body| Did::new_owned(body.uri.rkey()?.as_ref()).ok())
            .collect();
        let deleted: Vec<_> = futures::stream::iter(collaborators)
            .map(|did| async move {
                let deleted = self.hydrant.account_deleted(&did).await?;
                Ok::<_, SyncError>(deleted.then_some(did))
            })
            .buffer_unordered(LOOKUP_CONCURRENCY)
            .try_filter_map(|deleted| async move { Ok(deleted) })
            .try_collect()
            .await?;
        self.index
            .replace_roster(repo, records, &deleted)
            .map_err(|_| self.over_capacity(repo))?;
        for did in deleted {
            self.index.account_deleted(&did);
        }
        Ok(())
    }

    async fn list_collection(
        &self,
        knot: &Knot,
        repo: &Did<DefaultStr>,
        collection: &str,
        mut record: impl FnMut(Nsid<DefaultStr>, Rkey<DefaultStr>, RecordBody) -> Result<(), SyncError>,
    ) -> Result<(), SyncError> {
        let mut cursor: Option<String> = None;
        for _ in 0..PAGE_LIMIT {
            let mut query = vec![
                ("repo", repo.as_str()),
                ("collection", collection),
                ("limit", "100"),
            ];
            if let Some(cursor) = cursor.as_deref() {
                query.push(("cursor", cursor));
            }
            let page = self
                .call_json::<RecordsPage>(&knot.host, LIST_RECORDS, Some(knot.auth(repo)), &query)
                .await?;
            for entry in &page.records {
                let Some(nsid) = entry
                    .uri
                    .collection()
                    .filter(|nsid| nsid.as_str() == collection)
                else {
                    continue;
                };
                let Some(rkey) = entry.uri.rkey().map(|rkey| rkey.convert::<DefaultStr>()) else {
                    continue;
                };
                if entry.uri.authority().as_str() != repo.as_str() {
                    continue;
                }
                if let Some(body) = record_body(&entry.uri, &entry.cid, &entry.value) {
                    record(nsid.into_static(), rkey, body)?;
                }
            }
            cursor = page.cursor;
            if cursor.is_none() {
                return Ok(());
            }
        }
        Err(self.over_capacity(repo))
    }

    async fn pull_ops(&self, knot: &Knot, repo: &Did<DefaultStr>) -> Result<(), SyncError> {
        let since = self
            .index
            .watermark(repo)
            .expect("sync_space should throw in a watermark before pulling");
        let (mut ops, truncated) = match self.list_ops(knot, repo, &since).await {
            Ok(listed) => listed,
            Err(error) if error.error_name() == Some("SpaceNotFound") => {
                debug!(%repo, "the knot doesn't list this space anymore, thus dropping it");
                self.retire(repo);
                return Err(error);
            }
            Err(error) if error.error_name() == Some("SinceTooOld") => {
                return self.rebootstrap(knot, repo).await;
            }
            Err(error) => return Err(error),
        };
        if let Some(rev) = ops.last().map(|op| op.rev.clone()) {
            ops.retain(|op| op.change.action != Action::Other);
            if let Some(roster) = ops.iter().rfind(|op| op.change.membership()) {
                self.index
                    .notice(std::slice::from_ref(repo), Some(&roster.rev));
            }
            let mut mutations = Vec::new();
            if ops
                .iter()
                .any(|op| matches!(op.change.action, Action::Create | Action::Update))
            {
                let bytes = match self.get_repo(knot, repo, Some(&since)).await {
                    Ok(bytes) => bytes,
                    // the export window can move past `since` between listRepoOps and getRepo
                    Err(error)
                        if matches!(error.error_name(), Some("InvalidRequest" | "SinceTooOld")) =>
                    {
                        return self.rebootstrap(knot, repo).await;
                    }
                    Err(error) if error.repo_size_refused() => {
                        self.pull_records(knot, repo, rev, ops).await?;
                        return Self::ops_finished(repo, truncated);
                    }
                    Err(error) => return Err(error),
                };
                let car = Car::read(&bytes)?;
                if car.commit(repo)?.rev.older_than(&rev) {
                    return Err(CarError::Commit.into());
                }
                let mut records = car.records();
                for op in ops {
                    mutations.push(op.change.prepare(repo, &mut records)?);
                }
            } else {
                for op in ops {
                    let Change {
                        action,
                        collection,
                        rkey,
                        ..
                    } = op.change;
                    if matches!(action, Action::Delete) {
                        mutations.push(Mutation {
                            collection,
                            rkey,
                            body: None,
                        });
                    }
                }
            }
            self.apply_batch(repo, rev, mutations)?;
        }
        Self::ops_finished(repo, truncated)
    }

    fn ops_finished(repo: &Did<DefaultStr>, truncated: bool) -> Result<(), SyncError> {
        if truncated {
            warn!(%repo, "oplog didn't end in one sync, pulling the rest next time");
            return Err(SyncError::Truncated(PAGE_LIMIT));
        }
        Ok(())
    }

    async fn pull_records(
        &self,
        knot: &Knot,
        repo: &Did<DefaultStr>,
        rev: Tid,
        mut ops: Vec<OpEntry>,
    ) -> Result<(), SyncError> {
        ops.sort_by_key(|op| !op.change.membership());
        let mut changes = futures::stream::iter(ops)
            .map(|op| self.fetch_record(knot, repo, op.change))
            .buffered(RECORD_FETCH_CONCURRENCY);
        while let Some(mutation) = changes.try_next().await? {
            if let Some(mutation) = mutation {
                self.apply_mutation(repo, mutation)?;
            }
        }
        self.finish_batch(repo, rev)
    }

    async fn fetch_record(
        &self,
        knot: &Knot,
        repo: &Did<DefaultStr>,
        change: Change,
    ) -> Result<Option<Mutation>, SyncError> {
        let Change {
            action,
            collection,
            rkey,
            ..
        } = change;
        let body = match action {
            Action::Create | Action::Update => {
                let query = [
                    ("repo", repo.as_str()),
                    ("collection", collection.as_str()),
                    ("rkey", rkey.as_str()),
                ];
                match self
                    .call_json::<RecordEntry>(&knot.host, GET_RECORD, Some(knot.auth(repo)), &query)
                    .await
                {
                    Ok(entry) => {
                        let uri = AtUri::from_parts_owned(repo, &collection, &rkey)
                            .map_err(|error| SyncError::Decode(error.to_string()))?;
                        record_body(&uri, &entry.cid, &entry.value)
                    }
                    Err(error) if error.error_name() == Some("RecordNotFound") => return Ok(None),
                    Err(error) => return Err(error),
                }
            }
            Action::Delete => None,
            Action::Other => return Ok(None),
        };
        Ok(Some(Mutation {
            collection,
            rkey,
            body,
        }))
    }

    async fn rebootstrap(&self, knot: &Knot, repo: &Did<DefaultStr>) -> Result<(), SyncError> {
        warn!(%repo, "oplog further ahead than the knot's window, re-bootstrapping");
        self.bootstrap_space(knot, repo).await.map(|_| ())
    }

    async fn list_ops(
        &self,
        knot: &Knot,
        repo: &Did<DefaultStr>,
        since: &Tid,
    ) -> Result<(Vec<OpEntry>, bool), SyncError> {
        let mut cursor: Option<Tid> = None;
        let mut ops = Vec::new();
        let mut remaining = MAX_BODY_BYTES;
        for _ in 0..PAGE_LIMIT {
            let mut query = vec![
                ("space", repo.as_str()),
                ("since", since.as_ref()),
                ("limit", "1000"),
            ];
            if let Some(cursor) = cursor.as_ref() {
                query.push(("cursor", cursor.as_ref()));
            }
            let body = self
                .call_body(&knot.host, LIST_REPO_OPS, Some(knot.auth(repo)), &query)
                .await?;
            remaining = remaining
                .checked_sub(body.len())
                .ok_or(SyncError::TooLarge)?;
            let page: OpsPage = decode_json(&body)?;
            let start = cursor.as_ref().unwrap_or(since);
            if page.ops.iter().any(|op| !op.rev.newer_than(start))
                || page
                    .ops
                    .windows(2)
                    .any(|ops| ops[1].rev.older_than(&ops[0].rev))
            {
                return Err(SyncError::Decode(
                    "out-of-order revisions in oplog".to_owned(),
                ));
            }
            ops.extend(page.ops);
            if let Some(next) = page.cursor {
                if !ops.last().is_some_and(|op| op.rev == next) || !next.newer_than(start) {
                    return Err(SyncError::Decode("invalid oplog cursor".to_owned()));
                }
                cursor = Some(next);
            } else {
                return Ok((ops, false));
            }
        }
        Ok((ops, true))
    }

    async fn get_repo(
        &self,
        knot: &Knot,
        repo: &Did<DefaultStr>,
        since: Option<&Tid>,
    ) -> Result<Vec<u8>, SyncError> {
        let mut query = vec![("did", repo.as_str())];
        if let Some(since) = since {
            query.push(("since", since.as_ref()));
        }
        let bytes = self
            .call_body(&knot.host, GET_REPO, Some(knot.auth(repo)), &query)
            .await?;
        if bytes.len() > MAX_CAR_BYTES {
            return Err(SyncError::TooLarge);
        }
        Ok(bytes)
    }

    async fn list_spaces(&self, knot: &Knot) -> Result<Vec<SpaceView>, SyncError> {
        let mut spaces = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..PAGE_LIMIT {
            let mut query = vec![("limit", "100")];
            if let Some(cursor) = cursor.as_deref() {
                query.push(("cursor", cursor));
            }
            let page = self
                .call_json::<SpacesPage>(
                    &knot.host,
                    LIST_SPACES,
                    Some(knot.auth(&knot.did)),
                    &query,
                )
                .await?;
            spaces.extend(page.spaces);
            cursor = page.cursor;
            if cursor.is_none() {
                return Ok(spaces);
            }
        }
        Err(SyncError::Truncated(PAGE_LIMIT))
    }

    async fn knot_did(&self, host: &KnotHost) -> Result<Did<DefaultStr>, SyncError> {
        let now = self.clock.now_instant();
        match self.knot_dids.lock().get(host).cloned() {
            Some(KnotIdentity::Known(did)) => return Ok(did),
            Some(KnotIdentity::RefusedUntil(retry_at)) if now < retry_at => {
                return Err(SyncError::KnotRefused);
            }
            _ => {}
        }
        let described = match self
            .call_json::<DescribedKnot>(host, DESCRIBE_KNOT, None, &[])
            .await
        {
            Ok(described) => described,
            Err(error) => {
                self.refuse_knot(host);
                return Err(error);
            }
        };
        let did = described.did;
        if !self.names(&did, host).await {
            warn!(knot = %host.url(), did = %did, "the host claims a knot did whose doc points to another host, skipping it");
            self.refuse_knot(host);
            return Err(SyncError::KnotRefused);
        }
        self.knot_dids
            .lock()
            .insert(host.clone(), KnotIdentity::Known(did.clone()));
        Ok(did)
    }

    // a host that gets the token can replay it, so send it only where the did doc points
    async fn names(&self, did: &Did<DefaultStr>, host: &KnotHost) -> bool {
        matches!(
            self.home_of(did).await,
            Ok(Some(home)) if &home.host == host
        )
    }

    fn refuse_knot(&self, host: &KnotHost) {
        let retry_at = self.clock.now_instant() + KNOT_RETRY_TTL;
        self.knot_dids
            .lock()
            .insert(host.clone(), KnotIdentity::RefusedUntil(retry_at));
    }

    async fn call_json<T: serde::de::DeserializeOwned>(
        &self,
        host: &KnotHost,
        nsid: &str,
        auth: Option<Auth<'_>>,
        query: &[(&str, &str)],
    ) -> Result<T, SyncError> {
        decode_json(&self.call_body(host, nsid, auth, query).await?)
    }

    async fn call_body(
        &self,
        host: &KnotHost,
        nsid: &str,
        auth: Option<Auth<'_>>,
        query: &[(&str, &str)],
    ) -> Result<Vec<u8>, SyncError> {
        let nsid =
            Nsid::<DefaultStr>::new_owned(nsid).map_err(|e| SyncError::Decode(e.to_string()))?;
        let mut headers = HeaderMap::new();
        let response = match (auth, self.mirror.as_ref()) {
            (None, _) => self.proxy.forward(host, &nsid, query, headers).await?,
            (Some(auth), None) => {
                headers.insert(
                    http::header::AUTHORIZATION,
                    self.bearer(auth.audience, &nsid)?,
                );
                self.proxy.forward(host, &nsid, query, headers).await?
            }
            (Some(auth), Some(mirror)) => {
                headers.insert(
                    http::header::AUTHORIZATION,
                    self.bearer(&mirror.did, &nsid)?,
                );
                headers.insert(
                    http::HeaderName::from_static(PROXY_HEADER),
                    header_value(format!("{}#tangled_knot", auth.knot))?,
                );
                mirror.proxy.forward_raw(&nsid, query, headers).await?
            }
        };
        self.read_body(response).await
    }

    fn bearer(
        &self,
        audience: &Did<DefaultStr>,
        nsid: &Nsid<DefaultStr>,
    ) -> Result<http::HeaderValue, SyncError> {
        header_value(format!("Bearer {}", self.token(audience, nsid)))
    }

    fn token(&self, audience: &Did<DefaultStr>, nsid: &Nsid<DefaultStr>) -> String {
        let now = self.clock.now_unix_micros().raw() / 1_000_000;
        self.signer.token(audience, nsid, now)
    }

    async fn read_json<T: serde::de::DeserializeOwned>(
        &self,
        response: ProxyResponse,
    ) -> Result<T, SyncError> {
        decode_json(&self.read_body(response).await?)
    }

    fn retry_after(&self, value: &str) -> Option<Duration> {
        if let Ok(seconds) = value.parse::<u64>() {
            return Some(Duration::from_secs(seconds));
        }
        let date = DateTime::parse_from_rfc2822(value).ok()?;
        (date.to_utc() - self.now()).to_std().ok()
    }

    async fn read_body(&self, response: ProxyResponse) -> Result<Vec<u8>, SyncError> {
        let status = response.status();
        let retry_after = (status == http::StatusCode::TOO_MANY_REQUESTS)
            .then(|| response.headers().get(http::header::RETRY_AFTER))
            .flatten()
            .and_then(|value| value.to_str().ok())
            .and_then(|value| self.retry_after(value));
        let mut stream = response.into_body_stream();
        let mut body = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| SyncError::Read(e.to_string()))?;
            if chunk.len() > MAX_BODY_BYTES - body.len() {
                return Err(SyncError::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            let error = serde_json::from_slice::<ErrorBody>(&body)
                .ok()
                .map(|known| known.error);
            return Err(SyncError::Upstream {
                status,
                error,
                retry_after,
            });
        }
        Ok(body)
    }
}

fn decode_json<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, SyncError> {
    serde_json::from_slice(body).map_err(|error| SyncError::Decode(error.to_string()))
}

fn header_value(value: String) -> Result<http::HeaderValue, SyncError> {
    http::HeaderValue::from_str(&value).map_err(|e| SyncError::Read(e.to_string()))
}

fn record_body(
    uri: &AtUri<DefaultStr>,
    cid: &Cid<DefaultStr>,
    value: &Value,
) -> Option<RecordBody> {
    let value = serde_json::to_vec(value).ok()?;
    Some(RecordBody {
        uri: uri.clone(),
        cid: cid.clone(),
        value: Bytes::from(value),
    })
}
