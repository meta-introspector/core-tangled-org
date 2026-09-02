//! Preflight is answered under the guards, so a burst of them is rate
//! limited like any other request. The allow-origin header alone is set
//! outside the governor, which keeps a 429 or a shed 503 readable to a browser.

use std::time::Duration;

use axum::Router;
use http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, AUTHORIZATION, CONTENT_TYPE};
use http::{HeaderValue, Method};
use tower_http::cors::{Any, CorsLayer};
use tower_http::set_header::SetResponseHeaderLayer;

const PREFLIGHT_CACHE: Duration = Duration::from_secs(86_400);

pub(crate) fn preflight(router: Router) -> Router {
    router.layer(
        CorsLayer::new()
            .allow_origin(Any)
            .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
            .allow_headers([AUTHORIZATION, CONTENT_TYPE])
            .max_age(PREFLIGHT_CACHE),
    )
}

pub(crate) fn origin_header(router: Router) -> Router {
    router.layer(SetResponseHeaderLayer::if_not_present(
        ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    ))
}
