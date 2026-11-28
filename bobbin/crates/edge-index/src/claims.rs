//! Claim state for repo manifests, which only become visible once the declared owner confirms them.
//!
//! - manifest `at://R/org.tangled.repo.manifest/self` declaring `(owner, slug)` is claimed while
//!   `at://owner/org.tangled.repo.declaration/slug` points back at R.
//!
//! Records are stored regardless of claim state. Every write returns the edge rewrites the caller must apply to the
//! `EdgeStore`: a claimed source gets its candidate edges, an unclaimed one gets none.

use std::collections::HashMap;
use std::collections::hash_map::{Entry, RandomState};
use std::sync::{Arc, LazyLock};

use bobbin_types::edges::{Edge, REPO_SOURCE_EDGE_KIND};
use bobbin_types::ids::{SubjectRef, nsid_static};
use hashbrown::Equivalent;
use jacquard_common::DefaultStr;
use jacquard_common::IntoStatic;
use jacquard_common::types::did::Did;
use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::string::{AtUri, Nsid};
use parking_lot::Mutex;

const MANIFEST: &str = "org.tangled.repo.manifest";
const DECLARATION: &str = "org.tangled.repo.declaration";

type Ident = (Did<DefaultStr>, String);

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

type ClaimIdent = (Did<DefaultStr>, DefaultStr);

#[derive(Hash)]
struct IdentRef<'a>((&'a str, &'a str));

impl Equivalent<Arc<ClaimIdent>> for IdentRef<'_> {
    fn equivalent(&self, key: &Arc<ClaimIdent>) -> bool {
        self.0 == (key.0.as_str(), key.1.as_str())
    }
}

struct Manifest {
    source: Option<Box<AtUri<DefaultStr>>>,
    ident: Arc<ClaimIdent>,
    candidates: Candidates,
}

fn manifest_override<'a>(
    source: &'a AtUri<DefaultStr>,
    repo: &str,
) -> Option<&'a AtUri<DefaultStr>> {
    let canonical = source
        .as_str()
        .strip_prefix("at://")
        .and_then(|s| s.strip_suffix("/org.tangled.repo.manifest/self"))
        == Some(repo);
    (!canonical).then_some(source)
}

impl Manifest {
    fn source(&self, repo: &Did<DefaultStr>) -> AtUri<DefaultStr> {
        match &self.source {
            Some(source) => (**source).clone(),
            None => {
                AtUri::from_parts_owned(repo, MANIFEST, "self").expect("canonical manifest URI")
            }
        }
    }
}

enum Candidates {
    Manifest {
        sort_micros: u64,
        upstream: Option<Box<Did<DefaultStr>>>,
    },
    Other(Box<[Edge]>),
}

impl Candidates {
    fn pack(source: &AtUri<DefaultStr>, owner: &Did<DefaultStr>, edges: Vec<Edge>) -> Self {
        Self::projection(source, owner, &edges)
            .unwrap_or_else(|| Self::Other(edges.into_boxed_slice()))
    }

    fn projection(
        source: &AtUri<DefaultStr>,
        owner: &Did<DefaultStr>,
        edges: &[Edge],
    ) -> Option<Self> {
        let [primary, tail @ .., global] = edges else {
            return None;
        };
        let sort_micros = primary.sort_micros;
        if primary.kind.as_str() != MANIFEST
            || primary.subject.as_did() != Some(owner)
            || &primary.source != source
            || global.kind.as_str() != MANIFEST
            || global.subject != SubjectRef::Global
            || &global.source != source
            || global.sort_micros != sort_micros
        {
            return None;
        }
        let upstream = match tail {
            [] => None,
            [edge]
                if edge.kind.as_str() == REPO_SOURCE_EDGE_KIND
                    && &edge.source == source
                    && edge.sort_micros == sort_micros =>
            {
                Some(Box::new(edge.subject.as_did()?.clone()))
            }
            _ => return None,
        };
        Some(Self::Manifest {
            sort_micros,
            upstream,
        })
    }

    fn edges(&self, source: &AtUri<DefaultStr>, owner: &Did<DefaultStr>) -> Vec<Edge> {
        static MANIFEST_KIND: LazyLock<Nsid<DefaultStr>> = LazyLock::new(|| nsid_static(MANIFEST));
        static UPSTREAM_KIND: LazyLock<Nsid<DefaultStr>> =
            LazyLock::new(|| nsid_static(REPO_SOURCE_EDGE_KIND));

        match self {
            Self::Other(edges) => edges.to_vec(),
            Self::Manifest {
                sort_micros,
                upstream,
            } => {
                let edge = |kind: &Nsid<DefaultStr>, subject| Edge {
                    kind: kind.clone(),
                    subject,
                    source: source.clone(),
                    sort_micros: *sort_micros,
                };
                let mut edges = Vec::with_capacity(2 + usize::from(upstream.is_some()));
                edges.push(edge(&MANIFEST_KIND, SubjectRef::Did(owner.clone())));
                if let Some(upstream) = upstream {
                    edges.push(edge(&UPSTREAM_KIND, SubjectRef::Did((**upstream).clone())));
                }
                edges.push(edge(&MANIFEST_KIND, SubjectRef::Global));
                edges
            }
        }
    }
}

