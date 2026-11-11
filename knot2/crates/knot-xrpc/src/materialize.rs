use std::sync::Arc;

use knot_acl::ReadGrant;
use knot_runtime::{Clock, HttpTransport};

use crate::XrpcState;

pub fn enable_surfaces<H: HttpTransport, C: Clock>(state: &Arc<XrpcState<H, C>>) -> usize {
    let mut commits = 0;
    let mut failed = 0;
    let hosted = state.index.hosted_repos().unwrap_or_else(|error| {
        tracing::error!(%error, "the hosted repos failed to list");
        failed += 1;
        Vec::new()
    });
    for did in hosted {
        let grant = ReadGrant::internal(did.clone());
        match state.repos.open(&grant) {
            Ok(git) => {
                if crate::refrecords::sync_refs(state, &git, &did, &[]).is_some() {
                    commits += 1;
                }
            }
            Err(error) => {
                tracing::warn!(repo = did.as_str(), %error, "a repo failed to open");
                failed += 1;
            }
        }
    }
    tracing::info!(commits, failed, "atproto surfaces enabled");
    failed
}
