use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::extract::State;
use axum::response::Response;
use http::HeaderMap;
use knot_git::RefRecord;
use knot_index::Resolved;
use knot_pack::UpstreamRefs;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{ObjectFormat, Oid, RefName, RepoDid, UnixSeconds};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

use crate::XrpcState;
use crate::body::SourceUrl;
use crate::error::XrpcError;
use crate::forks::{ForkSource, SourceKind};
use crate::query::ValidatedQuery;
use crate::reads::{json, repo_not_found, warming};

pub(crate) const SIDECAR: &str = "tangled.import.json";
pub(crate) const STATUS_ROUTE: &str = "/xrpc/org.tangled.repo.getImportStatus";

// the real error quotes upstream urls and knot internals, so only owners and admins get it
pub(crate) const GENERIC_REASON: &str =
    "the import from the source didn't finish; the repo owner can see details";

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ImportState {
    Queued,
    Fetching,
    Present,
    Partial,
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct StoredRef {
    name: RefName,
    target: Oid,
}

// the sidecar stores the capability token ("sha1" or "sha256"), not the knot-types kind
mod format_serde {
    use knot_types::ObjectFormat;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(crate) fn serialize<S: Serializer>(
        format: &ObjectFormat,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(format.capability())
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<ObjectFormat, D::Error> {
        let token = String::deserialize(deserializer)?;
        ObjectFormat::from_capability(&token)
            .ok_or_else(|| serde::de::Error::custom(format!("unsupported object format {token}")))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct StoredRefs {
    #[serde(with = "format_serde")]
    object_format: ObjectFormat,
    head_symref: Option<RefName>,
    head_target: Option<Oid>,
    refs: Vec<StoredRef>,
}

impl StoredRefs {
    fn capture(refs: &UpstreamRefs) -> Self {
        Self {
            object_format: refs.object_format,
            head_symref: refs.head_symref.clone(),
            head_target: refs.head_target,
            refs: refs
                .refs
                .iter()
                .map(|record| StoredRef {
                    name: record.name.clone(),
                    target: record.target,
                })
                .collect(),
        }
    }
}

impl From<StoredRefs> for UpstreamRefs {
    fn from(stored: StoredRefs) -> Self {
        Self {
            object_format: stored.object_format,
            head_symref: stored.head_symref,
            head_target: stored.head_target,
            refs: stored
                .refs
                .into_iter()
                .map(|record| RefRecord {
                    name: record.name,
                    target: record.target,
                })
                .collect(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct ImportJob {
    pub(crate) repo: RepoDid,
    pub(crate) source: SourceUrl,
    pub(crate) kind: SourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refs: Option<StoredRefs>,
    pub(crate) state: ImportState,
    pub(crate) queued_at: UnixSeconds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) finished_at: Option<UnixSeconds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<String>,
}

impl ImportJob {
    // the sidecar is written only by this module, so a sidecar that doesn't decode was
    // truncated or edited outside; callers log it instead of treating the job as absent
    pub(crate) fn read(repo_path: &Path) -> Option<Result<Self, serde_json::Error>> {
        std::fs::read(repo_path.join(SIDECAR))
            .ok()
            .map(|bytes| serde_json::from_slice(&bytes))
    }

    fn write(&self, repo_path: &Path) -> std::io::Result<()> {
        let staged = repo_path.join(format!("{SIDECAR}.tmp"));
        std::fs::write(&staged, serde_json::to_vec(self)?)?;
        std::fs::rename(&staged, repo_path.join(SIDECAR))
    }

    fn status(&self) -> &'static str {
        match self.state {
            ImportState::Queued | ImportState::Fetching => "fetching",
            ImportState::Present => "present",
            ImportState::Partial => "partial",
            ImportState::Failed => "failed",
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct StatusParams {
    pub(crate) repo: RepoDid,
}

#[derive(Serialize)]
struct StatusOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

pub(crate) async fn import_status<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    ValidatedQuery(params): ValidatedQuery<StatusParams>,
) -> Result<Response, XrpcError> {
    let did = params.repo;
    let owner = match state.index.owner_of(&did) {
        Resolved::Ready(Some(owner)) => owner,
        Resolved::Ready(None) => return Err(repo_not_found()),
        Resolved::Warming => return Err(warming()),
    };
    let caller = state
        .authenticate_optional_for_repo(&headers, &method, &did)
        .await?;
    let trusted = caller
        .as_ref()
        .is_some_and(|caller| caller.as_str() == owner.as_str() || state.admins.contains(caller));
    let job = state
        .layout
        .repo_path(&did)
        .ok()
        .and_then(|path| ImportJob::read(&path))
        .and_then(Result::ok);
    let out = StatusOut {
        status: job.as_ref().map(ImportJob::status),
        reason: job.and_then(|job| job.error).map(|reason| match trusted {
            true => reason,
            false => GENERIC_REASON.to_string(),
        }),
    };
    json(out, state.byte_limits.response.get())
}
pub struct ImportQueue {
    wake: mpsc::UnboundedSender<RepoDid>,
    processed: AtomicUsize,
}

impl ImportQueue {
    pub fn channel() -> (Arc<Self>, mpsc::UnboundedReceiver<RepoDid>) {
        let (wake, jobs) = mpsc::unbounded_channel();
        (
            Arc::new(Self {
                wake,
                processed: AtomicUsize::new(0),
            }),
            jobs,
        )
    }

    pub(crate) fn wake(&self, repo: RepoDid) {
        let _ = self.wake.send(repo);
    }

    // how many wakes the runner has finished processing; tests await this instead of
    // guessing how long a fetch takes
    pub fn processed(&self) -> usize {
        self.processed.load(Ordering::SeqCst)
    }
}

pub(crate) fn stage(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    repo: &RepoDid,
    source: &SourceUrl,
    kind: SourceKind,
    refs: &UpstreamRefs,
) -> Result<(), crate::XrpcError> {
    let repo_path = state
        .layout
        .repo_path(repo)
        .map_err(|error| crate::XrpcError::internal(error.to_string()))?;
    let job = ImportJob {
        repo: repo.clone(),
        source: source.clone(),
        kind,
        refs: Some(StoredRefs::capture(refs)),
        state: ImportState::Queued,
        queued_at: state.now(),
        finished_at: None,
        error: None,
    };
    job.write(&repo_path)
        .map_err(|error| crate::XrpcError::internal(format!("writing import job: {error}")))
}

// a partial repo is missing objects, so re-staging the fetch retries it instead of erroring
fn retryable(state: ImportState) -> bool {
    matches!(state, ImportState::Failed | ImportState::Partial)
}

pub(crate) async fn retry_failed<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
    source: &SourceUrl,
    kind: SourceKind,
) -> Result<bool, crate::XrpcError> {
    let repo_path = state
        .layout
        .repo_path(repo)
        .map_err(|error| crate::XrpcError::internal(error.to_string()))?;
    {
        let _guard = state.cob_locks.repo(repo);
        if !ImportJob::read(&repo_path).is_some_and(|job| job.is_ok_and(|job| retryable(job.state)))
        {
            return Ok(false);
        }
    }
    let upstream = ForkSource::resolve(state, source).await?;
    {
        let _guard = state.cob_locks.repo(repo);
        if !ImportJob::read(&repo_path).is_some_and(|job| job.is_ok_and(|job| retryable(job.state)))
        {
            return Ok(false);
        }
        stage(state, repo, source, kind, &upstream.refs)?;
    }
    state.imports.wake(repo.clone());
    Ok(true)
}

async fn populate_from<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
    upstream: &ForkSource,
    kind: SourceKind,
) -> Result<Vec<knot_lfs::LfsOid>, crate::XrpcError> {
    let layout = state.layout.clone();
    let placed = repo.clone();
    let wanted = upstream.refs.object_format;
    let held = crate::run_blocking(move || {
        layout
            .open(&placed)
            .map(|repo| repo.object_format())
            .map_err(|error| crate::XrpcError::internal(error.to_string()))
    })
    .await?;
    if held != wanted {
        return Err(crate::XrpcError::invalid_request(
            "the source changed its object format after this repository was created",
        ));
    }
    crate::repos::populate(state, repo, upstream, kind).await
}

// the job keeps its previous on-disk state when this write fails, so the log line is the
// only trace of the divergence
fn persist(job: &ImportJob, repo_path: &Path) {
    if let Err(error) = job.write(repo_path) {
        tracing::error!(
            repo = %job.repo,
            %error,
            "couldn't record the import state; the sidecar keeps its previous on-disk state"
        );
    }
}

fn fail(repo_path: &Path, job: &mut ImportJob, reason: String, now: UnixSeconds) {
    job.state = ImportState::Failed;
    job.error = Some(reason);
    job.finished_at = Some(now);
    persist(job, repo_path);
}

pub(crate) fn hosted(state: &XrpcState<impl HttpTransport, impl Clock>, repo: &RepoDid) -> bool {
    matches!(state.index.owner_of(repo), Resolved::Ready(Some(_)))
}

pub(crate) async fn run_one<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) {
    let Ok(repo_path) = state.layout.repo_path(repo) else {
        return;
    };
    let mut job = {
        let _guard = state.cob_locks.repo(repo);
        if !hosted(state, repo) {
            return;
        }
        let mut job = match ImportJob::read(&repo_path) {
            Some(Ok(job)) => job,
            Some(Err(error)) => {
                tracing::error!(
                    repo = %repo,
                    %error,
                    "couldn't decode the import sidecar; the job keeps its previous state"
                );
                return;
            }
            None => return,
        };
        if job.state != ImportState::Queued {
            return;
        }
        job.state = ImportState::Fetching;
        job.error = None;
        if let Err(error) = job.write(&repo_path) {
            tracing::error!(
                repo = %job.repo,
                %error,
                "couldn't stage the import fetch; the wake is spent and the job stays queued until the next restart"
            );
            return;
        }
        job
    };
    let source = job.source.clone();
    let upstream = match job.refs.take() {
        Some(refs) => crate::forks::resolve_upstream(state, &source).map(|upstream| ForkSource {
            origin: source.clone(),
            upstream,
            refs: refs.into(),
        }),
        None => ForkSource::resolve(state, &source).await,
    };
    let outcome = match upstream {
        Ok(upstream) => populate_from(state, repo, &upstream, job.kind).await,
        Err(error) => Err(error),
    };
    let _guard = state.cob_locks.repo(repo);
    if !hosted(state, repo) {
        return;
    }
    let now = state.now();
    let landed = match outcome {
        Ok(missing) => {
            job.finished_at = Some(now);
            if missing.is_empty() {
                job.state = ImportState::Present;
                job.error = None;
            } else {
                job.state = ImportState::Partial;
                job.error = Some(match state.lfs {
                    Some(_) => format!("{} lfs objects are still missing", missing.len()),
                    None => format!(
                        "this knot doesn't store lfs objects; {} lfs objects weren't imported",
                        missing.len()
                    ),
                });
            }
            persist(&job, &repo_path);
            true
        }
        Err(error) => {
            fail(&repo_path, &mut job, error.to_string(), now);
            false
        }
    };
    drop(_guard);
    if landed {
        // the arrived refs go onto the record surface the way a push would
        let state = Arc::clone(state);
        let placed = repo.clone();
        let _ = crate::run_blocking(move || {
            let git = state.layout.open(&placed)?;
            crate::refrecords::sync_refs(&state, &git, &placed, &[]);
            Ok(())
        })
        .await;
    }
}

pub(crate) fn child_dirs(path: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

pub(crate) fn recover_jobs(state: &XrpcState<impl HttpTransport, impl Clock>) -> Vec<RepoDid> {
    let now = state.now();
    let mut queued = Vec::new();
    for repo_path in child_dirs(state.layout.scratch_dir())
        .into_iter()
        .flat_map(|method| child_dirs(&method))
        .flat_map(|shard| child_dirs(&shard))
    {
        let mut job = match ImportJob::read(&repo_path) {
            Some(Ok(job)) => job,
            Some(Err(error)) => {
                tracing::error!(
                    path = %repo_path.display(),
                    %error,
                    "couldn't decode the import sidecar; leaving it alone"
                );
                continue;
            }
            None => continue,
        };
        match job.state {
            ImportState::Queued => queued.push(job.repo.clone()),
            ImportState::Fetching => fail(
                &repo_path,
                &mut job,
                "the knot restarted while this repository was being fetched".to_string(),
                now,
            ),
            ImportState::Present | ImportState::Partial | ImportState::Failed => {}
        }
    }
    queued
}

pub(crate) fn recover(state: &XrpcState<impl HttpTransport, impl Clock>) {
    recover_jobs(state)
        .into_iter()
        .for_each(|repo| state.imports.wake(repo));
}

const MAX_CONCURRENT_IMPORTS: usize = 4;

pub async fn run<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    mut wake: mpsc::UnboundedReceiver<RepoDid>,
    mut shutdown: watch::Receiver<bool>,
) {
    recover(&state);
    let mut workers = JoinSet::new();
    loop {
        tokio::select! {
            repo = wake.recv(), if workers.len() < MAX_CONCURRENT_IMPORTS => match repo {
                Some(repo) => {
                    let state = Arc::clone(&state);
                    let queue = Arc::clone(&state.imports);
                    workers.spawn(async move {
                        run_one(&state, &repo).await;
                        queue.processed.fetch_add(1, Ordering::SeqCst);
                    });
                }
                None => {
                    workers.shutdown().await;
                    return;
                }
            },
            _ = workers.join_next(), if !workers.is_empty() => {}
            _ = shutdown.changed() => {
                workers.abort_all();
                return;
            },
        }
    }
}
