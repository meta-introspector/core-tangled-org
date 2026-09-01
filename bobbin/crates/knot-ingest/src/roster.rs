use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bobbin_edge_index::{EdgeStore, InviteIndex, InviteScope, Offer};
use bobbin_runtime::UnixMicros;
use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static};
use bobbin_types::knot_acl::{self, KnotHostKey};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;

use crate::registry::KnotRegistry;

const REPO_COLLABORATOR_KIND: &str = "sh.tangled.repo.collaborator";

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Facet {
    Acl,
    Invite,
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub enum Scope<'a> {
    Knot,
    Repo(&'a Did<DefaultStr>),
}

impl<'a> Scope<'a> {
    pub(crate) fn repo(self) -> Option<&'a Did<DefaultStr>> {
        match self {
            Self::Knot => None,
            Self::Repo(repo) => Some(repo),
        }
    }
}

#[derive(Clone, Eq, Hash, PartialEq)]
struct DedupKey {
    facet: Facet,
    repo: Option<Did<DefaultStr>>,
    subject: Did<DefaultStr>,
}

#[derive(Clone, Copy)]
pub struct AclKind<'a> {
    facet: Facet,
    pub scope: Scope<'a>,
}

impl<'a> AclKind<'a> {
    pub(crate) fn acl(scope: Scope<'a>) -> Self {
        Self {
            facet: Facet::Acl,
            scope,
        }
    }

    pub(crate) fn invite(scope: Scope<'a>) -> Self {
        Self {
            facet: Facet::Invite,
            scope,
        }
    }

    pub(crate) fn is_invite(self) -> bool {
        self.facet == Facet::Invite
    }

    pub(crate) fn listing(self) -> &'static str {
        match (self.facet, self.scope) {
            (Facet::Acl, Scope::Knot) => "members",
            (Facet::Acl, Scope::Repo(_)) => "collaborators",
            (Facet::Invite, Scope::Knot) => "member invites",
            (Facet::Invite, Scope::Repo(_)) => "collaborator invites",
        }
    }

    fn dedup(self, subject: Did<DefaultStr>) -> DedupKey {
        DedupKey {
            facet: self.facet,
            repo: self.scope.repo().cloned(),
            subject,
        }
    }
}

pub enum Assertion<'a> {
    Acl(Scope<'a>),
    Invite {
        scope: Scope<'a>,
        invited_by: Did<DefaultStr>,
    },
}

