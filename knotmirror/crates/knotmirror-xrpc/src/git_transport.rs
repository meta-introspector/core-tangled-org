//! `gix_transport`'s async [`Transport`] over knotmirror's own `reqwest` client, which is what
//! [`gix_receive_pack::Session`] talks through.
//!
//! Smart HTTP, both halves of it:
//!
//! - `handshake` — `GET <url>/info/refs?service=git-receive-pack`, whose body is fed to a
//!   packetline reader after the `application/x-git-receive-pack-advertisement` content-type check
//!   and the `# service=` line, exactly as `gix_transport::client::blocking_io::http::Transport`
//!   does; [`Handshake::from_lines_with_version_detection`] takes it from there.
//! - `request` — `POST <url>/git-receive-pack` with `application/x-git-receive-pack-request`, and a
//!   [`RequestWriter`] over the body it carries.
//!
//! `gix-transport`'s own blocking HTTP transport is the reference implementation; its async
//! counterpart doesn't exist, which is why this is here.
//!
//! Neither body is streamed: `request` is not `async`, so the POST cannot be awaited where it is
//! built, and both bodies are small or already in memory — the pack `gix-receive-pack` writes is a
//! `&[u8]` to begin with, and the reply is one line per ref. So the request body is collected until
//! the response is first read, and the response is read in full before its first byte is handed
//! out. The one thing lost is live side-band progress, which arrives with the report instead; the
//! caller passes `gix::progress::Discard` anyway.

use std::any::Any;
use std::borrow::Cow;
use std::cell::RefCell;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, ready};

use futures_lite::AsyncReadExt as _;
use gix_transport::async_trait::async_trait;
use gix_transport::bstr::BStr;
use gix_transport::client::async_io::{self, HandleProgress, RequestWriter, SetServiceResponse};
use gix_transport::client::capabilities::async_recv::Handshake;
use gix_transport::client::{self, MessageKind, TransportWithoutIO, WriteMode};
use gix_transport::futures_io::{AsyncRead, AsyncWrite};
use gix_transport::packetline::PacketLineRef;
use gix_transport::packetline::async_io::StreamingPeekableIter;
use gix_transport::{Protocol, Service};

/// The `User-Agent` header, which is not the `agent=` capability — that one is the caller's.
const USER_AGENT: &str = concat!("knotmirror/", env!("CARGO_PKG_VERSION"));

/// A v1 advertisement and a v1 report both end at a flush.
const DELIMITERS: &[PacketLineRef<'static>] = &[PacketLineRef::Flush];

pub(crate) struct HttpTransport {
    http: reqwest::Client,
    /// The caller's service-auth JWT, sent on both halves: a knot authorizes the
    /// `git-receive-pack` advertisement, not just the push that follows it.
    token: String,
    /// The repository's base URL, without the `/info/refs` or `/git-receive-pack` suffix.
    url: String,
    /// The service `handshake` was performed for; `None` until then.
    service: Option<Service>,
    /// The reader over the response in flight. Created by `handshake` and reused by `request`, both
    /// for its line buffers and because the POST is only legal after the advertisement.
    lines: Option<StreamingPeekableIter<ResponseBody>>,
}

impl HttpTransport {
    pub(crate) fn new(http: reqwest::Client, url: String, token: String) -> Self {
        Self {
            http,
            token,
            url,
            service: None,
            lines: None,
        }
    }
}

impl TransportWithoutIO for HttpTransport {
    fn to_url(&self) -> Cow<'_, BStr> {
        Cow::Borrowed(BStr::new(&self.url))
    }

    /// v0 only: `git-receive-pack` has no v2 command set, and `V1` is the only value that sends no
    /// `Git-Protocol` header at all.
    fn supported_protocol_versions(&self) -> &[Protocol] {
        &[Protocol::V1]
    }

    /// Stateless RPC: every turn is its own request.
    fn connection_persists_across_multiple_requests(&self) -> bool {
        false
    }

    fn configure(
        &mut self,
        _config: &dyn Any,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync + 'static>> {
        Ok(())
    }
}

