use std::str::FromStr;
use std::sync::{Arc, PoisonError};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cid::Cid;
use http::{HeaderMap, HeaderValue, StatusCode};
use ipld_core::ipld::Ipld;
use serde::{Deserialize, Serialize};

use knot_acl::ReadGrant;
use knot_capability::Capability;
use knot_index::{RepoIndex, Resolved};
use knot_record::manifest::{MANIFEST_COLLECTION, MANIFEST_RKEY, ManifestMeta};
use knot_runtime::{
    Clock, HttpLimits, HttpRequest, HttpTransport, PublicKeyBytes, ReqwestHttp, Signature, Signer,
};
use knot_types::crypto::{KeyCodec, PublicKey as CryptoKey};
use knot_types::{
    AccountDid, ActorId, ContributionPolicy, Nsid, ObjectFormat, OwnerDid, RecordAddress,
    RecordBody, RecordBodyError, RecordCollection, RecordRkey, RepoDid, RepoName, RepoRkey,
    ServiceDid, UnixSeconds, Visibility,
};
use url::Url;

use crate::XrpcState;
use crate::error::XrpcError;
use crate::handover::{get_json, knot_identity};
use crate::query::ValidatedQuery;
use crate::{decode, enforce_pre_auth_limit, run_blocking};

pub const SEED_ROUTE: &str = "/xrpc/org.tangled.temp.server.seedRepo";
pub const UPLOAD_BLOB_ROUTE: &str = "/xrpc/org.tangled.temp.server.uploadBlob";
pub const ACK_ROUTE: &str = "/xrpc/org.tangled.temp.server.ackHandover";

pub(crate) const ACK_CONTEXT: &str = "org.tangled.temp.handover.ack.v1";
const MAX_RECORDS_PER_REQUEST: usize = 200;

const LIAR_UNMARK_PATH: &str = "/xrpc/org.tangled.foster.adminUnmarkLiarAccount";
const LIAR_UNMARK_LXM: &str = "org.tangled.foster.adminUnmarkLiarAccount";

#[derive(Clone, Debug)]
pub struct LiarHydrant {
    url: Url,
    http: ReqwestHttp,
}

impl LiarHydrant {
    pub fn new(raw: &str) -> Result<Self, String> {
        let url = Url::parse(raw).map_err(|_| format!("liar hydrant url {raw} isn't a url"))?;
        if !hydrant_is_trusted(&url) {
            return Err(format!(
                "liar hydrant url {raw} must be https, or http to a private address. a foster \
                 only reports its retires over tls, or over a network it shares with the hydrant"
            ));
        }
        let http = ReqwestHttp::new(HttpLimits {
            block_private_addresses: false,
            ..HttpLimits::default()
        })
        .map_err(|error| format!("the liar hydrant client wouldn't build: {error}"))?;
        Ok(Self { url, http })
    }

    fn unmark_url(&self) -> Url {
        let mut url = self.url.clone();
        url.path_segments_mut()
            .expect("an http url always has segments")
            .extend(LIAR_UNMARK_PATH.trim_start_matches('/').split('/'));
        url
    }

    fn audience(&self) -> ServiceDid {
        let host = self.url.host_str().unwrap_or_default();
        let port = self
            .url
            .port()
            .map(|port| format!("%3A{port}"))
            .unwrap_or_default();
        ServiceDid::new(format!("did:web:{host}{port}"))
            .expect("a url host mints a did:web service did")
    }
}

fn hydrant_is_trusted(url: &Url) -> bool {
    match url.scheme() {
        "https" => true,
        "http" => match url.host() {
            Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unique_local(),
            None => false,
        },
        _ => false,
    }
}

#[derive(Deserialize)]
struct AckInput {
    context: String,
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
    records: RecordCount,
    #[serde(rename = "ackedAt")]
    acked_at: UnixSeconds,
    signature: String,
    #[serde(default)]
    superseded: Vec<RecordAddress>,
}

