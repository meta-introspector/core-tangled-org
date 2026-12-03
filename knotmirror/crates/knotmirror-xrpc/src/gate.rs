//! a private repo only opens through a `Reader`, nothing else can reach the private layout

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use axum::extract::{FromRequestParts, MatchedPath, Request};
use axum::http::HeaderValue;
use axum::http::header::CACHE_CONTROL;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;
use bobbin_runtime::visibility::Visibility;
use chrono::DateTime;
use jacquard_common::types::did::Did;
use knotmirror_git::layout::{Layout, Lease, PrivateLayout};
use knotmirror_git::scratch::TempRepository;
use service_jwt::{
    Audience, Checks, Expect, Malformed, MethodRule, Token, bearer_of, link_of, names,
};
use tangled_axum::atproto::{AtprotoService as _, ClaimsPolicy, Method};

use crate::AppState;
use crate::blocking::BlockingKey;
use crate::error::XrpcError;

mod revisions;
pub(crate) use revisions::{CheckedCommit, CheckedRange, Revisions};

const GET_ARCHIVE: &str = "org.tangled.temp.git.getArchive";

/// the methods a service can list in its `lxm` for private repos, checked at boot
pub(crate) const GATED: &[&str] = &[
    "org.tangled.temp.git.deleteBranch",
    "org.tangled.temp.git.formatPatch",
    "org.tangled.temp.git.getArchive",
    "org.tangled.temp.git.getBlob",
    "org.tangled.temp.git.getEntry",
    "org.tangled.temp.git.getMergeBase",
    "org.tangled.temp.git.getRef",
    "org.tangled.temp.git.getTree",
    "org.tangled.temp.git.listBranches",
    "org.tangled.temp.git.listCommits",
    "org.tangled.temp.git.listCommitsByRef",
    "org.tangled.temp.git.listTags",
    "org.tangled.temp.repo.listRecordOrigins",
    "sh.tangled.git.mergeCommit",
    "sh.tangled.git.temp.listLanguages",
    "sh.tangled.git.temp2.getBlame",
    "sh.tangled.git.temp2.getDiff",
    "sh.tangled.git.temp2.getInterdiff",
    "sh.tangled.git.temp2.mergeCheck",
    "sh.tangled.repo.listCobVersions",
];
pub(crate) const WRITES: &[&str] = &[
    "org.tangled.temp.git.deleteBranch",
    "sh.tangled.git.mergeCommit",
];

#[derive(Clone, Default)]
pub(crate) struct PrivateRepos(Option<Arc<PrivateLayout>>);

impl PrivateRepos {
    pub(crate) fn new(layout: PrivateLayout) -> Self {
        Self(Some(Arc::new(layout)))
    }

    pub(crate) fn leased(&self, repo: &Did, clock: &dyn bobbin_runtime::Clock) -> bool {
        self.layout()
            .is_some_and(|layout| layout.leased(repo, now(clock)))
    }

    fn layout(&self) -> Option<&PrivateLayout> {
        self.0.as_deref()
    }
}

pub(crate) enum Repo {
    Plain(gix::Repository),
    Scratch(TempRepository),
}

impl std::ops::Deref for Repo {
    type Target = gix::Repository;
    fn deref(&self) -> &gix::Repository {
        match self {
            Self::Plain(repo) => repo,
            Self::Scratch(repo) => repo,
        }
    }
}

#[derive(Clone)]
pub(crate) enum Source {
    Public(Arc<Layout>),
    Private(PrivateSource),
}

#[derive(Clone)]
pub(crate) struct PrivateSource {
    layout: Arc<PrivateLayout>,
    repo: Did,
    watch: Watch,
}

impl PrivateSource {
    fn layout_for(&self, repo: &Did) -> Result<&PrivateLayout, XrpcError> {
        if &self.repo != repo || !self.watch.live() {
            return Err(not_found("no such repo"));
        }
        Ok(&self.layout)
    }
}

fn not_found(detail: impl ToString) -> XrpcError {
    XrpcError::RepoNotFound {
        detail: detail.to_string(),
    }
}

/// a stream checks this between chunks so it can stop when the repo goes away
#[derive(Clone)]
pub(crate) enum Watch {
    Public {
        layout: Arc<Layout>,
        repo: Did,
    },
    Private {
        lease: Lease,
        clock: Arc<dyn bobbin_runtime::Clock>,
    },
}

impl Watch {
    pub(crate) fn live(&self) -> bool {
        match self {
            Self::Public { layout, repo } => layout.visible(repo),
            Self::Private { lease, clock } => lease.live(now(clock.as_ref())),
        }
    }
}

impl Source {
    pub(crate) fn blocking_key(&self, repo: &Did) -> BlockingKey {
        match self {
            Self::Public(_) => BlockingKey::Public(repo.clone()),
            Self::Private(_) => BlockingKey::Private(repo.clone()),
        }
    }

    pub(crate) fn revisions<'repo>(
        &self,
        git: &'repo gix::Repository,
    ) -> Result<Revisions<'repo>, XrpcError> {
        Revisions::new(self, git)
    }

    pub(crate) fn watch(&self, repo: &Did) -> Watch {
        match self {
            Self::Public(layout) => Watch::Public {
                layout: layout.clone(),
                repo: repo.clone(),
            },
            Self::Private(source) => source.watch.clone(),
        }
    }

    fn open_at<T, E: ToString>(
        &self,
        repo: &Did,
        open: impl FnOnce(PathBuf) -> Result<T, E>,
    ) -> Result<T, XrpcError> {
        match self {
            Self::Public(layout) => layout
                .while_visible(&[repo], || open(layout.repo_path(repo)))
                .map_err(|_| not_found("no such repo"))?
                .inspect(|_| Visibility::Public.resolve())
                .map_err(|_| not_found("no such repo")),
            Self::Private(source) => open(source.layout_for(repo)?.repo_path(repo))
                .map_err(|_| not_found("no such repo")),
        }
    }

    pub(crate) fn open_knot(&self, repo: &Did) -> Result<knot_git::Repo, XrpcError> {
        self.open_at(repo, knot_git::Repo::open)
    }

    pub(crate) fn open(&self, repo: &Did) -> Result<gix::Repository, XrpcError> {
        self.open_at(repo, gix::open)
    }

    pub(crate) fn open_capped(&self, repo: &Did, limit: u64) -> Result<gix::Repository, XrpcError> {
        self.open_at(repo, |path| {
            gix::open_opts(
                path,
                gix::open::Options::default()
                    .config_overrides([format!("gitoxide.objects.allocLimit={limit}")]),
            )
            .map_err(Box::new)
        })
    }

    pub(crate) fn open_scratch(&self, repos: &[&Did]) -> Result<TempRepository, XrpcError> {
        match (self, repos) {
            (Self::Public(layout), _) => {
                let scratch = layout.open_scratch(repos)?;
                Visibility::Public.resolve();
                Ok(scratch)
            }
            (Self::Private(source), [repo, rest @ ..])
                if rest.iter().all(|other| other == repo) =>
            {
                Ok(source.layout_for(repo)?.open_scratch(repo)?)
            }
            (Self::Private(_), _) => Err(not_found("no such repo")),
        }
    }

    /// a private repo's languages are kept apart from the public index, and only read here
    pub(crate) async fn indexed_languages(
        &self,
        db: &knotmirror_db::Db,
        repo: &Did,
        commit: &str,
    ) -> Result<Option<Vec<(String, i64)>>, XrpcError> {
        let stored = match self {
            Self::Public(_) => db.indexed_languages(repo, commit).await,
            Self::Private(source) => {
                source.layout_for(repo)?;
                db.private_indexed_languages(repo, commit).await
            }
        };
        stored.map_err(|error| XrpcError::Internal(error.to_string()))
    }

    pub(crate) fn open_repos(&self, repos: &[&Did]) -> Result<Repo, XrpcError> {
        match (self, repos) {
            (_, [repo]) => self.open(repo).map(Repo::Plain),
            (Self::Private(_), [repo, other]) if repo == other => self.open(repo).map(Repo::Plain),
            (Self::Private(_), _) => Err(not_found("no such repo")),
            (Self::Public(_), [_, _]) => self.open_scratch(repos).map(Repo::Scratch),
            (Self::Public(_), _) => Err(XrpcError::InvalidRequest(
                "repos must name one or two repositories".to_owned(),
            )),
        }
    }
}

const UNTOUCHED: u8 = 0;
const TOUCHED: u8 = 1;
const SEALED: u8 = 2;

/// sealed once the layer has read it. a reader kept past its answer can't open a private repo
#[derive(Clone, Default)]
struct Touched(Arc<AtomicU8>);

impl Touched {
    fn touch(&self) -> bool {
        matches!(
            self.0
                .compare_exchange(UNTOUCHED, TOUCHED, Ordering::AcqRel, Ordering::Acquire),
            Ok(_) | Err(TOUCHED)
        )
    }

