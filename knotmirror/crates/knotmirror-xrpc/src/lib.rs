mod archive;
mod committers;
mod did_ext;
mod diff;
mod error;
mod format_patch;
mod gate;
mod git_transport;
mod last_commit;
mod merge;
pub mod metrics;
mod routes;
mod sniff;
#[cfg(test)]
mod test_db;

use std::{path::PathBuf, sync::Arc};

use axum::{
    Router,
    routing::{get, post},
};
use bobbin_runtime::{Clock, ReqwestHttp};
use jacquard_axum::service_auth::{self, ServiceAuthError};
use jacquard_common::service_auth::ServiceAuthClaims;
use jacquard_identity::JacquardResolver;
use knotmirror_git::layout::{Layout, PrivateLayout};
use tangled_axum::atproto::{AtprotoService, ClaimsPolicy, Verified};
use tokio::sync::mpsc;

use crate::committers::Committers;
pub use crate::committers::Deliberi;
use crate::routes::proxy::Proxy;
use knotmirror_types::PrivateNotice;
pub use knotmirror_types::ServiceSigner;

pub(crate) type Directory = JacquardResolver<ReqwestHttp>;

#[derive(Clone)]
pub struct AppState {
    pub(crate) db: knotmirror_db::Db,
    pub(crate) layout: Arc<Layout>,
    pub(crate) private: gate::PrivateRepos,
    pub(crate) http: reqwest::Client,
    pub(crate) service_auth: service_auth::ServiceAuthConfig<Arc<Directory>>,
    pub(crate) knot_policy: KnotPolicy,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) stats: Arc<diff::StatCache>,
    #[allow(unused)]
    pub(crate) redis: Option<deadpool_redis::Pool>,
    pub(crate) max_blob_bytes: u64,
    pub(crate) max_archive_bytes: u64,
    pub(crate) signer: Option<Arc<ServiceSigner>>,
    pub(crate) committers: Arc<Committers>,
    pub(crate) proxy: Option<Arc<Proxy>>,
    pub(crate) private_notices: Option<mpsc::Sender<PrivateNotice>>,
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
        Self {
            db,
            layout,
            private: gate::PrivateRepos::default(),
            http,
            service_auth,
            knot_policy,
            clock,
            stats: Arc::default(),
            redis,
            max_blob_bytes,
            max_archive_bytes,
            signer: None,
            committers: Arc::new(Committers::new(None)),
            proxy: None,
            private_notices: None,
        }
    }

    pub fn with_private(mut self, private: PrivateLayout) -> Self {
        self.private = gate::PrivateRepos::new(private);
        self
    }

    pub fn with_signer(self, signer: ServiceSigner, deliberi: Option<Deliberi>) -> Self {
        self.with_shared_signer(Arc::new(signer), deliberi)
    }

    pub fn with_shared_signer(
        mut self,
        signer: Arc<ServiceSigner>,
        deliberi: Option<Deliberi>,
    ) -> Self {
        self.committers = Arc::new(Committers::new(
            deliberi.map(|deliberi| (deliberi, signer.clone())),
        ));
        self.signer = Some(signer);
        self
    }

    pub fn with_private_notices(mut self, notices: mpsc::Sender<PrivateNotice>) -> Self {
        self.private_notices = Some(notices);
        self
    }

    /// `ops` skips the private address guard knots get, because services usually sit on internal
    /// addresses
    pub fn with_proxy(
        mut self,
        services: Vec<knotmirror_types::ProxiedService>,
        endpoint: Option<reqwest::Url>,
        ops: reqwest::Client,
    ) -> Result<Self, String> {
        let signer = self
            .signer
            .clone()
            .ok_or("proxying private repos needs a service private key")?;
        let did =
            jacquard_common::types::did::Did::new_owned(self.service_auth.service_did().as_str())
                .map_err(|e| e.to_string())?;
        let auth = service_auth::ServiceAuthConfig::new(did, self.service_auth.resolver().clone());
        self.proxy = Some(Arc::new(Proxy::new(
            services,
            endpoint,
            auth,
            signer,
            self.http.clone(),
            ops,
            self.knot_policy,
            self.clock.clone(),
        )?));
        Ok(self)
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
    ) -> Result<Verified, ServiceAuthError> {
        ClaimsPolicy::from(&self.service_auth)
            .skip_audience()
            .check(claims, self.clock.now_unix_micros())
            .await
    }
}

#[rustfmt::skip]
pub fn router(state: AppState) -> Router {
    use routes::*;
    let router = Router::new()
        .route("/.well-known/did.json", get(activity::did_document))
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
        .route("/xrpc/org.tangled.temp.git.syncFork", post(git::sync_fork));
    let router = match state.proxy {
        Some(_) => proxy::routes(router),
        None => router,
    };
    router
        .layer(axum::middleware::from_fn(gate::no_store_private))
        .layer(axum::middleware::from_fn(metrics::metrics_middleware))
        .with_state(state)
}

pub use knotmirror_types::KnotPolicy;
