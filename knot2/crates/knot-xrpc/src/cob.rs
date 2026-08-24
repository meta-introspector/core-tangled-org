use knot_cob::{ChangePayload, Checkpoint, CobHome, CobStore, Evaluate, Materialized};
use knot_cobs::{Accept, Effect, GrantChange, Offer, Roster, Standing};
use knot_record::InviteRecord;
use knot_runtime::Signer;
use knot_types::{AccountDid, UnixSeconds};

use crate::error::XrpcError;

const NO_OFFER: &str = "no offer on the roster for this account";

const NOT_YOURS: &str = "only the account itself may sign an acceptance";

const NOT_A_GRANT: &str = "an operator must invite, and the account must accept";

const INVITE_PENDING: &str =
    "an invite for this account is outstanding, and a grant would skip its acceptance";

pub(crate) struct Authorized<C>(C);

impl<C: GrantChange> Authorized<C> {
    pub(crate) fn by_operator(change: C) -> Result<Self, XrpcError> {
        match change.effect() {
            Effect::Accept(_) => Err(XrpcError::forbidden(NOT_YOURS)),
            Effect::Admit(Offer::Granted, _) => Err(XrpcError::forbidden(NOT_A_GRANT)),
            Effect::Admit(Offer::Invited, _) | Effect::Revoke(_) => Ok(()),
        }?;
        Ok(Self(change))
    }

    pub(crate) fn by_decree(change: C) -> Self {
        Self(change)
    }

    pub(crate) fn accepted_by(
        accepting: impl FnOnce(Accept) -> C,
        actor: &AccountDid,
        verified_at: UnixSeconds,
    ) -> Self {
        Self(accepting(Accept {
            subject: actor.clone(),
            verified_at,
        }))
    }

    pub(crate) fn subject(&self) -> &AccountDid {
        self.0.subject()
    }
}

pub(crate) fn roster_apply<E>(
    store: &CobStore,
    home: &CobHome,
    collection: Option<&'static str>,
    Authorized(change): Authorized<E::Change>,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<(), XrpcError>
where
    E: Checkpoint + Evaluate<State = Roster>,
    E::Change: ChangePayload + Clone + GrantChange,
{
    match store.list::<E>().map_err(XrpcError::from)?.as_slice() {
        [] => match refusal(&Roster::empty(), &change) {
            Some(error) => Err(error),
            None if Roster::empty().would_change(&change) => {
                let record = record_for(&Roster::empty(), &change, collection)?;
                store
                    .create_materialized(
                        home,
                        &Materialized {
                            record,
                            change: change.clone(),
                        },
                        signer,
                        now,
                    )
                    .map(|_| ())
                    .map_err(XrpcError::from)
            }
            None => Ok(()),
        },
        [object] => store
            .update_materialized_checkpointed::<E, XrpcError>(
                home,
                *object,
                signer,
                now,
                |roster| match refusal(roster, &change) {
                    Some(error) => Err(error),
                    None => {
                        let record = record_for(roster, &change, collection)?;
                        Ok(roster.would_change(&change).then(|| Materialized {
                            record,
                            change: change.clone(),
                        }))
                    }
                },
            )
            .map(|_| ()),
        many => Err(XrpcError::internal(format!(
            "{} collaborative objects of one type share namespace",
            many.len()
        ))),
    }
}

fn record_for(
    roster: &Roster,
    change: &impl GrantChange,
    collection: Option<&'static str>,
) -> Result<Option<Vec<u8>>, XrpcError> {
    match (change.effect(), collection) {
        (Effect::Admit(Offer::Invited, grant), Some(collection)) => Ok(Some(
            InviteRecord::new(collection, grant.created_at, grant.added_by.clone())
                .map_err(|error| XrpcError::internal(error.to_string()))?
                .bytes(),
        )),
        (Effect::Accept(accept), Some(collection)) => Ok(roster
            .get(&accept.subject)
            .filter(|entry| entry.offer == Offer::Granted)
            .map(|entry| InviteRecord::new(collection, entry.created_at, entry.added_by.clone()))
            .transpose()
            .map_err(|error| XrpcError::internal(error.to_string()))?
            .map(|record| record.bytes())),
        (Effect::Admit(Offer::Invited, _) | Effect::Accept(_), None) => Err(XrpcError::internal(
            "a roster with invites is always materialized into a collection",
        )),
        (Effect::Admit(Offer::Granted, _) | Effect::Revoke(_), _) => Ok(None),
    }
}

fn refusal(roster: &Roster, change: &impl GrantChange) -> Option<XrpcError> {
    match change.effect() {
        Effect::Admit(Offer::Granted, grant) => {
            matches!(roster.standing(&grant.subject), Some(Standing::Invited))
                .then(|| XrpcError::conflict(INVITE_PENDING))
        }
        Effect::Accept(accept) => roster
            .get(&accept.subject)
            .is_none()
            .then(|| XrpcError::forbidden(NO_OFFER)),
        Effect::Admit(Offer::Invited, _) | Effect::Revoke(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::StatusCode;
    use knot_cobs::{Grant, Invite, MembersChange, Removal};

    fn did(suffix: &str) -> AccountDid {
        AccountDid::new(format!("did:plc:{suffix}")).unwrap()
    }

    fn offer() -> Grant {
        Grant {
            subject: did("nel"),
            added_by: did("olaren"),
            created_at: UnixSeconds::new(1),
        }
    }

    fn accept() -> Accept {
        Accept {
            subject: did("nel"),
            verified_at: UnixSeconds::new(2),
        }
    }

    fn revoke() -> Removal {
        Removal {
            subject: did("nel"),
        }
    }

    #[test]
    fn an_operator_invites_or_removes_and_the_account_signs_its_own_acceptance() {
        let nel = did("nel");
        assert!(
            Authorized::by_operator(MembersChange::Accept(accept())).is_err(),
            "by_operator let an acceptance through, so an operator could sign for the account"
        );
        assert!(
            Authorized::by_operator(MembersChange::Add(offer())).is_err(),
            "by_operator let a bare grant through, so an operator could add an account that \
             never signed"
        );
        assert!(
            Authorized::by_operator(MembersChange::Invite(Invite(offer()))).is_ok()
                && Authorized::by_operator(MembersChange::Remove(revoke())).is_ok(),
            "an invite and a removal need no signature from the account"
        );
        assert_eq!(
            Authorized::accepted_by(MembersChange::Accept, &nel, UnixSeconds::new(3)).subject(),
            &nel,
            "accepted_by takes its subject from the signing actor, never from the request body"
        );
    }

    #[test]
    fn a_grant_conflicts_with_an_outstanding_invite_and_the_other_three_effects_pass() {
        let invited = Roster::empty().apply_change(&Invite(offer()));
        assert!(
            refusal(&invited, &offer()).is_some_and(|error| error.status() == StatusCode::CONFLICT),
            "a Grant folds onto an outstanding invitation as a membership the account never \
             signed for, so the locked path refuses it rather than swallowing it as a no-op, and \
             by_operator plus knot-migrate's grandfathering leave this arm no caller at all"
        );
        assert!(
            refusal(&invited, &Invite(offer())).is_none()
                && refusal(&invited, &accept()).is_none()
                && refusal(&invited, &revoke()).is_none(),
            "the offer again, the answer to it and its revocation are the invitation's other \
             three effects, and the append-time dedup turns each into its own idempotent answer"
        );
    }
}
