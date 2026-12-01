use std::sync::Arc;

use base64::Engine as _;
use futures::TryStreamExt as _;
use http::{HeaderValue, Method, header};
use knot_runtime::{HttpFuture, HttpRequest, HttpTransport, NetworkError, StreamFuture};
use percent_encoding::percent_decode_str;
use url::{Origin, Url};

pub(crate) fn has_userinfo(url: &Url) -> bool {
    !url.username().is_empty() || url.password().is_some()
}

#[derive(Clone)]
pub(crate) struct GitCredentials {
    origin: Origin,
    repo_path: String,
    auth: HeaderValue,
}

fn repo_path(url: &Url) -> &str {
    url.path().trim_end_matches('/')
}

impl GitCredentials {
    pub(crate) fn take(url: &mut Url) -> Result<Self, &'static str> {
        if url.scheme() != "https" || url.query().is_some() || url.fragment().is_some() {
            return Err(
                "a source with credentials must be an https git url without a query or fragment",
            );
        }
        let mut basic = percent_decode_str(url.username()).collect::<Vec<_>>();
        if basic.contains(&b':') {
            return Err("a git username can't contain a colon");
        }
        basic.push(b':');
        basic.extend(percent_decode_str(url.password().unwrap_or_default()));
        let encoded = base64::engine::general_purpose::STANDARD.encode(basic);
        let mut auth = HeaderValue::from_str(&format!("Basic {encoded}")).expect("base64 is ascii");
        auth.set_sensitive(true);
        url.set_password(None).expect("https url can hold userinfo");
        url.set_username("").expect("https url can hold userinfo");
        Ok(Self {
            origin: url.origin(),
            repo_path: repo_path(url).to_owned(),
            auth,
        })
    }

    pub(crate) fn is_for(&self, url: &Url) -> bool {
        self.origin == url.origin() && self.repo_path == repo_path(url)
    }

    pub(crate) fn transport(&self, http: Arc<dyn HttpTransport>) -> Arc<dyn HttpTransport> {
        Arc::new(CredentialedTransport {
            http,
            credentials: self.clone(),
        })
    }
}

struct CredentialedTransport {
    http: Arc<dyn HttpTransport>,
    credentials: GitCredentials,
}

impl CredentialedTransport {
    fn attach(&self, mut request: HttpRequest) -> Result<HttpRequest, NetworkError> {
        let refused =
            || NetworkError::Request("request is outside the authenticated git source".into());
        let credentials = &self.credentials;
        if request.url.origin() != credentials.origin
            || request.url.fragment().is_some()
            || has_userinfo(&request.url)
        {
            return Err(refused());
        }
        let path = request
            .url
            .path()
            .strip_prefix(&credentials.repo_path)
            .ok_or_else(refused)?;
        let permitted = match (&request.method, path, request.url.query()) {
            (&Method::GET, "/info/refs", Some("service=git-upload-pack")) => true,
            (&Method::POST, "/git-upload-pack" | "/info/lfs/objects/batch", None) => true,
            (&Method::GET, path, None) => path
                .strip_prefix("/info/lfs/objects/")
                .is_some_and(|oid| oid.len() == 64 && oid.bytes().all(|b| b.is_ascii_hexdigit())),
            _ => false,
        };
        if !permitted {
            return Err(refused());
        }
        request
            .headers
            .insert(header::AUTHORIZATION, credentials.auth.clone());
        Ok(request)
    }
}

// an upstream or transport error can echo the auth header back
fn redact(error: NetworkError) -> NetworkError {
    match error {
        NetworkError::TooLarge { .. } => error,
        _ => NetworkError::Request("authenticated git request failed".into()),
    }
}

impl HttpTransport for CredentialedTransport {
    fn execute(&self, request: HttpRequest) -> HttpFuture {
        let request = self.attach(request);
        let http = Arc::clone(&self.http);
        Box::pin(async move { http.execute(request?).await.map_err(redact) })
    }

    fn execute_streamed(&self, request: HttpRequest) -> StreamFuture {
        let request = self.attach(request);
        let http = Arc::clone(&self.http);
        Box::pin(async move {
            let mut response = http.execute_streamed(request?).await.map_err(redact)?;
            response.body = Box::pin(response.body.map_err(redact));
            Ok(response)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use knot_runtime::{FakeHttp, HttpResponse};

    #[tokio::test]
    async fn basic_stays_on_its_origin_and_git_read_paths() {
        let mut origin =
            Url::parse("https://x%2Dtoken:one%2Etwo.three@knot.example/did:plc:source.git")
                .unwrap();
        let credentials = GitCredentials::take(&mut origin).unwrap();
        assert_eq!(origin.as_str(), "https://knot.example/did:plc:source.git");
        let transport = credentials.transport(Arc::new(FakeHttp::new(|request: &HttpRequest| {
            let auth = &request.headers[header::AUTHORIZATION];
            assert_eq!(auth, "Basic eC10b2tlbjpvbmUudHdvLnRocmVl");
            assert!(auth.is_sensitive());
            Ok(HttpResponse {
                status: http::StatusCode::OK,
                headers: Default::default(),
                body: bytes::Bytes::new(),
            })
        })));
        for url in [
            "https://other.example/did:plc:source.git/info/refs?service=git-upload-pack",
            "https://knot.example:8443/did:plc:source.git/info/refs?service=git-upload-pack",
            "https://knot.example/did:plc:other/info/refs?service=git-upload-pack",
            "https://knot.example/did:plc:source.git/info/refs?service=git-receive-pack",
            "https://knot.example/did:plc:source-malicious/info/refs?service=git-upload-pack",
            "https://knot.example/did:plc:source.git/git-upload-archive",
            "https://knot.example/did:plc:source.git/info/lfs/objects/not-an-oid",
            "https://extra@knot.example/did:plc:source.git/info/refs?service=git-upload-pack",
            "https://knot.example/did:plc:source/info/refs?service=git-upload-pack",
        ] {
            assert!(
                transport
                    .execute(HttpRequest::get(Url::parse(url).unwrap()))
                    .await
                    .is_err(),
                "{url}"
            );
        }
        let read = "https://knot.example/did:plc:source.git/info/refs?service=git-upload-pack";
        assert!(
            transport
                .execute(HttpRequest::get(Url::parse(read).unwrap()))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn authenticated_git_discovery_does_not_follow_redirects() {
        let mut source = Url::parse("https://x-token:secret@knot.example/did:plc:source").unwrap();
        let auth = GitCredentials::take(&mut source).unwrap();
        let http = auth.transport(Arc::new(FakeHttp::new(|request: &HttpRequest| {
            assert!(request.headers.contains_key(header::AUTHORIZATION));
            let mut headers = http::HeaderMap::new();
            headers.insert(
                header::LOCATION,
                HeaderValue::from_static("https://other.example/receive"),
            );
            Ok(HttpResponse {
                status: http::StatusCode::TEMPORARY_REDIRECT,
                headers,
                body: bytes::Bytes::new(),
            })
        })));
        assert!(matches!(
            knot_pack::remote_refs(http.as_ref(), &source, &["HEAD"]).await,
            Err(knot_pack::FetchError::Status(_))
        ));
    }
}
