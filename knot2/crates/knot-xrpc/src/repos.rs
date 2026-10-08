use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::HeaderMap;
use serde::{Deserialize, Serialize};

use knot_acl::{KnotAcl, can_admin_knot, can_delete_repo};
use knot_atproto::{PreparedRepoDid, RecordPresence};
use knot_cob::{CobHome, CobId, CobStore};
use knot_cobs::{
    Registration, RegistryChange, Rename, RepoRef, RepoRegistryCob, deregister_repo, register_repo,
};
use knot_git::{GitError, Haves, Layout, Repo, Wants};
use knot_index::Resolved;
use knot_record::manifest::{
    ManifestMeta, ManifestRecord, ManifestSource, RepoDescription, RepoTopics,
};
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{
    AccountDid, ActorId, BranchName, ContributionPolicy, OwnerDid, RefName, RepoDid, RepoName,
    RepoRkey, ServiceDid, UnixSeconds,
};

use crate::error::XrpcError;
use crate::reservations::ReserveDecision;
use crate::{XrpcState, decode, ok_empty, run_blocking};

pub(crate) const CREATE_ROUTE: &str = "/xrpc/org.tangled.repo.createRepo";
pub(crate) const DELETE_ROUTE: &str = "/xrpc/sh.tangled.repo.delete";
pub(crate) const RENAME_ROUTE: &str = "/xrpc/sh.tangled.repo.rename";
pub(crate) const RESERVE_ROUTE: &str = "/xrpc/sh.tangled.repo.reserveKey";
pub(crate) const POLICY_ROUTE: &str = "/xrpc/sh.tangled.repo.setContributionPolicy";

#[derive(Deserialize)]
struct CreateInput {
    name: RepoName,
    did: Option<RepoDid>,
    #[serde(rename = "defaultBranch")]
    default_branch: Option<BranchName>,
    spindle: Option<ServiceDid>,
    description: Option<RepoDescription>,
    website: Option<url::Url>,
    topics: Option<RepoTopics>,
    source: Option<ManifestSource>,
}

#[derive(Serialize)]
struct CreateOutput {
    did: RepoDid,
    key: ActorId,
}

#[derive(Deserialize)]
struct DeleteInput {
    repo: RepoDid,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
struct RenameInput {
    repo: RepoDid,
    rkey: RepoRkey,
    name: RepoName,
}

#[derive(Deserialize)]
struct ReserveInput {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
}

#[derive(Serialize)]
struct ReserveOutput {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
    key: ActorId,
}

pub(crate) async fn reserve_key<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    crate::authorize_create(
        &state,
        &actor,
        "only knot admin or member may reserve a repository key",
    )
    .await?;
    let ReserveInput { repo_did } = decode(&body)?;
    if repo_did.as_str() == state.knot_did.as_str() {
        return Err(XrpcError::invalid_request(
            "repoDid mustn't be knot's own identity",
        ));
    }
    match state.index.owner_of(&repo_did) {
        Resolved::Ready(Some(_)) => {
            return Err(XrpcError::conflict(
                "that repo DID is already hosted on this knot",
            ));
        }
        Resolved::Warming => {
            return Err(XrpcError::warming(
                "registry projection is still warming, please retry shortly",
            ));
        }
        Resolved::Ready(None) => {}
    }

    let now = state.now();
    state.reservations.prune(now);

    match state.reservations.try_reserve(&repo_did, &actor, now) {
        ReserveDecision::HeldByOther => {
            return Err(XrpcError::conflict(
                "that repo DID is reserved by another account",
            ));
        }
        ReserveDecision::PerActorFull => {
            return Err(XrpcError::rate_limited(
                knot_resource::Bucket::ActorReservations,
                "you are holding maximum number of reserved repository keys awaiting creation",
            ));
        }
        ReserveDecision::GlobalFull => {
            return Err(XrpcError::rate_limited(
                knot_resource::Bucket::KnotReservations,
                "knot is holding maximum number of reserved repository keys awaiting creation",
            ));
        }
        ReserveDecision::Fresh | ReserveDecision::Renewed => {}
    }

