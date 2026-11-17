//! Claim state for repo manifests, which only become visible once the declared owner confirms them.
//!
//! - manifest `at://R/org.tangled.repo.manifest/self` declaring `(owner, slug)` is claimed while
//!   `at://owner/org.tangled.repo.declaration/slug` points back at R.
//!
//! Records are stored regardless of claim state. Every write returns the edge rewrites the caller must apply to the
//! `EdgeStore`: a claimed source gets its candidate edges, an unclaimed one gets none.

use std::collections::{HashMap, HashSet};

use bobbin_types::edges::Edge;
use jacquard_common::DefaultStr;
use jacquard_common::IntoStatic;
use jacquard_common::types::did::Did;
use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::string::AtUri;
use parking_lot::Mutex;

const MANIFEST: &str = "org.tangled.repo.manifest";
const DECLARATION: &str = "org.tangled.repo.declaration";
const MEMBER: &str = "org.tangled.graph.member";
const MEMBERSHIP: &str = "org.tangled.graph.membership";

type Ident = (Did<DefaultStr>, String);
type Pair = (Did<DefaultStr>, Did<DefaultStr>);

#[derive(Debug, Default)]
pub struct ClaimDelta {
    pub rewrites: Vec<Rewrite>,
    pub transitions: Vec<RepoTransition>,
}

/// Replace all edges of `source` with `edges` (empty when unclaimed).
#[derive(Debug, Clone, PartialEq)]
pub struct Rewrite {
    pub source: AtUri<DefaultStr>,
    pub edges: Vec<Edge>,
}

/// A repo became claimed under an identity it was never claimed under before.
/// `previous` is `None` the first time, else the last claimed `(owner, slug)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoTransition {
    pub repo: Did<DefaultStr>,
    pub owner: Did<DefaultStr>,
    pub slug: String,
    pub previous: Option<Ident>,
}

struct Manifest {
    source: AtUri<DefaultStr>,
    ident: Ident,
    edges: Vec<Edge>,
}

#[derive(Default)]
struct Inner {
    manifests: HashMap<Did<DefaultStr>, Manifest>,
    declarations: HashMap<Ident, Did<DefaultStr>>,
    last_claimed: HashMap<Did<DefaultStr>, Ident>,
}

struct Grant {
    source: AtUri<DefaultStr>,
    edges: Vec<Edge>,
}

#[derive(Default)]
struct Memberships {
    grants: HashMap<Pair, Grant>,
    accepted: HashSet<Pair>,
}

#[derive(Default)]
pub struct ClaimIndex {
    inner: Mutex<Inner>,
    memberships: Mutex<Memberships>,
}

