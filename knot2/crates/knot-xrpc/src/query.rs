use axum::extract::FromRequestParts;
use http::request::Parts;
use serde::de::DeserializeOwned;

pub(crate) use knot_wire::query::*;

use crate::error::XrpcError;

pub(crate) struct ValidatedQuery<T>(pub(crate) T);

impl<T, S> FromRequestParts<S> for ValidatedQuery<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = XrpcError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        knot_wire::query::parse_query(parts.uri.query().unwrap_or_default())
            .map(ValidatedQuery)
            .map_err(XrpcError::from)
    }
}
