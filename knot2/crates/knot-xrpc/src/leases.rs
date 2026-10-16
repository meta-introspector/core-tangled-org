use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use http::HeaderMap;
use knot_acl::Repos;
use knot_git::Repo;
use knot_index::{Index, LeaseRecord};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, KnotId, RefName, UnixSeconds};
use serde::{Deserialize, Serialize};

use crate::error::XrpcError;
use crate::plc;
use crate::{XrpcState, ok_empty};

pub(crate) const RENEW_ROUTE: &str = "/xrpc/org.tangled.knot.renewLease";

pub const LEASES_REF: &str = "refs/knot/leases";

fn leases_ref() -> RefName {
    RefName::new(LEASES_REF).expect("the leases ref name parses")
}

#[derive(Serialize, Deserialize)]
struct Blob {
    leases: Vec<Stored>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    account: String,
    expires_at: UnixSeconds,
    renewed_at: UnixSeconds,
}

// same empty answer for everyone, or strangers could probe membership
pub(crate) async fn renew_lease<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate(&headers, &method).await?;
    state.index.renew_lease(actor.did(), actor.verified_at());
    Ok(ok_empty())
}

pub fn load_leases(index: &Index, repos: &Repos, knot: &KnotId, now: UnixSeconds) {
    let meta = match repos.open_meta(knot) {
        Ok(meta) => meta,
        Err(error) => {
            tracing::error!(%error, "the read leases couldn't load, the meta repo won't open");
            return;
        }
    };
    match read_leases(&meta) {
        Ok(Some(records)) => index.load_leases(records, now),
        Ok(None) => {}
        Err(error) => tracing::warn!(%error, "the read leases wouldn't read, so none are held"),
    }
}

pub fn persist_leases(index: &Index, repos: &Repos, knot: &KnotId, now: UnixSeconds) {
    let Some(records) = index.take_unsaved_leases(now) else {
        return;
    };
    if let Err(error) = write_leases(repos, knot, &records) {
        tracing::warn!(%error, "the read leases wouldn't persist, will retry");
        index.mark_leases_unsaved();
    }
}

fn write_leases(repos: &Repos, knot: &KnotId, records: &[LeaseRecord]) -> Result<(), XrpcError> {
    let blob = Blob {
        leases: records
            .iter()
            .map(|record| Stored {
                account: record.account.as_str().to_owned(),
                expires_at: record.expires_at,
                renewed_at: record.renewed_at,
            })
            .collect(),
    };
    plc::store(&repos.open_meta(knot)?, &leases_ref(), Some(&blob))
}

fn read_leases(meta: &Repo) -> Result<Option<Vec<LeaseRecord>>, XrpcError> {
    Ok(plc::load::<Blob>(meta, &leases_ref())?.map(|blob| {
        blob.leases
            .into_iter()
            .filter_map(|stored| {
                Some(LeaseRecord {
                    account: AccountDid::new(&stored.account).ok()?,
                    expires_at: stored.expires_at,
                    renewed_at: stored.renewed_at,
                })
            })
            .collect()
    }))
}
