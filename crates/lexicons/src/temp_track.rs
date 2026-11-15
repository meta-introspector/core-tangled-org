use jacquard_common::BosStr;
use jacquard_common::types::string::{Datetime, Did};

use crate::org_tangled::label::LabelToken;
use crate::org_tangled::temp::track::list_ticket_events::{
    EventAssigned, EventLabeled, EventStateChanged, EventTitleChanged,
    ListTicketEventsOutputEventsItem,
};
use crate::org_tangled::track::ticket::{Ticket, TicketTangledLabelsItem, TicketTitle};

impl<S: BosStr + Clone + PartialEq> ListTicketEventsOutputEventsItem<S> {
    pub fn from_diff(
        actor: Did<S>,
        created_at: Datetime,
        old: &Ticket<S>,
        new: &Ticket<S>,
    ) -> Vec<Self> {
        let mut events = Vec::new();

        // eventAssigned
        {
            let (added, removed) = set_diff(
                old.assignees.as_deref().unwrap_or_default(),
                new.assignees.as_deref().unwrap_or_default(),
            );
            if added.is_some() || removed.is_some() {
                events.push(Self::EventAssigned(Box::new(EventAssigned {
                    actor: actor.clone(),
                    created_at: created_at.clone(),
                    added,
                    removed,
                    extra_data: None,
                })));
            }
        }

        // eventLabeled
        {
            let (added, removed) = set_diff(&label_tokens(old), &label_tokens(new));
            if added.is_some() || removed.is_some() {
                events.push(Self::EventLabeled(Box::new(EventLabeled {
                    actor: actor.clone(),
                    created_at: created_at.clone(),
                    added,
                    removed,
                    extra_data: None,
                })));
            }
        }

        // eventTitleChanged
        {
            // only a markdown title on both sides is a change we can describe
            if let (TicketTitle::MarkdownInline(from), TicketTitle::MarkdownInline(to)) =
                (&old.title, &new.title)
                && from.text != to.text
            {
                events.push(Self::EventTitleChanged(Box::new(EventTitleChanged {
                    actor: actor.clone(),
                    created_at: created_at.clone(),
                    from: (**from).clone(),
                    to: (**to).clone(),
                    extra_data: None,
                })));
            }
        }

        // eventStateChanged
        {
            if old.state != new.state {
                events.push(Self::EventStateChanged(Box::new(EventStateChanged {
                    actor,
                    created_at,
                    state: new.state.clone(),
                    extra_data: None,
                })));
            }
        }

        events
    }
}

/// Label variants this lexicon doesn't know are left out of the diff.
fn label_tokens<S: BosStr + Clone>(ticket: &Ticket<S>) -> Vec<LabelToken<S>> {
    ticket
        .tangled_labels
        .iter()
        .flatten()
        .filter_map(|item| match item {
            TicketTangledLabelsItem::LabelToken(token) => Some((**token).clone()),
            _ => None,
        })
        .collect()
}

/// `(added, removed)`, each `None` when empty.
fn set_diff<T: PartialEq + Clone>(old: &[T], new: &[T]) -> (Option<Vec<T>>, Option<Vec<T>>) {
    let added: Vec<T> = new.iter().filter(|x| !old.contains(x)).cloned().collect();
    let removed: Vec<T> = old.iter().filter(|x| !new.contains(x)).cloned().collect();
    (
        (!added.is_empty()).then_some(added),
        (!removed.is_empty()).then_some(removed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket(v: serde_json::Value) -> Ticket {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn diff() {
        let old = ticket(serde_json::json!({
            "title": { "text": "a" }, "state": "open", "createdAt": "2026-01-01T00:00:00Z",
            "assignees": ["did:plc:aaa", "did:plc:bbb"],
            "tangledLabels": [{ "key": "bug" }],
        }));
        let new = ticket(serde_json::json!({
            "title": { "text": "b" }, "state": "closed", "createdAt": "2026-01-01T00:00:00Z",
            "assignees": ["did:plc:bbb", "did:plc:ccc"],
            "tangledLabels": [{ "key": "bug" }],
        }));
        let actor = Did::new_static("did:plc:xyz").unwrap();
        let events =
            ListTicketEventsOutputEventsItem::from_diff(actor, Datetime::now(), &old, &new);
        let [
            // hello rustfmt
            ListTicketEventsOutputEventsItem::EventAssigned(a),
            ListTicketEventsOutputEventsItem::EventTitleChanged(t),
            ListTicketEventsOutputEventsItem::EventStateChanged(s),
        ] = events.as_slice()
        else {
            panic!("{events:?}");
        };
        assert_eq!(a.added.as_deref().unwrap()[0].as_str(), "did:plc:ccc");
        assert_eq!(a.removed.as_deref().unwrap()[0].as_str(), "did:plc:aaa");
        assert_eq!((t.from.text.as_str(), t.to.text.as_str()), ("a", "b"));
        assert_eq!(s.state.as_str(), "closed");

        let none = ListTicketEventsOutputEventsItem::from_diff(
            Did::new_static("did:plc:xyz").unwrap(),
            Datetime::now(),
            &old,
            &old,
        );
        assert!(none.is_empty());
    }
}
