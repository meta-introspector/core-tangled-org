use knot_record::label::LabelToken;
use knot_record::ticket::{TICKET_COLLECTION, TicketState};
use knot_types::{AccountDid, LabelKey, RecordBody};
use serde::{Deserialize, Serialize};

use crate::Opening;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub state: TicketState,
    #[serde(default)]
    pub tangled_labels: Option<Vec<LabelKey>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignees: Option<Vec<AccountDid>>,
}

#[derive(Deserialize)]
struct StoredTicket {
    state: TicketState,
    #[serde(rename = "tangledLabels", default)]
    tangled_labels: Option<Vec<LabelToken>>,
    #[serde(default)]
    assignees: Option<Vec<AccountDid>>,
}

fn decode_stored(body: &RecordBody) -> Result<Ticket, String> {
    let stored: StoredTicket =
        serde_ipld_dagcbor::from_slice(body.as_bytes()).map_err(|error| error.to_string())?;
    Ok(Ticket {
        state: stored.state,
        tangled_labels: stored.tangled_labels.map(|tokens| {
            tokens
                .into_iter()
                .map(|token| token.key().clone())
                .collect()
        }),
        assignees: stored.assignees.filter(|assignees| !assignees.is_empty()),
    })
}

crate::social_cob! {
    body = Ticket,
    change = TicketChange,
    cob = TicketCob,
    collection = TICKET_COLLECTION,
    opening = Opening::Contribution,
    stored = decode_stored,
}

macro_rules! social_kinds {
    ($($body:ty),+ $(,)?) => {
        const SOCIAL_KINDS: usize = [$(stringify!($body)),+].len();

        pub fn social_collections() -> [knot_types::RecordCollection; SOCIAL_KINDS] {
            [$(
                knot_types::RecordCollection::new(<$body as $crate::SocialBody>::COLLECTION)
                    .expect("a social collection is a valid nsid"),
            )+]
        }

        pub fn reserves_erased_key(collection: &knot_types::RecordCollection) -> bool {
            match collection.as_str() {
                $(<$body as $crate::SocialBody>::COLLECTION =>
                    <$body as $crate::SocialBody>::RESERVES_ERASED_KEY,)+
                _ => true,
            }
        }

        pub fn social_state(
            store: &knot_cob::CobStore,
            type_name: &knot_types::TypeName,
            object: knot_types::CobId,
        ) -> Result<Option<(crate::SocialState, knot_types::ChangeId)>, knot_cob::CobError> {
            match type_name.as_str() {
                $(<$body as $crate::SocialBody>::COLLECTION =>
                    store.materialize::<$crate::SocialCob<$body>>(object).map(Some),)+
                _ => Ok(None),
            }
        }

        pub fn history_model_of(
            type_name: &knot_types::TypeName,
        ) -> Option<knot_cob::HistoryModel> {
            match type_name.as_str() {
                $(<$body as $crate::SocialBody>::COLLECTION =>
                    Some(<$crate::SocialCob<$body> as knot_cob::Evaluate>::HISTORY),)+
                _ => None,
            }
        }

        pub fn social_root_address(
            store: &knot_cob::CobStore,
            type_name: &knot_types::TypeName,
            object: knot_types::CobId,
        ) -> Result<Option<knot_types::RecordAddress>, knot_cob::CobError> {
            match type_name.as_str() {
                $(<$body as $crate::SocialBody>::COLLECTION =>
                    store.root_address::<$crate::SocialChange<$body>>(object),)+
                _ => Ok(None),
            }
        }

        pub fn validate_stored(
            collection: &knot_types::RecordCollection,
            record: &knot_types::RecordBody,
        ) -> Option<Result<(), String>> {
            match collection.as_str() {
                $(<$body as $crate::SocialBody>::COLLECTION =>
                    Some(<$body as $crate::SocialBody>::from_stored(record).map(|_| ())),)+
                _ => None,
            }
        }

        #[allow(clippy::too_many_arguments)]
        pub fn settle_stored(
            store: &knot_cob::CobStore,
            home: &knot_cob::CobHome,
            repo: &knot_types::RepoDid,
            signer: &dyn knot_runtime::Signer,
            collection: &knot_types::RecordCollection,
            existing: Option<knot_types::CobId>,
            creation: $crate::Creation,
            record: knot_types::RecordBody,
            edits: Vec<($crate::Editing, knot_types::RecordBody)>,
        ) -> Result<Option<$crate::Settled>, $crate::SettleError> {
            match collection.as_str() {
                $(<$body as $crate::SocialBody>::COLLECTION => $crate::social::settle::<$body>(
                    store, home, repo, signer, existing, creation, record, edits,
                )
                .map(Some),)+
                _ => Ok(None),
            }
        }
    };
}

social_kinds!(
    crate::Ticket,
    crate::Comment,
    crate::Reaction,
    crate::LabelDef,
    crate::Patch,
    crate::Manifest,
    crate::Artifact,
    crate::IndexerAllow,
    crate::IndexerBlocks
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SocialChange, social::seeded};
    use knot_cob::ChangePayload;
    use knot_record::ticket::ticket_collection;
    use knot_types::{RecordAddress, RecordRkey};

    #[test]
    fn ticket_change_round_trips_with_its_state() {
        let rkey = RecordRkey::new("3lubrptx57d22").unwrap();
        let change = SocialChange::Open {
            creation: seeded(RecordAddress::new(ticket_collection(), rkey), None),
            body: Ticket {
                state: TicketState::Open,
                tangled_labels: None,
                assignees: None,
            },
        };
        assert_eq!(
            TicketChange::decode(&change.encode().unwrap()).unwrap(),
            change,
            "the state the write path signed is the state the replay reads back"
        );
    }
}
