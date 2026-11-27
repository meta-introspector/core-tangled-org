use std::sync::Arc;

use axum::response::Response;

use knot_cobs::{BlocklistChange, BlocklistCob, Grant, Removal};
use knot_index::{Index, Resolved};
use knot_record::grant::GrantCollection;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, UnixSeconds};

use crate::XrpcState;
use crate::cob::Authorized;
use crate::error::XrpcError;
use crate::members::{commit_grant_list, require_admin};

pub(crate) async fn block_add<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    require_admin(state, actor, "only knot admin may ban accounts")?;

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
        subject: subject.clone(),
        added_by,
        created_at: now,
    };
    let banned = commit_blocklist(state, BlocklistChange::Add(grant), now).await?;
    // an add racing the ban lands first and gets removed here, or sees the ban and is refused
    // whatever fails here, the cascade loop finishes
    crate::collaborators::remove_everywhere(state, vec![subject]).await?;
    Ok(banned)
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
    let banned: Vec<AccountDid> = match state.index.blocklist_entries() {
        Resolved::Ready(entries) => entries
            .into_iter()
            .map(|(subject, _)| subject)
            .filter(|subject| state.index.is_blocked(subject) == Resolved::Ready(true))
            .collect(),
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
    commit_grant_list::<H, C, BlocklistCob>(
        state,
        Authorized::by_decree(change),
        Index::refresh_blocklist,
        crate::grants::sync_blocks,
        GrantCollection::Block,
        now,
    )
    .await
}
