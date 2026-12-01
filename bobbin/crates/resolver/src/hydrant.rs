use std::sync::Arc;

use bobbin_runtime::{HttpRequest, HttpResponseHead, HttpTransport, NetworkError};
use bobbin_types::ids::nsid_static;
use bytes::{Bytes, BytesMut};
use futures::TryStreamExt;
use http::{HeaderMap, StatusCode};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use url::Url;

const MAX_BODY_BYTES: u64 = 64 * 1024;
const MAX_LIST_HOSTS_BYTES: u64 = 4 * 1024 * 1024;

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
    #[error("listHosts has too many pages, more than {0} pages")]
    HostsOverrun(usize),
    #[error("decode response: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("stream chunk {0} doesn't match its hash")]
    ChunkMismatch(String),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedHost {
    hostname: String,
    #[serde(default)]
    status: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostsPage {
    #[serde(default)]
    hosts: Vec<ListedHost>,
    cursor: Option<String>,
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

#[derive(Clone)]
pub(crate) struct KnotIdentity {
    pub host: Option<String>,
    pub is_repo: bool,
}

fn knot_identity(did: &Did<DefaultStr>, services: &[DescribedService]) -> KnotIdentity {
    let find = |id: &str| {
        services
            .iter()
            .find(|service| service.id == id || service.id.strip_prefix(did.as_str()) == Some(id))
    };
    let knot = find("#tangled_knot");
    // TODO(post-1.0): remove legacy `#atproto_pds` fallback
    let host = knot.or_else(|| find("#atproto_pds")).and_then(|service| {
        let url = Url::parse(service.endpoint.as_str()?).ok()?;
        Some(url[url::Position::BeforeHost..url::Position::AfterPort].to_owned())
    });
    KnotIdentity {
        host,
        is_repo: knot.is_some(),
    }
}

#[derive(Debug, Deserialize)]
struct RepoStatus {
    active: bool,
    status: Option<String>,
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

    pub fn xrpc_url(&self, nsid: &Nsid<DefaultStr>) -> Result<Url, HydrantError> {
        self.endpoint(["xrpc", nsid.as_ref()])
    }

    /// the id of the newest event hydrant has stored, `None` while it stores none.
    /// a `cursor=0` replay has delivered everything hydrant held at the time of
    /// asking once it passes this id
    pub async fn stream_head(&self) -> Result<Option<u64>, HydrantError> {
        let bytes = self
            .get(self.endpoint(["stream", "head"])?, MAX_BODY_BYTES)
            .await?;
        Ok(serde_json::from_slice::<StreamHead>(&bytes)?.id)
    }

    /// a 404 means hydrant isn't building stream chunks
    pub async fn stream_manifest(&self) -> Result<Option<StreamManifest>, HydrantError> {
        let url = self.endpoint(["stream", "manifest"])?;
        let Some(bytes) = found(self.get(url, MAX_BODY_BYTES).await)? else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_slice(&bytes)?))
    }

    /// still zstd compressed
    pub async fn stream_chunk(&self, chunk: &StreamChunk) -> Result<Bytes, HydrantError> {
        let url = self.endpoint(["stream", "chunk", &chunk.sha256])?;
        let bytes = self.get(url, chunk.bytes).await?.freeze();
        let hex: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if hex != chunk.sha256 {
            return Err(HydrantError::ChunkMismatch(chunk.sha256.clone()));
        }
        Ok(bytes)
    }

    /// a 404 means hydrant doesn't track the repo
    pub async fn repo_active(&self, did: &Did<DefaultStr>) -> Result<Option<bool>, HydrantError> {
        Ok(self.repo_status(did).await?.map(|repo| repo.active))
    }

    /// hydrant wipes a deleted account's records but keeps its status
    pub async fn account_deleted(&self, did: &Did<DefaultStr>) -> Result<bool, HydrantError> {
        Ok(self
            .repo_status(did)
            .await?
            .is_some_and(|repo| !repo.active && repo.status.as_deref() == Some("deleted")))
    }

    async fn repo_status(&self, did: &Did<DefaultStr>) -> Result<Option<RepoStatus>, HydrantError> {
        let mut url = self.xrpc_url(&nsid_static("com.atproto.sync.getRepoStatus"))?;
        url.query_pairs_mut().append_pair("did", did.as_str());
        let Some(bytes) = found(self.get(url, MAX_BODY_BYTES).await)? else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_slice(&bytes)?))
    }

    pub async fn list_hosts(&self) -> Result<Vec<String>, HydrantError> {
        let mut hosts = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..100 {
            let mut url = self.xrpc_url(&nsid_static("com.atproto.sync.listHosts"))?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs.append_pair("limit", "1000");
                if let Some(cursor) = cursor.as_deref() {
                    pairs.append_pair("cursor", cursor);
                }
            }
            let bytes = self.get(url, MAX_LIST_HOSTS_BYTES).await?;
            let page: HostsPage = serde_json::from_slice(&bytes)?;
            hosts.extend(
                page.hosts
                    .into_iter()
                    .filter(|host| host.status.as_deref() != Some("banned"))
                    .map(|host| host.hostname),
            );
            cursor = page.cursor;
            if cursor.is_none() {
                break;
            }
        }
        if cursor.is_some() {
            return Err(HydrantError::HostsOverrun(100));
        }
        Ok(hosts)
    }

    /// the host in a did's `#tangled_knot` service, `None` when its doc names no knot
    pub async fn repo_knot(&self, did: &Did<DefaultStr>) -> Result<Option<String>, HydrantError> {
        Ok(self.knot_identity(did).await?.host)
    }

    pub(crate) async fn knot_identity(
        &self,
        did: &Did<DefaultStr>,
    ) -> Result<KnotIdentity, HydrantError> {
        // the only hydrant endpoint with the raw doc, the rest are minidocs without services
        let mut url = self.endpoint(["xrpc", "com.atproto.repo.describeRepo"])?;
        url.query_pairs_mut().append_pair("repo", did.as_str());
        let bytes = self.get(url, MAX_BODY_BYTES).await?;
        let described = serde_json::from_slice::<DescribedRepo>(&bytes)?;
        Ok(knot_identity(did, &described.did_doc.service))
    }

    async fn get(&self, url: Url, limit: u64) -> Result<BytesMut, HydrantError> {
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
        read_bounded(resp, limit).await
    }
}

fn found<T>(result: Result<T, HydrantError>) -> Result<Option<T>, HydrantError> {
    match result {
        Err(HydrantError::Upstream(StatusCode::NOT_FOUND)) => Ok(None),
        result => result.map(Some),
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
    use bobbin_testkit::did;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn client(server: &MockServer) -> HydrantClient {
        HydrantClient::new(
            Url::parse(&server.uri()).unwrap(),
            ReqwestHttp::shared(default_http_client().unwrap()),
        )
        .unwrap()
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
    async fn base_forms_all_address_the_same_endpoint() {
        let url = |base: &str| {
            HydrantClient::new(
                Url::parse(base).unwrap(),
                ReqwestHttp::shared(default_http_client().unwrap()),
            )
            .unwrap()
            .xrpc_url(&nsid_static("com.atproto.repo.describeRepo"))
            .unwrap()
            .to_string()
        };

        let xrpc = "xrpc/com.atproto.repo.describeRepo";
        assert_eq!(url("http://h:3099"), format!("http://h:3099/{xrpc}"));
        assert_eq!(url("http://h:3099/"), format!("http://h:3099/{xrpc}"));
        assert_eq!(url("wss://h/hydrant/"), format!("https://h/hydrant/{xrpc}"));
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