impl<'a> Assertion<'a> {
    fn kind(&self) -> AclKind<'a> {
        match self {
            Self::Acl(scope) => AclKind::acl(*scope),
            Self::Invite { scope, .. } => AclKind::invite(*scope),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct Applied(u64);

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Source {
    Firehose,
    Listing(Applied),
}

struct SeenState {
    at: UnixMicros,
    present: bool,
    applied: Applied,
}

pub struct Roster {
    store: Arc<EdgeStore>,
    invites: Arc<InviteIndex>,
    knot: Did<DefaultStr>,
    registry: Arc<KnotRegistry>,
    host: KnotHostKey,
    seen: HashMap<DedupKey, SeenState>,
    applied: Applied,
}

impl Roster {
    pub fn new(
        store: Arc<EdgeStore>,
        invites: Arc<InviteIndex>,
        knot: Did<DefaultStr>,
        registry: Arc<KnotRegistry>,
        host: KnotHostKey,
    ) -> Self {
        Self {
            store,
            invites,
            knot,
            registry,
            host,
            seen: HashMap::new(),
            applied: Applied::default(),
        }
    }

    fn invite_scope(&self, scope: Scope<'_>) -> InviteScope {
        match scope {
            Scope::Knot => InviteScope::Knot(self.knot.clone()),
            Scope::Repo(repo) => InviteScope::Repo {
                knot: self.knot.clone(),
                repo: repo.clone(),
            },
        }
    }

    pub fn apply(
        &mut self,
        assertion: Assertion<'_>,
        subject: Did<DefaultStr>,
        at: UnixMicros,
        source: Source,
    ) {
        let kind = assertion.kind();
        if !kind
            .scope
            .repo()
            .is_none_or(|repo| self.registry.repo_on_host(&self.host, repo))
        {
            return;
        }
        if !self.advance(kind.dedup(subject.clone()), at, source) {
            return;
        }
        match assertion {
            Assertion::Acl(scope) => {
                let upserted = match scope {
                    Scope::Knot => knot_acl::member_upsert(&self.knot, &subject, at.raw()),
                    Scope::Repo(repo) => knot_acl::collaborator_upsert(repo, &subject, at.raw()),
                };
                upserted
                    .into_iter()
                    .for_each(|(record, edges)| self.store.upsert_source(&record, edges));
            }
            Assertion::Invite { scope, invited_by } => self.invites.offer(
                subject,
                self.invite_scope(scope),
                Offer {
                    invited_by,
                    offered_at: at,
                },
            ),
        }
    }

    pub fn applied(&self) -> Applied {
        self.applied
    }

    fn step(&mut self) -> Applied {
        self.applied = Applied(self.applied.0.saturating_add(1));
        self.applied
    }

    pub fn reap(
        &mut self,
        kind: AclKind<'_>,
        present: &HashSet<Did<DefaultStr>>,
        horizon: Applied,
    ) {
        let stale: Vec<Did<DefaultStr>> = self
            .seen
            .iter()
            .filter(|(key, state)| {
                key.facet == kind.facet
                    && key.repo.as_ref() == kind.scope.repo()
                    && state.present
                    && state.applied <= horizon
                    && !present.contains(&key.subject)
            })
            .map(|(key, _)| key.subject.clone())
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

    pub fn retire(&mut self, kind: AclKind<'_>, subject: Did<DefaultStr>) {
        match kind.facet {
            Facet::Acl => {
                let source = match kind.scope {
                    Scope::Knot => knot_acl::member_source(&self.knot, &subject),
                    Scope::Repo(repo) => knot_acl::collaborator_source(repo, &subject),
                };
                source
                    .iter()
                    .for_each(|record| self.store.remove_source(record));
            }
            Facet::Invite => self
                .invites
                .withdraw(&subject, &self.invite_scope(kind.scope)),
        }
        let applied = self.step();
        if let Some(state) = self.seen.get_mut(&kind.dedup(subject)) {
            state.present = false;
            state.applied = applied;
        }
    }

    fn advance(&mut self, key: DedupKey, at: UnixMicros, source: Source) -> bool {
        let seen = self
            .seen
            .get(&key)
            .map(|state| (state.at, state.present, state.applied));
        let stale = match (seen, source) {
            (Some((previous, present, applied)), Source::Listing(taken)) => {
                applied > taken || (present && at <= previous)
            }
            _ => false,
        };
        if stale {
            return false;
        }
        let applied = self.step();
        let at = seen.map_or(at, |(previous, _, _)| at.max(previous));
        self.seen.insert(
            key,
            SeenState {
                at,
                present: true,
                applied,
            },
        );
        true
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

    fn invites() -> Arc<InviteIndex> {
        Arc::new(InviteIndex::new())
    }

    fn member_roster(store: Arc<EdgeStore>) -> Roster {
        Roster::new(store, invites(), knot(), empty_registry(), host())
    }

    fn repo_roster(
        store: Arc<EdgeStore>,
        index: Arc<InviteIndex>,
        repo: &Did<DefaultStr>,
    ) -> Roster {
        let registry = empty_registry();
        registry.observe_repo(&host(), repo.clone());
        Roster::new(store, index, knot(), registry, host())
    }

    fn indexed_roster(index: Arc<InviteIndex>) -> Roster {
        Roster::new(store(), index, knot(), empty_registry(), host())
    }

    fn subjects(items: &[&Did<DefaultStr>]) -> HashSet<Did<DefaultStr>> {
        items.iter().map(|d| (*d).clone()).collect()
    }

    const MEMBER: Assertion<'static> = Assertion::Acl(Scope::Knot);

    fn collab(repo: &Did<DefaultStr>) -> Assertion<'_> {
        Assertion::Acl(Scope::Repo(repo))
    }

    fn offer_of(admin: &str) -> Assertion<'static> {
        Assertion::Invite {
            scope: Scope::Knot,
            invited_by: did(admin),
        }
    }

    fn repo_offer_of<'a>(repo: &'a Did<DefaultStr>, admin: &str) -> Assertion<'a> {
        Assertion::Invite {
            scope: Scope::Repo(repo),
            invited_by: did(admin),
        }
    }

