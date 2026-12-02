use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use bytes::Bytes;
use cid::Cid;
use futures::{StreamExt, TryStreamExt};
use ipld_core::ipld::Ipld;

use crate::query::ValidatedQuery;
use jacquard_repo::RepoError;
use jacquard_repo::car::write_car_bytes;
use jacquard_repo::storage::BlockStore;
use knot_acl::{ReadGrant, Viewer};
use knot_git::Repo;
use knot_record::blocks::GitBlocks;
use knot_record::chain::{self, ChainTip};
use knot_runtime::Signer as _;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{Handle, KnotHostname, RecordCid, RecordCollection, RepoDid, UriRkey};
use serde::Deserialize;
use serde_json::Value;

use crate::ResponseLimit;
use crate::error::XrpcError;
use crate::query::{Limit, Offset};
use crate::run_blocking;
use crate::{Method, XrpcState};

const CAR_CONTENT_TYPE: &str = "application/vnd.ipld.car";
const LIST_RECORDS_DEFAULT: usize = 50;
const LIST_RECORDS_MAX: usize = 100;
const LIST_REPOS_DEFAULT: usize = 500;
const LIST_REPOS_MAX: usize = 1000;
const GET_BLOCKS_CIDS_MAX: usize = 1000;

fn repo_not_found(did: &str) -> XrpcError {
    XrpcError::named(
        StatusCode::BAD_REQUEST,
        XrpcError::REPO_NOT_FOUND,
        format!("couldn't find repo: {did}"),
    )
}

pub(crate) fn record_value(bytes: &[u8]) -> Result<Value, XrpcError> {
    let decoded: Ipld = serde_ipld_dagcbor::from_slice(bytes)
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    json_of(&decoded).map_err(XrpcError::internal)
}

fn json_of(ipld: &Ipld) -> Result<Value, String> {
    match ipld {
        Ipld::Null => Ok(Value::Null),
        Ipld::Bool(boolean) => Ok(Value::Bool(*boolean)),
        Ipld::Integer(integer) => serde_json::Number::from_i128(*integer)
            .map(Value::Number)
            .ok_or_else(|| "an integer in the record is out of range for JSON".to_string()),
        Ipld::Float(float) => serde_json::Number::from_f64(*float)
            .map(Value::Number)
            .ok_or_else(|| "a non-finite float in the record doesn't fit JSON".to_string()),
        Ipld::String(string) => Ok(Value::String(string.clone())),
        Ipld::Link(cid) => Ok(serde_json::json!({ "$link": cid.to_string() })),
        Ipld::Bytes(bytes) => {
            use base64::Engine as _;
            Ok(serde_json::json!({
                "$bytes": base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes)
            }))
        }
        Ipld::List(items) => items
            .iter()
            .map(json_of)
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        Ipld::Map(fields) => fields
            .iter()
            .map(|(key, value)| json_of(value).map(|value| (key.clone(), value)))
            .collect::<Result<serde_json::Map<String, Value>, _>>()
            .map(Value::Object),
    }
}

fn record_not_found(uri: &str) -> XrpcError {
    XrpcError::named(
        StatusCode::BAD_REQUEST,
        "RecordNotFound",
        format!("couldn't locate record: {uri}"),
    )
}

fn handle_not_found(handle: &str) -> XrpcError {
    XrpcError::named(
        StatusCode::BAD_REQUEST,
        "HandleNotFound",
        format!("couldn't resolve handle to a repo here: {handle}"),
    )
}

fn storage(error: RepoError) -> XrpcError {
    XrpcError::internal(error.to_string())
}

/// One atproto repository this knot can serve:
/// the knot's own meta-repo under its `did:web`,
/// or a hosted repository under its repo DID.
pub(crate) struct AtprotoRepo {
    pub(crate) did: RepoDid,
    pub(crate) repo: Repo,
    // none for the knot's own repo because it holds no blobs
    pub(crate) grant: Option<ReadGrant>,
}

impl AtprotoRepo {
    fn blocks(&self, tip: &ChainTip) -> GitBlocks {
        GitBlocks::at(&self.repo, tip.blocks)
    }
}

