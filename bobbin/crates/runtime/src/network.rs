use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures::stream::{Stream, StreamExt};
use http::{HeaderMap, StatusCode};
use thiserror::Error;
use tokio_tungstenite::Connector;
use tokio_tungstenite::tungstenite::{
    Bytes as WsBytes, Message as TungsteniteMessage, protocol::CloseFrame as TungsteniteClose,
    protocol::frame::coding::CloseCode as TungsteniteCloseCode,
};
use url::Url;

#[derive(Debug, Error)]
pub enum NetworkError {
    #[error("connect: {0}")]
    Connect(String),
    #[error("timeout: {0}")]
    Timeout(String),
    #[error("redirect: {0}")]
    Redirect(String),
    #[error("transport: {0}")]
    Transport(String),
    #[error("body: {0}")]
    Body(String),
    #[error("protocol: {0}")]
    Protocol(String),
}

pub struct HttpRequest {
    pub url: Url,
    pub headers: HeaderMap,
}

pub type BodyStream = Pin<Box<dyn Stream<Item = Result<Bytes, NetworkError>> + Send + 'static>>;

pub struct HttpResponseHead {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub content_length: Option<u64>,
    pub body: BodyStream,
}

pub type HttpResult = Result<HttpResponseHead, NetworkError>;
pub type HttpResponseFuture = Pin<Box<dyn Future<Output = HttpResult> + Send + 'static>>;

pub trait HttpTransport: Send + Sync + 'static {
    fn execute(&self, request: HttpRequest) -> HttpResponseFuture;
}

/// did documents and handles are small, and jacquard caches whole responses
const MAX_IDENTITY_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug)]
pub struct ReqwestHttp {
    client: reqwest::Client,
    public_only: Option<PublicOnly>,
}

#[derive(Clone, Debug)]
struct PublicOnly {
    client: reqwest::Client,
    trusted: Vec<url::Origin>,
}

impl ReqwestHttp {
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            public_only: None,
        }
    }

    /// a did:web or a handle picks its own host. only `trusted` origins go through `client`, and
    /// every other url goes to public addresses with no redirects
    pub fn public_only(self, trusted: &[Url]) -> reqwest::Result<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .dns_resolver(Arc::new(netguard::GuardedResolver))
            .build()?;
        Ok(Self {
            public_only: Some(PublicOnly {
                client,
                trusted: trusted.iter().map(Url::origin).collect(),
            }),
            ..self
        })
    }

    pub fn shared(client: reqwest::Client) -> Arc<dyn HttpTransport> {
        Arc::new(Self::new(client))
    }
}

impl HttpTransport for ReqwestHttp {
    fn execute(&self, request: HttpRequest) -> HttpResponseFuture {
        let client = self.client.clone();
        Box::pin(async move {
            let resp = client
                .get(request.url)
                .headers(request.headers)
                .send()
                .await
                .map_err(map_reqwest)?;
            let status = resp.status();
            let headers = resp.headers().clone();
            let content_length = resp.content_length();
            let body: BodyStream = Box::pin(
                resp.bytes_stream()
                    .map(|chunk| chunk.map_err(|e| NetworkError::Body(with_causes(&e)))),
            );
            Ok(HttpResponseHead {
                status,
                headers,
                content_length,
                body,
            })
        })
    }
}

/// Lets jacquard resolve identities over the workspace reqwest (0.13); jacquard's own
/// `HttpClient` impl is against reqwest 0.12, which is built here without TLS.
impl jacquard_common::http_client::HttpClient for ReqwestHttp {
    type Error = NetworkError;