    impl Roster {
        fn listed(&mut self, assertion: Assertion<'_>, subject: &Did<DefaultStr>, micros: u64) {
            let source = Source::Listing(self.applied());
            self.apply(assertion, subject.clone(), UnixMicros::new(micros), source);
        }

        fn firehosed(&mut self, assertion: Assertion<'_>, subject: &Did<DefaultStr>, micros: u64) {
            self.apply(
                assertion,
                subject.clone(),
                UnixMicros::new(micros),
                Source::Firehose,
            );
        }
    }

    #[test]
    fn late_add_leaves_newer_member_row_standing() {
        let store = store();
        let mut roster = member_roster(store.clone());
        let m = did("did:plc:boltless");
        roster.listed(MEMBER, &m, 5);
        roster.listed(MEMBER, &m, 1);
        assert_eq!(member_count(&store, &m), 1);
    }

    #[test]
    fn duplicate_cursor_is_idempotent() {
        let store = store();
        let mut roster = member_roster(store.clone());
        let m = did("did:plc:akshay");
        roster.listed(MEMBER, &m, 10);
        roster.listed(MEMBER, &m, 10);
        assert_eq!(member_count(&store, &m), 1);
    }

    #[test]
    fn collaborator_on_hosted_repo_is_indexed() {
        let store = store();
        let repo = did("did:plc:scallop");
        let mut roster = repo_roster(store.clone(), invites(), &repo);
        roster.listed(collab(&repo), &did("did:plc:olaren"), 7);
        assert_eq!(collaborator_count(&store, &repo), 1);
    }

    #[test]
    fn reap_removes_departed_member() {
        let store = store();
        let mut roster = member_roster(store.clone());
        let stayed = did("did:plc:akshay");
        let left = did("did:plc:boltless");
        roster.listed(MEMBER, &stayed, 10);
        roster.listed(MEMBER, &left, 20);

        let horizon = roster.applied();
        roster.reap(AclKind::acl(Scope::Knot), &subjects(&[&stayed]), horizon);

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
        let horizon = roster.applied();
        roster.listed(MEMBER, &m, 100);

        roster.reap(AclKind::acl(Scope::Knot), &subjects(&[]), horizon);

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
        let mut roster = repo_roster(store.clone(), invites(), &repo);
        roster.listed(collab(&repo), &did("did:plc:olaren"), 7);

        let horizon = roster.applied();
        roster.reap(AclKind::acl(Scope::Repo(&repo)), &subjects(&[]), horizon);

        assert_eq!(collaborator_count(&store, &repo), 0);
    }

    #[test]
    fn purge_legacy_strips_pds_collaborator_keeps_knot_owned() {
        let store = store();
        let repo = did("did:plc:scallop");
        let mut roster = repo_roster(store.clone(), invites(), &repo);

        roster.listed(collab(&repo), &did("did:plc:olaren"), 7);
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
        let roster = Roster::new(store.clone(), invites(), knot(), registry.clone(), host());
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
        let mut roster = member_roster(store.clone());
        roster.listed(collab(&repo), &did("did:plc:olaren"), 7);
        assert_eq!(
            collaborator_count(&store, &repo),
            0,
            "a knot cannot assert collaborators on a repo it does not host"
        );
    }