#[derive(Default)]
struct RepoClaims {
    manifest: Option<Manifest>,
    // keep transition history after deleting the manifest
    last_claimed: Option<Arc<ClaimIdent>>,
}

#[derive(Default)]
struct Inner {
    repos: HashMap<Did<DefaultStr>, RepoClaims>,
    declarations: hashbrown::HashMap<Arc<ClaimIdent>, Did<DefaultStr>, RandomState>,
}

#[derive(Default)]
pub struct ClaimIndex {
    inner: Mutex<Inner>,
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
        let source_override = manifest_override(source, repo.as_str());
        let candidates = Candidates::pack(source, owner, edges);
        let slug = name.to_lowercase();
        let key = IdentRef((owner.as_str(), &slug));
        let mut inner = self.inner.lock();
        let ident = inner
            .declarations
            .get_key_value(&key)
            .map(|(ident, _)| ident.clone());
        let repo = repo.into_static();
        let row = inner.repos.entry(repo.clone()).or_default();
        let ident = ident
            .or_else(|| {
                row.last_claimed
                    .as_ref()
                    .filter(|last| key.equivalent(last))
                    .cloned()
            })
            .unwrap_or_else(|| Arc::new((owner.clone(), slug.into())));
        let mut delta = ClaimDelta::default();
        if let Some(previous) = &row.manifest
            && previous.source.as_deref() != source_override
        {
            delta.rewrites.push(Rewrite {
                source: previous.source(&repo),
                edges: Vec::new(),
            });
        }
        row.manifest = Some(Manifest {
            source: source_override.cloned().map(Box::new),
            ident,
            candidates,
        });
        inner.recheck_repo(&repo, Some(source), &mut delta);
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
        let key = IdentRef((owner.as_str(), rkey.as_ref()));
        let previous = if let Some(current) = inner.declarations.get_mut(&key) {
            Some(std::mem::replace(current, repo.clone()))
        } else {
            let ident = inner
                .manifest(repo)
                .map(|m| &m.ident)
                .filter(|ident| key.equivalent(ident))
                .cloned()
                .unwrap_or_else(|| Arc::new((owner.into_static(), rkey.as_ref().into())));
            inner.declarations.insert(ident, repo.clone());
            None
        };
        let mut delta = ClaimDelta::default();
        if let Some(prev) = previous.filter(|p| p != repo) {
            inner.recheck_repo(&prev, None, &mut delta);
        }
        inner.recheck_repo(repo, None, &mut delta);
        delta
    }

    pub fn declarations_by_owner(&self, did: &Did<DefaultStr>) -> Vec<AtUri<DefaultStr>> {
        self.inner
            .lock()
            .declarations
            .keys()
            .filter(|ident| &ident.0 == did)
            .map(|ident| {
                AtUri::from_parts_owned(did, DECLARATION, &ident.1)
                    .expect("validated did and declaration key")
            })
            .collect()
    }

    pub fn delete(&self, source: &AtUri<DefaultStr>) -> ClaimDelta {
        let (AtIdentifier::Did(authority), Some(collection), Some(rkey)) =
            (source.authority(), source.collection(), source.rkey())
        else {
            return ClaimDelta::default();
        };
        let mut inner = self.inner.lock();
        let mut delta = ClaimDelta::default();
        match collection.as_ref() {
            MANIFEST => {
                if let Entry::Occupied(mut entry) = inner.repos.entry(authority.into_static()) {
                    let source_override = manifest_override(source, entry.key().as_str());
                    if let Some(m) = entry
                        .get_mut()
                        .manifest
                        .take_if(|m| m.source.as_deref() == source_override)
                    {
                        delta.rewrites.push(Rewrite {
                            source: m.source(entry.key()),
                            edges: Vec::new(),
                        });
                    }
                    if entry.get().manifest.is_none() && entry.get().last_claimed.is_none() {
                        entry.remove();
                    }
                }
            }
            DECLARATION => {
                let key = IdentRef((authority.as_str(), rkey.as_ref()));
                if let Some(repo) = inner.declarations.remove(&key) {
                    inner.recheck_repo(&repo, None, &mut delta);
                }
            }
            _ => {}
        }
        delta
    }

    /// Claimed `(owner, slug)` of repo R.
    pub fn repo(&self, repo: &Did<DefaultStr>) -> Option<Ident> {
        let inner = self.inner.lock();
        let manifest = inner.manifest(repo)?;
        (inner.declarations.get(&manifest.ident) == Some(repo))
            .then(|| owned_ident(&manifest.ident))
    }

    pub fn repo_by_name(&self, owner: &Did<DefaultStr>, slug: &str) -> Option<Did<DefaultStr>> {
        let inner = self.inner.lock();
        let key = IdentRef((owner.as_str(), slug));
        let repo = inner.declarations.get(&key)?;
        key.equivalent(&inner.manifest(repo)?.ident)
            .then(|| repo.clone())
    }

    pub fn is_claimed(&self, source: &AtUri<DefaultStr>) -> bool {
        let inner = self.inner.lock();
        match (source.authority(), source.collection()) {
            (AtIdentifier::Did(repo), Some(collection)) if collection.as_ref() == MANIFEST => {
                let repo = repo.into_static();
                inner.manifest(&repo).is_some_and(|m| {
                    m.source.as_deref() == manifest_override(source, repo.as_str())
                        && inner.declarations.get(&m.ident) == Some(&repo)
                })
            }
            _ => false,
        }
    }
}

