//! The issue model.

use std::ops::Deref;

use super::Ticket;

/// An issue: a [`Ticket`] with no target branch.
///
/// `Issue` dereferences to [`Ticket`]. It serializes the same as the ticket.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Issue {
    /// The ticket of the issue.
    pub ticket: Ticket,
}

impl Deref for Issue {
    type Target = Ticket;

    fn deref(&self) -> &Ticket {
        &self.ticket
    }
}

impl From<Issue> for Ticket {
    fn from(issue: Issue) -> Self {
        issue.ticket
    }
}
