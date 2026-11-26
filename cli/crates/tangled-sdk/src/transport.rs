//! The HTTP transport of the client.
//!
//! [`Tangled`](crate::Tangled) sends each request through a [`Transport`]. The
//! default transport is a [`reqwest::Client`]. To use a different HTTP stack,
//! implement [`Transport`] and give it to
//! [`TangledBuilder::transport`](crate::TangledBuilder::transport).

use std::fmt;
use std::sync::Arc;

/// A request that the transport could not send, or that got no response.
#[derive(Debug)]
pub struct TransportError {
    /// `false` if the request did not leave this machine. A write with this
    /// error is safe to send again.
    pub sent: bool,
    /// The cause.
    pub source: Box<dyn std::error::Error + Send + Sync>,
}

impl TransportError {
    /// Makes an error for a request that possibly got to the server.
    pub fn sent(source: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self {
            sent: true,
            source: source.into(),
        }
    }

    /// Makes an error for a request that did not leave this machine.
    pub fn unsent(source: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self {
            sent: false,
            source: source.into(),
        }
    }
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.source.fmt(f)
    }
}

impl std::error::Error for TransportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.source.as_ref())
    }
}

/// Sends HTTP requests for the client.
///
/// Return [`TransportError::unsent`] when you know that the request did not
/// leave this machine, for example after a DNS failure. The SDK then knows
/// that a write is safe to send again.
///
/// # Example
///
/// ```no_run
///
/// struct Logged(reqwest::Client);
///
/// impl tangled::transport::Transport for Logged {
///     fn send(
///         &self,
///         request: http::Request<Vec<u8>>,
///     ) -> futures::future::BoxFuture<'_, Result<http::Response<Vec<u8>>, tangled::transport::TransportError>> {
///         eprintln!("{} {}", request.method(), request.uri());
///         self.0.send(request)
///     }
/// }
///
/// let client = tangled::Tangled::builder()
///     .transport(Logged(reqwest::Client::new()))
///     .build();
/// ```
pub trait Transport: Send + Sync + 'static {
    /// Sends one request and returns the response.
    fn send(
        &self,
        request: http::Request<Vec<u8>>,
    ) -> futures::future::BoxFuture<'_, Result<http::Response<Vec<u8>>, TransportError>>;
}

impl Transport for reqwest::Client {
    fn send(
        &self,
        request: http::Request<Vec<u8>>,
    ) -> futures::future::BoxFuture<'_, Result<http::Response<Vec<u8>>, TransportError>> {
        Box::pin(async move {
            let (parts, body) = request.into_parts();
            let classify = |error: reqwest::Error| {
                if error.is_connect() || error.is_builder() {
                    TransportError::unsent(error)
                } else {
                    TransportError::sent(error)
                }
            };
            let response = self
                .request(parts.method, parts.uri.to_string())
                .headers(parts.headers)
                .body(body)
                .send()
                .await
                .map_err(classify)?;
            let status = response.status();
            let headers = response.headers().clone();
            let bytes = response.bytes().await.map_err(TransportError::sent)?;
            let mut out = http::Response::new(bytes.to_vec());
            *out.status_mut() = status;
            *out.headers_mut() = headers;
            Ok(out)
        })
    }
}

/// The shared transport of a client. It is cheap to clone.
///
/// `Http` also implements the jacquard [`HttpClient`](jacquard_common::http_client::HttpClient) trait, so you can give
/// it to jacquard types that need one.
#[derive(Clone)]
pub struct Http(Arc<dyn Transport>);

impl Http {
    /// Wraps a transport.
    pub fn new(transport: impl Transport) -> Self {
        Self(Arc::new(transport))
    }

    /// Sends one request.
    pub async fn send(
        &self,
        request: http::Request<Vec<u8>>,
    ) -> Result<http::Response<Vec<u8>>, TransportError> {
        self.0.send(request).await
    }
}

impl Default for Http {
    fn default() -> Self {
        let client = reqwest::Client::builder()
            .user_agent(concat!("tangled-sdk/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self::new(client)
    }
}

impl fmt::Debug for Http {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Http")
    }
}

impl jacquard_common::http_client::HttpClient for Http {
    type Error = TransportError;

    async fn send_http(
        &self,
        request: http::Request<Vec<u8>>,
    ) -> Result<http::Response<Vec<u8>>, Self::Error> {
        self.0.send(request).await
    }
}
