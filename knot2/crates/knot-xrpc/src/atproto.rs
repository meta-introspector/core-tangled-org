use std::collections::BTreeSet;
use std::str::FromStr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use cid::Cid;
use ipld_core::ipld::Ipld;

use crate::query::ValidatedQuery;
use jacquard_repo::RepoError;
use knot_acl::{ReadGrant, Viewer};
use knot_cob2::index::RecordIndex;
use knot_cob2::{Address, Snapshot, Store};
use knot_git::Repo;
use knot_index::Resolved;
use knot_runtime::Signer as _;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{Handle, KnotHostname, Nsid, RecordCid, RecordCollection, RepoDid, Rkey, UriRkey};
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
    resolve(state, subject, &viewer)
}

pub(crate) fn resolve<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    subject: &RepoSubject,
    viewer: &Viewer,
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
    match knot_acl::read_grant(&state.index, did.clone(), viewer) {
        Resolved::Ready(Some(grant)) => Ok(AtprotoRepo {
            repo: state.repos.open(&grant)?,
            did: grant.repo().clone(),
            grant: Some(grant),
        }),
        Resolved::Ready(None) => Err(repo_not_found(subject.as_str())),
        Resolved::Warming => Err(crate::reads::warming()),
    }
}

pub(crate) fn chain_store(repo: &Repo) -> Store {
    Store::open(repo.git().clone())
}

pub(crate) fn tip_snapshot(
    repo_indexes: &knot_acl::RepoIndexes,
    found: &AtprotoRepo,
) -> Result<Option<Snapshot>, XrpcError> {
    let index = match &found.grant {
        Some(grant) => repo_indexes.of(grant)?,
        None => repo_indexes.meta()?,
    };
    let mut index = index
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(index.tip_snapshot()?)
}

fn required_snapshot(
    repo_indexes: &knot_acl::RepoIndexes,
    found: &AtprotoRepo,
) -> Result<(Store, Snapshot), XrpcError> {
    let snapshot =
        tip_snapshot(repo_indexes, found)?.ok_or_else(|| repo_not_found(found.did.as_str()))?;
    Ok((chain_store(&found.repo), snapshot))
}

fn records_of(
    store: &Store,
    snapshot: &Snapshot,
    collection: &Nsid,
    listed: Vec<(Rkey, Cid)>,
) -> Result<Vec<(UriRkey, Cid, Value)>, XrpcError> {
    listed
        .into_iter()
        .map(|(rkey, cid)| {
            let address = Address::new(collection.clone(), rkey);
            let bytes = store.record_bytes_at(snapshot, &address)?.ok_or_else(|| {
                XrpcError::internal(format!("{address} is in the MST but not the tree"))
            })?;
            let rkey = UriRkey::new(address.rkey.as_str().to_owned())
                .map_err(|error| XrpcError::internal(error.to_string()))?;
            Ok((rkey, cid, record_value(&bytes)?))
        })
        .collect()
}

