use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use http::HeaderMap;
use serde::Deserialize;

use knot_acl::{KnotAcl, can_manage_collaborators};
use knot_cob::{CobHome, CobStore};
use knot_cobs::{Announcement, CollaboratorsChange, CollaboratorsCob, Grant, Invite, Removal};
use knot_events::RepoCollaboratorUpdate;
use knot_index::Resolved;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, RepoDid, UnixSeconds};

use crate::cob::{Authorized, roster_apply};
use crate::consent::{AcceptanceInput, AcceptanceRef, Acceptances, Consent, consent_gate};
use crate::error::XrpcError;
use crate::{XrpcState, decode, ok_empty, run_blocking};

pub(crate) const ADD_ROUTE: &str = "/xrpc/sh.tangled.repo.addCollaborator";
pub(crate) const REMOVE_ROUTE: &str = "/xrpc/sh.tangled.repo.removeCollaborator";
pub(crate) const ACCEPT_ROUTE: &str = "/xrpc/sh.tangled.repo.acceptCollaboration";

#[derive(Deserialize)]
struct CollaboratorInput {
    repo: RepoDid,
    subject: AccountDid,
}

fn registered_owner<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
) -> Result<knot_types::OwnerDid, XrpcError> {
    match state.index.owner_of(repo) {
        Resolved::Ready(Some(owner)) => Ok(owner),
        Resolved::Ready(None) => Err(XrpcError::not_found(
            "repository isn't registered on this knot",
        )),
        Resolved::Warming => Err(crate::reads::warming()),
    }
}

fn require_owner<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    actor: &AccountDid,
    repo: &RepoDid,
) -> Result<knot_types::OwnerDid, XrpcError> {
    let owner = registered_owner(state, repo)?;
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if can_manage_collaborators(&acl, actor, repo).is_allowed() {
        Ok(owner)
    } else {
        Err(XrpcError::forbidden(
            "only repository owner may manage collaborators",
        ))
    }
}

pub(crate) async fn add_collaborator<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate(&headers, &method).await?;
    let CollaboratorInput { repo, subject } = decode(&body)?;
    let owner = require_owner(&state, &actor, &repo)?;
    let now = state.now();
    commit_collaborators(
        &state,
        repo,
        owner,
        Authorized::by_operator(CollaboratorsChange::Invite(Invite(Grant {
            subject,
            added_by: actor,
            created_at: now,
        })))?,
        now,
    )
    .await
}

async fn commit_collaborators<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: RepoDid,
    owner: knot_types::OwnerDid,
    change: Authorized<CollaboratorsChange>,
    now: UnixSeconds,
) -> Result<Response, XrpcError> {
    let subject = change.subject().clone();
    let event_repo = repo.clone();
    let signer = state.secrets.signer(&state.knot_did)?;
    let layout = state.layout.clone();
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let events = Arc::clone(&state.events);
    run_blocking(move || {
        let _guard = cob_locks.repo(&repo);
        owner_unmoved(&index, &repo, &owner)?;
        if owner.is(&subject) {
            return Ok(());
        }
        let git = layout.open(&repo)?;
        let announced = roster_apply::<CollaboratorsCob>(
            &CobStore::new(&git),
            &CobHome::from(&repo),
            change,
            &signer,
            now,
        )?;
        if let Some(update) = announced.map(|announcement| match announcement {
            Announcement::Effective => RepoCollaboratorUpdate::added(subject, event_repo),
            Announcement::Cleared => RepoCollaboratorUpdate::removed(subject, event_repo),
        }) {
            events.publish(&update);
        }
        index.refresh_collaborators(&repo)?;
        Ok(())
    })
    .await?;

    Ok(ok_empty())
}

fn owner_unmoved(
    index: &knot_index::Index,
    repo: &RepoDid,
    owner: &knot_types::OwnerDid,
) -> Result<(), XrpcError> {
    match index.owner_of(repo) {
        Resolved::Ready(Some(current)) if current == *owner => Ok(()),
        _ => Err(XrpcError::conflict(
            "repository is no longer registered to owner who authorized this request",
        )),
    }
}

pub(crate) async fn remove_collaborator<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate(&headers, &method).await?;
    let CollaboratorInput { repo, subject } = decode(&body)?;
    let owner = require_owner(&state, &actor, &repo)?;

    commit_collaborators(
        &state,
        repo,
        owner,
        Authorized::by_operator(CollaboratorsChange::Remove(Removal { subject }))?,
        state.now(),
    )
    .await
}

pub(crate) async fn accept_collaboration<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let AcceptanceInput { acceptance: uri } = decode(&body)?;
    let reference = AcceptanceRef::parse(&uri, Acceptances::OfCollaboration)?;
    let repo = RepoDid::from(reference.subject());

    let actor = state
        .authenticate_for_repo(&headers, &method, &repo)
        .await?;
    let acceptance = reference.written_by(&actor)?;
    let owner = registered_owner(&state, &repo)?;

    crate::fold_collaborators(&state, &repo).await?;
    let standing = state.index.collaborator_standing(&repo, &actor);
    if matches!(
        consent_gate(
            standing,
            "no collaboration offer for you on this repository"
        )?,
        Consent::Recorded
    ) {
        return Ok(ok_empty());
    }
    acceptance.require_published(&state).await?;

    let verified_at = state.now();
    commit_collaborators(
        &state,
        repo,
        owner,
        Authorized::accepted_by(CollaboratorsChange::Accept, &actor, verified_at),
        verified_at,
    )
    .await
}
