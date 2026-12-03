use std::sync::{Arc, OnceLock};

use axum::extract::{FromRequestParts, MatchedPath};
use axum::http::HeaderMap;
use axum::http::request::Parts;
use bobbin_edge_index::{ParsedCid, Watch};
use bobbin_languages::LanguageIndex;
use bobbin_resolver::{HydrantError, IdentityResolveError, IdentityResolver, MiniDoc};
use bobbin_runtime::visibility::Visibility;
use bobbin_space_sync::{Admission, LanguageSizes, PrivateFork, PrivateHit, PrivateReader};
use jacquard_axum::service_auth::{ReplayKey, ServiceAuth as _};
use jacquard_common::DefaultStr;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::{AtUri, DidService};
use service_jwt::{Audience, Checks, JtiRule, MethodRule, bearer_of};
use tangled_axum::atproto::resolve_signing_key;
use url::{Position, Url};

use crate::copy::PrivateCopy;
use crate::{AppState, XrpcError, viewer};

const PUSH_LXM: &str = "org.tangled.git.receivePack";

#[derive(Clone, Debug)]
pub(crate) struct Verified(Did<DefaultStr>);

impl Verified {
    pub(crate) fn did(&self) -> &Did<DefaultStr> {
        &self.0
    }
}

pub(crate) fn signed_viewer(state: &AppState, token: &str) -> Option<Verified> {
    let now = state.clock.now_unix_micros().raw() / 1_000_000;
    state.signer.as_deref()?.viewer(token, now).map(Verified)
}

pub(crate) async fn pusher(
    state: &AppState,
    headers: &HeaderMap,
    repos: &[Did<DefaultStr>],
) -> Option<Verified> {
    let token = bearer_of(headers)?.ok()?;
    let now = i64::try_from(state.clock.now_unix_micros().raw() / 1_000_000).ok()?;
    Checks::new(Audience::Skip, MethodRule::Is(PUSH_LXM))
        .check(&token, now)
        .ok()?;
    let iss = Did::new_owned(&token.unverified().iss).ok()?;
    let key = resolve_signing_key(&*state.directory, &iss).await.ok()?;
    token.verify(&key).ok()?;
    // check audience after `verify` or `aimed_at_home` timing leaks private repos
    let aimed = |audience: &str| {
        let audience = audience.split_once('#').map_or(audience, |(did, _)| did);
        repos
            .iter()
            .all(|repo| audience == repo.as_str() || state.private.aimed_at_home(repo, audience))
    };
    Checks::new(Audience::Matches(&aimed), MethodRule::Is(PUSH_LXM))
        .check(&token, now)
        .ok()?;
    Some(Verified(iss))
}

#[derive(Clone, Default)]
pub(crate) struct Private(PrivateReader);

/// a repo the viewer got past the private gate for. only `Private::admit` makes one
pub(crate) struct Admitted(Home);

enum Home {
    Public(Did<DefaultStr>),
    Private {
        home: Url,
        doc: Option<Arc<MiniDoc>>,
        languages: Option<LanguageSizes>,
    },
}

impl Admitted {
    pub(crate) fn private(&self) -> bool {
        matches!(self.0, Home::Private { .. })
    }

    pub(crate) fn primary_language(&self, public: &LanguageIndex) -> Option<SmolStr> {
        match &self.0 {
            Home::Public(repo) => public.primary(repo).map(|language| language.name),
            Home::Private { languages, .. } => {
                languages.as_ref()?.first().map(|(name, _)| name.clone())
            }
        }
    }

    pub(crate) fn map_languages<T>(
        &self,
        public: &LanguageIndex,
        mut map: impl FnMut(SmolStr, i64) -> T,
    ) -> Option<Vec<T>> {
        Some(match &self.0 {
            Home::Public(repo) => public
                .languages(repo)?
                .into_iter()
                .map(|(language, size)| map(language.name, size))
                .collect(),
            Home::Private { languages, .. } => languages
                .as_ref()?
                .iter()
                .map(|(name, size)| map(name.clone(), *size))
                .collect(),
        })
    }

    /// a private repo's knot is the home space sync verified, hydrant never hears of it
    pub(crate) async fn knot(
        &self,
        identity: &IdentityResolver,
    ) -> Result<Option<String>, HydrantError> {
        match &self.0 {
            Home::Public(repo) => identity.resolve_repo_knot(repo).await,
            Home::Private { home, .. } => Ok(Some(
                home[Position::BeforeHost..Position::AfterPort].to_owned(),
            )),
        }
    }

