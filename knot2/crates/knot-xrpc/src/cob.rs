use knot_cob::{Checkpoint, CobHome, CobStore, Evaluate, KnotAuthored, Materialized, Record};
use knot_cobs::{GrantChange, GrantList};
use knot_runtime::Signer;
use knot_types::{AccountDid, UnixSeconds};

use crate::error::XrpcError;

pub(crate) struct Authorized<C>(C);

impl<C: GrantChange> Authorized<C> {
    pub(crate) fn by_decree(change: C) -> Self {
        Self(change)
    }

    pub(crate) fn subject(&self) -> &AccountDid {
        self.0.subject()
    }
}

pub(crate) fn grant_list_apply<E>(
    store: &CobStore,
    home: &CobHome,
    Authorized(change): Authorized<E::Change>,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<(), XrpcError>
where
    E: Checkpoint + Evaluate<State = GrantList>,
    E::Change: KnotAuthored + Clone + GrantChange,
{
    match store.list::<E>().map_err(XrpcError::from)?.as_slice() {
        [] => match GrantList::empty().would_change(&change) {
            true => store
                .create_materialized(
                    home,
                    &Materialized {
                        record: Record::Bare,
                        change: change.clone(),
                    },
                    signer,
                    now,
                )
                .map(|_| ())
                .map_err(XrpcError::from),
            false => Ok(()),
        },
        [object] => store
            .update_materialized_checkpointed::<E, XrpcError>(home, *object, signer, now, |list| {
                Ok(list.would_change(&change).then(|| Materialized {
                    record: Record::Bare,
                    change: change.clone(),
                }))
            })
            .map(|_| ()),
        many => Err(XrpcError::internal(format!(
            "{} collaborative objects of one type share namespace",
            many.len()
        ))),
    }
}