    let public = match state.secrets.public_key(&state.knot_did) {
        Ok(public) => public,
        Err(error) => {
            state.reservations.release(&repo_did);
            return Err(error.into());
        }
    };
    let key = ActorId::from_secp256k1(public.as_bytes());

    Ok((http::StatusCode::OK, Json(ReserveOutput { repo_did, key })).into_response())
}

pub(crate) async fn create_repo<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    crate::authorize_create(
        &state,
        &actor,
        "only knot admin or member may create repositories",
    )
    .await?;

    let input: CreateInput = decode(&body)?;
    let head = input.default_branch.map(|branch| branch.head_ref());
    RepoRkey::new(input.name.as_str())
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    let rkey = RepoRkey::new(input.name.as_str().to_lowercase())
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    let source = match &input.source {
        Some(source) => Some(source_of(&state, source).await?),
        None => None,
    };
    let meta = ManifestMeta {
        spindle: input.spindle,
        description: input.description,
        website: input.website,
        topics: input.topics,
        source: input.source,
    };

    let owner = OwnerDid::new(actor.as_str()).expect("account DID is always a valid owner DID");
    match state.index.resolve_repo(&owner, &rkey) {
        Resolved::Ready(Some(existing)) => match state.index.rkey_of(&existing) {
            Resolved::Ready(Some(canonical)) if canonical == rkey => {
                if let Some(source) = &source
                    && crate::imports::retry_failed(&state, &existing, &source.url, source.kind)
                        .await?
                {
                    let public = state.secrets.public_key(&state.knot_did)?;
                    let key = ActorId::from_secp256k1(public.as_bytes());
                    return Ok((
                        http::StatusCode::OK,
                        Json(CreateOutput { did: existing, key }),
                    )
                        .into_response());
                }
                return Err(XrpcError::conflict(
                    "repository with that record key already exists for this owner",
                ));
            }
            Resolved::Warming => {
                return Err(XrpcError::warming(
                    "registry projection is still warming, please retry shortly",
                ));
            }
            _ => {}
        },
        Resolved::Warming => {
            return Err(XrpcError::warming(
                "registry projection is still warming, please retry shortly",
            ));
        }
        Resolved::Ready(None) => {}
    }

    let fork = match &source {
        Some(source) => Some((
            crate::forks::ForkSource::resolve(&state, &source.url).await?,
            source.kind,
        )),
        None => None,
    };
    let object_format = fork.as_ref().map(|(fork, _)| fork.refs.object_format);
    let queued_import = fork.is_some();

    let (repo_did, provisioning) = provision_repo_did(&state, &actor, &rkey, input.did).await?;
    let now = state.now();
    let knot_signer = state.secrets.signer(&state.knot_did)?;
    let key = ActorId::from_secp256k1(knot_signer.public_key().as_bytes());

    let manifest =
        ManifestRecord::new(owner.clone(), input.name.clone(), meta, now, actor.clone())?.body()?;
    let registration = Registration {
        owner,
        rkey,
        name: input.name,
        repo: repo_did.clone(),
        created_at: now,
        policy: state.contribution_policy,
    };

    let lfs_store = state.lfs.as_ref().map(|web| Arc::clone(&web.handle.store));
    let layout = state.layout.clone();
    let placed = repo_did.clone();
    let lfs = lfs_store.clone();
    let provisioning = run_blocking(move || {
        let repo = match object_format {
            Some(format) => layout.create_with_format(&placed, format),
            None => layout.create(&placed),
        }
        .map_err(|error| match error {
            GitError::AlreadyExists(_) => XrpcError::conflict("repository already exists on disk"),
            GitError::ReservedDid(_) => {
                XrpcError::invalid_request("repoDid mustn't be knot's own identity")
            }
            other => XrpcError::internal(other.to_string()),
        })?;
        let outcome = stage_repo(&repo, head.as_ref());
        if outcome.is_err() {
            rollback_local(&layout, lfs.as_deref(), &placed);
        }
        outcome.map(|()| provisioning)
    })
    .await?;

    if let (Some((fork, kind)), Some(source)) = (&fork, &source)
        && let Err(error) = crate::imports::stage(&state, &repo_did, &source.url, *kind, &fork.refs)
    {
        let layout = state.layout.clone();
        let placed = repo_did.clone();
        let lfs = lfs_store.clone();
        let _ = run_blocking(move || {
            rollback_local(&layout, lfs.as_deref(), &placed);
            Ok(())
        })
        .await;
        return Err(error);
    }

    let reserved = matches!(provisioning, Provisioned::Reserved);
    let genesis = match &provisioning {
        Provisioned::Minted(prepared) => Some(crate::plc::PendingGenesis {
            did: repo_did.as_str().to_owned(),
            operation: prepared.operation().clone(),
        }),
        Provisioned::Reserved => None,
    };
    let genesis_op = genesis.as_ref().map(|entry| entry.operation.clone());
    let layout = state.layout.clone();
    let cob_locks = Arc::clone(&state.cob_locks);
    let meta_path = state.meta_path.clone();
    let placed = repo_did.clone();
    let lfs = lfs_store.clone();
    let home = CobHome::from(&state.knot_did);
    run_blocking(move || {
        let _guard = cob_locks.meta();
        let was_queued = genesis.is_some();
        let outcome = Repo::open(&meta_path)
            .map_err(XrpcError::from)
            .and_then(|meta| {
                let queued = match genesis {
                    Some(entry) => crate::plc::enqueue_pending_genesis(&meta, entry),
                    None => Ok(()),
                };
                let registered = queued.and_then(|()| {
                    register(
                        &CobStore::new(&meta),
                        &home,
                        registration,
                        &knot_signer,
                        now,
                    )
                });
                if registered.is_err()
                    && was_queued
                    && let Err(cleanup) = crate::plc::drop_pending_genesis(&meta, &placed)
                {
                    tracing::warn!(
                        repo = %placed,
                        %cleanup,
                        "a dead genesis row stays queued beside the rolled back repository"
                    );
                }
                registered
            });
        if outcome.is_err() {
            rollback_local(&layout, lfs.as_deref(), &placed);
        }
        if let Err(error) = &outcome
            && !reserved
        {
            tracing::error!(
                repo = %placed,
                %error,
                "repository registration failed; the minted repository was rolled back"
            );
        }
        outcome
    })
    .await?;

    if reserved {
        state.reservations.release(&repo_did);
    }

    if let Some(operation) = &genesis_op
        && let Err(error) = state
            .atproto
            .submit_plc_operation(&repo_did, operation)
            .await
    {
        tracing::warn!(repo = %repo_did, %error, "genesis didn't post at birth; the plc sweeper retries it");
    }

    // the import sidecar is already queued on disk, so any error past this point
    // must wake the import queue instead of stranding a Queued job until restart
    let outcome: Result<(), XrpcError> = async {
        let index = Arc::clone(&state.index);
        let refreshed = repo_did.clone();
        run_blocking(move || {
            index.refresh_registry().map_err(|error| {
                XrpcError::internal(format!(
                    "repo {refreshed} was created and registered but registry projection refresh failed: {error}"
                ))
            })
        })
        .await?;

        let knot_signer = state.secrets.signer(&state.knot_did)?;
        let layout = state.layout.clone();
        let cob_locks = Arc::clone(&state.cob_locks);
        let firehose = Arc::clone(&state.firehose);
        let did = repo_did.clone();
        let initialized = repo_did.clone();
        let chunk = run_blocking(move || -> Result<knot_record::chain::CommitChunk, XrpcError> {
            let identity = firehose.reserve();
            let account = firehose.reserve();
            let _guard = cob_locks.repo(&initialized);
            let git = layout.open(&initialized)?;
            let mut emit = crate::FirehoseEmit::new(&firehose, &did, now);
            let tail = futures::executor::block_on(knot_record::chain::initialize(
                &git,
                &did,
                &knot_signer,
                &mut emit,
                now,
            ))?;
            let drift = knot_record::git_ref::desired_records(&git, &[], None, &[])
                .inspect_err(|error| {
                    tracing::warn!(repo = %did, %error, "a fork's seeded ref set wouldn't build; the boot pass or its first push resyncs it")
                })
                .ok()
                .filter(|records| !records.is_empty());
            let tail = match drift {
                Some(drift) => {
                    match futures::executor::block_on(knot_record::chain::sync(
                        &git,
                        &did,
                        std::slice::from_ref(
                            &knot_types::RecordCollection::new(
                                knot_record::git_ref::GIT_REF_COLLECTION,
                            )
                            .expect("Git ref collection is valid nsid"),
                        ),
                        &knot_record::chain::in_tree(drift),
                        &knot_signer,
                        &mut emit,
                        now,
                    )) {
                        Ok(chunks) => chunks.into_iter().last().unwrap_or(tail),
                        Err(error) => {
                            tracing::warn!(repo = %did, %error, "a fork's seeded refs wouldn't project at birth; the boot pass or its first push resyncs them");
                            tail
                        }
                    }
                }
                None => tail,
            };
            let tail = match knot_record::git_refs::desired_record(&git) {
                Ok(record) => match futures::executor::block_on(knot_record::chain::sync(
                    &git,
                    &did,
                    std::slice::from_ref(&knot_record::git_refs::git_refs_collection()),
                    &knot_record::chain::in_tree(record),
                    &knot_signer,
                    &mut emit,
                    now,
                )) {
                    Ok(chunks) => chunks.into_iter().last().unwrap_or(tail),
                    Err(error) => {
                        tracing::warn!(repo = %did, %error, "a new repo's refs record wouldn't project at birth; the boot pass or its first push resyncs it");
                        tail
                    }
                },
                Err(error) => {
                    tracing::warn!(repo = %did, %error, "a new repo's refs record wouldn't build; the boot pass or its first push resyncs it");
                    tail
                }
            };
            emit.finish()?;
            crate::firehose::fulfill_identity(identity, &did, now);
            crate::firehose::fulfill_account(account, &did, true, None, now);
            Ok(tail)
        })
        .await?;
        crate::firehose::publish_sync(&state.firehose, &repo_did, &chunk.rev, &chunk.commit, now);
        crate::social::open_manifest(&state, actor, repo_did.clone(), manifest, now).await
    }
    .await;
    if queued_import {
        state.imports.wake(repo_did.clone());
    }
    outcome?;

    Ok((
        http::StatusCode::OK,
        Json(CreateOutput { did: repo_did, key }),
    )
        .into_response())
}

