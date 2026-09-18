use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use http::{HeaderMap, StatusCode};
use serde::Deserialize;

use knot_cobs::{Accept, EntryState, Grant, MembersChange};
use knot_index::Resolved;
use knot_runtime::{Clock, Entropy, HttpTransport};
use knot_types::{KnotHostname, UnixSeconds};

use crate::cob::Authorized;
use crate::error::XrpcError;
use crate::members::commit_members;
use crate::{XrpcState, decode, folded_member_state, ok_empty};

pub(crate) const REDEEM_ROUTE: &str = "/xrpc/org.tangled.temp.server.redeemInviteCode";

pub const LANDING_PATH: &str = "/invite";

const TTL_SECS: i64 = 2 * 24 * 60 * 60;

const CODE_BYTES: usize = 16;

#[derive(Debug, Default)]
pub struct InviteCodes {
    live: Mutex<HashMap<String, UnixSeconds>>,
}

impl InviteCodes {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, UnixSeconds>> {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn mint(&self, entropy: &dyn Entropy, now: UnixSeconds) -> (String, UnixSeconds) {
        let mut bytes = [0u8; CODE_BYTES];
        entropy.fill(&mut bytes);
        let code: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let expires_at = now.saturating_add_secs(TTL_SECS);
        let mut live = self.lock();
        live.retain(|_, expiry| *expiry > now);
        live.insert(code.clone(), expires_at);
        (code, expires_at)
    }

    pub fn is_live(&self, code: &str, now: UnixSeconds) -> bool {
        self.lock().get(code).is_some_and(|expiry| *expiry > now)
    }

    fn redeem(&self, code: &str, now: UnixSeconds) -> bool {
        self.lock().remove(code).is_some_and(|expiry| expiry > now)
    }
}

pub(crate) fn invite_url(hostname: &KnotHostname, code: &str) -> String {
    format!("https://{}{LANDING_PATH}/{code}", hostname.as_str())
}

#[derive(Deserialize)]
struct CodeInput {
    code: String,
}

pub(crate) async fn redeem_invite_code<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    let CodeInput { code } = decode(&body)?;

    let now = state.now();
    if !state.invite_codes.redeem(&code, now) {
        return Err(XrpcError::named(
            StatusCode::BAD_REQUEST,
            "InviteNotFound",
            "this invite code is unknown, already spent, or expired",
        ));
    }

    let change = match folded_member_state(&state, &actor).await? {
        Resolved::Warming => {
            return Err(XrpcError::warming(
                "member projection is still warming, please retry shortly",
            ));
        }
        Resolved::Ready(Some(state)) if state.is_effective() => return Ok(ok_empty()),
        Resolved::Ready(Some(EntryState::Invited)) => MembersChange::Accept(Accept {
            subject: actor.clone(),
            verified_at: now,
        }),
        Resolved::Ready(_) => MembersChange::Add(Grant {
            subject: actor.clone(),
            added_by: state.service_owner.clone(),
            created_at: now,
        }),
    };

    tracing::info!(route = REDEEM_ROUTE, %actor, "an invite code was redeemed");
    commit_members(&state, Authorized::by_decree(change), now).await
}

#[cfg(test)]
mod tests {
    use super::*;

    use knot_runtime::SeededEntropy;

    fn at(seconds: i64) -> UnixSeconds {
        UnixSeconds::new(seconds)
    }

    fn entropy() -> SeededEntropy {
        SeededEntropy::new(7)
    }

    #[test]
    fn a_code_redeems_once_and_never_again() {
        let links = InviteCodes::default();
        let (code, expires_at) = links.mint(&entropy(), at(1_000));

        assert_eq!(
            expires_at,
            at(1_000 + TTL_SECS),
            "a fresh code expires two days out"
        );
        assert!(links.is_live(&code, at(1_000)), "a fresh code is live");
        assert!(links.redeem(&code, at(1_000)), "the first redeem spends it");
        assert!(
            !links.redeem(&code, at(1_000)),
            "a spent code must not admit a second account"
        );
        assert!(!links.is_live(&code, at(1_000)), "a spent code is not live");
    }

    #[test]
    fn a_code_past_its_expiry_neither_reads_as_live_nor_redeems() {
        let links = InviteCodes::default();
        let (code, expires_at) = links.mint(&entropy(), at(1_000));
        let expired = expires_at.saturating_add_secs(1);

        assert!(!links.is_live(&code, expired));
        assert!(!links.redeem(&code, expired));
    }

    #[test]
    fn minting_sweeps_codes_that_have_already_expired() {
        let links = InviteCodes::default();
        // one source across both mints: a fresh SeededEntropy would replay the
        // same bytes and the "stale" code would be the one just reinserted
        let source = entropy();
        let (stale, stale_expiry) = links.mint(&source, at(1_000));
        let later = stale_expiry.saturating_add_secs(1);

        let (fresh, _) = links.mint(&source, later);
        assert!(
            !links.lock().contains_key(&stale),
            "minting left an expired code in the map"
        );
        assert!(links.is_live(&fresh, later));
    }

    #[test]
    fn two_codes_from_one_source_differ_and_are_full_length() {
        let links = InviteCodes::default();
        let source = entropy();
        let (first, _) = links.mint(&source, at(1));
        let (second, _) = links.mint(&source, at(1));

        assert_ne!(first, second, "a repeated code would admit twice");
        assert_eq!(first.len(), CODE_BYTES * 2, "the code is hex over 128 bits");
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
