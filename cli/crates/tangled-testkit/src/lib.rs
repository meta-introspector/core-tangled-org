use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct Reply {
    pub status: http::StatusCode,
    pub body: Vec<u8>,
    pub headers: Vec<(&'static str, String)>,
}

impl Reply {
    pub fn json(body: serde_json::Value) -> Self {
        Self::status(http::StatusCode::OK, body)
    }

    pub fn status(status: http::StatusCode, body: serde_json::Value) -> Self {
        Self {
            status,
            body: serde_json::to_vec(&body).unwrap_or_default(),
            headers: vec![("content-type", "application/json".into())],
        }
    }

    pub fn error(status: http::StatusCode, error: &str, message: &str) -> Self {
        Self::status(
            status,
            serde_json::json!({ "error": error, "message": message }),
        )
    }

    pub fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }
}

#[derive(Debug, Clone)]
pub struct Call {
    pub method: http::Method,
    pub uri: String,
    pub nsid: String,
    pub query: HashMap<String, String>,
    pub headers: http::HeaderMap,
    pub body: Vec<u8>,
}

impl Call {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or(serde_json::Value::Null)
    }
}

#[derive(Default)]
struct State {
    replies: HashMap<String, VecDeque<Reply>>,
    calls: Vec<Call>,
}

#[derive(Clone, Default)]
pub struct FakeHttp {
    state: Arc<Mutex<State>>,
}

impl FakeHttp {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reply(&self, nsid: &str, reply: Reply) -> &Self {
        self.lock()
            .replies
            .entry(nsid.to_owned())
            .or_default()
            .push_back(reply);
        self
    }

    pub fn calls(&self) -> Vec<Call> {
        self.lock().calls.clone()
    }

    pub fn calls_to(&self, nsid: &str) -> Vec<Call> {
        self.lock()
            .calls
            .iter()
            .filter(|call| call.nsid == nsid)
            .cloned()
            .collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn answer(&self, request: http::Request<Vec<u8>>) -> io::Result<http::Response<Vec<u8>>> {
        let (parts, body) = request.into_parts();
        let path = parts.uri.path();
        let nsid = path.rsplit("/xrpc/").next().unwrap_or(path).to_owned();
        let query = parts
            .uri
            .query()
            .map(|query| {
                query
                    .split('&')
                    .filter_map(|pair| pair.split_once('='))
                    .map(|(key, value)| (decode(key), decode(value)))
                    .collect()
            })
            .unwrap_or_default();
        let mut state = self.lock();
        state.calls.push(Call {
            method: parts.method.clone(),
            uri: parts.uri.to_string(),
            nsid: nsid.clone(),
            query,
            headers: parts.headers.clone(),
            body,
        });
        let queue = state.replies.get_mut(&nsid);
        let reply = match queue {
            Some(queue) if queue.len() > 1 => queue.pop_front(),
            Some(queue) => queue.front().cloned(),
            None => None,
        };
        let reply = reply.unwrap_or_else(|| {
            Reply::error(
                http::StatusCode::NOT_IMPLEMENTED,
                "MethodNotImplemented",
                &format!("no fake reply for {nsid}"),
            )
        });
        let mut response = http::Response::new(reply.body);
        *response.status_mut() = reply.status;
        for (name, value) in reply.headers {
            if let Ok(value) = http::HeaderValue::from_str(&value) {
                response.headers_mut().insert(name, value);
            }
        }
        Ok(response)
    }
}

fn decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => out.push(b' '),
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        index += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            byte => out.push(byte),
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl jacquard_common::http_client::HttpClient for FakeHttp {
    type Error = io::Error;

    async fn send_http(
        &self,
        request: http::Request<Vec<u8>>,
    ) -> Result<http::Response<Vec<u8>>, Self::Error> {
        self.answer(request)
    }
}

impl tangled::transport::Transport for FakeHttp {
    fn send(
        &self,
        request: http::Request<Vec<u8>>,
    ) -> futures::future::BoxFuture<
        '_,
        Result<http::Response<Vec<u8>>, tangled::transport::TransportError>,
    > {
        let answer = self
            .answer(request)
            .map_err(tangled::transport::TransportError::unsent);
        Box::pin(async move { answer })
    }
}

impl FakeHttp {
    pub fn client(&self, appview: &str) -> tangled::Tangled {
        tangled::Tangled::builder()
            .transport(self.clone())
            .appview(appview)
            .expect("a valid fake appview url")
            .build()
    }
}