async fn source_of<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    source: &ManifestSource,
) -> Result<crate::body::Source, XrpcError> {
    let (url, kind) = match source {
        ManifestSource::Tangled { did } => {
            // TODO: short-circuit to knot_service_url when the source DID is hosted on this knot
            let identity = state
                .atproto
                .resolve_identity(&AccountDid::from(did.clone()))
                .await?;
            let mut url = identity.pds.url().clone();
            url.path_segments_mut()
                .map_err(|()| XrpcError::invalid_request("source repo's knot url can't be a base"))?
                .pop_if_empty()
                .push(did.as_str());
            (url, crate::forks::SourceKind::Fork)
        }
        ManifestSource::External { uri } => (uri.clone(), crate::forks::SourceKind::Import),
    };
    crate::body::SourceUrl::from_url(url)
        .map(|url| crate::body::Source { url, kind })
        .map_err(XrpcError::invalid_request)
}

pub(crate) async fn populate<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo_did: &RepoDid,
    fork: &crate::forks::ForkSource,
    kind: crate::forks::SourceKind,
) -> Result<Vec<knot_lfs::LfsOid>, XrpcError> {
    let tips = fork.refs.tips();
    let scratch = state.layout.scratch_dir().to_path_buf();
    std::fs::create_dir_all(&scratch).map_err(|error| XrpcError::internal(error.to_string()))?;
    let staged_tips = tips.clone();
    let pack = tempfile::Builder::new()
        .prefix("import-pack.")
        .tempfile_in(&scratch)
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    crate::forks::fetch_pack_into(
        state,
        &fork.upstream,
        knot_pack::WantOids::new(tips.clone()),
        knot_pack::HaveOids::default(),
        fork.refs.object_format,
        state.byte_limits.import_pack.get(),
        pack.path(),
    )
    .await?;
    let layout = state.layout.clone();
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let placed = repo_did.clone();
    let origin = fork.origin.clone();
    let refs = fork.refs.clone();
    run_blocking(move || {
        let _guard = cob_locks.repo(&placed);
        if !matches!(index.owner_of(&placed), Resolved::Ready(Some(_))) {
            return Err(XrpcError::conflict("repository was deleted during import"));
        }
        let repo = layout.open(&placed)?;
        let staging = knot_git::Staging::new(&repo)
            .map_err(|error| XrpcError::internal(error.to_string()))?;
        knot_pack::ingest_pack_file(
            &staging.repo().objects_dir(),
            pack.path(),
            &knot_pack::PackLimits::default(),
            repo.object_format().kind(),
        )
        .map_err(|error| {
            XrpcError::bad_gateway(format!("fork source pack is unusable: {error}"))
        })?;
        if !crate::forks::connected(staging.repo(), Wants::new(&staged_tips), Haves::new(&[]))? {
            return Err(XrpcError::bad_gateway(
                "fork source sent an incomplete pack",
            ));
        }
        staging
            .migrate_into(&repo)
            .map_err(|error| XrpcError::internal(error.to_string()))?;
        crate::forks::apply_source_refs(&repo, &refs, &origin, kind)
    })
    .await?;
    let missing = crate::lfs::mirror_fork_objects(
        Arc::clone(state),
        fork.upstream.clone(),
        repo_did.clone(),
        knot_pack::WantOids::new(tips),
        knot_pack::HaveOids::default(),
    )
    .await?;
    if !crate::imports::hosted(state, repo_did) {
        if let Some(lfs) = &state.lfs {
            let _ = lfs.handle.store.remove_repo(repo_did);
        }
        return Err(XrpcError::conflict("repository was deleted during import"));
    }
    Ok(missing)
}