    async fn send_http(
        &self,
        request: http::Request<Vec<u8>>,
    ) -> Result<http::Response<Vec<u8>>, NetworkError> {
        let (parts, body) = request.into_parts();
        let url = Url::parse(&parts.uri.to_string())
            .map_err(|e| NetworkError::Transport(format!("{}: {e}", parts.uri)))?;
        let client = match &self.public_only {
            Some(public) if !public.trusted.contains(&url.origin()) => {
                if let Some(host) = netguard::blocked_literal(&url) {
                    return Err(NetworkError::Connect(format!(
                        "refusing to reach non-public address {host}"
                    )));
                }
                &public.client
            }
            _ => &self.client,
        };
        let mut req = client.request(parts.method, url).body(body);
        for (name, value) in parts.headers.iter() {
            req = req.header(name, value);
        }

        let resp = req.send().await.map_err(map_reqwest)?;
        let mut builder = http::Response::builder().status(resp.status());
        for (name, value) in resp.headers().iter() {
            builder = builder.header(name, value);
        }
        let too_large =
            || NetworkError::Body(format!("response exceeds {MAX_IDENTITY_BYTES} bytes"));
        if resp
            .content_length()
            .is_some_and(|len| len > MAX_IDENTITY_BYTES)
        {
            return Err(too_large());
        }
        let mut body = Vec::new();
        let mut chunks = resp.bytes_stream();
        while let Some(chunk) = chunks.next().await {
            let chunk = chunk.map_err(|e| NetworkError::Body(with_causes(&e)))?;
            if (body.len() + chunk.len()) as u64 > MAX_IDENTITY_BYTES {
                return Err(too_large());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(builder
            .body(body)
            .expect("response parts came from reqwest"))
    }
}

fn map_reqwest(err: reqwest::Error) -> NetworkError {
    let msg = with_causes(&err);
    if err.is_timeout() {
        NetworkError::Timeout(msg)
    } else if err.is_connect() {
        NetworkError::Connect(msg)
    } else if err.is_redirect() {
        NetworkError::Redirect(msg)
    } else {
        NetworkError::Transport(msg)
    }
}

// reqwest's own message stops at "error sending request", and the hyper, h2 or io error under it
// is what says why
fn with_causes(err: &(dyn std::error::Error + 'static)) -> String {
    std::iter::successors(err.source(), |cause| cause.source())
        .fold(err.to_string(), |msg, cause| format!("{msg}: {cause}"))
}

#[derive(Clone, Debug)]
pub enum WsMessage {
    Text(String),
    Binary(Bytes),
    Ping(Bytes),
    Pong(Bytes),
    Close { code: u16, reason: String },
}

pub type WsSendFuture<'a> = Pin<Box<dyn Future<Output = Result<(), NetworkError>> + Send + 'a>>;
pub type WsMessageFuture<'a> =
    Pin<Box<dyn Future<Output = Option<Result<WsMessage, NetworkError>>> + Send + 'a>>;

pub trait WsSink: Send + 'static {
    fn send<'a>(&'a mut self, message: WsMessage) -> WsSendFuture<'a>;
}

pub trait WsStream: Send + 'static {
    fn next<'a>(&'a mut self) -> WsMessageFuture<'a>;
}

pub struct WsConn {
    pub sink: Box<dyn WsSink>,
    pub stream: Box<dyn WsStream>,
}

pub type WsConnectFuture =
    Pin<Box<dyn Future<Output = Result<WsConn, NetworkError>> + Send + 'static>>;

pub trait WsTransport: Send + Sync + 'static {
    fn connect(&self, url: Url) -> WsConnectFuture;
}

pub type AddrGuard = Arc<dyn Fn(&[SocketAddr]) -> Result<(), NetworkError> + Send + Sync>;

#[derive(Debug, Error)]
pub enum WsTlsError {
    #[error("no root certificates in the system trust store: {0:?}")]
    NoRoots(Vec<rustls_native_certs::Error>),
    #[error("all {0} certificates in the system trust store failed to parse")]
    Unparsable(usize),
    #[error("the aws-lc-rs provider doesn't support any of the default protocol versions: {0}")]
    Versions(rustls::Error),
}

#[derive(Clone)]
pub struct WsTls(Arc<rustls::ClientConfig>);

