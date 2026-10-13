use std::sync::Arc;

use axum::response::Response;

use knot_acl::{KnotAcl, can_admin_knot};
use knot_cob::{CobHome, CobStore};
use knot_cobs::{BlocklistChange, BlocklistCob, Grant, Removal};
use knot_git::Repo;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, UnixSeconds};

use crate::cob::{Authorized, grant_list_apply};
use crate::error::XrpcError;
use crate::{XrpcState, ok_empty, run_blocking};

pub(crate) async fn block_add<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, actor).is_allowed() {
        return Err(XrpcError::forbidden("only knot admin may ban accounts"));
    }

    ban_account(state, subject, actor.clone()).await.map(|_| ())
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

pub(crate) async fn block_remove<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, actor).is_allowed() {
        return Err(XrpcError::forbidden("only knot admin may unban accounts"));
    }

    unban_account(state, subject).await.map(|_| ())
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
    let surfaces = Arc::clone(state);
    run_blocking(move || {
        let _guard = cob_locks.meta();
        let meta = Repo::open(&meta_path)?;
        grant_list_apply::<BlocklistCob>(
            &CobStore::new(&meta),
            &home,
            Authorized::by_decree(change),
            &signer,
            now,
        )?;
        index.refresh_blocklist().map_err(XrpcError::from)?;
        crate::grants::noted(
            crate::grants::sync_blocks(&surfaces, &meta),
            knot_record::grant::GrantCollection::Block,
        );
        Ok(())
    })
    .await?;

    Ok(ok_empty())
}
