use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::{HeaderMap, StatusCode};
use ipld_core::ipld::Ipld;
use knot_acl::{KnotAcl, ReadGrant, can_admin_knot};
use knot_capability::Capability;
use knot_cob::{COBS_PREFIX, CobHome, CobStore, cob_ref_name, parse_cob_ref};
use knot_git::{RefUpdate, Repo};
use knot_index::{PublicRepo, Resolved};
use knot_lfs::{ClaimedSize, LfsOid, Pool};
use knot_record::chain;
use knot_runtime::{Clock, HttpRequest, HttpTransport, Signer};
use knot_storage::{RepoKv, RepoKvKey, StorageError};
use knot_types::{
    ActorId, BlobCid, ChangeId, CobId, ObjectFormat, Oid, RecordAddress, RecordCid, RepoDid,
    Sha256Digest, Tid, TypeName, UnixMicros, UnixSeconds,
};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::XrpcState;
use crate::error::XrpcError;
use crate::forks::{self, Upstream};
use crate::{decode, run_blocking};

pub const TRIGGER_ROUTE: &str = "/xrpc/org.tangled.temp.server.handoverRepo";
pub const ACK_ROUTE: &str = "/xrpc/org.tangled.temp.server.ackHandover";
pub const CANCEL_ROUTE: &str = "/xrpc/org.tangled.temp.server.cancelHandover";

const FOSTER_DOWN_PARK_MIN_ATTEMPTS: usize = 20;
const FOSTER_DOWN_PARK_DENOMINATOR: usize = 2;
const QUARANTINE_AFTER_FAILURES: usize = 3;
const RETRY_ROUNDS: usize = 200;
const RETRY_PAUSE_SECS: u64 = 15;
const FOSTER_DOWN_BACKOFF_SECS: [u64; 3] = [15, 60, 300];
const ACK_BACKOFF_SECS: [u64; 3] = [1, 4, 0];
const KNOT_DOC_POLLS: usize = 12;
const CONFIRM_PAGES_AT_MOST: usize = 1_000;

#[derive(Default)]
pub struct HandoverSessions {
    running: std::sync::Mutex<BTreeMap<RepoDid, CancellationToken>>,
}

pub(crate) type IdentityCache = Arc<std::sync::Mutex<BTreeMap<Url, ActorId>>>;

impl HandoverSessions {
    fn locked(&self) -> std::sync::MutexGuard<'_, BTreeMap<RepoDid, CancellationToken>> {
        self.running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn acquire(self: &Arc<Self>, repo: &RepoDid) -> Option<HandoverLease> {
        let mut running = self.locked();
        (!running.contains_key(repo)).then(|| {
            let token = CancellationToken::new();
            running.insert(repo.clone(), token.clone());
            HandoverLease {
                sessions: Arc::clone(self),
                repo: repo.clone(),
                token,
            }
        })
    }

    fn stop(&self, repo: &RepoDid) -> Option<CancellationToken> {
        self.locked().get(repo).cloned()
    }
}

pub struct HandoverLease {
    sessions: Arc<HandoverSessions>,
    repo: RepoDid,
    token: CancellationToken,
}

impl Drop for HandoverLease {
    fn drop(&mut self) {
        self.sessions.locked().remove(&self.repo);
    }
}

// admin and boot work, there's no requester to check
fn repo_kv<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
) -> Result<knot_git::SidecarKv, knot_git::GitError> {
    state.repo_kv(&ReadGrant::internal(repo.clone()))
}

pub(crate) fn pending<H: HttpTransport, C: Clock>(state: &XrpcState<H, C>, repo: &RepoDid) -> bool {
    state.index.public_repo(repo) != Resolved::Ready(None)
        && repo_kv(state, repo).is_ok_and(|kv| {
            crate::has(&kv, RepoKvKey::HandoverJob) && !crate::has(&kv, RepoKvKey::HandoverDone)
        })
}

fn public_repo(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    repo: &RepoDid,
) -> Result<PublicRepo, XrpcError> {
    match state.index.public_repo(repo) {
        Resolved::Ready(Some(public)) => Ok(public),
        Resolved::Ready(None) => Err(XrpcError::invalid_request(
            "only public repos can be handed over",
        )),
        Resolved::Warming => Err(crate::reads::warming()),
    }
}

fn mark_settled(kv: &dyn RepoKv) -> Result<(), StorageError> {
    kv.put(RepoKvKey::HandoverDone, b"")
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FosterKnot(Url);

impl FosterKnot {
    pub fn new(raw: &str) -> Result<Self, String> {
        let url = Url::parse(raw).map_err(|_| format!("foster url {raw} isn't a url"))?;
        if !url_is_trusted(&url) {
            return Err(format!(
                "foster url {raw} must be https, or http on loopback. a foster knot is \
                 trusted over tls or not at all"
            ));
        }
        Ok(Self(url))
    }

    fn url(&self, path: &str) -> Url {
        let mut url = self.0.clone();
        url.path_segments_mut()
            .expect("an http url always has segments")
            .extend(path.split('/'));
        url
    }
}

pub(crate) fn url_is_trusted(url: &Url) -> bool {
    matches!(url.scheme(), "https") || matches!(url.scheme(), "http") && host_is_loopback(url)
}

fn host_is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct HandoverJob {
    repo: RepoDid,
    foster: FosterKnot,
    triggered_at: UnixSeconds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default)]
    consecutive_failures: usize,
}

impl HandoverJob {
    fn read(kv: &dyn RepoKv) -> Option<Result<Self, serde_json::Error>> {
        crate::read_json_sidecar(kv, RepoKvKey::HandoverJob)
    }

    fn stage(
        kv: &dyn RepoKv,
        repo: &PublicRepo,
        foster: &FosterKnot,
        now: UnixSeconds,
    ) -> Result<(), StorageError> {
        Self {
            repo: repo.repo().clone(),
            foster: foster.clone(),
            triggered_at: now,
            error: None,
            consecutive_failures: 0,
        }
        .write(kv)
    }

