use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use http::HeaderMap;
use serde::{Deserialize, Serialize};

use knot_acl::{KnotAcl, Lfs, ReadGrant, Repos, Viewer, can_admin_knot, can_delete_repo};
use knot_atproto::{PreparedRepoDid, RecordPresence};
use knot_cob::{CobHome, CobStore};
use knot_cobs::{
    Registration, RegistryChange, Rename, RepoRef, RepoRegistryCob, mark_repo_deleted,
    register_repo,
};
use knot_git::{GitError, Repo};
use knot_index::Resolved;
use knot_record::manifest::{
    ManifestMeta, ManifestRecord, ManifestSource, RepoDescription, RepoTopics,
};
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{
    AccountDid, ActorId, BranchName, CobId, ContributionPolicy, OwnerDid, RecordBody, RepoDid,
    RepoName, RepoRkey, ServiceDid, UnixSeconds, Visibility,
};

use crate::body::{Source, SourceUrl};
use crate::error::XrpcError;
use crate::forks::SourceKind;
use crate::git_credentials::{GitCredentials, has_userinfo};
use crate::reservations::ReserveDecision;
use crate::{XrpcState, decode, ok_empty, run_blocking};

pub(crate) const CREATE_ROUTE: &str = "/xrpc/org.tangled.repo.createRepo";
pub(crate) const DELETE_ROUTE: &str = "/xrpc/org.tangled.repo.deleteRepo";
pub(crate) const RESERVE_ROUTE: &str = "/xrpc/org.tangled.repo.reserveKey";
pub(crate) const PRIVATE_CREDENTIALS_REQUIRED: &str =
    "a source url with credentials requires private: true";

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
    #[serde(default, deserialize_with = "decode_source")]
    source: Option<ManifestSource>,
    #[serde(default, rename = "retryImport")]
    retry_import: bool,
    #[serde(default)]
    private: bool,
}