    fn seal(&self) -> bool {
        self.0
            .compare_exchange(UNTOUCHED, SEALED, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
    }
}

pub(crate) async fn no_store_private(mut request: Request, next: Next) -> Response {
    let touched = Touched::default();
    request.extensions_mut().insert(touched.clone());
    let mut response = next.run(request).await;
    if touched.seal() {
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

/// picks public or private per request. bad auth falls back to public because
/// missing and denied must match
pub(crate) struct Reader {
    method: Option<String>,
    bearer: Option<Result<Token, Malformed>>,
    link: Option<Result<Token, Malformed>>,
    touched: Option<Touched>,
}

impl FromRequestParts<AppState> for Reader {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &AppState) -> Result<Self, Infallible> {
        let method = parts
            .extensions
            .get::<MatchedPath>()
            .and_then(|path| path.as_str().strip_prefix("/xrpc/"))
            .map(str::to_owned);
        Ok(Self {
            method,
            bearer: bearer_of(&parts.headers),
            link: link_of(&parts.uri),
            touched: parts.extensions.get::<Touched>().cloned(),
        })
    }
}

impl Reader {
    pub(crate) async fn source(&self, state: &AppState, repos: &[&Did]) -> Source {
        self.source_at(state, repos, None).await
    }

    /// an archive link is only tried with a rev, and must point to that rev.
    /// a write link points to none
    pub(crate) async fn source_at(
        &self,
        state: &AppState,
        repos: &[&Did],
        rev: Option<&str>,
    ) -> Source {
        // a mixed pair reads from the public layout, where a private repo is missing
        let Some((repo, private)) = (match (repos, state.private.0.as_ref()) {
            ([repo, rest @ ..], Some(private)) if rest.iter().all(|other| other == repo) => {
                Some((*repo, private))
            }
            _ => None,
        }) else {
            return Source::Public(state.layout.clone());
        };
        // check tokens before leased/exists so private and missing repos spend the same work
        let Some(touched) = self.admitted(state, repo, rev).await else {
            return Source::Public(state.layout.clone());
        };
        if let Some(lease) = private.lease(repo)
            && lease.live(now(state.clock.as_ref()))
        {
            Visibility::Private.resolve();
            if private.repo_path(repo).exists() && touched.touch() {
                return Source::Private(PrivateSource {
                    layout: private.clone(),
                    repo: repo.clone(),
                    watch: Watch::Private {
                        lease,
                        clock: state.clock.clone(),
                    },
                });
            }
        }
        Source::Public(state.layout.clone())
    }

    // nobody gets in without the marker, because the answer couldn't be made no-store
    async fn admitted(&self, state: &AppState, repo: &Did, rev: Option<&str>) -> Option<&Touched> {
        let (method, touched) = self.method.as_deref().zip(self.touched.as_ref())?;
        // a write's header is the user's push token, a service vouches for it in the url
        let header = self
            .bearer
            .as_ref()
            .filter(|_| !WRITES.contains(&method))
            .map(|token| (token, false));
        let link = self
            .link
            .as_ref()
            .filter(|_| match method {
                GET_ARCHIVE => rev.is_some(),
                _ => WRITES.contains(&method),
            })
            .map(|token| (token, method == GET_ARCHIVE));
        for (token, needs_ref) in header.into_iter().chain(link) {
            if let Ok(token) = token
                && accepts(state, token, needs_ref, method, repo, rev).await
            {
                return Some(touched);
            }
        }
        None
    }
}

fn now(clock: &dyn bobbin_runtime::Clock) -> DateTime<chrono::Utc> {
    DateTime::from_timestamp_micros(clock.now_unix_micros().raw() as i64).unwrap_or_default()
}

// cheap checks go first because a stranger's token shouldn't make us resolve a did
async fn accepts(
    state: &AppState,
    token: &Token,
    needs_ref: bool,
    method: &str,
    repo: &Did,
    rev: Option<&str>,
) -> bool {
    let claims = token.unverified();
    let Some(proxy) = state
        .proxy
        .as_deref()
        .filter(|proxy| proxy.allows(&claims.iss, method))
    else {
        return false;
    };
    let now = i64::try_from(state.clock.now_unix_micros().raw() / 1_000_000).unwrap_or(i64::MAX);
    if !bound_to(token, now, needs_ref, repo, rev) {
        return false;
    }
    let admission = if WRITES.contains(&method) {
        proxy.check_claims(token, method).await
    } else {
        ClaimsPolicy::from(&state.service_auth)
            .check(token, Method::Is(method), state.clock.now_unix_micros())
            .await
    };
    let Ok(admission) = admission else {
        return false;
    };
    let Ok(issuer) = Did::new_owned(&claims.iss) else {
        return false;
    };
    state.verify_signature(token, &issuer).await.is_ok() && admission.record().await.is_ok()
}

fn bound_to(token: &Token, now: i64, needs_ref: bool, repo: &Did, rev: Option<&str>) -> bool {
    let ref_claim = match (rev, needs_ref) {
        (Some(rev), true) => Expect::Equals(rev),
        (Some(rev), false) => Expect::EqualsIfPresent(rev),
        (None, _) => Expect::Absent,
    };
    let checks = Checks {
        bound: &[
            (names::REPOS, Expect::Contains(repo.as_str())),
            (names::REF, ref_claim),
        ],
        ..Checks::new(Audience::Skip, MethodRule::Ignored)
    };
    checks.check(token, now).is_ok()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};
    use std::io::Write as _;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use axum::Router;
    use axum::body::Bytes;
    use axum::extract::{Path as UrlPath, State};
    use axum::http::{HeaderMap, StatusCode, header};
    use axum::routing::get;
    use bobbin_runtime::{OsEntropy, ReqwestHttp, SystemClock};
    use jacquard_axum::service_auth::ServiceAuthConfig;
    use jacquard_common::deps::fluent_uri::Uri as BaseUri;
    use jacquard_common::types::nsid::Nsid;
    use jacquard_identity::JacquardResolver;
    use jacquard_identity::resolver::PlcSource;
    use k256::ecdsa::SigningKey;
    use knotmirror_git::layout::PrivateLayout;
    use knotmirror_types::{KnotPolicy, ProxiedService, ServiceSigner};
    use serde_json::{Value, json};

    use super::*;

    mod leak;

    const ARCHIVE: &str = "org.tangled.temp.git.getArchive";
    const PUSH: &str = "org.tangled.git.receivePack";
    const MERGE: &str = "sh.tangled.git.mergeCommit";
    const DELETE: &str = "org.tangled.temp.git.deleteBranch";
    const PRIVATE: &str = "did:plc:vault";
    const OTHER_PRIVATE: &str = "did:plc:cellar";
    const PUBLIC: &str = "did:plc:garden";
    const MISSING: &str = "did:plc:nobody";

    fn now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .expect("run git");
        assert!(out.status.success(), "git {args:?} failed");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    struct Actor {
        did: String,
        seed: u8,
        signer: ServiceSigner,
    }

    impl Actor {
        fn new(name: &str, seed: u8) -> Self {
            let did = format!("did:plc:{name:x<24}");
            let mut key = vec![0x81, 0x26];
            key.extend_from_slice(&[seed; 32]);
            let encoded = format!("z{}", bs58::encode(key).into_string());
            let signer =
                ServiceSigner::new(Did::new_owned(did.as_str()).unwrap(), &encoded, &OsEntropy)
                    .unwrap();
            Self { did, seed, signer }
        }

        fn claims(&self, audience: &str, lxm: &str) -> Value {
            json!({
                "iss": self.did,
                "aud": audience,
                "lxm": lxm,
                "iat": now(),
                "exp": now() + 60,
                "jti": format!("{:x}", rand_id()),
            })
        }

        fn sign(&self, claims: &Value) -> String {
            sign_with(self.seed, claims)
        }
    }

    fn rand_id() -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    fn sign_with(seed: u8, claims: &Value) -> String {
        service_jwt::sign(&SigningKey::from_slice(&[seed; 32]).unwrap(), "JWT", claims)
    }

    async fn serve(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        url
    }

    #[derive(Debug, PartialEq)]
    struct Answer {
        status: StatusCode,
        headers: BTreeMap<String, String>,
        body: Vec<u8>,
    }

    impl Answer {
        fn no_store(&self) -> bool {
            self.headers.get("cache-control").map(String::as_str) == Some("no-store")
        }
    }

    async fn answer(response: reqwest::Response) -> Answer {
        Answer {
            status: response.status(),
            headers: response
                .headers()
                .iter()
                .filter(|(name, _)| *name != "date")
                .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned()))
                .collect(),
            body: response.bytes().await.unwrap().to_vec(),
        }
    }

    struct World {
        url: String,
        state: AppState,
        mirror: Actor,
        bobbin: Actor,
        stranger: Actor,
        owner: Actor,
        docs: Arc<Mutex<HashMap<String, Value>>>,
        plc_lookups: Arc<std::sync::atomic::AtomicUsize>,
        private_root: PathBuf,
        base: String,
        head: String,
        _root: tempfile::TempDir,
    }

    async fn world(with_private_root: bool) -> World {
        world_listing(with_private_root, GATED).await
    }

    async fn world_listing(with_private_root: bool, listed: &[&str]) -> World {
        let db = knotmirror_db::Db::from_pool(
            sqlx::postgres::PgPoolOptions::new()
                .acquire_timeout(std::time::Duration::from_millis(10))
                .connect_lazy("postgres://localhost/unused")
                .unwrap(),
        );
        world_listing_with_db(with_private_root, listed, db).await
    }

    async fn world_listing_with_db(
        with_private_root: bool,
        listed: &[&str],
        db: knotmirror_db::Db,
    ) -> World {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        let mut commits = Vec::new();
        for n in 0..2 {
            std::fs::write(work.join("file.txt"), format!("{n}\n")).unwrap();
            git(&work, &["add", "."]);
            git(&work, &["commit", "-q", "-m", &format!("change {n}")]);
            commits.push(git(&work, &["rev-parse", "HEAD"]));
        }
        let (public_root, private_root) = (root.path().join("public"), root.path().join("private"));
        for (dir, did) in [
            (&private_root, PRIVATE),
            (&private_root, OTHER_PRIVATE),
            (&public_root, PUBLIC),
        ] {
            std::fs::create_dir_all(dir).unwrap();
            let bare = dir.join(did);
            git(
                root.path(),
                &[
                    "clone",
                    "-q",
                    "--bare",
                    work.to_str().unwrap(),
                    bare.to_str().unwrap(),
                ],
            );
        }

        let (mirror, bobbin, stranger) = (
            Actor::new("mirror", 1),
            Actor::new("bobbin", 2),
            Actor::new("stranger", 4),
        );
        let owner = Actor::new("owner", 5);
        let docs: Arc<Mutex<HashMap<String, Value>>> = Arc::default();
        for actor in [&mirror, &bobbin, &stranger, &owner] {
            docs.lock()
                .unwrap()
                .insert(actor.did.clone(), actor.signer.did_document());
        }
        type Docs = Arc<Mutex<HashMap<String, Value>>>;
        let plc_lookups: Arc<std::sync::atomic::AtomicUsize> = Arc::default();
        let plc_url = serve(
            Router::new()
                .route(
                    "/{did}",
                    get(
                        |State((docs, lookups)): State<(
                            Docs,
                            Arc<std::sync::atomic::AtomicUsize>,
                        )>,
                         UrlPath(did): UrlPath<String>| async move {
                            lookups.fetch_add(1, Ordering::SeqCst);
                            docs.lock()
                                .unwrap()
                                .get(&did)
                                .cloned()
                                .map(axum::Json)
                                .ok_or(StatusCode::NOT_FOUND)
                        },
                    ),
                )
                .with_state((docs.clone(), plc_lookups.clone())),
        )
        .await;
        let http = reqwest::Client::new();
        let directory = Arc::new(
            JacquardResolver::new(ReqwestHttp::new(http.clone()), Default::default())
                .with_plc_source(PlcSource::PlcDirectory {
                    base: BaseUri::parse(format!("{plc_url}/").as_str())
                        .unwrap()
                        .to_owned(),
                }),
        );
        let state = AppState::new(
            db,
            Arc::new(public_root),
            http.clone(),
            ServiceAuthConfig::new(Did::new_owned(mirror.did.as_str()).unwrap(), directory)
                .disable_replay_protection(),
            KnotPolicy {
                allow_private: true,
                require_https: false,
            },
            Arc::new(SystemClock::new()),
            None,
            1 << 20,
            1 << 20,
        )
        .with_signer(Arc::new(Actor::new("mirror", 1).signer), None)
        .with_proxy(
            vec![ProxiedService {
                did: Did::new_owned(bobbin.did.as_str()).unwrap(),
                lxm: listed.iter().map(|m| Nsid::new_owned(m).unwrap()).collect(),
            }],
            None,
            None,
        )
        .unwrap();
        let private = PrivateLayout::new(private_root.clone());
        for did in [PRIVATE, OTHER_PRIVATE] {
            let until = chrono::Utc::now() + chrono::TimeDelta::days(1);
            private.set_lease(&Did::new_owned(did).unwrap(), Some(until));
        }
        let state = match with_private_root {
            true => state.with_private(private),
            false => state,
        };
        World {
            url: serve(crate::router(state.clone())).await,
            state,
            mirror,
            bobbin,
            stranger,
            owner,
            docs,
            plc_lookups,
            private_root,
            base: commits[0].clone(),
            head: commits[1].clone(),
            _root: root,
        }
    }

    const REPO_PARAMS: &[&str] = &[
        "repo",
        "repos",
        "baseRepo",
        "headRepo",
        "targetRepo",
        "sourceRepo",
    ];

    struct Route {
        nsid: &'static str,
        params: Vec<(&'static str, String)>,
    }

    impl Route {
        fn on(&self, repos: &[&str]) -> Vec<(&'static str, String)> {
            let mut next = 0;
            let mut params = Vec::new();
            for (name, value) in &self.params {
                match *name {
                    "repos" => params.extend(repos.iter().map(|repo| (*name, (*repo).to_owned()))),
                    name if REPO_PARAMS.contains(&name) => {
                        params.push((name, repos[next.min(repos.len() - 1)].to_owned()));
                        next += 1;
                    }
                    name => params.push((name, value.clone())),
                }
            }
            params
        }
    }

    impl World {
        fn routes(&self) -> Vec<Route> {
            let (c1, c2) = (self.base.clone(), self.head.clone());
            let social = knot_cobs::social_collections()[0].as_str().to_owned();
            let route = |nsid, params: &[(&'static str, &str)]| Route {
                nsid,
                params: params.iter().map(|(k, v)| (*k, (*v).to_owned())).collect(),
            };
            vec![
                route(
                    "org.tangled.temp.git.getMergeBase",
                    &[("repos", PRIVATE), ("base", &c1), ("head", &c2)],
                ),
                route(
                    "org.tangled.temp.git.getEntry",
                    &[("repo", PRIVATE), ("ref", &c2), ("path", "file.txt")],
                ),
                route(
                    "org.tangled.temp.git.getTree",
                    &[("repo", PRIVATE), ("ref", &c2)],
                ),
                route(
                    "org.tangled.temp.git.getBlob",
                    &[("repo", PRIVATE), ("ref", &c2), ("path", "file.txt")],
                ),
                route("org.tangled.temp.git.listBranches", &[("repo", PRIVATE)]),
                route("org.tangled.temp.git.listTags", &[("repo", PRIVATE)]),
                route(
                    "org.tangled.temp.git.getRef",
                    &[("repo", PRIVATE), ("ref", "refs/heads/main")],
                ),
                route(
                    ARCHIVE,
                    &[("repo", PRIVATE), ("ref", &c2), ("prefix", "src")],
                ),
                route(
                    "org.tangled.temp.git.formatPatch",
                    &[("repo", PRIVATE), ("from", &c1), ("to", &c2)],
                ),
                route(
                    "sh.tangled.git.temp2.getBlame",
                    &[("repo", PRIVATE), ("ref", &c2), ("path", "file.txt")],
                ),
                route(
                    "sh.tangled.git.temp2.getDiff",
                    &[
                        ("baseRepo", PRIVATE),
                        ("baseCommit", &c1),
                        ("headRepo", PRIVATE),
                        ("headCommit", &c2),
                    ],
                ),
                route(
                    "sh.tangled.git.temp2.getInterdiff",
                    &[
                        ("baseRepo", PRIVATE),
                        ("baseCommit1", &c1),
                        ("baseCommit2", &c2),
                        ("headRepo", PRIVATE),
                        ("headCommit1", &c1),
                        ("headCommit2", &c2),
                    ],
                ),
                route(
                    "sh.tangled.git.temp2.mergeCheck",
                    &[
                        ("targetRepo", PRIVATE),
                        ("targetCommit", &c1),
                        ("sourceRepo", PRIVATE),
                        ("sourceCommit", &c2),
                    ],
                ),
                route(
                    "org.tangled.temp.git.listCommits",
                    &[("repos", PRIVATE), ("ranges", &c2)],
                ),
                route(
                    "org.tangled.temp.git.listCommitsByRef",
                    &[("repo", PRIVATE), ("ranges", &c2)],
                ),
                route(
                    "org.tangled.temp.repo.listRecordOrigins",
                    &[("repo", PRIVATE), ("collection", &social)],
                ),
                route(
                    "sh.tangled.git.temp.listLanguages",
                    &[("repo", PRIVATE), ("ref", "main")],
                ),
                route(
                    "sh.tangled.repo.listCobVersions",
                    &[("uri", &format!("at://{PRIVATE}/{social}/abc"))],
                ),
            ]
        }

        async fn ask(&self, nsid: &str, params: &[(&str, String)], token: Option<&str>) -> Answer {
            let url = reqwest::Url::parse_with_params(&format!("{}/xrpc/{nsid}", self.url), params)
                .unwrap();
            let mut request = reqwest::Client::new().get(url);
            if let Some(token) = token {
                request = request.bearer_auth(token);
            }
            answer(request.send().await.unwrap()).await
        }

        fn claims_on(&self, from: &Actor, lxm: &str, repo: &str) -> Value {
            let mut claims = from.claims(&self.mirror.did, lxm);
            claims["repos"] = json!([repo]);
            claims
        }

        fn link_claims(&self, from: &Actor, lxm: &str) -> Value {
            let mut claims = self.claims_on(from, lxm, PRIVATE);
            claims["ref"] = json!(self.head);
            claims
        }

        fn token(&self, from: &Actor, lxm: &str, repo: &str) -> String {
            from.sign(&self.claims_on(from, lxm, repo))
        }

        async fn missing(&self, route: &Route) -> Answer {
            self.ask(route.nsid, &route.on(&[MISSING]), None).await
        }
    }

    #[tokio::test]
    async fn every_public_open_respects_repo_tombstones() {
        let w = world(true).await;
        let repo = Did::new_static(PUBLIC).unwrap();
        let source = Source::Public(w.state.layout.clone());
        let watch = source.watch(&repo);
        assert!(source.open(&repo).is_ok());
        assert!(source.open_knot(&repo).is_ok());
        assert!(source.open_capped(&repo, 1024 * 1024).is_ok());
        assert!(source.open_scratch(&[&repo]).is_ok());
        assert!(watch.live());

        w.state
            .layout
            .tombstone(&repo, |t| t.account_inactive = true);
        assert!(w.state.layout.repo_path(&repo).exists());
        assert!(matches!(
            source.open(&repo),
            Err(XrpcError::RepoNotFound { .. })
        ));
        assert!(matches!(
            source.open_knot(&repo),
            Err(XrpcError::RepoNotFound { .. })
        ));
        assert!(matches!(
            source.open_capped(&repo, 1024 * 1024),
            Err(XrpcError::RepoNotFound { .. })
        ));
        assert!(matches!(
            source.open_scratch(&[&repo]),
            Err(XrpcError::RepoNotFound { .. })
        ));
        assert!(!watch.live());
    }

    #[tokio::test]
    async fn exported_request_logs_label_repo_visibility() {
        use opentelemetry::logs::AnyValue;
        use opentelemetry_appender_tracing::layer::{
            OpenTelemetryTracingBridge, TracingSpanAttributes,
        };
        use opentelemetry_sdk::logs::{InMemoryLogExporter, SdkLoggerProvider};
        use tower::ServiceExt as _;
        use tracing_subscriber::filter::dynamic_filter_fn;
        use tracing_subscriber::prelude::*;

        let exporter = InMemoryLogExporter::default();
        let provider = SdkLoggerProvider::builder()
            .with_log_processor(bobbin_runtime::visibility::UnknownLogVisibility)
            .with_simple_exporter(exporter.clone())
            .build();
        tokio::task_local! { static CAPTURE: (); }
        let layer = OpenTelemetryTracingBridge::builder(&provider)
            .with_tracing_span_attributes(TracingSpanAttributes::all())
            .build()
            .with_filter(dynamic_filter_fn(|_, _| CAPTURE.try_with(|_| ()).is_ok()));
        tracing::subscriber::set_global_default(tracing_subscriber::registry().with(layer))
            .unwrap();
        let w = world(true).await;
        let recorder = metrics_exporter_prometheus::PrometheusBuilder::new().build_recorder();
        let _recorder = metrics::set_default_local_recorder(&recorder);
        let app = crate::router(w.state.clone());
        let nsid = "org.tangled.temp.git.getEntry";
        let mut seen = Vec::new();
        for (repo, expected, status) in [
            (PRIVATE, "private", StatusCode::OK),
            (PUBLIC, "public", StatusCode::OK),
            (MISSING, "unknown", StatusCode::NOT_FOUND),
        ] {
            let mut req = axum::http::Request::get(format!(
                "/xrpc/{nsid}?repo={repo}&ref={}&path=file.txt",
                w.head
            ));
            if repo == PRIVATE {
                req = req.header(
                    header::AUTHORIZATION,
                    format!("Bearer {}", w.token(&w.bobbin, nsid, repo)),
                );
            }
            let request = req.body(axum::body::Body::empty()).unwrap();
            let response = CAPTURE
                .scope((), app.clone().oneshot(request))
                .await
                .unwrap();
            assert_eq!(response.status(), status);
            let logs = exporter.get_emitted_logs().unwrap();
            let completed = logs
                .iter()
                .find(|log| log.record.body() == Some(&AnyValue::from("xrpc served")))
                .expect("request completion exported");
            if repo == PRIVATE {
                assert!(!completed.record.attributes_iter().any(|(key, value)| {
                    matches!(key.as_str(), "repo" | "base_repo")
                        || *value == AnyValue::from(PRIVATE)
                }));
            }
            let tags: Vec<_> = completed
                .record
                .attributes_iter()
                .filter_map(|(key, value)| {
                    (key.as_str() == "tangled.visibility").then_some(value.clone())
                })
                .collect();
            seen.push((repo, tags, [AnyValue::from(expected)]));
            exporter.reset();
        }
        assert!(
            seen.iter().all(|(_, got, expected)| got == expected),
            "{seen:?}"
        );
        let rendered = recorder.handle().render();
        for visibility in ["private", "public", "unknown"] {
            let label = format!("tangled_visibility=\"{visibility}\"");
            assert!(
                rendered.lines().any(|line| {
                    line.starts_with("gitmirror_xrpc_requests_total{") && line.contains(&label)
                }),
                "{label}: {rendered}"
            );
        }
    }

    #[tokio::test]
    async fn overload_refuses_public_reads_and_private_proxy_routes_before_auth() {
        let blob = "org.tangled.temp.git.getBlob";
        let proxy = "com.atproto.repo.getRecord";
        let w = world_listing(true, &[blob, proxy]).await;
        let proxy_token = w.bobbin.sign(&w.bobbin.claims(&w.mirror.did, proxy));
        let private_token = w.token(&w.bobbin, blob, PRIVATE);
        let public_params = [("repo", PUBLIC.into()), ("path", "file.txt".into())];
        let private_params = [("repo", PRIVATE.into()), ("path", "file.txt".into())];
        let mut slots = Vec::new();
        while let Ok(slot) = w.state.requests.try_acquire() {
            slots.push(slot);
        }
        for (method, params, token) in [
            (blob, public_params.as_slice(), None),
            (
                blob,
                private_params.as_slice(),
                Some(private_token.as_str()),
            ),
            (proxy, [].as_slice(), Some(proxy_token.as_str())),
        ] {
            let response = w.ask(method, params, token).await;
            assert_eq!(
                response.status,
                StatusCode::TOO_MANY_REQUESTS,
                "{method}: {response:?}"
            );
            assert_eq!(
                response.headers.get("retry-after").map(String::as_str),
                Some("2")
            );
        }
        assert_eq!(w.plc_lookups.load(Ordering::SeqCst), 0);
        drop(slots);
        assert_eq!(
            w.ask(blob, &public_params, None).await.status,
            StatusCode::OK
        );
        let private = w.ask(blob, &private_params, Some(&private_token)).await;
        assert_eq!(private.status, StatusCode::OK);
        assert!(private.no_store());
        let forwarded = w.ask(proxy, &[], Some(&proxy_token)).await;
        assert_eq!(forwarded.status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn invalid_claims_do_not_resolve_the_issuer() {
        let w = world(true).await;
        let blob = "org.tangled.temp.git.getBlob";
        let gated = [("repo", PRIVATE.into()), ("path", "file.txt".into())];
        for (audience, method, expired) in [
            (&w.stranger.did, blob, false),
            (&w.mirror.did, "com.atproto.repo.getRecord", false),
            (&w.mirror.did, blob, true),
        ] {
            let mut claims = w.bobbin.claims(audience, method);
            if expired {
                claims["exp"] = json!(now() - 1);
            }
            claims[names::REPOS] = json!([PRIVATE]);
            let token = w.bobbin.sign(&claims);
            assert_eq!(
                w.ask(blob, &gated, Some(&token)).await.status,
                StatusCode::NOT_FOUND
            );
        }
        for route in [MERGE, DELETE, "org.tangled.temp.git.syncFork"] {
            for (aud, method) in [(w.mirror.did.as_str(), route), ("bad-audience", PUSH)] {
                let token = w.owner.sign(&w.owner.claims(aud, method));
                assert_eq!(
                    post(&w, route, &json!({}), &token, None).await.status,
                    StatusCode::UNAUTHORIZED
                );
            }
        }
        assert_eq!(w.plc_lookups.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_service_with_the_method_is_served_a_private_repo_no_store() {
        let w = world(true).await;
        let need_a_db = [
            "org.tangled.temp.repo.listRecordOrigins",
            "sh.tangled.git.temp.listLanguages",
            "sh.tangled.repo.listCobVersions",
        ];
        for route in w.routes() {
            let nsid = route.nsid;
            let token = w.token(&w.bobbin, nsid, PRIVATE);
            let answer = w.ask(nsid, &route.on(&[PRIVATE]), Some(&token)).await;
            if !need_a_db.contains(&nsid) {
                assert_eq!(answer.status, StatusCode::OK, "{nsid}: {answer:?}");
            }
            assert!(answer.no_store(), "{nsid}: {:?}", answer.headers);
            assert_ne!(answer, w.missing(&route).await, "{nsid}");
            assert!(
                !String::from_utf8_lossy(&answer.body).contains("repository not found"),
                "{nsid}"
            );
        }
    }

    #[tokio::test]
    async fn a_private_repo_whose_lease_ran_out_reads_as_missing() {
        let w = world(true).await;
        let lapsed = chrono::Utc::now() - chrono::TimeDelta::seconds(1);
        w.state
            .private
            .layout()
            .unwrap()
            .set_lease(&Did::new_owned(PRIVATE).unwrap(), Some(lapsed));
        for route in w.routes() {
            let token = w.token(&w.bobbin, route.nsid, PRIVATE);
            let answer = w.ask(route.nsid, &route.on(&[PRIVATE]), Some(&token)).await;
            assert_eq!(answer, w.missing(&route).await, "{}", route.nsid);
        }
    }

    #[tokio::test]
    async fn a_commit_no_ref_reaches_is_missing_from_a_private_repo() {
        let w = world(true).await;
        git(
            &w.private_root.join(PRIVATE),
            &["update-ref", "refs/heads/main", &w.base],
        );
        let nsid = "org.tangled.temp.git.getBlob";
        for rev in [w.head.clone(), w.head[..7].to_owned()] {
            let token = w.token(&w.bobbin, nsid, PRIVATE);
            let params = [
                ("repo", PRIVATE.to_owned()),
                ("ref", rev.clone()),
                ("path", "file.txt".to_owned()),
            ];
            let answer = w.ask(nsid, &params, Some(&token)).await;
            assert_eq!(answer.status, StatusCode::NOT_FOUND, "{rev}: {answer:?}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn private_revision_routes_require_public_refs() {
        let w = world(true).await;
        let repo = w.private_root.join(PRIVATE);
        git(&repo, &["update-ref", "refs/tngl/keep/round", &w.head]);
        git(&repo, &["update-ref", "refs/heads/main", &w.base]);

        let mut tested = Vec::new();
        for route in w.routes() {
            if !route.params.iter().any(|(_, value)| value == &w.head) {
                continue;
            }
            let token = w.token(&w.bobbin, route.nsid, PRIVATE);
            let answer = w.ask(route.nsid, &route.on(&[PRIVATE]), Some(&token)).await;
            tested.push((route.nsid, answer.status));
        }
        let nsid = "org.tangled.temp.git.getRef";
        let token = w.token(&w.bobbin, nsid, PRIVATE);
        let params = [
            ("repo", PRIVATE.into()),
            ("ref", "refs/tngl/keep/round".into()),
        ];
        tested.push((nsid, w.ask(nsid, &params, Some(&token)).await.status));

        let (knot, audience) = w.knot().await;
        let push = w.owner.sign(&w.owner.claims(&audience, PUSH));
        let link = w.token(&w.bobbin, MERGE, PRIVATE);
        let merge = merge_body(PRIVATE, PRIVATE, &w.base, &w.head);
        tested.push((
            MERGE,
            post(&w, MERGE, &merge, &push, Some(&link)).await.status,
        ));
        assert!(
            tested
                .iter()
                .any(|(nsid, _)| nsid.ends_with("getInterdiff"))
        );
        assert!(
            tested
                .iter()
                .all(|(_, status)| *status == StatusCode::NOT_FOUND),
            "{tested:?}"
        );

        assert!(knot.heard.lock().unwrap().is_empty());
        git(&repo, &["tag", "-a", "restored", &w.head, "-m", "restored"]);
        for route in w.routes() {
            if route.params.iter().any(|(_, value)| value == &w.head) {
                let token = w.token(&w.bobbin, route.nsid, PRIVATE);
                let answer = w.ask(route.nsid, &route.on(&[PRIVATE]), Some(&token)).await;
                assert_eq!(answer.status, StatusCode::OK, "{}: {answer:?}", route.nsid);
            }
        }
    }

    fn private_source(w: &World) -> Source {
        let layout = w.state.private.0.clone().unwrap();
        let repo = Did::new_owned(PRIVATE).unwrap();
        let lease = layout.lease(&repo).unwrap();
        Source::Private(PrivateSource {
            layout,
            repo,
            watch: Watch::Private {
                lease,
                clock: w.state.clock.clone(),
            },
        })
    }

    #[tokio::test]
    async fn a_private_open_does_not_reveal_its_storage_path() {
        let w = world(true).await;
        let source = private_source(&w);
        std::fs::remove_dir_all(w.private_root.join(PRIVATE)).unwrap();
        let repo = Did::new_static(PRIVATE).unwrap();
        match source.open_knot(&repo) {
            Err(XrpcError::RepoNotFound { detail }) => assert_eq!(detail, "no such repo"),
            _ => panic!("expected a missing repo"),
        }
    }

    fn many_branches(repo: &Path, count: usize, target: &str) {
        let mut child = Command::new("git")
            .args(["update-ref", "--stdin"])
            .current_dir(repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        for n in 0..count {
            writeln!(stdin, "create refs/heads/many/{n:05} {target}").unwrap();
        }
        drop(stdin);
        assert!(child.wait().unwrap().success());
        git(repo, &["pack-refs", "--all"]);
    }

    #[tokio::test]
    async fn a_named_private_read_proves_its_tip_without_listing_the_refs() {
        let w = world(true).await;
        let path = w.private_root.join(PRIVATE);
        git(&path, &["update-ref", "refs/heads/main", &w.base]);
        git(&path, &["tag", "-a", "v1", &w.base, "-m", "v1"]);
        many_branches(&path, 20_000, &w.base);
        let source = private_source(&w);
        let repo = source.open(&Did::new_owned(PRIVATE).unwrap()).unwrap();
        let names = [
            "main",
            "heads/main",
            "refs/heads/main",
            "HEAD",
            "v1",
            "refs/tags/v1",
            "many/19999",
        ];
        for name in names {
            let revisions = source.revisions(&repo).unwrap();
            assert_eq!(
                revisions.rev(name).unwrap().id().to_string(),
                w.base,
                "{name}"
            );
            let (from, to) = revisions.ref_range(name).unwrap();
            assert_eq!(
                (from, to.id().to_string()),
                (None, w.base.clone()),
                "{name}"
            );
            assert_eq!(revisions.listed_tips(), 0, "{name}");
        }
    }

    // a name the public refs don't prove falls back to the walk, which refuses what it can't reach
    #[tokio::test(flavor = "multi_thread")]
    async fn a_name_that_resolves_past_the_public_refs_answers_like_an_absent_one() {
        let w = world(true).await;
        let path = w.private_root.join(PRIVATE);
        git(&path, &["update-ref", "refs/heads/main", &w.base]);
        git(&path, &["update-ref", "refs/tngl/keep/round", &w.head]);
        git(
            &path,
            &["update-ref", "refs/heads/tngl/keep/round", &w.base],
        );
        git(&path, &["update-ref", "--no-deref", "HEAD", &w.head]);
        many_branches(&path, 1_000, &w.base);

        let absent = "refs/heads/absent";
        let names = ["refs/tngl/keep/round", "tngl/keep/round", "HEAD"];
        let mut tested = 0;
        for route in w.routes() {
            let one_repo = route.params.iter().any(|(key, _)| *key == "repo");
            let Some(at) = route
                .params
                .iter()
                .position(|(key, _)| ["ref", "ranges", "to"].contains(key))
                .filter(|_| one_repo)
            else {
                continue;
            };
            let token = w.token(&w.bobbin, route.nsid, PRIVATE);
            let ask = |name: &str| {
                let mut params = route.on(&[PRIVATE]);
                params[at].1 = name.to_owned();
                params
            };
            let refused = w.ask(route.nsid, &ask(absent), Some(&token)).await;
            assert!(
                refused.status.is_client_error(),
                "{}: {refused:?}",
                route.nsid
            );
            for name in names {
                let answer = w.ask(route.nsid, &ask(name), Some(&token)).await;
                assert_eq!(answer.status, refused.status, "{} {name}", route.nsid);
                assert_eq!(
                    String::from_utf8_lossy(&answer.body).replace(name, absent),
                    String::from_utf8_lossy(&refused.body),
                    "{} {name}",
                    route.nsid
                );
            }
            tested += 1;
        }
        assert!(tested >= 8, "{tested}");

        let source = private_source(&w);
        let repo = source.open(&Did::new_owned(PRIVATE).unwrap()).unwrap();
        let head = gix::ObjectId::from_hex(w.head.as_bytes()).unwrap();
        let named = source.revisions(&repo).unwrap().named_tip(head, "main");
        assert!(named.is_err(), "{named:?}");
        git(&path, &["tag", "-a", "restored", &w.head, "-m", "restored"]);
        for name in names {
            let revisions = source.revisions(&repo).unwrap();
            assert_eq!(
                revisions.rev(name).unwrap().id().to_string(),
                w.head,
                "{name}"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn private_and_public_walks_of_one_tip_are_kept_apart() {
        async fn read(w: &World, tip: &str, token: Option<&str>) {
            let nsid = "org.tangled.temp.git.getTree";
            let params = [("repo", PRIVATE.to_owned()), ("ref", tip.to_owned())];
            let answer = w.ask(nsid, &params, token).await;
            assert_eq!(answer.status, StatusCode::OK, "{answer:?}");
            assert_eq!(answer.no_store(), token.is_some());
        }
        let w = world(true).await;
        let public = w.private_root.with_file_name("public").join(PRIVATE);
        let private = w.private_root.join(PRIVATE);
        git(
            w._root.path(),
            &[
                "clone",
                "-q",
                "--bare",
                private.to_str().unwrap(),
                public.to_str().unwrap(),
            ],
        );
        let token = w.token(&w.bobbin, "org.tangled.temp.git.getTree", PRIVATE);
        read(&w, &w.head, Some(&token)).await;
        read(&w, &w.head, Some(&token)).await;
        assert_eq!(w.state.walks.led(), (0, 1));
        read(&w, &w.head, None).await;
        assert_eq!(w.state.walks.led(), (1, 1));

        read(&w, &w.base, None).await;
        read(&w, &w.base, None).await;
        assert_eq!(w.state.walks.led(), (2, 1));
        read(&w, &w.base, Some(&token)).await;
        assert_eq!(w.state.walks.led(), (2, 2));
    }

    #[tokio::test]
    async fn without_a_private_root_nothing_private_is_served() {
        let w = world(false).await;
        for route in w.routes() {
            let missing = w.missing(&route).await;
            let token = w.token(&w.bobbin, route.nsid, PRIVATE);
            let answer = w.ask(route.nsid, &route.on(&[PRIVATE]), Some(&token)).await;
            assert_eq!(answer, missing, "{}", route.nsid);
        }
    }

    // a pair of repos means a scratch repo, which only sees the public layout
    #[tokio::test]
    async fn a_private_repo_is_never_read_together_with_another_repo() {
        let w = world(true).await;
        let compares = [
            "org.tangled.temp.git.getMergeBase",
            "org.tangled.temp.git.listCommits",
            "sh.tangled.git.temp2.getDiff",
            "sh.tangled.git.temp2.getInterdiff",
            "sh.tangled.git.temp2.mergeCheck",
        ];
        for route in w.routes().iter().filter(|r| compares.contains(&r.nsid)) {
            let token = w.token(&w.bobbin, route.nsid, PRIVATE);
            for (pair, gone) in [
                ([PUBLIC, PRIVATE], [PUBLIC, MISSING]),
                ([PRIVATE, PUBLIC], [MISSING, PUBLIC]),
                ([PRIVATE, OTHER_PRIVATE], [MISSING, MISSING]),
            ] {
                let answer = w.ask(route.nsid, &route.on(&pair), Some(&token)).await;
                let missing = w.ask(route.nsid, &route.on(&gone), None).await;
                assert_eq!(answer, missing, "{} on {pair:?}", route.nsid);
                assert!(!answer.no_store(), "{} on {pair:?}", route.nsid);
            }
        }
    }

    #[tokio::test]
    async fn a_public_repo_is_served_as_before_with_or_without_a_token() {
        let w = world(true).await;
        let route = Route {
            nsid: "org.tangled.temp.git.getBlob",
            params: vec![
                ("repo", PUBLIC.to_owned()),
                ("ref", w.head.clone()),
                ("path", "file.txt".to_owned()),
            ],
        };
        let token = w.token(&w.bobbin, route.nsid, PUBLIC);
        for token in [None, Some(token.as_str()), Some("not a token")] {
            let answer = w.ask(route.nsid, &route.on(&[PUBLIC]), token).await;
            assert_eq!(answer.status, StatusCode::OK);
            assert_eq!(
                answer.headers["cache-control"],
                "public, max-age=31536000, immutable"
            );
        }
    }

    /// swaps the private repo for 24 MiB in two packs, more than any buffer on the way holds
    /// the second pack comes from a fetch, like a copy the mirror pulled twice
    fn big_private(w: &World) -> String {
        let work = w._root.path().join("big");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut noise = |name: &str| {
            let bytes: Vec<u8> = (0..12 << 20)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state as u8
                })
                .collect();
            std::fs::write(work.join(name), bytes).unwrap();
            git(&work, &["add", "."]);
            git(&work, &["commit", "-q", "-m", name]);
        };
        noise("noise.bin");
        let bare = w.private_root.join(PRIVATE);
        std::fs::remove_dir_all(&bare).unwrap();
        git(
            w._root.path(),
            &[
                "clone",
                "-q",
                "--bare",
                "--no-local",
                work.to_str().unwrap(),
                bare.to_str().unwrap(),
            ],
        );
        noise("more.bin");
        git(
            &bare,
            &[
                "-c",
                "fetch.unpackLimit=1",
                "fetch",
                "-q",
                work.to_str().unwrap(),
                "main:main",
            ],
        );
        let packs = std::fs::read_dir(bare.join("objects/pack"))
            .unwrap()
            .flatten()
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "pack"))
            .count();
        assert_eq!(packs, 2);
        git(&work, &["rev-parse", "HEAD"])
    }

    async fn start_archive(w: &World, url: &str, head: &str) -> reqwest::Response {
        let token = w.token(&w.bobbin, ARCHIVE, PRIVATE);
        let url = reqwest::Url::parse_with_params(
            &format!("{url}/xrpc/{ARCHIVE}"),
            [("repo", PRIVATE), ("ref", head), ("prefix", "big")],
        )
        .unwrap();
        let response = reqwest::Client::new()
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        response
    }

    async fn drain(response: reqwest::Response) -> (usize, bool) {
        use futures::StreamExt as _;
        let mut stream = response.bytes_stream();
        let mut read = 0;
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(chunk) => read += chunk.len(),
                Err(_) => return (read, true),
            }
        }
        (read, false)
    }

    async fn big_archive_world() -> (World, String, String, usize) {
        let w = world(true).await;
        let head = big_private(&w);
        let mut state = w.state.clone();
        state.max_archive_bytes = 64 << 20;
        let url = serve(crate::router(state)).await;
        let (whole, cut) = drain(start_archive(&w, &url, &head).await).await;
        assert!(
            !cut && whole > 20 << 20,
            "the whole archive is {whole} bytes"
        );
        (w, url, head, whole)
    }

    #[tokio::test]
    async fn a_lapse_mid_archive_ends_the_stream() {
        let (w, url, head, whole) = big_archive_world().await;
        let mut response = start_archive(&w, &url, &head).await;
        let first = response.chunk().await.unwrap().unwrap().len();
        w.state
            .private
            .layout()
            .unwrap()
            .set_lease(&Did::new_owned(PRIVATE).unwrap(), None);
        let (read, cut) = tokio::time::timeout(Duration::from_secs(20), drain(response))
            .await
            .expect("the stream outlived its lease");
        let read = first + read;
        assert!(
            cut && read < whole,
            "read {read} of {whole} bytes after the lapse"
        );
    }

    #[tokio::test]
    async fn a_publish_mid_archive_lets_the_stream_finish() {
        let (w, url, head, whole) = big_archive_world().await;
        let mut response = start_archive(&w, &url, &head).await;
        let first = response.chunk().await.unwrap().unwrap().len();
        // a publish releases instead of revoking, which lets the running archive finish
        let layout = w.state.private.layout().unwrap();
        let did = Did::new_owned(PRIVATE).unwrap();
        layout.release(&did);
        layout.remove(&did).unwrap();
        let (read, cut) = drain(response).await;
        assert_eq!((first + read, cut), (whole, false));
    }

    #[tokio::test]
    async fn an_archive_stream_ends_when_its_lease_runs_out() {
        let (w, _, head, whole) = big_archive_world().await;
        let clock = Arc::new(crate::routes::proxy::tests::TestClock::new());
        let mut state = w.state.clone();
        state.clock = clock.clone();
        state.max_archive_bytes = 64 << 20;
        let url = serve(crate::router(state)).await;
        let until = super::now(clock.as_ref()) + chrono::TimeDelta::minutes(1);
        w.state
            .private
            .layout()
            .unwrap()
            .set_lease(&Did::new_owned(PRIVATE).unwrap(), Some(until));
        let mut response = start_archive(&w, &url, &head).await;
        let first = response.chunk().await.unwrap().unwrap().len();
        clock.advance(120);
        let (read, cut) = tokio::time::timeout(Duration::from_secs(20), drain(response))
            .await
            .expect("the stream outlived its lease");
        let read = first + read;
        assert!(
            cut && read < whole,
            "read {read} of {whole} bytes past the lease"
        );
    }

    fn archive_link(w: &World, edit: impl FnOnce(&mut Value)) -> String {
        let mut claims = w.link_claims(&w.bobbin, ARCHIVE);
        edit(&mut claims);
        w.bobbin.sign(&claims)
    }

    fn archive_route(w: &World) -> Route {
        w.routes().into_iter().find(|r| r.nsid == ARCHIVE).unwrap()
    }

    async fn through_link(w: &World, repo: &str, rev: &str, token: &str) -> Answer {
        let mut params = archive_route(w).on(&[repo]);
        params.iter_mut().find(|(k, _)| *k == "ref").unwrap().1 = rev.to_owned();
        params.push(("token", token.to_owned()));
        w.ask(ARCHIVE, &params, None).await
    }

    #[tokio::test]
    async fn an_archive_link_opens_the_repo_and_ref_it_names_and_is_no_store() {
        let w = world(true).await;
        let link = archive_link(&w, |_| {});
        let answer = through_link(&w, PRIVATE, &w.head, &link).await;
        assert_eq!(answer.status, StatusCode::OK, "{answer:?}");
        assert!(answer.no_store(), "{:?}", answer.headers);
        assert_eq!(answer.headers["content-type"], "application/gzip");
    }

    #[tokio::test]
    async fn an_archive_link_is_missing_for_another_repo_ref_or_a_broken_token() {
        let w = world(true).await;
        let route = archive_route(&w);
        let missing = w.missing(&route).await;
        let other_repo = archive_link(&w, |c| c["repos"] = json!([OTHER_PRIVATE]));
        let other_ref = archive_link(&w, |c| c["ref"] = json!(w.base));
        let no_repo = archive_link(&w, |c| {
            c.as_object_mut().unwrap().remove("repos");
        });
        let no_ref = archive_link(&w, |c| {
            c.as_object_mut().unwrap().remove("ref");
        });
        let expired = archive_link(&w, |c| c["exp"] = json!(now() - 10));
        let other_method = archive_link(&w, |c| c["lxm"] = json!("org.tangled.temp.git.getBlob"));
        let wrong_audience = archive_link(&w, |c| c["aud"] = json!(w.stranger.did));
        let not_listed = w.stranger.sign(&w.link_claims(&w.stranger, ARCHIVE));
        let resigned = sign_with(9, &w.link_claims(&w.bobbin, ARCHIVE));
        let swapped_signature = {
            let good = archive_link(&w, |_| {});
            let other = archive_link(&w, |c| c["ref"] = json!(w.base));
            let signature = other.rsplit('.').next().unwrap();
            let (signed, _) = good.rsplit_once('.').unwrap();
            format!("{signed}.{signature}")
        };
        let swapped_payload = {
            let good = archive_link(&w, |_| {});
            let other = archive_link(&w, |c| c["repos"] = json!([OTHER_PRIVATE]));
            let mut parts: Vec<&str> = good.split('.').collect();
            parts[1] = other.split('.').nth(1).unwrap();
            parts.join(".")
        };
        for (what, link) in [
            ("a link for another repo", other_repo),
            ("a link for another ref", other_ref),
            ("a link with no repo", no_repo),
            ("a link with no ref", no_ref),
            ("an expired link", expired),
            ("a link for another method", other_method),
            ("a link for another audience", wrong_audience),
            ("a link from a service we don't list", not_listed),
            ("a link signed by someone else's key", resigned),
            ("a link with another link's signature", swapped_signature),
            ("a link with another link's payload", swapped_payload),
            (
                "a service token with nothing bound",
                w.bobbin.sign(&w.bobbin.claims(&w.mirror.did, ARCHIVE)),
            ),
            (
                "a service token for the repo but no ref",
                w.token(&w.bobbin, ARCHIVE, PRIVATE),
            ),
            ("garbage", "a.b.c".to_owned()),
        ] {
            let answer = through_link(&w, PRIVATE, &w.head, &link).await;
            assert_eq!(answer, missing, "{what}");
        }
        let link = archive_link(&w, |_| {});
        let answer = through_link(&w, PRIVATE, &w.base, &link).await;
        assert_eq!(answer, missing, "the link's ref isn't the request's");
        let answer = through_link(&w, OTHER_PRIVATE, &w.head, &link).await;
        assert_eq!(answer, missing, "the link's repo isn't the request's");
    }

    #[tokio::test]
    async fn a_link_sent_twice_opens_nothing() {
        let w = world(true).await;
        let route = archive_route(&w);
        let missing = w.missing(&route).await;
        let link = archive_link(&w, |_| {});
        for (what, tokens) in [
            ("the same link twice", [&link, &link]),
            ("a good link, then garbage", [&link, &"a.b.c".to_owned()]),
            ("garbage, then a good link", [&"a.b.c".to_owned(), &link]),
        ] {
            let mut params = route.on(&[PRIVATE]);
            params.extend(tokens.map(|token| ("token", token.clone())));
            assert_eq!(w.ask(ARCHIVE, &params, None).await, missing, "{what}");
        }
    }

    #[tokio::test]
    async fn an_archive_link_lives_on_for_the_skew_but_not_for_a_claim_of_another_time() {
        let w = world(true).await;
        let route = archive_route(&w);
        let missing = w.missing(&route).await;
        let from_the_future = archive_link(&w, |c| {
            c["iat"] = json!(now() + 3_600);
            c["exp"] = json!(now() + 3_660);
        });
        let too_long = archive_link(&w, |c| c["exp"] = json!(now() + 301));
        let long_dead = archive_link(&w, |c| {
            c["iat"] = json!(now() - 200);
            c["exp"] = json!(now() - 100);
        });
        for (what, link) in [
            ("a link issued in the future", from_the_future),
            ("a link that lives 301 seconds", too_long),
            ("a link dead past the skew", long_dead),
        ] {
            let answer = through_link(&w, PRIVATE, &w.head, &link).await;
            assert_eq!(answer, missing, "{what}");
        }
        let just_dead = archive_link(&w, |c| {
            c["iat"] = json!(now() - 90);
            c["exp"] = json!(now() - 30);
        });
        let answer = through_link(&w, PRIVATE, &w.head, &just_dead).await;
        assert_eq!(answer.status, StatusCode::OK, "{answer:?}");
    }

    #[tokio::test]
    async fn a_bearer_scheme_is_read_in_any_case() {
        let w = world(true).await;
        let nsid = "org.tangled.temp.git.listBranches";
        let token = w.token(&w.bobbin, nsid, PRIVATE);
        let url = format!("{}/xrpc/{nsid}?repo={PRIVATE}", w.url);
        let response = reqwest::Client::new()
            .get(url)
            .header(header::AUTHORIZATION, format!("bearer {token}"))
            .send()
            .await
            .unwrap();
        let answer = answer(response).await;
        assert_eq!(answer.status, StatusCode::OK, "{answer:?}");
        assert!(answer.no_store(), "{:?}", answer.headers);
    }

    #[tokio::test]
    async fn a_private_answer_that_fails_is_no_store_too() {
        let w = world(true).await;
        let token = w.token(&w.bobbin, "org.tangled.temp.git.getEntry", PRIVATE);
        let params = [
            ("repo", PRIVATE.to_owned()),
            ("ref", w.head.clone()),
            ("path", "nothing.txt".to_owned()),
        ];
        let answer = w
            .ask("org.tangled.temp.git.getEntry", &params, Some(&token))
            .await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND);
        assert!(answer.no_store(), "{:?}", answer.headers);
    }

    async fn post(w: &World, nsid: &str, body: &Value, push: &str, link: Option<&str>) -> Answer {
        let mut url = reqwest::Url::parse(&format!("{}/xrpc/{nsid}", w.url)).unwrap();
        if let Some(link) = link {
            url.query_pairs_mut().append_pair(names::LINK_PARAM, link);
        }
        let response = reqwest::Client::new()
            .post(url)
            .bearer_auth(push)
            .json(body)
            .send()
            .await
            .unwrap();
        answer(response).await
    }

    // a push token alone never opens a private repo, only a link from a listed service does
    #[tokio::test]
    async fn a_write_to_a_private_repo_answers_like_a_missing_repo() {
        let w = world(true).await;
        let bodies = |repo: &str, source: &str| {
            [
                (
                    "org.tangled.temp.git.deleteBranch",
                    json!({ "repo": repo, "branch": "main" }),
                ),
                (
                    "org.tangled.temp.git.syncFork",
                    json!({ "repo": repo, "source": source, "branch": "main" }),
                ),
                (
                    "sh.tangled.git.mergeCommit",
                    json!({
                        "target": { "repo": repo, "branch": "main", "commit": w.base },
                        "source": { "repo": source, "commit": w.head },
                        "style": "merge",
                    }),
                ),
            ]
        };
        for who in [&w.bobbin, &w.stranger] {
            let token = who.sign(&who.claims(&w.mirror.did, PUSH));
            for ((nsid, private), (_, missing)) in bodies(PRIVATE, PRIVATE)
                .into_iter()
                .zip(bodies(MISSING, MISSING))
            {
                let answer = post(&w, nsid, &private, &token, None).await;
                assert_eq!(
                    answer,
                    post(&w, nsid, &missing, &token, None).await,
                    "{nsid}"
                );
                assert_eq!(answer.status, StatusCode::NOT_FOUND, "{nsid}");
                let body = String::from_utf8_lossy(&answer.body);
                assert!(
                    body.contains("RepoNotFound"),
                    "{nsid} wasn't answered by its route: {body}"
                );
            }
        }
    }

    #[tokio::test]
    async fn a_service_is_missing_a_private_repo_for_a_method_it_does_not_list() {
        let listed = "org.tangled.temp.git.listBranches";
        let w = world_listing(true, &[listed]).await;
        for route in w.routes() {
            let token = w.token(&w.bobbin, route.nsid, PRIVATE);
            let answer = w.ask(route.nsid, &route.on(&[PRIVATE]), Some(&token)).await;
            match route.nsid == listed {
                true => assert_eq!(answer.status, StatusCode::OK, "{}", route.nsid),
                false => assert_eq!(answer, w.missing(&route).await, "{}", route.nsid),
            }
        }
        let link = archive_link(&w, |_| {});
        let answer = through_link(&w, PRIVATE, &w.head, &link).await;
        assert_eq!(
            answer,
            w.missing(&archive_route(&w)).await,
            "a link for a method it doesn't list"
        );
        let push = w.owner.sign(&w.owner.claims(&w.mirror.did, PUSH));
        for (nsid, private, missing) in writes(&w) {
            let link = w.token(&w.bobbin, nsid, PRIVATE);
            let answer = post(&w, nsid, &private, &push, Some(&link)).await;
            assert_eq!(
                answer,
                post(&w, nsid, &missing, &push, None).await,
                "{nsid}"
            );
        }
    }

    // a reader kept past the handler, like one moved into a lazily polled body
    async fn kept_reader(w: &World, touch: bool) -> (bool, Reader) {
        const LIST_BRANCHES: &str = "org.tangled.temp.git.listBranches";
        let (kept, mut readers) = tokio::sync::mpsc::unbounded_channel();
        let handler = move |State(state): State<AppState>, reader: Reader| async move {
            if touch {
                let private = Did::new_owned(PRIVATE).unwrap();
                reader.source(&state, &[&private]).await;
            }
            kept.send(reader).unwrap();
        };
        let router = Router::new()
            .route(&format!("/xrpc/{LIST_BRANCHES}"), get(handler))
            .layer(axum::middleware::from_fn(no_store_private))
            .with_state(w.state.clone());
        let url = serve(router).await;
        let response = reqwest::Client::new()
            .get(format!("{url}/xrpc/{LIST_BRANCHES}"))
            .bearer_auth(w.token(&w.bobbin, LIST_BRANCHES, PRIVATE))
            .send()
            .await
            .unwrap();
        let no_store = response
            .headers()
            .get("cache-control")
            .is_some_and(|value| value == "no-store");
        (no_store, readers.recv().await.unwrap())
    }

    #[tokio::test]
    async fn a_reader_kept_past_its_answer_only_opens_what_the_answer_covered() {
        let w = world(true).await;
        let private = Did::new_owned(PRIVATE).unwrap();

        let (no_store, late) = kept_reader(&w, false).await;
        assert!(!no_store);
        let source = late.source(&w.state, &[&private]).await;
        assert!(
            matches!(source, Source::Public(_)),
            "a late reader was admitted"
        );

        let (no_store, admitted) = kept_reader(&w, true).await;
        assert!(no_store);
        let source = admitted.source(&w.state, &[&private]).await;
        assert!(matches!(source, Source::Private(_)));
    }

    fn git_with(dir: &Path, args: &[&str], input: &[u8]) -> Vec<u8> {
        let mut child = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("run git");
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?} failed");
        out.stdout
    }

    #[derive(Clone)]
    struct Knot {
        root: PathBuf,
        heard: Arc<Mutex<Vec<String>>>,
        read: Arc<Mutex<Vec<String>>>,
    }

    impl Knot {
        fn repo(&self) -> PathBuf {
            self.root.join(PRIVATE)
        }

        fn hear(&self, headers: &HeaderMap) {
            let bearer = headers
                .get(header::AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default();
            self.heard.lock().unwrap().push(bearer.to_owned());
        }
    }

    async fn advertise(
        State(knot): State<Knot>,
        UrlPath(did): UrlPath<String>,
        headers: HeaderMap,
    ) -> impl axum::response::IntoResponse {
        knot.hear(&headers);
        let mut body = b"001f# service=git-receive-pack\n0000".to_vec();
        body.extend(git_with(
            &knot.root.join(did),
            &["receive-pack", "--stateless-rpc", "--advertise-refs", "."],
            b"",
        ));
        let kind = "application/x-git-receive-pack-advertisement";
        ([(header::CONTENT_TYPE, kind)], body)
    }

    async fn receive(
        State(knot): State<Knot>,
        UrlPath(did): UrlPath<String>,
        headers: HeaderMap,
        pack: Bytes,
    ) -> impl axum::response::IntoResponse {
        knot.hear(&headers);
        let report = git_with(
            &knot.root.join(did),
            &["receive-pack", "--stateless-rpc", "."],
            &pack,
        );
        let kind = "application/x-git-receive-pack-result";
        ([(header::CONTENT_TYPE, kind)], report)
    }

    async fn proxied_read(State(knot): State<Knot>, uri: axum::http::Uri) -> axum::Json<Value> {
        knot.read.lock().unwrap().push(uri.path().to_owned());
        axum::Json(json!({ "from": "the knot" }))
    }

    impl World {
        /// returns the knot and the audience a push token for it carries
        async fn knot(&self) -> (Knot, String) {
            let knot = Knot {
                root: self.private_root.with_file_name("knot"),
                heard: Arc::default(),
                read: Arc::default(),
            };
            std::fs::create_dir_all(&knot.root).unwrap();
            let private = self.private_root.join(PRIVATE);
            git(
                &knot.root,
                &["clone", "-q", "--bare", private.to_str().unwrap(), PRIVATE],
            );
            let knot_did = Actor::new("knot", 7).did;
            let url = serve(
                Router::new()
                    .route(
                        "/xrpc/org.tangled.knot.describeKnot",
                        get(move || {
                            let did = knot_did.clone();
                            async move { axum::Json(json!({ "did": did })) }
                        }),
                    )
                    .route("/{did}/info/refs", get(advertise))
                    .route("/{did}/git-receive-pack", axum::routing::post(receive))
                    .fallback(proxied_read)
                    .with_state(knot.clone()),
            )
            .await;
            self.docs.lock().unwrap().insert(
                PRIVATE.to_owned(),
                json!({
                    "@context": ["https://www.w3.org/ns/did/v1"],
                    "id": PRIVATE,
                    "service": [{
                        "id": "#tangled_knot",
                        "type": "TangledKnot",
                        "serviceEndpoint": url,
                    }],
                }),
            );
            let port = url.rsplit(':').next().unwrap();
            (knot, format!("did:web:127.0.0.1%3A{port}"))
        }

        fn branch(&self, name: &str, from: &str, file: &str, text: &str) -> String {
            let work = self.private_root.with_file_name(format!("work-{name}"));
            let private = self.private_root.join(PRIVATE);
            git(
                &self.private_root,
                &[
                    "clone",
                    "-q",
                    private.to_str().unwrap(),
                    work.to_str().unwrap(),
                ],
            );
            git(&work, &["checkout", "-q", "-b", name, from]);
            std::fs::write(work.join(file), text).unwrap();
            git(&work, &["add", "."]);
            git(&work, &["commit", "-q", "-m", name]);
            git(&work, &["push", "-q", "origin", name]);
            git(&work, &["rev-parse", "HEAD"])
        }
    }

    fn merge_body(target: &str, source: &str, onto: &str, commit: &str) -> Value {
        json!({
            "target": { "repo": target, "branch": "main", "commit": onto },
            "source": { "repo": source, "commit": commit },
            "style": "merge",
        })
    }

    fn delete_body(repo: &str, branch: &str) -> Value {
        json!({ "repo": repo, "branch": branch })
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_admitted_merge_and_delete_reach_the_knot_with_the_push_token() {
        let w = world(true).await;
        let feature = w.branch("feature", &w.head, "new.txt", "new\n");
        let (knot, audience) = w.knot().await;
        let push = w.owner.sign(&w.owner.claims(&audience, PUSH));

        let link = w.token(&w.bobbin, MERGE, PRIVATE);
        let merge = merge_body(PRIVATE, PRIVATE, &w.head, &feature);
        let answer = post(&w, MERGE, &merge, &push, Some(&link)).await;
        assert_eq!(answer.status, StatusCode::OK, "{answer:?}");
        assert!(answer.no_store(), "{:?}", answer.headers);
        let tip = git(&knot.repo(), &["rev-parse", "refs/heads/main"]);
        assert_ne!(tip, w.head);
        git(
            &knot.repo(),
            &["merge-base", "--is-ancestor", &feature, &tip],
        );

        let link = w.token(&w.bobbin, DELETE, PRIVATE);
        let delete = delete_body(PRIVATE, "feature");
        let answer = post(&w, DELETE, &delete, &push, Some(&link)).await;
        assert_eq!(answer.status, StatusCode::OK, "{answer:?}");
        assert!(answer.no_store(), "{:?}", answer.headers);
        assert_eq!(git(&knot.repo(), &["branch", "--list", "feature"]), "");

        let heard = knot.heard.lock().unwrap().clone();
        assert!(!heard.is_empty());
        assert!(
            heard
                .iter()
                .all(|bearer| *bearer == format!("Bearer {push}")),
            "{heard:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_push_token_addressed_to_the_repo_reaches_the_knot_and_no_other_does() {
        let w = world(true).await;
        w.branch("feature", &w.head, "new.txt", "new\n");
        let (knot, _) = w.knot().await;
        let delete = delete_body(PRIVATE, "feature");

        let elsewhere = w.owner.sign(&w.owner.claims(OTHER_PRIVATE, PUSH));
        let link = w.token(&w.bobbin, DELETE, PRIVATE);
        let answer = post(&w, DELETE, &delete, &elsewhere, Some(&link)).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{answer:?}");
        assert!(knot.heard.lock().unwrap().is_empty());

        let push = w.owner.sign(&w.owner.claims(PRIVATE, PUSH));
        let link = w.token(&w.bobbin, DELETE, PRIVATE);
        let answer = post(&w, DELETE, &delete, &push, Some(&link)).await;
        assert_eq!(answer.status, StatusCode::OK, "{answer:?}");
        assert_eq!(git(&knot.repo(), &["branch", "--list", "feature"]), "");
        let heard = knot.heard.lock().unwrap().clone();
        assert!(!heard.is_empty());
        assert!(
            heard
                .iter()
                .all(|bearer| *bearer == format!("Bearer {push}")),
            "{heard:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_an_admitted_merge_learns_its_conflicts() {
        let w = world(true).await;
        let clash = w.branch("clash", &w.base, "file.txt", "clash\n");
        let (_knot, audience) = w.knot().await;
        let push = w.owner.sign(&w.owner.claims(&audience, PUSH));
        let missing = merge_body(MISSING, MISSING, &w.head, &clash);
        let missing = post(&w, MERGE, &missing, &push, None).await;

        let merge = merge_body(PRIVATE, PRIVATE, &w.head, &clash);
        assert_eq!(post(&w, MERGE, &merge, &push, None).await, missing);
        let link = w.token(&w.bobbin, MERGE, PRIVATE);
        let answer = post(&w, MERGE, &merge, &push, Some(&link)).await;
        assert_eq!(answer.status, StatusCode::CONFLICT, "{answer:?}");
        assert!(String::from_utf8_lossy(&answer.body).contains("file.txt"));
        assert!(answer.no_store(), "{:?}", answer.headers);

        let not_for_the_knot = w.owner.sign(&w.owner.claims(&w.mirror.did, PUSH));
        let link = w.token(&w.bobbin, MERGE, PRIVATE);
        let answer = post(&w, MERGE, &merge, &not_for_the_knot, Some(&link)).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{answer:?}");
        assert!(!String::from_utf8_lossy(&answer.body).contains("file.txt"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_link_for_a_write_opens_it_only_once() {
        let w = world(true).await;
        let clash = w.branch("clash", &w.base, "file.txt", "clash\n");
        let (_knot, audience) = w.knot().await;
        let push = w.owner.sign(&w.owner.claims(&audience, PUSH));
        let missing = merge_body(MISSING, MISSING, &w.head, &clash);
        let missing = post(&w, MERGE, &missing, &push, None).await;

        let merge = merge_body(PRIVATE, PRIVATE, &w.head, &clash);
        let link = w.token(&w.bobbin, MERGE, PRIVATE);
        let answer = post(&w, MERGE, &merge, &push, Some(&link)).await;
        assert_eq!(answer.status, StatusCode::CONFLICT, "{answer:?}");
        assert_eq!(post(&w, MERGE, &merge, &push, Some(&link)).await, missing);
    }

    fn writes(w: &World) -> [(&'static str, Value, Value); 2] {
        [
            (
                MERGE,
                merge_body(PRIVATE, PRIVATE, &w.base, &w.head),
                merge_body(MISSING, MISSING, &w.base, &w.head),
            ),
            (
                DELETE,
                delete_body(PRIVATE, "main"),
                delete_body(MISSING, "main"),
            ),
        ]
    }

    #[tokio::test]
    async fn a_private_write_is_missing_without_a_link_for_its_repo_and_method() {
        let w = world(true).await;
        let push = w.owner.sign(&w.owner.claims(&w.mirror.did, PUSH));
        for (nsid, private, missing) in writes(&w) {
            let missing = post(&w, nsid, &missing, &push, None).await;
            let other_method = if nsid == MERGE { DELETE } else { MERGE };
            let mut named_ref = w.claims_on(&w.bobbin, nsid, PRIVATE);
            named_ref["ref"] = json!(w.head);
            for (what, link) in [
                (
                    "a link for another write",
                    w.token(&w.bobbin, other_method, PRIVATE),
                ),
                ("a link that names a ref", w.bobbin.sign(&named_ref)),
            ] {
                let answer = post(&w, nsid, &private, &push, Some(&link)).await;
                assert_eq!(answer, missing, "{nsid} with {what}");
            }
        }

        let link = w.token(&w.bobbin, MERGE, PRIVATE);
        for (pair, gone) in [
            ([PRIVATE, PUBLIC], [MISSING, PUBLIC]),
            ([PUBLIC, PRIVATE], [PUBLIC, MISSING]),
        ] {
            let mixed = merge_body(pair[0], pair[1], &w.base, &w.head);
            let answer = post(&w, MERGE, &mixed, &push, Some(&link)).await;
            let gone = merge_body(gone[0], gone[1], &w.base, &w.head);
            assert_eq!(
                answer,
                post(&w, MERGE, &gone, &push, None).await,
                "{pair:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_token_opens_a_private_repo_only_when_its_repos_list_names_it() {
        type Edit = fn(&mut Value);
        const LIST_BRANCHES: &str = "org.tangled.temp.git.listBranches";
        let w = world(true).await;
        let push = w.owner.sign(&w.owner.claims(&w.mirror.did, PUSH));
        let read = Route {
            nsid: LIST_BRANCHES,
            params: vec![("repo", PRIVATE.to_owned())],
        };
        let delete = delete_body(PRIVATE, "main");
        let missing_read = w.missing(&read).await;
        let missing_archive = w.missing(&archive_route(&w)).await;
        let missing_write = post(&w, DELETE, &delete_body(MISSING, "main"), &push, None).await;

        let ask = async |edit: Edit| {
            let mut header = w.claims_on(&w.bobbin, LIST_BRANCHES, PRIVATE);
            edit(&mut header);
            let header = w.bobbin.sign(&header);
            let read = w
                .ask(LIST_BRANCHES, &read.on(&[PRIVATE]), Some(&header))
                .await;
            let archive = through_link(&w, PRIVATE, &w.head, &archive_link(&w, edit)).await;
            let mut write = w.claims_on(&w.bobbin, DELETE, PRIVATE);
            edit(&mut write);
            let write = post(&w, DELETE, &delete, &push, Some(&w.bobbin.sign(&write))).await;
            [read, archive, write]
        };
        let missing = [missing_read, missing_archive, missing_write];

        let refused: [(&str, Edit); 6] = [
            ("no repos", |c| {
                c.as_object_mut().unwrap().remove("repos");
            }),
            ("only the old repo string", |c| {
                c.as_object_mut().unwrap().remove("repos");
                c["repo"] = json!(PRIVATE);
            }),
            ("an empty list", |c| c["repos"] = json!([])),
            ("a list without the repo", |c| {
                c["repos"] = json!([OTHER_PRIVATE])
            }),
            ("a list that isn't all strings", |c| {
                c["repos"] = json!([PRIVATE, 7])
            }),
            ("a list of lists", |c| c["repos"] = json!([[PRIVATE]])),
        ];
        for (what, edit) in refused {
            for (answer, missing) in ask(edit).await.iter().zip(&missing) {
                assert_eq!(answer, missing, "{what}");
            }
        }
        let served: [(&str, Edit); 2] = [
            ("the repo alone", |c| c["repos"] = json!([PRIVATE])),
            ("the repo next to another", |c| {
                c["repos"] = json!([OTHER_PRIVATE, PRIVATE]);
            }),
        ];
        for (what, edit) in served {
            for (answer, missing) in ask(edit).await.iter().zip(&missing) {
                assert_ne!(answer, missing, "{what}");
                assert!(answer.no_store(), "{what}: {:?}", answer.headers);
            }
        }
    }

    #[tokio::test]
    async fn the_listed_methods_are_the_routes_that_take_the_gate() {
        let routes = world(false).await.routes();
        let mut gated: Vec<_> = routes
            .iter()
            .map(|route| route.nsid)
            .chain([MERGE, DELETE])
            .collect();
        gated.sort_unstable();
        let mut listed = GATED.to_vec();
        listed.sort_unstable();
        assert_eq!(gated, listed);
    }

    const OVERVIEW: &[&str] = &[
        "org.tangled.temp.git.getTree",
        "org.tangled.temp.git.listCommitsByRef",
        "org.tangled.temp.git.getRef",
        "org.tangled.temp.git.listBranches",
        "org.tangled.temp.git.listTags",
        "org.tangled.temp.git.getBlob",
    ];

    #[tokio::test]
    async fn a_page_of_private_reads_fetches_the_issuers_key_once() {
        let w = world(true).await;
        let routes = w.routes();
        let reads = OVERVIEW.iter().map(|nsid| {
            let route = routes.iter().find(|route| route.nsid == *nsid).unwrap();
            let token = w.token(&w.bobbin, nsid, PRIVATE);
            let w = &w;
            async move { w.ask(nsid, &route.on(&[PRIVATE]), Some(&token)).await }
        });
        for answer in futures::future::join_all(reads).await {
            assert_eq!(answer.status, StatusCode::OK, "{answer:?}");
        }
        assert_eq!(w.plc_lookups.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_rotated_key_costs_one_refetch_and_a_forged_one_none() {
        let w = world(true).await;
        let clock = Arc::new(crate::routes::proxy::tests::TestClock::new());
        let mut state = w.state.clone();
        state.clock = clock.clone();
        let url = serve(crate::router(state)).await;
        let tree = "org.tangled.temp.git.getTree";
        let params = w
            .routes()
            .into_iter()
            .find(|r| r.nsid == tree)
            .unwrap()
            .on(&[PRIVATE]);
        let ask = |token: String| {
            let url = reqwest::Url::parse_with_params(&format!("{url}/xrpc/{tree}"), &params);
            async move {
                let request = reqwest::Client::new().get(url.unwrap()).bearer_auth(token);
                request.send().await.unwrap().status()
            }
        };
        let forged = || sign_with(9, &w.claims_on(&w.bobbin, tree, PRIVATE));
        let lookups = || w.plc_lookups.load(Ordering::SeqCst);

        assert_eq!(ask(w.token(&w.bobbin, tree, PRIVATE)).await, StatusCode::OK);
        assert_eq!(ask(forged()).await, StatusCode::NOT_FOUND);
        assert_eq!(lookups(), 1, "a bad signature just after a fetch refetched");

        let rotated = Actor::new("bobbin", 12);
        let document = rotated.signer.did_document();
        w.docs.lock().unwrap().insert(rotated.did.clone(), document);
        let wait = crate::issuer_keys::REFETCH_AFTER.as_secs();
        clock.advance(wait);
        assert_eq!(
            ask(w.token(&rotated, tree, PRIVATE)).await,
            StatusCode::NOT_FOUND
        );
        assert_eq!(lookups(), 1);

        clock.advance_monotonic(wait);
        assert_eq!(ask(w.token(&rotated, tree, PRIVATE)).await, StatusCode::OK);
        assert_eq!(lookups(), 2);
        for _ in 0..3 {
            assert_eq!(ask(forged()).await, StatusCode::NOT_FOUND);
        }
        let old = w.token(&w.bobbin, tree, PRIVATE);
        assert_eq!(ask(old).await, StatusCode::NOT_FOUND);
        assert_eq!(lookups(), 2, "bad signatures refetched within the window");
    }
}
