use std::collections::HashSet;

use bobbin_edge_index::{EdgeItem, FilteredCount, TicketStateKind};
use bobbin_types::ids::EdgeKey;
use serde::Deserialize;

use crate::AppState;

#[derive(Clone, Copy, Debug)]
pub struct StateViewQuery {
    pub kind: TicketStateKind,
}

pub trait ListFilter: serde::de::DeserializeOwned + Send + Sync + 'static {
    fn is_identity(&self) -> bool;

    // non-identity filters must resolve to a view or xrpc returns an error
    fn state_view(&self) -> Option<StateViewQuery>;
}

pub trait CountFilter: ListFilter {
    fn count(&self, state: &AppState, key: &EdgeKey) -> FilteredCount;
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
pub struct NoFilter;

impl ListFilter for NoFilter {
    fn is_identity(&self) -> bool {
        true
    }

    fn state_view(&self) -> Option<StateViewQuery> {
        None
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum TicketState {
    Open,
    Closed,
    Completed,
}

impl From<TicketState> for TicketStateKind {
    fn from(s: TicketState) -> Self {
        match s {
            TicketState::Open => TicketStateKind::Open,
            TicketState::Closed => TicketStateKind::Closed,
            TicketState::Completed => TicketStateKind::Completed,
        }
    }
}

// tickets are repo-owned, so there is no author filter
#[derive(Debug, Default, Deserialize)]
pub struct IssueFilter {
    pub state: Option<TicketState>,
}

impl ListFilter for IssueFilter {
    fn is_identity(&self) -> bool {
        self.state.is_none()
    }

    fn state_view(&self) -> Option<StateViewQuery> {
        self.state.map(|s| StateViewQuery { kind: s.into() })
    }
}

impl CountFilter for IssueFilter {
    fn count(&self, state: &AppState, key: &EdgeKey) -> FilteredCount {
        count_by_state(state, key, self.state.map(Into::into))
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct PullFilter {
    pub status: Option<TicketState>,
}

impl ListFilter for PullFilter {
    fn is_identity(&self) -> bool {
        self.status.is_none()
    }

    fn state_view(&self) -> Option<StateViewQuery> {
        self.status.map(|s| StateViewQuery { kind: s.into() })
    }
}

impl CountFilter for PullFilter {
    fn count(&self, state: &AppState, key: &EdgeKey) -> FilteredCount {
        count_by_state(state, key, self.status.map(Into::into))
    }
}

fn count_by_state(state: &AppState, key: &EdgeKey, kind: Option<TicketStateKind>) -> FilteredCount {
    match kind {
        Some(kind) => state.edges.count_ticket_state(key, kind),
        None => FilteredCount::new(
            state.edges.count(key),
            state.edges.count_distinct_authors(key),
        ),
    }
}

pub struct VouchNetworkFilter {
    network: HashSet<String>,
}

impl VouchNetworkFilter {
    pub fn new(network: HashSet<String>) -> Self {
        Self { network }
    }

    pub fn matches_author(&self, item: &EdgeItem) -> bool {
        crate::source_authority_did(&item.uri)
            .is_some_and(|did| self.network.contains(did.as_ref()))
    }

    pub fn matches_subject(&self, item: &EdgeItem) -> bool {
        item.uri
            .rkey()
            .is_some_and(|rkey| self.network.contains(rkey.as_ref()))
    }
}