    fn write(&self, kv: &dyn RepoKv) -> Result<(), StorageError> {
        crate::write_json_sidecar(kv, RepoKvKey::HandoverJob, self)
    }
}

#[derive(Deserialize)]
struct HandoverInput {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
    #[serde(rename = "fosterUrl")]
    foster_url: String,
}

pub(crate) async fn trigger<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let (actor, viewer) = crate::actor_and_viewer(state.authenticate(&headers, &method).await?);
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, &actor).is_allowed() {
        return Err(XrpcError::forbidden(
            "only a knot admin may pull a repo back from its foster knot",
        ));
    }
    let input: HandoverInput = decode(&body)?;
    let grant = crate::reads::require_hosted(&state, input.repo_did.clone(), &viewer)?;
    let public = public_repo(&state, &input.repo_did)?;
    let foster = FosterKnot::new(&input.foster_url).map_err(XrpcError::invalid_request)?;
    let kv = state
        .repo_kv(&grant)
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    if crate::has(&kv, RepoKvKey::HandoverDone) {
        return Ok((
            StatusCode::OK,
            Json(serde_json::json!({
                "repoDid": input.repo_did,
                "state": "done",
            })),
        )
            .into_response());
    }
    let lease = state
        .handover_sessions
        .acquire(&input.repo_did)
        .ok_or_else(|| {
            XrpcError::conflict("a handover for this repo is already running on this knot")
        })?;
    HandoverJob::stage(&kv, &public, &foster, state.now())
        .map_err(|error| XrpcError::internal(format!("writing the handover job: {error}")))?;
    tokio::spawn(drive(
        Arc::clone(&state),
        input.repo_did.clone(),
        lease,
        Arc::new(std::sync::Mutex::new(BTreeMap::new())),
    ));
    Ok((
        StatusCode::OK,
        Json(serde_json::json!({
            "repoDid": input.repo_did,
            "state": "running",
        })),
    )
        .into_response())
}

#[derive(Deserialize)]
struct CancelInput {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
}

pub(crate) async fn cancel<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let (actor, viewer) = crate::actor_and_viewer(state.authenticate(&headers, &method).await?);
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, &actor).is_allowed() {
        return Err(XrpcError::forbidden(
            "only a knot admin may abandon a handover job",
        ));
    }
    let input: CancelInput = decode(&body)?;
    let grant = crate::reads::require_hosted(&state, input.repo_did.clone(), &viewer)?;
    let kv = state
        .repo_kv(&grant)
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    if let Some(running) = state.handover_sessions.stop(&input.repo_did) {
        running.cancel();
    }
    if !crate::has(&kv, RepoKvKey::HandoverJob) {
        return Err(XrpcError::not_found(format!(
            "{} has no handover job to abandon",
            input.repo_did
        )));
    }
    kv.delete(RepoKvKey::HandoverJob)
        .map_err(|error| XrpcError::internal(format!("removing the handover job: {error}")))?;
    mark_settled(&kv).map_err(|error| {
        XrpcError::internal(format!("settling the abandoned handover: {error}"))
    })?;
    tracing::info!(
        repo = %input.repo_did,
        "the handover job is abandoned and won't be staged again. a live pull stops at its next step"
    );
    Ok((
        StatusCode::OK,
        Json(serde_json::json!({ "repoDid": input.repo_did })),
    )
        .into_response())
}

async fn drive<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    repo: RepoDid,
    lease: HandoverLease,
    identities: IdentityCache,
) -> Result<crate::foster::RecordCount, XrpcError> {
    tokio::select! {
        () = lease.token.cancelled() => {
            tracing::info!(repo = %repo, "the handover was canceled. its job is abandoned");
            Ok(crate::foster::RecordCount::new(0))
        }
        outcome = finish(&state, &repo, &identities) => {
            match &outcome {
                Ok(records) => tracing::info!(repo = %repo, records = records.get(), "the handover finished. every fostered record of this repo is home"),
                Err(error) => tracing::error!(repo = %repo, %error, "the handover didn't complete. its job stays for a replay"),
            };
            outcome
        }
    }
}

pub(crate) async fn finish<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
    identities: &IdentityCache,
) -> Result<crate::foster::RecordCount, XrpcError> {
    let kv = repo_kv(state, repo).map_err(|error| XrpcError::internal(error.to_string()))?;
    let job = match HandoverJob::read(&kv) {
        Some(Ok(job)) => job,
        Some(Err(error)) => {
            return Err(XrpcError::internal(format!(
                "the handover sidecar for {repo} wouldn't decode: {error}"
            )));
        }
        None => {
            return Err(XrpcError::not_found(format!(
                "{repo} has no handover pending"
            )));
        }
    };
    let public = public_repo(state, repo)?;
    match handover(state, &public, &job.foster, identities).await {
        Ok(records) => {
            kv.delete(RepoKvKey::HandoverJob).map_err(|error| {
                XrpcError::internal(format!("retiring the finished handover job: {error}"))
            })?;
            mark_settled(&kv).map_err(|error| {
                XrpcError::internal(format!("settling the finished handover: {error}"))
            })?;
            let state = Arc::clone(state);
            let repo = repo.clone();
            tokio::spawn(async move {
                crate::keep_sweep::sweep_repo(&state, &repo).await;
            });
            Ok(records)
        }
        Err(error) => {
            HandoverJob {
                consecutive_failures: job.consecutive_failures + 1,
                error: Some(error.to_string()),
                ..job
            }
            .write(&kv)
            .map_err(|write_error| {
                XrpcError::internal(format!("recording the failed handover: {write_error}"))
            })?;
            Err(error)
        }
    }
}

