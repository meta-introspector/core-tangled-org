use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use cid::Cid;
use jacquard_common::types::nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_repo::RepoError;
use jacquard_repo::car::write_car_bytes;
use jacquard_repo::storage::BlockStore;
use knot_git::Repo;
use knot_index::Resolved;
use knot_record::blocks::GitBlocks;
use knot_record::chain::{self, ChainTip};
use knot_runtime::Signer as _;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{Handle, KnotHostname, RepoDid};
use serde::Deserialize;
use serde_json::Value;

use crate::XrpcState;
use crate::error::XrpcError;
use crate::query::{Limit, Offset};
use crate::run_blocking;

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
struct AtprotoRepo {
    did: String,
    repo: Repo,
}

fn resolve<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &str,
) -> Result<AtprotoRepo, XrpcError> {
    if repo == state.knot_did.as_str() || repo == state.knot_hostname.as_str() {
        return Ok(AtprotoRepo {
            did: state.knot_did.as_str().to_owned(),
            repo: Repo::open(&state.meta_path)?,
        });
    }
    let did = RepoDid::new(repo).map_err(|_| repo_not_found(repo))?;
    match state.index.ownership_of(&did) {
        Resolved::Ready(Some(_)) => Ok(AtprotoRepo {
            did: did.as_str().to_owned(),
            repo: state.layout.open(&did)?,
        }),
        Resolved::Ready(None) => Err(repo_not_found(repo)),
        Resolved::Warming => Err(XrpcError::warming(
            "registry projection is still warming, please retry shortly",
        )),
    }
}

fn tip_of(repo: &Repo, did: &str) -> Result<ChainTip, XrpcError> {
    chain::tip(repo)?.ok_or_else(|| repo_not_found(did))
}

fn car(response_limit: usize, bytes: Vec<u8>) -> Result<Response, XrpcError> {
    if bytes.len() > response_limit {
        return Err(XrpcError::request_too_large(format!(
            "the repository export is {} bytes over the {} byte response limit",
            bytes.len(),
            response_limit
        )));
    }
    let mut response = Response::new(Body::from(bytes));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(CAR_CONTENT_TYPE),
    );
    Ok(response)
}

fn json(value: impl serde::Serialize, limit: usize) -> Result<Response, XrpcError> {
    let bytes =
        serde_json::to_vec(&value).map_err(|error| XrpcError::internal(error.to_string()))?;
    if bytes.len() > limit {
        return Err(XrpcError::request_too_large(format!(
            "the response is {} bytes over the {} byte limit",
            bytes.len(),
            limit
        )));
    }
    Ok(([(header::CONTENT_TYPE, "application/json")], bytes).into_response())
}

