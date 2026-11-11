use std::sync::{Arc, PoisonError};

use knot_index::{Index, RepoIndex, chain_address};
use knot_record::grant::{self, GrantCollection};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, RecordAddress, RecordBody, RecordRkey};

use crate::error::XrpcError;
use crate::{XrpcState, run_blocking};

/// Grants or revokes `subject` on the knot's own chain; a no-op when the tip already agrees.
pub(crate) async fn write<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    collection: GrantCollection,
    subject: AccountDid,
    editor: AccountDid,
    add: bool,
) -> Result<(), XrpcError> {
    let refresh = match collection {
        GrantCollection::Member => Index::refresh_members,
        GrantCollection::Block => Index::refresh_blocklist,
        GrantCollection::Collaborator => {
            unreachable!("collaborators are written through the ledger")
        }
    };
    let address = RecordAddress::new(
        collection.records(),
        RecordRkey::new(subject.as_str()).map_err(|error| {
            XrpcError::invalid_request(format!("{subject} isn't a record key: {error}"))
        })?,
    );
    let signer = state.secrets.signer(&state.knot_did)?;
    let state = Arc::clone(state);
    run_blocking(move || {
        let _guard = state.cob_locks.repo(&state.knot_repo);
        {
            let handle = state.index.ensure_repo_index(&state.knot_repo)?;
            let mut guard = handle.lock().unwrap_or_else(PoisonError::into_inner);
            let RepoIndex { store, mst, .. } = &mut *guard;
            let address = chain_address(&address);
            let tip = store
                .record_bytes_at_tip(&address)?
                .map(RecordBody::new)
                .transpose()?;
            if tip.as_ref().is_some_and(|tip| !tip.is_tombstone()) != add {
                let now = state.now();
                let body = match add {
                    true => grant::record_body(collection, now, Some(&editor))
                        .map_err(XrpcError::internal)?,
                    false => RecordBody::tombstone(Some(&editor)),
                };
                let mut tx = futures::executor::block_on(store.begin(mst))?;
                tx.put_bytes(address, tip.map(|tip| tip.cid().cid()), body.as_bytes())?;
                let mut emit =
                    crate::firehose::FirehoseEmit::new(&state.firehose, &state.knot_repo, now);
                let committed = futures::executor::block_on(tx.commit(
                    &(&state.knot_repo).into(),
                    &knot_record::CommitSigner::new(&signer),
                    |prev| knot_record::chain::Emit::rev(&mut emit, prev),
                    &crate::out::datetime_of(now),
                ))?;
                crate::firehose::publish_commit(emit, &committed);
            }
        }
        refresh(&state.index)?;
        Ok(())
    })
    .await
}