/// Converts and drops the seeds a settled handover left behind, the way a finished handover
/// would have. `None` when the repo has no handover settled or no seeds left.
pub async fn repair<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) -> Result<Option<crate::foster::RecordCount>, XrpcError> {
    let settled = Arc::clone(state);
    let target = repo.clone();
    let grant = ReadGrant::internal(repo.clone());
    let converted = run_blocking(move || {
        let kv = settled
            .repo_kv(&grant)
            .map_err(|error| XrpcError::internal(error.to_string()))?;
        if !crate::has(&kv, RepoKvKey::HandoverDone) || crate::has(&kv, RepoKvKey::HandoverJob) {
            return Ok(None);
        }
        let _guard = settled.cob_locks.repo(&target);
        let git = settled.repos.open(&grant)?;
        if crate::foster::fostered_objects(&CobStore::new(&git))?.is_empty() {
            return Ok(None);
        }
        let signer = settled.secrets.signer(&settled.knot_did)?;
        let converted = crate::social::convert_seeded(&git, &target, &signer)?;
        crate::social::reconcile(&settled, &git, &grant, &signer, settled.now())?;
        confirm_local_leaves(&git, &converted)?;
        announce_rebuilt(&settled, &git, &target, settled.now());
        Ok(Some(crate::foster::RecordCount::new(converted.len())))
    })
    .await?;
    if converted.is_some() {
        prune_seeded(state, repo).await?;
    }
    Ok(converted)
}

/// [`repair`] over every native repo, logging each outcome.
pub async fn repair_all<H: HttpTransport, C: Clock>(state: Arc<XrpcState<H, C>>) {
    let (mut repaired, mut failed) = (0usize, 0usize);
    for repo in state.index.native_repos() {
        match repair(&state, &repo).await {
            Ok(Some(records)) => {
                repaired += 1;
                tracing::info!(repo = %repo, records = records.get(), "the settled handover's seeds are converted and dropped");
            }
            Ok(None) => {}
            Err(error) => {
                failed += 1;
                tracing::warn!(repo = %repo, %error, "the settled handover's seeds wouldn't convert");
            }
        }
    }
    tracing::info!(repaired, failed, "the handover repair finished");
}

async fn handover<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    public: &PublicRepo,
    foster: &FosterKnot,
    identities: &IdentityCache,
) -> Result<crate::foster::RecordCount, XrpcError> {
    let repo = public.repo();
    let url = foster.url(repo.as_str());
    let (object_format, advertised) = match advertised_cobs(state, &url).await? {
        Shadow::Absent => {
            tracing::info!(
                repo = %repo,
                "the foster knot doesn't shadow this repo, so its foster era is settled"
            );
            return Ok(crate::foster::RecordCount::new(0));
        }
        Shadow::Hosted(object_format, advertised) => (object_format, advertised),
    };
    if advertised.is_empty() {
        return Err(XrpcError::bad_gateway(format!(
            "the foster knot hosts {repo} with no cobs to its name, so an empty shadow \
             can't hand anything back"
        )));
    }
    let key = foster_key(state, foster, identities).await?;
    let upstream = Upstream::Remote(url, None);
    let grant = ReadGrant::internal(repo.clone());

    let repos = state.repos.clone();
    let target = grant.clone();
    let wanted = advertised.clone();
    let (local_format, local, missing) = run_blocking(move || {
        let git = repos.open(&target)?;
        let local: BTreeMap<String, Oid> = git
            .references()?
            .into_iter()
            .map(|record| (record.name.as_str().to_owned(), record.target))
            .collect();
        let missing: BTreeSet<Oid> = wanted
            .iter()
            .filter(|(type_name, object, tip)| {
                let name = cob_ref_name(type_name, *object).expect("a served cob ref name parses");
                local.get(name.as_str()) != Some(tip)
            })
            .map(|(_, _, tip)| *tip)
            .collect();
        Ok::<_, XrpcError>((git.object_format(), local, missing))
    })
    .await?;
    if local_format != object_format {
        return Err(XrpcError::invalid_request(
            "the foster knot and this knot disagree on the repo's object format",
        ));
    }
    let wants: Vec<Oid> = missing.into_iter().collect();
    let haves: Vec<Oid> = local.values().copied().collect();
    if !wants.is_empty() {
        forks::pull_objects(state, &upstream, &grant, wants, haves, object_format).await?;
    }
    raise_floor_to_foster_rev(state, foster, repo).await;
    let settled = Arc::clone(state);
    let target = repo.clone();
    let graphs = advertised.clone();
    let placed = local;
    let (converted, seeded) = run_blocking(move || {
        let _guard = settled.cob_locks.repo(&target);
        let git = settled.repos.open(&grant)?;
        let store = CobStore::new(&git);
        let home = CobHome::from(&target);
        for (type_name, object, tip) in &graphs {
            let history = crate::foster::history_of(type_name).ok_or_else(|| {
                XrpcError::bad_gateway(format!(
                    "the foster knot serves {} cobs whose history model this knot doesn't know",
                    type_name.as_str()
                ))
            })?;
            store.verify_type_from_tip(
                &home,
                type_name,
                *object,
                ChangeId::new(*tip),
                history,
                &key,
            )?;
        }
        apply_cob_refs(&git, &graphs, &placed)?;
        let signer = settled.secrets.signer(&settled.knot_did)?;
        let converted = crate::social::convert_seeded(&git, &target, &signer)?;
        crate::social::reconcile(&settled, &git, &grant, &signer, settled.now())?;
        confirm_local_leaves(&git, &converted)?;
        announce_rebuilt(&settled, &git, &target, settled.now());
        Ok((converted, crate::foster::seeded_versions(&store)?))
    })
    .await?;
    transfer_blobs(state, foster, repo, &converted).await?;
    confirm_foster_serving(state, foster, repo, &seeded).await?;
    prune_seeded(state, repo).await?;
    let records = crate::foster::RecordCount::new(seeded.len());
    let superseded: Vec<RecordAddress> = converted
        .iter()
        .filter(|converted| matches!(converted.settled, knot_cobs::Settled::Superseded))
        .map(|converted| converted.version.address.clone())
        .collect();
    send_ack(state, foster, repo, records, &superseded, state.now()).await?;
    Ok(records)
}

