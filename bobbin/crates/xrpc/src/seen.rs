use std::collections::HashMap;
use std::sync::Arc;

use bobbin_edge_index::{
    EdgePage, EdgeStore, FilteredCount, PageCursor, PageLimit, PageStart, ReactionKind,
    ReactionSummary, SortDir, TicketStateKind,
};
use bobbin_types::ids::EdgeKey;
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::AtUri;

/// the edge index the way a request reads it
#[derive(Clone)]
pub struct Edges {
    store: Arc<EdgeStore>,
}

impl Edges {
    pub(crate) fn new(store: Arc<EdgeStore>) -> Self {
        Self { store }
    }

    /// for ingest, eviction and tests. nothing read from it is checked
    pub fn raw_for_writes(&self) -> &Arc<EdgeStore> {
        &self.store
    }

    pub(crate) fn count(&self, key: &EdgeKey) -> u64 {
        self.store.count(key)
    }

    pub(crate) fn count_distinct_authors(&self, key: &EdgeKey) -> u64 {
        self.store.count_distinct_authors(key)
    }

    pub(crate) fn count_ticket_state(&self, key: &EdgeKey, kind: TicketStateKind) -> FilteredCount {
        self.store.count_ticket_state(key, kind)
    }

    pub(crate) fn list(
        &self,
        key: &EdgeKey,
        start: impl Into<PageStart>,
        limit: PageLimit,
        dir: SortDir,
    ) -> EdgePage {
        self.store.list(key, start, limit, dir)
    }

    pub(crate) fn list_multi(
        &self,
        keys: &[EdgeKey],
        cursor: PageCursor,
        limit: PageLimit,
        dir: SortDir,
    ) -> EdgePage {
        self.store.list_multi(keys, cursor, limit, dir)
    }

    pub(crate) fn list_distinct_authors(
        &self,
        key: &EdgeKey,
        start: impl Into<PageStart>,
        limit: PageLimit,
        dir: SortDir,
    ) -> EdgePage {
        self.store.list_distinct_authors(key, start, limit, dir)
    }

    pub(crate) fn page_ticket_state(
        &self,
        key: &EdgeKey,
        kind: TicketStateKind,
        start: impl Into<PageStart>,
        limit: PageLimit,
        dir: SortDir,
    ) -> EdgePage {
        self.store.page_ticket_state(key, kind, start, limit, dir)
    }

    pub(crate) fn viewer_source(
        &self,
        key: &EdgeKey,
        viewer: &Did<DefaultStr>,
    ) -> Option<AtUri<DefaultStr>> {
        self.store.viewer_source(key, viewer)
    }

    pub(crate) fn viewer_reactions(
        &self,
        keys: &[EdgeKey],
        viewer: &Did<DefaultStr>,
    ) -> HashMap<EdgeKey, Vec<(ReactionKind, AtUri<DefaultStr>)>> {
        self.store.viewer_reactions(keys, viewer)
    }

    pub(crate) fn reaction_summaries(
        &self,
        key: &EdgeKey,
        reactors: usize,
    ) -> Vec<ReactionSummary> {
        self.store.reaction_summaries(key, reactors)
    }

    pub(crate) fn sources_for(&self, key: &EdgeKey) -> Vec<AtUri<DefaultStr>> {
        self.store.sources_for(key)
    }

    pub(crate) fn most_followed(&self, limit: usize) -> Vec<Did<DefaultStr>> {
        self.store.most_followed(limit)
    }

    pub(crate) fn top_starred_since(
        &self,
        since_micros: u64,
        limit: usize,
    ) -> Vec<Did<DefaultStr>> {
        self.store.top_starred_since(since_micros, limit)
    }
}
