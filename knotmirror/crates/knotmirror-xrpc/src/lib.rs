mod blocking;
mod canonical_path;
mod committers;
mod did_ext;
mod diff;
mod error;
mod format_patch;
mod gate;
mod git_transport;
mod history;
mod issuer_keys;
mod last_commit;
mod merge;
pub mod metrics;
mod routes;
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
    routing::{MethodRouter, get, post},
};
use bobbin_runtime::{Clock, ReqwestHttp};
use jacquard_axum::service_auth;
use jacquard_common::types::string::{Did, DidService};
use jacquard_identity::JacquardResolver;
use knotmirror_git::layout::{Layout, PrivateLayout};
use service_jwt::{Malformed, Token};
use tangled_axum::atproto::{AtprotoService, AuthError, ClaimsPolicy, Method, Verified};
use tokio::sync::{Semaphore, mpsc};

use crate::blocking::BlockingPool;
use crate::committers::Committers;
pub use crate::committers::Deliberi;
use crate::error::XrpcError;
use crate::routes::proxy::Proxy;
pub use knotmirror_types::ServiceSigner;
use knotmirror_types::{HostHints, NotifyClient, PrivateNotice};

pub(crate) type Directory = JacquardResolver<ReqwestHttp>;

#[derive(Clone)]
pub struct AppState {
    requests: Arc<Semaphore>,
    spools: Arc<Semaphore>,
    pub(crate) blocking: BlockingPool,
    pub(crate) db: knotmirror_db::Db,
    pub(crate) layout: Arc<Layout>,
    pub(crate) private: gate::PrivateRepos,
    pub(crate) issuer_keys: Arc<issuer_keys::IssuerKeys>,
    pub(crate) http: reqwest::Client,
    pub(crate) service_auth: service_auth::ServiceAuthConfig<Arc<Directory>>,
    pub(crate) knot_policy: KnotPolicy,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) stats: Arc<diff::StatCache>,
    pub(crate) walks: Arc<walk_cache::Walks>,
    #[allow(unused)]
    pub(crate) redis: Option<deadpool_redis::Pool>,
    pub(crate) max_blob_bytes: u64,
    pub(crate) max_archive_bytes: u64,
    pub(crate) signer: Option<Arc<ServiceSigner>>,
    pub(crate) committers: Arc<Committers>,
    pub(crate) commit_signing_key: Option<Arc<ssh_key::PrivateKey>>,
    pub(crate) proxy: Option<Arc<Proxy>>,
    pub(crate) private_notices: Option<mpsc::Sender<PrivateNotice>>,
    pub(crate) host_hints: Arc<HostHints>,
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
        let (requests, blocking, walks) = Slots::default().pools();
        Self {
            requests,
            spools: Arc::new(Semaphore::new(8)),
            blocking,
            db,
            layout,
            private: gate::PrivateRepos::default(),
            issuer_keys: Arc::default(),
            http,
            service_auth,
            knot_policy,
            clock,
            stats: Arc::default(),
            walks,
            redis,
            max_blob_bytes,
            max_archive_bytes,
            signer: None,
            committers: Arc::new(Committers::new(None)),
            commit_signing_key: None,
            proxy: None,
            private_notices: None,
            host_hints: Arc::default(),
        }
    }

    pub fn with_layout(mut self, layout: Layout) -> Self {
        self.layout = Arc::new(layout);
        self
    }

    pub fn with_slots(mut self, slots: Slots) -> Self {
        (self.requests, self.blocking, self.walks) = slots.pools();
        self
    }

    pub fn with_commit_signing_key(mut self, key: ssh_key::PrivateKey) -> Self {
        self.commit_signing_key = Some(Arc::new(key));
        self
    }

    pub fn with_private(mut self, private: PrivateLayout) -> Self {
        self.private = gate::PrivateRepos::new(private);
        self
    }

    pub fn with_signer(mut self, signer: Arc<ServiceSigner>, deliberi: Option<Deliberi>) -> Self {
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

    pub fn with_host_hints(mut self, host_hints: Arc<HostHints>) -> Self {
        self.host_hints = host_hints;
        self
    }

    pub fn with_proxy(
        mut self,
        services: Vec<knotmirror_types::ProxiedService>,
        endpoint: Option<reqwest::Url>,
        notify: Option<Arc<NotifyClient>>,
    ) -> Result<Self, String> {
        let signer = self
            .signer
            .clone()
            .ok_or("proxying private repos needs a service private key")?;
        let did =
            Did::new_owned(self.service_auth.service_did().as_str()).map_err(|e| e.to_string())?;
        let auth = service_auth::ServiceAuthConfig::new(did, self.service_auth.resolver().clone());
        self.proxy = Some(Arc::new(Proxy::new(
            services,
            endpoint,
            auth,
            signer,
            self.http.clone(),
            notify,
            self.knot_policy,
            self.clock.clone(),
        )?));
        Ok(self)
    }
}

/// work per core before the mirror answers 429. more lets bigger bursts through, but runs
/// more git at once and holds more memory
#[derive(Clone, Copy, Debug)]
pub struct Slots {
    pub requests_per_core: f64,
    /// git workers, half of them for long reads
    pub git_workers_per_core: f64,
}

impl Default for Slots {
    fn default() -> Self {
        Self {
            requests_per_core: 2.0,
            git_workers_per_core: 1.5,
        }
    }
}

