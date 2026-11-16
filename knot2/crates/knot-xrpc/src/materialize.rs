use std::sync::Arc;

use knot_acl::ReadGrant;
use knot_record::chain::ChainError;
use knot_runtime::{Clock, HttpTransport};

use crate::XrpcState;

pub fn enable_surfaces<H: HttpTransport, C: Clock>(state: &Arc<XrpcState<H, C>>) -> usize {
    let mut commits = 0;
    let mut failed = 0;
    {
        let _guard = state.cob_locks.meta();
        match state.repos.open_meta(&state.knot_did) {
            Ok(meta) => {
                crate::grants::noted(
                    crate::grants::sync_members(state, &meta),
                    knot_record::grant::GrantCollection::Member,
                );
                crate::grants::noted(
                    crate::grants::sync_blocks(state, &meta),
                    knot_record::grant::GrantCollection::Block,
                );
            }
            Err(error) => {
                tracing::error!(%error, "the members chain failed to enable");
                failed += 1;
            }
        }
    }
    let hosted = state.index.hosted_repos().unwrap_or_else(|error| {
        tracing::error!(%error, "no collaborator chain enabled");
        failed += 1;
        Vec::new()
    });
    for did in hosted {
        let grant = ReadGrant::internal(did.clone());
        match state.repos.open(&grant) {
            Ok(git) => {
                {
                    let _guard = state.cob_locks.repo(&did);
                    crate::grants::noted(
                        crate::grants::sync_collaborators(state, &git, &did, None),
                        knot_record::grant::GrantCollection::Collaborator,
                    );
                }
                commits += crate::refrecords::sync_refs(state, &git, &did, &[]);
            }
            Err(error) => {
                tracing::warn!(repo = did.as_str(), %error, "a collaborator chain failed to enable");
                failed += 1;
            }
        }
    }
    tracing::info!(commits, failed, "atproto surfaces enabled");
    failed
}

#[derive(Debug, thiserror::Error)]
pub enum EnableError {
    #[error(transparent)]
    Chain(#[from] ChainError),
    #[error(transparent)]
    Frames(#[from] crate::firehose::UnstampedFrames),
    #[error(transparent)]
    Body(#[from] knot_types::RecordBodyError),
}