async fn prune_seeded<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) -> Result<(), XrpcError> {
    let target = repo.clone();
    let settled = Arc::clone(state);
    run_blocking(move || {
        let _guard = settled.cob_locks.repo(&target);
        let git = settled.repos.open(&ReadGrant::internal(target.clone()))?;
        let store = CobStore::new(&git);
        let seed_type = crate::foster::seed_type_name();
        let updates = crate::foster::fostered_objects(&store)?
            .into_values()
            .filter_map(|object| seeded_ref_delete(&git, &seed_type, object).transpose())
            .collect::<Result<Vec<_>, XrpcError>>()?;
        git.with_ref_txn(|txn| txn.update_refs(&updates))
            .map_err(XrpcError::from)
    })
    .await
}

fn seeded_ref_delete(
    git: &Repo,
    seed_type: &TypeName,
    object: CobId,
) -> Result<Option<RefUpdate>, XrpcError> {
    let name = cob_ref_name(seed_type, object).expect("a served cob ref name parses");
    Ok(git
        .find_ref(&name)?
        .map(|old| RefUpdate::Delete { name, old }))
}

enum Shadow {
    Absent,
    Hosted(ObjectFormat, Vec<(TypeName, CobId, Oid)>),
}

async fn advertised_cobs(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    url: &Url,
) -> Result<Shadow, XrpcError> {
    let refs = match knot_pack::remote_refs(state.git_http.as_ref(), url, &[COBS_PREFIX]).await {
        Ok(refs) => refs,
        // fostered repos are public and an anonymous miss answers 401, so both mean no shadow there
        Err(knot_pack::FetchError::Status(status)) if matches!(status.get(), 401 | 404) => {
            return Ok(Shadow::Absent);
        }
        Err(other) => return Err(forks::map_fetch(other)),
    };
    let parsed = refs
        .refs
        .iter()
        .filter(|record| record.name.as_str().starts_with(COBS_PREFIX))
        .map(|record| match parse_cob_ref(&record.name) {
            Some((type_name, object)) => Ok((type_name, object, record.target)),
            None => Err(XrpcError::bad_gateway(format!(
                "the foster knot serves a ref outside the cob ref rules: {}",
                record.name.as_str()
            ))),
        })
        .collect::<Result<Vec<_>, XrpcError>>()?;
    Ok(Shadow::Hosted(refs.object_format, parsed))
}

fn apply_cob_refs(
    git: &Repo,
    graphs: &[(TypeName, CobId, Oid)],
    placed: &BTreeMap<String, Oid>,
) -> Result<(), XrpcError> {
    let updates = graphs
        .iter()
        .filter_map(|(type_name, object, tip)| {
            let name = cob_ref_name(type_name, *object).expect("a served cob ref name parses");
            match placed.get(name.as_str()) {
                None => Some(Ok(RefUpdate::Create { name, new: *tip })),
                Some(&old) if old == *tip => None,
                Some(&old) => Some(
                    git.peel_to_commit(old)
                        .and_then(|base_old| {
                            git.peel_to_commit(*tip)
                                .and_then(|base_tip| git.merge_base(base_old, base_tip))
                        })
                        .map_err(XrpcError::from)
                        .and_then(|base| match base {
                            Some(base) if base.oid() == old => Ok(RefUpdate::Update {
                                name,
                                old,
                                new: *tip,
                            }),
                            _ => Err(XrpcError::bad_gateway(format!(
                                "the foster knot serves {name} at {tip}, which isn't \
                                 ahead of the local {old}"
                            ))),
                        }),
                ),
            }
        })
        .collect::<Result<Vec<_>, XrpcError>>()?;
    if !updates.is_empty() {
        git.update_refs(&updates)?;
    }
    Ok(())
}

fn confirm_local_leaves(
    git: &Repo,
    converted: &[crate::social::Converted],
) -> Result<(), XrpcError> {
    let leaves = futures::executor::block_on(chain::leaves(git))?;
    converted.iter().try_for_each(
        |crate::social::Converted {
             version, settled, ..
         }| {
            if matches!(settled, knot_cobs::Settled::Superseded) {
                return Ok(());
            }
            (leaves.get(&version.address.mst_key()) == Some(&version.produces.cid()))
                .then_some(())
                .ok_or_else(|| {
                    XrpcError::internal(format!(
                        "the rebuilt chain doesn't serve {} at {} the way the foster knot's \
                     last change recorded it",
                        version.address.mst_key().as_str(),
                        version.produces.cid()
                    ))
                })
        },
    )
}

fn announce_rebuilt<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    did: &RepoDid,
    now: UnixSeconds,
) {
    let rebuilt = chain::tip(git).and_then(|tip| match tip {
        Some(tip) => chain::commit_bytes(git, &tip).map(|commit| Some((tip, commit))),
        None => Ok(None),
    });
    match rebuilt {
        Ok(Some((tip, commit))) => {
            crate::firehose::feed_of(state, did).publish_sync(did, &tip.rev, &commit, now)
        }
        Ok(None) => {}
        Err(error) => tracing::warn!(
            repo = did.as_str(),
            %error,
            "the rebuilt tip wouldn't read, so its sync frame is skipped"
        ),
    }
}

pub(crate) fn advertises(described: &serde_json::Value, capability: &Capability) -> bool {
    described["capabilities"]
        .as_array()
        .is_some_and(|capabilities| {
            capabilities
                .iter()
                .any(|token| token.as_str() == Some(capability.token()))
        })
}

