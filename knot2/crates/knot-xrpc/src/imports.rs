use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::extract::State;
use axum::response::Response;
use http::HeaderMap;
use knot_acl::ReadGrant;
use knot_git::RefRecord;
use knot_index::Resolved;
use knot_pack::UpstreamRefs;
use knot_runtime::{Clock, HttpTransport};
use knot_storage::{RepoKv, RepoKvKey, StorageError};
use knot_types::{ObjectFormat, Oid, RefName, RepoDid, UnixSeconds, Visibility};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

use crate::XrpcState;
use crate::body::{Source, SourceUrl};
use crate::error::XrpcError;
use crate::forks::{
    ForkSource, SourceKind, Upstream, authenticated_upstream, resolve_public_upstream,
};
use crate::git_credentials::GitCredentials;
use crate::query::ValidatedQuery;
use crate::reads::{json, repo_not_found};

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source: Option<SourceUrl>,
    pub(crate) kind: SourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refs: Option<StoredRefs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    private_source: Option<RepoDid>,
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
    pub(crate) fn read(kv: &dyn RepoKv) -> Option<Result<Self, serde_json::Error>> {
        crate::read_json_sidecar(kv, RepoKvKey::ImportJob).map(|result| {
            result.map(|mut job: Self| {
                // a stored sidecar can still hold a token in the source fragment
                if job.kind == SourceKind::Authenticated
                    && let Some(source) = &mut job.source
                {
                    source.clear_fragment();
                }
                job
            })
        })
    }

    fn write(&self, kv: &dyn RepoKv) -> Result<(), StorageError> {
        crate::write_json_sidecar(kv, RepoKvKey::ImportJob, self)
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
    let viewer = state.reader(&headers, &method, &did).await?;
    let grant = crate::reads::require_hosted(&state, did.clone(), &viewer)?;
    let trusted = viewer.account().is_some_and(|caller| {
        state
            .index
            .owner_of(&did)
            .ready_or_default()
            .is_some_and(|owner| owner.is(caller))
            || state.admins.contains(caller)
    });
    let job = state
        .repo_kv(&grant)
        .ok()
        .and_then(|kv| ImportJob::read(&kv))
        .and_then(Result::ok);
    let out = StatusOut {
        status: job.as_ref().map(ImportJob::status),
        reason: job.and_then(|job| {
            job.error
                .map(|reason| match trusted && job.private_source.is_none() {
                    true => reason,
                    false => GENERIC_REASON.to_string(),
                })
        }),
    };
    json(out, state.byte_limits.response)
}

pub struct ImportWake {
    grant: ReadGrant,
    credentials: Option<GitCredentials>,
}

pub struct ImportQueue {
    wake: mpsc::UnboundedSender<ImportWake>,
    processed: AtomicUsize,
}

impl ImportQueue {
    pub fn channel() -> (Arc<Self>, mpsc::UnboundedReceiver<ImportWake>) {
        let (wake, jobs) = mpsc::unbounded_channel();
        (
            Arc::new(Self {
                wake,
                processed: AtomicUsize::new(0),
            }),
            jobs,
        )
    }

    pub(crate) fn wake(&self, grant: ReadGrant, credentials: Option<GitCredentials>) {
        let _ = self.wake.send(ImportWake { grant, credentials });
    }

    // how many wakes the runner has finished processing; tests await this instead of
    // guessing how long a fetch takes
    pub fn processed(&self) -> usize {
        self.processed.load(Ordering::SeqCst)
    }
}

pub(crate) fn stage(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    grant: &ReadGrant,
    source: &ForkSource,
    kind: SourceKind,
    prior_private_source: Option<RepoDid>,
) -> Result<(), crate::XrpcError> {
    let kv = state
        .repo_kv(grant)
        .map_err(|error| crate::XrpcError::internal(error.to_string()))?;
    let job = ImportJob {
        repo: grant.repo().clone(),
        source: Some(source.origin.clone()),
        kind,
        refs: Some(StoredRefs::capture(&source.refs)),
        private_source: prior_private_source.or_else(|| source.private_source().cloned()),
        state: ImportState::Queued,
        queued_at: state.now(),
        finished_at: None,
        error: None,
    };
    job.write(&kv)
        .map_err(|error| crate::XrpcError::internal(format!("writing import job: {error}")))
}

enum ImportReplay {
    Conflict,
    Keep,
    Restage(Option<RepoDid>),
}

