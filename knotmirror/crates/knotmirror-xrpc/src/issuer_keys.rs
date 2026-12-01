//! signing keys of the services that call the mirror, so a service token doesn't fetch its
//! issuer's did document. any push token reaches this, so it's bounded, and moka admits by
//! how often a key is used, so strangers don't push out the services that call all day.
//! a key stays until a signature fails or the mirror restarts, so dropping a revoked key takes a restart

use std::time::Duration;

use bobbin_runtime::Clock;
use jacquard_common::service_auth::PublicKey;
use jacquard_common::types::did::Did;
use moka::future::Cache;
use moka::ops::compute::{CompResult, Op};
use service_jwt::Token;
use tangled_axum::atproto::{AuthError, resolve_signing_key};

use crate::Directory;

/// bad signatures refetch an issuer's key at most this often
pub(crate) const REFETCH_AFTER: Duration = Duration::from_secs(10);

const CAPACITY: u64 = 16_384;

#[derive(Clone)]
struct Fetched {
    key: PublicKey,
    at_micros: u64,
}

pub(crate) struct IssuerKeys(Cache<String, Fetched>);

impl Default for IssuerKeys {
    fn default() -> Self {
        Self(Cache::builder().max_capacity(CAPACITY).build())
    }
}

impl IssuerKeys {
    pub(crate) async fn verify(
        &self,
        resolver: &Directory,
        clock: &dyn Clock,
        token: &Token,
        issuer: &Did,
    ) -> Result<(), AuthError> {
        let cached = self.key(resolver, clock, issuer, None).await?;
        if token.verify(&cached.key).is_ok() {
            return Ok(());
        }
        let fresh = self
            .key(resolver, clock, issuer, Some(cached.at_micros))
            .await?;
        if fresh.at_micros != cached.at_micros && token.verify(&fresh.key).is_ok() {
            Ok(())
        } else {
            Err(AuthError::InvalidSignature)
        }
    }

    /// the cached key, refetched when it's the `stale` one and old enough. calls for one
    /// issuer take turns, so a burst of reads fetches once
    async fn key(
        &self,
        resolver: &Directory,
        clock: &dyn Clock,
        issuer: &Did,
        stale: Option<u64>,
    ) -> Result<Fetched, AuthError> {
        let now = clock.now_unix_micros().raw();
        let refetch_after = REFETCH_AFTER.as_micros() as u64;
        let computed = self
            .0
            .entry_by_ref(issuer.as_str())
            .and_try_compute_with(|entry| async move {
                match entry.map(|entry| entry.into_value()) {
                    Some(cached)
                        if stale.is_none_or(|at| {
                            at != cached.at_micros || now.saturating_sub(at) < refetch_after
                        }) =>
                    {
                        Ok(Op::Nop)
                    }
                    _ => resolve_signing_key(resolver, issuer).await.map(|key| {
                        Op::Put(Fetched {
                            key,
                            at_micros: now,
                        })
                    }),
                }
            })
            .await?;
        match computed {
            CompResult::Inserted(entry)
            | CompResult::ReplacedWith(entry)
            | CompResult::Unchanged(entry) => Ok(entry.into_value()),
            CompResult::StillNone(_) | CompResult::Removed(_) => Err(AuthError::InvalidSignature),
        }
    }
}