fn owned_ident(ident: &ClaimIdent) -> Ident {
    (ident.0.clone(), ident.1.as_str().to_owned())
}

impl Inner {
    fn manifest(&self, repo: &Did<DefaultStr>) -> Option<&Manifest> {
        self.repos.get(repo)?.manifest.as_ref()
    }

    fn recheck_repo(
        &mut self,
        repo: &Did<DefaultStr>,
        source: Option<&AtUri<DefaultStr>>,
        delta: &mut ClaimDelta,
    ) {
        let Some(row) = self.repos.get_mut(repo) else {
            return;
        };
        let Some(m) = &row.manifest else {
            return;
        };
        let claimed = self.declarations.get(&m.ident) == Some(repo);
        let source = source.cloned().unwrap_or_else(|| m.source(repo));
        let edges = if claimed {
            m.candidates.edges(&source, &m.ident.0)
        } else {
            Vec::new()
        };
        delta.rewrites.push(Rewrite { source, edges });
        if claimed && row.last_claimed.as_ref() != Some(&m.ident) {
            let previous = row.last_claimed.replace(m.ident.clone());
            let (owner, slug) = owned_ident(&m.ident);
            delta.transitions.push(RepoTransition {
                repo: repo.clone(),
                owner,
                slug,
                previous: previous.as_deref().map(owned_ident),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::{at, did};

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

    #[test]
    fn replacing_manifest_uri_retires_only_the_previous_source() {
        let idx = ClaimIndex::new();
        let canonical = manifest_uri(R);
        let custom = at(&format!("at://{R}/{MANIFEST}/custom"));
        idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R));
        idx.upsert_manifest(&custom, &did(ALICE), "foo", edge(&custom, ALICE));
        let delta = idx.upsert_manifest(&canonical, &did(ALICE), "foo", edge(&canonical, ALICE));
        assert_eq!(
            delta.rewrites,
            vec![
                rewrite(&custom, vec![]),
                rewrite(&canonical, edge(&canonical, ALICE))
            ]
        );
        assert!(!idx.is_claimed(&custom));
        assert!(idx.delete(&custom).rewrites.is_empty());
        assert!(idx.is_claimed(&canonical));
    }

    #[test]
    fn candidate_projection_preserves_order_and_times() {
        for upstream in [None, Some(did(R2))] {
            let idx = ClaimIndex::new();
            let source = manifest_uri(R);
            let owner = did(ALICE);
            let e = |kind, subject| Edge {
                kind: nsid_static(kind),
                subject,
                source: source.clone(),
                sort_micros: 123456,
            };
            let mut edges = vec![e(MANIFEST, SubjectRef::Did(owner.clone()))];
            if let Some(upstream) = upstream {
                edges.push(e(REPO_SOURCE_EDGE_KIND, SubjectRef::Did(upstream)));
            }
            edges.push(e(MANIFEST, SubjectRef::Global));
            assert!(matches!(
                Candidates::pack(&source, &owner, edges.clone()),
                Candidates::Manifest { .. }
            ));
            idx.upsert_manifest(&source, &owner, "foo", edges.clone());
            let delta = idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R));
            assert_eq!(delta.rewrites, vec![rewrite(&source, edges)]);
        }
    }

    #[test]
    fn noncanonical_source_and_candidates_are_preserved() {
        let idx = ClaimIndex::new();
        let m = at(&format!("at://{R}/{MANIFEST}/custom#/fragment"));
        let candidates = edge(&manifest_uri(R2), ALICE);
        idx.upsert_manifest(&m, &did(ALICE), "foo", candidates.clone());
        let d = idx.upsert_declaration(&decl_uri(ALICE, "foo"), &did(R));
        assert_eq!(d.rewrites, vec![rewrite(&m, candidates)]);
        assert_eq!(idx.delete(&m).rewrites, vec![rewrite(&m, Vec::new())]);
        let d = idx.upsert_manifest(&m, &did(ALICE), "foo", Vec::new());
        assert_eq!(d.rewrites, vec![rewrite(&m, Vec::new())]);
        assert!(d.transitions.is_empty());
    }
}