#[derive(Debug, Clone)]
pub(crate) enum RepoSubject {
    Did(RepoDid),
    Host(KnotHostname),
}

impl RepoSubject {
    pub(crate) fn parse(raw: impl Into<String>) -> Result<Self, knot_types::ParseError> {
        let raw = raw.into();
        if raw.starts_with("did:") {
            RepoDid::new(raw).map(Self::Did)
        } else {
            KnotHostname::new(raw).map(Self::Host)
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Did(did) => did.as_str(),
            Self::Host(host) => host.as_str(),
        }
    }
}

impl serde::Serialize for RepoSubject {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for RepoSubject {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

pub(crate) async fn resolve_for_reader<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    subject: &RepoSubject,
    headers: &HeaderMap,
    method: &Method,
) -> Result<AtprotoRepo, XrpcError> {
    let viewer = match subject {
        RepoSubject::Did(did) => state.reader(headers, method, did).await?,
        RepoSubject::Host(_) => Viewer::anonymous(),
    };
    resolve(state, subject, &viewer, Some(method))
}

pub(crate) fn resolve<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    subject: &RepoSubject,
    viewer: &Viewer,
    method: Option<&Method>,
) -> Result<AtprotoRepo, XrpcError> {
    let self_hosted = match subject {
        RepoSubject::Did(did) => *did == state.knot_repo,
        RepoSubject::Host(host) => *host == state.knot_hostname,
    };
    if self_hosted {
        return Ok(AtprotoRepo {
            did: state.knot_repo.clone(),
            repo: state.repos.open_meta(&state.knot_did)?,
            grant: None,
        });
    }
    let RepoSubject::Did(did) = subject else {
        return Err(repo_not_found(subject.as_str()));
    };
    let grant = state.read_grant(did.clone(), viewer, method, || {
        repo_not_found(subject.as_str())
    })?;
    Ok(AtprotoRepo {
        repo: state.repos.open(&grant)?,
        did: grant.repo().clone(),
        grant: Some(grant),
    })
}

fn tip_of(repo: &Repo, did: &RepoDid) -> Result<ChainTip, XrpcError> {
    chain::tip(repo)?.ok_or_else(|| repo_not_found(did.as_str()))
}

pub(crate) fn records_in(
    found: &AtprotoRepo,
    collection: &str,
) -> Result<Vec<(UriRkey, Value)>, XrpcError> {
    let tip = tip_of(&found.repo, &found.did)?;
    let tree = chain::load_tree(&found.repo, &tip);
    let store = found.blocks(&tip);
    let prefix = format!("{collection}/");
    futures::executor::block_on(async {
        let mut records = Vec::new();
        for (key, cid) in tree.leaves().await.map_err(storage)? {
            let Some(rkey) = key
                .as_str()
                .strip_prefix(&prefix)
                .and_then(|rkey| UriRkey::new(rkey.to_owned()).ok())
            else {
                continue;
            };
            let Some(bytes) = store.get(&cid).await.map_err(storage)? else {
                continue;
            };
            records.push((rkey, record_value(&bytes)?));
        }
        Ok(records)
    })
}

fn car(response_limit: ResponseLimit, bytes: Vec<u8>) -> Result<Response, XrpcError> {
    if bytes.len() > response_limit.get() {
        return Err(XrpcError::request_too_large(format!(
            "the repository export is {} bytes over the {} byte response limit",
            bytes.len(),
            response_limit.get()
        )));
    }
    let mut response = Response::new(Body::from(bytes));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(CAR_CONTENT_TYPE),
    );
    Ok(response)
}

