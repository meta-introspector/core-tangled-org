use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bobbin_edge_index::EdgeStore;
use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static};
use bobbin_types::knot_acl::{self, KnotHostKey};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;

use crate::registry::KnotRegistry;

const REPO_COLLABORATOR_KIND: &str = "sh.tangled.repo.collaborator";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Cursor(pub i64);

impl Cursor {
    fn micros(self) -> u64 {
        self.0.max(0) as u64 / 1000
    }
}

#[derive(Clone, Eq, Hash, PartialEq)]
enum DedupKey {
    Member(Did<DefaultStr>),
    Collaborator(Did<DefaultStr>, Did<DefaultStr>),
}

#[derive(Clone, Copy)]
pub enum AclKind<'a> {
    Member,
    Collaborator(&'a Did<DefaultStr>),
}

struct SeenState {
    cursor: Cursor,
    present: bool,
}

pub struct Roster {
    store: Arc<EdgeStore>,
    knot: Did<DefaultStr>,
    registry: Arc<KnotRegistry>,
    host: KnotHostKey,
    seen: HashMap<DedupKey, SeenState>,
}

impl Roster {
    pub fn new(
        store: Arc<EdgeStore>,
        knot: Did<DefaultStr>,
        registry: Arc<KnotRegistry>,
        host: KnotHostKey,
    ) -> Self {
        Self {
            store,
            knot,
            registry,
            host,
            seen: HashMap::new(),
        }
    }

    pub fn apply_member(&mut self, subject: Did<DefaultStr>, cursor: Cursor) {
        if !self.advance(DedupKey::Member(subject.clone()), cursor, true) {
            return;
        }
        if let Some((source, edges)) =
            knot_acl::member_upsert(&self.knot, &subject, cursor.micros())
        {
            self.store.upsert_source(&source, edges);
        }
    }

    pub fn apply_collaborator(
        &mut self,
        repo: Did<DefaultStr>,
        subject: Did<DefaultStr>,
        cursor: Cursor,
    ) {
        if !self.registry.repo_on_host(&self.host, &repo) {
            return;
        }
        if !self.advance(
            DedupKey::Collaborator(repo.clone(), subject.clone()),
            cursor,
            true,
        ) {
            return;
        }
        if let Some((source, edges)) =
            knot_acl::collaborator_upsert(&repo, &subject, cursor.micros())
        {
            self.store.upsert_source(&source, edges);
        }
    }

    pub fn max_cursor(&self) -> Cursor {
        self.seen
            .values()
            .map(|state| state.cursor)
            .max()
            .unwrap_or(Cursor(0))
    }

    pub fn reap(&mut self, kind: AclKind<'_>, present: &HashSet<Did<DefaultStr>>, horizon: Cursor) {
        let stale: Vec<Did<DefaultStr>> =
            self.seen
                .iter()
                .filter_map(|(key, state)| {
                    let subject = match (key, kind) {
                        (DedupKey::Member(subject), AclKind::Member) => subject,
                        (
                            DedupKey::Collaborator(edge_repo, subject),
                            AclKind::Collaborator(repo),
                        ) if edge_repo == repo => subject,
                        _ => return None,
                    };
                    (state.present && state.cursor <= horizon && !present.contains(subject))
                        .then(|| subject.clone())
                })
                .collect();
        stale
            .into_iter()
            .for_each(|subject| self.retire(kind, subject));
    }

    pub fn purge_legacy(&self) {
        self.registry
            .drain_legacy_members(&self.host)
            .iter()
            .for_each(|source| self.store.remove_source(source));

        self.registry
            .repos(&self.host)
            .into_iter()
            .for_each(|repo| {
                let key = EdgeKey::new(nsid_static(REPO_COLLABORATOR_KIND), SubjectRef::Did(repo));
                self.store
                    .sources_for(&key)
                    .into_iter()
                    .filter(|source| knot_acl::decode_knot_owned_source(source).is_none())
                    .for_each(|source| self.store.remove_source(&source));
            });
    }

