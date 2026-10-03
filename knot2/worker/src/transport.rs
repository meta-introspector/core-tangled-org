// knot-runtime's http seam over the workers fetch api, so knot-atproto's did
// resolution and plc submission run unchanged. the isolate is single-threaded;
// SendWrapper only satisfies the trait's Send bound.

use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use knot_runtime::{HttpFuture, HttpRequest, HttpResponse, HttpTransport, NetworkError};
use send_wrapper::SendWrapper;
use worker::{Fetch, Headers, Method, Request, RequestInit};

#[derive(Clone, Copy, Default)]
pub struct WorkerHttp;

fn method_of(method: &http::Method) -> Method {
    match *method {
        http::Method::POST => Method::Post,
        http::Method::PUT => Method::Put,
        http::Method::DELETE => Method::Delete,
        http::Method::HEAD => Method::Head,
        http::Method::PATCH => Method::Patch,
        _ => Method::Get,
    }
}

async fn send(request: HttpRequest) -> Result<HttpResponse, NetworkError> {
    let headers = Headers::new();
    for (name, value) in request.headers.iter() {
        let value = value
            .to_str()
            .map_err(|error| NetworkError::Build(error.to_string()))?;
        headers
            .append(name.as_str(), value)
            .map_err(|error| NetworkError::Build(error.to_string()))?;
    }
    let mut init = RequestInit::new();
    init.with_method(method_of(&request.method)).with_headers(headers);
    if let Some(body) = request.body {
        init.with_body(Some(js_sys::Uint8Array::from(body.as_ref()).into()));
    }
    let outgoing = Request::new_with_init(request.url.as_str(), &init)
        .map_err(|error| NetworkError::Build(error.to_string()))?;
    let mut response = Fetch::Request(outgoing)
        .send()
        .await
        .map_err(|error| NetworkError::Connect(error.to_string()))?;
    let status = StatusCode::from_u16(response.status_code())
        .map_err(|error| NetworkError::Request(error.to_string()))?;
    let mut headers = HeaderMap::new();
    for (name, value) in response.headers().entries() {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(&value),
        ) {
            headers.append(name, value);
        }
    }
    let body = response
        .bytes()
        .await
        .map_err(|error| NetworkError::Body(error.to_string()))?;
    Ok(HttpResponse {
        status,
        headers,
        body: Bytes::from(body),
    })
}

impl HttpTransport for WorkerHttp {
    fn execute(&self, request: HttpRequest) -> HttpFuture {
        Box::pin(SendWrapper::new(send(request)))
    }
}
