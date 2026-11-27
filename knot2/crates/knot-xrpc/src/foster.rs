use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cid::Cid;
use http::{HeaderMap, HeaderValue, StatusCode};
use ipld_core::ipld::Ipld;
use serde::{Deserialize, Serialize};

use knot_acl::{ReadGrant, Repos};
use knot_capability::Capability;
use knot_cob::{
    ChangePayload, CobHome, CobStore, Emits, HistoryModel, KnotAuthored, Materialized, Record,
};
use knot_cobs::{Registry, RepoRef, RepoRegistryCob, Retired, deregister_repo, retire_repo};
use knot_git::Repo;
use knot_index::Resolved;
use knot_record::chain;
use knot_record::manifest::ManifestMeta;
use knot_runtime::{
    Clock, HttpLimits, HttpRequest, HttpTransport, PublicKeyBytes, ReqwestHttp, Signature, Signer,
};
use knot_storage::{RepoKv as _, RepoKvKey};
use knot_types::crypto::{KeyCodec, PublicKey as CryptoKey};
use knot_types::{
    AccountDid, ActorId, CobId, ContributionPolicy, MstKey, Nsid, OwnerDid, RecordAddress,
    RecordBody, RecordBodyError, RecordCid, RecordCollection, RecordRkey, RepoDid, RepoName,
    RepoRkey, ServiceDid, SubjectNumber, UnixSeconds, Visibility,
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
pub const REMINT_ROUTE: &str = "/xrpc/org.tangled.temp.server.reMintShadow";

pub(crate) const ACK_CONTEXT: &str = "org.tangled.temp.handover.ack.v1";

const MAX_RECORDS_PER_REQUEST: usize = 200;
const LIAR_UNMARK_PATH: &str = "/xrpc/org.tangled.foster.adminUnmarkLiarAccount";
const LIAR_UNMARK_LXM: &str = "org.tangled.foster.adminUnmarkLiarAccount";
const LIAR_UNMARK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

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
struct SeedInput {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
    manifest: serde_json::Value,
    records: Vec<SeedRecord>,
    #[serde(default)]
    deletes: Vec<SeedDelete>,
    #[serde(default, rename = "objectFormat")]
    object_format: Option<knot_types::ObjectFormat>,
}

#[derive(Deserialize)]
struct SeedDelete {
    collection: RecordCollection,
    rkey: RecordRkey,
}

#[derive(Deserialize)]
struct ManifestDeclaration {
    declaration: Declared,
    #[serde(rename = "contributionPolicy", default)]
    contribution_policy: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Declared {
    owner: OwnerDid,
    name: RepoName,
}

#[derive(Deserialize)]
struct SeedRecord {
    collection: RecordCollection,
    rkey: RecordRkey,
    author: AccountDid,
    #[serde(rename = "createdAt")]
    created_at: UnixSeconds,
    #[serde(rename = "subjectNumber", default)]
    subject_number: Option<SubjectNumber>,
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

struct CheckedRecord {
    address: RecordAddress,
    author: AccountDid,
    created_at: UnixSeconds,
    number: Option<SubjectNumber>,
    body: RecordBody,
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
    #[error("{0} never settles on an upgraded knot, so a shadow of it could never come home")]
    Unsettleable(String),
    #[error("the record doesn't decode as its collection's shape: {0}")]
    Undecodable(String),
    #[error("a string in the record contains a NUL byte, which no at:// record allows")]
    Nul,
    #[error("the ticket's title is blank, and a blank ticket can't come home as a real record")]
    BlankTitle,
    #[error(transparent)]
    Body(#[from] RecordBodyError),
}

impl CheckedRecord {
    fn new(record: SeedRecord, now: UnixSeconds) -> Result<Self, SeedAdmission> {
        if record.collection.as_str() == knot_record::git_refs::GIT_REFS_COLLECTION
            || record.collection.as_str() == knot_record::manifest::MANIFEST_COLLECTION
        {
            return Err(SeedAdmission::Reserved);
        }
        if record.created_at < UnixSeconds::new(0)
            || record.created_at > now.saturating_add_secs(86_400)
        {
            return Err(SeedAdmission::Stamp(record.created_at));
        }
        if record.record["$type"].as_str() != Some(record.collection.as_str()) {
            return Err(SeedAdmission::TypeMismatch(
                record.collection.as_str().to_owned(),
            ));
        }
        if contains_nul(&record.record) {
            return Err(SeedAdmission::Nul);
        }
        if record.collection.as_str() == knot_record::ticket::TICKET_COLLECTION
            && record.record["title"]["$type"].as_str() == Some(knot_record::ticket::INLINE_MARKUP)
            && record.record["title"]["text"]
                .as_str()
                .is_some_and(|text| text.trim().is_empty())
        {
            return Err(SeedAdmission::BlankTitle);
        }
        let body = RecordBody::from_cbor(&json_to_ipld(&record.record))?;
        match knot_cobs::validate_stored(&record.collection, &body) {
            None => {
                return Err(SeedAdmission::Unsettleable(
                    record.collection.as_str().to_owned(),
                ));
            }
            Some(Err(why)) => return Err(SeedAdmission::Undecodable(why)),
            Some(Ok(())) => {}
        }
        Ok(Self {
            address: RecordAddress::new(record.collection, record.rkey),
            author: record.author,
            created_at: record.created_at,
            number: record.subject_number,
            body,
        })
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
    use base64::Engine as _;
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

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Seeded {
    pub(crate) address: RecordAddress,
    pub(crate) author: AccountDid,
    pub(crate) produces: RecordCid,
    pub(crate) created_at: UnixSeconds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) number: Option<SubjectNumber>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SeedErasure {
    pub(crate) from: RecordCid,
    pub(crate) erased_at: UnixSeconds,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum SeedChange {
    Seed(Seeded),
    Erase(SeedErasure),
}

impl ChangePayload for SeedChange {
    const TYPE: &'static str = "org.tangled.temp.seed";

    fn address(&self) -> Option<RecordAddress> {
        match self {
            Self::Seed(seed) => Some(seed.address.clone()),
            Self::Erase(_) => None,
        }
    }

    fn emits(&self) -> Emits {
        match self {
            Self::Seed(seed) => Emits::Version(seed.produces),
            Self::Erase(_) => Emits::Tombstone,
        }
    }

    fn stamped_at(&self) -> Option<UnixSeconds> {
        match self {
            Self::Seed(seed) => Some(seed.created_at),
            Self::Erase(erase) => Some(erase.erased_at),
        }
    }
}

impl KnotAuthored for SeedChange {}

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
        .route(REMINT_ROUTE, post(remint_shadow::<H, C>))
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

async fn seed_repo<H: HttpTransport, C: Clock>(
    State(foster): State<Arc<Foster<H, C>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let state = &foster.state;
    state.legacy_admin_authorize(&headers)?;
    let input: SeedInput = decode(&body)?;
    if input.records.len() > MAX_RECORDS_PER_REQUEST {
        return Err(XrpcError::invalid_request(format!(
            "Too many records (max {MAX_RECORDS_PER_REQUEST})"
        )));
    }
    let SeedInput {
        repo_did,
        mut manifest,
        records,
        deletes,
        object_format,
    } = input;
    if let serde_json::Value::Object(fields) = &mut manifest {
        fields.insert(
            "contributionPolicy".to_owned(),
            serde_json::Value::String(ContributionPolicy::Anyone.name().to_owned()),
        );
    }
    let declared =
        serde_json::from_value::<ManifestDeclaration>(manifest.clone()).map_err(|error| {
            XrpcError::invalid_request(format!(
                "the manifest's declaration names no owner and name: {error}"
            ))
        })?;
    let Declared { owner, name } = declared.declaration;
    let policy = declared
        .contribution_policy
        .and_then(|policy| serde_json::from_value(policy).ok());
    let manifest = RecordBody::from_cbor(&json_to_ipld(&manifest))
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    let rkey = RepoRkey::from_repo_name(&name)
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    if let Some(record) = read_registry_record(state, &repo_did).await? {
        if record.visibility == Visibility::Private && !record.owner.is(&state.service_owner) {
            return Err(crate::reads::repo_not_found());
        }
        if !record.fostered {
            return Err(XrpcError::conflict(
                "the owner, name or repo DID is already taken",
            ));
        }
        if record.retired_at.is_some() {
            return Err(XrpcError::conflict(
                "the repo's shadow was retired by a handover ack, so it no longer accepts seeds",
            ));
        }
    }
    let (repo_did, key) = match hosted(state, &owner, &rkey)? {
        Some(existing) => {
            match state.index.visibility_of(&existing) {
                Resolved::Ready(Some(Visibility::Private)) if !owner.is(&state.service_owner) => {
                    return Err(crate::reads::repo_not_found());
                }
                Resolved::Ready(Some(_)) => {}
                Resolved::Ready(None) => return Err(crate::reads::repo_not_found()),
                Resolved::Warming => return Err(warming()),
            }
            match state.index.is_fostered(&existing) {
                Resolved::Ready(true) if existing == repo_did => {}
                Resolved::Ready(_) => {
                    return Err(XrpcError::conflict(
                        "the owner, name or repo DID is already taken",
                    ));
                }
                Resolved::Warming => return Err(warming()),
            }
            let actor = AccountDid::from(owner.clone());
            match crate::social::replace_manifest(
                state,
                actor.clone(),
                existing.clone(),
                manifest.clone(),
                state.now(),
            )
            .await
            {
                // an interrupted seed can register the repo without ever opening its manifest
                Err(error) if error.is_not_found() => {
                    crate::social::open_manifest(
                        state,
                        actor,
                        &knot_acl::Viewer::anonymous(),
                        existing.clone(),
                        manifest,
                        state.now(),
                    )
                    .await?
                }
                other => other?,
            }
            let public = state.secrets.public_key(&state.knot_did)?;
            (existing, ActorId::from_secp256k1(public.as_bytes()))
        }
        None => {
            foster_repo(
                state,
                owner,
                name,
                rkey,
                repo_did,
                manifest,
                policy,
                object_format,
            )
            .await?
        }
    };
    follow_manifest_spindle(state, &repo_did).await?;
    let results = commit_seeded(state, &repo_did, records, deletes).await?;
    Ok((
        http::StatusCode::OK,
        Json(SeedOutput {
            did: repo_did,
            key,
            results,
        }),
    )
        .into_response())
}

// a seeded manifest is written verbatim. its spindle never reaches the registry on its own
async fn follow_manifest_spindle<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) -> Result<(), XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let (state, grant) = (Arc::clone(state), ReadGrant::internal(repo.clone()));
    run_blocking(move || {
        let _guard = state.cob_locks.repo(grant.repo());
        let git = state.repos.open(&grant)?;
        // a failed reconcile doesn't fail the seed, the boot reconcile retries it
        if crate::materialize::reconcile_spindle(&state, &git, grant.repo(), &signer) == Ok(true) {
            state.index.refresh_registry()?;
        }
        Ok(())
    })
    .await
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
    match state.index.is_fostered(&params.repo_did) {
        Resolved::Ready(true) => {}
        Resolved::Ready(false) => return Err(crate::reads::repo_not_found()),
        Resolved::Warming => return Err(warming()),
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

    let Some(record) = read_registry_record(state, &input.repo_did)
        .await?
        .filter(|record| record.fostered)
    else {
        return Err(XrpcError::not_found("the repo isn't fostered on this knot"));
    };
    if let Some(retired_at) = record.retired_at
        && retired_at >= input.acked_at
    {
        return Ok((StatusCode::OK, Json(serde_json::json!({}))).into_response());
    }

    let origin = if foster.skip_origin_checks {
        tracing::warn!(
            repo = %input.repo_did,
            "the foster_ack_skip_origin_checks knob is set, so the ack retires the shadow without the origin checks"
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
    retire(state, &input.repo_did, input.acked_at).await?;
    if let Some(liar) = &foster.liar
        && !liar_released(state, liar, &input.repo_did).await
    {
        tracing::warn!(
            repo = %input.repo_did,
            "the ack retired the shadow but the liar hydrant wouldn't take the unmark, so the retire GC retries it"
        );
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
                "the repo's did document declares no tangled_knot service endpoint, so the ack retires the shadow without the origin checks"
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
        "doesn't serve COBs, so it can't be the origin of a retired shadow",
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
    let repo = repo.clone();
    let versions = run_blocking({
        let grant = ReadGrant::internal(repo.clone());
        move || {
            let git = repos.open(&grant)?;
            let store = CobStore::new(&git);
            seeded_versions(&store)
        }
    })
    .await?;
    let Some(version) = versions
        .iter()
        .find(|version| !superseded.contains(&version.address))
    else {
        return Ok(());
    };
    let mut url = origin_url(origin, "xrpc/com.atproto.repo.getRecord")?;
    url.query_pairs_mut()
        .append_pair("repo", repo.as_str())
        .append_pair("collection", version.address.collection().as_str())
        .append_pair("rkey", version.address.rkey().as_str());
    let served = get_json(state.git_http.as_ref(), url, "origin knot").await?;
    let cid = served["cid"]
        .as_str()
        .and_then(RecordCid::parse)
        .ok_or_else(|| {
            XrpcError::bad_gateway("the origin knot served getRecord without a cid it can name")
        })?;
    if cid != version.produces {
        return Err(XrpcError::bad_gateway(format!(
            "the origin knot serves {} at {cid} while the shadow recorded {}",
            version.address.at_uri(&repo),
            version.produces.cid()
        )));
    }
    Ok(())
}

async fn retire<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
    at: UnixSeconds,
) -> Result<(), XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let repos = state.repos.clone();
    let cob_locks = Arc::clone(&state.cob_locks);
    let knot_did = state.knot_did.clone();
    let repo = repo.clone();
    run_blocking(move || {
        let _guard = cob_locks.meta();
        let home = CobHome::from(&knot_did);
        with_registry(&repos, &knot_did, |store, object, registry| {
            let record = registry
                .record_of(&repo)
                .ok_or_else(|| XrpcError::not_found("the repo isn't registered on this knot"))?;
            let change = Retired {
                owner: record.owner.clone(),
                rkey: record.rkey.clone(),
                repo: repo.clone(),
                at,
            };
            retire_repo(store, &home, object, change, &signer, at)
                .map(|_| ())
                .map_err(XrpcError::from)
        })?
        .ok_or_else(|| XrpcError::not_found("no git repos registered on this knot"))
    })
    .await
}

async fn read_registry_record<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
) -> Result<Option<knot_cobs::RepoRecord>, XrpcError> {
    let (repos, knot) = (state.repos.clone(), state.knot_did.clone());
    let repo = repo.clone();
    run_blocking(move || {
        with_registry(&repos, &knot, |_, _, registry| {
            Ok(registry.record_of(&repo).cloned())
        })
        .map(Option::flatten)
    })
    .await
}

fn with_registry<T>(
    repos: &Repos,
    knot: &knot_types::KnotId,
    f: impl FnOnce(&CobStore, CobId, &Registry) -> Result<T, XrpcError>,
) -> Result<Option<T>, XrpcError> {
    let meta = repos.open_meta(knot)?;
    let store = CobStore::new(&meta);
    let Some(object) = crate::repos::registry_object(&store)? else {
        return Ok(None);
    };
    let (registry, _) = store.materialize::<RepoRegistryCob>(object)?;
    f(&store, object, &registry).map(Some)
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

fn hosted<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    owner: &OwnerDid,
    rkey: &RepoRkey,
) -> Result<Option<RepoDid>, XrpcError> {
    match state.index.resolve_repo(owner, rkey) {
        Resolved::Ready(Some(existing)) => match state.index.rkey_of(&existing) {
            Resolved::Ready(Some(canonical)) => Ok((canonical == *rkey).then_some(existing)),
            Resolved::Ready(None) => Ok(None),
            Resolved::Warming => Err(warming()),
        },
        Resolved::Warming => Err(warming()),
        Resolved::Ready(None) => Ok(None),
    }
}

fn warming() -> XrpcError {
    XrpcError::warming(
        "registry projection is still getting warmed by lewis' comforting hands, please retry shortly",
    )
}

#[allow(clippy::too_many_arguments)]
async fn foster_repo<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    owner: OwnerDid,
    name: RepoName,
    rkey: RepoRkey,
    repo_did: RepoDid,
    manifest: RecordBody,
    policy: Option<ContributionPolicy>,
    object_format: Option<knot_types::ObjectFormat>,
) -> Result<(RepoDid, ActorId), XrpcError> {
    let meta = ManifestMeta {
        contribution_policy: Some(policy.unwrap_or(state.contribution_policy)),
        spindle: None,
        description: None,
        website: None,
        topics: None,
        source: None,
        visibility: None,
    };
    crate::repos::seed_repo(
        state,
        AccountDid::from(owner.clone()),
        &knot_acl::Viewer::anonymous(),
        owner,
        name,
        meta,
        rkey,
        repo_did,
        crate::repos::Seeding::Fostered {
            manifest,
            object_format,
        },
        knot_types::Visibility::Public,
        None,
        None,
        state.now(),
    )
    .await
}

async fn commit_seeded<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo_did: &RepoDid,
    records: Vec<SeedRecord>,
    deletes: Vec<SeedDelete>,
) -> Result<Vec<RecordResult>, XrpcError> {
    let now = state.now();
    let checked = records
        .into_iter()
        .map(|record| {
            let collection = record.collection.clone();
            let rkey = record.rkey.clone();
            let outcome = CheckedRecord::new(record, now);
            (collection, rkey, outcome)
        })
        .collect();
    seed_checked(state, repo_did, checked, deletes).await
}

async fn seed_checked<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo_did: &RepoDid,
    checked: Vec<(
        RecordCollection,
        RecordRkey,
        Result<CheckedRecord, SeedAdmission>,
    )>,
    deletes: Vec<SeedDelete>,
) -> Result<Vec<RecordResult>, XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let state = Arc::clone(state);
    let repo = repo_did.clone();
    run_blocking(move || {
        let _guard = state.cob_locks.repo(&repo);
        let grant = ReadGrant::internal(repo.clone());
        let _guard = state.social.of(&grant).guard()?;
        let git = state.repos.open(&grant)?;
        let store = CobStore::new(&git);
        let home = CobHome::from(&repo);
        let mut standing = futures::executor::block_on(chain::leaves(&git))?;
        let mut objects = fostered_objects(&store)?;
        let mut results = checked
            .into_iter()
            .map(|(collection, rkey, outcome)| {
                let outcome = outcome
                    .map_err(|admission| XrpcError::invalid_request(admission.to_string()))
                    .and_then(|checked| {
                        seed_one(
                            &state,
                            &git,
                            &store,
                            &home,
                            &repo,
                            &signer,
                            &mut standing,
                            &mut objects,
                            &checked,
                        )
                    });
                RecordResult {
                    collection,
                    rkey,
                    error: outcome.err().map(|error| error.to_string()),
                }
            })
            .collect::<Vec<_>>();
        results.extend(erase_records(
            &state, &git, &store, &home, &repo, &signer, deletes,
        )?);
        Ok(results)
    })
    .await
}

fn erase_records(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    git: &Repo,
    store: &CobStore,
    home: &CobHome,
    repo: &RepoDid,
    signer: &dyn Signer,
    deletes: Vec<SeedDelete>,
) -> Result<Vec<RecordResult>, XrpcError> {
    if deletes.is_empty() {
        return Ok(Vec::new());
    }
    let standing = futures::executor::block_on(chain::leaves(git))?;
    let objects = fostered_objects(store)?;
    let now = state.now();
    Ok(deletes
        .into_iter()
        .map(|delete| {
            let collection = delete.collection.clone();
            let address = RecordAddress::new(delete.collection, delete.rkey.clone());
            let outcome = erase_one(
                state, git, store, home, repo, signer, &standing, &objects, &address, now,
            );
            RecordResult {
                collection,
                rkey: delete.rkey,
                error: outcome.err().map(|error| error.to_string()),
            }
        })
        .collect())
}

pub(crate) fn fostered_objects(
    store: &CobStore,
) -> Result<BTreeMap<RecordAddress, CobId>, XrpcError> {
    let mut objects = BTreeMap::new();
    for (type_name, object) in store.cobs()? {
        if type_name.as_str() == SeedChange::TYPE
            && let Some(address) = store.root_address::<SeedChange>(object)?
        {
            objects.entry(address).or_insert(object);
        }
    }
    Ok(objects)
}

pub(crate) struct SeededVersion {
    pub(crate) address: RecordAddress,
    pub(crate) object: CobId,
    pub(crate) produces: RecordCid,
    pub(crate) seeded: Seeded,
}

pub(crate) fn seed_type_name() -> knot_types::TypeName {
    knot_types::TypeName::new(SeedChange::TYPE).expect("the seed type is a valid type name")
}

pub(crate) fn seeded_versions(store: &CobStore) -> Result<Vec<SeededVersion>, XrpcError> {
    let seed_type = seed_type_name();
    fostered_objects(store)?
        .into_iter()
        .map(|(address, object)| {
            let changes = store.changes_of(&seed_type, object, HistoryModel::Convergent, None)?;
            let tip = changes.changes.last().ok_or_else(|| {
                XrpcError::internal(format!("the seeded graph for {address:?} has no changes"))
            })?;
            let SeedChange::Seed(seeded) = SeedChange::decode(tip.payload())
                .map_err(|error| XrpcError::internal(error.to_string()))?
            else {
                return Ok(None);
            };
            Ok(Some(SeededVersion {
                address,
                object,
                produces: seeded.produces,
                seeded,
            }))
        })
        .collect::<Result<Vec<Option<_>>, XrpcError>>()
        .map(|versions| versions.into_iter().flatten().collect())
}

pub(crate) fn seeds_of(store: &CobStore, object: CobId) -> Result<Vec<Seeded>, XrpcError> {
    store
        .changes_of(&seed_type_name(), object, HistoryModel::Convergent, None)?
        .changes
        .iter()
        .filter_map(|change| match SeedChange::decode(change.payload()) {
            Ok(SeedChange::Seed(seeded)) => Some(Ok(seeded)),
            Ok(SeedChange::Erase(_)) => None,
            Err(error) => Some(Err(XrpcError::internal(error.to_string()))),
        })
        .collect()
}

pub(crate) fn history_of(type_name: &knot_types::TypeName) -> Option<HistoryModel> {
    (type_name.as_str() == SeedChange::TYPE)
        .then_some(HistoryModel::Convergent)
        .or_else(|| knot_cobs::history_model_of(type_name))
}

#[allow(clippy::too_many_arguments)]
fn seed_one(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    git: &Repo,
    store: &CobStore<'_>,
    home: &CobHome,
    repo: &RepoDid,
    signer: &dyn Signer,
    standing: &mut BTreeMap<MstKey, Cid>,
    objects: &mut BTreeMap<RecordAddress, CobId>,
    checked: &CheckedRecord,
) -> Result<(), XrpcError> {
    let body = &checked.body;
    let address = checked.address.clone();
    let key = address.mst_key();
    let produces = body.cid();
    let current = standing.get(&key).copied();
    if current == Some(produces.cid()) {
        return Ok(());
    }
    let op = match current {
        None => chain::RecordOp::Create {
            record: body.clone(),
        },
        Some(current) => chain::RecordOp::Update {
            record: body.clone(),
            from: RecordCid::new(current)
                .ok_or_else(|| XrpcError::internal("A liveleaf isn't a record version"))?,
        },
    };
    let materialized = Materialized {
        change: SeedChange::Seed(Seeded {
            address: address.clone(),
            author: checked.author.clone(),
            produces,
            created_at: checked.created_at,
            number: checked.number,
        }),
        record: Record::version(body.clone()),
    };
    match objects.entry(address.clone()) {
        std::collections::btree_map::Entry::Occupied(existing) => {
            store.update_materialized(
                home,
                *existing.get(),
                &materialized,
                signer,
                checked.created_at,
            )?;
        }
        std::collections::btree_map::Entry::Vacant(slot) => {
            let created =
                store.create_materialized(home, &materialized, signer, checked.created_at)?;
            slot.insert(created.object);
        }
    }
    let feed = crate::firehose::feed_of(state, repo);
    let mut emit = feed.emit(repo, checked.created_at);
    futures::executor::block_on(chain::apply(
        git,
        repo,
        &[(address, op)],
        signer,
        &mut *emit,
        checked.created_at,
    ))
    .map_err(|error| {
        XrpcError::internal(format!(
            "Chain apply failed, however we did manage to store the change, and the next boot should hopefully materialize it: {error}"
        ))
    })?;
    standing.insert(key, produces.cid());
    emit.finish().map_err(|error| {
        XrpcError::internal(format!(
            "Firehose announcement unfortunately failed, but the literal record got saved: {error}"
        ))
    })?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn erase_one(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    git: &Repo,
    store: &CobStore<'_>,
    home: &CobHome,
    repo: &RepoDid,
    signer: &dyn Signer,
    leaves: &BTreeMap<MstKey, Cid>,
    objects: &BTreeMap<RecordAddress, CobId>,
    address: &RecordAddress,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    let object = objects
        .get(address)
        .copied()
        .ok_or_else(|| XrpcError::not_found("No such seeded record at that address"))?;
    let from = leaves
        .get(&address.mst_key())
        .copied()
        .and_then(RecordCid::new)
        .ok_or_else(|| XrpcError::not_found("Seeded record was already erased"))?;
    store.update_materialized(
        home,
        object,
        &Materialized {
            change: SeedChange::Erase(SeedErasure {
                from,
                erased_at: now,
            }),
            record: Record::Tombstone,
        },
        signer,
        now,
    )?;
    let feed = crate::firehose::feed_of(state, repo);
    let mut emit = feed.emit(repo, now);
    futures::executor::block_on(chain::apply(
        git,
        repo,
        &[(address.clone(), chain::RecordOp::Delete { from })],
        signer,
        &mut *emit,
        now,
    ))
    .map_err(|error| {
        XrpcError::internal(format!(
            "Chain apply failed, however we managed to store the erasure, next boot should hopefully materialize it: {error}"
        ))
    })?;
    emit.finish().map_err(|error| {
        XrpcError::internal(format!(
            "Firehose announcement unfortunately failed, but erasure got saved: {error}"
        ))
    })?;
    Ok(())
}

#[derive(Deserialize)]
struct RemintInput {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
    #[serde(rename = "objectFormat")]
    object_format: knot_types::ObjectFormat,
}

async fn remint_shadow<H: HttpTransport, C: Clock>(
    State(foster): State<Arc<Foster<H, C>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let state = &foster.state;
    state.legacy_admin_authorize(&headers)?;
    let input: RemintInput = decode(&body)?;
    let Some(record) = read_registry_record(state, &input.repo_did)
        .await?
        .filter(|record| record.fostered)
    else {
        return Err(XrpcError::not_found(
            "That repo isn't fostered on this knot",
        ));
    };
    if record.retired_at.is_some() {
        return Err(XrpcError::conflict(
            "That repo's shadow was retired by a handover ack shebang thing, so we're not gonna re-mint",
        ));
    }
    let repo = input.repo_did.clone();
    let snapshot = {
        let repos = state.repos.clone();
        let locks = Arc::clone(&state.cob_locks);
        let repo = repo.clone();
        run_blocking(move || {
            let _guard = locks.repo(&repo);
            let git = repos.open(&ReadGrant::internal(repo.clone()))?;
            let store = CobStore::new(&git);
            Ok((manifest_body(&store)?, seeded_snapshot(&store)?))
        })
        .await?
    };
    wipe_shadow(state, &repo, &record).await?;
    let (repo_did, key) = foster_repo(
        state,
        record.owner.clone(),
        record.name.clone(),
        record.rkey.clone(),
        repo,
        snapshot.0,
        Some(record.policy),
        Some(input.object_format),
    )
    .await?;
    let checked = snapshot
        .1
        .into_iter()
        .map(|checked| {
            (
                checked.address.collection().clone(),
                checked.address.rkey().clone(),
                Ok(checked),
            )
        })
        .collect();
    let results = seed_checked(state, &repo_did, checked, Vec::new()).await?;
    Ok((
        http::StatusCode::OK,
        Json(SeedOutput {
            did: repo_did,
            key,
            results,
        }),
    )
        .into_response())
}

fn manifest_body(store: &CobStore) -> Result<RecordBody, XrpcError> {
    let manifest_type = knot_types::TypeName::new(knot_record::manifest::MANIFEST_COLLECTION)
        .expect("manifest collection is valid type name");
    for (type_name, object) in store.cobs()? {
        if type_name != manifest_type {
            continue;
        }
        let history = knot_cobs::history_model_of(&manifest_type)
            .unwrap_or(knot_cob::HistoryModel::Convergent);
        let delta = store.changes_of(&manifest_type, object, history, None)?;
        if let Some(body) = delta
            .changes
            .iter()
            .rev()
            .find_map(|change| change.record.clone().into_body())
        {
            return Ok(body);
        }
    }
    Err(XrpcError::internal(
        "Fostered repo's manifest never opened, whoops",
    ))
}

fn seeded_snapshot(store: &CobStore) -> Result<Vec<CheckedRecord>, XrpcError> {
    let seed_type = seed_type_name();
    seeded_versions(store)?
        .into_iter()
        .map(|version| {
            let body =
                crate::social::tree_body(store, &seed_type, version.object, version.produces)?
                    .ok_or_else(|| {
                        XrpcError::internal(
                            "one record in this seeded recordset hasn't got any body data",
                        )
                    })?;
            Ok(CheckedRecord {
                address: version.address,
                author: version.seeded.author,
                created_at: version.seeded.created_at,
                number: version.seeded.number,
                body,
            })
        })
        .collect()
}

async fn wipe_shadow<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
    record: &knot_cobs::RepoRecord,
) -> Result<(), XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let (repos, knot) = (state.repos.clone(), state.knot_did.clone());
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let repo = repo.clone();
    let target = RepoRef {
        owner: record.owner.clone(),
        rkey: record.rkey.clone(),
    };
    let home = CobHome::from(&state.knot_did);
    let now = state.now();
    run_blocking(move || {
        let _repo_guard = cob_locks.repo(&repo);
        let _meta_guard = cob_locks.meta();
        with_registry(&repos, &knot, |store, object, _| {
            repos.remove(&repo).map_err(|error| {
                XrpcError::internal(format!(
                    "Shadow couldn't be removed from disk, so it'll be tried again next sweep: {error}"
                ))
            })?;
            deregister_repo(store, &home, object, target, repo.clone(), &signer, now)?;
            index.refresh_registry().map_err(|error| {
                XrpcError::internal(format!(
                    "Shadow was de-registered out, but registry projection refresh failed: {error}"
                ))
            })?;
            Ok(())
        })?
        .ok_or_else(|| XrpcError::not_found("No git repos registered on this knot"))
    })
    .await
}

pub async fn run_retire_gc<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    shutdown: tokio_util::sync::CancellationToken,
    liar: Option<LiarHydrant>,
) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let _first = tick.tick().await;
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = tick.tick() => gc_tick(&state, &liar).await,
        }
    }
}