impl ClaimIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert_manifest(
        &self,
        source: &AtUri<DefaultStr>,
        owner: &Did<DefaultStr>,
        name: &str,
        edges: Vec<Edge>,
    ) -> ClaimDelta {
        let AtIdentifier::Did(repo) = source.authority() else {
            return ClaimDelta::default();
        };
        let repo = repo.into_static();
        let mut inner = self.inner.lock();
        let ident = (owner.clone(), name.to_lowercase());
        inner.manifests.insert(
            repo.clone(),
            Manifest {
                source: source.clone(),
                ident,
                edges,
            },
        );
        let mut delta = ClaimDelta::default();
        inner.recheck_repo(&repo, &mut delta);
        delta
    }

    pub fn upsert_declaration(
        &self,
        source: &AtUri<DefaultStr>,
        repo: &Did<DefaultStr>,
    ) -> ClaimDelta {
        let (AtIdentifier::Did(owner), Some(rkey)) = (source.authority(), source.rkey()) else {
            return ClaimDelta::default();
        };
        let mut inner = self.inner.lock();
        let key = (owner.into_static(), rkey.as_ref().to_owned());
        let previous = inner.declarations.insert(key, repo.clone());
        let mut delta = ClaimDelta::default();
        if let Some(prev) = previous.filter(|p| p != repo) {
            inner.recheck_repo(&prev, &mut delta);
        }
        inner.recheck_repo(repo, &mut delta);
        delta
    }

    pub fn upsert_member(&self, source: &AtUri<DefaultStr>, edges: Vec<Edge>) -> ClaimDelta {
        let Some((org, member)) = pair_of(source) else {
            return ClaimDelta::default();
        };
        let mut memberships = self.memberships.lock();
        let pair = (org, member);
        let accepted = memberships.accepted.contains(&pair);
        memberships.grants.insert(
            pair,
            Grant {
                source: source.clone(),
                edges: edges.clone(),
            },
        );
        ClaimDelta {
            rewrites: vec![Rewrite {
                source: source.clone(),
                edges: if accepted { edges } else { Vec::new() },
            }],
            transitions: Vec::new(),
        }
    }

    pub fn upsert_membership(&self, source: &AtUri<DefaultStr>) -> ClaimDelta {
        let Some((member, org)) = pair_of(source) else {
            return ClaimDelta::default();
        };
        let mut memberships = self.memberships.lock();
        let pair = (org, member);
        let rewrites = memberships
            .grants
            .get(&pair)
            .map(|grant| Rewrite {
                source: grant.source.clone(),
                edges: grant.edges.clone(),
            })
            .into_iter()
            .collect();
        memberships.accepted.insert(pair);
        ClaimDelta {
            rewrites,
            transitions: Vec::new(),
        }
    }

    pub fn delete(&self, source: &AtUri<DefaultStr>) -> ClaimDelta {
        let (AtIdentifier::Did(authority), Some(collection), Some(rkey)) =
            (source.authority(), source.collection(), source.rkey())
        else {
            return ClaimDelta::default();
        };
        let authority = authority.into_static();
        let mut inner = self.inner.lock();
        let mut delta = ClaimDelta::default();
        match collection.as_ref() {
            MANIFEST => {
                if let Some(m) = inner.manifests.remove(&authority) {
                    delta.rewrites.push(Rewrite {
                        source: m.source,
                        edges: Vec::new(),
                    });
                }
            }
            DECLARATION => {
                let key = (authority, rkey.as_ref().to_owned());
                if let Some(repo) = inner.declarations.remove(&key) {
                    inner.recheck_repo(&repo, &mut delta);
                }
            }
            MEMBER | MEMBERSHIP => {
                let Ok(other) = Did::new_owned(rkey.as_ref()) else {
                    return delta;
                };
                let mut memberships = self.memberships.lock();
                let granted = if collection.as_ref() == MEMBER {
                    memberships
                        .grants
                        .remove(&(authority, other))
                        .map(|grant| grant.source)
                } else {
                    let pair = (other, authority);
                    memberships.accepted.remove(&pair);
                    memberships
                        .grants
                        .get(&pair)
                        .map(|grant| grant.source.clone())
                };
                delta.rewrites.extend(granted.map(|source| Rewrite {
                    source,
                    edges: Vec::new(),
                }));
            }
            _ => {}
        }
        delta
    }

    /// Claimed `(owner, slug)` of repo R.
    pub fn repo(&self, repo: &Did<DefaultStr>) -> Option<Ident> {
        let inner = self.inner.lock();
        let manifest = inner.manifests.get(repo)?;
        (inner.declarations.get(&manifest.ident) == Some(repo)).then(|| manifest.ident.clone())
    }

    pub fn repo_by_name(&self, owner: &Did<DefaultStr>, slug: &str) -> Option<Did<DefaultStr>> {
        let inner = self.inner.lock();
        let repo = inner.declarations.get(&(owner.clone(), slug.to_owned()))?;
        inner.manifest_claimed(repo).then(|| repo.clone())
    }

    pub fn is_claimed(&self, source: &AtUri<DefaultStr>) -> bool {
        let inner = self.inner.lock();
        match (source.authority(), source.collection()) {
            (AtIdentifier::Did(repo), Some(collection)) if collection.as_ref() == MANIFEST => {
                inner.manifest_claimed(&repo.into_static())
            }
            _ => false,
        }
    }
}

fn pair_of(source: &AtUri<DefaultStr>) -> Option<Pair> {
    let (AtIdentifier::Did(authority), Some(rkey)) = (source.authority(), source.rkey()) else {
        return None;
    };
    let other = Did::new_owned(rkey.as_ref()).ok()?;
    Some((authority.into_static(), other))
}

impl Inner {
    fn manifest_claimed(&self, repo: &Did<DefaultStr>) -> bool {
        self.manifests
            .get(repo)
            .is_some_and(|m| self.declarations.get(&m.ident).is_some_and(|r| r == repo))
    }

