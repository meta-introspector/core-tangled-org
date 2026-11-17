//! a private repo only opens through a `Reader`, nothing else can reach the private layout

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use axum::extract::{FromRequestParts, MatchedPath, Query, Request};
use axum::http::HeaderValue;
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL};
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::Response;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jacquard_common::service_auth::{parse_jwt, verify_signature};
use jacquard_common::types::did::Did;
use knotmirror_git::layout::{Layout, PrivateLayout};
use knotmirror_git::scratch::TempRepository;
use serde_json::Value;
use tangled_axum::atproto::{AtprotoService as _, ClaimsPolicy, resolve_signing_key};

use crate::AppState;
use crate::error::XrpcError;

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
    "sh.tangled.git.temp2.getBlame",
    "sh.tangled.git.temp2.getDiff",
    "sh.tangled.git.temp2.getInterdiff",
    "sh.tangled.git.temp2.mergeCheck",
    "sh.tangled.repo.listCobVersions",
];
const WRITES: &[&str] = &[
    "org.tangled.temp.git.deleteBranch",
    "sh.tangled.git.mergeCommit",
];
const LINK_TOKEN_PARAM: &str = "token";

#[derive(Clone, Default)]
pub(crate) struct PrivateRepos(Option<Arc<PrivateLayout>>);

impl PrivateRepos {
    pub(crate) fn new(layout: PrivateLayout) -> Self {
        Self(Some(Arc::new(layout)))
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

pub(crate) enum Source<'a> {
    Public(&'a Layout),
    Private(&'a PrivateLayout),
}

fn not_found(detail: impl ToString) -> XrpcError {
    XrpcError::RepoNotFound {
        detail: detail.to_string(),
    }
}

impl Source<'_> {
    pub(crate) fn repo_path(&self, repo: &Did) -> PathBuf {
        match self {
            Self::Public(layout) => layout.repo_path(repo),
            Self::Private(layout) => layout.repo_path(repo),
        }
    }

    pub(crate) fn open(&self, repo: &Did) -> Result<gix::Repository, XrpcError> {
        match self {
            Self::Public(layout) => layout.open(repo),
            Self::Private(layout) => layout.open(repo),
        }
        .map_err(not_found)
    }

    pub(crate) fn open_capped(&self, repo: &Did, limit: u64) -> Result<gix::Repository, XrpcError> {
        gix::open_opts(
            self.repo_path(repo),
            gix::open::Options::default()
                .config_overrides([format!("gitoxide.objects.allocLimit={limit}")]),
        )
        .map_err(not_found)
    }

    pub(crate) fn open_scratch(&self, repos: &[&Did]) -> Result<TempRepository, XrpcError> {
        match (self, repos) {
            (Self::Public(layout), _) => Ok(layout.open_scratch(repos)?),
            (Self::Private(layout), [repo, rest @ ..])
                if rest.iter().all(|other| other == repo) =>
            {
                Ok(layout.open_scratch(repo)?)
            }
            (Self::Private(_), _) => Err(not_found("no such repo")),
        }
    }

    pub(crate) fn open_repos(&self, repos: &[&Did]) -> Result<Repo, XrpcError> {
        let span = tracing::Span::current();
        match (self, repos) {
            (_, [repo]) => {
                span.record("repo", repo.as_str());
                self.open(repo).map(Repo::Plain)
            }
            (Self::Private(_), [repo, other]) if repo == other => {
                span.record("repo", repo.as_str());
                self.open(repo).map(Repo::Plain)
            }
            // the gate never gives a private source two different repos
            (Self::Private(_), _) => Err(not_found("no such repo")),
            (Self::Public(layout), [repo, other]) => {
                span.record("repo", repo.as_str());
                span.record("base_repo", other.as_str());
                Ok(Repo::Scratch(layout.open_scratch(&[*repo, *other])?))
            }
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

/// tokens are only checked once a private repo is asked for, public reads skip it
pub(crate) struct Reader {
    method: Option<String>,
    bearer: Option<String>,
    link: Option<String>,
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
        let bearer = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .map(str::to_owned);
        let link = Query::<Vec<(String, String)>>::try_from_uri(&parts.uri)
            .ok()
            .and_then(|Query(pairs)| {
                pairs
                    .into_iter()
                    .find_map(|(name, value)| (name == LINK_TOKEN_PARAM).then_some(value))
            });
        Ok(Self {
            method,
            bearer,
            link,
            touched: parts.extensions.get::<Touched>().cloned(),
        })
    }
}

impl Reader {
    pub(crate) async fn source<'a>(&self, state: &'a AppState, repos: &[&Did]) -> Source<'a> {
        self.source_at(state, repos, None).await
    }

    /// an archive link is only tried with a rev, and must name that rev. a write link names none
    pub(crate) async fn source_at<'a>(
        &self,
        state: &'a AppState,
        repos: &[&Did],
        rev: Option<&str>,
    ) -> Source<'a> {
        // a mixed pair reads from the public layout, where a private repo is missing
        let private = match (repos, state.private.layout()) {
            ([repo, rest @ ..], Some(private))
                if rest.iter().all(|other| other == repo) && private.repo_path(repo).exists() =>
            {
                Some((*repo, private))
            }
            _ => None,
        };
        let Some((repo, private)) = private else {
            return Source::Public(&state.layout);
        };
        match self.admitted(state, repo, rev).await {
            Some(touched) if touched.touch() => Source::Private(private),
            _ => Source::Public(&state.layout),
        }
    }