    pub(crate) async fn minidoc(
        &self,
        identity: &IdentityResolver,
    ) -> Result<MiniDoc, IdentityResolveError> {
        match &self.0 {
            Home::Public(repo) => {
                identity
                    .resolve_minidoc(&AtIdentifier::Did(repo.clone()))
                    .await
            }
            Home::Private { .. } => self.cached_minidoc(identity),
        }
    }

    pub(crate) fn cached_minidoc(
        &self,
        identity: &IdentityResolver,
    ) -> Result<MiniDoc, IdentityResolveError> {
        match &self.0 {
            Home::Public(repo) => identity.get_by_did(repo),
            Home::Private { doc, .. } => doc
                .as_deref()
                .cloned()
                .ok_or(IdentityResolveError::NotFound),
        }
    }
}

impl Private {
    pub(crate) fn new(reader: PrivateReader) -> Self {
        Self(reader)
    }

    pub(crate) fn permits(&self, repo: &Did<DefaultStr>, viewer: Option<&Verified>) -> bool {
        mark_private_if(self.0.permits(repo, viewer.map(Verified::did)))
    }

    pub(crate) fn refuses(&self, repo: &Did<DefaultStr>, viewer: Option<&Verified>) -> bool {
        mark_private_if(self.0.refuses(repo, viewer.map(Verified::did)))
    }

    /// `None` when the repo is private and the viewer isn't one of its members
    pub(crate) fn admit(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Verified>,
    ) -> Option<Admitted> {
        match self.0.admission(repo, viewer.map(Verified::did)) {
            Admission::Public => Some(Admitted(Home::Public(repo.clone()))),
            Admission::Member {
                home,
                doc,
                languages,
            } => {
                mark_private_if(true);
                Some(Admitted(Home::Private {
                    home,
                    doc,
                    languages,
                }))
            }
            Admission::Refused => {
                mark_private_if(true);
                None
            }
        }
    }

    pub(crate) fn has_pending_bootstraps(&self) -> bool {
        self.0.has_pending_bootstraps()
    }

    pub(crate) async fn wait_for_bootstraps(&self) {
        self.0.wait_for_bootstraps().await;
    }

    pub(crate) fn contains(&self, repo: &Did<DefaultStr>) -> bool {
        self.0.contains(repo)
    }

    pub(crate) fn resolve(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Verified>,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
    ) -> Option<PrivateHit> {
        mark_private(
            self.0
                .resolve(repo, viewer.map(Verified::did), collection, rkey),
        )
    }

    pub(crate) fn owned_by(
        &self,
        viewer: Option<&Verified>,
        owner: &Did<DefaultStr>,
    ) -> Vec<Did<DefaultStr>> {
        let repos = viewer.map_or_else(Vec::new, |viewer| self.0.owned_by(viewer.did(), owner));
        mark_private_if(!repos.is_empty());
        repos
    }

    pub(crate) fn shared_with(
        &self,
        viewer: Option<&Verified>,
        subject: &Did<DefaultStr>,
    ) -> Vec<Did<DefaultStr>> {
        let repos =
            viewer.map_or_else(Vec::new, |viewer| self.0.shared_with(viewer.did(), subject));
        mark_private_if(!repos.is_empty());
        repos
    }

    pub(crate) fn forks_of(&self, viewer: &Verified, source: &Did<DefaultStr>) -> Vec<PrivateFork> {
        let repos = self.0.forks_of(viewer.did(), source);
        mark_private_if(!repos.is_empty());
        repos
    }

    /// whether `audience` names the repo's home knot, always true for a repo that isn't private
    pub(crate) fn aimed_at_home(&self, repo: &Did<DefaultStr>, audience: &str) -> bool {
        self.home_did(repo)
            .is_none_or(|home| audience.eq_ignore_ascii_case(&home))
    }

    fn home_did(&self, repo: &Did<DefaultStr>) -> Option<String> {
        let origin = self.0.origin(repo)?;
        let host = origin.host_str()?;
        Some(match origin.port() {
            Some(port) => format!("did:web:{host}%3A{port}"),
            None => format!("did:web:{host}"),
        })
    }

    pub(crate) fn repo_by_name(
        &self,
        owner: &Did<DefaultStr>,
        slug: &str,
        viewer: Option<&Verified>,
    ) -> Option<Did<DefaultStr>> {
        mark_private(self.0.repo_by_name(owner, slug, viewer.map(Verified::did)))
    }

    pub(crate) fn copy(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Verified>,
    ) -> Option<Arc<PrivateCopy>> {
        mark_private(
            self.0
                .derived(repo, viewer.map(Verified::did), PrivateCopy::new),
        )
    }

    pub(crate) fn watch(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Verified>,
        uri: &AtUri<DefaultStr>,
        cid: Option<ParsedCid>,
    ) -> Option<Watch> {
        mark_private(self.0.watch(repo, viewer.map(Verified::did), uri, cid))
    }

