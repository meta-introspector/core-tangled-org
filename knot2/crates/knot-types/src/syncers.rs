use std::collections::HashSet;

use crate::{AccountDid, Nsid, ServiceDid};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Syncer {
    did: ServiceDid,
    lxm: Vec<Nsid>,
}

impl Syncer {
    pub fn new(did: ServiceDid, lxm: Vec<Nsid>) -> Result<Self, SyncerError> {
        match lxm.is_empty() {
            true => Err(SyncerError::NoMethods(did)),
            false => Ok(Self { did, lxm }),
        }
    }

    pub fn did(&self) -> &ServiceDid {
        &self.did
    }

    pub fn lxm(&self) -> &[Nsid] {
        &self.lxm
    }

    pub fn allows(&self, method: &Nsid) -> bool {
        self.lxm.contains(method)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Syncers(Vec<Syncer>);

impl Syncers {
    pub fn new(declared: Vec<Syncer>) -> Result<Self, SyncerError> {
        let mut seen = HashSet::new();
        match declared.iter().find(|syncer| !seen.insert(&syncer.did)) {
            Some(twice) => Err(SyncerError::Twice(twice.did.clone())),
            None => Ok(Self(declared)),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Syncer> {
        self.0.iter()
    }

    pub fn get(&self, did: &AccountDid) -> Option<&Syncer> {
        self.0.iter().find(|syncer| syncer.did.is(did))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncerError {
    #[error("{0} lists no methods")]
    NoMethods(ServiceDid),
    #[error("{0} is declared twice")]
    Twice(ServiceDid),
}
