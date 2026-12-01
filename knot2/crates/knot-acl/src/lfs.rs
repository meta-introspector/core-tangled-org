use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

use knot_lfs::{
    ClaimedSize, DiskStore, LfsError, LfsHandle, LfsOid, LfsSize, LfsStore, Pool, Rechecked,
    StoreAdmission, TransferOp, UploadAdmission, UploadPermit,
};
use knot_messages::LfsMessages;
use knot_types::RepoDid;

use crate::{ContributeGrant, PushGrant, ReadGrant};

#[derive(Clone)]
pub struct Lfs {
    store: Arc<DiskStore>,
    admission: Arc<StoreAdmission>,
}

impl Lfs {
    pub fn new(handle: LfsHandle) -> Self {
        Self {
            store: handle.store,
            admission: handle.admission,
        }
    }

    pub fn open(&self, grant: &ReadGrant) -> RepoLfs {
        self.repo_lfs(grant.repo())
    }

    pub fn open_for_push(&self, grant: &PushGrant) -> RepoLfsWriter {
        self.writer(grant.repo())
    }

    pub fn open_for_contribution(&self, grant: &ContributeGrant) -> RepoLfsWriter {
        self.writer(grant.repo())
    }

    // the knot's own writes like foster seeding and handover, never for a request
    pub fn open_internal(&self, grant: &ReadGrant) -> RepoLfsWriter {
        self.writer(grant.repo())
    }

    fn repo_lfs(&self, repo: &RepoDid) -> RepoLfs {
        RepoLfs {
            store: Arc::clone(&self.store),
            admission: Arc::clone(&self.admission),
            repo: repo.clone(),
            still_allowed: None,
        }
    }

    fn writer(&self, repo: &RepoDid) -> RepoLfsWriter {
        RepoLfsWriter(self.repo_lfs(repo))
    }

    pub fn probe_ready(&self) -> Result<(), LfsError> {
        self.store.probe_ready()
    }

    pub fn remove(&self, repo: &RepoDid) -> Result<(), LfsError> {
        self.store.remove_repo(repo)
    }
}

pub type StillAllowed = Arc<dyn Fn() -> Result<(), LfsError> + Send + Sync>;

#[derive(Clone)]
pub struct RepoLfs {
    store: Arc<DiskStore>,
    admission: Arc<StoreAdmission>,
    repo: RepoDid,
    // every object checks again because a session can outlive the grant it opened with
    still_allowed: Option<StillAllowed>,
}

impl RepoLfs {
    pub fn rechecking(self, still_allowed: StillAllowed) -> Self {
        Self {
            still_allowed: Some(still_allowed),
            ..self
        }
    }

    pub fn repo(&self) -> &RepoDid {
        &self.repo
    }

    pub fn probe(&self, pool: Pool, oid: &LfsOid) -> Result<Option<LfsSize>, LfsError> {
        self.store.probe(pool, &self.repo, oid)
    }

    pub fn object_file(
        &self,
        pool: Pool,
        oid: &LfsOid,
    ) -> Result<Option<(LfsSize, PathBuf)>, LfsError> {
        self.store.object_file(pool, &self.repo, oid)
    }

    pub fn read(&self, pool: Pool, oid: &LfsOid) -> Result<Box<dyn Read + Send>, LfsError> {
        self.store.read(pool, &self.repo, oid)
    }

    pub fn serve_download(
        &self,
        messages: &LfsMessages,
        input: impl Read,
        output: impl Write,
    ) -> Result<(), LfsError> {
        self.serve(TransferOp::Download, messages, input, output)
    }

    fn with_store<T>(&self, use_store: impl FnOnce(&dyn LfsStore) -> T) -> T {
        match &self.still_allowed {
            Some(still_allowed) => use_store(&Rechecked {
                store: self.store.as_ref(),
                still_allowed: still_allowed.as_ref(),
            }),
            None => use_store(self.store.as_ref()),
        }
    }

    fn serve(
        &self,
        op: TransferOp,
        messages: &LfsMessages,
        input: impl Read,
        output: impl Write,
    ) -> Result<(), LfsError> {
        self.with_store(|store| {
            knot_lfs::serve_transfer(
                store,
                self.admission.as_ref(),
                &self.repo,
                op,
                messages,
                input,
                output,
            )
        })
    }
}

#[derive(Clone)]
pub struct RepoLfsWriter(RepoLfs);

impl RepoLfsWriter {
    pub fn rechecking(self, still_allowed: StillAllowed) -> Self {
        Self(self.0.rechecking(still_allowed))
    }

    pub fn repo(&self) -> &RepoDid {
        self.0.repo()
    }

    pub fn admit(&self, declared: ClaimedSize) -> Result<UploadPermit, LfsError> {
        self.0.admission.admit(declared)
    }

    pub fn touch(&self, pool: Pool, oid: &LfsOid) -> Result<Option<LfsSize>, LfsError> {
        self.0.store.touch(pool, &self.0.repo, oid)
    }

    pub fn put(
        &self,
        pool: Pool,
        oid: &LfsOid,
        size: ClaimedSize,
        body: &mut dyn Read,
    ) -> Result<(), LfsError> {
        self.0
            .with_store(|store| store.put(pool, &self.0.repo, oid, size, body))
    }

    pub fn serve_upload(
        &self,
        messages: &LfsMessages,
        input: impl Read,
        output: impl Write,
    ) -> Result<(), LfsError> {
        self.0.serve(TransferOp::Upload, messages, input, output)
    }
}
