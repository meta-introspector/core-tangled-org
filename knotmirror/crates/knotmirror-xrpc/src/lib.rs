mod blocking;
mod canonical_path;
mod committers;
mod did_ext;
mod diff;
mod error;
mod format_patch;
mod git_transport;
mod history;
mod last_commit;
mod merge;
pub mod metrics;
mod routes;
mod signer;
mod sniff;
#[cfg(test)]
mod test_git;
mod walk_cache;

use std::{path::PathBuf, sync::Arc};

use axum::{
    Router,
    extract::{Request, State},
    middleware::Next,
    response::{IntoResponse as _, Response},
    routing::{get, post},
};
use bobbin_runtime::{Clock, ReqwestHttp};
use jacquard_axum::service_auth::{self, ServiceAuthError};
use jacquard_common::service_auth::ServiceAuthClaims;
use jacquard_identity::JacquardResolver;
use knotmirror_git::layout::Layout;
use tangled_axum::atproto::{AtprotoService, ClaimsPolicy, Verified};
use tokio::sync::Semaphore;

use crate::blocking::BlockingPool;
use crate::committers::Committers;
pub use crate::committers::Deliberi;
use crate::error::XrpcError;
pub use crate::signer::ServiceSigner;

pub(crate) type Directory = JacquardResolver<ReqwestHttp>;

#[derive(Clone)]
pub struct AppState {
    requests: Arc<Semaphore>,
    spools: Arc<Semaphore>,
    pub(crate) blocking: BlockingPool,
    pub(crate) db: knotmirror_db::Db,
    pub(crate) layout: Arc<Layout>,
    pub(crate) http: reqwest::Client,
    pub(crate) service_auth: service_auth::ServiceAuthConfig<Arc<Directory>>,
    pub(crate) knot_policy: KnotPolicy,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) stats: Arc<diff::StatCache>,
    pub(crate) walks: Arc<walk_cache::WalkCache>,
    #[allow(unused)]
    pub(crate) redis: Option<deadpool_redis::Pool>,
    pub(crate) max_blob_bytes: u64,
    pub(crate) max_archive_bytes: u64,
    pub(crate) signer: Option<Arc<ServiceSigner>>,
    pub(crate) committers: Arc<Committers>,
    pub(crate) commit_signing_key: Option<Arc<ssh_key::PrivateKey>>,
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        db: knotmirror_db::Db,
        repo_base: Arc<PathBuf>,
        http: reqwest::Client,
        service_auth: service_auth::ServiceAuthConfig<Arc<Directory>>,
        knot_policy: KnotPolicy,
        clock: Arc<dyn Clock>,
        redis: Option<deadpool_redis::Pool>,
        max_blob_bytes: u64,
        max_archive_bytes: u64,
    ) -> Self {
        let layout = Arc::new(Layout::new((*repo_base).clone()));
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            requests: Arc::new(Semaphore::new(2 * cores)),
            spools: Arc::new(Semaphore::new(8)),
            blocking: BlockingPool::new(cores + cores.div_ceil(2)),
            db,
            layout,
            http,
            service_auth,
            knot_policy,
            clock,
            stats: Arc::default(),
            // reserve half the request slots for reads that don't wait on a walk
            walks: Arc::new(walk_cache::WalkCache::new(cores)),
            redis,
            max_blob_bytes,
            max_archive_bytes,
            signer: None,
            committers: Arc::new(Committers::new(None)),
            commit_signing_key: None,
        }
    }

    pub fn with_commit_signing_key(mut self, key: ssh_key::PrivateKey) -> Self {
        self.commit_signing_key = Some(Arc::new(key));
        self
    }

    pub fn with_signer(mut self, signer: ServiceSigner, deliberi: Option<Deliberi>) -> Self {
        let signer = Arc::new(signer);
        self.committers = Arc::new(Committers::new(
            deliberi.map(|deliberi| (deliberi, signer.clone())),
        ));
        self.signer = Some(signer);
        self
    }
}

impl AtprotoService for AppState {
    type Resolver = Directory;

    fn resolver(&self) -> &Self::Resolver {
        self.service_auth.resolver()
    }

    async fn verify_claims(
        &self,
        claims: &ServiceAuthClaims,
    ) -> Result<Verified<'_>, ServiceAuthError> {
        ClaimsPolicy::from(&self.service_auth)
            .skip_audience()
            .check(claims, self.clock.now_unix_micros())
            .await
    }
}

async fn admit(State(slots): State<Arc<Semaphore>>, request: Request, next: Next) -> Response {
    let Ok(_slot) = slots.try_acquire() else {
        return XrpcError::Busy("requests").into_response();
    };
    next.run(request).await
}

#[rustfmt::skip]
pub fn router(state: AppState) -> Router {
    use routes::*;
    Router::new()
        .route("/xrpc/sh.tangled.git.temp2.getBlame", get(git::get_blame))
        .route("/xrpc/sh.tangled.git.temp2.getCommitStats", get(activity::get_commit_stats))
        .route("/xrpc/sh.tangled.git.temp2.getDiff", get(git::get_diff))
        .route("/xrpc/sh.tangled.git.temp2.getInterdiff", get(git::get_interdiff))
        .route("/xrpc/sh.tangled.git.temp2.mergeCheck", get(git::merge_check))
        .route("/xrpc/sh.tangled.git.mergeCommit", post(git::merge_commit))
        .route("/xrpc/sh.tangled.git.temp.listIndexedLanguages", get(reads::list_indexed_languages))
        .route("/xrpc/sh.tangled.git.temp.listLanguages", get(reads::list_languages))
        .route("/xrpc/sh.tangled.repo.listCobVersions", get(cob::list_cob_versions))
        .route("/xrpc/org.tangled.temp.repo.listRecordOrigins", get(cob::list_record_origins))
        .route("/xrpc/org.tangled.temp.git.deleteBranch", post(git::delete_branch))
        .route("/xrpc/org.tangled.temp.git.formatPatch", get(reads::format_patch))
        .route("/xrpc/org.tangled.temp.git.getArchive", get(reads::get_archive))
        .route("/xrpc/org.tangled.temp.git.getBlob", get(reads::get_blob))
        .route("/xrpc/org.tangled.temp.git.getEntry", get(reads::get_entry))
        .route("/xrpc/org.tangled.temp.git.getMergeBase", get(reads::get_merge_base))
        .route("/xrpc/org.tangled.temp.git.getRef", get(reads::get_ref))
        .route("/xrpc/org.tangled.temp.git.getTree", get(reads::get_tree))
        .route("/xrpc/org.tangled.temp.git.listBranches", get(reads::list_branches))
        .route("/xrpc/org.tangled.temp.git.listCommits", get(git::list_commits))
        .route("/xrpc/org.tangled.temp.git.listCommitsByRef", get(git::list_commits_by_ref))
        .route("/xrpc/org.tangled.temp.git.listTags", get(reads::list_tags))
        .route("/xrpc/org.tangled.temp.git.syncFork", post(git::sync_fork))
        .route_layer(axum::middleware::from_fn_with_state(state.requests.clone(), admit))
        .route("/.well-known/did.json", get(activity::did_document))
        .layer(axum::middleware::from_fn(metrics::metrics_middleware))
        .with_state(state)
}

pub use knotmirror_types::KnotPolicy;
