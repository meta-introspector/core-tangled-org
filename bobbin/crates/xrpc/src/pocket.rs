use axum::body::{Body, Bytes};
use axum::extract::{RawQuery, State};
use axum::http::{
    HeaderMap, HeaderValue,
    header::{AUTHORIZATION, CONTENT_TYPE},
};
use axum::response::Response;
use axum::routing::{get, post};
use url::Url;

use crate::{AppState, Routes, XrpcError};

const GET_PREFERENCES: &str = "com.bad-example.pocket.getPreferences";
const PUT_PREFERENCES: &str = "com.bad-example.pocket.putPreferences";
const GET_RECORD: &str = "com.bad-example.pocket.getRecord";
const PUT_RECORD: &str = "com.bad-example.pocket.putRecord";
const DELETE_RECORD: &str = "com.bad-example.pocket.deleteRecord";

const JSON: HeaderValue = HeaderValue::from_static("application/json");

#[derive(Debug)]
pub struct PocketProxy {
    client: reqwest::Client,
    origin: String,
}

impl PocketProxy {
    pub fn new(origin: &Url) -> Self {
        Self {
            client: reqwest::Client::new(),
            origin: origin.as_str().trim_end_matches('/').to_owned(),
        }
    }

    fn endpoint(&self, nsid: &str) -> String {
        format!("{}/xrpc/{nsid}", self.origin)
    }
}

pub(crate) fn routes() -> Routes {
    let reads = [GET_PREFERENCES, GET_RECORD];
    let writes = [PUT_PREFERENCES, PUT_RECORD, DELETE_RECORD];
    let router = reads.into_iter().fold(Routes::default(), |router, nsid| {
        router.route(
            &format!("/xrpc/{nsid}"),
            get(
                move |State(state): State<AppState>, headers: HeaderMap, RawQuery(query)| {
                    read(state, nsid, headers, query)
                },
            ),
        )
    });
    writes.into_iter().fold(router, |router, nsid| {
        router.route(
            &format!("/xrpc/{nsid}"),
            post(
                move |State(state): State<AppState>, headers: HeaderMap, body: Bytes| {
                    write(state, nsid, headers, body)
                },
            ),
        )
    })
}

async fn read(
    state: AppState,
    nsid: &'static str,
    headers: HeaderMap,
    query: Option<String>,
) -> Result<Response, XrpcError> {
    let pocket = configured(&state)?;
    let mut url = pocket.endpoint(nsid);
    if let Some(query) = query {
        url.push('?');
        url.push_str(&query);
    }
    forward(pocket.client.get(url), &headers, None).await
}

async fn write(
    state: AppState,
    nsid: &'static str,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let pocket = configured(&state)?;
    forward(
        pocket.client.post(pocket.endpoint(nsid)),
        &headers,
        Some(body),
    )
    .await
}

fn configured(state: &AppState) -> Result<&PocketProxy, XrpcError> {
    state
        .pocket
        .as_deref()
        .ok_or(XrpcError::NotImplemented("pocket.url is unset"))
}

async fn forward(
    request: reqwest::RequestBuilder,
    headers: &HeaderMap,
    body: Option<Bytes>,
) -> Result<Response, XrpcError> {
    // pocket answers 400 for a missing token; saying so here keeps the caller's
    // own mistake from reading as an upstream failure
    let token = headers
        .get(AUTHORIZATION)
        .ok_or_else(|| XrpcError::AuthRequired("pocket needs a service-auth token".into()))?;
    let request = request.header(AUTHORIZATION, token);
    let request = match body {
        Some(body) => request
            .header(
                CONTENT_TYPE,
                headers.get(CONTENT_TYPE).cloned().unwrap_or(JSON),
            )
            .body(body),
        None => request,
    };

    let upstream = request
        .send()
        .await
        .map_err(|e| XrpcError::UpstreamUnavailable(format!("pocket: {e}")))?;

    let status = upstream.status();
    let content_type = upstream.headers().get(CONTENT_TYPE).cloned();
    let mut response = Response::builder()
        .status(status)
        .body(Body::from_stream(upstream.bytes_stream()))
        .expect("response body construction must succeed");
    if let Some(value) = content_type {
        response.headers_mut().insert(CONTENT_TYPE, value);
    }
    Ok(response)
}
