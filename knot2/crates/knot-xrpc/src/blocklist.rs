use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use http::HeaderMap;
use serde::Deserialize;

use knot_acl::{KnotAcl, can_admin_knot};
use knot_cob::{CobHome, CobStore};
use knot_cobs::{BlocklistChange, BlocklistCob, Grant, Removal};
use knot_git::Repo;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, UnixSeconds};

use crate::cob::{Authorized, roll_apply};
use crate::error::XrpcError;
use crate::{XrpcState, decode, ok_empty, run_blocking};

pub(crate) const BAN_ROUTE: &str = "/xrpc/sh.tangled.knot.ban";
pub(crate) const UNBAN_ROUTE: &str = "/xrpc/sh.tangled.knot.unban";

#[derive(Deserialize)]
struct SubjectInput {
    subject: AccountDid,
}

pub(crate) async fn ban<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, &actor).is_allowed() {
        return Err(XrpcError::forbidden("only knot admin may ban accounts"));
    }

    let SubjectInput { subject } = decode(&body)?;
    ban_account(&state, subject, actor).await
}

pub(crate) async fn ban_account<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    subject: AccountDid,
    added_by: AccountDid,
) -> Result<Response, XrpcError> {
    if state.admins.contains(&subject) {
        return Err(XrpcError::forbidden("admin cannot be banned"));
    }

    let now = state.now();
    let grant = Grant {
        subject,
        added_by,
        created_at: now,
    };
    commit_blocklist(state, BlocklistChange::Add(grant), now).await
}

pub(crate) async fn unban<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, &actor).is_allowed() {
        return Err(XrpcError::forbidden("only knot admin may unban accounts"));
    }

    let SubjectInput { subject } = decode(&body)?;
    unban_account(&state, subject).await
}

pub(crate) async fn unban_account<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    subject: AccountDid,
) -> Result<Response, XrpcError> {
    commit_blocklist(
        state,
        BlocklistChange::Remove(Removal { subject }),
        state.now(),
    )
    .await
}

async fn commit_blocklist<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    change: BlocklistChange,
    now: UnixSeconds,
) -> Result<Response, XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let meta_path = state.meta_path.clone();
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let home = CobHome::from(&state.knot_did);
    run_blocking(move || {
        let _guard = cob_locks.meta();
        let meta = Repo::open(&meta_path)?;
        roll_apply::<BlocklistCob>(
            &CobStore::new(&meta),
            &home,
            None,
            Authorized::by_decree(change),
            &signer,
            now,
        )?;
        index.refresh_blocklist().map_err(XrpcError::from)
    })
    .await?;

    Ok(ok_empty())
}
