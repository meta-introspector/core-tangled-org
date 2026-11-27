//! The search API.
//!
//! This page shows all the calls of search. Get a [`SearchHandler`] with
//! [`Tangled::search`]. The query is free text plus `key:value` qualifiers, with
//! the syntax of the search box of the Tangled web app. The builders have the same
//! filters as [`IssueHandler::list`](crate::issues::IssueHandler#method.list).
//!
//! # Issues and pull requests
//!
//! Search all tickets: issues and pull requests together.
//!
//! ```no_run
//! use tangled::Tangled;
//!
//! # async fn run(tangled: Tangled) -> tangled::Result<()> {
//! let tickets = tangled
//!     .search()
//!     .tickets("crash")
//!     .per_page(20)
//!     .send()
//!     .await?;
//! for ticket in &tickets {
//!     println!("{} {}", ticket.uri, ticket.title());
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Issues
//!
//! Search only issues. Set `repo` to search in one repository.
//!
//! ```no_run
//! use tangled::{RepoDid, Tangled};
//!
//! # async fn run(tangled: Tangled, core: RepoDid) -> tangled::Result<()> {
//! let issues = tangled
//!     .search()
//!     .issues("crash label:bug")
//!     .repo(core)
//!     .send()
//!     .await?;
//! println!("{} issues match", issues.items.len());
//! # Ok(())
//! # }
//! ```
//!
//! # Pull requests
//!
//! Search only pull requests.
//!
//! ```no_run
//! use tangled::Tangled;
//!
//! # async fn run(tangled: Tangled) -> tangled::Result<()> {
//! let pulls = tangled
//!     .search()
//!     .pulls("crash is:open")
//!     .send()
//!     .await?;
//! for pull in &pulls {
//!     println!("{} into {:?}", pull.title(), pull.target_branch());
//! }
//! # Ok(())
//! # }
//! ```

use crate::api::tickets::{ListTickets, ListTicketsBuilder, list_tickets_builder};
use crate::client::Tangled;
use crate::models::{Issue, Pull, Ticket};

/// A handler for search.
///
/// Created with [`Tangled::search`].
///
/// The query is free text plus `key:value` qualifiers, with the syntax of the
/// search box of the Tangled web app. The builders have the same filters as
/// [`IssueHandler::list`](crate::issues::IssueHandler#method.list).
///
/// ```no_run
/// # async fn run(core: tangled::RepoDid) -> tangled::Result<()> {
/// let page = tangled::instance()
///     .search()
///     .issues("crash label:bug")
///     .repo(core)
///     .send()
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct SearchHandler {
    client: Tangled,
}

impl SearchHandler {
    pub(crate) fn new(client: Tangled) -> Self {
        Self { client }
    }

    /// Searches issues and pull requests.
    pub fn tickets(
        &self,
        query: impl Into<String>,
    ) -> ListTicketsBuilder<Ticket, list_tickets_builder::SetQuery> {
        ListTickets::builder(self.client.clone()).query(query)
    }

    /// Searches issues.
    pub fn issues(
        &self,
        query: impl Into<String>,
    ) -> ListTicketsBuilder<Issue, list_tickets_builder::SetQuery> {
        ListTickets::builder(self.client.clone()).query(query)
    }

    /// Searches pull requests.
    pub fn pulls(
        &self,
        query: impl Into<String>,
    ) -> ListTicketsBuilder<Pull, list_tickets_builder::SetQuery> {
        ListTickets::builder(self.client.clone()).query(query)
    }
}