fn replay_of(job: ImportJob, source: &Source) -> ImportReplay {
    let same_source = job.source.as_ref().is_some_and(|url| match job.kind {
        SourceKind::Authenticated => url == &source.url,
        _ => url.same_remote(&source.url),
    });
    if (job.kind == SourceKind::Authenticated || source.kind == SourceKind::Authenticated)
        && (job.kind != source.kind || !same_source)
    {
        return ImportReplay::Conflict;
    }
    if job.private_source.is_some() && (source.kind != SourceKind::Fork || !same_source) {
        return ImportReplay::Conflict;
    }
    match job.state {
        ImportState::Failed | ImportState::Partial => ImportReplay::Restage(job.private_source),
        _ if source.kind == SourceKind::Import && job.kind == SourceKind::Import && same_source => {
            ImportReplay::Keep
        }
        _ => ImportReplay::Conflict,
    }
}

pub(crate) async fn replay_import<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    grant: &ReadGrant,
    source: &Source,
    visibility: Visibility,
) -> Result<bool, crate::XrpcError> {
    let repo = grant.repo();
    let kv = state
        .repo_kv(grant)
        .map_err(|error| crate::XrpcError::internal(error.to_string()))?;
    let replay = || {
        if state.index.visibility_of(repo) != Resolved::Ready(Some(visibility)) {
            return ImportReplay::Conflict;
        }
        ImportJob::read(&kv)
            .and_then(Result::ok)
            .map_or(ImportReplay::Conflict, |job| replay_of(job, source))
    };
    let private_source = {
        let _guard = state.cob_locks.repo(repo);
        match replay() {
            ImportReplay::Conflict => return Ok(false),
            ImportReplay::Keep => return Ok(true),
            ImportReplay::Restage(private_source) => private_source,
        }
    };
    let upstream = match &private_source {
        Some(did) => private_upstream(state, did, grant).await?,
        None if source.kind == SourceKind::Authenticated => {
            authenticated_upstream(&source.url, source.credentials.clone())?
        }
        None => resolve_public_upstream(state, &source.url)?,
    };
    let upstream = ForkSource::discover(state, &source.url, upstream)
        .await
        .map_err(|error| {
            if private_source.is_some() {
                repo_not_found()
            } else {
                error
            }
        })?;
    {
        let _guard = state.cob_locks.repo(repo);
        match replay() {
            ImportReplay::Restage(current) if current == private_source => {
                stage(state, grant, &upstream, source.kind, current)?;
            }
            ImportReplay::Keep => return Ok(true),
            _ => return Ok(false),
        }
    }
    state
        .imports
        .wake(grant.clone(), upstream.upstream.into_credentials());
    Ok(true)
}

async fn populate_from<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    grant: &ReadGrant,
    upstream: &ForkSource,
    kind: SourceKind,
    still_allowed: crate::repos::StillAllowed,
) -> Result<Vec<knot_lfs::LfsOid>, crate::XrpcError> {
    let repos = state.repos.clone();
    let placed = grant.clone();
    let wanted = upstream.refs.object_format;
    let held = crate::run_blocking(move || {
        repos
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
    crate::repos::populate(state, grant, upstream, kind, still_allowed).await
}

// the private copy is checked again at attach because the destination or
// the source's roster can change during the fetch
fn attach_allowed(
    index: &knot_index::Index,
    destination: &ReadGrant,
    private_source: Option<&RepoDid>,
) -> Result<(), XrpcError> {
    let private =
        index.visibility_of(destination.repo()) == Resolved::Ready(Some(Visibility::Private));
    let readable = private_source.is_none_or(|source| {
        index.ensure_collaborators(source).is_ok()
            && knot_acl::fork_import_grant(index, source.clone(), destination)
                .ready_or_default()
                .is_some()
    });
    match private && readable {
        true => Ok(()),
        false => Err(XrpcError::conflict(
            "the repository or its source changed while it was being imported",
        )),
    }
}

// the job keeps its previous on-disk state when this write fails, so the log line is the
// only trace of the divergence
fn persist(job: &ImportJob, kv: &dyn RepoKv) {
    if let Err(error) = job.write(kv) {
        tracing::error!(
            repo = %job.repo,
            %error,
            "couldn't record the import state; the sidecar keeps its previous on-disk state"
        );
    }
}

fn fail(kv: &dyn RepoKv, job: &mut ImportJob, reason: String, now: UnixSeconds) {
    job.state = ImportState::Failed;
    job.error = Some(reason);
    job.finished_at = Some(now);
    persist(job, kv);
}

pub(crate) fn hosted(state: &XrpcState<impl HttpTransport, impl Clock>, repo: &RepoDid) -> bool {
    matches!(state.index.owner_of(repo), Resolved::Ready(Some(_)))
}

async fn private_upstream<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    source: &RepoDid,
    destination: &ReadGrant,
) -> Result<Upstream, XrpcError> {
    let state = Arc::clone(state);
    let source = source.clone();
    let destination = destination.clone();
    crate::run_blocking(move || {
        let _guard = state.cob_locks.repo(&source);
        if hosted(&state, &source)
            && knot_acl::read_grant(&state.index, source.clone(), &knot_acl::Viewer::anonymous())
                .ready_or_default()
                .is_none()
        {
            state.index.ensure_collaborators(&source)?;
        }
        Ok(knot_acl::fork_import_grant(&state.index, source, &destination).ready_or_default())
    })
    .await
    .map_err(|_| repo_not_found())?
    .map(|(read, visibility)| Upstream::Local(read, visibility))
    .ok_or_else(repo_not_found)
}

#[cfg(test)]
pub(crate) async fn run_one<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    grant: &ReadGrant,
) {
    run_job(
        state,
        ImportWake {
            grant: grant.clone(),
            credentials: None,
        },
    )
    .await;
}