fn rollback_local(layout: &Layout, lfs: Option<&knot_lfs::DiskStore>, repo_did: &RepoDid) {
    if let Some(store) = lfs
        && let Err(error) = store.remove_repo(repo_did)
    {
        tracing::error!(repo = %repo_did, %error, "couldn't roll back lfs prefix");
    }
    if let Err(error) = layout.remove(repo_did) {
        tracing::error!(repo = %repo_did, %error, "couldn't roll back on-disk repo :3");
    }
}

enum Provisioned {
    Minted(PreparedRepoDid),
    Reserved,
}

async fn provision_repo_did<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    actor: &knot_types::AccountDid,
    rkey: &RepoRkey,
    provided: Option<RepoDid>,
) -> Result<(RepoDid, Provisioned), XrpcError> {
    match provided {
        Some(did) => {
            match state.index.owner_of(&did) {
                Resolved::Ready(Some(_)) => {
                    return Err(XrpcError::conflict(
                        "that repo DID is already hosted on this knot",
                    ));
                }
                Resolved::Warming => {
                    return Err(XrpcError::warming(
                        "registry projection is still warming, please retry shortly",
                    ));
                }
                Resolved::Ready(None) => {}
            }
            if !state.reservations.holder_is(&did, actor, state.now()) {
                return Err(XrpcError::invalid_request(
                    "reserve this repoDid for your own account via sh.tangled.repo.reserveKey before creating it",
                ));
            }
            let knot_public = state.secrets.public_key(&state.knot_did)?;
            state
                .atproto
                .verify_account_document(&did, &knot_public, &state.knot_service_url)
                .await
                .map_err(|error| match error {
                    knot_atproto::AtprotoError::Resolve(_) => XrpcError::invalid_request(
                        "repoDid document must publish #atproto verification method naming \
                            this knot's key and #atproto_pds service pointing at it",
                    ),
                    other => other.into(),
                })?;
            Ok((did, Provisioned::Reserved))
        }
        None => {
            let knot_signer = state.secrets.signer(&state.knot_did)?;
            let owner =
                OwnerDid::new(actor.as_str()).expect("account DID is always a valid owner DID");
            let nonce = knot_atproto::MintNonce::mint(&*state.entropy, &owner, rkey);
            let prepared =
                knot_atproto::prepare_repo_did(&knot_signer, &state.knot_service_url, &nonce)
                    .map_err(XrpcError::from)?;
            Ok((prepared.did.clone(), Provisioned::Minted(prepared)))
        }
    }
}