pub(crate) async fn knot_identity<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    base: &Url,
    who: &str,
    capability: &Capability,
    lacking: &str,
) -> Result<String, XrpcError> {
    let describe_url = crate::foster::origin_url(base, "xrpc/org.tangled.knot.describeKnot")?;
    let described = get_json(state.git_http.as_ref(), describe_url, who).await?;
    let did = described["did"]
        .as_str()
        .ok_or_else(|| XrpcError::bad_gateway("describeKnot leaves out the knot's own did"))?
        .to_owned();
    if !advertises(&described, capability) {
        return Err(XrpcError::invalid_request(format!("{did} {lacking}")));
    }
    let document_url = crate::foster::origin_root(base, ".well-known/did.json");
    let document = get_json(state.git_http.as_ref(), document_url, who).await?;
    if document["id"].as_str() != Some(did.as_str()) {
        return Err(XrpcError::bad_gateway(format!(
            "the did document served by {base} belongs to a different knot than describeKnot reported"
        )));
    }
    let wanted = format!("{did}#{}", knot_atproto::ATPROTO_METHOD);
    let multibase = document["verificationMethod"]
        .as_array()
        .and_then(|methods| {
            methods
                .iter()
                .find(|method| method["id"].as_str() == Some(wanted.as_str()))
        })
        .and_then(|method| method["publicKeyMultibase"].as_str())
        .ok_or_else(|| {
            XrpcError::bad_gateway(format!("{did} publishes no multikey under #atproto"))
        })?
        .to_owned();
    Ok(multibase)
}

async fn foster_key<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    foster: &FosterKnot,
    identities: &IdentityCache,
) -> Result<ActorId, XrpcError> {
    let cached = identities
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&foster.0)
        .cloned();
    match cached {
        Some(actor) => Ok(actor),
        None => {
            let multibase = knot_identity(
                state,
                &foster.0,
                "foster knot",
                &Capability::Foster,
                "doesn't take fostered repos",
            )
            .await?;
            let actor = ActorId::new(multibase).map_err(|_| {
                XrpcError::bad_gateway("the foster knot's multikey doesn't parse as a key")
            })?;
            identities
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(foster.0.clone(), actor.clone());
            Ok(actor)
        }
    }
}

async fn foster_latest_rev<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    foster: &FosterKnot,
    repo: &RepoDid,
) -> Result<Tid, XrpcError> {
    let mut url = crate::foster::origin_url(&foster.0, "xrpc/com.atproto.sync.getLatestCommit")?;
    url.query_pairs_mut().append_pair("did", repo.as_str());
    let served = get_json(state.git_http.as_ref(), url, "foster knot").await?;
    served["rev"]
        .as_str()
        .and_then(|rev| rev.parse::<Tid>().ok())
        .ok_or_else(|| {
            XrpcError::bad_gateway(
                "the foster knot serves getLatestCommit without a rev it can name",
            )
        })
}

async fn raise_floor_to_foster_rev<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    foster: &FosterKnot,
    repo: &RepoDid,
) {
    match foster_latest_rev(state, foster, repo).await {
        Ok(rev) => state.firehose.raise_floor(UnixMicros::new(rev.timestamp())),
        Err(error) => tracing::warn!(
            repo = repo.as_str(),
            %error,
            "the foster knot's latest rev wouldn't learn, so revs minted after the pull back may sit at or below the foster era"
        ),
    }
}

async fn confirm_foster_serving<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    foster: &FosterKnot,
    repo: &RepoDid,
    seeded: &[crate::foster::SeededVersion],
) -> Result<(), XrpcError> {
    let collections: BTreeSet<_> = seeded
        .iter()
        .map(|version| version.address.collection())
        .collect();
    let mut served: BTreeMap<RecordAddress, RecordCid> = BTreeMap::new();
    for collection in collections {
        let mut cursor: Option<String> = None;
        let mut asked: BTreeSet<String> = BTreeSet::new();
        loop {
            if asked.len() >= CONFIRM_PAGES_AT_MOST {
                return Err(XrpcError::bad_gateway(format!(
                    "the foster knot pages past {CONFIRM_PAGES_AT_MOST} pages of {collection} \
                     records without ending, so its shadow can't be confirmed"
                )));
            }
            let mut url = foster.url("xrpc/com.atproto.repo.listRecords");
            url.query_pairs_mut()
                .append_pair("repo", repo.as_str())
                .append_pair("collection", collection.as_str())
                .append_pair("limit", "100");
            if let Some(at) = &cursor {
                url.query_pairs_mut().append_pair("cursor", at);
            }
            let page = get_json(state.git_http.as_ref(), url, "foster knot").await?;
            let records = page["records"].as_array().ok_or_else(|| {
                XrpcError::bad_gateway(format!(
                    "the foster knot returned a listRecords page for {collection} with no \
                     records list"
                ))
            })?;
            let empty = records.is_empty();
            for record in records {
                let address = record["uri"].as_str().and_then(|uri| {
                    uri.strip_prefix(&format!("at://{}/", repo))
                        .and_then(|path| RecordAddress::parse_path(path).ok())
                });
                let address = address.ok_or_else(|| {
                    XrpcError::bad_gateway(format!(
                        "the foster knot's listRecords page for {collection} includes a record \
                         outside this repo: {}",
                        record["uri"]
                    ))
                })?;
                let cid = record["cid"].as_str().and_then(RecordCid::parse).ok_or_else(|| {
                    XrpcError::bad_gateway(format!(
                        "the foster knot's listRecords page serves {address:?} without a cid it can name"
                    ))
                })?;
                served.insert(address, cid);
            }
            cursor = page["cursor"]
                .as_str()
                .filter(|at| !at.is_empty())
                .map(str::to_owned);
            if cursor.is_none() || empty {
                break;
            }
            if cursor
                .as_deref()
                .is_some_and(|at| !asked.insert(at.to_owned()))
            {
                return Err(XrpcError::bad_gateway(format!(
                    "the foster knot keeps returning the same page of {collection} records, so \
                     its shadow can't be confirmed"
                )));
            }
        }
    }
    for version in seeded {
        let cid = served.get(&version.address).ok_or_else(|| {
            XrpcError::bad_gateway(format!(
                "the foster knot's records no longer include {}, so its shadow can't be confirmed",
                version.address.at_uri(repo)
            ))
        })?;
        if cid != &version.produces {
            return Err(XrpcError::internal(format!(
                "the foster knot serves {} at {cid} while the knot's graph recorded {}",
                version.address.at_uri(repo),
                version.produces.cid()
            )));
        }
    }
    Ok(())
}