#[derive(Serialize)]
pub(crate) struct AckSigned<'a> {
    pub(crate) context: &'static str,
    #[serde(rename = "repoDid")]
    pub(crate) repo_did: &'a RepoDid,
    pub(crate) records: RecordCount,
    #[serde(rename = "ackedAt")]
    pub(crate) acked_at: UnixSeconds,
    #[serde(skip_serializing_if = "nothing_superseded")]
    pub(crate) superseded: &'a [RecordAddress],
}

fn nothing_superseded(superseded: &[RecordAddress]) -> bool {
    superseded.is_empty()
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecordCount(usize);

impl RecordCount {
    pub(crate) const fn new(records: usize) -> Self {
        Self(records)
    }

    pub const fn get(self) -> usize {
        self.0
    }
}

struct Foster<H, C> {
    state: Arc<XrpcState<H, C>>,
    skip_knot_service: bool,
    skip_origin_checks: bool,
    liar: Option<LiarHydrant>,
}

pub fn router<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    skip_knot_service: bool,
    skip_origin_checks: bool,
    liar: Option<LiarHydrant>,
) -> Router {
    let limits = state.byte_limits.patch.get();
    let limiter = Arc::clone(&state);
    Router::new()
        .route(SEED_ROUTE, post(seed_repo::<H, C>))
        .route(ACK_ROUTE, post(ack_handover::<H, C>))
        .route(
            UPLOAD_BLOB_ROUTE,
            post(upload_blob::<H, C>).layer(DefaultBodyLimit::max(
                knot_record::attachment::MAX_UPLOAD_BYTES as usize + 1024,
            )),
        )
        .layer(DefaultBodyLimit::max(limits))
        .layer(from_fn_with_state(limiter, enforce_pre_auth_limit::<H, C>))
        .with_state(Arc::new(Foster {
            state,
            skip_knot_service,
            skip_origin_checks,
            liar,
        }))
}

#[derive(Deserialize)]
struct SeedInput {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
    manifest: serde_json::Value,
    records: Vec<SeedRecord>,
    #[serde(default)]
    deletes: Vec<SeedDelete>,
    #[serde(default, rename = "objectFormat")]
    object_format: Option<ObjectFormat>,
}

#[derive(Deserialize)]
struct SeedDelete {
    collection: RecordCollection,
    rkey: RecordRkey,
}

#[derive(Deserialize)]
struct ManifestDeclaration {
    declaration: Declared,
}

#[derive(Deserialize)]
struct Declared {
    owner: OwnerDid,
    name: RepoName,
}

/// `author` and `subjectNumber` are ignored: the editor is the body's `x-tngl-editor` and a
/// ticket's number is its rkey.
#[derive(Deserialize)]
struct SeedRecord {
    collection: RecordCollection,
    rkey: RecordRkey,
    #[serde(rename = "createdAt")]
    created_at: UnixSeconds,
    record: serde_json::Value,
}

#[derive(Serialize)]
struct SeedOutput {
    did: RepoDid,
    key: ActorId,
    results: Vec<RecordResult>,
}

#[derive(Serialize)]
struct RecordResult {
    collection: RecordCollection,
    rkey: RecordRkey,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Debug, thiserror::Error)]
enum SeedAdmission {
    #[error("git-refs & manifest collections reserved for knot's own writes")]
    Reserved,
    #[error(
        "createdAt {0} is before epoch or more than a whole-ass day ahead of the knot, what the helly"
    )]
    Stamp(UnixSeconds),
    #[error("the record's $type isn't {0}, so it doesn't belong in that collection")]
    TypeMismatch(String),
    #[error("a string in the record contains a NUL byte, which no at:// record allows")]
    Nul,
    #[error(transparent)]
    Body(#[from] RecordBodyError),
}

impl SeedRecord {
    fn admit(&self, now: UnixSeconds) -> Result<RecordBody, SeedAdmission> {
        let collection = self.collection.as_str();
        if collection == knot_record::git_refs::GIT_REFS_COLLECTION
            || collection == MANIFEST_COLLECTION
        {
            return Err(SeedAdmission::Reserved);
        }
        if self.created_at < UnixSeconds::new(0)
            || self.created_at > now.saturating_add_secs(86_400)
        {
            return Err(SeedAdmission::Stamp(self.created_at));
        }
        if self.record["$type"].as_str() != Some(collection) {
            return Err(SeedAdmission::TypeMismatch(collection.to_owned()));
        }
        if contains_nul(&self.record) {
            return Err(SeedAdmission::Nul);
        }
        Ok(RecordBody::from_cbor(&json_to_ipld(&self.record))?)
    }
}

