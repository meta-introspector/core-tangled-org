use std::sync::Arc;

use axum::extract::{FromRequestParts, MatchedPath};
use axum::http::HeaderValue;
use axum::http::request::Parts;
use bobbin_edge_index::{ParsedCid, Watch};
use bobbin_space_sync::{PrivateHit, PrivateReader};
use jacquard_axum::service_auth::{
    ExtractOptionalServiceAuth, ExtractServiceAuth, ServiceAuthError, VerifiedServiceAuth,
};
use jacquard_common::service_auth::{ServiceAuthError as ClaimsError, parse_jwt, verify_signature};
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::AtUri;
use jacquard_common::{DefaultStr, IntoStatic as _};
use tangled_axum::atproto::resolve_signing_key;

use crate::copy::PrivateCopy;
use crate::{AppState, viewer};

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
    push: &HeaderValue,
    repos: &[Did<DefaultStr>],
) -> Option<Verified> {
    let token = push.to_str().ok()?.strip_prefix("Bearer ")?;
    let parsed = parse_jwt(token).ok()?;
    let claims = parsed.claims();
    let now = state.clock.now_unix_micros().raw() / 1_000_000;
    let live = u64::try_from(claims.exp).is_ok_and(|exp| exp > now);
    let lxm = claims.lxm.as_ref().map(|lxm| lxm.as_str());
    if !live || lxm != Some(PUSH_LXM) {
        return None;
    }
    let key = resolve_signing_key(&*state.directory, &claims.iss)
        .await
        .ok()?;
    verify_signature(&parsed, &key).ok()?;
    // check audience after `verify_signature` or `state.private.knot` timing leaks private repos
    let audience = claims.aud.audience();
    let aimed = |repo: &Did<DefaultStr>| {
        audience.as_str() == repo.as_str()
            || state
                .private
                .knot(repo)
                .is_none_or(|knot| audience.as_str().eq_ignore_ascii_case(&knot))
    };
    if !repos.iter().all(aimed) {
        return None;
    }
    Did::new_owned(claims.iss.as_str()).ok().map(Verified)
}

#[derive(Clone, Default)]
pub(crate) struct Private(PrivateReader);

impl Private {
    pub(crate) fn new(reader: PrivateReader) -> Self {
        Self(reader)
    }

    pub(crate) fn permits(&self, repo: &Did<DefaultStr>, viewer: Option<&Verified>) -> bool {
        self.0.permits(repo, viewer.map(Verified::did))
    }

    pub(crate) fn syncing(&self, repo: &Did<DefaultStr>, viewer: Option<&Verified>) -> bool {
        self.0.syncing(repo, viewer.map(Verified::did))
    }

    pub(crate) fn refuses(&self, repo: &Did<DefaultStr>, viewer: Option<&Verified>) -> bool {
        self.0.refuses(repo, viewer.map(Verified::did))
    }

    pub(crate) fn resolve(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Verified>,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
    ) -> Option<PrivateHit> {
        self.0
            .resolve(repo, viewer.map(Verified::did), collection, rkey)
    }

    pub(crate) fn owned_by(
        &self,
        viewer: Option<&Verified>,
        owner: &Did<DefaultStr>,
    ) -> Vec<Did<DefaultStr>> {
        viewer.map_or_else(Vec::new, |viewer| self.0.owned_by(viewer.did(), owner))
    }

    pub(crate) fn shared_with(
        &self,
        viewer: Option<&Verified>,
        subject: &Did<DefaultStr>,
    ) -> Vec<Did<DefaultStr>> {
        viewer.map_or_else(Vec::new, |viewer| self.0.shared_with(viewer.did(), subject))
    }

    pub(crate) fn knot(&self, repo: &Did<DefaultStr>) -> Option<String> {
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
        self.0.repo_by_name(owner, slug, viewer.map(Verified::did))
    }

    pub(crate) fn copy(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Verified>,
    ) -> Option<Arc<PrivateCopy>> {
        self.0
            .derived(repo, viewer.map(Verified::did), PrivateCopy::new)
    }

    pub(crate) fn watch(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Verified>,
        uri: &AtUri<DefaultStr>,
        cid: Option<ParsedCid>,
    ) -> Option<Watch> {
        self.0.watch(repo, viewer.map(Verified::did), uri, cid)
    }
}

/// the caller, if there is one. a token made for another method is refused the same way as one
/// made for another audience
pub(crate) struct OptionalAuth(pub(crate) Option<Viewer>);

pub(crate) enum Viewer {
    Service(VerifiedServiceAuth<'static>),
    /// from `x-tangled-viewer` or bobbin's cookie, never next to an authorization header
    Token(Verified),
}

impl Viewer {
    pub(crate) fn did(&self) -> Did<&str> {
        match self {
            Self::Service(auth) => auth.did(),
            Self::Token(viewer) => viewer.did().borrow(),
        }
    }

    pub(crate) fn verified(&self) -> Verified {
        match self {
            Self::Service(auth) => Verified(auth.did().into_static()),
            Self::Token(viewer) => viewer.clone(),
        }
    }
}

/// the caller, whose token has to be for this route
pub(crate) struct Auth(pub(crate) VerifiedServiceAuth<'static>);

impl FromRequestParts<AppState> for OptionalAuth {
    type Rejection = ServiceAuthError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let ExtractOptionalServiceAuth(auth) =
            ExtractOptionalServiceAuth::from_request_parts(parts, state).await?;
        let Some(auth) = auth else {
            let viewer = viewer::named(&parts.method, &parts.headers, state);
            return Ok(Self(viewer.map(Viewer::Token)));
        };
        for_route(parts, &auth)?;
        Ok(Self(Some(Viewer::Service(auth))))
    }
}

impl FromRequestParts<AppState> for Auth {
    type Rejection = ServiceAuthError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let ExtractServiceAuth(auth) = ExtractServiceAuth::from_request_parts(parts, state).await?;
        for_route(parts, &auth)?;
        Ok(Self(auth))
    }
}

fn for_route(parts: &Parts, auth: &VerifiedServiceAuth<'_>) -> Result<(), ServiceAuthError> {
    let route = parts
        .extensions
        .get::<MatchedPath>()
        .and_then(|path| path.as_str().strip_prefix("/xrpc/"))
        .and_then(|route| Nsid::new_owned(route).ok());
    let lxm = auth.lxm();
    let refused = match route {
        Some(route)
            if lxm
                .as_ref()
                .is_some_and(|lxm| lxm.as_str() == route.as_str()) =>
        {
            return Ok(());
        }
        Some(route) => ClaimsError::MethodMismatch {
            expected: route,
            actual: lxm.and_then(|lxm| Nsid::new_owned(lxm.as_str()).ok()),
        },
        None => ClaimsError::MissingField("an xrpc route"),
    };
    Err(ServiceAuthError::JwtError(refused))
}
