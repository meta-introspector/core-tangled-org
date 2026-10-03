// a smart-http git remote: the artifacts repo behind a knot repo

use worker::{Fetch, Headers, Method, Request, RequestInit};

use crate::error::KnotError;
use crate::git::RefSnapshot;
use crate::pack;

#[derive(Clone, Debug)]
pub struct Remote {
    // e.g. https://<account>.artifacts.cloudflare.net/git/<namespace>/<repo>.git
    pub url: String,
    // an artifacts token; sent as a bearer
    pub token: Option<String>,
    pub object_format: &'static str,
}

impl Remote {
    fn endpoint(&self, suffix: &str) -> String {
        format!("{}/{suffix}", self.url.trim_end_matches('/'))
    }

    fn headers(&self, content_type: Option<&str>, accept: &str) -> Result<Headers, KnotError> {
        let headers = Headers::new();
        if let Some(content_type) = content_type {
            headers.set("Content-Type", content_type)?;
        }
        headers.set("Accept", accept)?;
        headers.set("Git-Protocol", "version=2")?;
        headers.set("User-Agent", "git/2.47.0 knot-worker/2")?;
        if let Some(token) = &self.token {
            headers.set("Authorization", &format!("Bearer {token}"))?;
        }
        Ok(headers)
    }

    async fn upload_pack(&self, body: Vec<u8>) -> Result<Vec<u8>, KnotError> {
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(self.headers(
                Some("application/x-git-upload-pack-request"),
                "application/x-git-upload-pack-result",
            )?)
            .with_body(Some(js_sys::Uint8Array::from(body.as_slice()).into()));
        let request = Request::new_with_init(&self.endpoint("git-upload-pack"), &init)?;
        let mut response = Fetch::Request(request).send().await?;
        let status = response.status_code();
        let bytes = response.bytes().await?;
        if !(200..300).contains(&status) {
            return Err(KnotError::upstream(format!(
                "git remote answered upload-pack with HTTP {status}: {}",
                String::from_utf8_lossy(&bytes[..bytes.len().min(256)])
            )));
        }
        Ok(bytes)
    }

    pub async fn ls_refs(&self) -> Result<RefSnapshot, KnotError> {
        let body = self
            .upload_pack(pack::ls_refs_request(self.object_format))
            .await?;
        pack::parse_ls_refs(&body)
    }

    pub async fn fetch_pack(
        &self,
        wants: &[gix_hash::ObjectId],
        haves: &[gix_hash::ObjectId],
    ) -> Result<Vec<u8>, KnotError> {
        let body = self
            .upload_pack(pack::fetch_request(self.object_format, wants, haves))
            .await?;
        pack::packfile_of(&body)
    }
}