    fn recheck_repo(&mut self, repo: &Did<DefaultStr>, delta: &mut ClaimDelta) {
        let claimed = self.manifest_claimed(repo);
        let Some(m) = self.manifests.get(repo) else {
            return;
        };
        delta.rewrites.push(Rewrite {
            source: m.source.clone(),
            edges: if claimed { m.edges.clone() } else { Vec::new() },
        });
        if !claimed {
            return;
        }
        let ident = m.ident.clone();
        let previous = self.last_claimed.insert(repo.clone(), ident.clone());
        if previous.as_ref() != Some(&ident) {
            delta.transitions.push(RepoTransition {
                repo: repo.clone(),
                owner: ident.0,
                slug: ident.1,
                previous,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::{at, did};
    use bobbin_types::ids::SubjectRef;
    use jacquard_common::types::did::Did;
    use jacquard_common::types::string::Nsid;

    const R: &str = "did:plc:repo";
    const R2: &str = "did:plc:repo2";
    const ALICE: &str = "did:plc:alice";
    const BOB: &str = "did:plc:bob";

    fn manifest_uri(repo: &str) -> AtUri<DefaultStr> {
        at(&format!("at://{repo}/{MANIFEST}/self"))
    }

    fn decl_uri(owner: &str, slug: &str) -> AtUri<DefaultStr> {
        at(&format!("at://{owner}/{DECLARATION}/{slug}"))
    }

    fn edge(source: &AtUri<DefaultStr>, subject: &str) -> Vec<Edge> {
        vec![Edge {
            kind: Nsid::new_owned("org.tangled.test").unwrap(),
            subject: SubjectRef::Did(Did::new_owned(subject).unwrap()),
            source: source.clone(),
            sort_micros: 0,
        }]
    }

    fn rewrite(source: &AtUri<DefaultStr>, edges: Vec<Edge>) -> Rewrite {
        Rewrite {
            source: source.clone(),
            edges,
        }
    }

    #[test]
    fn manifest_then_declaration() {
        let idx = ClaimIndex::new();
        let m = manifest_uri(R);
        let d = idx.upsert_manifest(&m, &did(ALICE), "foo", edge(&m, ALICE));
        assert_eq!(d.rewrites, vec![rewrite(&m, vec![])]);
        assert!(idx.repo(&did(R)).is_none());

        let d = idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R));
        assert_eq!(d.rewrites, vec![rewrite(&m, edge(&m, ALICE))]);
        assert_eq!(d.transitions[0].previous, None);
        assert_eq!(idx.repo(&did(R)), Some((did(ALICE), "foo".into())));
        assert_eq!(idx.repo_by_name(&did(ALICE), "foo"), Some(did(R)));
        assert!(idx.is_claimed(&m));
    }

    #[test]
    fn manifest_name_is_claimed_by_its_lowercase_slug() {
        let idx = ClaimIndex::new();
        let m = manifest_uri(R);
        idx.upsert_manifest(&m, &did(ALICE), "Foo", edge(&m, ALICE));
        idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R));
        assert_eq!(idx.repo(&did(R)), Some((did(ALICE), "foo".into())));
        assert!(idx.is_claimed(&m));
    }