fn collect_blob_cids(value: &Ipld, found: &mut BTreeSet<BlobCid>) -> Result<(), String> {
    match value {
        Ipld::Map(fields) => {
            if matches!(fields.get("$type"), Some(Ipld::String(kind)) if kind.as_str() == "blob")
                && let Some(Ipld::Link(link)) = fields.get("ref")
            {
                found.insert(BlobCid::new(*link).ok_or_else(|| link.to_string())?);
            }
            fields
                .values()
                .try_for_each(|field| collect_blob_cids(field, found))?;
        }
        Ipld::List(items) => items
            .iter()
            .try_for_each(|item| collect_blob_cids(item, found))?,
        _ => {}
    }
    Ok(())
}

async fn transfer_blobs<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    foster: &FosterKnot,
    repo: &RepoDid,
    converted: &[crate::social::Converted],
) -> Result<(), XrpcError> {
    let mut wanted = BTreeSet::new();
    for converted in converted {
        if matches!(converted.settled, knot_cobs::Settled::Superseded) {
            continue;
        }
        let body: Ipld =
            serde_ipld_dagcbor::from_slice(converted.body.as_bytes()).map_err(|error| {
                XrpcError::internal(format!("a settled record body wouldn't decode: {error}"))
            })?;
        collect_blob_cids(&body, &mut wanted).map_err(|cid| {
            XrpcError::bad_gateway(format!("a blob ref the store can't take: {cid}"))
        })?;
    }
    if wanted.is_empty() {
        return Ok(());
    }
    let grant = ReadGrant::internal(repo.clone());
    let store = state.lfs.open(&grant);
    let writer = state.lfs.store().open_internal(&grant);
    for cid in wanted {
        let oid = LfsOid::from_digest(cid.digest());
        if probe_blob(store.clone(), &oid).await?.is_some() {
            continue;
        }
        let mut url = foster.url("xrpc/com.atproto.sync.getBlob");
        url.query_pairs_mut()
            .append_pair("did", repo.as_str())
            .append_pair("cid", &cid.to_string());
        let bytes = fetch_blob(state, &url, &cid).await?;
        let claimed = ClaimedSize::new(bytes.len() as u64);
        let permit = writer.admit(claimed).map_err(|error| {
            XrpcError::internal(format!(
                "the blob store can't take the transferred bytes: {error}"
            ))
        })?;
        let stored = writer.clone();
        let owned = oid.clone();
        run_blocking(move || {
            let outcome = stored.put(Pool::Attachments, &owned, claimed, &mut &bytes[..]);
            drop(permit);
            outcome.map_err(|error| XrpcError::internal(error.to_string()))
        })
        .await?;
        if probe_blob(store.clone(), &oid).await?.is_none() {
            return Err(XrpcError::internal(format!(
                "the blob store didn't keep the bytes it just stored for {cid}"
            )));
        }
    }
    Ok(())
}

async fn probe_blob(
    store: knot_acl::RepoLfs,
    oid: &LfsOid,
) -> Result<Option<knot_lfs::LfsSize>, XrpcError> {
    let oid = oid.clone();
    run_blocking(move || {
        store
            .probe(Pool::Attachments, &oid)
            .map_err(|error| XrpcError::internal(error.to_string()))
    })
    .await
}

async fn fetch_blob<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    url: &Url,
    cid: &BlobCid,
) -> Result<Bytes, XrpcError> {
    let response = state
        .git_http
        .execute(HttpRequest::get(url.clone()))
        .await
        .map_err(|error| {
            XrpcError::bad_gateway(format!(
                "the foster knot's bytes for blob {cid} are unreachable: {error}"
            ))
        })?;
    if response.status == StatusCode::TOO_MANY_REQUESTS {
        return Err(XrpcError::throttled(format!(
            "the foster knot is rate-limiting the blob fetch for {cid}"
        )));
    }
    if !response.status.is_success() {
        return Err(XrpcError::bad_gateway(format!(
            "the foster knot returned {} for blob {cid}",
            response.status.as_u16()
        )));
    }
    if BlobCid::from_digest(Sha256Digest::hash(&response.body)) != *cid {
        return Err(XrpcError::bad_gateway(format!(
            "the bytes the foster knot served for {cid} don't hash to that cid"
        )));
    }
    Ok(response.body)
}

#[derive(Serialize)]
struct AckBody<'a> {
    #[serde(flatten)]
    signed: crate::foster::AckSigned<'a>,
    signature: String,
}