    #[test]
    fn offer_reaches_index_scoped_to_its_source_and_leaves_when_retired() {
        let index = invites();
        let repo = did("did:plc:scallop");
        let mut roster = repo_roster(store(), index.clone(), &repo);
        let member = did("did:plc:limpet");
        let collaborator = did("did:plc:olaren");

        roster.listed(offer_of("did:plc:akshay"), &member, 7_000_000);
        roster.listed(
            repo_offer_of(&repo, "did:plc:boltless"),
            &collaborator,
            9_000_000,
        );

        let offered = index.outstanding(&member);
        assert_eq!(offered.len(), 1);
        assert_eq!(offered[0].0, InviteScope::Knot(knot()));
        assert_eq!(offered[0].1.invited_by, did("did:plc:akshay"));
        assert_eq!(offered[0].1.offered_at, UnixMicros::new(7_000_000));
        assert_eq!(
            index.outstanding(&collaborator)[0].0,
            InviteScope::Repo {
                knot: knot(),
                repo: repo.clone()
            },
            "repo's offer is scoped to repo and never to knot"
        );

        roster.retire(AclKind::invite(Scope::Knot), member.clone());
        assert!(index.outstanding(&member).is_empty());
        assert_eq!(
            index.outstanding(&collaborator).len(),
            1,
            "withdrawing knot's offer leaves repo's standing"
        );
    }

    #[test]
    fn reap_drops_offer_knot_stopped_listing_and_takes_it_back_when_it_returns() {
        let index = invites();
        let mut roster = indexed_roster(index.clone());
        let stayed = did("did:plc:limpet");
        let withdrawn = did("did:plc:boltless");
        let moment = 8_000_000;
        roster.listed(offer_of("did:plc:akshay"), &stayed, 7_000_000);
        roster.listed(offer_of("did:plc:akshay"), &withdrawn, moment);

        let horizon = roster.applied();
        roster.reap(AclKind::invite(Scope::Knot), &subjects(&[&stayed]), horizon);

        assert_eq!(index.outstanding(&stayed).len(), 1);
        assert!(
            index.outstanding(&withdrawn).is_empty(),
            "knot's filtered listing wins over firehose record it no longer reports"
        );

        roster.listed(offer_of("did:plc:akshay"), &withdrawn, moment);

        assert_eq!(
            index.outstanding(&withdrawn).len(),
            1,
            "listMemberInvites hides blocked invitees, and lifting the block returns offers at timestamps they always had"
        );
    }

    #[test]
    fn listing_fetched_before_withdrawal_leaves_offer_withdrawn() {
        let index = invites();
        let mut roster = indexed_roster(index.clone());
        let invitee = did("did:plc:limpet");
        let moment = 8_000_000;
        roster.listed(offer_of("did:plc:akshay"), &invitee, moment);
        let fetched = roster.applied();
        roster.retire(AclKind::invite(Scope::Knot), invitee.clone());

        roster.apply(
            offer_of("did:plc:akshay"),
            invitee.clone(),
            UnixMicros::new(moment),
            Source::Listing(fetched),
        );

        assert!(
            index.outstanding(&invitee).is_empty(),
            "firehose delivered delete after this page was fetched, so page shows knot that has already moved on"
        );
    }

    #[test]
    fn firehose_reoffer_in_same_second_reaches_invitee() {
        let index = invites();
        let mut roster = indexed_roster(index.clone());
        let invitee = did("did:plc:limpet");
        let moment = 8_000_000;

        roster.firehosed(offer_of("did:plc:akshay"), &invitee, moment);
        roster.retire(AclKind::invite(Scope::Knot), invitee.clone());
        roster.firehosed(offer_of("did:plc:olaren"), &invitee, moment);

        let outstanding = index.outstanding(&invitee);
        assert_eq!(
            outstanding.len(),
            1,
            "knots stamp offers to the second, so withdraw and re-offer inside one second spell one cursor; firehose order settles which won"
        );
        assert_eq!(outstanding[0].1.invited_by, did("did:plc:olaren"));
    }

    #[test]
    fn offer_applied_mid_fetch_survives_snapshot_that_missed_it() {
        let index = invites();
        let mut roster = indexed_roster(index.clone());
        let listed = did("did:plc:limpet");
        let raced = did("did:plc:olaren");
        let moment = 8_000_000;

        roster.listed(offer_of("did:plc:akshay"), &listed, moment);
        let horizon = roster.applied();

        roster.firehosed(offer_of("did:plc:akshay"), &raced, moment);
        roster.reap(AclKind::invite(Scope::Knot), &subjects(&[&listed]), horizon);

        assert_eq!(
            index.outstanding(&raced).len(),
            1,
            "admins inviting two people inside one second stamp both offers alike, and the second reached bobbin after this page was fetched"
        );
    }
}