const BASE64_STANDARD_INDIFFERENT: base64::engine::GeneralPurpose =
    base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );

fn contains_nul(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(text) => text.contains('\0'),
        serde_json::Value::Array(items) => items.iter().any(contains_nul),
        serde_json::Value::Object(fields) => fields.values().any(contains_nul),
        _ => false,
    }
}

fn json_to_ipld(value: &serde_json::Value) -> Ipld {
    use serde_json::Value;
    match value {
        Value::Null => Ipld::Null,
        Value::Bool(b) => Ipld::Bool(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ipld::Integer(i128::from(i))
            } else if let Some(f) = n.as_f64() {
                Ipld::Float(f)
            } else {
                Ipld::Null
            }
        }
        Value::String(s) => Ipld::String(s.clone()),
        Value::Array(arr) => Ipld::List(arr.iter().map(json_to_ipld).collect()),
        Value::Object(obj) => {
            if let Some(Value::String(link)) = obj.get("$link")
                && obj.len() == 1
                && let Ok(cid) = Cid::from_str(link)
            {
                return Ipld::Link(cid);
            }
            if let Some(Value::String(b64)) = obj.get("$bytes")
                && obj.len() == 1
                && let Ok(bytes) = BASE64_STANDARD_INDIFFERENT.decode(b64)
            {
                return Ipld::Bytes(bytes);
            }
            Ipld::Map(
                obj.iter()
                    .map(|(k, v)| (k.clone(), json_to_ipld(v)))
                    .collect(),
            )
        }
    }
}

async fn seed_repo<H: HttpTransport, C: Clock>(
    State(foster): State<Arc<Foster<H, C>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let state = &foster.state;
    state.legacy_admin_authorize(&headers)?;
    let SeedInput {
        repo_did,
        mut manifest,
        records,
        deletes,
        object_format,
    } = decode(&body)?;
    if records.len() > MAX_RECORDS_PER_REQUEST {
        return Err(XrpcError::invalid_request(format!(
            "Too many records (max {MAX_RECORDS_PER_REQUEST})"
        )));
    }
    if let serde_json::Value::Object(fields) = &mut manifest {
        fields.insert(
            "contributionPolicy".to_owned(),
            serde_json::Value::String(ContributionPolicy::Anyone.name().to_owned()),
        );
    }
    let Declared { owner, name } = serde_json::from_value::<ManifestDeclaration>(manifest.clone())
        .map_err(|error| {
            XrpcError::invalid_request(format!(
                "the manifest's declaration names no owner and name: {error}"
            ))
        })?
        .declaration;
    let manifest = RecordBody::from_cbor(&json_to_ipld(&manifest))
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    let rkey = RepoRkey::from_repo_name(&name)
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    let key = match state.index.lookup_repo(&owner, &rkey) {
        Some(existing) if existing != repo_did => {
            return Err(XrpcError::conflict(
                "that owner and name is already fostered under a different repo DID",
            ));
        }
        Some(_) => {
            let public = state.secrets.public_key(&state.knot_did)?;
            ActorId::from_secp256k1(public.as_bytes())
        }
        None => {
            let meta = ManifestMeta {
                contribution_policy: Some(ContributionPolicy::Anyone),
                spindle: None,
                description: None,
                website: None,
                topics: None,
                source: None,
                visibility: Some(Visibility::Public),
            };
            crate::repos::seed_repo(
                state,
                AccountDid::from(owner.clone()),
                &knot_acl::Viewer::anonymous(),
                owner,
                name,
                meta,
                repo_did.clone(),
                crate::repos::Seeding::Fostered {
                    manifest: manifest.clone(),
                    object_format,
                },
                Visibility::Public,
                None,
                None,
                state.now(),
            )
            .await?
            .1
        }
    };
    let seeder = Arc::clone(state);
    let repo = repo_did.clone();
    let results = run_blocking(move || seed(&seeder, &repo, &manifest, records, deletes)).await?;
    Ok(Json(SeedOutput {
        did: repo_did,
        key,
        results,
    })
    .into_response())
}

