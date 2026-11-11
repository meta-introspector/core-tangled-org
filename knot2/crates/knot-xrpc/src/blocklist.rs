use std::sync::Arc;

use knot_index::Resolved;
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
    crate::grants::write(
        state,
        GrantCollection::Block,
        subject.clone(),
        actor.clone(),
        true,
    )
    .await?;
    // an add racing the ban lands first and gets removed here, or sees the ban and is refused
    // whatever fails here, the cascade loop finishes
    crate::collaborators::remove_everywhere(state, vec![subject]).await
}

// a restart or a failed removal can leave a banned account collaborating, this tick finds it
const CASCADE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5 * 60);

pub async fn run_cascade<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    shutdown: tokio_util::sync::CancellationToken,
) {
    let mut tick = tokio::time::interval(CASCADE_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = tick.tick() => {
                if let Err(error) = finish_bans(&state).await {
                    tracing::warn!(%error, "some banned accounts still collaborate, retrying later");
                }
            }
        }
    }
}

pub(crate) async fn finish_bans<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
) -> Result<(), XrpcError> {
    let banned = match state.index.blocked() {
        Resolved::Ready(banned) => banned,
        Resolved::Warming => return Err(crate::reads::warming_for("blocklist")),
    };
    if banned.is_empty() {
        return Ok(());
    }
    crate::collaborators::remove_everywhere(state, banned).await
}

pub(crate) async fn block_remove<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    require_admin(state, actor, "only knot admin may unban accounts")?;

    crate::grants::write(state, GrantCollection::Block, subject, actor.clone(), false).await
}