impl WsTls {
    pub fn from_native_roots() -> Result<Self, WsTlsError> {
        let loaded = rustls_native_certs::load_native_certs();
        if loaded.certs.is_empty() {
            return Err(WsTlsError::NoRoots(loaded.errors));
        }
        let mut roots = rustls::RootCertStore::empty();
        let (accepted, rejected) = roots.add_parsable_certificates(loaded.certs);
        if accepted == 0 {
            return Err(WsTlsError::Unparsable(rejected));
        }
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(WsTlsError::Versions)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Self(Arc::new(config)))
    }

    fn connector(&self) -> Connector {
        Connector::Rustls(Arc::clone(&self.0))
    }
}

pub struct TungsteniteWs {
    tls: WsTls,
}

impl TungsteniteWs {
    pub fn shared(tls: WsTls) -> Arc<dyn WsTransport> {
        Arc::new(Self { tls })
    }
}

fn wired(ws: TungsteniteWsStream) -> WsConn {
    let (sink, stream) = futures::StreamExt::split(ws);
    WsConn {
        sink: Box::new(TungsteniteSink { inner: sink }),
        stream: Box::new(TungsteniteStream { inner: stream }),
    }
}

impl WsTransport for TungsteniteWs {
    fn connect(&self, url: Url) -> WsConnectFuture {
        let connector = self.tls.connector();
        Box::pin(async move {
            let (ws, _resp) = tokio_tungstenite::connect_async_tls_with_config(
                url.as_str(),
                None,
                false,
                Some(connector),
            )
            .await
            .map_err(|e| NetworkError::Connect(e.to_string()))?;
            Ok(wired(ws))
        })
    }
}

pub struct GuardedWs {
    guard: AddrGuard,
    tls: WsTls,
}

impl GuardedWs {
    pub fn shared(guard: AddrGuard, tls: WsTls) -> Arc<dyn WsTransport> {
        Arc::new(Self { guard, tls })
    }
}

impl WsTransport for GuardedWs {
    fn connect(&self, url: Url) -> WsConnectFuture {
        let guard = self.guard.clone();
        let connector = self.tls.connector();
        Box::pin(async move {
            let host = url
                .host_str()
                .ok_or_else(|| NetworkError::Connect("ws url missing host".to_owned()))?
                .to_owned();
            let port = url
                .port_or_known_default()
                .ok_or_else(|| NetworkError::Connect("ws url missing port".to_owned()))?;
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
                .await
                .map_err(|e| NetworkError::Connect(e.to_string()))?
                .collect();
            guard(&addrs)?;
            let addr = addrs
                .into_iter()
                .next()
                .ok_or_else(|| NetworkError::Connect(format!("no addresses for {host}")))?;
            let tcp = tokio::net::TcpStream::connect(addr)
                .await
                .map_err(|e| NetworkError::Connect(e.to_string()))?;
            let (ws, _resp) = tokio_tungstenite::client_async_tls_with_config(
                url.as_str(),
                tcp,
                None,
                Some(connector),
            )
            .await
            .map_err(|e| NetworkError::Connect(e.to_string()))?;
            Ok(wired(ws))
        })
    }
}

type TungsteniteWsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct TungsteniteSink {
    inner: futures::stream::SplitSink<TungsteniteWsStream, TungsteniteMessage>,
}

impl WsSink for TungsteniteSink {
    fn send<'a>(&'a mut self, message: WsMessage) -> WsSendFuture<'a> {
        Box::pin(async move {
            use futures::SinkExt;
            self.inner
                .send(message_to_tungstenite(message))
                .await
                .map_err(|e| NetworkError::Transport(e.to_string()))
        })
    }
}

struct TungsteniteStream {
    inner: futures::stream::SplitStream<TungsteniteWsStream>,
}

impl WsStream for TungsteniteStream {
    fn next<'a>(&'a mut self) -> WsMessageFuture<'a> {
        Box::pin(async move {
            let item = StreamExt::next(&mut self.inner).await?;
            Some(
                item.map_err(|e| NetworkError::Transport(e.to_string()))
                    .and_then(message_from_tungstenite),
            )
        })
    }
}