/// A record that fails is reported in its result; the others still land.
fn seed<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
    manifest: &RecordBody,
    records: Vec<SeedRecord>,
    deletes: Vec<SeedDelete>,
) -> Result<Vec<RecordResult>, XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let now = state.now();
    let _guard = state.cob_locks.repo(repo);
    let handle = state.repo_indexes.of(&ReadGrant::internal(repo.clone()))?;
    let mut index = handle.lock().unwrap_or_else(PoisonError::into_inner);
    let mut seed = |address: &RecordAddress, body: Option<&RecordBody>, at: UnixSeconds| {
        seed_one(state, &mut index, repo, &signer, address, body, at)
    };
    let manifest_address = RecordAddress::new(
        RecordCollection::new(MANIFEST_COLLECTION).expect("the manifest collection is an nsid"),
        RecordRkey::new(MANIFEST_RKEY).expect("the manifest rkey is a record key"),
    );
    seed(&manifest_address, Some(manifest), now)?;
    let mut results = Vec::with_capacity(records.len() + deletes.len());
    for record in records {
        let address = RecordAddress::new(record.collection.clone(), record.rkey.clone());
        let outcome = record
            .admit(now)
            .map_err(|admission| XrpcError::invalid_request(admission.to_string()))
            .and_then(|body| seed(&address, Some(&body), record.created_at));
        results.push(RecordResult {
            collection: record.collection,
            rkey: record.rkey,
            error: outcome.err().map(|error| error.to_string()),
        });
    }
    for delete in deletes {
        let address = RecordAddress::new(delete.collection.clone(), delete.rkey.clone());
        results.push(RecordResult {
            error: seed(&address, None, now)
                .err()
                .map(|error| error.to_string()),
            collection: delete.collection,
            rkey: delete.rkey,
        });
    }
    drop(index);
    state.index.refresh_collaborators(repo)?;
    Ok(results)
}

/// A no-op when the tip already holds it.
fn seed_one<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    index: &mut RepoIndex,
    repo: &RepoDid,
    signer: &dyn Signer,
    address: &RecordAddress,
    body: Option<&RecordBody>,
    at: UnixSeconds,
) -> Result<(), XrpcError> {
    let RepoIndex {
        store, mst, social, ..
    } = index;
    let chain_address = knot_index::chain_address(address);
    let old = store
        .record_bytes_at_tip(&chain_address)?
        .map(RecordBody::new)
        .transpose()?;
    let standing = old.as_ref().map(|old| old.cid().cid());
    let body = match body {
        Some(body) => body.clone(),
        None if standing.is_none() => {
            return Err(XrpcError::not_found(
                "No such seeded record at that address",
            ));
        }
        None => RecordBody::tombstone(None),
    };
    if standing == Some(body.cid().cid()) {
        return Ok(());
    }
    let mut tx = futures::executor::block_on(store.begin(mst))?;
    tx.put_bytes(chain_address, standing, body.as_bytes())?;
    let feed = crate::firehose::feed_of(state, repo);
    let mut emit = feed.emit(repo, at);
    let committed = futures::executor::block_on(tx.commit(
        &repo.into(),
        &knot_record::CommitSigner::new(signer),
        |prev| knot_record::chain::Emit::rev(&mut *emit, prev),
        &crate::out::datetime_of(at),
    ))?;
    crate::firehose::publish_commit(emit, repo, &committed);
    social.put(address, old.as_ref(), &body);
    state.index.record_written(repo, address, &body);
    Ok(())
}
#[derive(Deserialize)]
struct UploadBlobParams {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
}

