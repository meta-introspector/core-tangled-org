use std::sync::Arc;

use knot_record::grant::GrantCollection;
use knot_runtime::{Clock, HttpTransport};
use knot_types::AccountDid;

use crate::XrpcState;
use crate::error::XrpcError;
use crate::members::require_admin;

pub(crate) async fn block_add<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    require_admin(state, actor, "only knot admin may ban accounts")?;

    if state.admins.contains(&subject) {
        return Err(XrpcError::forbidden("admin cannot be banned"));
    }
    crate::grants::write(state, GrantCollection::Block, subject, actor.clone(), true).await
}

pub(crate) async fn block_remove<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    require_admin(state, actor, "only knot admin may unban accounts")?;

    crate::grants::write(state, GrantCollection::Block, subject, actor.clone(), false).await
}