pub(crate) async fn run_job<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    ImportWake { grant, credentials }: ImportWake,
) {
    let grant = &grant;
    let repo = grant.repo();
    let Ok(kv) = state.repo_kv(grant) else {
        return;
    };
    let mut job = {
        let _guard = state.cob_locks.repo(repo);
        if !hosted(state, repo) {
            return;
        }
        let mut job = match ImportJob::read(&kv) {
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
        if let Err(error) = job.write(&kv) {
            tracing::error!(
                repo = %job.repo,
                %error,
                "couldn't stage the import fetch; the wake is spent and the job stays queued until the next restart"
            );
            return;
        }
        job
    };
    let authenticated = job.kind == SourceKind::Authenticated;
    let private_copy = job.private_source.is_some() || authenticated;
    let outcome = async {
        let origin = job
            .source
            .as_ref()
            .ok_or_else(|| XrpcError::internal("queued import has no source"))?;
        let upstream = match &job.private_source {
            Some(source) => private_upstream(state, source, grant).await?,
            None if authenticated => authenticated_upstream(origin, credentials)?,
            None => resolve_public_upstream(state, origin)?,
        };
        let source = match job.refs.take() {
            Some(refs) => ForkSource {
                origin: origin.clone(),
                upstream,
                refs: refs.into(),
            },
            None => ForkSource::discover(state, origin, upstream).await?,
        };
        let kind = if private_copy {
            SourceKind::Import
        } else {
            job.kind
        };
        let still_allowed: crate::repos::StillAllowed = {
            let index = Arc::clone(&state.index);
            let destination = grant.clone();
            let private_source = job.private_source.clone();
            Arc::new(move || match private_copy {
                true => attach_allowed(&index, &destination, private_source.as_ref()),
                false => Ok(()),
            })
        };
        populate_from(state, grant, &source, kind, still_allowed).await
    }
    .await;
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
                if private_copy {
                    job.source = None;
                    job.private_source = None;
                }
            } else {
                job.state = ImportState::Partial;
                job.error = Some(format!("{} lfs objects are still missing", missing.len()));
            }
            persist(&job, &kv);
            true
        }
        Err(error) => {
            let error = if job.private_source.is_some() {
                repo_not_found()
            } else {
                error
            };
            fail(&kv, &mut job, error.to_string(), now);
            false
        }
    };
    drop(_guard);
    if landed {
        // the arrived refs go onto the record surface the way a push would
        let state = Arc::clone(state);
        let grant = grant.clone();
        let _ = crate::run_blocking(move || {
            let git = state.repos.open(&grant)?;
            crate::refrecords::sync_refs(&state, &git, grant.repo(), &[]);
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
    for repo_path in child_dirs(state.repos.scratch_dir())
        .into_iter()
        .flat_map(|method| child_dirs(&method))
        .flat_map(|shard| child_dirs(&shard))
    {
        let kv = knot_git::SidecarKv::new(&repo_path);
        let mut job = match ImportJob::read(&kv) {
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
            // an authenticated import can't resume after a restart, the token is never stored
            ImportState::Queued | ImportState::Fetching
                if job.kind == SourceKind::Authenticated =>
            {
                fail(
                    &kv,
                    &mut job,
                    "the knot restarted; retry the import with fresh credentials".to_string(),
                    now,
                )
            }
            ImportState::Queued => queued.push(job.repo.clone()),
            ImportState::Fetching => fail(
                &kv,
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
        .for_each(|repo| state.imports.wake(ReadGrant::internal(repo), None));
}

const MAX_CONCURRENT_IMPORTS: usize = 4;

pub async fn run<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    mut wake: mpsc::UnboundedReceiver<ImportWake>,
    mut shutdown: watch::Receiver<bool>,
) {
    recover(&state);
    let mut workers = JoinSet::new();
    loop {
        tokio::select! {
            job = wake.recv(), if workers.len() < MAX_CONCURRENT_IMPORTS => match job {
                Some(job) => {
                    let state = Arc::clone(&state);
                    let queue = Arc::clone(&state.imports);
                    workers.spawn(async move {
                        run_job(&state, job).await;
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
