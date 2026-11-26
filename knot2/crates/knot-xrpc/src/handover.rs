use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, PoisonError};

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
use knot_git::RefUpdate;
use knot_index::{PublicRepo, RepoIndex, Resolved};
use knot_lfs::{ClaimedSize, LfsOid, Pool};
use knot_record::manifest::MANIFEST_COLLECTION;
use knot_runtime::{Clock, HttpRequest, HttpTransport, Signer};
use knot_storage::{RepoKv, RepoKvKey, StorageError};
use knot_types::{
    BlobCid, Oid, RecordAddress, RecordBody, RefName, RepoDid, Sha256Digest, Tid, UnixMicros,
    UnixSeconds,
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

/// Holds the fetched foster chain until the import is acked.
const SCRATCH_REF: &str = "refs/hidden/handover";
const FOSTER_DOWN_PARK_MIN_ATTEMPTS: usize = 20;
const FOSTER_DOWN_PARK_DENOMINATOR: usize = 2;
const QUARANTINE_AFTER_FAILURES: usize = 3;
const RETRY_ROUNDS: usize = 200;
const RETRY_PAUSE_SECS: u64 = 15;
const FOSTER_DOWN_BACKOFF_SECS: [u64; 3] = [15, 60, 300];
const ACK_BACKOFF_SECS: [u64; 3] = [1, 4, 0];
const KNOT_DOC_POLLS: usize = 12;

#[derive(Default)]
pub struct HandoverSessions {
    running: std::sync::Mutex<BTreeMap<RepoDid, CancellationToken>>,
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    progress: Option<Progress>,
}

/// How far the replay got, so a resumed import neither repeats nor skips a version.
#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
struct Progress {
    /// The local tip when the replay began: the addresses it holds stay local.
    base: Option<Oid>,
    replayed: Option<Oid>,
}

impl HandoverJob {
    fn staged(repo: RepoDid, foster: FosterKnot, at: UnixSeconds) -> Self {
        Self {
            repo,
            foster,
            triggered_at: at,
            error: None,
            consecutive_failures: 0,
            progress: None,
        }
    }

    fn read(kv: &dyn RepoKv) -> Option<Result<Self, serde_json::Error>> {
        crate::read_json_sidecar(kv, RepoKvKey::HandoverJob)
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
    public_repo(&state, &input.repo_did)?;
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
    let job = match HandoverJob::read(&kv) {
        Some(Ok(job)) if job.foster == foster => HandoverJob {
            error: None,
            consecutive_failures: 0,
            ..job
        },
        _ => HandoverJob::staged(input.repo_did.clone(), foster, state.now()),
    };
    job.write(&kv)
        .map_err(|error| XrpcError::internal(format!("writing the handover job: {error}")))?;
    tokio::spawn(drive(Arc::clone(&state), input.repo_did.clone(), lease));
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
) -> Result<crate::foster::RecordCount, XrpcError> {
    tokio::select! {
        () = lease.token.cancelled() => {
            tracing::info!(repo = %repo, "the handover was canceled. its job is abandoned");
            Ok(crate::foster::RecordCount::new(0))
        }
        outcome = finish(&state, &repo) => {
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
    match handover(state, &public, &job).await {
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
            let job = match HandoverJob::read(&kv) {
                Some(Ok(progressed)) => progressed,
                _ => job,
            };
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

async fn handover<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    public: &PublicRepo,
    job: &HandoverJob,
) -> Result<crate::foster::RecordCount, XrpcError> {
    let repo = public.repo();
    let foster = &job.foster;
    let url = foster.url(repo.as_str());
    let advertised = match knot_pack::remote_refs(
        state.git_http.as_ref(),
        &url,
        &[knot_cob2::ATPROTO_REF],
    )
    .await
    {
        Ok(refs) => refs,
        Err(knot_pack::FetchError::Status(status)) if status.get() == 404 => {
            tracing::info!(
                repo = %repo,
                "the foster knot doesn't shadow this repo, so its foster era is settled"
            );
            return Ok(crate::foster::RecordCount::new(0));
        }
        Err(other) => return Err(forks::map_fetch(other)),
    };
    let tip = advertised
        .refs
        .iter()
        .find(|record| record.name.as_str() == knot_cob2::ATPROTO_REF)
        .map(|record| record.target)
        .ok_or_else(|| {
            XrpcError::bad_gateway(format!(
                "the foster knot hosts {repo} without an atproto chain, so it has nothing to \
                 hand back"
            ))
        })?;
    let repos = state.repos.clone();
    let target = public.clone();
    let (local_format, haves) = run_blocking(move || {
        let git = repos.open_public(&target)?;
        let haves = match git.contains(tip) {
            true => None,
            false => Some(git.references()?.into_iter().map(|r| r.target).collect()),
        };
        Ok::<_, XrpcError>((git.object_format(), haves))
    })
    .await?;
    if local_format != advertised.object_format {
        return Err(XrpcError::invalid_request(
            "the foster knot and this knot disagree on the repo's object format",
        ));
    }
    if let Some(haves) = haves {
        forks::pull_objects(
            state,
            &Upstream::Remote(url, None),
            &ReadGrant::internal(repo.clone()),
            vec![tip],
            haves,
            local_format,
        )
        .await?;
    }
    raise_floor_to_foster_rev(state, foster, repo).await;
    let replaying = Arc::clone(state);
    let target = repo.clone();
    let job = job.clone();
    let replayed = run_blocking(move || replay_foster_chain(&replaying, &target, job, tip)).await?;
    transfer_blobs(state, foster, repo, &replayed.records).await?;
    let records = crate::foster::RecordCount::new(replayed.records.len());
    send_ack(
        state,
        foster,
        repo,
        records,
        &replayed.superseded,
        state.now(),
    )
    .await?;
    let repos = state.repos.clone();
    let target = public.clone();
    run_blocking(move || {
        let git = repos.open_public(&target)?;
        let name = scratch_ref();
        if let Some(old) = git.find_ref(&name)? {
            git.update_refs(&[RefUpdate::Delete { name, old }])?;
        }
        Ok(())
    })
    .await?;
    Ok(records)
}

fn scratch_ref() -> RefName {
    RefName::new(SCRATCH_REF).expect("the scratch ref name is valid")
}

/// The foster tip's records, split into what came home and what stayed local.
#[derive(Default)]
struct Replayed {
    records: Vec<(RecordAddress, RecordBody)>,
    superseded: Vec<RecordAddress>,
}

/// The knot writes these itself, so a foster's copy never replaces the local one.
pub(crate) fn knot_owned(address: &RecordAddress) -> bool {
    let collection = address.collection().as_str();
    collection == MANIFEST_COLLECTION || collection == knot_record::git_refs::GIT_REFS_COLLECTION
}

pub(crate) fn tree_records(
    chain: &knot_cob2::git::Repository,
    commit: Oid,
) -> Result<Vec<(RecordAddress, Oid)>, XrpcError> {
    chain
        .ls_tree(commit.object_id())?
        .into_iter()
        .filter_map(|(path, blob)| Some((knot_cob2::Address::from_path(path.as_ref())?, blob)))
        .map(|(address, blob)| Ok((record_address(&address)?, blob.into())))
        .collect()
}

fn record_address(address: &knot_cob2::Address) -> Result<RecordAddress, XrpcError> {
    RecordAddress::parse_path(&address.to_string())
        .map_err(|error| XrpcError::bad_gateway(format!("{address}: {error}")))
}

/// Addresses the local chain held when the import began, and knot-owned ones, stay local.
fn replay_foster_chain<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
    mut job: HandoverJob,
    tip: Oid,
) -> Result<Replayed, XrpcError> {
    let grant = ReadGrant::internal(repo.clone());
    let kv = state
        .repo_kv(&grant)
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    let signer = state.secrets.signer(&state.knot_did)?;
    let _guard = state.cob_locks.repo(repo);
    let git = state.repos.open(&grant)?;
    let name = scratch_ref();
    match git.find_ref(&name)? {
        Some(old) if old == tip => {}
        Some(old) => git.update_refs(&[RefUpdate::Update {
            name,
            old,
            new: tip,
        }])?,
        None => git.update_refs(&[RefUpdate::Create { name, new: tip }])?,
    }
    let chain = knot_cob2::git::Repository::open(git.git().clone());
    let handle = state.repo_indexes.of(&grant)?;
    let mut index = handle.lock().unwrap_or_else(PoisonError::into_inner);
    let RepoIndex {
        store, mst, social, ..
    } = &mut *index;
    let mut progress = match job.progress {
        Some(progress) => progress,
        None => Progress {
            base: store.tip()?.map(Oid::from),
            replayed: None,
        },
    };
    let record_progress = |job: &mut HandoverJob, progress: Progress| {
        job.progress = Some(progress);
        job.write(&kv)
            .map_err(|error| XrpcError::internal(format!("recording the replay: {error}")))
    };
    record_progress(&mut job, progress)?;
    let mut commits = Vec::new();
    let mut resumed = progress.replayed.is_none();
    for entry in chain.log(Some(tip.object_id())) {
        let entry = entry?;
        if Some(Oid::from(entry.id)) == progress.replayed {
            resumed = true;
            break;
        }
        commits.push(entry);
    }
    if !resumed {
        return Err(XrpcError::bad_gateway(
            "the foster chain no longer holds the last commit this handover replayed",
        ));
    }
    let base: BTreeSet<RecordAddress> = match progress.base {
        Some(base) => tree_records(&chain, base)?
            .into_iter()
            .map(|(address, _)| address)
            .collect(),
        None => BTreeSet::new(),
    };
    let stays = |address: &RecordAddress| base.contains(address) || knot_owned(address);
    for entry in commits.into_iter().rev() {
        let mut changed = Vec::new();
        for (path, blob) in chain.changed_blobs(entry.parent, entry.id)? {
            let Some(address) = knot_cob2::Address::from_path(path.as_ref()) else {
                continue;
            };
            let record = record_address(&address)?;
            if stays(&record) {
                continue;
            }
            let blob = blob.ok_or_else(|| {
                XrpcError::bad_gateway(format!(
                    "the foster chain hard-deletes {address}, which a knot never writes"
                ))
            })?;
            changed.push((address, record, RecordBody::new(chain.read_blob(blob)?)?));
        }
        if !changed.is_empty() {
            let mut tx = store.begin(mst)?;
            let mut staged = Vec::new();
            for (address, record, body) in changed {
                let standing = tx.cid_after_this_write(&address)?;
                if standing != Some(body.cid().cid()) {
                    let old = store
                        .record_bytes_at_tip(&address)?
                        .map(RecordBody::new)
                        .transpose()?;
                    tx.put_bytes(address, standing, body.as_bytes())?;
                    staged.push((record, old, body));
                }
            }
            if !staged.is_empty() {
                let at = UnixSeconds::new(entry.time.seconds);
                let feed = crate::firehose::feed_of(state, repo);
                let mut emit = feed.emit(repo, at);
                let committed = tx.commit(
                    &repo.into(),
                    &knot_record::CommitSigner::new(&signer),
                    |prev| knot_record::chain::Emit::rev(&mut *emit, prev),
                    &crate::out::datetime_of(at),
                )?;
                crate::firehose::publish_commit(emit, repo, &committed);
                for (record, old, body) in &staged {
                    social.put(record, old.as_ref(), body);
                    state.index.record_written(repo, record, body);
                }
            }
        }
        progress.replayed = Some(entry.id.into());
        record_progress(&mut job, progress)?;
    }
    let mut replayed = Replayed::default();
    for (address, blob) in tree_records(&chain, tip)? {
        match stays(&address) {
            true => replayed.superseded.push(address),
            false => replayed.records.push((
                address,
                RecordBody::new(chain.read_blob(blob.object_id())?)?,
            )),
        }
    }
    drop(index);
    state.index.refresh_collaborators(repo)?;
    Ok(replayed)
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
    records: &[(RecordAddress, RecordBody)],
) -> Result<(), XrpcError> {
    let mut wanted = BTreeSet::new();
    for (_, body) in records {
        let body: Ipld = serde_ipld_dagcbor::from_slice(body.as_bytes()).map_err(|error| {
            XrpcError::internal(format!("a replayed record body wouldn't decode: {error}"))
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

#[derive(PartialEq)]
enum Staging {
    Liar,
    NotLiar,
    Unknown,
}

async fn is_liar_account<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    slingshot: &knot_atproto::Slingshot,
    foster: &FosterKnot,
    repo: &RepoDid,
) -> Result<bool, XrpcError> {
    let mut url = crate::foster::origin_url(
        slingshot.url(),
        "xrpc/blue.microcosm.identity.resolveMiniDoc",
    )?;
    url.query_pairs_mut()
        .append_pair("identifier", repo.as_str());
    let doc = get_json(state.git_http.as_ref(), url, "slingshot").await?;
    let pds = doc["pds"]
        .as_str()
        .and_then(|pds| Url::parse(pds).ok())
        .ok_or_else(|| XrpcError::bad_gateway("slingshot resolved the repo without a pds"))?;
    Ok(pds == foster.0)
}

async fn stage<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    slingshot: &knot_atproto::Slingshot,
    foster: &FosterKnot,
    repo: RepoDid,
    kv: knot_git::SidecarKv,
) -> Staging {
    match is_liar_account(state, slingshot, foster, &repo).await {
        Ok(true) => match HandoverJob::staged(repo.clone(), foster.clone(), state.now()).write(&kv)
        {
            Ok(()) => Staging::Liar,
            Err(error) => {
                tracing::error!(repo = %repo, %error, "couldn't queue the import");
                Staging::Unknown
            }
        },
        Ok(false) => match mark_settled(&kv) {
            Ok(()) => Staging::NotLiar,
            Err(error) => {
                tracing::error!(repo = %repo, %error, "couldn't mark the repo as needing no import");
                Staging::Unknown
            }
        },
        Err(error) => {
            tracing::warn!(
                repo = %repo,
                %error,
                "slingshot didn't say whether the repo is a liar account, so it's asked again next boot"
            );
            Staging::Unknown
        }
    }
}

async fn stage_all<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    foster: &FosterKnot,
    slingshot: &knot_atproto::Slingshot,
    width: usize,
) {
    use futures::StreamExt as _;
    let hosted = match state.index.hosted_repos() {
        Ok(hosted) => hosted,
        Err(error) => {
            tracing::error!(%error, "no import queued");
            return;
        }
    };
    let unchecked: Vec<_> = hosted
        .into_iter()
        .filter_map(|repo| {
            let Resolved::Ready(Some(_)) = state.index.public_repo(&repo) else {
                return None;
            };
            let kv = repo_kv(state, &repo).ok()?;
            (!crate::has(&kv, RepoKvKey::HandoverJob) && !crate::has(&kv, RepoKvKey::HandoverDone))
                .then_some((repo, kv))
        })
        .collect();
    if unchecked.is_empty() {
        return;
    }
    let total = unchecked.len();
    tracing::info!(
        repos = total,
        "asking slingshot which hosted repos need data import"
    );
    let outcomes: Vec<Staging> = futures::stream::iter(unchecked)
        .map(|(repo, kv)| stage(state, slingshot, foster, repo, kv))
        .buffer_unordered(width)
        .collect()
        .await;
    let count = |wanted| {
        outcomes
            .iter()
            .filter(|&outcome| *outcome == wanted)
            .count()
    };
    tracing::info!(
        repos = total,
        liar = count(Staging::Liar),
        not_liar = count(Staging::NotLiar),
        unknown = count(Staging::Unknown),
        "liar accounts are queued to import from the foster knot"
    );
}

pub async fn run_boot<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    shutdown: CancellationToken,
    auto: Option<(FosterKnot, knot_atproto::Slingshot)>,
    boot_width: usize,
) {
    if let Some((foster, slingshot)) = &auto {
        stage_all(&state, foster, slingshot, boot_width).await;
    }
    let pending = recover(&state);
    if pending.is_empty() {
        return;
    }
    tracing::info!(
        repos = pending.len(),
        "handover jobs that a crash left half-finished will now replay"
    );
    replay(pending, Drain::default(), &state, &shutdown, boot_width).await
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
    shutdown: &CancellationToken,
    boot_width: usize,
) {
    if queue.is_empty() || drain.parked || shutdown.is_cancelled() {
        return;
    }
    let (next, drain) = drain_pass(queue, drain, state, shutdown, boot_width).await;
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
        shutdown,
        boot_width,
    ))
    .await
}

async fn drain_pass<H: HttpTransport, C: Clock>(
    queue: Vec<RepoDid>,
    drain: Drain,
    state: &Arc<XrpcState<H, C>>,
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
                    drain_batch(batch, drain, state, shutdown).await;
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
    shutdown: &CancellationToken,
) -> (Vec<RepoDid>, Drain) {
    let running = batch
        .iter()
        .filter_map(|repo| {
            let lease = state.handover_sessions.acquire(repo)?;
            Some(tokio::spawn(drive(Arc::clone(state), repo.clone(), lease)))
        })
        .collect::<Vec<_>>();
    let folded = batch
        .iter()
        .cloned()
        .zip(futures::future::join_all(running).await)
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
