use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use http::HeaderMap;
use serde::Deserialize;

use knot_acl::{KnotAcl, can_admin_knot};
use knot_cob::{CobHome, CobStore};
use knot_cobs::{Grant, Invite, MembersChange, MembersCob, Removal};
use knot_git::Repo;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, RepoDid, UnixSeconds};

use crate::cob::{Authorized, roll_apply};
use crate::consent::{AcceptanceInput, AcceptanceRef, Acceptances, Consent, consent_check};
use crate::error::XrpcError;
use crate::{XrpcState, decode, ok_empty, run_blocking};

pub(crate) const ADD_ROUTE: &str = "/xrpc/sh.tangled.knot.addMember";
pub(crate) const REMOVE_ROUTE: &str = "/xrpc/sh.tangled.knot.removeMember";
pub(crate) const ACCEPT_ROUTE: &str = "/xrpc/sh.tangled.knot.acceptMembership";

#[derive(Deserialize)]
pub(crate) struct SubjectInput {
    pub(crate) subject: AccountDid,
}

pub(crate) async fn add_member<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, &actor).is_allowed() {
        return Err(XrpcError::forbidden("only knot admin may add members"));
    }

    let SubjectInput { subject } = decode(&body)?;
    offer_membership(
        &state,
        Grant {
            subject,
            added_by: actor,
            created_at: state.now(),
        },
    )
    .await
}

pub(crate) async fn offer_membership<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    offer: Grant,
) -> Result<Response, XrpcError> {
    if state.admins.contains(&offer.subject) {
        return Ok(ok_empty());
    }

    let now = offer.created_at;
    commit_members(
        state,
        Authorized::by_operator(MembersChange::Invite(Invite(offer)))?,
        now,
    )
    .await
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
    let firehose_state = Arc::clone(state);
    let knot_did =
        RepoDid::new(state.knot_did.as_str()).expect("Knot's did heads the members chain");
    let home = CobHome::from(&state.knot_did);
    run_blocking(move || {
        let _guard = cob_locks.meta();
        let meta = Repo::open(&meta_path)?;
        let store = CobStore::new(&meta);
        roll_apply::<MembersCob>(
            &store,
            &home,
            Some(crate::materialize::InviteCollection::Member),
            change,
            &signer,
            now,
        )?;
        crate::materialize::sync_and_publish::<MembersCob, H, C>(
            &firehose_state,
            &meta,
            &knot_did,
            crate::materialize::InviteCollection::Member,
            &signer,
            now,
        );
        index.refresh_members()?;
        Ok(())
    })
    .await?;

    Ok(ok_empty())
}

pub(crate) async fn remove_member<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, &actor).is_allowed() {
        return Err(XrpcError::forbidden("only knot admin may remove members"));
    }

    let SubjectInput { subject } = decode(&body)?;
    commit_members(
        &state,
        Authorized::by_operator(MembersChange::Remove(Removal { subject }))?,
        state.now(),
    )
    .await
}

pub(crate) async fn accept_membership<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    let AcceptanceInput { acceptance: uri } = decode(&body)?;
    let acceptance = AcceptanceRef::parse(&uri, Acceptances::OfMembership)?.written_by(&actor)?;
    acceptance.names_knot(&state.knot_did)?;

    let state_of_actor = crate::folded_member_state(&state, &actor).await?;
    if matches!(
        consent_check(
            state_of_actor,
            "this account has no membership offer on this knot"
        )?,
        Consent::Recorded
    ) {
        return Ok(ok_empty());
    }
    acceptance.require_published(&state).await?;

    let verified_at = state.now();
    commit_members(
        &state,
        Authorized::accepted_by(MembersChange::Accept, &actor, verified_at),
        verified_at,
    )
    .await
}