    // nobody gets in without the marker, because the answer couldn't be made no-store
    async fn admitted(&self, state: &AppState, repo: &Did, rev: Option<&str>) -> Option<&Touched> {
        let (method, touched) = self.method.as_deref().zip(self.touched.as_ref())?;
        let header = self.bearer.as_deref().map(|token| (token, false));
        let link = self
            .link
            .as_deref()
            .filter(|_| match method {
                GET_ARCHIVE => rev.is_some(),
                _ => WRITES.contains(&method),
            })
            .map(|token| (token, method == GET_ARCHIVE));
        for (token, needs_ref) in header.into_iter().chain(link) {
            if accepts(state, token, needs_ref, method, repo, rev).await {
                return Some(touched);
            }
        }
        None
    }
}

// cheap checks go first because a stranger's token shouldn't make us resolve a did
async fn accepts(
    state: &AppState,
    token: &str,
    needs_ref: bool,
    method: &str,
    repo: &Did,
    rev: Option<&str>,
) -> bool {
    let Ok(parsed) = parse_jwt(token) else {
        return false;
    };
    let claims = parsed.claims();
    let listed = state
        .proxy
        .as_deref()
        .is_some_and(|proxy| proxy.allows(claims.iss.as_str(), method));
    let for_method = claims
        .lxm
        .as_ref()
        .is_some_and(|lxm| lxm.as_str() == method);
    if !listed || !for_method || !names(token, needs_ref, repo, rev) {
        return false;
    }
    let Ok(key) = resolve_signing_key(state.resolver(), &claims.iss).await else {
        return false;
    };
    verify_signature(&parsed, &key).is_ok()
        && ClaimsPolicy::from(&state.service_auth)
            .check(claims, state.clock.now_unix_micros())
            .await
            .is_ok()
}