fn message_to_tungstenite(message: WsMessage) -> TungsteniteMessage {
    match message {
        WsMessage::Text(text) => TungsteniteMessage::Text(text.into()),
        WsMessage::Binary(bytes) => TungsteniteMessage::Binary(WsBytes::copy_from_slice(&bytes)),
        WsMessage::Ping(bytes) => TungsteniteMessage::Ping(WsBytes::copy_from_slice(&bytes)),
        WsMessage::Pong(bytes) => TungsteniteMessage::Pong(WsBytes::copy_from_slice(&bytes)),
        WsMessage::Close { code, reason } => TungsteniteMessage::Close(Some(TungsteniteClose {
            code: TungsteniteCloseCode::from(code),
            reason: reason.into(),
        })),
    }
}

fn message_from_tungstenite(message: TungsteniteMessage) -> Result<WsMessage, NetworkError> {
    match message {
        TungsteniteMessage::Text(t) => Ok(WsMessage::Text(t.to_string())),
        TungsteniteMessage::Binary(b) => Ok(WsMessage::Binary(Bytes::copy_from_slice(&b))),
        TungsteniteMessage::Ping(b) => Ok(WsMessage::Ping(Bytes::copy_from_slice(&b))),
        TungsteniteMessage::Pong(b) => Ok(WsMessage::Pong(Bytes::copy_from_slice(&b))),
        TungsteniteMessage::Close(close) => {
            let (code, reason) = close
                .map(|c| (u16::from(c.code), c.reason.to_string()))
                .unwrap_or((1000, String::new()));
            Ok(WsMessage::Close { code, reason })
        }
        TungsteniteMessage::Frame(_) => Err(NetworkError::Protocol(
            "tungstenite raw frame surfaced unexpectedly".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::with_causes;
    use std::fmt;

    #[derive(Debug)]
    struct Chain {
        msg: &'static str,
        inner: Option<Box<Chain>>,
    }

    impl fmt::Display for Chain {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.msg)
        }
    }

    impl std::error::Error for Chain {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.inner
                .as_deref()
                .map(|e| e as &(dyn std::error::Error + 'static))
        }
    }

    #[test]
    fn with_causes_includes_nested_sources() {
        let leaf = Chain {
            msg: "stream closed because of a broken pipe",
            inner: None,
        };
        let mid = Chain {
            msg: "connection error",
            inner: Some(Box::new(leaf)),
        };
        let top = Chain {
            msg: "error sending request for url (https://mirror.test)",
            inner: Some(Box::new(mid)),
        };
        assert_eq!(
            with_causes(&top),
            "error sending request for url (https://mirror.test): connection error: stream closed because of a broken pipe",
        );
        assert_eq!(
            with_causes(&Chain {
                msg: "plain",
                inner: None
            }),
            "plain",
        );
    }

    // did:web fetches come through here, and the issuer picks the body size
    #[tokio::test]
    async fn send_http_does_not_buffer_a_body_of_any_size() {
        use jacquard_common::http_client::HttpClient as _;
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        const SENT: usize = 64 * 1024 * 1024;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let _ = socket.read(&mut [0; 4096]).await;
            let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {SENT}\r\n\r\n");
            let chunk = vec![b' '; 64 * 1024];
            if socket.write_all(head.as_bytes()).await.is_err() {
                return;
            }
            for _ in 0..SENT / chunk.len() {
                if socket.write_all(&chunk).await.is_err() {
                    return;
                }
            }
        });

        let http = super::ReqwestHttp::new(reqwest::Client::new());
        let url = format!("http://{addr}/.well-known/did.json");
        let request = http::Request::get(url).body(Vec::new()).unwrap();
        let read = http
            .send_http(request)
            .await
            .map_or(0, |response| response.body().len());
        assert!(read < SENT, "send_http buffered all {read} bytes");
    }
}
