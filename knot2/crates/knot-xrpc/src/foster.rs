use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use cid::Cid;
use http::HeaderMap;
use serde::{Deserialize, Serialize};

use knot_cob::{
    ChangePayload, CobHome, CobId, CobStore, Emits, KnotAuthored, Materialized, Record,
};
use knot_git::Repo;
use knot_index::Resolved;
use knot_record::chain;
use knot_record::manifest::{ManifestMeta, ManifestSource};
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{
    AccountDid, ActorId, BranchName, MstKey, OwnerDid, RecordAddress, RecordBody, RecordBodyError,
    RecordCid, RecordCollection, RecordRkey, RepoDid, RepoName, RepoRkey, UnixSeconds,
};

use crate::XrpcState;
use crate::body::SourceUrl;
use crate::error::XrpcError;
use crate::{decode, enforce_pre_auth_limit, run_blocking};

pub const SEED_ROUTE: &str = "/xrpc/org.tangled.temp.server.seedRepo";

const MAX_RECORDS_PER_REQUEST: usize = 200;

#[derive(Deserialize)]
struct SeedInput {
    name: RepoName,
    #[serde(rename = "ownerDid")]
    owner_did: OwnerDid,
    #[serde(rename = "defaultBranch")]
    default_branch: Option<BranchName>,
    #[serde(default)]
    source: Option<SourceUrl>,
    records: Vec<SeedRecord>,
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
    Stamp(i64),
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
            return Err(SeedAdmission::Stamp(record.created_at.get()));
        }
        let body = RecordBody::from_cbor(&record.record)?;
        Ok(Self {
            address: RecordAddress::new(record.collection, record.rkey),
            author: record.author,
            created_at: record.created_at,
            body,
        })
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
    let auth = Arc::clone(&state);
    let limiter = Arc::clone(&state);
    Router::new()
        .route(SEED_ROUTE, post(seed_repo::<H, C>))
        .layer(DefaultBodyLimit::max(limits))
        .layer(from_fn_with_state(auth, enforce_foster_auth::<H, C>))
        .layer(from_fn_with_state(limiter, enforce_pre_auth_limit::<H, C>))
        .with_state(Arc::new(Foster { state }))
}

async fn enforce_foster_auth<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    request: Request,
    next: Next,
) -> Response {
    match admitted(&state, &headers) {
        true => next.run(request).await,
        false => XrpcError::auth_required("invalid credentials").into_response(),
    }
}

fn admitted<H: HttpTransport, C: Clock>(state: &XrpcState<H, C>, headers: &HeaderMap) -> bool {
    state.legacy_admin_secret.as_ref().is_some_and(|secret| {
        matches!(
            secret.attempt(headers),
            crate::legacy_admin::LegacyAdminAttempt::Admitted
        )
    })
}

async fn seed_repo<H: HttpTransport, C: Clock>(
    State(foster): State<Arc<Foster<H, C>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let state = &foster.state;
    if !admitted(state, &headers) {
        return Err(XrpcError::auth_required("invalid credentials"));
    }
    let input: SeedInput = decode(&body)?;
    let rkey = RepoRkey::from_repo_name(&input.name)
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    if input.records.len() > MAX_RECORDS_PER_REQUEST {
        return Err(XrpcError::invalid_request(format!(
            "Too many records (max {MAX_RECORDS_PER_REQUEST})"
        )));
    }
    let SeedInput {
        name,
        owner_did: owner,
        default_branch,
        source,
        records,
    } = input;
    let (repo_did, key) = match hosted(state, &owner, &rkey)? {
        Some(existing) => {
            if let Some(source) = &source {
                crate::imports::retry_failed(
                    state,
                    &existing,
                    source,
                    crate::forks::SourceKind::Import,
                )
                .await?;
            }
            let public = state.secrets.public_key(&state.knot_did)?;
            (existing, ActorId::from_secp256k1(public.as_bytes()))
        }
        None => foster_repo(state, owner.clone(), name, default_branch, source, rkey).await?,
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

fn hosted<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    owner: &OwnerDid,
    rkey: &RepoRkey,
) -> Result<Option<RepoDid>, XrpcError> {
    match state.index.resolve_repo(owner, rkey) {
        Resolved::Ready(Some(existing)) => match state.index.owner_of(&existing) {
            Resolved::Ready(Some(found)) if found == *owner => Ok(Some(existing)),
            Resolved::Ready(Some(_)) => Err(XrpcError::conflict(
                "git repo with that rkey/name is hosted under a different owner",
            )),
            Resolved::Warming => Err(warming()),
            Resolved::Ready(None) => Ok(None),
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
    default_branch: Option<BranchName>,
    source: Option<SourceUrl>,
    rkey: RepoRkey,
) -> Result<(RepoDid, ActorId), XrpcError> {
    let now = state.now();
    let knot_signer = state.secrets.signer(&state.knot_did)?;
    let fork = match &source {
        Some(source) => Some((
            crate::forks::ForkSource::resolve(state, source).await?,
            crate::forks::SourceKind::Import,
        )),
        None => None,
    };
    let meta = ManifestMeta {
        contribution_policy: Some(state.contribution_policy),
        spindle: None,
        description: None,
        website: None,
        topics: None,
        source: source.map(|source| ManifestSource::External {
            uri: source.as_url().clone(),
        }),
    };
    let head = default_branch.as_ref().map(|branch| branch.head_ref());
    let nonce = knot_atproto::MintNonce::mint(&*state.entropy, &owner, &rkey);
    let prepared = knot_atproto::prepare_repo_did(&knot_signer, &state.knot_service_url, &nonce)?;
    let repo_did = prepared.did.clone();
    crate::repos::seed_repo(
        state,
        AccountDid::from(owner.clone()),
        owner,
        name,
        meta,
        rkey,
        repo_did.clone(),
        Some(crate::plc::PendingGenesis {
            did: repo_did.as_str().to_owned(),
            operation: prepared.operation().clone(),
        }),
        fork,
        head,
        now,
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