async fn serve_car<R>(
    found: AtprotoRepo,
    response_limit: ResponseLimit,
    collect: R,
) -> Result<Response, XrpcError>
where
    R: FnOnce(&AtprotoRepo, &ChainTip) -> Result<BTreeMap<Cid, Bytes>, XrpcError> + Send + 'static,
{
    run_blocking(move || {
        let tip = tip_of(&found.repo, &found.did)?;
        let commit_bytes = chain::commit_bytes(&found.repo, &tip)?;
        let commit_cid = chain::commit_cid(&commit_bytes)?;
        let mut blocks = collect(&found, &tip)?;
        blocks.insert(commit_cid, Bytes::from(commit_bytes));
        let bytes = futures::executor::block_on(write_car_bytes(commit_cid, blocks))
            .map_err(|error| XrpcError::internal(error.to_string()))?;
        car(response_limit, bytes)
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct RepoExportParams {
    pub(crate) did: RepoSubject,
    #[serde(default)]
    pub(crate) since: Option<crate::query::Since>,
}

pub(crate) const EXPORT_FRAME_WINDOW: usize = 5_000;
pub(crate) const GET_REPO_ROUTE: &str = "/xrpc/com.atproto.sync.getRepo";
pub(crate) const LIST_RECORDS_ROUTE: &str = "/xrpc/com.atproto.repo.listRecords";

pub(crate) async fn sync_get_repo<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<RepoExportParams>,
) -> Result<Response, XrpcError> {
    let found = resolve_for_reader(&state, &params.did, &headers, &method).await?;
    let response_limit = state.byte_limits.response;
    serve_car(found, response_limit, move |found, tip| {
        match &params.since {
            Some(since) => {
                frames_since_blocks(found, tip, since.tid().clone(), response_limit.get())
            }
            None => whole_tree_blocks(found, tip),
        }
    })
    .await
}

fn whole_tree_blocks(
    found: &AtprotoRepo,
    tip: &ChainTip,
) -> Result<BTreeMap<Cid, Bytes>, XrpcError> {
    let tree = chain::load_tree(&found.repo, tip);
    let store = found.blocks(tip);
    let root = tip.data;
    futures::executor::block_on(async move {
        let mut nodes = tree.collect_node_cids().await?;
        nodes.push(root);
        let leaves: Vec<Cid> = tree
            .leaves()
            .await?
            .into_iter()
            .map(|(_, cid)| cid)
            .collect();
        futures::stream::iter(nodes)
            .map(Ok)
            .and_then(|cid| block_or_corrupt(&store, cid))
            .chain(
                futures::stream::iter(leaves)
                    .map(Ok)
                    .try_filter_map(|cid| block_if_present(&store, cid)),
            )
            .try_collect::<BTreeMap<Cid, Bytes>>()
            .await
    })
    .map_err(|error: RepoError| XrpcError::internal(error.to_string()))
}

fn frames_since_blocks(
    found: &AtprotoRepo,
    tip: &ChainTip,
    since: jacquard_common::types::tid::Tid,
    limit: usize,
) -> Result<BTreeMap<Cid, Bytes>, XrpcError> {
    let traversed = chain::frames_after(
        &found.repo,
        tip.git,
        knot_types::UnixMicros::new(since.timestamp()),
        EXPORT_FRAME_WINDOW,
    );
    match traversed.end {
        chain::TraversalEnd::Limited => {
            return Err(XrpcError::invalid_request(
                "`since` is older than this knot's export window. Please fetch the whole repo \
                 without `since` instead, thanks.",
            ));
        }
        chain::TraversalEnd::Broken => {
            return Err(XrpcError::internal(
                "The chain wouldn't traverse back to `since`, so the export diff is \
                 unavailable. Please fetch the whole repo instead.",
            ));
        }
        chain::TraversalEnd::Exhausted => (),
    }
    let mut blocks = BTreeMap::new();
    traversed.found.iter().try_for_each(|(rev, frame)| {
        let (_header, message) = crate::firehose::commit_message(frame).ok_or_else(|| {
            XrpcError::internal(format!(
                "A stored frame at {rev} wouldn't parse as a commit."
            ))
        })?;
        let car = knot_record::car_blocks(&message.blocks).map_err(|error| {
            XrpcError::internal(format!(
                "A stored frame wouldn't read back as a CAR: {error}"
            ))
        })?;
        blocks.extend(car.blocks);
        if knot_record::chain::blocks_bytes(&blocks) > limit {
            return Err(XrpcError::request_too_large(
                "This response exceeds the configured maximum size. Please narrow the request, \
                 thanks.",
            ));
        }
        Ok::<_, XrpcError>(())
    })?;
    Ok(blocks)
}

#[derive(Deserialize)]
pub(crate) struct DidParams {
    pub(crate) did: RepoSubject,
}

pub(crate) async fn sync_get_latest_commit<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    axum::extract::Query(params): axum::extract::Query<DidParams>,
) -> Result<Response, XrpcError> {
    let found = resolve_for_reader(&state, &params.did, &headers, &method).await?;
    let response_limit = state.byte_limits.response;
    run_blocking(move || {
        let tip = tip_of(&found.repo, &found.did)?;
        let cid = chain::commit_cid(&chain::commit_bytes(&found.repo, &tip)?)?;
        crate::reads::json(
            serde_json::json!({ "cid": cid.to_string(), "rev": tip.rev.to_string() }),
            response_limit,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct SyncRecordParams {
    pub(crate) did: RepoSubject,
    pub(crate) collection: RecordCollection,
    pub(crate) rkey: UriRkey,
}

pub(crate) async fn sync_get_record<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<SyncRecordParams>,
) -> Result<Response, XrpcError> {
    let found = resolve_for_reader(&state, &params.did, &headers, &method).await?;
    let key = format!("{}/{}", params.collection, params.rkey);
    serve_car(found, state.byte_limits.response, |found, tip| {
        let tree = chain::load_tree(&found.repo, tip);
        let store = found.blocks(tip);
        futures::executor::block_on(async move {
            let leaves = tree.leaves().await?;
            let mut keys: Vec<&str> = leaves.iter().map(|(key, _)| key.as_str()).collect();
            keys.sort_unstable();
            let mut wanted = neighbors_of(&keys, &key);
            wanted.push(key.clone());
            let mut blocks = BTreeMap::new();
            for probe in wanted {
                tree.blocks_for_path(&probe, &mut blocks).await?;
            }
            if let Some(cid) = tree.get(&key).await? {
                blocks.extend([block_or_corrupt(&store, cid).await?]);
            }
            Ok::<BTreeMap<Cid, Bytes>, RepoError>(blocks)
        })
        .map_err(|error| XrpcError::internal(error.to_string()))
    })
    .await
}

fn neighbors_of(sorted: &[&str], key: &str) -> Vec<String> {
    let position = sorted.partition_point(|existing| *existing < key);
    [
        position
            .checked_sub(1)
            .and_then(|before| sorted.get(before)),
        sorted.get(position),
    ]
    .into_iter()
    .flatten()
    .map(|neighbor| (*neighbor).to_owned())
    .collect()
}

async fn block_or_corrupt(
    store: &GitBlocks,
    cid: Cid,
) -> jacquard_repo::error::Result<(Cid, Bytes)> {
    let bytes = store.get(&cid).await?.ok_or_else(|| {
        RepoError::storage(std::io::Error::other(format!(
            "the chain names block {cid} and the block store doesn't hold it"
        )))
    })?;
    Ok((cid, bytes))
}

async fn block_if_present(
    store: &GitBlocks,
    cid: Cid,
) -> jacquard_repo::error::Result<Option<(Cid, Bytes)>> {
    let block = store.get(&cid).await?.map(|bytes| (cid, bytes));
    if block.is_none() {
        tracing::error!(
            %cid,
            "the chain has a leaf whose block is missing from every store, so the car goes \
                out without it; the next reconcile takes its leaf out"
        );
    }
    Ok(block)
}

pub(crate) struct BlocksQuery {
    pub(crate) did: RepoSubject,
    pub(crate) cids: Vec<Cid>,
}

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for BlocksQuery {
    type Rejection = XrpcError;

    async fn from_request_parts(
        parts: &mut http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        let pairs = url::form_urlencoded::parse(parts.uri.query().unwrap_or_default().as_bytes());
        let did = pairs
            .clone()
            .find(|(key, _)| key == "did")
            .and_then(|(_, value)| RepoSubject::parse(value.to_string()).ok())
            .ok_or_else(|| {
                XrpcError::invalid_request("did must be a repository DID or a hostname")
            })?;
        let cids: Vec<Cid> = pairs
            .filter(|(key, _)| key == "cids")
            .map(|(_, value)| Cid::from_str(&value))
            .collect::<Result<_, _>>()
            .map_err(|_| XrpcError::invalid_request("a requested cid doesn't parse"))?;
        if cids.len() > GET_BLOCKS_CIDS_MAX {
            return Err(XrpcError::invalid_request(format!(
                "at most {GET_BLOCKS_CIDS_MAX} cids may be requested per call"
            )));
        }
        Ok(Self { did, cids })
    }
}

pub(crate) async fn sync_get_blocks<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    params: BlocksQuery,
) -> Result<Response, XrpcError> {
    let found = resolve_for_reader(&state, &params.did, &headers, &method).await?;
    let wanted = params.cids;
    serve_car(found, state.byte_limits.response, |found, tip| {
        let store = found.blocks(tip);
        futures::executor::block_on(async move {
            let mut blocks = BTreeMap::new();
            for cid in &wanted {
                if let Some(bytes) = store.get(cid).await? {
                    blocks.insert(*cid, bytes);
                }
            }
            Ok::<BTreeMap<Cid, Bytes>, RepoError>(blocks)
        })
        .map_err(|error| XrpcError::internal(error.to_string()))
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct ListReposParams {
    #[serde(default)]
    limit: Limit<LIST_REPOS_DEFAULT, LIST_REPOS_MAX>,
    #[serde(default)]
    cursor: Offset,
}

pub(crate) async fn sync_list_repos<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    axum::extract::Query(params): axum::extract::Query<ListReposParams>,
) -> Result<Response, XrpcError> {
    let knot_index::Resolved::Ready(public) = state.index.public_repos() else {
        return Err(crate::reads::warming());
    };
    let dids: Vec<RepoSubject> = std::iter::once(RepoSubject::Did(state.knot_repo.clone()))
        .chain(
            public
                .iter()
                .map(|public| RepoSubject::Did(public.repo().clone())),
        )
        .collect();
    let cursor = crate::query::next_cursor(
        params.cursor,
        params.limit,
        crate::query::Total::new(dids.len()),
    );
    let page: Vec<RepoSubject> = dids
        .into_iter()
        .skip(params.cursor.get())
        .take(params.limit.get())
        .collect();
    let response_limit = state.byte_limits.response;
    run_blocking(move || {
        let repos: Vec<Value> = page
            .iter()
            .filter_map(|did| {
                resolve(&state, did, &Viewer::anonymous(), None)
                    .and_then(|found| {
                        tip_of(&found.repo, &found.did).and_then(|tip| {
                            let head = chain::commit_cid(&chain::commit_bytes(&found.repo, &tip)?)?;
                            Ok(serde_json::json!({
                                "did": did,
                                "head": head.to_string(),
                                "rev": tip.rev.to_string(),
                                "active": true,
                            }))
                        })
                    })
                    .map_err(|error| {
                        tracing::warn!(
                            did = did.as_str(),
                            %error,
                            "listRepos left a repo out: it failed to open or read"
                        );
                        error
                    })
                    .ok()
            })
            .collect();
        crate::reads::json(ListReposOut { repos, cursor }, response_limit)
    })
    .await
}

#[derive(serde::Serialize)]
struct ListReposOut {
    repos: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<crate::query::Cursor>,
}

#[derive(serde::Serialize)]
struct RepoStatusOut {
    did: RepoDid,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rev: Option<String>,
}

pub(crate) async fn sync_get_repo_status<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    axum::extract::Query(params): axum::extract::Query<DidParams>,
) -> Result<Response, XrpcError> {
    let response_limit = state.byte_limits.response;
    match resolve_for_reader(&state, &params.did, &headers, &method).await {
        Ok(found) => {
            run_blocking(move || {
                let rev = chain::tip(&found.repo)?.map(|tip| tip.rev.to_string());
                crate::reads::json(
                    RepoStatusOut {
                        did: found.did,
                        active: true,
                        status: None,
                        rev,
                    },
                    response_limit,
                )
            })
            .await
        }
        Err(error) if error.is_repo_not_found() => {
            let RepoSubject::Did(did) = &params.did else {
                return Err(error);
            };
            if crate::plc::is_deleted(&state, did).await? {
                crate::reads::json(
                    RepoStatusOut {
                        did: did.clone(),
                        active: false,
                        status: Some(crate::plc::STATUS_DELETED),
                        rev: None,
                    },
                    response_limit,
                )
            } else {
                Err(error)
            }
        }
        Err(error) => Err(error),
    }
}

#[derive(Deserialize)]
pub(crate) struct RepoRecordParams {
    pub(crate) repo: RepoSubject,
    pub(crate) collection: RecordCollection,
    pub(crate) rkey: UriRkey,
    #[serde(default)]
    pub(crate) cid: Option<crate::out::CidString>,
}

pub(crate) async fn repo_get_record<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<RepoRecordParams>,
) -> Result<Response, XrpcError> {
    let found = resolve_for_reader(&state, &params.repo, &headers, &method).await?;
    let key = format!("{}/{}", params.collection, params.rkey);
    let uri = format!("at://{}/{key}", found.did);
    let wanted = params.cid;
    let response_limit = state.byte_limits.response;
    run_blocking(move || {
        let tip = tip_of(&found.repo, &found.did)?;
        let tree = chain::load_tree(&found.repo, &tip);
        let store = found.blocks(&tip);
        let (cid, value) = futures::executor::block_on(async {
            let cid = tree
                .get(&key)
                .await
                .map_err(storage)?
                .ok_or_else(|| record_not_found(&uri))?;
            if wanted
                .and_then(crate::out::CidString::record)
                .is_some_and(|wanted| RecordCid::new(cid) != Some(wanted))
            {
                return Err(record_not_found(&uri));
            }
            let bytes = store.get(&cid).await.map_err(storage)?.ok_or_else(|| {
                tracing::error!(
                    %uri,
                    %cid,
                    "the chain has a record whose block is missing from every store, so the \
                        read answers as it does for a record that left; the next reconcile \
                        takes its leaf out"
                );
                record_not_found(&uri)
            })?;
            let value = record_value(&bytes)?;
            Result::<(Cid, Value), XrpcError>::Ok((cid, value))
        })?;
        crate::reads::json(
            serde_json::json!({
                "uri": uri,
                "cid": cid.to_string(),
                "value": value,
            }),
            response_limit,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct ListRecordsParams {
    repo: RepoSubject,
    collection: RecordCollection,
    #[serde(default)]
    limit: Limit<LIST_RECORDS_DEFAULT, LIST_RECORDS_MAX>,
    cursor: Option<UriRkey>,
    #[serde(default)]
    reverse: bool,
}

pub(crate) async fn repo_list_records<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<ListRecordsParams>,
) -> Result<Response, XrpcError> {
    let found = resolve_for_reader(&state, &params.repo, &headers, &method).await?;
    let prefix = format!("{}/", params.collection);
    let limit = params.limit;
    let reverse = params.reverse;
    let after = params.cursor;
    let response_limit = state.byte_limits.response;
    run_blocking(move || {
        let tip = tip_of(&found.repo, &found.did)?;
        let tree = chain::load_tree(&found.repo, &tip);
        let store = found.blocks(&tip);
        let (records, more) = futures::executor::block_on(async {
            let mut matching: Vec<(UriRkey, Cid)> = tree
                .leaves()
                .await
                .map_err(storage)?
                .into_iter()
                .filter_map(|(key, cid)| {
                    let rkey = UriRkey::new(key.as_str().strip_prefix(&prefix)?.to_owned()).ok()?;
                    Some((rkey, cid))
                })
                .collect();
            matching.sort_by(|a, b| a.0.cmp(&b.0));
            if reverse {
                matching.reverse();
            }
            let start = after.as_ref().map_or(0, |after| {
                matching.partition_point(|(rkey, _)| {
                    if reverse {
                        rkey.as_str() >= after.as_str()
                    } else {
                        rkey.as_str() <= after.as_str()
                    }
                })
            });
            let candidates: Vec<(UriRkey, Cid)> = matching
                .into_iter()
                .skip(start)
                .take(limit.get() + 1)
                .collect();
            let more = candidates.len() > limit.get();
            let page: Vec<(UriRkey, Cid, Value)> = futures::stream::iter(candidates)
                .map(Ok)
                .try_filter_map(|(rkey, cid)| {
                    let store = &store;
                    let prefix = &prefix;
                    async move {
                        let Some(bytes) = store.get(&cid).await.map_err(storage)? else {
                            tracing::error!(
                                key = %format!("{prefix}{rkey}"),
                                %cid,
                                "the chain has a record whose block is missing from every \
                                    store, so the page leaves it out; the next reconcile \
                                    takes its leaf out"
                            );
                            return Ok(None);
                        };
                        let value = record_value(&bytes)?;
                        Ok::<_, XrpcError>(Some((rkey, cid, value)))
                    }
                })
                .try_collect()
                .await?;
            Result::<(Vec<(UriRkey, Cid, Value)>, bool), XrpcError>::Ok((page, more))
        })?;
        let next = records
            .iter()
            .take(limit.get())
            .next_back()
            .filter(|_| more)
            .map(|(rkey, _, _)| rkey.clone());
        let items: Vec<Value> = records
            .into_iter()
            .take(limit.get())
            .map(|(rkey, cid, value)| {
                serde_json::json!({
                    "uri": format!("at://{}/{prefix}{rkey}", found.did),
                    "cid": cid.to_string(),
                    "value": value,
                })
            })
            .collect();
        crate::reads::json(
            serde_json::json!({ "records": items, "cursor": next }),
            response_limit,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct RepoQuery {
    repo: RepoSubject,
}

pub(crate) async fn repo_describe_repo<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    axum::extract::Query(params): axum::extract::Query<RepoQuery>,
) -> Result<Response, XrpcError> {
    let found = resolve_for_reader(&state, &params.repo, &headers, &method).await?;
    let knot = found.did == state.knot_repo;
    let handle = if knot {
        state.knot_hostname.as_str().to_owned()
    } else {
        "handle.invalid".to_owned()
    };
    let did_doc = if knot {
        let key = state.secrets.signer(&state.knot_did)?.public_key();
        knot_atproto::knot_did_document(&state.knot_did, &key, &state.knot_service_url)
    } else {
        // todo: decide if this should be filled in, the lexicon requires the field so it is {} for now
        serde_json::json!({})
    };
    let response_limit = state.byte_limits.response;
    run_blocking(move || {
        let collections = chain::tip(&found.repo)?
            .map(|tip| chain::load_tree(&found.repo, &tip))
            .map(|tree| {
                futures::executor::block_on(async {
                    let names: BTreeSet<String> = tree
                        .leaves()
                        .await?
                        .iter()
                        .filter_map(|(key, _)| key.as_str().split('/').next().map(String::from))
                        .collect();
                    Ok::<Vec<String>, RepoError>(names.into_iter().collect())
                })
            })
            .transpose()
            .map_err(storage)?
            .unwrap_or_default();
        let body = serde_json::json!({
            "did": found.did,
            "handle": handle,
            "handleIsCorrect": false,
            "collections": collections,
            "didDoc": did_doc,
        });
        crate::reads::json(body, response_limit)
    })
    .await
}

pub(crate) async fn describe_server<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
) -> Result<Response, XrpcError> {
    crate::reads::json(
        serde_json::json!({
            "did": state.knot_did.as_str(),
            "availableUserDomains": [],
        }),
        state.byte_limits.response,
    )
}

#[derive(Deserialize)]
pub(crate) struct HandleParams {
    handle: String,
}

pub(crate) async fn resolve_handle<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    axum::extract::Query(params): axum::extract::Query<HandleParams>,
) -> Result<Response, XrpcError> {
    let text = params.handle;
    let handle = Handle::new(text.clone()).map_err(|_| handle_not_found(&text))?;
    if handle.as_str() == KnotHostname::as_str(&state.knot_hostname) {
        return crate::reads::json(
            serde_json::json!({ "did": state.knot_did.as_str() }),
            state.byte_limits.response,
        );
    }
    Err(handle_not_found(handle.as_str()))
}
