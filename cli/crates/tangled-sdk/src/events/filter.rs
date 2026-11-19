use std::collections::{BTreeSet, HashSet};

use super::{Collection, CommitOperation, JetstreamMessage, Scope, record, uri};
use crate::error::Result;

pub(super) struct Filter {
    scope: Scope,
    collections: BTreeSet<Collection>,
    related: HashSet<jacquard_common::types::string::AtUri>,
}

impl Filter {
    pub fn new(scope: Scope, collections: BTreeSet<Collection>) -> Self {
        Self {
            scope,
            collections,
            related: HashSet::new(),
        }
    }

    pub fn accepts(&mut self, event: &JetstreamMessage) -> Result<bool> {
        let JetstreamMessage::Commit { did, commit, .. } = event else {
            return Ok(false);
        };
        if did.as_str() != self.scope.repo().as_str() {
            return Ok(false);
        }
        let Ok(collection) = commit.collection.as_str().parse::<Collection>() else {
            return Ok(false);
        };
        let selected = self.collections.contains(&collection);
        let Scope::Ticket { uri: ticket, .. } = &self.scope else {
            return Ok(selected);
        };
        let Some(uri) = uri(event)? else {
            return Ok(false);
        };
        if uri == *ticket {
            return Ok(selected);
        }
        if commit.operation == CommitOperation::Delete {
            return Ok(self.related.remove(&uri) && selected);
        }
        let matches = match collection {
            Collection::Comment => record::<lexicons::org_tangled::feed::comment::Comment>(event)?
                .is_some_and(|comment| match &comment.subject {
                    lexicons::org_tangled::feed::comment::CommentSubject::StrongRef(subject) => {
                        subject.uri == *ticket || self.related.contains(&subject.uri)
                    }
                    _ => false,
                }),
            Collection::Reaction => record::<lexicons::org_tangled::feed::reaction::Reaction>(
                event,
            )?
            .is_some_and(|reaction| {
                reaction.subject.uri == *ticket || self.related.contains(&reaction.subject.uri)
            }),
            Collection::Patch => record::<lexicons::org_tangled::review::patch::Patch>(event)?
                .is_some_and(|patch| {
                    ticket
                        .rkey()
                        .is_some_and(|rkey| rkey.as_str() == patch.ticket.0.as_str())
                }),
            _ => false,
        };
        if matches {
            self.related.insert(uri);
        } else {
            self.related.remove(&uri);
        }
        Ok(matches && selected)
    }
}
