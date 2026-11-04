use std::path::{Path, PathBuf};

use knot_git::{GitError, Layout, Repo};
use knot_index::{Index, PublicRepo, Resolved, SocialIndex, SocialView};
use knot_types::{
    AccountDid, ClonePath, ContributionPermission, KnotId, ObjectFormat, OwnerDid, RepoDid,
    Visibility,
};

use crate::viewer::Who;
use crate::{Acl, Viewer, can_push};

#[derive(Debug, Clone)]
pub struct Repos {
    layout: Layout,
}

impl Repos {
    pub fn new(layout: Layout) -> Self {
        Self { layout }
    }

    pub fn open(&self, grant: &ReadGrant) -> Result<Repo, GitError> {
        self.layout.open(grant.repo())
    }

    pub fn open_public(&self, repo: &PublicRepo) -> Result<Repo, GitError> {
        self.layout.open(repo.repo())
    }

    pub fn path(&self, grant: &ReadGrant) -> Result<PathBuf, GitError> {
        self.layout.guarded_path(grant.repo())
    }

    // there's no visibility check so this has to fail on an existing repo or it hands out a grant
    pub fn create(
        &self,
        repo: RepoDid,
        format: Option<ObjectFormat>,
    ) -> Result<(ReadGrant, Repo), GitError> {
        let created = match format {
            Some(format) => self.layout.create_with_format(&repo, format),
            None => self.layout.create(&repo),
        }?;
        Ok((ReadGrant(repo), created))
    }

    // no grant because the meta repo is public through the chain anyway
    pub fn open_meta(&self, knot: &KnotId) -> Result<Repo, GitError> {
        Repo::open(self.layout.meta_path(knot)?)
    }

    pub fn remove(&self, repo: &RepoDid) -> Result<(), GitError> {
        self.layout.remove(repo)
    }

    pub fn scratch_dir(&self) -> &Path {
        self.layout.scratch_dir()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadGrant(RepoDid);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushGrant {
    read: ReadGrant,
    pusher: AccountDid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContributeGrant(ReadGrant);

impl ContributeGrant {
    pub fn of(read: &ReadGrant, permission: ContributionPermission) -> Option<Self> {
        permission
            .contributes()
            .is_allowed()
            .then(|| Self(read.clone()))
    }

    pub fn repo(&self) -> &RepoDid {
        self.0.repo()
    }
}

impl ReadGrant {
    // only for the knot's own background work and never for a request
    pub fn internal(repo: RepoDid) -> Self {
        Self(repo)
    }

    pub fn repo(&self) -> &RepoDid {
        &self.0
    }

    pub fn into_repo(self) -> RepoDid {
        self.0
    }
}

impl PushGrant {
    pub fn read(&self) -> &ReadGrant {
        &self.read
    }

    pub fn repo(&self) -> &RepoDid {
        self.read.repo()
    }

    pub fn pusher(&self) -> &AccountDid {
        &self.pusher
    }
}

#[derive(Clone)]
pub struct Social(SocialIndex);

impl Social {
    pub fn new(index: SocialIndex) -> Self {
        Self(index)
    }

    pub fn of<'a>(&'a self, grant: &'a ReadGrant) -> SocialView<'a> {
        self.0.for_repo(grant.repo())
    }
}

pub fn read_grant(index: &Index, repo: RepoDid, viewer: &Viewer) -> Resolved<Option<ReadGrant>> {
    index
        .visibility_of(&repo)
        .map(|visibility| match visibility? {
            Visibility::Public => Some(ReadGrant(repo)),
            Visibility::Private => reads_private(index, &repo, viewer).then_some(ReadGrant(repo)),
        })
}

// a warming index reads as a stranger because answering "warming" would leak that the repo exists
fn reads_private(index: &Index, repo: &RepoDid, viewer: &Viewer) -> bool {
    let member = match viewer.who() {
        Who::Anonymous => return false,
        // syncer reads check the lease but never renew it
        Who::Syncer(_, admitted, now) => {
            return admitted == repo
                && matches!(index.lease_covers(repo, *now), Resolved::Ready(true));
        }
        Who::Spindle(did) => {
            return matches!(index.spindle_of(repo), Resolved::Ready(Some(named)) if named == *did);
        }
        Who::Account(who, now) => {
            let owns = index
                .owner_of(repo)
                .ready_or_default()
                .is_some_and(|owner| owner.is(who));
            let collaborates = matches!(
                index.effective_collaborator(repo, who),
                Resolved::Ready(true)
            );
            (owns || collaborates).then(|| (who.clone(), *now))
        }
        Who::Key(key, now) => {
            let collaborators = index.effective_collaborators(repo).ready_or_default();
            let candidates: Vec<AccountDid> = index
                .owner_of(repo)
                .ready_or_default()
                .map(AccountDid::from)
                .into_iter()
                .chain(collaborators)
                .collect();
            index
                .keys()
                .publisher_among(&candidates, key, *now)
                .map(|who| (who, *now))
        }
    };
    let Some((who, now)) = member else {
        return false;
    };
    let admitted = matches!(index.is_blocked(&who), Resolved::Ready(false));
    if admitted {
        index.renew_lease(&who, now);
    }
    admitted
}

pub fn read_grant_by_path(
    index: &Index,
    owner: &OwnerDid,
    path: &ClonePath,
    viewer: &Viewer,
) -> Resolved<Option<ReadGrant>> {
    match index.resolve_clone_path(owner, path) {
        Resolved::Ready(Some(repo)) => read_grant(index, repo, viewer),
        Resolved::Ready(None) => Resolved::Ready(None),
        Resolved::Warming => Resolved::Warming,
    }
}

pub fn push_grant(
    acl: &impl Acl,
    index: &Index,
    read: &ReadGrant,
    pusher: &AccountDid,
) -> Option<PushGrant> {
    let consent = index.collaboration_consent(read.repo(), pusher);
    can_push(acl, &consent).is_allowed().then(|| PushGrant {
        read: read.clone(),
        pusher: pusher.clone(),
    })
}
