use std::sync::Arc;

use http::{HeaderValue, Method, header};
use knot_runtime::{HttpFuture, HttpRequest, HttpTransport, NetworkError, StreamFuture};
use knot_types::RepoDid;
use service_jwt::link::GIT_FRAGMENT;
use url::{Origin, Url};

pub(crate) fn is_link(url: &Url) -> bool {
    url.fragment()
        .is_some_and(|fragment| fragment.starts_with(GIT_FRAGMENT))
}

#[derive(Clone)]
pub(crate) struct LinkedGit {
    url: Url,
    repo_path: String,
    auth: HeaderValue,
}

impl LinkedGit {
    pub(crate) fn from_url(url: &Url) -> Option<Self> {
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
        {
            return None;
        }
        let token = url.fragment()?.strip_prefix(GIT_FRAGMENT)?;
        if token.len() > 4096
            || token.split('.').count() != 3
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return None;
        }
        let path = url.path().strip_suffix(".git").unwrap_or(url.path());
        let (_, did) = path.rsplit_once('/')?;
        RepoDid::new(did).ok()?;
        let repo_path = path.to_owned();
        let mut url = url.clone();
        url.set_path(&repo_path);
        url.set_fragment(None);
        let mut auth = HeaderValue::from_str(&format!("Bearer {token}")).ok()?;
        auth.set_sensitive(true);
        Some(Self {
            url,
            repo_path,
            auth,
        })
    }

    pub(crate) fn url(&self) -> &Url {
        &self.url
    }

    pub(crate) fn transport(&self, http: Arc<dyn HttpTransport>) -> Arc<dyn HttpTransport> {
        Arc::new(LinkedTransport {
            http,
            origin: self.url.origin(),
            repo_path: self.repo_path.clone(),
            auth: self.auth.clone(),
        })
    }
}

struct LinkedTransport {
    http: Arc<dyn HttpTransport>,
    origin: Origin,
    repo_path: String,
    auth: HeaderValue,
}

impl LinkedTransport {
    fn attach(&self, mut request: HttpRequest) -> Result<HttpRequest, NetworkError> {
        let refused =
            || NetworkError::Request("private source request is outside its git link".into());
        if request.url.origin() != self.origin
            || request.url.fragment().is_some()
            || !request.url.username().is_empty()
            || request.url.password().is_some()
        {
            return Err(refused());
        }
        let path = request
            .url
            .path()
            .strip_prefix(&self.repo_path)
            .ok_or_else(refused)?;
        let path = path.strip_prefix(".git").unwrap_or(path);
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
            .insert(header::AUTHORIZATION, self.auth.clone());
        Ok(request)
    }
}

impl HttpTransport for LinkedTransport {
    fn execute(&self, request: HttpRequest) -> HttpFuture {
        match self.attach(request) {
            Ok(request) => self.http.execute(request),
            Err(error) => Box::pin(async { Err(error) }),
        }
    }

    fn execute_streamed(&self, request: HttpRequest) -> StreamFuture {
        match self.attach(request) {
            Ok(request) => self.http.execute_streamed(request),
            Err(error) => Box::pin(async { Err(error) }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use knot_runtime::{FakeHttp, HttpResponse};

    #[tokio::test]
    async fn a_link_bearer_stays_on_its_origin_and_read_paths() {
        let origin =
            Url::parse("https://knot.example/did:plc:source#tangled-read=one.two.three").unwrap();
        let link = LinkedGit::from_url(&origin).unwrap();
        let transport = link.transport(Arc::new(FakeHttp::new(|request: &HttpRequest| {
            let auth = &request.headers[header::AUTHORIZATION];
            assert_eq!(auth, "Bearer one.two.three");
            assert!(auth.is_sensitive());
            Ok(HttpResponse {
                status: http::StatusCode::OK,
                headers: Default::default(),
                body: bytes::Bytes::new(),
            })
        })));
        for url in [
            "https://other.example/did:plc:source/info/refs?service=git-upload-pack",
            "https://knot.example:8443/did:plc:source/info/refs?service=git-upload-pack",
            "https://knot.example/did:plc:other/info/refs?service=git-upload-pack",
            "https://knot.example/did:plc:source/info/refs?service=git-receive-pack",
        ] {
            assert!(
                transport
                    .execute(HttpRequest::get(Url::parse(url).unwrap()))
                    .await
                    .is_err(),
                "{url}"
            );
        }
        let read = "https://knot.example/did:plc:source/info/refs?service=git-upload-pack";
        assert!(
            transport
                .execute(HttpRequest::get(Url::parse(read).unwrap()))
                .await
                .is_ok()
        );
    }
}
