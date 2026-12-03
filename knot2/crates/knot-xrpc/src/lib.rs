mod atproto;
mod blobs;
pub mod blocklist;
mod body;
mod branches;
mod cob;
mod collaborators;
mod error;
mod firehose;
mod forks;
pub mod foster;
mod git;
mod git_credentials;
mod gitauth;
pub mod grants;
pub mod handover;
pub mod imports;
pub mod invite_codes;
pub mod keep_sweep;
mod leases;
pub mod legacy_admin;
mod lfs;
pub mod links;
mod locks;
pub mod materialize;
mod members;
pub mod migrate;
mod mint;
pub mod notify;
mod out;
pub mod outbox;
pub mod plc;
mod query;
mod reads;
mod receive;
mod refrecords;
mod repos;
mod reservations;
mod service;
mod social;
mod space;

#[cfg(test)]
mod tests;

pub use blobs::{BlobViews, RepoAttachments};
pub use error::XrpcError;
pub use firehose::{Feed, boot_floor as firehose_floor, feed_of, persist_seq};
pub use gitauth::read_authenticator;
pub use invite_codes::InviteCodes;
pub use knot_pack::MaxWireBytes;
pub use knot_resource::{
    Burst, GlobalInflight, LimitConfig, PerPeerInflight, PreAuthLimiter, RateLimit, RefillMicros,
};
pub use leases::{LEASES_REF, load_leases, persist_leases};
pub use lfs::LfsWeb;
pub use locks::CobLocks;
pub use outbox::{Outbox, OutboxLimits};
pub use receive::advertiser as receive_advertiser;
pub use refrecords::RefProjection;
pub use reservations::{GlobalQuota, PerActorQuota, ReservationTtl, Reservations};
pub use service::{Contact, KnotDescription, Links};
pub use social::{RecordKeys, RepoMethod};

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequestParts, MatchedPath, Request, State};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use http::request::Parts;
use http::{HeaderMap, StatusCode, header::AUTHORIZATION};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::legacy_admin::LegacyAdminSecret;
use knot_acl::{
    Admitted, IndexerRefused, Member, NamedSpindle, PushGrant, ReadGrant, Repos, Viewer,
};
use knot_atproto::{Atproto, AtprotoError, KnotProof, LinkedRead, RepoProof, ServiceJwt};
use knot_events::{EventLog, SubscriberAdmission};
pub use knot_git::ArchiveLimit;
use knot_index::{Index, Resolved};
use knot_maintenance::MaintenanceHandle;
use knot_resource::Slots;
use knot_runtime::{Clock, Entropy, HttpTransport};
use knot_secrets::SealedStore;
use knot_storage::{RepoKv, RepoKvKey, StorageError};
use knot_types::{
    AccountDid, AdmissionPolicy, AppviewEndpoint, ClonePath, ContributionPolicy, Indexers,
    KnotHostname, KnotId, KnotServiceUrl, Nsid, OwnerDid, OwnerRef, RepoDid, ServiceDid,
    UnixSeconds,
};

use base64::Engine;
use knot_pack::{PackError, SocketPeer};
use knot_resource::{
    AdmitGuard, Rejection, SocialBudgetBytes, SocialCharge, SubjectKey, SubjectLimiter,
};

pub(crate) const PUSH_NSID: &str = "org.tangled.git.receivePack";
pub(crate) const FETCH_NSID: &str = "org.tangled.git.uploadPack";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReadBudget {
    Within(Duration),
    Unbounded,
}

impl ReadBudget {
    pub fn deadline(self) -> Option<Instant> {
        match self {
            ReadBudget::Within(budget) => Some(Instant::now() + budget),
            ReadBudget::Unbounded => None,
        }
    }
}