pub async fn gc_tick<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    liar: &Option<LiarHydrant>,
) {
    let now = state.now();
    const RETIRE_GRACE_SECS: u64 = 3_600;
    let (repos, knot) = (state.repos.clone(), state.knot_did.clone());
    let candidates = run_blocking(move || {
        with_registry(&repos, &knot, |_, _, registry| {
            Ok(registry
                .records()
                .filter_map(|(repo, record)| {
                    record.retired_at.and_then(|at| {
                        u64::try_from(now.get().saturating_sub(at.get()))
                            .is_ok_and(|age| age >= RETIRE_GRACE_SECS)
                            .then(|| repo.clone())
                    })
                })
                .collect::<Vec<_>>())
        })
    })
    .await
    .unwrap_or_else(|error: XrpcError| {
        tracing::error!(%error, "retire GC couldn't read the registry");
        None
    })
    .unwrap_or_default();
    for repo in candidates {
        if let Some(liar) = liar
            && !liar_released(state, liar, &repo).await
        {
            continue;
        }
        if let Err(error) = gc_repo(state, &repo).await {
            tracing::error!(repo = %repo, %error, "retire GC couldn't remove the shadow");
        }
    }
}

async fn liar_released<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    liar: &LiarHydrant,
    repo: &RepoDid,
) -> bool {
    if state
        .repo_kv(&ReadGrant::internal(repo.clone()))
        .is_ok_and(|kv| crate::has(&kv, RepoKvKey::HandoverUnmarked))
    {
        return true;
    }
    match tokio::time::timeout(LIAR_UNMARK_TIMEOUT, release_liar(state, liar, repo)).await {
        Ok(Ok(())) => {
            if let Ok(kv) = state.repo_kv(&ReadGrant::internal(repo.clone()))
                && let Err(error) = kv.put(RepoKvKey::HandoverUnmarked, b"")
            {
                tracing::warn!(
                    repo = %repo,
                    %error,
                    "the liar release marker wouldn't write, so the next sweep asks the liar hydrant again"
                );
            }
            true
        }
        Ok(Err(error)) => {
            tracing::warn!(
                repo = %repo,
                %error,
                "the liar hydrant refused the unmark, so this shadow outlives its grace window"
            );
            false
        }
        Err(_) => {
            tracing::warn!(
                repo = %repo,
                "the liar hydrant unmark timed out, so this shadow outlives its grace window"
            );
            false
        }
    }
}

