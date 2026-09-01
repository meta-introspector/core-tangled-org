use std::collections::{HashMap, HashSet};

use bobbin_runtime::UnixMicros;
use itertools::Itertools;
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use parking_lot::RwLock;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum InviteScope {
    Knot(Did<DefaultStr>),
    Repo {
        knot: Did<DefaultStr>,
        repo: Did<DefaultStr>,
    },
}

impl InviteScope {
    pub fn knot(&self) -> &Did<DefaultStr> {
        match self {
            Self::Knot(knot) | Self::Repo { knot, .. } => knot,
        }
    }

    pub fn subject(&self) -> &Did<DefaultStr> {
        match self {
            Self::Knot(knot) => knot,
            Self::Repo { repo, .. } => repo,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Offer {
    pub invited_by: Did<DefaultStr>,
    pub offered_at: UnixMicros,
}

#[derive(Default)]
struct Held {
    offers: HashMap<Did<DefaultStr>, HashMap<InviteScope, Offer>>,
    discovered: bool,
    awaiting: HashSet<Did<DefaultStr>>,
}

#[derive(Default)]
pub struct InviteIndex(RwLock<Held>);

impl InviteIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn awaiting(&self, knot: Did<DefaultStr>) {
        self.0.write().awaiting.insert(knot);
    }

    pub fn backfilled(&self, knot: &Did<DefaultStr>) {
        self.0.write().awaiting.remove(knot);
    }

    pub fn all_knots_discovered(&self) {
        self.0.write().discovered = true;
    }

    pub fn discovered(&self) -> bool {
        self.0.read().discovered
    }

    pub fn pending(&self) -> Vec<Did<DefaultStr>> {
        self.0
            .read()
            .awaiting
            .iter()
            .sorted_by(|left, right| left.as_ref().cmp(right.as_ref()))
            .cloned()
            .collect()
    }

    pub fn offer(&self, invitee: Did<DefaultStr>, scope: InviteScope, offer: Offer) {
        self.0
            .write()
            .offers
            .entry(invitee)
            .or_default()
            .insert(scope, offer);
    }

    pub fn withdraw(&self, invitee: &Did<DefaultStr>, scope: &InviteScope) {
        let mut guard = self.0.write();
        let emptied = guard.offers.get_mut(invitee).is_some_and(|scoped| {
            scoped.remove(scope);
            scoped.is_empty()
        });
        if emptied {
            guard.offers.remove(invitee);
        }
    }

    pub fn outstanding(&self, invitee: &Did<DefaultStr>) -> Vec<(InviteScope, Offer)> {
        self.0
            .read()
            .offers
            .get(invitee)
            .into_iter()
            .flatten()
            .map(|(scope, offer)| (scope.clone(), offer.clone()))
            .sorted_by(|(left_scope, left), (right_scope, right)| {
                right.offered_at.cmp(&left.offered_at).then_with(|| {
                    left_scope
                        .subject()
                        .as_ref()
                        .cmp(right_scope.subject().as_ref())
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INVITEE: &str = "did:plc:boltless";

    fn did(s: &str) -> Did<DefaultStr> {
        Did::new_owned(s).unwrap()
    }

    fn knot_scope() -> InviteScope {
        InviteScope::Knot(did("did:web:knot.oyster.cafe"))
    }

    fn repo_scope(repo: &str) -> InviteScope {
        InviteScope::Repo {
            knot: did("did:web:knot.oyster.cafe"),
            repo: did(repo),
        }
    }

    fn offer(index: &InviteIndex, scope: InviteScope, invited_by: &str, micros: u64) {
        index.offer(
            did(INVITEE),
            scope,
            Offer {
                invited_by: did(invited_by),
                offered_at: UnixMicros::new(micros),
            },
        );
    }

    #[test]
    fn an_invitee_reads_their_outstanding_offers_newest_first() {
        let index = InviteIndex::new();
        offer(&index, knot_scope(), "did:plc:akshay", 10);
        offer(&index, repo_scope("did:plc:scallop"), "did:plc:akshay", 30);
        offer(&index, repo_scope("did:plc:limpet"), "did:plc:olaren", 20);

        let outstanding = index.outstanding(&did(INVITEE));
        assert_eq!(
            outstanding
                .iter()
                .map(|(_, offer)| offer.offered_at.raw())
                .collect::<Vec<u64>>(),
            vec![30, 20, 10]
        );
        assert_eq!(outstanding[0].0, repo_scope("did:plc:scallop"));
        assert_eq!(outstanding[0].1.invited_by, did("did:plc:akshay"));
        assert_eq!(
            outstanding[0].0.knot(),
            &did("did:web:knot.oyster.cafe"),
            "repo-scoped offer still reports knot, since pending is keyed on knot"
        );
        assert_eq!(outstanding[0].0.subject(), &did("did:plc:scallop"));
    }

    #[test]
    fn re_offer_replaces_original_and_withdrawal_clears_it() {
        let index = InviteIndex::new();
        offer(&index, knot_scope(), "did:plc:akshay", 10);
        offer(&index, knot_scope(), "did:plc:olaren", 40);

        let outstanding = index.outstanding(&did(INVITEE));
        assert_eq!(outstanding.len(), 1);
        assert_eq!(outstanding[0].1.invited_by, did("did:plc:olaren"));
        assert_eq!(outstanding[0].1.offered_at, UnixMicros::new(40));

        index.withdraw(&did(INVITEE), &knot_scope());
        assert!(index.outstanding(&did(INVITEE)).is_empty());
    }

    #[test]
    fn knot_stays_pending_from_discovery_until_backfill_finishes() {
        let index = InviteIndex::new();
        assert!(
            !index.discovered(),
            "index still to read its first knot can't say which knots it is missing"
        );

        index.awaiting(did("did:web:knot.oyster.cafe"));
        index.awaiting(did("did:web:knot.nel.pet"));
        index.all_knots_discovered();
        assert!(index.discovered());
        assert_eq!(
            index.pending(),
            vec![did("did:web:knot.nel.pet"), did("did:web:knot.oyster.cafe")]
        );

        index.backfilled(&did("did:web:knot.nel.pet"));
        assert_eq!(
            index.pending(),
            vec![did("did:web:knot.oyster.cafe")],
            "one knot mid-backfill affects its own offers only"
        );

        index.backfilled(&did("did:web:knot.oyster.cafe"));
        assert!(index.pending().is_empty());

        index.awaiting(did("did:web:knot.late.pet"));
        assert_eq!(
            index.pending(),
            vec![did("did:web:knot.late.pet")],
            "knot registered after replay is pending on its own"
        );
    }
}