async fn send_ack<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    foster: &FosterKnot,
    repo: &RepoDid,
    records: crate::foster::RecordCount,
    superseded: &[RecordAddress],
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let signed = crate::foster::AckSigned {
        context: crate::foster::ACK_CONTEXT,
        repo_did: repo,
        records,
        acked_at: now,
        superseded,
    };
    let bytes = serde_ipld_dagcbor::to_vec(&signed)
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    let ack = AckBody {
        signed,
        signature: URL_SAFE_NO_PAD.encode(signer.sign(&bytes).as_bytes()),
    };
    let body: Bytes = serde_json::to_vec(&ack)
        .map_err(|error| XrpcError::internal(error.to_string()))?
        .into();
    let url = foster.url(ACK_ROUTE.trim_start_matches('/'));
    let mut rejected = None;
    let mut unreachable = None;
    for (attempt, backoff) in ACK_BACKOFF_SECS.iter().enumerate() {
        match state
            .git_http
            .execute(HttpRequest::post(url.clone(), body.clone()))
            .await
        {
            Ok(response) if response.status.is_success() => return Ok(()),
            Ok(response) => {
                rejected = Some((response.status, response.body));
                unreachable = None;
            }
            Err(error) => {
                unreachable = Some(error.to_string());
                rejected = None;
            }
        }
        let semantic = rejected.as_ref().is_some_and(|(status, _)| {
            *status != StatusCode::TOO_MANY_REQUESTS && status.as_u16() < 500
        });
        if semantic {
            if attempt > 0 || knot_doc_is_ours(state, repo).await {
                break;
            }
            await_knot_doc(state, repo).await;
        } else {
            tokio::time::sleep(std::time::Duration::from_secs(*backoff)).await;
        }
    }
    Err(match rejected {
        Some((StatusCode::TOO_MANY_REQUESTS, _)) => {
            XrpcError::throttled("the foster knot is rate-limiting the ack")
        }
        Some((status, body)) => XrpcError::conflict(format!(
            "the foster knot rejected the ack with {}: {}",
            status.as_u16(),
            String::from_utf8_lossy(&body)
        )),
        None => XrpcError::bad_gateway(format!(
            "the foster knot wouldn't take the ack: {}",
            unreachable.expect("every failed ack attempt leaves its reason")
        )),
    })
}

async fn knot_doc_is_ours<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
) -> bool {
    state
        .atproto
        .resolve_knot_endpoint(repo)
        .await
        .is_ok_and(|endpoint| {
            endpoint.origin().ascii_serialization() == state.knot_service_url.as_str()
        })
}