async fn upload_blob<H: HttpTransport, C: Clock>(
    State(foster): State<Arc<Foster<H, C>>>,
    headers: HeaderMap,
    ValidatedQuery(params): ValidatedQuery<UploadBlobParams>,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let state = &foster.state;
    state.legacy_admin_authorize(&headers)?;
    match state.index.owner_of(&params.repo_did) {
        Resolved::Ready(Some(_)) => {}
        Resolved::Ready(None) => return Err(crate::reads::repo_not_found()),
        Resolved::Warming => return Err(crate::reads::warming()),
    }
    let store = state
        .lfs
        .store()
        .open_internal(&ReadGrant::internal(params.repo_did));
    crate::blobs::store_upload(state, store, &headers, body).await
}

async fn ack_handover<H: HttpTransport, C: Clock>(
    State(foster): State<Arc<Foster<H, C>>>,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let state = &foster.state;
    let input: AckInput = decode(&body)?;
    if input.context != ACK_CONTEXT {
        return Err(XrpcError::invalid_request(
            "the ack context isn't the handover ack context",
        ));
    }
    if input.acked_at.get() < 0 {
        return Err(XrpcError::invalid_request(
            "the ack's ackedAt predates the epoch",
        ));
    }

    match state.index.owner_of(&input.repo_did) {
        Resolved::Ready(Some(_)) => {}
        Resolved::Ready(None) => {
            return Err(XrpcError::not_found("the repo isn't fostered on this knot"));
        }
        Resolved::Warming => return Err(crate::reads::warming()),
    }

    let origin = if foster.skip_origin_checks {
        tracing::warn!(
            repo = %input.repo_did,
            "the foster_ack_skip_origin_checks knob is set, so the ack skips the origin checks"
        );
        None
    } else {
        origin_knot_url(state, &input.repo_did, foster.skip_knot_service).await?
    };
    if let Some(origin) = origin {
        let key = origin_key(state, &origin).await?;
        let signed = AckSigned {
            context: ACK_CONTEXT,
            repo_did: &input.repo_did,
            records: input.records,
            acked_at: input.acked_at,
            superseded: &input.superseded,
        };
        let bytes = serde_ipld_dagcbor::to_vec(&signed)
            .map_err(|error| XrpcError::internal(error.to_string()))?;
        let signature = Signature::from_bytes(
            URL_SAFE_NO_PAD
                .decode(&input.signature)
                .map_err(|_| XrpcError::invalid_request("the ack signature isn't base64url"))?,
        );
        if !knot_runtime::verify(&key, &bytes, &signature) {
            return Err(XrpcError::forbidden(
                "the ack signature doesn't verify against the origin knot's key",
            ));
        }
        spot_check_record(state, &origin, &input.repo_did, &input.superseded).await?;
    }
    if let Some(liar) = &foster.liar {
        release_liar(state, liar, &input.repo_did)
            .await
            .map_err(XrpcError::bad_gateway)?;
    }
    Ok((StatusCode::OK, Json(serde_json::json!({}))).into_response())
}

async fn origin_knot_url<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo_did: &RepoDid,
    skip_missing_knot_service: bool,
) -> Result<Option<Url>, XrpcError> {
    let url = match state.atproto.resolve_knot_endpoint(repo_did).await {
        Ok(url) => url,
        Err(error)
            if skip_missing_knot_service
                && matches!(
                    &error,
                    knot_atproto::AtprotoError::Resolve(knot_atproto::ResolveError::MissingKnot)
                ) =>
        {
            tracing::warn!(
                repo = %repo_did,
                "the repo's did document declares no tangled_knot service endpoint, so the ack skips the origin checks"
            );
            return Ok(None);
        }
        Err(error) => {
            return Err(match error {
                knot_atproto::AtprotoError::Resolve(_) => {
                    XrpcError::invalid_request(error.to_string())
                }
                other => other.into(),
            });
        }
    };
    if !crate::handover::url_is_trusted(&url) {
        return Err(XrpcError::invalid_request(format!(
            "the repo's knot endpoint {} must be https, or http on loopback",
            url.as_str()
        )));
    }
    let mut origin = url;
    origin.set_path("/");
    origin.set_query(None);
    origin.set_fragment(None);
    Ok(Some(origin))
}

