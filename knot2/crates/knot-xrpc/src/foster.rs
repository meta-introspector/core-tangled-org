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
use cid::Cid;
use http::HeaderMap;
use ipld_core::ipld::Ipld;
use serde::{Deserialize, Serialize};

use knot_cob::{
    ChangePayload, CobHome, CobId, CobStore, Emits, HistoryModel, KnotAuthored, Materialized,
    Record,
};
use knot_git::Repo;
use knot_index::Resolved;
use knot_record::chain;
use knot_record::manifest::ManifestMeta;
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{
    AccountDid, ActorId, ContributionPolicy, MstKey, OwnerDid, RecordAddress, RecordBody,
    RecordBodyError, RecordCid, RecordCollection, RecordRkey, RepoDid, RepoName, RepoRkey,
    UnixSeconds,
};

use crate::XrpcState;
use crate::error::XrpcError;
use crate::query::ValidatedQuery;
use crate::{decode, enforce_pre_auth_limit, run_blocking};

pub const SEED_ROUTE: &str = "/xrpc/org.tangled.temp.server.seedRepo";
pub const UPLOAD_BLOB_ROUTE: &str = "/xrpc/org.tangled.temp.server.uploadBlob";

const MAX_RECORDS_PER_REQUEST: usize = 200;

#[derive(Deserialize)]
struct SeedInput {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
    manifest: serde_json::Value,
    records: Vec<SeedRecord>,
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

struct CheckedRecord {
    address: RecordAddress,
    author: AccountDid,
    created_at: UnixSeconds,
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
        let body = RecordBody::from_cbor(&json_to_ipld(&record.record))?;
        Ok(Self {
            address: RecordAddress::new(record.collection, record.rkey),
            author: record.author,
            created_at: record.created_at,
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
    address: RecordAddress,
    author: AccountDid,
    produces: RecordCid,
    created_at: UnixSeconds,
}

impl ChangePayload for Seeded {
    const TYPE: &'static str = "org.tangled.temp.seed";

    fn address(&self) -> Option<RecordAddress> {
        Some(self.address.clone())
    }

    fn emits(&self) -> Emits {
        Emits::Version(self.produces)
    }

    fn stamped_at(&self) -> Option<UnixSeconds> {
        Some(self.created_at)
    }
}

impl KnotAuthored for Seeded {}

struct Foster<H, C> {
    state: Arc<XrpcState<H, C>>,
}

pub fn router<H: HttpTransport, C: Clock>(state: Arc<XrpcState<H, C>>) -> Router {
    let limits = state.byte_limits.patch.get();
    let limiter = Arc::clone(&state);
    Router::new()
        .route(SEED_ROUTE, post(seed_repo::<H, C>))
        .route(
            UPLOAD_BLOB_ROUTE,
            post(upload_blob::<H, C>).layer(DefaultBodyLimit::max(
                knot_record::attachment::MAX_UPLOAD_BYTES as usize + 1024,
            )),
        )
        .layer(DefaultBodyLimit::max(limits))
        .layer(from_fn_with_state(limiter, enforce_pre_auth_limit::<H, C>))
        .with_state(Arc::new(Foster { state }))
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
        manifest,
        records,
    } = input;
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
    let (repo_did, key) = match hosted(state, &owner, &rkey)? {
        Some(existing) => {
            if existing != repo_did {
                return Err(XrpcError::conflict(
                    "that owner and name is already fostered under a different repo DID",
                ));
            }
            crate::social::replace_manifest(
                state,
                AccountDid::from(owner.clone()),
                existing.clone(),
                manifest,
                state.now(),
            )
            .await?;
            let public = state.secrets.public_key(&state.knot_did)?;
            (existing, ActorId::from_secp256k1(public.as_bytes()))
        }
        None => foster_repo(state, owner, name, rkey, repo_did, manifest, policy).await?,
    };
    let results = seed_records(state, &repo_did, records).await?;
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
    match state.index.rkey_of(&params.repo_did) {
        Resolved::Ready(Some(_)) => {}
        Resolved::Ready(None) => {
            return Err(XrpcError::not_found("No such repository on this knot"));
        }
        Resolved::Warming => return Err(warming()),
    }
    crate::blobs::store_upload(state, params.repo_did, &headers, body).await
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

async fn foster_repo<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    owner: OwnerDid,
    name: RepoName,
    rkey: RepoRkey,
    repo_did: RepoDid,
    manifest: RecordBody,
    policy: Option<ContributionPolicy>,
) -> Result<(RepoDid, ActorId), XrpcError> {
    let meta = ManifestMeta {
        contribution_policy: Some(policy.unwrap_or(state.contribution_policy)),
        spindle: None,
        description: None,
        website: None,
        topics: None,
        source: None,
    };
    crate::repos::seed_repo(
        state,
        AccountDid::from(owner.clone()),
        owner,
        name,
        meta,
        rkey,
        repo_did,
        crate::repos::Seeding::Fostered { manifest },
        None,
        None,
        state.now(),
    )
    .await
}

async fn seed_records<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo_did: &RepoDid,
    records: Vec<SeedRecord>,
) -> Result<Vec<RecordResult>, XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let state = Arc::clone(state);
    let repo = repo_did.clone();
    run_blocking(move || {
        let _guard = state.cob_locks.repo(&repo);
        let _guard = state.index.guard_social(&repo)?;
        let git = state.layout.open(&repo)?;
        let store = CobStore::new(&git);
        let home = CobHome::from(&repo);
        let mut standing = futures::executor::block_on(chain::leaves(&git))?;
        let mut objects = fostered_objects(&store)?;
        Ok(records
            .into_iter()
            .map(|record| {
                let collection = record.collection.clone();
                let rkey = record.rkey.clone();
                let outcome = CheckedRecord::new(record, state.now())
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
            .collect())
    })
    .await
}

pub(crate) fn fostered_objects(
    store: &CobStore,
) -> Result<BTreeMap<RecordAddress, CobId>, XrpcError> {
    let mut objects = BTreeMap::new();
    for (type_name, object) in store.cobs()? {
        if type_name.as_str() == Seeded::TYPE
            && let Some(address) = store.root_address::<Seeded>(object)?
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
}

pub(crate) fn seeded_versions(store: &CobStore) -> Result<Vec<SeededVersion>, XrpcError> {
    let seed_type =
        knot_types::TypeName::new(Seeded::TYPE).expect("the seed type is a valid type name");
    fostered_objects(store)?
        .into_iter()
        .map(|(address, object)| {
            let changes = store.changes_of(&seed_type, object, HistoryModel::Convergent, None)?;
            let tip = changes.changes.last().ok_or_else(|| {
                XrpcError::internal(format!("the seeded graph for {address:?} has no changes"))
            })?;
            let seeded = Seeded::decode(tip.payload())
                .map_err(|error| XrpcError::internal(error.to_string()))?;
            Ok(SeededVersion {
                address,
                object,
                produces: seeded.produces,
            })
        })
        .collect()
}

pub(crate) fn history_of(type_name: &knot_types::TypeName) -> Option<HistoryModel> {
    (type_name.as_str() == Seeded::TYPE)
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
        change: Seeded {
            address: address.clone(),
            author: checked.author.clone(),
            produces,
            created_at: checked.created_at,
        },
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
    let mut emit = crate::FirehoseEmit::new(&state.firehose, repo, checked.created_at);
    futures::executor::block_on(chain::apply(
        git,
        repo,
        &[(address, op)],
        signer,
        &mut emit,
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
