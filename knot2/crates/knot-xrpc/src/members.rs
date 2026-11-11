use std::sync::Arc;

use knot_acl::{KnotAcl, can_admin_knot};
use knot_record::grant::GrantCollection;
use knot_runtime::{Clock, HttpTransport};
use knot_types::AccountDid;

use crate::XrpcState;
use crate::error::XrpcError;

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
    if state.admins.contains(&subject) {
        return Ok(());
    }
    crate::grants::write(state, GrantCollection::Member, subject, actor.clone(), true).await
}

pub(crate) async fn member_remove<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    require_admin(state, actor, "only knot admin may remove members")?;
    crate::grants::write(
        state,
        GrantCollection::Member,
        subject,
        actor.clone(),
        false,
    )
    .await
}