#[async_trait(?Send)]
impl async_io::Transport for HttpTransport {
    /// `extra_parameters` is ignored: it is only ever sent in the `Git-Protocol` header, which v1
    /// does not carry, and this transport speaks nothing else.
    async fn handshake<'a>(
        &mut self,
        service: Service,
        _extra_parameters: &'a [(&'a str, Option<&'a str>)],
    ) -> Result<SetServiceResponse<'_>, client::Error> {
        let url = append_url(
            &self.url,
            &format!("info/refs?service={}", service.as_str()),
        );
        let response = self
            .http
            .get(url)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .bearer_auth(&self.token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(io::Error::other)?;
        check_content_type(&response, service, "advertisement")?;
        let body = response.bytes().await.map_err(io::Error::other)?;

        let line_reader = self.lines.insert(StreamingPeekableIter::new(
            ResponseBody::ready(body.to_vec()),
            DELIMITERS,
            false,
        ));

        // The service announcement is only sent by some servers; eat it when it is there, and check
        // that it names the service we asked for. Reading to the flush that follows is what lets
        // the advertisement itself be read next: `WithSidebands` resets the iterator when dropped.
        let announced_service = {
            let line_ = line_reader
                .peek_line()
                .await
                .ok_or(client::Error::ExpectedLine(
                    "capabilities, version or service",
                ))???;
            let line = line_.as_text().ok_or(client::Error::ExpectedLine("text"))?;
            line.as_bstr()
                .strip_prefix(b"# service=")
                .map(<[u8]>::to_vec)
        };
        if let Some(announced_service) = announced_service {
            if announced_service != service.as_str().as_bytes() {
                return Err(io::Error::other(format!(
                    "expected service {:?}, but the remote announced {:?}",
                    service.as_str(),
                    String::from_utf8_lossy(&announced_service)
                ))
                .into());
            }

            line_reader.as_read().read_to_end(&mut Vec::new()).await?;
        }

        let Handshake {
            capabilities,
            refs,
            protocol: actual_protocol,
        } = Handshake::from_lines_with_version_detection(line_reader).await?;
        self.service = Some(service);
        Ok(SetServiceResponse {
            actual_protocol,
            capabilities,
            refs,
        })
    }

    fn request(
        &mut self,
        write_mode: WriteMode,
        on_into_read: MessageKind,
        trace: bool,
    ) -> Result<RequestWriter<'_>, client::Error> {
        let service = self.service.ok_or(client::Error::MissingHandshake)?;
        let url = append_url(&self.url, service.as_str());
        let http = self.http.clone();
        let token = self.token.clone();

        // Written into by the `RequestWriter` below, taken by the POST when the response is first
        // read — by then the caller has written everything and dropped the writer.
        let body = Rc::new(RefCell::new(Vec::new()));
        let post = {
            let body = Rc::clone(&body);
            async move {
                let body = std::mem::take(&mut *body.borrow_mut());
                let response = http
                    .post(url)
                    .header(reqwest::header::USER_AGENT, USER_AGENT)
                    .header(
                        reqwest::header::CONTENT_TYPE,
                        content_type(service, "request"),
                    )
                    .header(reqwest::header::ACCEPT, content_type(service, "result"))
                    .bearer_auth(&token)
                    .body(body)
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .map_err(io::Error::other)?;
                check_content_type(&response, service, "result")?;
                Ok(response.bytes().await.map_err(io::Error::other)?.to_vec())
            }
        };

        let lines = self.lines.as_mut().ok_or(client::Error::MissingHandshake)?;
        lines.replace(ResponseBody::pending(post));
        Ok(RequestWriter::new_from_bufread(
            BodyWriter(body),
            Box::new(lines.as_read_without_sidebands::<HandleProgress<'_>>()),
            write_mode,
            on_into_read,
            trace,
        ))
    }
}

fn append_url(base: &str, suffix: &str) -> String {
    format!("{}/{suffix}", base.trim_end_matches('/'))
}

/// What a smart-HTTP body of the given `kind` is announced as, like
/// `application/x-git-receive-pack-request`.
fn content_type(service: Service, kind: &str) -> String {
    format!("application/x-{}-{kind}", service.as_str())
}

/// Reject anything but the smart protocol, which is the only one either side speaks.
fn check_content_type(
    response: &reqwest::Response,
    service: Service,
    kind: &str,
) -> io::Result<()> {
    let wanted = content_type(service, kind);
    let found = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if found.trim() != wanted {
        return Err(io::Error::other(format!(
            "expected a {wanted:?} response to indicate the 'smart' protocol, but got {found:?}"
        )));
    }
    Ok(())
}

/// Collects the request body for [`ResponseBody`] to send.
struct BodyWriter(Rc<RefCell<Vec<u8>>>);

impl AsyncWrite for BodyWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.0.borrow_mut().extend_from_slice(buf);
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// The POST that a [`ResponseBody`] is still waiting on.
type PendingResponse = Pin<Box<dyn Future<Output = io::Result<Vec<u8>>>>>;

/// A response body, either already in hand (the advertisement) or still to be asked for (the POST,
/// which `request` had no `await` to send it in).
struct ResponseBody {
    /// The request that will produce `body`, until it has answered.
    pending: Option<PendingResponse>,
    body: io::Cursor<Vec<u8>>,
}

impl ResponseBody {
    fn ready(body: Vec<u8>) -> Self {
        Self {
            pending: None,
            body: io::Cursor::new(body),
        }
    }

