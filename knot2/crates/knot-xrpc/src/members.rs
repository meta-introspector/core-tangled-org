use std::sync::Arc;

use axum::response::Response;

use knot_acl::{KnotAcl, can_admin_knot};
use knot_cob::{Checkpoint, CobHome, CobStore, Evaluate, KnotAuthored};
use knot_cobs::{Grant, GrantChange, GrantList, MembersChange, MembersCob};
use knot_git::Repo;
use knot_index::{Index, IndexError};
use knot_record::grant::GrantCollection;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, UnixSeconds};

use crate::cob::{Authorized, grant_list_apply};
use crate::error::XrpcError;
use crate::grants::SyncError;
use crate::{XrpcState, ok_empty, run_blocking};

pub(crate) fn require_admin<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    denied: &'static str,
) -> Result<(), XrpcError> {
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    match can_admin_knot(&acl, actor).is_allowed() {
        true => Ok(()),
        false => Err(XrpcError::forbidden(denied)),
    }
}

pub(crate) async fn member_add<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    require_admin(state, actor, "only knot admin may add members")?;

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
    commit_grant_list::<H, C, MembersCob>(
        state,
        change,
        Index::refresh_members,
        crate::grants::sync_members,
        GrantCollection::Member,
        now,
    )
    .await
}

type SyncFn<H, C> = fn(&Arc<XrpcState<H, C>>, &Repo) -> Result<usize, SyncError>;

pub(crate) async fn commit_grant_list<H: HttpTransport, C: Clock, E>(
    state: &Arc<XrpcState<H, C>>,
    change: Authorized<E::Change>,
    refresh: fn(&Index) -> Result<(), IndexError>,
    sync: SyncFn<H, C>,
    collection: GrantCollection,
    now: UnixSeconds,
) -> Result<Response, XrpcError>
where
    E: Checkpoint + Evaluate<State = GrantList>,
    E::Change: KnotAuthored + Clone + GrantChange + Send + 'static,
{
    let signer = state.secrets.signer(&state.knot_did)?;
    let (repos, knot) = (state.repos.clone(), state.knot_did.clone());
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let home = CobHome::from(&state.knot_did);
    let surfaces = Arc::clone(state);
    run_blocking(move || {
        let _guard = cob_locks.meta();
        let meta = repos.open_meta(&knot)?;
        grant_list_apply::<E>(&CobStore::new(&meta), &home, change, &signer, now)?;
        refresh(&index)?;
        crate::grants::noted(sync(&surfaces, &meta), collection);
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
    require_admin(state, actor, "only knot admin may remove members")?;

    commit_members(
        state,
        Authorized::by_decree(MembersChange::Remove(knot_cobs::Removal { subject })),
        state.now(),
    )
    .await
    .map(|_| ())
}