async fn await_knot_doc<H: HttpTransport, C: Clock>(state: &XrpcState<H, C>, repo: &RepoDid) {
    for _ in 0..KNOT_DOC_POLLS {
        if knot_doc_is_ours(state, repo).await {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    tracing::warn!(
        repo = %repo,
        "the repo's did document still doesn't point at this knot, so the rejected ack stands"
    )
}

pub(crate) async fn get_json(
    http: &dyn HttpTransport,
    url: Url,
    who: &str,
) -> Result<serde_json::Value, XrpcError> {
    let response = http
        .execute(HttpRequest::get(url))
        .await
        .map_err(|error| XrpcError::bad_gateway(format!("the {who} is unreachable: {error}")))?;
    if response.status == StatusCode::TOO_MANY_REQUESTS {
        return Err(XrpcError::throttled(format!(
            "the {who} is rate-limiting the handover"
        )));
    }
    if !response.status.is_success() {
        return Err(XrpcError::bad_gateway(format!(
            "the {who} returned {}",
            response.status.as_u16()
        )));
    }
    serde_json::from_slice(&response.body).map_err(|error| {
        XrpcError::bad_gateway(format!("the {who} returned non-json bytes: {error}"))
    })
}

pub fn recover(state: &XrpcState<impl HttpTransport, impl Clock>) -> Vec<RepoDid> {
    crate::imports::child_dirs(state.repos.scratch_dir())
        .into_iter()
        .flat_map(|method| crate::imports::child_dirs(&method))
        .flat_map(|shard| crate::imports::child_dirs(&shard))
        .map(|repo_path| (knot_git::SidecarKv::new(&repo_path), repo_path))
        .filter(|(kv, _)| !crate::has(kv, RepoKvKey::HandoverDone))
        .filter_map(|(kv, repo_path)| match HandoverJob::read(&kv) {
            Some(Ok(job)) => {
                if job.consecutive_failures >= QUARANTINE_AFTER_FAILURES {
                    tracing::info!(
                        repo = %job.repo,
                        consecutive_failures = job.consecutive_failures,
                        "the handover keeps failing, so its repo sits out this boot's replay; an admin trigger still drives it"
                    );
                    return None;
                }
                matches!(state.index.public_repo(&job.repo), Resolved::Ready(Some(_)))
                    .then_some(job.repo)
            }
            Some(Err(error)) => {
                tracing::error!(path = %repo_path.display(), %error, "couldn't decode the handover sidecar; leaving it alone");
                None
            }
            None => None,
        })
        .collect()
}

fn stage_all(state: &XrpcState<impl HttpTransport, impl Clock>, foster: &FosterKnot) -> usize {
    state
        .index
        .native_repos()
        .into_iter()
        .filter_map(|repo| {
            let Resolved::Ready(Some(public)) = state.index.public_repo(&repo) else {
                return None;
            };
            let kv = repo_kv(state, &repo).ok()?;
            (!crate::has(&kv, RepoKvKey::HandoverJob) && !crate::has(&kv, RepoKvKey::HandoverDone))
                .then_some((public, kv))
        })
        .filter(|(public, kv)| {
            HandoverJob::stage(kv, public, foster, state.now())
                .inspect_err(|error| tracing::error!(repo = %public.repo(), %error, "couldn't stage the handover job"))
                .is_ok()
        })
        .count()
}

pub async fn run_boot<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    shutdown: CancellationToken,
    auto: Option<FosterKnot>,
    boot_width: usize,
) {
    let identities: IdentityCache = Arc::new(std::sync::Mutex::new(BTreeMap::new()));
    if let Some(foster) = &auto {
        match foster_key(&state, foster, &identities).await {
            Ok(_) => {
                let staged = stage_all(&state, foster);
                if staged > 0 {
                    tracing::info!(
                        repos = staged,
                        "the public repos will pull their shadowed records home"
                    );
                }
            }
            Err(error) => tracing::error!(
                %error,
                "social.foster_url doesn't answer as a foster knot, so no handovers are staged this boot"
            ),
        }
    }
    let pending = recover(&state);
    if pending.is_empty() {
        return;
    }
    tracing::info!(
        repos = pending.len(),
        "handover jobs that a crash left half-finished will now replay"
    );
    replay(
        pending,
        Drain::default(),
        &state,
        &identities,
        &shutdown,
        boot_width,
    )
    .await
}

#[derive(Default)]
struct Drain {
    attempts: usize,
    foster_down: usize,
    pauses: usize,
    rounds: usize,
    parked: bool,
}

async fn replay<H: HttpTransport, C: Clock>(
    queue: Vec<RepoDid>,
    drain: Drain,
    state: &Arc<XrpcState<H, C>>,
    identities: &IdentityCache,
    shutdown: &CancellationToken,
    boot_width: usize,
) {
    if queue.is_empty() || drain.parked || shutdown.is_cancelled() {
        return;
    }
    let (next, drain) = drain_pass(queue, drain, state, identities, shutdown, boot_width).await;
    if drain.parked || next.is_empty() || drain.rounds >= RETRY_ROUNDS {
        return;
    }
    tokio::select! {
        () = tokio::time::sleep(std::time::Duration::from_secs(RETRY_PAUSE_SECS)) => {}
        () = shutdown.cancelled() => return,
    }
    Box::pin(replay(
        next,
        Drain {
            rounds: drain.rounds + 1,
            ..drain
        },
        state,
        identities,
        shutdown,
        boot_width,
    ))
    .await
}

async fn drain_pass<H: HttpTransport, C: Clock>(
    queue: Vec<RepoDid>,
    drain: Drain,
    state: &Arc<XrpcState<H, C>>,
    identities: &IdentityCache,
    shutdown: &CancellationToken,
    boot_width: usize,
) -> (Vec<RepoDid>, Drain) {
    use futures::StreamExt as _;
    futures::stream::iter(queue.chunks(boot_width))
        .fold(
            (Vec::new(), drain),
            |(mut unfinished, drain), batch| async move {
                if drain.parked || shutdown.is_cancelled() {
                    return (unfinished, drain);
                }
                let (mut batch_unfinished, drain) =
                    drain_batch(batch, drain, state, identities, shutdown).await;
                unfinished.append(&mut batch_unfinished);
                (unfinished, drain)
            },
        )
        .await
}

async fn drain_batch<H: HttpTransport, C: Clock>(
    batch: &[RepoDid],
    drain: Drain,
    state: &Arc<XrpcState<H, C>>,
    identities: &IdentityCache,
    shutdown: &CancellationToken,
) -> (Vec<RepoDid>, Drain) {
    let running = batch
        .iter()
        .filter_map(|repo| {
            let lease = state.handover_sessions.acquire(repo)?;
            Some((
                repo.clone(),
                tokio::spawn(drive(
                    Arc::clone(state),
                    repo.clone(),
                    lease,
                    Arc::clone(identities),
                )),
            ))
        })
        .collect::<Vec<_>>();
    let folded = futures::future::join_all(
        running
            .into_iter()
            .map(|(repo, task)| async move { (repo, task.await) }),
    )
    .await
    .into_iter()
    .fold(BatchFold::default(), |fold, (repo, outcome)| {
        fold.absorbing(repo, outcome)
    });
    let drain = Drain {
        attempts: drain.attempts + folded.attempts,
        foster_down: drain.foster_down + folded.foster_down,
        ..drain
    };
    if drain.attempts < FOSTER_DOWN_PARK_MIN_ATTEMPTS
        || drain.foster_down * FOSTER_DOWN_PARK_DENOMINATOR <= drain.attempts
    {
        return (folded.unfinished, drain);
    }
    let Some(pause) = FOSTER_DOWN_BACKOFF_SECS.get(drain.pauses) else {
        tracing::error!(
            attempts = drain.attempts,
            foster_down = drain.foster_down,
            "the foster knot keeps answering with gateway errors, so the remaining handovers wait for the next boot"
        );
        return (
            folded.unfinished,
            Drain {
                parked: true,
                ..drain
            },
        );
    };
    tracing::error!(
        attempts = drain.attempts,
        foster_down = drain.foster_down,
        pause_secs = pause,
        "the foster knot keeps answering with gateway errors; the handovers pause before they resume"
    );
    tokio::select! {
        () = tokio::time::sleep(std::time::Duration::from_secs(*pause)) => {}
        () = shutdown.cancelled() => {
            return (folded.unfinished, Drain { parked: true, ..drain });
        }
    }
    (
        folded.unfinished,
        Drain {
            pauses: drain.pauses + 1,
            ..drain
        },
    )
}

#[derive(Default)]
struct BatchFold {
    unfinished: Vec<RepoDid>,
    attempts: usize,
    foster_down: usize,
}

impl BatchFold {
    fn absorbing(
        mut self,
        repo: RepoDid,
        outcome: Result<Result<crate::foster::RecordCount, XrpcError>, tokio::task::JoinError>,
    ) -> Self {
        match outcome {
            Ok(Ok(_)) => self.attempts += 1,
            Ok(Err(error)) => {
                if error.status() == StatusCode::BAD_GATEWAY {
                    self.foster_down += 1;
                }
                self.attempts += 1;
                self.unfinished.push(repo);
            }
            Err(error) => {
                tracing::error!(%error, "a handover replay task died");
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_foster_url_takes_https_or_loopback_http_with_a_host() {
        assert!(FosterKnot::new("https://foster.nel.pet").is_ok());
        assert!(FosterKnot::new("http://127.0.0.1:7433").is_ok());
        assert!(FosterKnot::new("http://localhost:9110").is_ok());
        assert!(FosterKnot::new("http://foster.nel.pet").is_err());
        assert!(FosterKnot::new("ftp://foster.nel.pet").is_err());
        assert!(FosterKnot::new("not a url").is_err());
        assert!(FosterKnot::new("https://").is_err());
    }

    #[test]
    fn a_repo_url_hangs_off_the_foster_base() {
        let foster = FosterKnot::new("https://foster.nel.pet/").unwrap();
        let repo = RepoDid::new("did:plc:feralpearl").unwrap();
        assert_eq!(
            foster.url(repo.as_str()).as_str(),
            "https://foster.nel.pet/did:plc:feralpearl"
        );
    }
}