    fn pending(request: impl Future<Output = io::Result<Vec<u8>>> + 'static) -> Self {
        Self {
            pending: Some(Box::pin(request)),
            body: io::Cursor::new(Vec::new()),
        }
    }
}

impl AsyncRead for ResponseBody {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if let Some(pending) = this.pending.as_mut() {
            let body = ready!(pending.as_mut().poll(cx));
            // Cleared first: a failed request must not be polled again on the next read.
            this.pending = None;
            this.body = io::Cursor::new(body?);
        }
        Poll::Ready(io::Read::read(&mut this.body, buf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_lite::{AsyncBufReadExt as _, AsyncWriteExt as _};
    use gix_transport::client::async_io::ReadlineBufRead as _;
    use gix_transport::client::async_io::Transport as _;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    fn pkt(line: &str) -> String {
        format!("{:04x}{line}", line.len() + 4)
    }

    /// One canned reply per request, in order, on a throwaway port. Returns the base URL and, per
    /// request, the head the client sent (lowercased) and its body.
    async fn serve(
        replies: Vec<String>,
    ) -> (String, tokio::task::JoinHandle<Vec<(String, Vec<u8>)>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/repo", listener.local_addr().unwrap());
        let handle = tokio::spawn(async move {
            let mut requests = Vec::new();
            for reply in replies {
                let (mut socket, _) = listener.accept().await.unwrap();
                // Read the head, then exactly as many body bytes as were announced.
                let mut request = Vec::new();
                let mut byte = [0u8; 1];
                while !request.ends_with(b"\r\n\r\n") {
                    assert_eq!(
                        socket.read(&mut byte).await.unwrap(),
                        1,
                        "request cut short"
                    );
                    request.push(byte[0]);
                }
                let head = String::from_utf8(request).unwrap().to_lowercase();
                let len: usize = head
                    .split("content-length: ")
                    .nth(1)
                    .map_or(0, |v| v.split("\r\n").next().unwrap().parse().unwrap());
                let mut body = vec![0; len];
                socket.read_exact(&mut body).await.unwrap();
                requests.push((head.clone(), body));

                let kind = if head.starts_with("get ") {
                    "advertisement"
                } else {
                    "result"
                };
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/x-git-receive-pack-{kind}\r\n\
                             Content-Length: {}\r\n\r\n{reply}",
                            reply.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                socket.shutdown().await.unwrap();
            }
            requests
        });
        (url, handle)
    }

    /// The whole exchange against a canned knot: the advertisement is parsed, and the POST body is
    /// only sent once the reply is read.
    #[tokio::test]
    async fn a_handshake_and_a_request() {
        let tip = "0123456789012345678901234567890123456789";
        let (url, server) = serve(vec![
            format!(
                "{}0000{}0000",
                pkt("# service=git-receive-pack\n"),
                pkt(&format!(
                    "{tip} refs/heads/main\0report-status side-band-64k\n"
                )),
            ),
            format!("{}{}0000", pkt("unpack ok\n"), pkt("ok refs/heads/main\n")),
        ])
        .await;

        let mut transport =
            HttpTransport::new(reqwest::Client::new(), url, "a.service.jwt".to_owned());
        // Scoped: the response borrows the transport, which the request below needs back.
        {
            let response = transport
                .handshake(Service::ReceivePack, &[])
                .await
                .unwrap();
            assert_eq!(response.actual_protocol, Protocol::V1);
            assert!(response.capabilities.contains("report-status"));
            let mut refs = response.refs.expect("v1 advertises refs");
            let mut advertised = String::new();
            refs.readline_str(&mut advertised).await.unwrap();
            assert_eq!(advertised, format!("{tip} refs/heads/main\n"));
        }

        let (mut writer, mut reader) = transport
            .request(WriteMode::Binary, MessageKind::Flush, false)
            .unwrap()
            .into_parts();
        writer.write_all(b"the pack").await.unwrap();
        writer.flush().await.unwrap();
        drop(writer);

        let mut report = String::new();
        loop {
            let line = reader.fill_buf().await.unwrap();
            if line.is_empty() {
                break;
            }
            let consumed = line.len();
            report.push_str(std::str::from_utf8(line).unwrap());
            reader.consume(consumed);
        }
        assert_eq!(report, "unpack ok\nok refs/heads/main\n");

        let requests = server.await.unwrap();
        assert_eq!(requests[0].1, b"", "the advertisement is a GET");
        assert_eq!(requests[1].1, b"the pack");
        // Both halves are authorized by the knot, so both carry the credential.
        for (head, _) in &requests {
            assert!(
                head.contains("authorization: bearer a.service.jwt\r\n"),
                "missing credential in {head:?}"
            );
        }
    }
}