async fn origin_key<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    origin: &Url,
) -> Result<PublicKeyBytes, XrpcError> {
    let multibase = knot_identity(
        state,
        origin,
        "origin knot",
        &Capability::SocialWrites,
        "doesn't serve COBs, so it can't be the origin of a fostered repo",
    )
    .await?;
    let key = CryptoKey::decode_owned(multibase)
        .map_err(|_| XrpcError::bad_gateway("the origin knot's multikey doesn't parse as a key"))?;
    if key.codec != KeyCodec::Secp256k1 {
        return Err(XrpcError::bad_gateway(
            "the origin knot's #atproto key isn't secp256k1",
        ));
    }
    Ok(PublicKeyBytes::from_bytes(key.bytes.as_ref().to_vec()))
}

async fn spot_check_record<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    origin: &Url,
    repo: &RepoDid,
    superseded: &[RecordAddress],
) -> Result<(), XrpcError> {
    let repos = state.repos.clone();
    let target = ReadGrant::internal(repo.clone());
    let superseded = superseded.to_vec();
    let picked = run_blocking(move || {
        let git = repos.open(&target)?;
        let chain_ref = knot_types::RefName::new(knot_cob2::ATPROTO_REF).expect("a valid ref name");
        let Some(tip) = git.find_ref(&chain_ref)? else {
            return Ok(None);
        };
        let chain = knot_cob2::git::Repository::open(git.git().clone());
        crate::handover::tree_records(&chain, tip)?
            .into_iter()
            .find(|(address, _)| {
                !crate::handover::knot_owned(address) && !superseded.contains(address)
            })
            .map(|(address, blob)| {
                Ok((
                    address,
                    RecordBody::new(chain.read_blob(blob.object_id())?)?.cid(),
                ))
            })
            .transpose()
    })
    .await?;
    let Some((address, shadowed)) = picked else {
        return Ok(());
    };
    let mut url = origin_url(origin, "xrpc/com.atproto.repo.getRecord")?;
    url.query_pairs_mut()
        .append_pair("repo", repo.as_str())
        .append_pair("collection", address.collection().as_str())
        .append_pair("rkey", address.rkey().as_str());
    let served = get_json(state.git_http.as_ref(), url, "origin knot").await?;
    let cid = served["cid"]
        .as_str()
        .and_then(knot_types::RecordCid::parse)
        .ok_or_else(|| {
            XrpcError::bad_gateway("the origin knot served getRecord without a cid it can name")
        })?;
    if cid != shadowed {
        return Err(XrpcError::bad_gateway(format!(
            "the origin knot serves {} at {cid} while the shadow holds {}",
            address.at_uri(repo),
            shadowed.cid()
        )));
    }
    Ok(())
}

pub(crate) fn origin_url(base: &Url, path: &str) -> Result<Url, XrpcError> {
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|_| XrpcError::bad_gateway("the origin knot's endpoint can't take a path"))?
        .extend(path.split('/'));
    Ok(url)
}

pub(crate) fn origin_root(base: &Url, path: &str) -> Url {
    let mut url = base.clone();
    url.set_path(path);
    url.set_query(None);
    url.set_fragment(None);
    url
}

pub async fn release_liar<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    liar: &LiarHydrant,
    repo: &RepoDid,
) -> Result<(), String> {
    let signer = state
        .secrets
        .signer(&state.knot_did)
        .map_err(|error| error.to_string())?;
    let method = Nsid::new_static(LIAR_UNMARK_LXM).expect("the unmark nsid is a literal nsid");
    let token = knot_atproto::mint_service_jwt(
        &signer,
        &state.knot_did,
        &liar.audience(),
        &method,
        state.now(),
    );
    let body = serde_json::json!({"dids": [repo.as_str()]})
        .to_string()
        .into_bytes();
    let mut request = HttpRequest::post(liar.unmark_url(), Bytes::from(body));
    let value = HeaderValue::from_str(&format!("Bearer {token}"))
        .map_err(|error| format!("the unmark token wouldn't become a header: {error}"))?;
    request.headers.insert(http::header::AUTHORIZATION, value);
    let response = liar
        .http
        .execute(request)
        .await
        .map_err(|error| format!("the liar hydrant is unreachable: {error}"))?;
    response
        .status
        .is_success()
        .then_some(())
        .ok_or_else(|| format!("the liar hydrant returned {}", response.status))
}
