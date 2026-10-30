use std::sync::Arc;

use bobbin_runtime::{HttpRequest, HttpResponseHead, HttpTransport, NetworkError};
use bytes::{Bytes, BytesMut};
use futures::TryStreamExt;
use http::{HeaderMap, StatusCode};
use jacquard_common::DefaultStr;
use jacquard_common::types::crypto::PublicKey;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::Handle;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use thiserror::Error;
use tracing::debug;
use url::Url;

use crate::identity::MiniDoc;

const MAX_BODY_BYTES: u64 = 64 * 1024;

#[derive(Debug, Error)]
pub enum HydrantError {
    #[error("invalid base url scheme: {0}")]
    BadScheme(String),
    #[error("network: {0}")]
    Network(#[from] NetworkError),
    #[error("upstream returned status {0}")]
    Upstream(StatusCode),
    #[error("response body exceeded {limit} bytes")]
    BodyTooLarge { limit: u64 },
    #[error("decode response: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("stream chunk {0} doesn't match its hash")]
    ChunkMismatch(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RepoIdentity {
    Live(MiniDoc),
    Dead,
}

#[derive(Debug, Deserialize)]
struct DescribedRepo {
    #[serde(rename = "didDoc")]
    did_doc: DescribedDoc,
}

#[derive(Debug, Deserialize)]
struct DescribedDoc {
    #[serde(default)]
    service: Vec<DescribedService>,
}

#[derive(Debug, Deserialize)]
struct DescribedService {
    id: String,
    #[serde(rename = "serviceEndpoint")]
    endpoint: serde_json::Value,
}

fn knot_host(did: &Did<DefaultStr>, services: &[DescribedService]) -> Option<String> {
    let find = |id: &str| {
        services
            .iter()
            .find(|service| service.id == id || service.id.strip_prefix(did.as_str()) == Some(id))
    };
    // TODO(post-1.0): remove legacy `#atproto_pds` fallback
    let service = find("#tangled_knot").or_else(|| find("#atproto_pds"))?;
    let url = Url::parse(service.endpoint.as_str()?).ok()?;
    Some(url[url::Position::BeforeHost..url::Position::AfterPort].to_owned())
}

#[derive(Debug, Deserialize)]
struct RepoInfo {
    #[serde(default)]
    handle: Option<Handle<DefaultStr>>,
    #[serde(default)]
    pds: Option<Url>,
    #[serde(default, with = "crate::identity::signing_key")]
    signing_key: Option<PublicKey<'static>>,
    #[serde(default)]
    status: Option<RepoStatus>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum RepoStatus {
    Synced,
    Desynchronized,
    Throttled,
    Error,
    Deactivated,
    Takendown,
    Suspended,
    Deleted,
    Unknown(String),
}

impl RepoStatus {
    fn is_live(&self) -> bool {
        !matches!(
            self,
            Self::Deactivated | Self::Takendown | Self::Suspended | Self::Deleted
        )
    }
}

impl<'de> Deserialize<'de> for RepoStatus {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Cow::<'de, str>::deserialize(deserializer)?;
        Ok(match raw.as_ref() {
            "synced" => Self::Synced,
            "desynchronized" => Self::Desynchronized,
            "throttled" => Self::Throttled,
            "deactivated" => Self::Deactivated,
            "takendown" => Self::Takendown,
            "suspended" => Self::Suspended,
            "deleted" => Self::Deleted,
            // hydrant writes the message inline as error(..)
            other if other.starts_with("error(") => Self::Error,
            other => Self::Unknown(other.to_owned()),
        })
    }
}

#[derive(Debug, Deserialize)]
struct StreamHead {
    id: Option<u64>,
}

/// pick up `/stream` after `through` to end where a replay from 0 does
#[derive(Clone, Debug, Deserialize)]
pub struct StreamManifest {
    pub stream: String,
    pub through: Option<u64>,
    pub chunks: Vec<StreamChunk>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct StreamChunk {
    pub first: u64,
    pub last: u64,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone)]
pub struct HydrantClient {
    http: Arc<dyn HttpTransport>,
    base: Url,
}

impl std::fmt::Debug for HydrantClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HydrantClient")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl HydrantClient {
    // takes the websocket schemes too, callers share the stream's base url
    pub fn new(base: Url, http: Arc<dyn HttpTransport>) -> Result<Self, HydrantError> {
        let mut base = base;
        let scheme = match base.scheme() {
            "http" | "ws" => "http",
            "https" | "wss" => "https",
            other => return Err(HydrantError::BadScheme(other.to_owned())),
        };
        base.set_scheme(scheme)
            .map_err(|()| HydrantError::BadScheme(scheme.to_owned()))?;
        Ok(Self { http, base })
    }

    // segment-wise so the colons in a did escape instead of parsing as a scheme
    fn endpoint<'a>(
        &self,
        segments: impl IntoIterator<Item = &'a str>,
    ) -> Result<Url, HydrantError> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|()| HydrantError::BadScheme(self.base.scheme().to_owned()))?
            .pop_if_empty()
            .extend(segments);
        Ok(url)
    }

    pub fn xrpc_url(&self, nsid: &str) -> Result<Url, HydrantError> {
        self.endpoint(["xrpc", nsid])
    }

    fn repo_url(&self, did: &Did<DefaultStr>) -> Result<Url, HydrantError> {
        self.endpoint(["repos", did.as_str()])
    }

    /// the id of the newest event hydrant has stored, `None` while it stores none.
    /// a `cursor=0` replay has delivered everything hydrant held at the time of
    /// asking once it passes this id
    pub async fn stream_head(&self) -> Result<Option<u64>, HydrantError> {
        let resp = self
            .http
            .execute(HttpRequest {
                url: self.endpoint(["stream", "head"])?,
                headers: HeaderMap::new(),
            })
            .await?;
        if resp.status != StatusCode::OK {
            return Err(HydrantError::Upstream(resp.status));
        }
        let bytes = read_bounded(resp, MAX_BODY_BYTES).await?;
        Ok(serde_json::from_slice::<StreamHead>(&bytes)?.id)
    }

    /// a 404 means hydrant isn't building stream chunks
    pub async fn stream_manifest(&self) -> Result<Option<StreamManifest>, HydrantError> {
        let url = self.endpoint(["stream", "manifest"])?;
        let resp = self
            .http
            .execute(HttpRequest {
                url,
                headers: HeaderMap::new(),
            })
            .await?;
        match resp.status {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Ok(None),
            other => return Err(HydrantError::Upstream(other)),
        }
        let bytes = read_bounded(resp, MAX_BODY_BYTES).await?;
        Ok(Some(serde_json::from_slice(&bytes)?))
    }

    /// still zstd compressed
    pub async fn stream_chunk(&self, chunk: &StreamChunk) -> Result<Bytes, HydrantError> {
        let resp = self
            .http
            .execute(HttpRequest {
                url: self.endpoint(["stream", "chunk", &chunk.sha256])?,
                headers: HeaderMap::new(),
            })
            .await?;
        if resp.status != StatusCode::OK {
            return Err(HydrantError::Upstream(resp.status));
        }
        let bytes = read_bounded(resp, chunk.bytes).await?.freeze();
        let digest = Sha256::digest(&bytes);
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        if hex != chunk.sha256 {
            return Err(HydrantError::ChunkMismatch(chunk.sha256.clone()));
        }
        Ok(bytes)
    }

    /// the host in a did's `#tangled_knot` service, `None` when its doc names no knot
    pub async fn repo_knot(&self, did: &Did<DefaultStr>) -> Result<Option<String>, HydrantError> {
        // the only hydrant endpoint with the raw doc, the rest are minidocs without services
        let mut url = self.endpoint(["xrpc", "com.atproto.repo.describeRepo"])?;
        url.query_pairs_mut().append_pair("repo", did.as_str());
        let resp = self
            .http
            .execute(HttpRequest {
                url,
                headers: HeaderMap::new(),
            })
            .await?;
        if resp.status != StatusCode::OK {
            return Err(HydrantError::Upstream(resp.status));
        }
        let bytes = read_bounded(resp, MAX_BODY_BYTES).await?;
        let described = serde_json::from_slice::<DescribedRepo>(&bytes)?;
        Ok(knot_host(did, &described.did_doc.service))
    }

    /// `None` when hydrant does not track the repo or has no handle for it
    pub async fn repo_identity(
        &self,
        did: &Did<DefaultStr>,
    ) -> Result<Option<RepoIdentity>, HydrantError> {
        let url = self.repo_url(did)?;

        let resp = self
            .http
            .execute(HttpRequest {
                url,
                headers: HeaderMap::new(),
            })
            .await?;
        match resp.status {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Ok(None),
            other => return Err(HydrantError::Upstream(other)),
        }

        let bytes = read_bounded(resp, MAX_BODY_BYTES).await?;
        let info = serde_json::from_slice::<RepoInfo>(&bytes)?;
        if let Some(RepoStatus::Unknown(status)) = info.status.as_ref() {
            debug!(did = did.as_str(), status, "unknown hydrant repo status");
        }
        if !info.status.as_ref().is_none_or(RepoStatus::is_live) {
            return Ok(Some(RepoIdentity::Dead));
        }
        Ok(info.handle.map(|handle| {
            RepoIdentity::Live(MiniDoc {
                did: did.clone(),
                handle,
                pds: info.pds,
                signing_key: info.signing_key,
            })
        }))
    }
}

