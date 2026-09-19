use std::collections::HashSet;

use bobbin_edge_index::{EdgeItem, FilteredCount, IssueStateKind, PullStatusKind};
use bobbin_types::ids::EdgeKey;
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use serde::Deserialize;

use crate::AppState;

// kind is None for author-only queries which hit the any-kind view
#[derive(Clone, Debug)]
pub enum StateViewQuery {
    Issue {
        kind: Option<IssueStateKind>,
        author: Option<Did<DefaultStr>>,
    },
    Pull {
        kind: Option<PullStatusKind>,
        author: Option<Did<DefaultStr>>,
    },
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
pub enum IssueState {
    Open,
    Closed,
}

impl From<IssueState> for IssueStateKind {
    fn from(s: IssueState) -> Self {
        match s {
            IssueState::Open => IssueStateKind::Open,
            IssueState::Closed => IssueStateKind::Closed,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct IssueFilter {
    pub author: Option<Did<DefaultStr>>,
    pub state: Option<IssueState>,
}

impl ListFilter for IssueFilter {
    fn is_identity(&self) -> bool {
        self.author.is_none() && self.state.is_none()
    }

    fn state_view(&self) -> Option<StateViewQuery> {
        (!self.is_identity()).then(|| StateViewQuery::Issue {
            kind: self.state.map(Into::into),
            author: self.author.clone(),
        })
    }
}

impl CountFilter for IssueFilter {
    fn count(&self, state: &AppState, key: &EdgeKey) -> FilteredCount {
        match self.state {
            Some(wanted) => state
                .edges
                .count_issue_state(key, wanted.into(), self.author.as_ref()),
            None => count_by_author(state, key, self.author.as_ref()),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum PullStatus {
    Open,
    Closed,
    Merged,
}

impl From<PullStatus> for PullStatusKind {
    fn from(s: PullStatus) -> Self {
        match s {
            PullStatus::Open => PullStatusKind::Open,
            PullStatus::Closed => PullStatusKind::Closed,
            PullStatus::Merged => PullStatusKind::Merged,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct PullFilter {
    pub author: Option<Did<DefaultStr>>,
    pub status: Option<PullStatus>,
}

impl ListFilter for PullFilter {
    fn is_identity(&self) -> bool {
        self.author.is_none() && self.status.is_none()
    }

    fn state_view(&self) -> Option<StateViewQuery> {
        (!self.is_identity()).then(|| StateViewQuery::Pull {
            kind: self.status.map(Into::into),
            author: self.author.clone(),
        })
    }
}

impl CountFilter for PullFilter {
    fn count(&self, state: &AppState, key: &EdgeKey) -> FilteredCount {
        match self.status {
            Some(wanted) => state
                .edges
                .count_pull_status(key, wanted.into(), self.author.as_ref()),
            None => count_by_author(state, key, self.author.as_ref()),
        }
    }
}

fn count_by_author(
    state: &AppState,
    key: &EdgeKey,
    author: Option<&Did<DefaultStr>>,
) -> FilteredCount {
    match author {
        Some(author) => {
            let count = state.edges.count_by_author(key, author);
            FilteredCount::new(count, u64::from(count != 0))
        }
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
