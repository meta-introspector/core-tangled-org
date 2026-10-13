use std::sync::Arc;

use axum::response::Response;

use knot_acl::{KnotAcl, can_admin_knot};
use knot_cob::{CobHome, CobStore};
use knot_cobs::{Grant, MembersChange, MembersCob};
use knot_git::Repo;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, UnixSeconds};

use crate::cob::{Authorized, grant_list_apply};
use crate::error::XrpcError;
use crate::{XrpcState, ok_empty, run_blocking};

pub(crate) async fn member_add<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, actor).is_allowed() {
        return Err(XrpcError::forbidden("only knot admin may add members"));
    }

    offer_membership(
        state,
        Grant {
            subject,
            added_by: actor.clone(),
            created_at: state.now(),
        },
    )
    .await
    .map(|_| ())
}

pub(crate) async fn offer_membership<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    offer: Grant,
) -> Result<Response, XrpcError> {
    if state.admins.contains(&offer.subject) {
        return Ok(ok_empty());
    }

    let now = offer.created_at;
    commit_members(state, Authorized::by_decree(MembersChange::Add(offer)), now).await
}

pub(crate) async fn commit_members<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    change: Authorized<MembersChange>,
    now: UnixSeconds,
) -> Result<Response, XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let meta_path = state.meta_path.clone();
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let home = CobHome::from(&state.knot_did);
    let surfaces = Arc::clone(state);
    run_blocking(move || {
        let _guard = cob_locks.meta();
        let meta = Repo::open(&meta_path)?;
        grant_list_apply::<MembersCob>(&CobStore::new(&meta), &home, change, &signer, now)?;
        index.refresh_members()?;
        crate::grants::noted(
            crate::grants::sync_members(&surfaces, &meta),
            knot_record::grant::GrantCollection::Member,
        );
        Ok(())
    })
    .await?;

    Ok(ok_empty())
}

pub(crate) async fn member_remove<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, actor).is_allowed() {
        return Err(XrpcError::forbidden("only knot admin may remove members"));
    }

    commit_members(
        state,
        Authorized::by_decree(MembersChange::Remove(knot_cobs::Removal { subject })),
        state.now(),
    )
    .await
    .map(|_| ())
}
