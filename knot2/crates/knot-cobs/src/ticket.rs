use knot_record::ticket::{TICKET_COLLECTION, TicketState};
use knot_types::LabelKey;
use serde::{Deserialize, Serialize};

use crate::Opening;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub state: TicketState,
    #[serde(default)]
    pub tangled_labels: Option<Vec<LabelKey>>,
}

crate::social_cob! {
    body = Ticket,
    change = TicketChange,
    cob = TicketCob,
    collection = TICKET_COLLECTION,
    opening = Opening::Contribution,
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

        pub fn social_state(
            store: &knot_cob::CobStore,
            type_name: &knot_types::TypeName,
            object: knot_cob::CobId,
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
    };
}

social_kinds!(
    crate::Ticket,
    crate::Comment,
    crate::Reaction,
    crate::LabelDef,
    crate::Patch,
    crate::Manifest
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
            },
        };
        assert_eq!(
            TicketChange::decode(&change.encode().unwrap()).unwrap(),
            change,
            "the state the write path signed is the state the replay reads back"
        );
    }
}
