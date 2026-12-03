use std::path::{Path, PathBuf};

use knot_git::{GitError, Layout, Repo};
use knot_index::{Index, PublicRepo, Resolved, SocialIndex, SocialView};
use knot_types::{
    AccountDid, ClonePath, ContributionPermission, KnotId, ObjectFormat, OwnerDid, RepoDid,
    ServiceDid, Visibility,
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

    pub fn still_has_visibility(&self, index: &Index, visibility: Visibility) -> bool {
        index.visibility_of(self.repo()) == Resolved::Ready(Some(visibility))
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

pub fn publicly_readable(index: &Index, repo: &RepoDid) -> bool {
    index.visibility_of(repo) == Resolved::Ready(Some(Visibility::Public))
}

pub fn privately_hosted(index: &Index, repo: &RepoDid) -> bool {
    index.visibility_of(repo) == Resolved::Ready(Some(Visibility::Private))
}

pub enum LeaseRefreshAccess {
    Allowed,
    Public,
    Refused,
    Warming,
}

pub fn lease_refresh_access(index: &Index, repo: &RepoDid, who: &AccountDid) -> LeaseRefreshAccess {
    use LeaseRefreshAccess::*;
    match index.visibility_of(repo) {
        Resolved::Warming => return Warming,
        Resolved::Ready(None) => return Refused,
        Resolved::Ready(Some(Visibility::Public)) => return Public,
        Resolved::Ready(Some(Visibility::Private)) => {}
    }
    match index.spindle_of(repo) {
        Resolved::Ready(named) if !named.as_ref().is_some_and(|named| named.is(who)) => {}
        _ => return Refused,
    }
    if account_reads_private(index, repo, who) {
        Allowed
    } else {
        Refused
    }
}

pub fn read_grant(index: &Index, repo: RepoDid, viewer: &Viewer) -> Resolved<Option<ReadGrant>> {
    read_grant_with_lease(index, repo, viewer).map(|grant| grant.map(|(grant, _)| grant))
}

pub fn read_grant_with_lease<'a>(
    index: &Index,
    repo: RepoDid,
    viewer: &'a Viewer,
) -> Resolved<Option<(ReadGrant, Option<&'a ServiceDid>)>> {
    index
        .visibility_of(&repo)
        .map(|visibility| match visibility? {
            Visibility::Public => Some((ReadGrant(repo), None)),
            Visibility::Private if reads_private(index, &repo, viewer) => {
                let service = match viewer.who() {
                    Who::Indexer {
                        did,
                        method_allowed: true,
                        ..
                    } => Some(did),
                    _ => None,
                };
                Some((ReadGrant(repo), service))
            }
            Visibility::Private => None,
        })
}

// a warming index reads as a stranger because answering "warming" would leak that the repo exists
fn reads_private(index: &Index, repo: &RepoDid, viewer: &Viewer) -> bool {
    match viewer.who() {
        Who::Anonymous => false,
        Who::Indexer {
            did,
            repo: admitted,
            now,
            method_allowed,
        } => {
            *method_allowed
                && admitted.as_ref() == Some(repo)
                && index.lease_expiry(repo, did, *now).is_some()
        }
        Who::Spindle(did, bound) => {
            bound == repo
                && matches!(index.spindle_of(repo), Resolved::Ready(Some(named)) if named == *did)
        }
        Who::Account(who, reach) => reach.covers(repo) && account_reads_private(index, repo, who),
        Who::Key(key, now) => {
            let candidates = index.with_access(repo).ready_or_default();
            index
                .keys()
                .publisher_among(&candidates, key, *now)
                .is_some()
        }
    }
}

// warming is a no, since a 503 would tell a stranger the private repo exists
fn account_reads_private(index: &Index, repo: &RepoDid, who: &AccountDid) -> bool {
    matches!(index.can_access(repo, who), Resolved::Ready(true))
}

pub fn fork_import_grant(
    index: &Index,
    source: RepoDid,
    destination: &ReadGrant,
) -> Resolved<Option<(ReadGrant, Visibility)>> {
    index
        .visibility_of(&source)
        .map(|visibility| match visibility? {
            Visibility::Public => Some((ReadGrant(source), Visibility::Public)),
            Visibility::Private => {
                if !destination.still_has_visibility(index, Visibility::Private) {
                    return None;
                }
                let owner = index.owner_of(destination.repo()).ready_or_default()?;
                account_reads_private(index, &source, &AccountDid::from(owner))
                    .then_some((ReadGrant(source), Visibility::Private))
            }
        })
}

pub fn can_attach_private_import(
    index: &Index,
    destination: &ReadGrant,
    source: Option<&RepoDid>,
) -> bool {
    let private = destination.still_has_visibility(index, Visibility::Private);
    let readable = source.is_none_or(|source| {
        index.ensure_collaborators(source).is_ok()
            && fork_import_grant(index, source.clone(), destination)
                .ready_or_default()
                .is_some()
    });
    private && readable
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recheck {
    Allowed,
    Revoked,
    // the index is still warming, and the client should retry instead of getting refused
    Unavailable,
}

impl Recheck {
    pub fn lfs(self) -> Result<(), knot_lfs::LfsError> {
        match self {
            Recheck::Allowed => Ok(()),
            Recheck::Revoked => Err(knot_lfs::LfsError::Revoked),
            Recheck::Unavailable => Err(knot_lfs::LfsError::Unavailable),
        }
    }
}

// owners don't depend on the collaborator list, which may not be readable
pub fn owns(index: &Index, repo: &RepoDid, who: &AccountDid) -> bool {
    index
        .owner_of(repo)
        .ready_or_default()
        .is_some_and(|owner| AccountDid::from(owner) == *who)
}

// the grant is older than the body, and it gets checked again right before the refs move
pub fn still_pushes(acl: &impl Acl, index: &Index, grant: &PushGrant) -> Recheck {
    let repo = grant.repo();
    let listed = index.ensure_collaborators(repo).is_ok();
    match index.visibility_of(repo) {
        Resolved::Ready(Some(_)) => {}
        Resolved::Ready(None) => return Recheck::Revoked,
        Resolved::Warming => return Recheck::Unavailable,
    }
    match push_grant(acl, index, grant.read(), grant.pusher()) {
        Some(_) if listed || owns(index, repo, grant.pusher()) => Recheck::Allowed,
        _ if !listed => Recheck::Unavailable,
        _ => Recheck::Revoked,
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