    fn retire(&mut self, kind: AclKind<'_>, subject: Did<DefaultStr>) {
        let source = match kind {
            AclKind::Member => knot_acl::member_source(&self.knot, &subject),
            AclKind::Collaborator(repo) => knot_acl::collaborator_source(repo, &subject),
        };
        if let Some(source) = source {
            self.store.remove_source(&source);
        }
        let key = match kind {
            AclKind::Member => DedupKey::Member(subject),
            AclKind::Collaborator(repo) => DedupKey::Collaborator(repo.clone(), subject),
        };
        if let Some(state) = self.seen.get_mut(&key) {
            state.present = false;
        }
    }

    fn advance(&mut self, key: DedupKey, cursor: Cursor, present: bool) -> bool {
        match self.seen.get(&key) {
            Some(state) if cursor <= state.cursor => false,
            _ => {
                self.seen.insert(key, SeenState { cursor, present });
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_runtime::RuntimeHasher;
    use bobbin_types::edges::Edge;
    use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static};
    use jacquard_common::types::string::AtUri;

    fn store() -> Arc<EdgeStore> {
        Arc::new(EdgeStore::new(RuntimeHasher::default()))
    }

    fn did(s: &str) -> Did<DefaultStr> {
        Did::new_owned(s).unwrap()
    }

    fn at(s: &str) -> AtUri<DefaultStr> {
        AtUri::new_owned(s).unwrap()
    }

    fn host() -> KnotHostKey {
        KnotHostKey::new("oyster.cafe")
    }

    fn add_legacy_edge(
        store: &EdgeStore,
        kind: &'static str,
        subject: &Did<DefaultStr>,
        source: &AtUri<DefaultStr>,
    ) {
        store.upsert_source(
            source,
            vec![Edge {
                kind: nsid_static(kind),
                subject: SubjectRef::Did(subject.clone()),
                source: source.clone(),
                sort_micros: 0,
            }],
        );
    }

    fn knot() -> Did<DefaultStr> {
        knot_acl::host_to_knot_did("oyster.cafe").unwrap()
    }

    fn member_count(store: &EdgeStore, subject: &Did<DefaultStr>) -> u64 {
        store.count(&EdgeKey::new(
            nsid_static("sh.tangled.knot.member"),
            SubjectRef::Did(subject.clone()),
        ))
    }

    fn collaborator_count(store: &EdgeStore, repo: &Did<DefaultStr>) -> u64 {
        store.count(&EdgeKey::new(
            nsid_static("sh.tangled.repo.collaborator"),
            SubjectRef::Did(repo.clone()),
        ))
    }

    fn empty_registry() -> Arc<KnotRegistry> {
        Arc::new(KnotRegistry::new())
    }

    fn member_roster(store: Arc<EdgeStore>) -> Roster {
        Roster::new(store, knot(), empty_registry(), host())
    }

    fn subjects(items: &[&Did<DefaultStr>]) -> HashSet<Did<DefaultStr>> {
        items.iter().map(|d| (*d).clone()).collect()
    }

    #[test]
    fn late_add_leaves_newer_member_row_standing() {
        let store = store();
        let mut roster = member_roster(store.clone());
        let m = did("did:plc:boltless");
        roster.apply_member(m.clone(), Cursor(5));
        roster.apply_member(m.clone(), Cursor(1));
        assert_eq!(member_count(&store, &m), 1);
    }

    #[test]
    fn duplicate_cursor_is_idempotent() {
        let store = store();
        let mut roster = member_roster(store.clone());
        let m = did("did:plc:akshay");
        roster.apply_member(m.clone(), Cursor(10));
        roster.apply_member(m.clone(), Cursor(10));
        assert_eq!(member_count(&store, &m), 1);
    }

    #[test]
    fn collaborator_on_hosted_repo_is_indexed() {
        let store = store();
        let repo = did("did:plc:scallop");
        let registry = empty_registry();
        registry.observe_repo(&host(), repo.clone());
        let mut roster = Roster::new(store.clone(), knot(), registry, host());
        let subject = did("did:plc:olaren");
        roster.apply_collaborator(repo.clone(), subject.clone(), Cursor(7));
        assert_eq!(collaborator_count(&store, &repo), 1);
    }

    #[test]
    fn reap_removes_departed_member() {
        let store = store();
        let mut roster = member_roster(store.clone());
        let stayed = did("did:plc:akshay");
        let left = did("did:plc:boltless");
        roster.apply_member(stayed.clone(), Cursor(10));
        roster.apply_member(left.clone(), Cursor(20));

        let horizon = roster.max_cursor();
        roster.reap(AclKind::Member, &subjects(&[&stayed]), horizon);

        assert_eq!(member_count(&store, &stayed), 1);
        assert_eq!(
            member_count(&store, &left),
            0,
            "a member absent from the authoritative snapshot is reaped"
        );
    }

    #[test]
    fn reap_skips_member_added_after_horizon() {
        let store = store();
        let mut roster = member_roster(store.clone());
        let m = did("did:plc:boltless");
        let horizon = roster.max_cursor();
        roster.apply_member(m.clone(), Cursor(100));

        roster.reap(AclKind::Member, &subjects(&[]), horizon);

        assert_eq!(
            member_count(&store, &m),
            1,
            "a member added after the snapshot horizon must survive the reap"
        );
    }

    #[test]
    fn reap_removes_departed_collaborator() {
        let store = store();
        let repo = did("did:plc:scallop");
        let registry = empty_registry();
        registry.observe_repo(&host(), repo.clone());
        let mut roster = Roster::new(store.clone(), knot(), registry, host());
        let left = did("did:plc:olaren");
        roster.apply_collaborator(repo.clone(), left.clone(), Cursor(7));

        let horizon = roster.max_cursor();
        roster.reap(AclKind::Collaborator(&repo), &subjects(&[]), horizon);

        assert_eq!(collaborator_count(&store, &repo), 0);
    }

    #[test]
    fn purge_legacy_strips_pds_collaborator_keeps_knot_owned() {
        let store = store();
        let repo = did("did:plc:scallop");
        let registry = empty_registry();
        registry.observe_repo(&host(), repo.clone());
        let mut roster = Roster::new(store.clone(), knot(), registry, host());

        roster.apply_collaborator(repo.clone(), did("did:plc:olaren"), Cursor(7));
        add_legacy_edge(
            &store,
            "sh.tangled.repo.collaborator",
            &repo,
            &at("at://did:plc:akshay/sh.tangled.repo.collaborator/r1"),
        );
        assert_eq!(collaborator_count(&store, &repo), 2);

        roster.purge_legacy();
        assert_eq!(
            collaborator_count(&store, &repo),
            1,
            "only the knot-owned collaborator survives the purge"
        );
    }

    #[test]
    fn purge_legacy_removes_indexed_member_edges() {
        let store = store();
        let registry = empty_registry();
        let roster = Roster::new(store.clone(), knot(), registry.clone(), host());
        let member = did("did:plc:boltless");
        let source = at("at://did:plc:akshay/sh.tangled.knot.member/r1");

        add_legacy_edge(&store, "sh.tangled.knot.member", &member, &source);
        registry.note_legacy_member(source.clone(), &host());
        assert_eq!(member_count(&store, &member), 1);

        roster.purge_legacy();
        assert_eq!(member_count(&store, &member), 0);
    }

    #[test]
    fn collaborator_for_unhosted_repo_is_dropped() {
        let store = store();
        let repo = did("did:plc:scallop");
        let mut roster = Roster::new(store.clone(), knot(), empty_registry(), host());
        roster.apply_collaborator(repo.clone(), did("did:plc:olaren"), Cursor(7));
        assert_eq!(
            collaborator_count(&store, &repo),
            0,
            "a knot cannot assert collaborators on a repo it does not host"
        );
    }
}