fn stage_repo(repo: &Repo, head: Option<&RefName>) -> Result<(), XrpcError> {
    if let Some(refname) = head {
        repo.set_head(refname)?;
    }
    Ok(())
}

fn registry_object(store: &CobStore) -> Result<Option<CobId>, XrpcError> {
    match store
        .list::<RepoRegistryCob>()
        .map_err(XrpcError::from)?
        .as_slice()
    {
        [] => Ok(None),
        [object] => Ok(Some(*object)),
        many => Err(XrpcError::internal(format!(
            "{} repo registry objects share meta-repo",
            many.len()
        ))),
    }
}

fn register(
    store: &CobStore,
    home: &CobHome,
    registration: Registration,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    match registry_object(store)? {
        None => store
            .create(home, &RegistryChange::Register(registration), signer, now)
            .map(|_| ())
            .map_err(XrpcError::from),
        Some(object) => register_repo(store, home, object, registration, signer, now)
            .map(|_| ())
            .map_err(XrpcError::from),
    }
}

pub(crate) async fn delete_repo<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    let DeleteInput {
        repo: repo_did,
        force,
    } = decode(&body)?;

    let RepoRef { owner: did, rkey } = match state.index.ownership_of(&repo_did) {
        Resolved::Ready(Some(found)) => found,
        Resolved::Ready(None) => return Ok(ok_empty()),
        Resolved::Warming => {
            return Err(XrpcError::warming(
                "registry projection is still warming, please retry shortly",
            ));
        }
    };

    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_delete_repo(&acl, &actor, &repo_did).is_allowed() {
        return Err(XrpcError::forbidden(
            "only repository owner or a knot admin may delete it",
        ));
    }

    if force {
        if !can_admin_knot(&acl, &actor).is_allowed() {
            return Err(XrpcError::forbidden(
                "only knot admin may force a delete past the PDS record check",
            ));
        }
    } else {
        let owner = AccountDid::from(did.clone());
        match state.atproto.repo_record_present(&owner, &rkey).await {
            Ok(RecordPresence::Present) => {
                return Err(XrpcError::conflict(
                    "sh.tangled.repo record still exists on the owner's PDS. Remove it there first or force the delete.",
                ));
            }
            Ok(RecordPresence::Absent) => {}
            Err(error) => {
                tracing::warn!(
                    repo = %repo_did,
                    %error,
                    "proceeding w/ best-effort delete despite unconfirmed owner PDS record :p"
                );
            }
        }
    }

    let now = state.now();
    let now_micros = state.atproto.now();
    let knot_signer = state.secrets.signer(&state.knot_did)?;
    let layout = state.layout.clone();
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let meta_path = state.meta_path.clone();
    let target = RepoRef { owner: did, rkey };
    let deleted = repo_did.clone();
    let home = CobHome::from(&state.knot_did);
    let lfs_store = state.lfs.as_ref().map(|lfs| Arc::clone(&lfs.handle.store));
    run_blocking(move || {
        let _repo_guard = cob_locks.repo(&deleted);
        let _meta_guard = cob_locks.meta();
        let meta = Repo::open(&meta_path)?;
        let store = CobStore::new(&meta);
        crate::plc::record_deletion(&meta, &deleted, now_micros)?;
        crate::plc::drop_pending_genesis(&meta, &deleted)?;
        deregister(&store, &home, target, &deleted, &knot_signer, now)?;
        let removal = layout.remove(&deleted);
        index.refresh_registry().map_err(|error| {
            XrpcError::internal(format!(
                "repo {deleted} was deregistered but registry projection refresh failed: {error}"
            ))
        })?;
        if let Some(store) = &lfs_store
            && let Err(error) = store.remove_repo(&deleted)
        {
            tracing::warn!(
                repo = %deleted,
                %error,
                "lfs prefix removal on delete failed, orphan sweep will reclaim"
            );
        }
        removal.map_err(|error| {
            XrpcError::internal(format!(
                "repo {deleted} was deregistered but its on-disk directory couldn't be removed: {error}"
            ))
        })
    })
    .await?;

    crate::firehose::publish_account(
        &state.firehose,
        &repo_did,
        false,
        Some("deleted"),
        state.now(),
    );
    Ok(ok_empty())
}

