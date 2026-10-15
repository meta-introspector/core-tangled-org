use std::sync::Arc;

use axum::response::Response;

use knot_acl::{KnotAcl, ReadGrant, Viewer, can_manage_collaborators};
use knot_cob::{CobHome, CobStore};
use knot_cobs::{CollaboratorsChange, CollaboratorsCob, Grant, Removal};
use knot_index::Resolved;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, RepoDid, UnixSeconds};

use crate::cob::{Authorized, grant_list_apply};
use crate::error::XrpcError;
use crate::{XrpcState, ok_empty, run_blocking};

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
    viewer: &Viewer,
    repo: &RepoDid,
) -> Result<(knot_types::OwnerDid, ReadGrant), XrpcError> {
    let owner = registered_owner(state, repo)?;
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if can_manage_collaborators(&acl, actor, repo).is_allowed() {
        Ok((
            owner,
            crate::reads::require_hosted(state, repo.clone(), viewer)?,
        ))
    } else {
        Err(XrpcError::forbidden(
            "only repository owner may manage collaborators",
        ))
    }
}

pub(crate) async fn collaborator_add<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    viewer: &Viewer,
    repo: &RepoDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    let (owner, grant) = require_owner(state, actor, viewer, repo)?;
    let now = state.now();
    commit_collaborators(
        state,
        grant,
        owner,
        Authorized::by_decree(CollaboratorsChange::Add(Grant {
            subject,
            added_by: actor.clone(),
            created_at: now,
        })),
        now,
    )
    .await
    .map(|_| ())
}

async fn commit_collaborators<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    grant: ReadGrant,
    owner: knot_types::OwnerDid,
    change: Authorized<CollaboratorsChange>,
    now: UnixSeconds,
) -> Result<Response, XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let repos = state.repos.clone();
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let surfaces = Arc::clone(state);
    run_blocking(move || {
        let repo = grant.repo();
        let _guard = cob_locks.repo(repo);
        owner_unmoved(&index, repo, &owner)?;
        if owner.is(change.subject()) {
            return Ok(());
        }
        let git = repos.open(&grant)?;
        grant_list_apply::<CollaboratorsCob>(
            &CobStore::new(&git),
            &CobHome::from(repo),
            change,
            &signer,
            now,
        )?;
        index.refresh_collaborators(repo)?;
        crate::grants::noted(
            crate::grants::sync_collaborators(&surfaces, &git, repo),
            knot_record::grant::GrantCollection::Collaborator,
        );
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

pub(crate) async fn collaborator_remove<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    viewer: &Viewer,
    repo: &RepoDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    let (owner, grant) = require_owner(state, actor, viewer, repo)?;

    commit_collaborators(
        state,
        grant,
        owner,
        Authorized::by_decree(CollaboratorsChange::Remove(Removal { subject })),
        state.now(),
    )
    .await
    .map(|_| ())
}