pub(crate) fn records_in(
    repo_indexes: &knot_acl::RepoIndexes,
    found: &AtprotoRepo,
    collection: &RecordCollection,
) -> Result<Vec<(UriRkey, Value)>, XrpcError> {
    let (store, snapshot) = required_snapshot(repo_indexes, found)?;
    let listed =
        futures::executor::block_on(snapshot.list_collection(collection, None, usize::MAX, false))?;
    Ok(records_of(&store, &snapshot, collection, listed)?
        .into_iter()
        .map(|(rkey, _, value)| (rkey, value))
        .collect())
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

#[derive(Deserialize)]
pub(crate) struct RepoExportParams {
    pub(crate) did: RepoSubject,
    #[serde(default)]
    pub(crate) since: Option<crate::query::Since>,
}

pub(crate) async fn sync_get_repo<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<RepoExportParams>,
) -> Result<Response, XrpcError> {
    let found = resolve_for_reader(&state, &params.did, &headers, &method).await?;
    let since = params.since.map(|since| since.tid().clone());
    run_blocking(move || {
        let (store, snapshot) = required_snapshot(&state.repo_indexes, &found)?;
        let bytes = futures::executor::block_on(store.export_car(&snapshot, since.as_ref()))?;
        car(state.byte_limits.response, bytes)
    })
    .await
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
        let (cid, rev) = chain_store(&found.repo)
            .signed_tip()?
            .ok_or_else(|| repo_not_found(found.did.as_str()))?;
        crate::reads::json(
            serde_json::json!({ "cid": cid.to_string(), "rev": rev.to_string() }),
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
    let address = Address::new(Nsid::clone(&params.collection), Rkey::clone(&params.rkey));
    run_blocking(move || {
        let (store, snapshot) = required_snapshot(&state.repo_indexes, &found)?;
        let bytes = futures::executor::block_on(store.record_proof_car(&snapshot, &address))?;
        car(state.byte_limits.response, bytes)
    })
    .await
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
    run_blocking(move || {
        let (store, snapshot) = required_snapshot(&state.repo_indexes, &found)?;
        let records = RecordIndex::caught_up(found.repo.path(), &store)?;
        let bytes = futures::executor::block_on(store.blocks_car(&snapshot, &records, &wanted))?;
        car(state.byte_limits.response, bytes)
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
                resolve(&state, did, &Viewer::anonymous())
                    .and_then(|found| {
                        let (head, rev) = chain_store(&found.repo)
                            .signed_tip()?
                            .ok_or_else(|| repo_not_found(found.did.as_str()))?;
                        Ok(serde_json::json!({
                            "did": did,
                            "head": head.to_string(),
                            "rev": rev.to_string(),
                            "active": true,
                        }))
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
                let rev = chain_store(&found.repo)
                    .signed_tip()?
                    .map(|(_, rev)| rev.to_string());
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
    let address = Address::new(Nsid::clone(&params.collection), Rkey::clone(&params.rkey));
    let uri = format!("at://{}/{address}", found.did);
    let wanted = params.cid;
    let response_limit = state.byte_limits.response;
    run_blocking(move || {
        let store = chain_store(&found.repo);
        let Some(bytes) = store.record_bytes_at_tip(&address)? else {
            return Err(match store.tip()? {
                Some(_) => record_not_found(&uri),
                None => repo_not_found(found.did.as_str()),
            });
        };
        let cid = knot_cob2::dag_cbor_cid(&bytes);
        if wanted
            .and_then(crate::out::CidString::record)
            .is_some_and(|wanted| RecordCid::new(cid) != Some(wanted))
        {
            return Err(record_not_found(&uri));
        }
        crate::reads::json(
            serde_json::json!({
                "uri": uri,
                "cid": cid.to_string(),
                "value": record_value(&bytes)?,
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
    let collection = params.collection;
    let after = params.cursor;
    let limit = params.limit.get();
    let reverse = params.reverse;
    run_blocking(move || {
        let (store, snapshot) = required_snapshot(&state.repo_indexes, &found)?;
        let mut listed = futures::executor::block_on(snapshot.list_collection(
            &collection,
            after.as_deref(),
            limit + 1,
            reverse,
        ))?;
        let more = listed.len() > limit;
        listed.truncate(limit);
        let records = records_of(&store, &snapshot, &collection, listed)?;
        let next = records
            .last()
            .filter(|_| more)
            .map(|(rkey, _, _)| rkey.clone());
        let items: Vec<Value> = records
            .into_iter()
            .map(|(rkey, cid, value)| {
                serde_json::json!({
                    "uri": format!("at://{}/{collection}/{rkey}", found.did),
                    "cid": cid.to_string(),
                    "value": value,
                })
            })
            .collect();
        crate::reads::json(
            serde_json::json!({ "records": items, "cursor": next }),
            state.byte_limits.response,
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
        let collections: BTreeSet<String> = match tip_snapshot(&state.repo_indexes, &found)? {
            Some(snapshot) => futures::executor::block_on(snapshot.records_mst().leaves())
                .map_err(storage)?
                .iter()
                .filter_map(|(key, _)| key.as_str().split('/').next().map(String::from))
                .collect(),
            None => BTreeSet::new(),
        };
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