fn deregister(
    store: &CobStore,
    home: &CobHome,
    target: RepoRef,
    expected: &RepoDid,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    match registry_object(store)? {
        None => Ok(()),
        Some(object) => deregister_repo(store, home, object, target, expected.clone(), signer, now)
            .map(|_| ())
            .map_err(XrpcError::from),
    }
}

pub(crate) async fn rename_repo<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    let RenameInput { repo, rkey, name } = decode(&body)?;

    let owner = match state.index.owner_of(&repo) {
        Resolved::Ready(Some(owner)) => owner,
        Resolved::Ready(None) => {
            return Err(XrpcError::not_found("no such repository on this knot"));
        }
        Resolved::Warming => {
            return Err(XrpcError::warming(
                "registry projection is still warming, please retry shortly",
            ));
        }
    };

    crate::authorize_push(
        &state,
        &actor,
        &repo,
        "only repository owner or a collaborator may rename it",
    )
    .await?;

    let now = state.now();
    let knot_signer = state.secrets.signer(&state.knot_did)?;
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let meta_path = state.meta_path.clone();
    let renamed = repo.clone();
    let home = CobHome::from(&state.knot_did);
    run_blocking(move || {
        {
            let _guard = cob_locks.meta();
            let meta = Repo::open(&meta_path)?;
            let store = CobStore::new(&meta);
            let object = registry_object(&store)?.ok_or_else(|| {
                XrpcError::not_found("no repositories are registered on this knot")
            })?;
            knot_cobs::rename_repo(
                &store,
                &home,
                object,
                Rename {
                    owner,
                    rkey,
                    name,
                    repo: renamed.clone(),
                },
                &knot_signer,
                now,
            )
            .map(|_| ())
            .map_err(XrpcError::from)?;
        }
        index.refresh_registry().map_err(|error| {
            XrpcError::internal(format!(
                "repo {renamed} was renamed but registry projection refresh failed: {error}"
            ))
        })
    })
    .await?;

    Ok(ok_empty())
}

