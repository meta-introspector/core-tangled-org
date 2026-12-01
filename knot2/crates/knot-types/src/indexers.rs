use std::collections::HashSet;
use std::time::Duration;

use crate::{AccountDid, Nsid, ServiceDid};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Indexer {
    did: ServiceDid,
    lxm: Vec<Nsid>,
    ttl: Option<Duration>,
}

impl Indexer {
    pub fn new(did: ServiceDid, lxm: Vec<Nsid>) -> Result<Self, IndexerError> {
        match lxm.is_empty() {
            true => Err(IndexerError::NoMethods(did)),
            false => Ok(Self {
                did,
                lxm,
                ttl: None,
            }),
        }
    }

    pub fn with_ttl(self, ttl: Option<Duration>) -> Self {
        Self { ttl, ..self }
    }

    pub fn did(&self) -> &ServiceDid {
        &self.did
    }

    pub fn lxm(&self) -> &[Nsid] {
        &self.lxm
    }

    // how long its lease lasts after a refresh, the knot's default when left out
    pub fn ttl(&self) -> Option<Duration> {
        self.ttl
    }

    pub fn allows(&self, method: &Nsid) -> bool {
        self.lxm.contains(method)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteNoticeScope {
    Bare,
    Values,
    Blocks,
    Full,
}

impl WriteNoticeScope {
    pub fn from_methods(mut allows: impl FnMut(&str) -> bool) -> Self {
        let values = allows("com.atproto.repo.getRecord") || allows("com.atproto.repo.listRecords");
        let blocks = allows("com.atproto.sync.getBlocks")
            || allows("com.atproto.sync.getRecord")
            || allows("com.atproto.sync.getRepo");
        match (values, blocks) {
            (false, false) => Self::Bare,
            (true, false) => Self::Values,
            (false, true) => Self::Blocks,
            (true, true) => Self::Full,
        }
    }

    pub const fn values(self) -> bool {
        matches!(self, Self::Values | Self::Full)
    }

    pub const fn blocks(self) -> bool {
        matches!(self, Self::Blocks | Self::Full)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Indexers(Vec<Indexer>);

impl Indexers {
    pub fn new(declared: Vec<Indexer>) -> Result<Self, IndexerError> {
        let mut seen = HashSet::new();
        match declared.iter().find(|indexer| !seen.insert(&indexer.did)) {
            Some(twice) => Err(IndexerError::Twice(twice.did.clone())),
            None => Ok(Self(declared)),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Indexer> {
        self.0.iter()
    }

    pub fn get(&self, did: &AccountDid) -> Option<&Indexer> {
        self.0.iter().find(|indexer| indexer.did.is(did))
    }

    // the config's methods still count on a listed repo, so an entry can only add to them
    pub fn allows(&self, entry: &Indexer, method: &Nsid) -> bool {
        entry.allows(method)
            || self
                .0
                .iter()
                .any(|configured| configured.did == entry.did && configured.allows(method))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IndexerError {
    #[error("{0} lists no methods")]
    NoMethods(ServiceDid),
    #[error("{0} is declared twice")]
    Twice(ServiceDid),
}
