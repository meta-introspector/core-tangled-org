use std::sync::Arc;

use knot_cob::CobStore;
use knot_git::{Layout, Repo};
use knot_resource::StructureBytes;
use knot_types::{
    AccountDid, CobId, LabelKey, RecordAddress, RecordCollection, RepoDid, SubjectNumber, TypeName,
};

use crate::generation::Generations;
use crate::intern::{Interner, RepoKey};
use crate::social::{self, SocialEntry, SocialGuard, SocialProjection};
use crate::{Changed, IndexError, Resolved, changed};

#[derive(Clone)]
pub struct SocialIndex {
    interner: Interner,
    layout: Layout,
    projection: Arc<SocialProjection>,
    generations: Arc<Generations>,
}

impl SocialIndex {
    pub(crate) fn new(
        interner: Interner,
        layout: Layout,
        projection: Arc<SocialProjection>,
        generations: Arc<Generations>,
    ) -> Self {
        Self {
            interner,
            layout,
            projection,
            generations,
        }
    }

    pub fn for_repo<'a>(&'a self, repo: &'a RepoDid) -> SocialView<'a> {
        SocialView {
            interner: &self.interner,
            layout: &self.layout,
            projection: &self.projection,
            generations: &self.generations,
            repo,
        }
    }
}

pub struct SocialView<'a> {
    interner: &'a Interner,
    layout: &'a Layout,
    projection: &'a SocialProjection,
    generations: &'a Generations,
    repo: &'a RepoDid,
}

impl<'a> SocialView<'a> {
    pub fn repo(&self) -> &'a RepoDid {
        self.repo
    }

    fn open(&self) -> Result<(Repo, RepoKey), IndexError> {
        let git = self.layout.open(self.repo)?;
        Ok((git, self.interner.intern_repo(self.repo)))
    }

    pub fn ensure(&self) -> Result<(), IndexError> {
        if self.projection.is_materialized(self.interner, self.repo) {
            return Ok(());
        }
        let (git, repo_key) = self.open()?;
        if self
            .projection
            .ensure_repo(self.interner, &CobStore::new(&git), repo_key)?
        {
            changed(self.generations, Changed::Social);
        }
        Ok(())
    }

    pub fn guard(&self) -> Result<SocialGuard<'a>, IndexError> {
        let guard = self.projection.guard(self.interner.intern_repo(self.repo));
        self.ensure().map(|()| guard)
    }

    pub fn refresh(&self) -> Result<(), IndexError> {
        let (git, repo_key) = self.open()?;
        self.projection
            .refresh_repo(self.interner, &CobStore::new(&git), repo_key)
            .inspect(|()| changed(self.generations, Changed::Social))
    }

    pub fn refresh_object(&self, type_name: &TypeName, object: CobId) -> Result<(), IndexError> {
        let (git, repo_key) = self.open()?;
        self.projection
            .refresh_object(
                self.interner,
                &CobStore::new(&git),
                repo_key,
                type_name,
                object,
            )
            .inspect(|()| changed(self.generations, Changed::Social))
    }

    pub fn object_at(&self, address: &RecordAddress) -> Resolved<Option<CobId>> {
        self.projection.object_at(self.interner, self.repo, address)
    }

    pub fn address_of(&self, object: CobId) -> Resolved<Option<RecordAddress>> {
        self.projection.address_of(self.interner, self.repo, object)
    }

    pub fn of_kind(&self, collection: &RecordCollection) -> Resolved<Vec<CobId>> {
        self.projection
            .of_kind(self.interner, self.repo, collection)
    }

    pub fn children_of(&self, parent: &RecordAddress) -> Resolved<Vec<CobId>> {
        self.projection
            .children_of(self.interner, self.repo, parent)
    }

    pub fn latest_child(
        &self,
        parent: &RecordAddress,
        collection: &RecordCollection,
    ) -> Resolved<Option<RecordAddress>> {
        self.projection
            .latest_child(self.interner, self.repo, parent, collection)
    }

    pub fn live_reaction(
        &self,
        subject: &RecordAddress,
        actor: &AccountDid,
        kind: knot_cobs::ReactionKind,
    ) -> Resolved<Option<CobId>> {
        self.projection
            .reaction_of(self.interner, self.repo, subject, actor, kind)
    }

    pub fn labels_of(&self, subject: &RecordAddress) -> Resolved<Vec<LabelKey>> {
        self.projection.labels_of(self.interner, self.repo, subject)
    }

    pub fn entries(&self) -> Resolved<Vec<SocialEntry>> {
        self.projection.entries(self.interner, self.repo)
    }

    pub fn next_subject_number(
        &self,
        collection: &RecordCollection,
    ) -> Resolved<Option<SubjectNumber>> {
        self.projection
            .highest_number(self.interner, self.repo, collection)
            .map(social::next_number)
    }

    pub fn structure(&self) -> Resolved<StructureBytes> {
        self.projection.structure(self.interner, self.repo)
    }

    pub fn serving_bytes(&self) -> Resolved<StructureBytes> {
        self.projection.serving_bytes(self.interner, self.repo)
    }

    pub fn serving_bytes_of(&self, object: CobId) -> Resolved<Option<StructureBytes>> {
        self.projection
            .serving_bytes_of(self.interner, self.repo, object)
    }
}