#[derive(serde::Deserialize)]
pub(crate) struct PolicyInput {
    repo: RepoDid,
    #[serde(rename = "contributionPolicy")]
    policy: ContributionPolicy,
}

pub(crate) async fn set_contribution_policy<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    let PolicyInput { repo, policy } = decode(&body)?;

    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !knot_acl::can_set_contribution_policy(&acl, &actor, &repo).is_allowed() {
        return Err(XrpcError::forbidden(
            "only repository owner, or knot admin, may set who may contribute to it, please ask one of them",
        ));
    }
    let owner = match state.index.owner_of(&repo) {
        Resolved::Ready(Some(owner)) => owner,
        Resolved::Ready(None) => {
            return Err(XrpcError::not_found("no such repository on this knot"));
        }
        Resolved::Warming => {
            return Err(XrpcError::warming(
                "registry projection is still warming, please retry shortly",
            ));
        }
    };

    let now = state.now();
    let knot_signer = state.secrets.signer(&state.knot_did)?;
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let meta_path = state.meta_path.clone();
    let target = repo.clone();
    let home = CobHome::from(&state.knot_did);
    run_blocking(move || {
        {
            let _guard = cob_locks.meta();
            let meta = Repo::open(&meta_path)?;
            let store = CobStore::new(&meta);
            let object = registry_object(&store)?.ok_or_else(|| {
                XrpcError::not_found("no repositories are registered on this knot")
            })?;
            knot_cobs::set_repo_policy(
                &store,
                &home,
                object,
                knot_cobs::Policy {
                    owner,
                    repo: target.clone(),
                    policy,
                },
                &knot_signer,
                now,
            )
            .map(|_| ())
            .map_err(XrpcError::from)?;
        }
        index.refresh_registry().map_err(|error| {
            tracing::error!(
                %target,
                %error,
                "reads fail closed until the next one, after repository took its new contribution policy, and registry projection refresh failed"
            );
            XrpcError::stored_but_stale(
                "retry is no-op, policy was stored and only projection refresh failed, thank you for retrying",
            )
        })
    })
    .await?;

    Ok(ok_empty())
}