    pub(crate) async fn settles(&self, repo: &Did<DefaultStr>, viewer: Option<&Verified>) -> bool {
        self.0.settles(repo, viewer.map(Verified::did)).await
    }

    pub(crate) async fn updated(&self, repo: &Did<DefaultStr>, viewer: &Did<DefaultStr>) {
        self.0.updated(repo, viewer).await
    }
}

fn mark_private<T>(result: Option<T>) -> Option<T> {
    mark_private_if(result.is_some());
    result
}

fn mark_private_if(known: bool) -> bool {
    if known {
        Visibility::Private.resolve();
    }
    known
}

/// the caller, if there is one. a token made for another method is refused the same way as one
/// made for another audience
pub(crate) struct OptionalAuth(pub(crate) Option<Viewer>);

pub(crate) enum Viewer {
    Service(Verified),
    /// from `x-tangled-viewer` or bobbin's cookie, never next to an authorization header
    Token(Verified),
}

impl Viewer {
    pub(crate) fn did(&self) -> Did<&str> {
        self.verified_ref().did().borrow()
    }

    pub(crate) fn verified(&self) -> Verified {
        self.verified_ref().clone()
    }

    fn verified_ref(&self) -> &Verified {
        match self {
            Self::Service(viewer) | Self::Token(viewer) => viewer,
        }
    }
}

/// the caller, whose token has to be for this route
pub(crate) struct Auth(pub(crate) Verified);

impl FromRequestParts<AppState> for OptionalAuth {
    type Rejection = XrpcError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let viewer = match service_auth(parts, state).await? {
            Some(caller) => Viewer::Service(caller),
            None => match viewer::named(&parts.method, &parts.headers, state) {
                Some(viewer) => Viewer::Token(viewer),
                None => return Ok(Self(None)),
            },
        };
        Ok(Self(Some(viewer)))
    }
}

impl FromRequestParts<AppState> for Auth {
    type Rejection = XrpcError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let caller = service_auth(parts, state)
            .await?
            .ok_or_else(|| refused("missing Authorization header"))?;
        Ok(Self(caller))
    }
}

fn refused(why: impl std::fmt::Display) -> XrpcError {
    XrpcError::AuthRequired(why.to_string())
}

/// the verified caller is kept on the request because a retry would fail the jti replay check
#[derive(Clone, Default)]
pub(crate) struct Memo(Arc<OnceLock<Verified>>);

// only a missing header reads as anonymous, a broken one is refused
async fn service_auth(parts: &Parts, state: &AppState) -> Result<Option<Verified>, XrpcError> {
    let Some(bearer) = bearer_of(&parts.headers) else {
        return Ok(None);
    };
    let memo = parts.extensions.get::<Memo>();
    if let Some(caller) = memo.and_then(|memo| memo.0.get()) {
        return Ok(Some(caller.clone()));
    }
    let token = bearer.map_err(refused)?;
    let route = parts
        .extensions
        .get::<MatchedPath>()
        .and_then(|path| path.as_str().strip_prefix("/xrpc/"))
        .and_then(|route| Nsid::<DefaultStr>::new_owned(route).ok())
        .ok_or_else(|| refused("not an xrpc route"))?;
    let config = &state.service_auth_config;
    let services: Vec<&str> = config
        .allowed_services()
        .iter()
        .map(|s| s.as_str())
        .collect();
    let service = config.service_did();
    let now = i64::try_from(state.clock.now_unix_micros().raw() / 1_000_000).unwrap_or(i64::MAX);
    let audience = Audience::Exact {
        did: service.as_str(),
        services: &services,
    };
    let checks = Checks {
        jti: JtiRule::Required,
        ..Checks::new(audience, MethodRule::Is(route.as_str()))
    };
    let passed = checks.check(&token, now).map_err(refused)?;
    let claims = token.unverified();
    let iss = Did::new_owned(&claims.iss).map_err(refused)?;
    let key = resolve_signing_key(&*state.directory, &iss)
        .await
        .map_err(refused)?;
    token.verify(&key).map_err(refused)?;
    // record jti only after `verify`, or anyone can burn a jti they've seen
    let aud = DidService::new_owned(&claims.aud).map_err(refused)?;
    let jti = passed.jti.ok_or_else(|| refused("token has no jti"))?;
    config
        .replay_store()
        .check_and_insert(ReplayKey::new(iss.clone(), aud, jti), passed.retain_until)
        .await
        .map_err(refused)?;
    if let Some(memo) = memo {
        let _ = memo.0.set(Verified(iss.clone()));
    }
    Ok(Some(Verified(iss)))
}
