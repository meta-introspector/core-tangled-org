use knot_cobs::StoredManifest;
use knot_types::{OwnerDid, RepoDid, RepoRkey};
use scc::hash_map::Entry;

type Declaration = (OwnerDid, RepoRkey);

#[derive(Default)]
pub(crate) struct DeclaredIndex {
    by_name: scc::HashMap<Declaration, RepoDid>,
    by_repo: scc::HashMap<RepoDid, Option<Declaration>>,
}

fn declaration(manifest: &StoredManifest) -> Option<Declaration> {
    let declared = &manifest.declaration;
    let slug = RepoRkey::from_repo_name(&declared.name).ok()?;
    Some((declared.owner.clone(), slug))
}

impl DeclaredIndex {
    pub(crate) fn lookup(&self, owner: &OwnerDid, slug: &RepoRkey) -> Option<RepoDid> {
        self.by_name
            .read_sync(&(owner.clone(), slug.clone()), |_, repo| repo.clone())
    }

    pub(crate) fn set(&self, repo: &RepoDid, manifest: &StoredManifest) {
        let next = declaration(manifest);
        let entry = self.by_repo.entry_sync(repo.clone());
        if let Entry::Occupied(held) = &entry
            && let Some(previous) = held.get()
        {
            self.by_name
                .remove_if_sync(previous, |holder| &*holder == repo);
        }
        if let Some(next) = &next {
            self.by_name.upsert_sync(next.clone(), repo.clone());
        }
        entry.insert_entry(next);
    }

    pub(crate) fn forget(&self, repo: &RepoDid) {
        if let Some((_, Some(previous))) = self.by_repo.remove_sync(repo) {
            self.by_name
                .remove_if_sync(&previous, |holder| &*holder == repo);
        }
    }

    pub(crate) fn warm(&self, repo: &RepoDid, manifest: Option<&StoredManifest>) {
        if let Entry::Vacant(entry) = self.by_repo.entry_sync(repo.clone()) {
            let next = manifest.and_then(declaration);
            if let Some(next) = &next {
                self.by_name.upsert_sync(next.clone(), repo.clone());
            }
            entry.insert_entry(next);
        }
    }
}