async fn release_liar<H: HttpTransport, C: Clock>(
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

async fn gc_repo<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) -> Result<(), XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let (repos, knot) = (state.repos.clone(), state.knot_did.clone());
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let lfs_store = state.lfs.store().clone();
    let deleted = repo.clone();
    let home = CobHome::from(&state.knot_did);
    let now = state.now();
    run_blocking(move || {
        let _repo_guard = cob_locks.repo(&deleted);
        let _meta_guard = cob_locks.meta();
        with_registry(&repos, &knot, |store, object, registry| {
            let record = registry
                .record_of(&deleted)
                .ok_or_else(|| XrpcError::not_found("the repo isn't registered on this knot"))?;
            let target = RepoRef {
                owner: record.owner.clone(),
                rkey: record.rkey.clone(),
            };
            repos
                .remove(&deleted)
                .map_err(|error| XrpcError::internal(format!("repo {deleted} couldn't be removed from disk, so it stays registered for the next sweep: {error}")))?;
            deregister_repo(store, &home, object, target, deleted.clone(), &signer, now)?;
            index.refresh_registry().map_err(|error| {
                XrpcError::internal(format!(
                    "repo {deleted} was deregistered but registry projection refresh failed: {error}"
                ))
            })?;
            if let Err(error) = lfs_store.remove(&deleted) {
                tracing::warn!(
                    repo = %deleted,
                    %error,
                    "lfs prefix removal on retire GC failed, orphan sweep will reclaim"
                );
            }
            Ok(())
        })?
        .ok_or_else(|| XrpcError::not_found("no git repos registered on this knot"))
    })
    .await
}