async fn read_bounded(resp: HttpResponseHead, limit: u64) -> Result<BytesMut, HydrantError> {
    if resp.content_length.is_some_and(|len| len > limit) {
        return Err(HydrantError::BodyTooLarge { limit });
    }
    resp.body
        .map_err(HydrantError::Network)
        .try_fold(BytesMut::new(), |mut acc, chunk| async move {
            if (acc.len() as u64).saturating_add(chunk.len() as u64) > limit {
                return Err(HydrantError::BodyTooLarge { limit });
            }
            acc.extend_from_slice(&chunk);
            Ok(acc)
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_runtime::ReqwestHttp;
    use bobbin_slingshot_client::default_http_client;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn did(value: &str) -> Did<DefaultStr> {
        Did::new_owned(value).unwrap()
    }

    fn key(value: &str) -> PublicKey<'static> {
        PublicKey::decode_owned(value).unwrap()
    }

    async fn client(server: &MockServer) -> HydrantClient {
        HydrantClient::new(
            Url::parse(&server.uri()).unwrap(),
            ReqwestHttp::shared(default_http_client().unwrap()),
        )
        .unwrap()
    }

    fn handle_of(found: Option<RepoIdentity>) -> Option<Handle<DefaultStr>> {
        match found {
            Some(RepoIdentity::Live(doc)) => Some(doc.handle),
            Some(RepoIdentity::Dead) | None => None,
        }
    }

    #[tokio::test]
    async fn live_repo_yields_a_whole_minidoc() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/did:plc:dawn"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:dawn",
                "status": "synced",
                "tracked": true,
                "handle": "ptr.pet",
                "pds": "https://pds.example.com/",
                "signing_key": "zQ3shSiLsnqpyQ4SfDTT1D8qzFEoeYT8rSDXW6o8pVY7VcRBJ",
            })))
            .mount(&server)
            .await;

        let subject = did("did:plc:dawn");
        let found = client(&server).await.repo_identity(&subject).await;
        assert_eq!(
            found.unwrap(),
            Some(RepoIdentity::Live(MiniDoc {
                did: subject,
                handle: Handle::new_owned("ptr.pet").unwrap(),
                pds: Some(Url::parse("https://pds.example.com/").unwrap()),
                signing_key: Some(key("zQ3shSiLsnqpyQ4SfDTT1D8qzFEoeYT8rSDXW6o8pVY7VcRBJ")),
            }))
        );
    }

    #[tokio::test]
    async fn untracked_repo_is_a_miss_not_an_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/did:plc:nobody"))
            .respond_with(ResponseTemplate::new(404).set_body_string("repository not found"))
            .mount(&server)
            .await;

        let found = client(&server)
            .await
            .repo_identity(&did("did:plc:nobody"))
            .await;
        assert_eq!(found.unwrap(), None);
    }

    #[tokio::test]
    async fn tracked_repo_without_a_handle_is_a_miss() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/did:plc:blank"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:blank",
                "status": "backfilling",
                "tracked": true,
            })))
            .mount(&server)
            .await;

        let found = client(&server)
            .await
            .repo_identity(&did("did:plc:blank"))
            .await;
        assert_eq!(found.unwrap(), None);
    }

    #[tokio::test]
    async fn dead_accounts_suppress_the_handle() {
        for status in ["deactivated", "takendown", "suspended", "deleted"] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/repos/did:plc:gone"))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "did": "did:plc:gone",
                    "status": status,
                    "tracked": true,
                    "handle": "gone.example.com",
                })))
                .mount(&server)
                .await;

            let found = client(&server)
                .await
                .repo_identity(&did("did:plc:gone"))
                .await;
            assert_eq!(found.unwrap(), Some(RepoIdentity::Dead), "{status}");
        }
    }

    #[tokio::test]
    async fn degraded_statuses_keep_the_handle() {
        for status in ["desynchronized", "throttled", "error(bad commit)"] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/repos/did:plc:behind"))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "did": "did:plc:behind",
                    "status": status,
                    "tracked": true,
                    "handle": "behind.example.com",
                })))
                .mount(&server)
                .await;

            let found = client(&server)
                .await
                .repo_identity(&did("did:plc:behind"))
                .await;
            assert_eq!(
                handle_of(found.unwrap()),
                Some(Handle::new_owned("behind.example.com").unwrap()),
                "{status}"
            );
        }
    }

    #[tokio::test]
    async fn an_unknown_status_still_keeps_the_handle() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/did:plc:future"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:future",
                "status": "quarantined",
                "tracked": true,
                "handle": "future.example.com",
            })))
            .mount(&server)
            .await;

        let found = client(&server)
            .await
            .repo_identity(&did("did:plc:future"))
            .await;
        assert_eq!(
            handle_of(found.unwrap()),
            Some(Handle::new_owned("future.example.com").unwrap())
        );
    }

    #[tokio::test]
    async fn malformed_hints_are_a_decode_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/did:plc:junk"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:plc:junk",
                "status": "synced",
                "tracked": true,
                "handle": "junk.example.com",
                "pds": "not a url",
            })))
            .mount(&server)
            .await;

        let found = client(&server)
            .await
            .repo_identity(&did("did:plc:junk"))
            .await;
        assert!(matches!(found, Err(HydrantError::Decode(_))), "{found:?}");
    }

    #[tokio::test]
    async fn real_hydrant_bytes_decode() {
        let body = r#"{"did":"did:web:guestbook.gaze.systems","status":"desynchronized","tracked":true,"rev":"3mrpybqh4fs2p","data":"bafyreidbnwzu3biimfmzqtuub4j3uap7xvn3kbwsa4sgwbimclgebrxc4i","handle":"guestbook.gaze.systems","pds":"https://gaze.systems/","signing_key":"zQ3shSiLsnqpyQ4SfDTT1D8qzFEoeYT8rSDXW6o8pVY7VcRBJ","last_updated_at":"2026-08-07T10:24:13Z"}"#;
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/did:web:guestbook.gaze.systems"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
            .mount(&server)
            .await;

        let found = client(&server)
            .await
            .repo_identity(&did("did:web:guestbook.gaze.systems"))
            .await;
        assert_eq!(
            found.unwrap(),
            Some(RepoIdentity::Live(MiniDoc {
                did: did("did:web:guestbook.gaze.systems"),
                handle: Handle::new_owned("guestbook.gaze.systems").unwrap(),
                pds: Some(Url::parse("https://gaze.systems/").unwrap()),
                signing_key: Some(key("zQ3shSiLsnqpyQ4SfDTT1D8qzFEoeYT8rSDXW6o8pVY7VcRBJ")),
            }))
        );
    }

    #[tokio::test]
    async fn did_is_escaped_into_the_path() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/did:web:guestbook.gaze.systems"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "did": "did:web:guestbook.gaze.systems",
                "status": "synced",
                "tracked": true,
                "handle": "guestbook.gaze.systems",
            })))
            .mount(&server)
            .await;

        let found = client(&server)
            .await
            .repo_identity(&did("did:web:guestbook.gaze.systems"))
            .await;
        assert!(matches!(found.unwrap(), Some(RepoIdentity::Live(_))));
    }

    #[tokio::test]
    async fn websocket_base_is_accepted() {
        let client = HydrantClient::new(
            Url::parse("ws://127.0.0.1:3099").unwrap(),
            ReqwestHttp::shared(default_http_client().unwrap()),
        )
        .unwrap();
        assert_eq!(client.base.scheme(), "http");
    }

    #[tokio::test]
    async fn base_forms_all_address_the_same_repo() {
        let subject = did("did:plc:dawn");
        let url = |base: &str| {
            HydrantClient::new(
                Url::parse(base).unwrap(),
                ReqwestHttp::shared(default_http_client().unwrap()),
            )
            .unwrap()
            .repo_url(&subject)
            .unwrap()
            .to_string()
        };

        assert_eq!(url("http://h:3099"), "http://h:3099/repos/did:plc:dawn");
        assert_eq!(url("http://h:3099/"), "http://h:3099/repos/did:plc:dawn");
        assert_eq!(
            url("wss://h/hydrant/"),
            "https://h/hydrant/repos/did:plc:dawn"
        );
    }

    #[tokio::test]
    async fn stream_head_reads_the_newest_event_id() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/hydrant/stream/head"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"id": 289455})),
            )
            .mount(&server)
            .await;

        let client = HydrantClient::new(
            Url::parse(&format!("{}/hydrant/", server.uri())).unwrap(),
            ReqwestHttp::shared(default_http_client().unwrap()),
        )
        .unwrap();
        assert_eq!(client.stream_head().await.unwrap(), Some(289455));
    }

    #[tokio::test]
    async fn an_empty_stream_has_no_head() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/stream/head"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"id": null})))
            .mount(&server)
            .await;

        assert_eq!(client(&server).await.stream_head().await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_hydrant_without_stream_head_is_an_upstream_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/stream/head"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;

        let err = client(&server).await.stream_head().await.unwrap_err();
        assert!(
            matches!(err, HydrantError::Upstream(StatusCode::NOT_FOUND)),
            "got {err:?}"
        );
    }

    fn described(services: serde_json::Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "did": "did:plc:kelp",
            "handle": "handle.invalid",
            "handleIsCorrect": false,
            "collections": [],
            "didDoc": { "id": "did:plc:kelp", "service": services },
        }))
    }

    #[tokio::test]
    async fn repo_knot_takes_the_host_of_the_tangled_knot_service() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.describeRepo"))
            .and(query_param("repo", "did:plc:kelp"))
            .respond_with(described(serde_json::json!([
                {
                    "id": "#atproto_pds",
                    "type": "AtprotoPersonalDataServer",
                    "serviceEndpoint": "https://knot.example.com",
                },
                {
                    "id": "did:plc:kelp#tangled_knot",
                    "type": "TangledKnot",
                    "serviceEndpoint": "https://knot.example.com:8443/repo/abc",
                },
            ])))
            .mount(&server)
            .await;

        let knot = client(&server).await.repo_knot(&did("did:plc:kelp")).await;
        assert_eq!(knot.unwrap().as_deref(), Some("knot.example.com:8443"));
    }

    #[tokio::test]
    async fn repo_knot_falls_back_to_the_legacy_pds_service() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/com.atproto.repo.describeRepo"))
            .respond_with(described(serde_json::json!([{
                "id": "#atproto_pds",
                "type": "AtprotoPersonalDataServer",
                "serviceEndpoint": "https://pds.example.com",
            }])))
            .mount(&server)
            .await;

        let knot = client(&server).await.repo_knot(&did("did:plc:kelp")).await;
        assert_eq!(knot.unwrap().as_deref(), Some("pds.example.com"));
    }
}