impl Slots {
    fn sizes(self, cores: usize) -> (usize, usize) {
        let per_core = |ratio: f64| ((cores as f64 * ratio).ceil() as usize).max(1);
        (
            per_core(self.requests_per_core),
            per_core(self.git_workers_per_core),
        )
    }

    fn pools(self) -> (Arc<Semaphore>, BlockingPool, Arc<walk_cache::Walks>) {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let (requests, workers) = self.sizes(cores);
        (
            Arc::new(Semaphore::new(requests)),
            BlockingPool::new(workers),
            // reserve half the request slots for reads that don't wait on a walk
            Arc::new(walk_cache::Walks::new((requests / 2).max(1))),
        )
    }
}

impl AtprotoService for AppState {
    type Resolver = Directory;

    fn resolver(&self) -> &Self::Resolver {
        self.service_auth.resolver()
    }

    async fn verify_claims(
        &self,
        token: &Token,
        route: Option<&str>,
    ) -> Result<Verified<'_>, AuthError> {
        let route = route.ok_or(AuthError::InvalidHeader)?;
        let policy = ClaimsPolicy::from(&self.service_auth);
        let (policy, method) = match route {
            "org.tangled.temp.git.mergeCommit"
            | "org.tangled.temp.git.deleteBranch"
            | "org.tangled.temp.git.syncFork" => {
                DidService::new(token.unverified().aud.as_str())
                    .map_err(|_| Malformed::Claim("aud"))?;
                (policy.skip_audience(), routes::git::PUSH_NSID)
            }
            _ => (policy, route),
        };
        policy
            .check(token, Method::Is(method), self.clock.now_unix_micros())
            .await
    }

    async fn verify_signature(&self, token: &Token, iss: &Did) -> Result<(), AuthError> {
        self.issuer_keys
            .verify(self.resolver(), self.clock.as_ref(), token, iss)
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
fn xrpc_routes() -> Vec<(&'static str, MethodRouter<AppState>)> {
    use routes::*;
    vec![
        ("sh.tangled.git.temp2.getBlame", get(git::get_blame)),
        ("sh.tangled.git.temp2.getCommitStats", get(activity::get_commit_stats)),
        ("sh.tangled.git.temp2.getDiff", get(git::get_diff)),
        ("sh.tangled.git.temp2.getInterdiff", get(git::get_interdiff)),
        ("sh.tangled.git.temp2.mergeCheck", get(git::merge_check)),
        ("sh.tangled.git.temp.listIndexedLanguages", get(reads::list_indexed_languages)),
        ("sh.tangled.git.temp.listLanguages", get(reads::list_languages)),
        ("sh.tangled.repo.listCobVersions", get(cob::list_cob_versions)),
        ("org.tangled.temp.repo.listRecordOrigins", get(cob::list_record_origins)),
        ("org.tangled.temp.git.deleteBranch", post(git::delete_branch)),
        ("org.tangled.temp.git.mergeCommit", post(git::merge_commit)),
        ("org.tangled.temp.git.formatPatch", get(reads::format_patch)),
        ("org.tangled.temp.git.getArchive", get(reads::get_archive)),
        ("org.tangled.temp.git.getBlob", get(reads::get_blob)),
        ("org.tangled.temp.git.getEntry", get(reads::get_entry)),
        ("org.tangled.temp.git.getMergeBase", get(reads::get_merge_base)),
        ("org.tangled.temp.git.getRef", get(reads::get_ref)),
        ("org.tangled.temp.git.getTree", get(reads::get_tree)),
        ("org.tangled.temp.git.listBranches", get(reads::list_branches)),
        ("org.tangled.temp.git.listCommits", get(git::list_commits)),
        ("org.tangled.temp.git.listCommitsByRef", get(git::list_commits_by_ref)),
        ("org.tangled.temp.git.listTags", get(reads::list_tags)),
        ("org.tangled.temp.git.syncFork", post(git::sync_fork)),
    ]
}

pub fn router(state: AppState) -> Router {
    let router = xrpc_routes()
        .into_iter()
        .fold(Router::new(), |router, (nsid, handler)| {
            router.route(&format!("/xrpc/{nsid}"), handler)
        });
    let router = match state.proxy {
        Some(_) => routes::proxy::routes(router),
        None => router,
    };
    router
        .route_layer(axum::middleware::from_fn_with_state(
            state.requests.clone(),
            admit,
        ))
        .route("/.well-known/did.json", get(routes::activity::did_document))
        .layer(axum::middleware::from_fn(gate::no_store_private))
        .layer(axum::middleware::from_fn(metrics::metrics_middleware))
        .with_state(state)
}

pub use knotmirror_types::KnotPolicy;

#[cfg(test)]
mod tests {
    use super::Slots;

    #[test]
    fn the_default_slots_are_the_old_pool_sizes() {
        for cores in [1_usize, 2, 3, 16, 32] {
            let old = (2 * cores, cores + cores.div_ceil(2));
            assert_eq!(Slots::default().sizes(cores), old, "{cores} cores");
        }
    }

    #[test]
    fn configured_slots_size_the_pools() {
        let slots = Slots {
            requests_per_core: 3.0,
            git_workers_per_core: 0.5,
        };
        assert_eq!(slots.sizes(2), (6, 1));
        assert_eq!(slots.sizes(3), (9, 2));
        let none = Slots {
            requests_per_core: 0.0,
            git_workers_per_core: 0.0,
        };
        assert_eq!(none.sizes(4), (1, 1));
    }
}