fn decode_source<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ManifestSource>, D::Error> {
    Option::deserialize(deserializer).map_err(|_| {
        serde::de::Error::custom("source must be a Tangled repository or external URL")
    })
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
struct ReserveInput {
    #[serde(rename = "repo")]
    repo_did: RepoDid,
}

#[derive(Serialize)]
struct ReserveOutput {
    #[serde(rename = "repo")]
    repo_did: RepoDid,
    key: ActorId,
}

pub(crate) async fn reserve_key<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state
        .authenticate_write(&headers, &method)
        .await?
        .into_did();
    crate::authorize_create(
        &state,
        &actor,
        "only knot admin or member may reserve a repository key",
    )
    .await?;
    let ReserveInput { repo_did } = decode(&body)?;
    if repo_did == state.knot_repo {
        return Err(XrpcError::invalid_request(
            "repo mustn't be knot's own identity",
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

    let reserving = Arc::clone(&state);
    let did = repo_did.clone();
    let decision = crate::plc::with_meta(&state, move |meta| {
        refuse_deleted(&reserving, meta, &did)?;
        let now = reserving.now();
        reserving.reservations.prune(now);
        Ok(reserving.reservations.try_reserve(&did, &actor, now))
    })
    .await?;

    match decision {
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
    let (actor, viewer) =
        crate::actor_and_viewer(state.authenticate_write(&headers, &method).await?);
    crate::authorize_create(
        &state,
        &actor,
        "only knot admin or member may create repositories",
    )
    .await?;

    let input: CreateInput = decode(&body)?;
    if let Some(did) = &input.did {
        let creating = Arc::clone(&state);
        let did = did.clone();
        crate::plc::with_meta(&state, move |meta| refuse_deleted(&creating, meta, &did)).await?;
    }
    let head = input.default_branch;
    let visibility = if input.private {
        Visibility::Private
    } else {
        Visibility::Public
    };
    let rkey = RepoRkey::from_repo_name(&input.name)
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    let (source, manifest_source) = match input.source {
        Some(manifest_source) => {
            let credentialed = matches!(&manifest_source, ManifestSource::External { uri }
                if has_userinfo(uri));
            if credentialed && visibility != Visibility::Private {
                return Err(XrpcError::invalid_request(PRIVATE_CREDENTIALS_REQUIRED));
            }
            let source = source_of(&state, &manifest_source).await?;
            (Some(source), (!credentialed).then_some(manifest_source))
        }
        None => (None, None),
    };
    if input.retry_import
        && source
            .as_ref()
            .is_none_or(|source| source.kind != SourceKind::Authenticated)
    {
        return Err(XrpcError::invalid_request(
            "retrying a private import needs a source url with fresh credentials",
        ));
    }
    let mut meta = ManifestMeta {
        contribution_policy: None,
        spindle: input.spindle,
        description: input.description,
        website: input.website,
        topics: input.topics,
        source: manifest_source,
        visibility: input.private.then_some(Visibility::Private),
    };

    let owner = OwnerDid::from(actor.clone());
    match state.index.resolve_repo(&owner, &rkey) {
        Resolved::Ready(Some(existing)) => match state.index.rkey_of(&existing) {
            Resolved::Ready(Some(canonical)) if canonical == rkey => {
                if let Some(source) = &source
                    && crate::imports::replay_import(
                        &state,
                        &crate::reads::require_hosted(&state, existing.clone(), &viewer)?,
                        source,
                        visibility,
                    )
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

    if input.retry_import {
        return Err(crate::reads::repo_not_found());
    }

    let fork = match &source {
        Some(source) => Some((
            crate::forks::ForkSource::resolve(&state, source, &viewer, visibility).await?,
            source.kind,
        )),
        None => None,
    };

    if fork
        .as_ref()
        .is_some_and(|(source, _)| source.private_source().is_some())
    {
        meta.source = None;
    }

    let (repo_did, provisioning) = provision_repo_did(&state, &actor, &rkey, input.did).await?;
    let now = state.now();
    let genesis = match provisioning {
        Provisioned::Minted(prepared) => Some(crate::plc::PendingGenesis {
            did: repo_did.clone(),
            operation: prepared.operation().clone(),
        }),
        Provisioned::Reserved => None,
    };
    let (repo_did, key) = seed_repo(
        &state,
        actor,
        &viewer,
        owner,
        input.name,
        meta,
        rkey,
        repo_did,
        Seeding::Native { genesis },
        visibility,
        fork,
        head,
        now,
    )
    .await?;

    Ok((
        http::StatusCode::OK,
        Json(CreateOutput { did: repo_did, key }),
    )
        .into_response())
}

pub(crate) enum Seeding {
    Native {
        genesis: Option<crate::plc::PendingGenesis>,
    },
    // ponytail: unbuilt until foster seeding moves to knot-cob2 (step 10)
    #[allow(dead_code)]
    Fostered {
        manifest: RecordBody,
        object_format: Option<knot_types::ObjectFormat>,
    },
}
#[allow(clippy::too_many_arguments)]
pub(crate) async fn seed_repo<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: AccountDid,
    viewer: &Viewer,
    owner: OwnerDid,
    name: RepoName,
    mut meta: ManifestMeta,
    rkey: RepoRkey,
    repo_did: RepoDid,
    seeding: Seeding,
    visibility: Visibility,
    fork: Option<(crate::forks::ForkSource, crate::forks::SourceKind)>,
    head: Option<BranchName>,
    now: UnixSeconds,
) -> Result<(RepoDid, ActorId), XrpcError> {
    let knot_signer = state.secrets.signer(&state.knot_did)?;
    let key = ActorId::from_secp256k1(knot_signer.public_key().as_bytes());

    let policy = *meta.contribution_policy.get_or_insert(match visibility {
        Visibility::Private => ContributionPolicy::Collaborators,
        Visibility::Public => state.contribution_policy,
    });
    let spindle = meta.spindle.clone();
    let manifest = match &seeding {
        Seeding::Fostered { manifest, .. } => manifest.clone(),
        _ => ManifestRecord::new(owner.clone(), name.clone(), meta, now, actor.clone())?.body()?,
    };
    let mut registration = Registration::new(
        owner,
        rkey,
        name,
        repo_did.clone(),
        now,
        policy,
        visibility,
        spindle,
    );
    registration.fostered = matches!(seeding, Seeding::Fostered { .. });
    let lists_indexers = visibility == Visibility::Private && !registration.fostered;

    let lfs_store = state.lfs.store().clone();
    let object_format = match (&seeding, &fork) {
        (_, Some((fork, _))) => Some(fork.refs.object_format),
        (Seeding::Fostered { object_format, .. }, None) => *object_format,
        _ => None,
    };
    let repos = state.repos.clone();
    let placed = repo_did.clone();
    let lfs = lfs_store.clone();
    let created = run_blocking(move || {
        let (created, repo) = repos
            .create(placed.clone(), object_format)
            .map_err(|error| match error {
                GitError::AlreadyExists(_) => XrpcError::conflict(
                    "that repo DID already has a directory on this knot: a hosted repo or crash leftovers",
                ),
                GitError::ReservedDid(_) => {
                    XrpcError::invalid_request("Repo DID mustn't be knot's own DID")
                }
                other => XrpcError::internal(other.to_string()),
            })?;
        let outcome = stage_repo(&repo, head.as_ref());
        if outcome.is_err() {
            rollback_local(&repos, &lfs, &placed);
        }
        outcome.map(|()| created)
    })
    .await?;

    if let Some((fork, kind)) = &fork
        && let Err(error) = crate::imports::stage(state, &created, fork, *kind, None)
    {
        let repos = state.repos.clone();
        let placed = repo_did.clone();
        let lfs = lfs_store.clone();
        let _ = run_blocking(move || {
            rollback_local(&repos, &lfs, &placed);
            Ok(())
        })
        .await;
        return Err(error);
    }

    let native = matches!(seeding, Seeding::Native { .. });
    let reserved = matches!(seeding, Seeding::Native { genesis: None });
    let genesis_op = match &seeding {
        Seeding::Native {
            genesis: Some(entry),
        } => Some(entry.operation.clone()),
        _ => None,
    };
    let repos = state.repos.clone();
    let cob_locks = Arc::clone(&state.cob_locks);
    let knot = state.knot_did.clone();
    let placed = repo_did.clone();
    let lfs = lfs_store.clone();
    let home = CobHome::from(&state.knot_did);
    run_blocking(move || {
        let _guard = cob_locks.meta();
        let was_queued = matches!(seeding, Seeding::Native { genesis: Some(_) });
        let outcome = repos
            .open_meta(&knot)
            .map_err(XrpcError::from)
            .and_then(|meta| {
                let queued = match seeding {
                    Seeding::Native {
                        genesis: Some(entry),
                    } => crate::plc::enqueue_pending_genesis(&meta, entry),
                    _ => Ok(()),
                };
                let registered =
                    queued.and_then(|()| register(&meta, &home, registration, &knot_signer, now));
                if registered.is_err()
                    && was_queued
                    && let Err(cleanup) = crate::plc::drop_pending_genesis(&meta, &placed)
                {
                    tracing::warn!(
                        repo = %placed,
                        %cleanup,
                        "DoA genesis rows remain queued along with the rolled back git repo"
                    );
                }
                registered
            });
        if outcome.is_err() {
            rollback_local(&repos, &lfs, &placed);
        }
        if let Err(error) = &outcome
            && !reserved
        {
            tracing::error!(
                repo = %placed,
                %error,
                "Git repo registration failed; the newly minted repo was rolled back"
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
        let repos = state.repos.clone();
        let cob_locks = Arc::clone(&state.cob_locks);
        let feed = crate::firehose::feed_for(&state.firehose, &state.notify, visibility);
        let born = Arc::clone(&feed);
        let did = repo_did.clone();
        let initialized = created.clone();
        let chunk = run_blocking(move || -> Result<knot_record::chain::CommitChunk, XrpcError> {
            let birth = native.then(|| born.reserve_birth());
            let _guard = cob_locks.repo(initialized.repo());
            let git = repos.open(&initialized)?;
            let mut emit = born.emit(&did, now);
            let tail = futures::executor::block_on(knot_record::chain::initialize(
                &git,
                &did,
                &knot_signer,
                &mut *emit,
                now,
            ))?;
            let tail = match knot_record::git_refs::desired_record(&git) {
                Ok(record) => match futures::executor::block_on(knot_record::chain::sync(
                    &git,
                    &did,
                    std::slice::from_ref(&knot_record::git_refs::git_refs_collection()),
                    &knot_record::chain::in_tree(record),
                    &knot_signer,
                    &mut *emit,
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
            if let Some(birth) = birth {
                birth.announce(&did, now);
            }
            Ok(tail)
        })
        .await?;
        feed.publish_sync(&repo_did, &chunk.rev, &chunk.commit, now);
        crate::social::open_manifest(state, actor.clone(), viewer, repo_did.clone(), manifest, now)
            .await?;
        if lists_indexers {
            crate::social::open_indexer_lists(state, actor, viewer, repo_did.clone(), now).await?;
        }
        Ok(())
    }
    .await;
    if let Some((fork, _)) = fork {
        state
            .imports
            .wake(created, fork.upstream.into_credentials());
    }
    outcome?;

    Ok((repo_did, key))
}

pub(crate) async fn source_of<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    source: &ManifestSource,
) -> Result<Source, XrpcError> {
    let (mut url, kind) = match source {
        ManifestSource::Tangled { did } => {
            // TODO: short-circuit to knot_service_url when the source DID is hosted on this knot
            let identity = state
                .atproto
                .resolve_identity(&AccountDid::from(did.clone()))
                .await?;
            let mut url = identity
                .pds()
                .map_err(knot_atproto::AtprotoError::from)?
                .url()
                .clone();
            url.path_segments_mut()
                .map_err(|()| XrpcError::invalid_request("source repo's knot url can't be a base"))?
                .pop_if_empty()
                .push(did.as_str());
            (url, SourceKind::Fork)
        }
        ManifestSource::External { uri } => (uri.clone(), SourceKind::Import),
    };
    let (kind, credentials) = if kind == SourceKind::Import && has_userinfo(&url) {
        let auth = GitCredentials::take(&mut url).map_err(XrpcError::invalid_request)?;
        (SourceKind::Authenticated, Some(auth))
    } else {
        (kind, None)
    };
    SourceUrl::from_url(url)
        .map(|url| Source {
            url,
            kind,
            credentials,
        })
        .map_err(XrpcError::invalid_request)
}

#[cfg(test)]
thread_local! {
    pub(crate) static BEFORE_ATTACH: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
    pub(crate) static BEFORE_LFS_COPY: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
}

// checked before the import attaches, and again before each lfs object is copied
pub(crate) type StillAllowed = Arc<dyn Fn() -> Result<(), XrpcError> + Send + Sync>;

pub(crate) async fn populate<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    grant: &ReadGrant,
    fork: &crate::forks::ForkSource,
    kind: crate::forks::SourceKind,
    still_allowed: StillAllowed,
) -> Result<Vec<knot_lfs::LfsOid>, XrpcError> {
    let repo_did = grant.repo();
    let tips = fork.refs.tips();
    let pack = match tips.is_empty() {
        true => None,
        false => {
            let scratch = state.repos.scratch_dir().to_path_buf();
            std::fs::create_dir_all(&scratch)
                .map_err(|error| XrpcError::internal(error.to_string()))?;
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
                knot_pack::MaxWireBytes::new(state.byte_limits.import_pack.get() as usize),
                pack.path(),
            )
            .await?;
            Some(pack)
        }
    };
    #[cfg(test)]
    BEFORE_ATTACH.with(|hook| hook.borrow_mut().take().map(|hook| hook()));
    let repos = state.repos.clone();
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let placed = grant.clone();
    let origin = fork.origin.clone();
    let refs = fork.refs.clone();
    let staged_tips = tips.clone();
    let attaching = Arc::clone(&still_allowed);
    let owner = run_blocking(move || {
        let _guard = cob_locks.repo(placed.repo());
        let Resolved::Ready(Some(owner)) = index.owner_of(placed.repo()) else {
            return Err(XrpcError::conflict("repository was deleted during import"));
        };
        attaching()?;
        let repo = repos.open(&placed)?;
        if let Some(pack) = &pack {
            crate::forks::ingest_pack(&repo, pack.path(), &staged_tips, &[])?;
        }
        crate::forks::apply_source_refs(&repo, &refs, &origin, kind)?;
        Ok(AccountDid::from(owner))
    })
    .await?;
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    let pushing = knot_acl::push_grant(&acl, &state.index, grant, &owner)
        .ok_or_else(|| XrpcError::forbidden("the repository owner can't push to it"))?;
    #[cfg(test)]
    BEFORE_LFS_COPY.with(|hook| hook.borrow_mut().take().map(|hook| hook()));
    let copying = Arc::clone(&still_allowed);
    let missing = crate::lfs::mirror_fork_objects(
        Arc::clone(state),
        fork.upstream.clone(),
        pushing,
        Arc::new(move || copying().map_err(|_| knot_lfs::LfsError::Revoked)),
        knot_pack::WantOids::new(tips),
        knot_pack::HaveOids::default(),
    )
    .await?;
    // a refused copy comes back as missing objects, and this check is what fails the job
    still_allowed()?;
    if !crate::imports::hosted(state, repo_did) {
        let _ = state.lfs.store().remove(repo_did);
        return Err(XrpcError::conflict("repository was deleted during import"));
    }
    Ok(missing)
}

fn rollback_local(repos: &Repos, lfs: &Lfs, repo_did: &RepoDid) {
    if let Err(error) = lfs.remove(repo_did) {
        tracing::error!(repo = %repo_did, %error, "couldn't roll back lfs prefix");
    }
    if let Err(error) = repos.remove(repo_did) {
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
                    "reserve this did for your own account via org.tangled.repo.reserveKey before creating it",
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
            let owner = OwnerDid::from(actor.clone());
            let nonce = knot_atproto::MintNonce::mint(&*state.entropy, &owner, rkey);
            let prepared =
                knot_atproto::prepare_repo_did(&knot_signer, &state.knot_service_url, &nonce)
                    .map_err(XrpcError::from)?;
            Ok((prepared.did.clone(), Provisioned::Minted(prepared)))
        }
    }
}

fn stage_repo(repo: &Repo, head: Option<&BranchName>) -> Result<(), XrpcError> {
    if let Some(branch) = head {
        repo.set_head(branch)?;
    }
    Ok(())
}

pub(crate) fn registry_object(store: &CobStore) -> Result<Option<CobId>, XrpcError> {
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

fn refuse_deleted(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    meta: &Repo,
    did: &RepoDid,
) -> Result<(), XrpcError> {
    match state.index.was_deleted(did) {
        Resolved::Ready(true) => Err(knot_cobs::RegistryError::RepoDeleted.into()),
        Resolved::Ready(false) => refuse_legacy_deletion(meta, did),
        Resolved::Warming => Err(crate::reads::warming()),
    }
}

// deletes from before the registry tracked them only live in the repo's deleted list
fn refuse_legacy_deletion(meta: &Repo, did: &RepoDid) -> Result<(), XrpcError> {
    if crate::plc::deleted_dids(meta)?.contains(did) {
        return Err(knot_cobs::RegistryError::RepoDeleted.into());
    }
    Ok(())
}

fn register(
    meta: &Repo,
    home: &CobHome,
    registration: Registration,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    refuse_legacy_deletion(meta, &registration.repo)?;
    let store = CobStore::new(meta);
    match registry_object(&store)? {
        None => store
            .create(home, &RegistryChange::Register(registration), signer, now)
            .map(|_| ())
            .map_err(XrpcError::from),
        Some(object) => register_repo(&store, home, object, registration, signer, now)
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
    let (actor, viewer) =
        crate::actor_and_viewer(state.authenticate_write(&headers, &method).await?);
    let DeleteInput {
        repo: requested,
        force,
    } = decode(&body)?;

    let grant = match knot_acl::read_grant(&state.index, requested, &viewer) {
        Resolved::Ready(Some(grant)) => grant,
        Resolved::Ready(None) => return Ok(ok_empty()),
        Resolved::Warming => return Err(crate::reads::warming()),
    };
    let repo_did = grant.into_repo();
    let feed = crate::firehose::feed_of(&state, &repo_did);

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
    } else if knot_acl::publicly_readable(&state.index, &repo_did) {
        let owner = AccountDid::from(did.clone());
        match state.atproto.repo_record_present(&owner, &rkey).await {
            Ok(RecordPresence::Present) => {
                return Err(XrpcError::conflict(
                    "org.tangled.repo.declaration record still exists on the owner's PDS. Remove it there first or force the delete.",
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
    let repos = state.repos.clone();
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let knot = state.knot_did.clone();
    let target = RepoRef { owner: did, rkey };
    let deleted = repo_did.clone();
    let home = CobHome::from(&state.knot_did);
    let blobs = Arc::clone(&state.blobs);
    let lfs_store = state.lfs.store().clone();
    let tombstone = Arc::clone(&feed);
    let deleting = Arc::clone(&state);
    let leased = run_blocking(move || {
        let _repo_guard = cob_locks.repo(&deleted);
        let _meta_guard = cob_locks.meta();
        let lease_now = deleting.now();
        let leased = index
            .indexers_of(&deleted)
            .ready_or_default()
            .iter()
            .filter_map(|indexer| {
                let expiry = index.lease_expiry(&deleted, indexer.did(), lease_now)?;
                Some((indexer.did().clone(), expiry))
            })
            .collect();
        let meta = repos.open_meta(&knot)?;
        let store = CobStore::new(&meta);
        tombstone.record_deletion(&meta, &deleted, now_micros)?;
        crate::plc::drop_pending_genesis(&meta, &deleted)?;
        mark_deleted(&store, &home, target, &deleted, &knot_signer, now)?;
        let removal = repos.remove(&deleted);
        index.refresh_registry().map_err(|error| {
            XrpcError::internal(format!(
                "repo {deleted} was deregistered but registry projection refresh failed: {error}"
            ))
        })?;
        if let Err(error) = lfs_store.remove(&deleted) {
            tracing::warn!(
                repo = %deleted,
                %error,
                "lfs prefix removal on delete failed, orphan sweep will reclaim"
            );
        }
        blobs.evict(&deleted);
        removal.map_err(|error| {
            XrpcError::internal(format!(
                "repo {deleted} was deregistered but its on-disk directory couldn't be removed: {error}"
            ))
        })?;
        Ok(leased)
    })
    .await?;

    feed.publish_deleted(&repo_did, leased, state.now());
    Ok(ok_empty())
}

fn mark_deleted(
    store: &CobStore,
    home: &CobHome,
    target: RepoRef,
    expected: &RepoDid,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    match registry_object(store)? {
        None => Ok(()),
        Some(object) => {
            mark_repo_deleted(store, home, object, target, expected.clone(), signer, now)
                .map(|_| ())
                .map_err(XrpcError::from)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn rename_in_registry(
    meta: &Repo,
    home: &CobHome,
    owner: OwnerDid,
    repo: &RepoDid,
    rkey: RepoRkey,
    name: RepoName,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    let store = CobStore::new(meta);
    let object = registry_object(&store)?
        .ok_or_else(|| XrpcError::not_found("no repositories are registered on this knot"))?;
    knot_cobs::rename_repo(
        &store,
        home,
        object,
        Rename {
            owner,
            rkey,
            name,
            repo: repo.clone(),
        },
        signer,
        now,
    )
    .map(|_| ())
    .map_err(XrpcError::from)
}

pub(crate) fn set_spindle_in_registry(
    meta: &Repo,
    home: &CobHome,
    change: knot_cobs::Spindle,
    signer: &dyn Signer,
    now: UnixSeconds,
    writer: Option<&mut knot_cob::CheckpointedWriter<RepoRegistryCob>>,
) -> Result<(), XrpcError> {
    let store = CobStore::new(meta);
    let object = registry_object(&store)?
        .ok_or_else(|| XrpcError::not_found("no repositories are registered on this knot"))?;
    knot_cobs::set_repo_spindle(&store, home, object, change, signer, now, writer)
        .map(|_| ())
        .map_err(XrpcError::from)
}

pub(crate) fn publish_in_registry(
    meta: &Repo,
    home: &CobHome,
    owner: OwnerDid,
    repo: &RepoDid,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    let store = CobStore::new(meta);
    let object = registry_object(&store)?
        .ok_or_else(|| XrpcError::not_found("no repositories are registered on this knot"))?;
    knot_cobs::publish_repo(
        &store,
        home,
        object,
        knot_cobs::Publish {
            owner,
            repo: repo.clone(),
        },
        signer,
        now,
    )
    .map(|_| ())
    .map_err(XrpcError::from)
}

pub(crate) fn set_policy_in_registry(
    meta: &Repo,
    home: &CobHome,
    change: knot_cobs::Policy,
    signer: &dyn Signer,
    now: UnixSeconds,
    writer: Option<&mut knot_cob::CheckpointedWriter<RepoRegistryCob>>,
) -> Result<(), XrpcError> {
    let store = CobStore::new(meta);
    let object = registry_object(&store)?
        .ok_or_else(|| XrpcError::not_found("no repositories are registered on this knot"))?;
    knot_cobs::set_repo_policy(&store, home, object, change, signer, now, writer)
        .map(|_| ())
        .map_err(XrpcError::from)
}