    #[test]
    fn declaration_then_manifest() {
        let idx = ClaimIndex::new();
        let m = manifest_uri(R);
        let d = idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R));
        assert!(d.rewrites.is_empty());
        let d = idx.upsert_manifest(&m, &did(ALICE), "foo", edge(&m, ALICE));
        assert_eq!(d.rewrites, vec![rewrite(&m, edge(&m, ALICE))]);
        assert_eq!(d.transitions.len(), 1);
    }

    #[test]
    fn repointed_declaration_unclaims_old_repo() {
        let idx = ClaimIndex::new();
        let (m1, m2) = (manifest_uri(R), manifest_uri(R2));
        idx.upsert_manifest(&m1, &did(ALICE), "foo", edge(&m1, ALICE));
        idx.upsert_manifest(&m2, &did(ALICE), "foo", edge(&m2, ALICE));
        idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R));
        let d = idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R2));
        assert_eq!(
            d.rewrites,
            vec![rewrite(&m1, vec![]), rewrite(&m2, edge(&m2, ALICE))]
        );
        assert!(idx.repo(&did(R)).is_none());
        assert_eq!(idx.repo_by_name(&did(ALICE), "foo"), Some(did(R2)));
    }

    #[test]
    fn rename_unclaims_until_new_declaration() {
        let idx = ClaimIndex::new();
        let m = manifest_uri(R);
        idx.upsert_manifest(&m, &did(ALICE), "foo", edge(&m, ALICE));
        idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R));

        let d = idx.upsert_manifest(&m, &did(BOB), "bar", edge(&m, BOB));
        assert_eq!(d.rewrites, vec![rewrite(&m, vec![])]);
        assert!(d.transitions.is_empty());
        assert!(idx.repo_by_name(&did(ALICE), "foo").is_none());

        let d = idx.upsert_declaration(&decl_uri(BOB, "bar"), &did(R));
        assert_eq!(d.rewrites, vec![rewrite(&m, edge(&m, BOB))]);
        assert_eq!(
            d.transitions,
            vec![RepoTransition {
                repo: did(R),
                owner: did(BOB),
                slug: "bar".into(),
                previous: Some((did(ALICE), "foo".into())),
            }]
        );

        // stale declaration going away only re-asserts the current edges
        let d = idx.delete(&decl_uri(ALICE, "foo"));
        assert_eq!(d.rewrites, vec![rewrite(&m, edge(&m, BOB))]);
        assert!(d.transitions.is_empty());
        assert!(idx.is_claimed(&m));
    }

    #[test]
    fn reclaim_under_same_identity_is_not_a_transition() {
        let idx = ClaimIndex::new();
        let m = manifest_uri(R);
        idx.upsert_manifest(&m, &did(ALICE), "foo", edge(&m, ALICE));
        idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R));
        idx.delete(&decl_uri(ALICE, "foo"));
        let d = idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R));
        assert!(d.transitions.is_empty());
        assert!(idx.is_claimed(&m));
    }

    const ORG: &str = "did:plc:org";

    fn member_uri(org: &str, member: &str) -> AtUri<DefaultStr> {
        at(&format!("at://{org}/{MEMBER}/{member}"))
    }

    fn membership_uri(member: &str, org: &str) -> AtUri<DefaultStr> {
        at(&format!("at://{member}/{MEMBERSHIP}/{org}"))
    }

    #[test]
    fn member_then_membership() {
        let idx = ClaimIndex::new();
        let m = member_uri(ORG, ALICE);
        let d = idx.upsert_member(&m, edge(&m, ORG));
        assert_eq!(d.rewrites, vec![rewrite(&m, vec![])]);
        let d = idx.upsert_membership(&membership_uri(ALICE, ORG));
        assert_eq!(d.rewrites, vec![rewrite(&m, edge(&m, ORG))]);
    }

    #[test]
    fn membership_then_member() {
        let idx = ClaimIndex::new();
        let d = idx.upsert_membership(&membership_uri(ALICE, ORG));
        assert!(d.rewrites.is_empty());
        let m = member_uri(ORG, ALICE);
        let d = idx.upsert_member(&m, edge(&m, ORG));
        assert_eq!(d.rewrites, vec![rewrite(&m, edge(&m, ORG))]);
    }

    #[test]
    fn membership_for_another_org_does_not_accept() {
        let idx = ClaimIndex::new();
        idx.upsert_membership(&membership_uri(ALICE, "did:plc:other"));
        let m = member_uri(ORG, ALICE);
        let d = idx.upsert_member(&m, edge(&m, ORG));
        assert_eq!(d.rewrites, vec![rewrite(&m, vec![])]);
    }

    #[test]
    fn membership_delete_clears_member_edges() {
        let idx = ClaimIndex::new();
        let m = member_uri(ORG, ALICE);
        idx.upsert_member(&m, edge(&m, ORG));
        idx.upsert_membership(&membership_uri(ALICE, ORG));
        let d = idx.delete(&membership_uri(ALICE, ORG));
        assert_eq!(d.rewrites, vec![rewrite(&m, vec![])]);
        let d = idx.upsert_membership(&membership_uri(ALICE, ORG));
        assert_eq!(d.rewrites, vec![rewrite(&m, edge(&m, ORG))]);
    }

    #[test]
    fn member_delete_forgets_the_grant() {
        let idx = ClaimIndex::new();
        let m = member_uri(ORG, ALICE);
        idx.upsert_member(&m, edge(&m, ORG));
        idx.upsert_membership(&membership_uri(ALICE, ORG));
        let d = idx.delete(&m);
        assert_eq!(d.rewrites, vec![rewrite(&m, vec![])]);
        let d = idx.upsert_membership(&membership_uri(ALICE, ORG));
        assert!(d.rewrites.is_empty());
    }

    #[test]
    fn member_with_a_non_did_rkey_is_ignored() {
        let idx = ClaimIndex::new();
        let m = at(&format!("at://{ORG}/{MEMBER}/self"));
        assert!(idx.upsert_member(&m, edge(&m, ORG)).rewrites.is_empty());
    }

    #[test]
    fn manifest_delete_clears_edges() {
        let idx = ClaimIndex::new();
        let m = manifest_uri(R);
        idx.upsert_manifest(&m, &did(ALICE), "foo", edge(&m, ALICE));
        idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R));
        let d = idx.delete(&m);
        assert_eq!(d.rewrites, vec![rewrite(&m, vec![])]);
        assert!(idx.repo(&did(R)).is_none());
        assert!(idx.repo_by_name(&did(ALICE), "foo").is_none());
    }
}