// `XrpcState` keeps a bunch of these side by side,
// some usize & some u64.
// Within each group every one of them typechecked in every other one's slot.
knot_types::scalar_newtype! {
    pub struct BodyLimit(usize);
    pub struct PatchLimit(usize);
    pub struct PatchDecompressedLimit(u64);
    pub struct ResponseLimit(usize);
    pub struct ForkPackLimit(u64);
    pub struct ImportPackLimit(u64);
    pub struct TreeReadBudget(ReadBudget);
    pub struct BlobReadBudget(ReadBudget);
    pub struct LanguagesReadBudget(ReadBudget);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteLimits {
    pub body: BodyLimit,
    pub patch: PatchLimit,
    pub patch_decompressed: PatchDecompressedLimit,
    pub response: ResponseLimit,
    pub archive: ArchiveLimit,
    pub fork_pack: ForkPackLimit,
    // imports run unattended from a background queue, so they cap packs clearly
    // under the fork limit to keep several of them from exhausting memory at once
    pub import_pack: ImportPackLimit,
    pub pack: MaxWireBytes,
}

impl Default for ByteLimits {
    fn default() -> Self {
        Self {
            body: BodyLimit::new(64 * 1024),
            patch: PatchLimit::new(16 * 1024 * 1024),
            patch_decompressed: PatchDecompressedLimit::new(128 * 1024 * 1024),
            response: ResponseLimit::new(10 * 1024 * 1024),
            archive: ArchiveLimit::default(),
            fork_pack: ForkPackLimit::new(1024 * 1024 * 1024),
            import_pack: ImportPackLimit::new(256 * 1024 * 1024),
            pack: MaxWireBytes::new(8 * 1024 * 1024 * 1024),
        }
    }
}

const BINARY_RESPONSE_SHARE: u64 = 4;
const BINARY_WIRE_COPIES: u64 = 3;

impl ByteLimits {
    pub fn binary_patch(self) -> knot_git::BinaryBudget {
        knot_git::BinaryBudget::new(
            self.response.get() as u64 / BINARY_RESPONSE_SHARE / BINARY_WIRE_COPIES,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budgets {
    pub tree_last_commit: TreeReadBudget,
    pub blob_last_commit: BlobReadBudget,
    pub languages: LanguagesReadBudget,
}

impl Default for Budgets {
    fn default() -> Self {
        Self {
            tree_last_commit: TreeReadBudget::new(ReadBudget::Within(Duration::from_millis(300))),
            blob_last_commit: BlobReadBudget::new(ReadBudget::Within(Duration::from_millis(2_000))),
            languages: LanguagesReadBudget::new(ReadBudget::Within(Duration::from_millis(1_000))),
        }
    }
}

pub struct XrpcState<H, C> {
    pub repos: Repos,
    pub index: Arc<Index>,
    pub social: knot_acl::Social,
    pub atproto: Arc<Atproto<H, C>>,
    pub secrets: Arc<SealedStore>,
    pub entropy: Arc<dyn Entropy>,
    pub invite_codes: Arc<InviteCodes>,
    pub admins: BTreeSet<AccountDid>,
    pub admission: AdmissionPolicy,
    pub contribution_policy: ContributionPolicy,
    pub knot_did: KnotId,
    pub knot_repo: RepoDid,
    pub knot_hostname: KnotHostname,
    pub meta_path: PathBuf,
    pub knot_service_url: KnotServiceUrl,
    pub writes: Arc<SubjectLimiter>,
    pub social_budget: SocialBudgetBytes,
    pub limiter: Arc<PreAuthLimiter>,
    pub cob_locks: Arc<CobLocks>,
    pub reservations: Arc<Reservations>,
    pub proxy_trust: knot_types::ProxyTrust,
    pub byte_limits: ByteLimits,
    pub budgets: Budgets,
    pub git_http: Arc<dyn HttpTransport>,
    pub pack_limits: knot_pack::PackLimits,
    pub service_owner: AccountDid,
    pub legacy_admin_secret: Option<LegacyAdminSecret>,
    pub description: KnotDescription,
    pub subscriber_admission: Arc<SubscriberAdmission>,
    pub maintenance: MaintenanceHandle,
    pub appview: AppviewEndpoint,
    pub slots: Slots,
    pub imports: Arc<imports::ImportQueue>,
    pub handover_sessions: Arc<handover::HandoverSessions>,
    pub lfs: LfsWeb,
    pub blobs: Arc<BlobViews>,
    pub catalog: Arc<knot_messages::Catalog>,
    pub firehose: Arc<EventLog<C>>,
    pub rkeys: RecordKeys,
    pub outbox: Arc<Outbox>,
    pub indexers: Indexers,
    pub notify: Arc<notify::NotifyQueue>,
}

pub fn knot_repo(knot_did: &KnotId) -> Result<RepoDid, knot_types::ParseError> {
    knot_types::DidRkey::new(knot_did.as_str()).map(|rkey| RepoDid::from(&rkey))
}

impl<H: HttpTransport, C: Clock> XrpcState<H, C> {
    pub fn now(&self) -> UnixSeconds {
        UnixSeconds::new((self.atproto.now().get() / 1_000_000) as i64)
    }

    fn read_grant(
        &self,
        repo: RepoDid,
        viewer: &Viewer,
        method: Option<&Method>,
        not_found: impl FnOnce() -> XrpcError,
    ) -> Result<ReadGrant, XrpcError> {
        match knot_acl::read_grant_with_lease(&self.index, repo, viewer) {
            Resolved::Ready(Some((grant, service))) => {
                if let (Some(method), Some(service)) = (method, service) {
                    self.charge_leased_read(method, service);
                }
                Ok(grant)
            }
            Resolved::Ready(None) => Err(not_found()),
            Resolved::Warming => Err(reads::warming()),
        }
    }

    fn charge_leased_read(&self, method: &Method, service: &ServiceDid) {
        if let Some(guard) = &method.admission
            && (self.admission == AdmissionPolicy::Closed
                || self.indexers.get(&AccountDid::from(service)).is_some())
        {
            guard.try_transfer_rate_to(service, self.atproto.now());
        }
    }

    pub(crate) fn repo_kv(
        &self,
        grant: &ReadGrant,
    ) -> Result<knot_git::SidecarKv, knot_git::GitError> {
        self.repos.path(grant).map(knot_git::SidecarKv::new)
    }

    pub(crate) fn knot_authority(&self) -> &str {
        self.knot_service_url.authority()
    }

    fn viewer_of(&self, proof: RepoProof, method: &Nsid) -> Result<Viewer, XrpcError> {
        let proof = match spindle_reads(method) {
            true => match NamedSpindle::admit(&self.index, proof) {
                Resolved::Ready(Ok(spindle)) => return Ok(Viewer::repo_spindle(spindle)),
                Resolved::Ready(Err(proof)) => proof,
                Resolved::Warming => return Err(reads::warming_for("spindle")),
            },
            false => proof,
        };
        Admitted::of(proof, &self.index, &self.indexers, method)
            .map(viewer_of_admitted)
            .map_err(|_| indexer_refused(method))
    }

    fn refuse_indexer(&self, proof: KnotProof, method: &Nsid) -> Result<Member, XrpcError> {
        Member::admit(proof, &self.indexers).map_err(|_| indexer_refused(method))
    }

    pub(crate) async fn authenticate(
        &self,
        headers: &HeaderMap,
        method: &Method,
    ) -> Result<Member, XrpcError> {
        let token = bearer(headers)?;
        let proof = self
            .atproto
            .verify_service_jwt(&token, method.nsid())
            .await
            .map_err(map_verify_error)?;
        self.refuse_indexer(proof, method.nsid())
    }

    pub(crate) async fn authenticate_for_repo(
        &self,
        headers: &HeaderMap,
        method: &Method,
        repo: &RepoDid,
    ) -> Result<Member, XrpcError> {
        let token = bearer(headers)?;
        let proof = self
            .atproto
            .verify_service_jwt_for_repo(&token, method.nsid(), repo)
            .await
            .map_err(map_verify_error)?;
        Member::admit_for_repo(proof, &self.index, &self.indexers).map_err(
            |refused| match refused {
                IndexerRefused::Listed => indexer_refused(method.nsid()),
                IndexerRefused::Unleased => reads::repo_not_found(),
            },
        )
    }

    // a bad token errors instead of reading as anonymous so the caller knows it's broken
    pub(crate) async fn reader(
        &self,
        headers: &HeaderMap,
        method: &Method,
        repo: &RepoDid,
    ) -> Result<Viewer, XrpcError> {
        if !headers.contains_key(AUTHORIZATION) {
            return Ok(self.linked_viewer(method, repo));
        }
        let token = bearer(headers)?;
        let proof = self.verify_reusable(&token, method.nsid(), repo).await?;
        self.viewer_of(proof, method.nsid())
    }

    // rejected links read as anonymous because an error leaks private repos
    fn linked_viewer(&self, method: &Method, repo: &RepoDid) -> Viewer {
        method
            .linked
            .as_ref()
            .and_then(|linked| linked.proof.clone().bind(repo))
            .and_then(|proof| Member::admit_for_repo(proof, &self.index, &self.indexers).ok())
            .map_or_else(Viewer::anonymous, Viewer::member)
    }

    // unlike authenticate_for_repo, lets a listed indexer in when it's allowed `reads`
    pub(crate) async fn authenticate_reader_for_repo(
        &self,
        headers: &HeaderMap,
        method: &Method,
        repo: &RepoDid,
        reads: &Nsid,
    ) -> Result<(AccountDid, Viewer), XrpcError> {
        let token = bearer(headers)?;
        let proof = self
            .atproto
            .verify_service_jwt_for_repo(&token, method.nsid(), repo)
            .await
            .map_err(map_verify_error)?;
        let actor = proof.did().clone();
        admit_write(self, &actor)?;
        let admitted = Admitted::of(proof, &self.index, &self.indexers, reads)
            .map_err(|_| indexer_refused(reads))?;
        Ok((actor, viewer_of_admitted(admitted)))
    }

    pub(crate) async fn authenticate_naming_repo(
        &self,
        headers: &HeaderMap,
        method: &Method,
        repo: &RepoDid,
    ) -> Result<Member, XrpcError> {
        let token = bearer(headers)?;
        if knot_atproto::token_audience(&token).is_ok_and(|aud| aud == *repo) {
            self.authenticate_for_repo(headers, method, repo).await
        } else {
            self.authenticate(headers, method).await
        }
    }

    pub(crate) async fn authenticate_write(
        &self,
        headers: &HeaderMap,
        method: &Method,
    ) -> Result<Member, XrpcError> {
        let actor = self.authenticate(headers, method).await?;
        admit_write(self, actor.did())?;
        Ok(actor)
    }

    pub(crate) async fn authenticate_write_naming_repo(
        &self,
        headers: &HeaderMap,
        method: &Method,
        repo: &RepoDid,
    ) -> Result<Member, XrpcError> {
        let actor = self.authenticate_naming_repo(headers, method, repo).await?;
        admit_write(self, actor.did())?;
        Ok(actor)
    }

    pub(crate) async fn authenticate_write_for_repo(
        &self,
        headers: &HeaderMap,
        method: &Method,
        repo: &RepoDid,
    ) -> Result<Member, XrpcError> {
        let actor = self.authenticate_for_repo(headers, method, repo).await?;
        admit_write(self, actor.did())?;
        Ok(actor)
    }

    pub(crate) fn legacy_admin_authorize(&self, headers: &HeaderMap) -> Result<(), XrpcError> {
        let secret = self
            .legacy_admin_secret
            .as_ref()
            .ok_or_else(|| XrpcError::auth_required("invalid admin credentials"))?;
        secret.authorize(headers)
    }

    pub(crate) fn legacy_admin_actor(
        &self,
        headers: &HeaderMap,
    ) -> Result<Option<AccountDid>, XrpcError> {
        let Some(secret) = self.legacy_admin_secret.as_ref() else {
            return Ok(None);
        };
        match secret.attempt(headers) {
            legacy_admin::LegacyAdminAttempt::Admitted => Ok(Some(self.service_owner.clone())),
            legacy_admin::LegacyAdminAttempt::Denied => {
                Err(XrpcError::auth_required("invalid admin credentials"))
            }
            legacy_admin::LegacyAdminAttempt::NotBasic => Ok(None),
        }
    }

    pub(crate) async fn audience_repo(&self, headers: &HeaderMap) -> Result<RepoDid, XrpcError> {
        let token = bearer(headers)?;
        knot_atproto::token_audience(&token)
            .map_err(knot_atproto::AtprotoError::from)
            .map_err(map_verify_error)
    }

    // a push token may name the repo only on a did route, where its aud is checked against the did
    // the caller sent. checked against a resolved path, the answer would say which repo the path is
    pub(crate) async fn authenticate_push(
        &self,
        headers: &HeaderMap,
        did_route: Option<&RepoDid>,
    ) -> Result<Member, XrpcError> {
        let token = git_credential(headers)?;
        let method = Nsid::new_owned(PUSH_NSID).expect("Push NSID is always a valid NSID");
        let addressed = did_route
            .filter(|repo| knot_atproto::token_audience(&token).is_ok_and(|aud| aud == **repo));
        let Some(repo) = addressed else {
            let proof = self.verify_reusable_for_knot(&token, &method).await?;
            return self.refuse_indexer(proof, &method);
        };
        let proof = self
            .atproto
            .verify_service_jwt_for_repo_guarded(&token, &method, repo, REUSABLE)
            .await
            .map_err(map_verify_error)?;
        Member::admit_for_repo(proof, &self.index, &self.indexers)
            .map_err(|_| indexer_refused(&method))
    }

    pub(crate) fn path_target(&self, owner: &OwnerDid, path: &ClonePath) -> GitTarget {
        GitTarget::Path(
            self.index
                .resolve_clone_path(owner, path)
                .ready_or_default(),
        )
    }

    pub(crate) async fn git_reader(
        &self,
        socket: SocketPeer,
        headers: &HeaderMap,
        target: &GitTarget,
        kind: knot_pack::ReadKind,
    ) -> Result<Viewer, XrpcError> {
        if !headers.contains_key(AUTHORIZATION) {
            return Ok(Viewer::anonymous());
        }
        let peer = self.proxy_trust.client_peer(headers, socket.ip());
        let guard = admit_pre_auth(self, peer)?;
        let token = git_credential(headers)?;
        if service_jwt::Token::parse(token.as_str())
            .is_ok_and(|token| token.header().typ == service_jwt::link::TYP)
        {
            let denied = || XrpcError::auth_required("invalid git read link");
            if kind != knot_pack::ReadKind::Fetch {
                return Err(denied());
            }
            let method = Nsid::new_owned(FETCH_NSID).expect("fetch NSID is valid");
            let key = self.secrets.public_key(&self.knot_did)?;
            let link = knot_atproto::verify_link(
                &key,
                knot_runtime::SignatureScheme::Secp256k1,
                &service_jwt::link::Pinned::bearer(token.as_str()),
                &self.knot_did,
                &method,
                self.now(),
            );
            let proof = link
                .zip(target.repo())
                .and_then(|(link, repo)| link.proof.bind(repo))
                .ok_or_else(denied)?;
            guard.refund();
            return self.viewer_of(proof, &method);
        }
        // git sends the same token for fetch and push so a push token has to read too
        let method = knot_atproto::token_method(&token)
            .ok()
            .flatten()
            .filter(|lxm| [FETCH_NSID, PUSH_NSID].contains(&lxm.as_str()))
            .and_then(|lxm| Nsid::new_owned(lxm).ok())
            .ok_or_else(|| XrpcError::auth_required("a git credential is a fetch or push token"))?;
        let proof = match target {
            GitTarget::Did(repo) => self.verify_reusable(&token, &method, repo).await.map(Some),
            GitTarget::Path(resolved) => self
                .verify_reusable_for_knot(&token, &method)
                .await
                .map(|proof| resolved.as_ref().map(|repo| proof.bind(repo))),
        };
        if proof.is_ok() {
            guard.refund();
        }
        match proof? {
            Some(proof) => self.viewer_of(proof, &method),
            None => Ok(Viewer::anonymous()),
        }
    }

    async fn verify_reusable(
        &self,
        token: &ServiceJwt,
        method: &Nsid,
        repo: &RepoDid,
    ) -> Result<RepoProof, XrpcError> {
        match knot_atproto::token_audience(token).is_ok_and(|aud| aud == *repo) {
            true => self
                .atproto
                .verify_service_jwt_for_repo_guarded(token, method, repo, REUSABLE)
                .await
                .map_err(map_verify_error),
            false => self
                .verify_reusable_for_knot(token, method)
                .await
                .map(|proof| proof.bind(repo)),
        }
    }

    pub(crate) async fn verify_reusable_for_knot(
        &self,
        token: &ServiceJwt,
        method: &Nsid,
    ) -> Result<KnotProof, XrpcError> {
        self.atproto
            .verify_service_jwt_guarded(token, method, REUSABLE)
            .await
            .map_err(map_verify_error)
    }
}

const REUSABLE: knot_atproto::ReplayGuard = knot_atproto::ReplayGuard::ReusableUntilExpiry;

pub(crate) fn read_json_sidecar<T: DeserializeOwned>(
    kv: &dyn RepoKv,
    key: RepoKvKey,
) -> Option<Result<T, serde_json::Error>> {
    kv.get(key)
        .ok()
        .flatten()
        .map(|bytes| serde_json::from_slice(&bytes))
}

pub(crate) fn write_json_sidecar<T: Serialize>(
    kv: &dyn RepoKv,
    key: RepoKvKey,
    value: &T,
) -> Result<(), StorageError> {
    kv.put(
        key,
        &serde_json::to_vec(value).map_err(|error| StorageError::Backend(error.to_string()))?,
    )
}

pub(crate) fn has(kv: &dyn RepoKv, key: RepoKvKey) -> bool {
    kv.get(key).is_ok_and(|value| value.is_some())
}

pub(crate) enum GitTarget {
    Did(RepoDid),
    // owner/path urls only take tokens for the knot, so a token is refused or bound the same way
    // whichever repo the path names, or none
    Path(Option<RepoDid>),
}

impl GitTarget {
    fn repo(&self) -> Option<&RepoDid> {
        match self {
            GitTarget::Did(did) => Some(did),
            GitTarget::Path(resolved) => resolved.as_ref(),
        }
    }
}

// listed by name because a prefix match would let a new git write method reach spindles
const SPINDLE_READS: &[&str] = &[
    FETCH_NSID,
    "com.atproto.repo.getRecord",
    "com.atproto.repo.listRecords",
    "com.atproto.sync.getRepoStatus",
    "org.tangled.git.getArchive",
    "org.tangled.git.getBlame",
    "org.tangled.git.getBlob",
    "org.tangled.git.getBranch",
    "org.tangled.git.getDiff",
    "org.tangled.git.getEntry",
    "org.tangled.git.getTag",
    "org.tangled.git.getTree",
    "org.tangled.git.listBranches",
    "org.tangled.git.listCommits",
    "org.tangled.git.listLanguages",
    "org.tangled.git.listRefs",
    "org.tangled.git.listTags",
    "org.tangled.repo.listRecordVersions",
];

fn spindle_reads(method: &Nsid) -> bool {
    SPINDLE_READS.contains(&method.as_str())
}

fn viewer_of_admitted(admitted: Admitted) -> Viewer {
    match admitted {
        Admitted::Member(member) => Viewer::member(member),
        Admitted::Indexer(indexer) => Viewer::listed_indexer(indexer),
    }
}

pub(crate) fn indexer_refused(method: &Nsid) -> XrpcError {
    XrpcError::auth_required(format!(
        "method binding mismatch: token isn't allowed to call {method}"
    ))
}

fn map_verify_error(error: AtprotoError) -> XrpcError {
    if error.is_transient() {
        XrpcError::upstream_unavailable(error.to_string())
    } else {
        XrpcError::auth_required(error.to_string())
    }
}

pub(crate) struct Method {
    nsid: Nsid,
    linked: Option<LinkedRead>,
    admission: Option<Arc<AdmitGuard>>,
}

impl Method {
    fn nsid(&self) -> &Nsid {
        &self.nsid
    }

    #[cfg(test)]
    pub(crate) fn from_nsid(nsid: &str) -> Self {
        Self {
            nsid: Nsid::new_owned(nsid).expect("Test route NSID parses"),
            linked: None,
            admission: None,
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Method {
    type Rejection = XrpcError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let matched = MatchedPath::from_request_parts(parts, state)
            .await
            .map_err(|_| XrpcError::internal("XRPC handler reached without a matched route"))?;
        let nsid = matched
            .as_str()
            .strip_prefix("/xrpc/")
            .ok_or_else(|| XrpcError::internal("XRPC route paths are prefixed with /xrpc/"))?;
        let nsid = Nsid::new_owned(nsid)
            .map_err(|_| XrpcError::internal("Route NSID is always a valid NSID"))?;
        Ok(Self {
            nsid,
            linked: parts.extensions.get::<LinkedRead>().cloned(),
            admission: parts.extensions.get::<Arc<AdmitGuard>>().cloned(),
        })
    }
}

pub fn router<H: HttpTransport, C: Clock>(state: Arc<XrpcState<H, C>>) -> Router {
    Router::new()
        .route(leases::REFRESH_ROUTE, post(leases::refresh_lease::<H, C>))
        .route(
            space::LIST_REPO_OPS_ROUTE,
            get(space::list_repo_ops::<H, C>),
        )
        .route(space::LIST_SPACES_ROUTE, get(space::list_spaces::<H, C>))
        .route(notify::REGISTER_ROUTE, post(notify::register::<H, C>))
        .route(
            invite_codes::REDEEM_ROUTE,
            post(invite_codes::redeem_invite_code::<H, C>),
        )
        .route(
            social::CREATE_RECORD_ROUTE,
            post(social::create_record::<H, C>),
        )
        .route(social::PUT_RECORD_ROUTE, post(social::put_record::<H, C>))
        .route(
            social::DELETE_RECORD_ROUTE,
            post(social::delete_record::<H, C>),
        )
        .route(
            social::LIST_RECORD_VERSIONS_ROUTE,
            get(social::list_record_versions::<H, C>),
        )
        .route(
            social::SUBMIT_PATCH_ROUTE,
            post(social::submit_patch::<H, C>),
        )
        .route(repos::CREATE_ROUTE, post(repos::create_repo::<H, C>))
        .route(repos::DELETE_ROUTE, post(repos::delete_repo::<H, C>))
        .route(handover::TRIGGER_ROUTE, post(handover::trigger::<H, C>))
        .route(handover::CANCEL_ROUTE, post(handover::cancel::<H, C>))
        .route(repos::RESERVE_ROUTE, post(repos::reserve_key::<H, C>))
        .route(mint::MINT_TOKEN_ROUTE, post(mint::mint_token::<H, C>))
        .route(mint::MINT_LINK_ROUTE, post(mint::mint_link::<H, C>))
        .route(
            service::RECEIVE_PACK_ROUTE,
            post(service::receive_pack::<H, C>),
        )
        .route(
            service::UPLOAD_PACK_ROUTE,
            post(service::upload_pack::<H, C>),
        )
        .route(
            branches::DELETE_ROUTE,
            post(branches::delete_branch::<H, C>),
        )
        .route(
            branches::SET_DEFAULT_ROUTE,
            post(branches::set_default_branch::<H, C>),
        )
        .route(reads::TREE_ROUTE, get(reads::repo_tree::<H, C>))
        .route(reads::LOG_ROUTE, get(reads::repo_log::<H, C>))
        .route(reads::BRANCHES_ROUTE, get(reads::repo_branches::<H, C>))
        .route(reads::BRANCH_ROUTE, get(reads::repo_branch::<H, C>))
        .route(reads::TAGS_ROUTE, get(reads::repo_tags::<H, C>))
        .route(reads::TAG_ROUTE, get(reads::repo_tag::<H, C>))
        .route(reads::BLOB_ROUTE, get(reads::repo_blob::<H, C>))
        .route(reads::ENTRY_ROUTE, get(reads::repo_entry::<H, C>))
        .route(reads::BLAME_ROUTE, get(reads::repo_blame::<H, C>))
        .route(reads::DIFF_ROUTE, get(reads::repo_diff::<H, C>))
        .route(reads::ARCHIVE_ROUTE, get(reads::repo_archive::<H, C>))
        .route(reads::LANGUAGES_ROUTE, get(reads::repo_languages::<H, C>))
        .route(reads::LIST_REFS_ROUTE, get(reads::git_list_refs::<H, C>))
        .route(imports::STATUS_ROUTE, get(imports::import_status::<H, C>))
        .route(service::VERSION_ROUTE, get(service::version::<H, C>))
        .route(atproto::GET_REPO_ROUTE, get(atproto::sync_get_repo::<H, C>))
        .route(
            "/xrpc/com.atproto.sync.getLatestCommit",
            get(atproto::sync_get_latest_commit::<H, C>),
        )
        .route(
            "/xrpc/com.atproto.sync.getRecord",
            get(atproto::sync_get_record::<H, C>),
        )
        .route(
            "/xrpc/com.atproto.sync.getBlocks",
            get(atproto::sync_get_blocks::<H, C>),
        )
        .route(
            "/xrpc/com.atproto.sync.listRepos",
            get(atproto::sync_list_repos::<H, C>),
        )
        .route(
            "/xrpc/com.atproto.sync.getRepoStatus",
            get(atproto::sync_get_repo_status::<H, C>),
        )
        .route(
            "/xrpc/com.atproto.repo.getRecord",
            get(atproto::repo_get_record::<H, C>),
        )
        .route(
            atproto::LIST_RECORDS_ROUTE,
            get(atproto::repo_list_records::<H, C>),
        )
        .route(
            "/xrpc/com.atproto.repo.describeRepo",
            get(atproto::repo_describe_repo::<H, C>),
        )
        .route(
            "/xrpc/com.atproto.server.describeServer",
            get(atproto::describe_server::<H, C>),
        )
        .route(
            "/xrpc/com.atproto.identity.resolveHandle",
            get(atproto::resolve_handle::<H, C>),
        )
        .route(
            "/xrpc/com.atproto.sync.subscribeRepos",
            get(firehose::subscribe_repos::<H, C>),
        )
        .route(
            blobs::UPLOAD_BLOB_ROUTE,
            post(blobs::upload_blob::<H, C>).layer(DefaultBodyLimit::max(
                knot_record::attachment::MAX_UPLOAD_BYTES as usize + 1024,
            )),
        )
        .route(blobs::GET_BLOB_ROUTE, get(blobs::get_blob::<H, C>))
        .route(blobs::LIST_BLOBS_ROUTE, get(blobs::list_blobs::<H, C>))
        .layer(from_fn_with_state(
            Arc::clone(&state),
            links::redeem::<H, C>,
        ))
        .layer(DefaultBodyLimit::max(state.byte_limits.body.get()))
        .layer(from_fn_with_state(
            Arc::clone(&state),
            enforce_pre_auth_limit::<H, C>,
        ))
        .merge(lfs::routes::<H, C>())
        .merge(receive::routes::<H, C>())
        .route(service::HEALTH_ROUTE, get(service::health::<H, C>))
        .layer(axum::middleware::from_fn(no_store_credentials))
        .with_state(state)
}

async fn no_store_credentials(request: Request, next: Next) -> Response {
    let credentialed = request.headers().contains_key(AUTHORIZATION);
    let mut response = next.run(request).await;
    if credentialed {
        response.headers_mut().insert(
            http::header::CACHE_CONTROL,
            http::HeaderValue::from_static("no-store"),
        );
    }
    response
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteKind {
    Read,
    Write,
    Git,
    Lfs,
    Ws,
    // everyone gets the same answer here so no repo can leak through it
    Open,
}

#[derive(Clone, Copy, Debug)]
pub struct RouteSpec {
    pub method: &'static str,
    pub path: &'static str,
    pub lxm: Option<&'static str>,
    pub kind: RouteKind,
}

const fn route(
    method: &'static str,
    path: &'static str,
    lxm: Option<&'static str>,
    kind: RouteKind,
) -> RouteSpec {
    RouteSpec {
        method,
        path,
        lxm,
        kind,
    }
}

use RouteKind::{Git, Lfs, Open, Read, Write, Ws};

pub fn indexer_may_call(method: &str) -> bool {
    method != PUSH_NSID
        && ROUTES.iter().any(|route| {
            let read =
                matches!(route.kind, Read | Git | Lfs) || route.path == space::LIST_SPACES_ROUTE;
            read && route.lxm == Some(method)
        })
}

// `just check-routes-enumerated` fails if a route in knot-xrpc or knot-pack is missing here
pub const ROUTES: &[RouteSpec] = &[
    route(
        "GET",
        "/xrpc/org.tangled.git.getTree",
        Some("org.tangled.git.getTree"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.listCommits",
        Some("org.tangled.git.listCommits"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.listBranches",
        Some("org.tangled.git.listBranches"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.getBranch",
        Some("org.tangled.git.getBranch"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.listTags",
        Some("org.tangled.git.listTags"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.getTag",
        Some("org.tangled.git.getTag"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.getBlob",
        Some("org.tangled.git.getBlob"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.getEntry",
        Some("org.tangled.git.getEntry"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.getBlame",
        Some("org.tangled.git.getBlame"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.getDiff",
        Some("org.tangled.git.getDiff"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.getArchive",
        Some("org.tangled.git.getArchive"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.listLanguages",
        Some("org.tangled.git.listLanguages"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.git.listRefs",
        Some("org.tangled.git.listRefs"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.sync.getRepo",
        Some("com.atproto.sync.getRepo"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.sync.getLatestCommit",
        Some("com.atproto.sync.getLatestCommit"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.sync.getRecord",
        Some("com.atproto.sync.getRecord"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.sync.getBlocks",
        Some("com.atproto.sync.getBlocks"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.sync.getRepoStatus",
        Some("com.atproto.sync.getRepoStatus"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.repo.getRecord",
        Some("com.atproto.repo.getRecord"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.repo.listRecords",
        Some("com.atproto.repo.listRecords"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.repo.describeRepo",
        Some("com.atproto.repo.describeRepo"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.sync.getBlob",
        Some("com.atproto.sync.getBlob"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.sync.listBlobs",
        Some("com.atproto.sync.listBlobs"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.repo.listRecordVersions",
        Some("org.tangled.repo.listRecordVersions"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.space.listRepoOps",
        Some("org.tangled.space.listRepoOps"),
        Read,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.repo.getImportStatus",
        Some("org.tangled.repo.getImportStatus"),
        Read,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.space.refreshLease",
        Some("org.tangled.space.refreshLease"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/com.atproto.repo.createRecord",
        Some("com.atproto.repo.createRecord"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/com.atproto.repo.putRecord",
        Some("com.atproto.repo.putRecord"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/com.atproto.repo.deleteRecord",
        Some("com.atproto.repo.deleteRecord"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.repo.createRepo",
        Some("org.tangled.repo.createRepo"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.repo.deleteRepo",
        Some("org.tangled.repo.deleteRepo"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.repo.reserveKey",
        Some("org.tangled.repo.reserveKey"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.repo.mintToken",
        Some("org.tangled.repo.mintToken"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.repo.mintLink",
        Some("org.tangled.repo.mintLink"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.git.receivePack",
        Some("org.tangled.git.receivePack"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.git.deleteBranch",
        Some("org.tangled.git.deleteBranch"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.git.setDefaultBranch",
        Some("org.tangled.git.setDefaultBranch"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.review.submitPatch",
        Some("org.tangled.review.submitPatch"),
        Write,
    ),
    route(
        "POST",
        "/xrpc/com.atproto.repo.uploadBlob",
        Some("com.atproto.repo.uploadBlob"),
        Write,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.sync.subscribeRepos",
        Some("com.atproto.sync.subscribeRepos"),
        Ws,
    ),
    route(
        "GET",
        "/{did}/info/refs",
        Some("org.tangled.git.uploadPack"),
        Git,
    ),
    route(
        "POST",
        "/{did}/git-upload-pack",
        Some("org.tangled.git.uploadPack"),
        Git,
    ),
    route(
        "POST",
        "/{did}/git-upload-archive",
        Some("org.tangled.git.uploadPack"),
        Git,
    ),
    route(
        "POST",
        "/{did}/git-receive-pack",
        Some("org.tangled.git.receivePack"),
        Git,
    ),
    route(
        "GET",
        "/{did}/{name}/info/refs",
        Some("org.tangled.git.uploadPack"),
        Git,
    ),
    route(
        "POST",
        "/{did}/{name}/git-upload-pack",
        Some("org.tangled.git.uploadPack"),
        Git,
    ),
    route(
        "POST",
        "/{did}/{name}/git-upload-archive",
        Some("org.tangled.git.uploadPack"),
        Git,
    ),
    route(
        "POST",
        "/{did}/{name}/git-receive-pack",
        Some("org.tangled.git.receivePack"),
        Git,
    ),
    route(
        "POST",
        "/{did}/info/lfs/objects/batch",
        Some("org.tangled.git.uploadPack"),
        Lfs,
    ),
    route(
        "GET",
        "/{did}/info/lfs/objects/{oid}",
        Some("org.tangled.git.uploadPack"),
        Lfs,
    ),
    route(
        "PUT",
        "/{did}/info/lfs/objects/{oid}",
        Some("org.tangled.git.receivePack"),
        Lfs,
    ),
    route(
        "POST",
        "/{did}/{name}/info/lfs/objects/batch",
        Some("org.tangled.git.uploadPack"),
        Lfs,
    ),
    route(
        "GET",
        "/{did}/{name}/info/lfs/objects/{oid}",
        Some("org.tangled.git.uploadPack"),
        Lfs,
    ),
    route(
        "PUT",
        "/{did}/{name}/info/lfs/objects/{oid}",
        Some("org.tangled.git.receivePack"),
        Lfs,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.sync.listRepos",
        Some("com.atproto.sync.listRepos"),
        Open,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.server.describeServer",
        Some("com.atproto.server.describeServer"),
        Open,
    ),
    route(
        "GET",
        "/xrpc/com.atproto.identity.resolveHandle",
        Some("com.atproto.identity.resolveHandle"),
        Open,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.knot.describeKnot",
        Some("org.tangled.knot.describeKnot"),
        Open,
    ),
    route(
        "GET",
        "/xrpc/org.tangled.space.listSpaces",
        Some("org.tangled.space.listSpaces"),
        Open,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.space.registerNotify",
        Some("org.tangled.space.registerNotify"),
        Open,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.temp.server.redeemInviteCode",
        Some("org.tangled.temp.server.redeemInviteCode"),
        Open,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.git.uploadPack",
        Some("org.tangled.git.uploadPack"),
        Open,
    ),
    route("GET", "/xrpc/_health", None, Open),
    route(
        "POST",
        "/xrpc/org.tangled.temp.server.createInviteCode",
        None,
        Open,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.temp.server.repairHandover",
        None,
        Open,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.temp.server.handoverRepo",
        Some("org.tangled.temp.server.handoverRepo"),
        Open,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.temp.server.cancelHandover",
        Some("org.tangled.temp.server.cancelHandover"),
        Open,
    ),
    route("POST", "/xrpc/org.tangled.temp.server.seedRepo", None, Open),
    route(
        "POST",
        "/xrpc/org.tangled.temp.server.uploadBlob",
        None,
        Open,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.temp.server.reMintShadow",
        None,
        Open,
    ),
    route(
        "POST",
        "/xrpc/org.tangled.temp.server.ackHandover",
        None,
        Open,
    ),
];

pub(crate) async fn enforce_pre_auth_limit<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    socket: SocketPeer,
    mut request: Request,
    next: Next,
) -> Response {
    let peer = state
        .proxy_trust
        .client_peer(request.headers(), socket.ip());
    match admit_pre_auth(&state, peer) {
        Ok(guard) => {
            if request.headers().contains_key(AUTHORIZATION)
                && request
                    .extensions()
                    .get::<MatchedPath>()
                    .is_some_and(|path| {
                        matches!(
                            path.as_str(),
                            atproto::GET_REPO_ROUTE
                                | atproto::LIST_RECORDS_ROUTE
                                | reads::ENTRY_ROUTE
                                | space::LIST_REPO_OPS_ROUTE
                                | space::LIST_SPACES_ROUTE
                        )
                    })
            {
                let guard = Arc::new(guard);
                request.extensions_mut().insert(Arc::clone(&guard));
                let response = next.run(request).await;
                drop(guard);
                return response;
            }
            let response = next.run(request).await;
            drop(guard);
            response
        }
        Err(error) => error.into_response(),
    }
}

pub(crate) fn admit_pre_auth<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    peer: Option<IpAddr>,
) -> Result<AdmitGuard, XrpcError> {
    state
        .limiter
        .admit(peer, state.atproto.now())
        .map_err(|rejection| match rejection {
            Rejection::RateLimited => XrpcError::rate_limited(
                knot_resource::Bucket::Peer,
                "Too many pre-authentication requests, please retry shortly",
            ),
            Rejection::Saturated => {
                XrpcError::overloaded("Knot is shedding pre-authentication load, retry shortly")
            }
        })
}

pub(crate) fn admit_write<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    actor: &AccountDid,
) -> Result<(), XrpcError> {
    state
        .writes
        .admit(&SubjectKey::new(actor), state.atproto.now())
        .map_err(|rejection| match rejection {
            Rejection::RateLimited => XrpcError::rate_limited(
                knot_resource::Bucket::ActorWrites,
                "This account is writing faster than knot takes writes, please retry shortly",
            ),
            Rejection::Saturated => {
                XrpcError::overloaded("Knot already tracks as many writers as it can take, please retry shortly, thank you for your patience")
            }
        })
}

pub fn admit_social(budget: SocialBudgetBytes, charge: SocialCharge) -> Result<(), XrpcError> {
    if budget.allows(charge) {
        return Ok(());
    }
    Err(XrpcError::rate_limited(
        knot_resource::Bucket::RepoSocial,
        format!(
            "this repository is at {} bytes of serving record text and this write leaves {} more, over its {} byte budget; editing or deleting a record frees the bytes of the version it replaces",
            charge.current.get(),
            charge.adding.get(),
            budget.get()
        ),
    ))
}

pub(crate) use knot_pack::BASIC_CHALLENGE;

fn strip_bearer(value: &str) -> Option<&str> {
    let (scheme, rest) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("Bearer").then_some(rest)
}

fn bearer(headers: &HeaderMap) -> Result<ServiceJwt, XrpcError> {
    headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(strip_bearer)
        .map(str::trim)
        .and_then(|token| ServiceJwt::new(token).ok())
        .ok_or_else(|| XrpcError::auth_required("Missing or malformed Bearer authorization header"))
}

pub(crate) struct BasicUser(String);

impl BasicUser {
    pub(crate) fn matches(&self, expected: &str) -> bool {
        use subtle::ConstantTimeEq as _;
        bool::from(self.0.as_bytes().ct_eq(expected.as_bytes()))
    }
}

pub(crate) struct BasicPassword(String);

impl BasicPassword {
    pub(crate) fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

pub(crate) struct BasicCredentials {
    pub(crate) user: BasicUser,
    pub(crate) password: BasicPassword,
}

pub(crate) fn basic_credentials(value: &str) -> Option<BasicCredentials> {
    let (scheme, rest) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("Basic") {
        return None;
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(rest.trim())
        .ok()?;
    let text = String::from_utf8(decoded).ok()?;
    let (user, password) = text.split_once(':')?;
    Some(BasicCredentials {
        user: BasicUser(user.to_string()),
        password: BasicPassword(password.to_string()),
    })
}

fn strip_basic(value: &str) -> Option<String> {
    basic_credentials(value)
        .map(|credentials| credentials.password.0)
        .filter(|password| !password.is_empty())
}

fn git_credential(headers: &HeaderMap) -> Result<ServiceJwt, XrpcError> {
    let value = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| XrpcError::auth_required(PackError::Unauthorized.to_string()))?;
    strip_bearer(value)
        .map(str::trim)
        .map(str::to_string)
        .or_else(|| strip_basic(value))
        .and_then(|token| ServiceJwt::new(token).ok())
        .ok_or_else(|| {
            XrpcError::auth_required("Authorization isn't a bearer token or basic credential")
        })
}

pub(crate) fn decode<T: DeserializeOwned>(body: &Bytes) -> Result<T, XrpcError> {
    serde_json::from_slice(body)
        .map_err(|error| XrpcError::invalid_request(format!("Invalid request body: {error}")))
}

pub(crate) fn ok_empty() -> Response {
    (StatusCode::OK, Json(json!({}))).into_response()
}

pub(crate) async fn project_collaborators<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
) -> Result<(), XrpcError> {
    let index = Arc::clone(&state.index);
    let target = repo.clone();
    run_blocking(move || index.ensure_collaborators(&target).map_err(XrpcError::from)).await
}

pub(crate) async fn current_member<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    actor: &AccountDid,
) -> Result<Resolved<bool>, XrpcError> {
    let index = Arc::clone(&state.index);
    run_blocking(move || index.refresh_members().map_err(XrpcError::from)).await?;
    Ok(state.index.effective_member(actor))
}

pub(crate) async fn authorize_push<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    actor: &AccountDid,
    read: &ReadGrant,
    denied: &str,
) -> Result<PushGrant, XrpcError> {
    // an unreadable list only stops whoever needs it, and owners go on without it
    if let Err(error) = project_collaborators(state, read.repo()).await
        && !knot_acl::owns(&state.index, read.repo(), actor)
    {
        return Err(error);
    }
    let acl = knot_acl::KnotAcl::new(&state.admins, state.admission, &state.index);
    knot_acl::push_grant(&acl, &state.index, read, actor)
        .ok_or_else(|| XrpcError::forbidden(denied))
}

pub(crate) async fn authorize_settings<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    actor: &AccountDid,
    grant: &ReadGrant,
) -> Result<(), XrpcError> {
    social::settings_authority(social::permission(state, actor, grant).await?)
}

pub(crate) async fn authorize_create<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    actor: &AccountDid,
    denied: &str,
) -> Result<(), XrpcError> {
    let acl = knot_acl::KnotAcl::new(&state.admins, state.admission, &state.index);
    let consent = match knot_acl::needs_membership(&acl, actor) {
        true => state.index.member_status(actor),
        false => knot_index::MemberStatus::unread(actor),
    };
    if knot_acl::can_create_repo(&acl, &consent).is_allowed() {
        Ok(())
    } else {
        Err(XrpcError::forbidden(denied))
    }
}

// auth goes before the repo lookup so private and missing repos look the same
pub(crate) async fn authenticate_pusher<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    socket: SocketPeer,
    headers: &HeaderMap,
    did_route: Option<&RepoDid>,
) -> Result<(AccountDid, Viewer), XrpcError> {
    let peer = state.proxy_trust.client_peer(headers, socket.ip());
    let guard = admit_pre_auth(state, peer)?;
    let proof = state.authenticate_push(headers, did_route).await?;
    guard.refund();
    Ok(actor_and_viewer(proof))
}

pub(crate) fn actor_and_viewer(member: Member) -> (AccountDid, Viewer) {
    (member.did().clone(), Viewer::member(member))
}

pub(crate) async fn run_blocking<T, F>(task: F) -> Result<T, XrpcError>
where
    F: FnOnce() -> Result<T, XrpcError> + Send + 'static,
    T: Send + 'static,
{
    match tokio::task::spawn_blocking(task).await {
        Ok(result) => result,
        Err(_) => Err(XrpcError::internal("Blocking task failed to complete")),
    }
}

#[derive(serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct OwnerSegment(String);

#[derive(serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct RepoNameSegment(String);

impl OwnerSegment {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl RepoNameSegment {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct RepoDidSegment(String);

impl RepoDidSegment {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    // as is, like knot-pack's did routes, so <did>.git is a missing repo on every route
    pub(crate) fn repo_did(&self) -> Option<RepoDid> {
        RepoDid::new(self.0.as_str()).ok()
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct RepoPathParams {
    pub(crate) did: OwnerSegment,
    pub(crate) name: RepoNameSegment,
}

pub(crate) fn resolve_repo_did<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    segment: &RepoDidSegment,
    viewer: &Viewer,
) -> Result<ReadGrant, XrpcError> {
    let did = segment
        .repo_did()
        .ok_or_else(|| XrpcError::not_found("Repository not found"))?;
    git_grant(knot_acl::read_grant(&state.index, did, viewer))
}

fn git_grant(resolved: Resolved<Option<ReadGrant>>) -> Result<ReadGrant, XrpcError> {
    match resolved {
        Resolved::Ready(Some(grant)) => Ok(grant),
        Resolved::Ready(None) => Err(XrpcError::not_found("Repository not found")),
        Resolved::Warming => Err(crate::reads::warming()),
    }
}

pub(crate) async fn resolve_repo_named<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    owner: &OwnerSegment,
    name: &RepoNameSegment,
    viewer: &Viewer,
) -> Result<ReadGrant, XrpcError> {
    let owner = resolve_owner_segment(state, owner).await?;
    let path = ClonePath::parse(name.as_str())
        .ok_or_else(|| XrpcError::not_found("Repository not found"))?;
    git_grant(knot_acl::read_grant_by_path(
        &state.index,
        &owner,
        &path,
        viewer,
    ))
}

async fn resolve_owner_segment<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    owner: &OwnerSegment,
) -> Result<OwnerDid, XrpcError> {
    let not_found = || XrpcError::not_found("Repository not found");
    match OwnerRef::parse(owner.as_str()).ok_or_else(not_found)? {
        OwnerRef::Did(did) => Ok(did),
        OwnerRef::Handle(handle) => state
            .atproto
            .resolve_handle_to_did(&handle)
            .await
            .map(OwnerDid::from)
            .map_err(|_| not_found()),
    }
}

#[cfg(test)]
mod credential_tests {
    use super::git_credential;
    use base64::Engine;
    use http::{HeaderMap, HeaderValue, header::AUTHORIZATION};

    fn with(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        headers
    }

    fn basic(user_pass: &str) -> String {
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(user_pass)
        )
    }

    #[test]
    fn a_bearer_token_is_taken_verbatim() {
        assert_eq!(
            git_credential(&with("Bearer jwt.abc.def"))
                .unwrap()
                .as_str(),
            "jwt.abc.def"
        );
        assert_eq!(
            git_credential(&with("bearer   jwt.abc.def"))
                .unwrap()
                .as_str(),
            "jwt.abc.def"
        );
    }

    #[test]
    fn a_basic_credential_yields_the_password_after_the_first_colon() {
        assert_eq!(
            git_credential(&with(&basic("x-tangled-token:jwt.abc.def")))
                .unwrap()
                .as_str(),
            "jwt.abc.def",
            "RFC 7617 puts the token in the password half, so the username stays colon-free"
        );
    }

    #[test]
    fn malformed_or_empty_credentials_are_rejected() {
        assert!(git_credential(&HeaderMap::new()).is_err());
        assert!(git_credential(&with("Bearer    ")).is_err());
        assert!(git_credential(&with(&basic("x-tangled-token:"))).is_err());
        assert!(git_credential(&with(&basic("no-colon"))).is_err());
        assert!(git_credential(&with("Basic !!!not-base64")).is_err());
        assert!(git_credential(&with("Digest whatever")).is_err());
    }
}
