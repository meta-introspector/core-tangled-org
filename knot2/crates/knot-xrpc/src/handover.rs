use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::{HeaderMap, StatusCode};
use knot_acl::{KnotAcl, ReadGrant, can_admin_knot};
use knot_index::{PublicRepo, Resolved};
use knot_runtime::{Clock, HttpTransport};
use knot_storage::{RepoKv, RepoKvKey, StorageError};
use knot_types::{ActorId, RepoDid, UnixSeconds};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::XrpcState;
use crate::decode;
use crate::error::XrpcError;

pub const TRIGGER_ROUTE: &str = "/xrpc/org.tangled.temp.server.handoverRepo";
pub const ACK_ROUTE: &str = "/xrpc/org.tangled.temp.server.ackHandover";
pub const CANCEL_ROUTE: &str = "/xrpc/org.tangled.temp.server.cancelHandover";

const HANDOVER_OFF: &str = "handover is off while this knot moves to its new record store";
const FOSTER_DOWN_PARK_MIN_ATTEMPTS: usize = 20;
const FOSTER_DOWN_PARK_DENOMINATOR: usize = 2;
const QUARANTINE_AFTER_FAILURES: usize = 3;
const RETRY_ROUNDS: usize = 200;
const RETRY_PAUSE_SECS: u64 = 15;
const FOSTER_DOWN_BACKOFF_SECS: [u64; 3] = [15, 60, 300];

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

    fn write(&self, kv: &dyn RepoKv) -> Result<(), StorageError> {
        crate::write_json_sidecar(kv, RepoKvKey::HandoverJob, self)
    }
}

pub(crate) async fn trigger<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
) -> Result<Response, XrpcError> {
    let (actor, _) = crate::actor_and_viewer(state.authenticate(&headers, &method).await?);
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, &actor).is_allowed() {
        return Err(XrpcError::forbidden(
            "only a knot admin may pull a repo back from its foster knot",
        ));
    }
    Err(XrpcError::unsupported(HANDOVER_OFF))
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
    _state: &Arc<XrpcState<H, C>>,
    _repo: &RepoDid,
) -> Result<Option<crate::foster::RecordCount>, XrpcError> {
    Err(XrpcError::unsupported(HANDOVER_OFF))
}

/// [`repair`] over every hosted repo, logging each outcome.
pub async fn repair_all<H: HttpTransport, C: Clock>(state: Arc<XrpcState<H, C>>) {
    let (mut repaired, mut failed) = (0usize, 0usize);
    let hosted = match state.index.hosted_repos() {
        Ok(hosted) => hosted,
        Err(error) => {
            tracing::error!(%error, "no settled handover repaired");
            return;
        }
    };
    for repo in hosted {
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
    _state: &Arc<XrpcState<H, C>>,
    _public: &PublicRepo,
    _foster: &FosterKnot,
    _identities: &IdentityCache,
) -> Result<crate::foster::RecordCount, XrpcError> {
    Err(XrpcError::unsupported(HANDOVER_OFF))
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

pub async fn run_boot<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    shutdown: CancellationToken,
    auto: Option<FosterKnot>,
    boot_width: usize,
) {
    let identities: IdentityCache = Arc::new(std::sync::Mutex::new(BTreeMap::new()));
    if auto.is_some() {
        tracing::warn!("social.foster_url is set, but {HANDOVER_OFF}");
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
            Some(tokio::spawn(drive(
                Arc::clone(state),
                repo.clone(),
                lease,
                Arc::clone(identities),
            )))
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