// an archive link has to name the ref and a write link can't. a header token may leave it out
fn names(token: &str, needs_ref: bool, repo: &Did, rev: Option<&str>) -> bool {
    let payload: Option<Value> = token
        .split('.')
        .nth(1)
        .and_then(|payload| URL_SAFE_NO_PAD.decode(payload).ok())
        .and_then(|payload| serde_json::from_slice(&payload).ok());
    let Some(payload) = payload else {
        return false;
    };
    let claim = |name: &str| payload.get(name).map(|value| value.as_str());
    let ref_agrees = match claim("ref") {
        Some(claimed) => claimed.is_some() && claimed == rev,
        None => !needs_ref,
    };
    let repos = payload
        .get("repos")
        .and_then(Value::as_array)
        .and_then(|repos| repos.iter().map(Value::as_str).collect::<Option<Vec<_>>>());
    repos.is_some_and(|repos| repos.contains(&repo.as_str())) && ref_agrees
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};
    use std::io::Write as _;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    use axum::Router;
    use axum::body::Bytes;
    use axum::extract::{Path as UrlPath, State};
    use axum::http::{HeaderMap, StatusCode, header};
    use axum::routing::get;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use bobbin_runtime::{OsEntropy, ReqwestHttp, SystemClock};
    use jacquard_axum::service_auth::ServiceAuthConfig;
    use jacquard_common::deps::fluent_uri::Uri as BaseUri;
    use jacquard_common::types::nsid::Nsid;
    use jacquard_identity::JacquardResolver;
    use jacquard_identity::resolver::PlcSource;
    use k256::ecdsa::{Signature, SigningKey, signature::Signer as _};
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
        let key = SigningKey::from_slice(&[seed; 32]).unwrap();
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256K","typ":"JWT"}"#),
            URL_SAFE_NO_PAD.encode(claims.to_string()),
        );
        let signature: Signature = key.sign(input.as_bytes());
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()))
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
        private_root: PathBuf,
        base: String,
        head: String,
        _root: tempfile::TempDir,
    }

    async fn world(with_private_root: bool) -> World {
        world_listing(with_private_root, GATED).await
    }

    async fn world_listing(with_private_root: bool, listed: &[&str]) -> World {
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
        let plc_url = serve(
            Router::new()
                .route(
                    "/{did}",
                    get(
                        |State(docs): State<Arc<Mutex<HashMap<String, Value>>>>,
                         UrlPath(did): UrlPath<String>| async move {
                            docs.lock()
                                .unwrap()
                                .get(&did)
                                .cloned()
                                .map(axum::Json)
                                .ok_or(StatusCode::NOT_FOUND)
                        },
                    ),
                )
                .with_state(docs.clone()),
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
        // there's no database, and the short timeout makes a route that reads one fail fast
        let pool = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_millis(10))
            .connect_lazy("postgres://localhost/unused")
            .unwrap();
        let state = AppState::new(
            knotmirror_db::Db::from_pool(pool),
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
                notify: Vec::new(),
                lxm: listed.iter().map(|m| Nsid::new_owned(m).unwrap()).collect(),
            }],
            None,
            http,
        )
        .unwrap();
        let state = match with_private_root {
            true => state.with_private(PrivateLayout::new(private_root.clone())),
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
                    &[("repo", PRIVATE), ("ref", "main")],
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
                    &[("repo", PRIVATE), ("ref", "main"), ("path", "file.txt")],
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
                route("org.tangled.temp.git.listCommits", &[("repos", PRIVATE)]),
                route(
                    "org.tangled.temp.git.listCommitsByRef",
                    &[("repo", PRIVATE), ("ranges", "main")],
                ),
                route(
                    "org.tangled.temp.repo.listRecordOrigins",
                    &[("repo", PRIVATE), ("collection", &social)],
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
    async fn a_private_repo_is_missing_to_everyone_but_a_service_with_the_method() {
        let w = world(true).await;
        for route in w.routes() {
            let nsid = route.nsid;
            let missing = w.missing(&route).await;
            assert_eq!(missing.status, StatusCode::NOT_FOUND, "{nsid}: {missing:?}");
            let params = route.on(&[PRIVATE]);

            let other_method = match nsid {
                "org.tangled.temp.git.listBranches" => "org.tangled.temp.git.getTree",
                _ => "org.tangled.temp.git.listBranches",
            };
            let on_private = |edit: &dyn Fn(&mut Value)| {
                let mut claims = w.claims_on(&w.bobbin, nsid, PRIVATE);
                edit(&mut claims);
                w.bobbin.sign(&claims)
            };
            let wrong_audience = on_private(&|c| c["aud"] = json!(w.stranger.did));
            let expired = on_private(&|c| c["exp"] = json!(now() - 10));
            let no_method = on_private(&|c| {
                c.as_object_mut().unwrap().remove("lxm");
            });
            let no_repo = on_private(&|c| {
                c.as_object_mut().unwrap().remove("repos");
            });
            let other_repo = on_private(&|c| c["repos"] = json!([OTHER_PRIVATE]));
            let public_repo = on_private(&|c| c["repos"] = json!([PUBLIC]));
            let repos_not_a_list = on_private(&|c| c["repos"] = json!(PRIVATE));
            let forged = sign_with(9, &w.claims_on(&w.bobbin, nsid, PRIVATE));
            for (who, token) in [
                ("no token", None),
                ("a stranger", Some(w.token(&w.stranger, nsid, PRIVATE))),
                ("the mirror itself", Some(w.token(&w.mirror, nsid, PRIVATE))),
                (
                    "another method",
                    Some(w.token(&w.bobbin, other_method, PRIVATE)),
                ),
                ("another audience", Some(wrong_audience)),
                ("expired", Some(expired)),
                ("no method", Some(no_method)),
                ("someone else's key", Some(forged)),
                ("no repo", Some(no_repo)),
                ("another private repo", Some(other_repo)),
                ("a public repo", Some(public_repo)),
                ("repos that isn't a list", Some(repos_not_a_list)),
                (
                    "nothing bound",
                    Some(w.bobbin.sign(&w.bobbin.claims(&w.mirror.did, nsid))),
                ),
            ] {
                let answer = w.ask(nsid, &params, token.as_deref()).await;
                assert_eq!(answer, missing, "{nsid} for {who}");
            }

            let link = w.bobbin.sign(&w.link_claims(&w.bobbin, nsid));
            let mut linked = params.clone();
            linked.push(("token", link));
            if nsid != ARCHIVE {
                let answer = w.ask(nsid, &linked, None).await;
                assert_eq!(answer, missing, "{nsid} through a token in the url");
            }

            let token = w.token(&w.bobbin, nsid, PRIVATE);
            let answer = w.ask(nsid, &params, Some(&token)).await;
            assert!(answer.no_store(), "{nsid}: {:?}", answer.headers);
            assert_ne!(answer, missing, "{nsid} should be open to the service");
            assert!(
                !String::from_utf8_lossy(&answer.body).contains("repository not found"),
                "{nsid}"
            );

            let elsewhere = route.on(&[OTHER_PRIVATE]);
            if elsewhere != params {
                let answer = w.ask(nsid, &elsewhere, Some(&token)).await;
                assert_eq!(answer, missing, "{nsid} with a token for another repo");
            }
        }
    }

    #[tokio::test]
    async fn the_routes_that_read_git_open_for_the_service() {
        let w = world(true).await;
        let cob = [
            "org.tangled.temp.repo.listRecordOrigins",
            "sh.tangled.repo.listCobVersions",
        ];
        for route in w.routes().iter().filter(|r| !cob.contains(&r.nsid)) {
            let token = w.token(&w.bobbin, route.nsid, PRIVATE);
            let answer = w.ask(route.nsid, &route.on(&[PRIVATE]), Some(&token)).await;
            assert_eq!(
                answer.status,
                StatusCode::OK,
                "{}: {:?}",
                route.nsid,
                answer
            );
        }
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

    #[tokio::test]
    async fn language_stats_stay_public_only() {
        let w = world(true).await;
        let nsid = "sh.tangled.git.temp.listLanguages";
        let route = Route {
            nsid,
            params: vec![("repo", PRIVATE.to_owned())],
        };
        let token = w.token(&w.bobbin, nsid, PRIVATE);
        let answer = w.ask(nsid, &route.on(&[PRIVATE]), Some(&token)).await;
        assert_eq!(answer, w.missing(&route).await);
    }

    async fn post(w: &World, nsid: &str, body: &Value, push: &str, link: Option<&str>) -> Answer {
        let mut url = reqwest::Url::parse(&format!("{}/xrpc/{nsid}", w.url)).unwrap();
        if let Some(link) = link {
            url.query_pairs_mut().append_pair(LINK_TOKEN_PARAM, link);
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
    }

    #[tokio::test]
    async fn a_service_that_lists_the_archive_may_use_its_links() {
        let w = world_listing(true, &[ARCHIVE]).await;
        let link = archive_link(&w, |_| {});
        let answer = through_link(&w, PRIVATE, &w.head, &link).await;
        assert_eq!(answer.status, StatusCode::OK, "{answer:?}");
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

    /// a knot that takes pushes into its own copy of each repo and keeps the bearer it was sent
    #[derive(Clone)]
    struct Knot {
        root: PathBuf,
        heard: Arc<Mutex<Vec<String>>>,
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

    impl World {
        /// returns the knot and the audience a push token for it carries
        async fn knot(&self) -> (Knot, String) {
            let knot = Knot {
                root: self.private_root.with_file_name("knot"),
                heard: Arc::default(),
            };
            std::fs::create_dir_all(&knot.root).unwrap();
            let private = self.private_root.join(PRIVATE);
            git(
                &knot.root,
                &["clone", "-q", "--bare", private.to_str().unwrap(), PRIVATE],
            );
            let url = serve(
                Router::new()
                    .route("/{did}/info/refs", get(advertise))
                    .route("/{did}/git-receive-pack", axum::routing::post(receive))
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
        let answer = post(&w, MERGE, &merge, &not_for_the_knot, Some(&link)).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{answer:?}");
        assert!(!String::from_utf8_lossy(&answer.body).contains("file.txt"));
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
            assert_eq!(missing.status, StatusCode::NOT_FOUND, "{nsid}");
            let other_method = if nsid == MERGE { DELETE } else { MERGE };
            let edited = |edit: &dyn Fn(&mut Value)| {
                let mut claims = w.claims_on(&w.bobbin, nsid, PRIVATE);
                edit(&mut claims);
                w.bobbin.sign(&claims)
            };
            for (what, link) in [
                ("no link", None),
                (
                    "a stranger's link",
                    Some(w.token(&w.stranger, nsid, PRIVATE)),
                ),
                (
                    "the mirror's own link",
                    Some(w.token(&w.mirror, nsid, PRIVATE)),
                ),
                (
                    "a link for another write",
                    Some(w.token(&w.bobbin, other_method, PRIVATE)),
                ),
                (
                    "a link for a read",
                    Some(w.token(&w.bobbin, "org.tangled.temp.git.getTree", PRIVATE)),
                ),
                (
                    "a link for another audience",
                    Some(edited(&|c| c["aud"] = json!(w.stranger.did))),
                ),
                (
                    "an expired link",
                    Some(edited(&|c| c["exp"] = json!(now() - 10))),
                ),
                (
                    "a link with no method",
                    Some(edited(&|c| {
                        c.as_object_mut().unwrap().remove("lxm");
                    })),
                ),
                (
                    "a link signed by someone else's key",
                    Some(sign_with(9, &w.claims_on(&w.bobbin, nsid, PRIVATE))),
                ),
                (
                    "a link with no repo",
                    Some(edited(&|c| {
                        c.as_object_mut().unwrap().remove("repos");
                    })),
                ),
                (
                    "a link for another private repo",
                    Some(edited(&|c| c["repos"] = json!([OTHER_PRIVATE]))),
                ),
                (
                    "a link for a public repo",
                    Some(edited(&|c| c["repos"] = json!([PUBLIC]))),
                ),
                (
                    "a link whose repos isn't a list",
                    Some(edited(&|c| c["repos"] = json!(PRIVATE))),
                ),
                (
                    "a link that names a ref",
                    Some(edited(&|c| c["ref"] = json!(w.head))),
                ),
                ("garbage", Some("a.b.c".to_owned())),
            ] {
                let answer = post(&w, nsid, &private, &push, link.as_deref()).await;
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
    async fn a_service_that_does_not_list_a_write_cannot_open_a_private_repo_for_it() {
        let w = world_listing(true, &["org.tangled.temp.git.listBranches"]).await;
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
}