async fn serve_car<R>(
    found: AtprotoRepo,
    response_limit: usize,
    collect: R,
) -> Result<Response, XrpcError>
where
    R: FnOnce(&Repo, &ChainTip) -> Result<BTreeMap<Cid, Bytes>, XrpcError> + Send + 'static,
{
    run_blocking(move || {
        let tip = tip_of(&found.repo, &found.did)?;
        let commit_bytes = chain::commit_bytes(&found.repo, &tip)?;
        let commit_cid = chain::commit_cid(&commit_bytes)?;
        let mut blocks = collect(&found.repo, &tip)?;
        blocks.insert(commit_cid, Bytes::from(commit_bytes));
        let bytes = futures::executor::block_on(write_car_bytes(commit_cid, blocks))
            .map_err(|error| XrpcError::internal(error.to_string()))?;
        car(response_limit, bytes)
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct DidParams {
    pub(crate) did: String,
}

pub(crate) async fn sync_get_repo<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    axum::extract::Query(params): axum::extract::Query<DidParams>,
) -> Result<Response, XrpcError> {
    let found = resolve(&state, &params.did)?;
    serve_car(found, state.byte_limits.response.get(), |repo, tip| {
        let tree = chain::load_tree(repo, tip);
        let store = GitBlocks::at(repo, tip.blocks);
        let root = tip.data;
        futures::executor::block_on(async move {
            let mut cids = tree.collect_node_cids().await?;
            cids.push(root);
            cids.extend(tree.leaves().await?.into_iter().map(|(_, cid)| cid));
            let mut blocks = BTreeMap::new();
            for cid in cids {
                insert_or_corrupt(&store, cid, &mut blocks).await?;
            }
            Ok::<BTreeMap<Cid, Bytes>, RepoError>(blocks)
        })
        .map_err(|error| XrpcError::internal(error.to_string()))
    })
    .await
}

pub(crate) async fn sync_get_latest_commit<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    axum::extract::Query(params): axum::extract::Query<DidParams>,
) -> Result<Response, XrpcError> {
    let found = resolve(&state, &params.did)?;
    let response_limit = state.byte_limits.response.get();
    run_blocking(move || {
        let tip = tip_of(&found.repo, &found.did)?;
        let cid = chain::commit_cid(&chain::commit_bytes(&found.repo, &tip)?)?;
        json(
            serde_json::json!({ "cid": cid.to_string(), "rev": tip.rev.to_string() }),
            response_limit,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct SyncRecordParams {
    did: String,
    collection: String,
    rkey: String,
}

pub(crate) async fn sync_get_record<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    axum::extract::Query(params): axum::extract::Query<SyncRecordParams>,
) -> Result<Response, XrpcError> {
    checked_collection(&params.collection)?;
    checked_rkey(&params.rkey)?;
    let found = resolve(&state, &params.did)?;
    let key = format!("{}/{}", params.collection, params.rkey);
    serve_car(found, state.byte_limits.response.get(), |repo, tip| {
        let tree = chain::load_tree(repo, tip);
        let store = GitBlocks::at(repo, tip.blocks);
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
                insert_or_corrupt(&store, cid, &mut blocks).await?;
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

fn checked_collection(collection: &str) -> Result<(), XrpcError> {
    nsid::validate_nsid(collection)
        .map_err(|_| XrpcError::invalid_request(format!("invalid collection nsid: {collection}")))
}

fn checked_rkey(rkey: &str) -> Result<(), XrpcError> {
    Rkey::<String>::new_owned(rkey)
        .map(|_| ())
        .map_err(|_| XrpcError::invalid_request(format!("invalid record key: {rkey}")))
}

async fn insert_or_corrupt(
    store: &GitBlocks,
    cid: Cid,
    blocks: &mut BTreeMap<Cid, Bytes>,
) -> jacquard_repo::error::Result<()> {
    let bytes = store.get(&cid).await?.ok_or_else(|| {
        RepoError::storage(std::io::Error::other(format!(
            "the chain names block {cid} and the block store doesn't hold it"
        )))
    })?;
    blocks.insert(cid, bytes);
    Ok(())
}

pub(crate) struct BlocksQuery {
    pub(crate) did: String,
    pub(crate) cids: Vec<String>,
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
            .map(|(_, value)| value.to_string())
            .ok_or_else(|| XrpcError::invalid_request("did is required"))?;
        let cids: Vec<String> = pairs
            .filter(|(key, _)| key == "cids")
            .map(|(_, value)| value.to_string())
            .collect();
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
    params: BlocksQuery,
) -> Result<Response, XrpcError> {
    let found = resolve(&state, &params.did)?;
    let wanted: Vec<Cid> = params
        .cids
        .iter()
        .map(|cid| Cid::from_str(cid))
        .collect::<Result<_, _>>()
        .map_err(|_| XrpcError::invalid_request("a requested cid doesn't parse"))?;
    serve_car(found, state.byte_limits.response.get(), |repo, tip| {
        let store = GitBlocks::at(repo, tip.blocks);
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
    if matches!(
        state.index.coverage().registry,
        knot_index::Coverage::Warming
    ) {
        return Err(XrpcError::warming(
            "registry projection is still warming, please retry shortly",
        ));
    }
    let dids: Vec<String> = std::iter::once(state.knot_did.as_str().to_owned())
        .chain(
            state
                .index
                .hosted_repos()
                .into_iter()
                .map(|did| did.as_str().to_owned()),
        )
        .collect();
    let cursor = next_offset(params.cursor.get(), params.limit.get(), dids.len());
    let page: Vec<String> = dids
        .into_iter()
        .skip(params.cursor.get())
        .take(params.limit.get())
        .collect();
    let response_limit = state.byte_limits.response.get();
    run_blocking(move || {
        let repos: Vec<Value> = page
            .iter()
            .filter_map(|did| {
                resolve(&state, did)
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
                            did,
                            %error,
                            "listRepos left a repo out: it failed to open or read"
                        );
                        error
                    })
                    .ok()
            })
            .collect();
        json(
            ListReposOut {
                repos,
                cursor: cursor.map(|taken| taken.to_string()),
            },
            response_limit,
        )
    })
    .await
}

#[derive(serde::Serialize)]
struct ListReposOut {
    repos: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
}

#[derive(serde::Serialize)]
struct RepoStatusOut {
    did: String,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rev: Option<String>,
}

fn next_offset(offset: usize, limit: usize, total: usize) -> Option<usize> {
    let taken = offset + limit;
    (taken < total).then_some(taken)
}

pub(crate) async fn sync_get_repo_status<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    axum::extract::Query(params): axum::extract::Query<DidParams>,
) -> Result<Response, XrpcError> {
    let response_limit = state.byte_limits.response.get();
    match resolve(&state, &params.did) {
        Ok(found) => {
            run_blocking(move || {
                let rev = chain::tip(&found.repo)?.map(|tip| tip.rev.to_string());
                json(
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
            let deleted = match knot_types::RepoDid::new(params.did.clone()) {
                Ok(did) => crate::plc::is_deleted(&state, &did).await?,
                Err(_) => false,
            };
            if deleted {
                json(
                    RepoStatusOut {
                        did: params.did,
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
    repo: String,
    collection: String,
    rkey: String,
}

pub(crate) async fn repo_get_record<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    axum::extract::Query(params): axum::extract::Query<RepoRecordParams>,
) -> Result<Response, XrpcError> {
    checked_collection(&params.collection)?;
    checked_rkey(&params.rkey)?;
    let found = resolve(&state, &params.repo)?;
    let key = format!("{}/{}", params.collection, params.rkey);
    let uri = format!("at://{}/{key}", found.did);
    let response_limit = state.byte_limits.response.get();
    run_blocking(move || {
        let tip = tip_of(&found.repo, &found.did)?;
        let tree = chain::load_tree(&found.repo, &tip);
        let store = GitBlocks::at(&found.repo, tip.blocks);
        let (cid, value) = futures::executor::block_on(async {
            let cid = tree
                .get(&key)
                .await
                .map_err(storage)?
                .ok_or_else(|| record_not_found(&uri))?;
            let bytes = store.get(&cid).await.map_err(storage)?.ok_or_else(|| {
                XrpcError::internal(format!(
                    "the chain names {uri} and the block store doesn't hold its block"
                ))
            })?;
            let value: Value = serde_ipld_dagcbor::from_slice(&bytes)
                .map_err(|error| XrpcError::internal(error.to_string()))?;
            Result::<(Cid, Value), XrpcError>::Ok((cid, value))
        })?;
        json(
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
    repo: String,
    collection: String,
    #[serde(default)]
    limit: Limit<LIST_RECORDS_DEFAULT, LIST_RECORDS_MAX>,
    cursor: Option<String>,
    #[serde(default)]
    reverse: bool,
}

pub(crate) async fn repo_list_records<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    axum::extract::Query(params): axum::extract::Query<ListRecordsParams>,
) -> Result<Response, XrpcError> {
    checked_collection(&params.collection)?;
    let found = resolve(&state, &params.repo)?;
    let prefix = format!("{}/", params.collection);
    let limit = params.limit;
    let reverse = params.reverse;
    let response_limit = state.byte_limits.response.get();
    run_blocking(move || {
        let tip = tip_of(&found.repo, &found.did)?;
        let tree = chain::load_tree(&found.repo, &tip);
        let store = GitBlocks::at(&found.repo, tip.blocks);
        let records = futures::executor::block_on(async {
            let mut matching: Vec<(String, Cid)> = tree
                .leaves()
                .await
                .map_err(storage)?
                .into_iter()
                .filter_map(|(key, cid)| {
                    Some((key.as_str().strip_prefix(&prefix)?.to_owned(), cid))
                })
                .collect();
            matching.sort_by(|a, b| a.0.cmp(&b.0));
            if reverse {
                matching.reverse();
            }
            let start = params.cursor.as_ref().map_or(0, |after| {
                matching.partition_point(|(rkey, _)| {
                    if reverse {
                        rkey.as_str() >= after.as_str()
                    } else {
                        rkey.as_str() <= after.as_str()
                    }
                })
            });
            let mut page: Vec<(String, Cid, Value)> = Vec::new();
            for (rkey, cid) in matching.into_iter().skip(start).take(limit.get() + 1) {
                let bytes = store.get(&cid).await.map_err(storage)?.ok_or_else(|| {
                    XrpcError::internal(format!(
                        "the chain names record {}{rkey} and the block store doesn't hold it",
                        prefix
                    ))
                })?;
                let value: Value = serde_ipld_dagcbor::from_slice(&bytes)
                    .map_err(|error| XrpcError::internal(error.to_string()))?;
                page.push((rkey, cid, value));
            }
            Result::<Vec<(String, Cid, Value)>, XrpcError>::Ok(page)
        })?;
        let next = records
            .get(limit.get() - 1)
            .filter(|_| records.len() > limit.get())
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
        json(
            serde_json::json!({ "records": items, "cursor": next }),
            response_limit,
        )
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct RepoQuery {
    repo: String,
}

pub(crate) async fn repo_describe_repo<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    axum::extract::Query(params): axum::extract::Query<RepoQuery>,
) -> Result<Response, XrpcError> {
    let found = resolve(&state, &params.repo)?;
    let knot = found.did == state.knot_did.as_str();
    let handle = if knot {
        state.knot_hostname.as_str().to_owned()
    } else {
        String::new()
    };
    let did_doc = knot
        .then(|| {
            let key = state.secrets.signer(&state.knot_did)?.public_key();
            Ok::<_, XrpcError>(knot_atproto::knot_did_document(
                &state.knot_did,
                &key,
                &state.knot_service_url,
            ))
        })
        .transpose()?;
    let response_limit = state.byte_limits.response.get();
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
        let mut body = serde_json::json!({
            "did": found.did,
            "handle": handle,
            "handleIsCorrect": false,
            "collections": collections,
        });
        if let Some(document) = did_doc {
            body["didDoc"] = document;
        }
        json(body, response_limit)
    })
    .await
}

pub(crate) async fn describe_server<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
) -> Result<Response, XrpcError> {
    json(
        serde_json::json!({
            "did": state.knot_did.as_str(),
            "availableUserDomains": [],
        }),
        state.byte_limits.response.get(),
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
        return json(
            serde_json::json!({ "did": state.knot_did.as_str() }),
            state.byte_limits.response.get(),
        );
    }
    Err(handle_not_found(handle.as_str()))
}
