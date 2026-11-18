use std::collections::HashMap;
use std::sync::Arc;

use bobbin_edge_index::{
    EdgePage, EdgeStore, FilteredCount, PageCursor, PageLimit, PageStart, ReactionKind,
    ReactionSummary, SortDir, TicketStateKind,
};
use bobbin_runtime::RuntimeHasher;
use bobbin_types::ids::{EdgeKey, SubjectRef, owner_did_from_aturi};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::AtUri;

use crate::auth::{Private, Verified};

/// the edge index the way one viewer may read it. a key or a source inside a private repo they
/// aren't in reads like nothing indexed, and with no viewer bound that is every private repo
#[derive(Clone)]
pub struct Edges {
    store: Arc<EdgeStore>,
    empty: Arc<EdgeStore>,
    private: Private,
    viewer: Option<Verified>,
}

impl Edges {
    pub(crate) fn new(store: Arc<EdgeStore>) -> Self {
        Self {
            store,
            empty: Arc::new(EdgeStore::new(RuntimeHasher::default())),
            private: Private::default(),
            viewer: None,
        }
    }

    pub(crate) fn with_private(self, private: Private) -> Self {
        Self { private, ..self }
    }

    pub(crate) fn seen_by(&self, viewer: Option<&Verified>) -> Self {
        Self {
            viewer: viewer.cloned(),
            ..self.clone()
        }
    }

    fn refuses(&self, key: &EdgeKey) -> bool {
        self.refuses_repo(repo_did(&key.subject))
    }

    // a source inside a private repo under a key outside it is a lying record or a reused did
    fn shows(&self, source: &AtUri<DefaultStr>) -> bool {
        !self.refuses_repo(owner_did_from_aturi(source))
    }

    fn refuses_repo(&self, repo: Option<Did<DefaultStr>>) -> bool {
        repo.is_some_and(|repo| self.private.refuses(&repo, self.viewer.as_ref()))
    }

    fn shown(&self, mut page: EdgePage) -> EdgePage {
        page.items.retain(|item| self.shows(&item.uri));
        page
    }

    fn store_for(&self, key: &EdgeKey) -> &EdgeStore {
        match self.refuses(key) {
            true => &self.empty,
            false => &self.store,
        }
    }

    fn visible(&self, keys: &[EdgeKey]) -> Vec<EdgeKey> {
        keys.iter()
            .filter(|key| !self.refuses(key))
            .cloned()
            .collect()
    }

    /// for ingest, eviction and tests. nothing read from it is checked
    pub fn raw_for_writes(&self) -> &Arc<EdgeStore> {
        &self.store
    }

    pub(crate) fn count(&self, key: &EdgeKey) -> u64 {
        self.store_for(key).count(key)
    }

    pub(crate) fn count_distinct_authors(&self, key: &EdgeKey) -> u64 {
        self.store_for(key).count_distinct_authors(key)
    }

    pub(crate) fn count_ticket_state(&self, key: &EdgeKey, kind: TicketStateKind) -> FilteredCount {
        self.store_for(key).count_ticket_state(key, kind)
    }

    pub(crate) fn list(
        &self,
        key: &EdgeKey,
        start: impl Into<PageStart>,
        limit: PageLimit,
        dir: SortDir,
    ) -> EdgePage {
        self.shown(self.store_for(key).list(key, start, limit, dir))
    }

    pub(crate) fn list_multi(
        &self,
        keys: &[EdgeKey],
        cursor: PageCursor,
        limit: PageLimit,
        dir: SortDir,
    ) -> EdgePage {
        self.shown(
            self.store
                .list_multi(&self.visible(keys), cursor, limit, dir),
        )
    }

    pub(crate) fn list_distinct_authors(
        &self,
        key: &EdgeKey,
        start: impl Into<PageStart>,
        limit: PageLimit,
        dir: SortDir,
    ) -> EdgePage {
        self.shown(
            self.store_for(key)
                .list_distinct_authors(key, start, limit, dir),
        )
    }

    pub(crate) fn page_ticket_state(
        &self,
        key: &EdgeKey,
        kind: TicketStateKind,
        start: impl Into<PageStart>,
        limit: PageLimit,
        dir: SortDir,
    ) -> EdgePage {
        self.shown(
            self.store_for(key)
                .page_ticket_state(key, kind, start, limit, dir),
        )
    }

    pub(crate) fn viewer_source(
        &self,
        key: &EdgeKey,
        viewer: &Did<DefaultStr>,
    ) -> Option<AtUri<DefaultStr>> {
        self.store_for(key)
            .viewer_source(key, viewer)
            .filter(|source| self.shows(source))
    }

    pub(crate) fn viewer_reactions(
        &self,
        keys: &[EdgeKey],
        viewer: &Did<DefaultStr>,
    ) -> HashMap<EdgeKey, Vec<(ReactionKind, AtUri<DefaultStr>)>> {
        let mut reactions = self.store.viewer_reactions(&self.visible(keys), viewer);
        for own in reactions.values_mut() {
            own.retain(|(_, source)| self.shows(source));
        }
        reactions
    }

    pub(crate) fn reaction_summaries(
        &self,
        key: &EdgeKey,
        reactors: usize,
    ) -> Vec<ReactionSummary> {
        self.store_for(key).reaction_summaries(key, reactors)
    }

    pub(crate) fn sources_for(&self, key: &EdgeKey) -> Vec<AtUri<DefaultStr>> {
        let mut sources = self.store_for(key).sources_for(key);
        sources.retain(|source| self.shows(source));
        sources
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

/// the repo a subject lives in: a did is its own repo, a record lives in its authority's
pub(crate) fn repo_did(subject: &SubjectRef) -> Option<Did<DefaultStr>> {
    match subject {
        SubjectRef::Did(did) => Some(did.clone()),
        SubjectRef::Uri(uri) => owner_did_from_aturi(uri),
        SubjectRef::Global => None,
    }
}
