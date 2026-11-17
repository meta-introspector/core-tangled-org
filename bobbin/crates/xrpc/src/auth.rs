use axum::extract::{FromRequestParts, MatchedPath};
use axum::http::request::Parts;
use jacquard_axum::service_auth::{
    ExtractOptionalServiceAuth, ExtractServiceAuth, ServiceAuthError, VerifiedServiceAuth,
};
use jacquard_common::service_auth::ServiceAuthError as ClaimsError;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;

use crate::{AppState, viewer};

/// the caller, if there is one. a token made for another method is refused the same way as one
/// made for another audience
pub(crate) struct OptionalAuth(pub(crate) Option<Viewer>);

pub(crate) enum Viewer {
    Service(VerifiedServiceAuth<'static>),
    /// from `x-tangled-viewer` or bobbin's cookie, never next to an authorization header
    Token(Did),
}

impl Viewer {
    pub(crate) fn did(&self) -> Did<&str> {
        match self {
            Self::Service(auth) => auth.did(),
            Self::Token(did) => did.borrow(),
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
