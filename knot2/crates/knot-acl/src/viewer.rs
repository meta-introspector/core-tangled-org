use knot_atproto::{KnotProof, RepoProof};
use knot_index::{Index, Resolved};
use knot_types::{AccountDid, Indexers, Nsid, OfferedKey, RepoDid, ServiceDid, UnixSeconds};

// only a verified jwt or an ssh login makes one and never a bare did
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer(Who);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Who {
    Anonymous,
    Account(AccountDid, UnixSeconds, Reach),
    // a key only proves possession and anyone can publish it so each repo decides who it means
    Key(OfferedKey, UnixSeconds),
    // `None` when the repo doesn't list it, and it's never a member anywhere
    Indexer {
        did: ServiceDid,
        repo: Option<RepoDid>,
        now: UnixSeconds,
        method_allowed: bool,
    },
    // reads only the repo it was bound to, and only while that repo's manifest lists it
    Spindle(ServiceDid, RepoDid),
}

// a token bound to one repo reads no other private repo, even one the account could read
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reach {
    Knot,
    Repo(RepoDid),
}

impl Reach {
    pub(crate) fn covers(&self, repo: &RepoDid) -> bool {
        match self {
            Self::Knot => true,
            Self::Repo(bound) => bound == repo,
        }
    }
}

impl Viewer {
    pub fn anonymous() -> Self {
        Self(Who::Anonymous)
    }

    // `check-no-forged-viewer` fails if anything but knot-ssh's exec calls this
    pub fn ssh_identified(account: AccountDid, now: UnixSeconds) -> Self {
        Self(Who::Account(account, now, Reach::Knot))
    }

    pub fn ssh_offered(key: OfferedKey, now: UnixSeconds) -> Self {
        Self(Who::Key(key, now))
    }

    pub fn member(member: Member) -> Self {
        Self(Who::Account(member.0, member.1, member.2))
    }

    pub fn listed_indexer(indexer: ListedIndexer) -> Self {
        Self(Who::Indexer {
            did: indexer.did,
            repo: indexer.repo,
            now: indexer.verified_at,
            method_allowed: indexer.method_allowed,
        })
    }

    pub fn repo_spindle(spindle: NamedSpindle) -> Self {
        Self(Who::Spindle(spindle.0, spindle.1))
    }

    pub fn account(&self) -> Option<&AccountDid> {
        match &self.0 {
            Who::Account(account, ..) => Some(account),
            Who::Anonymous | Who::Key(..) | Who::Indexer { .. } | Who::Spindle(..) => None,
        }
    }

    pub(crate) fn who(&self) -> &Who {
        &self.0
    }
}

#[cfg(test)]
impl Viewer {
    pub(crate) fn of(account: AccountDid) -> Self {
        Self(Who::Account(account, UnixSeconds::new(0), Reach::Knot))
    }

    pub(crate) fn keyed(key: OfferedKey, now: UnixSeconds) -> Self {
        Self::ssh_offered(key, now)
    }

    pub(crate) fn bound(account: AccountDid, repo: RepoDid) -> Self {
        Self(Who::Account(
            account,
            UnixSeconds::new(0),
            Reach::Repo(repo),
        ))
    }

    pub(crate) fn spindle(did: ServiceDid, repo: RepoDid) -> Self {
        Self(Who::Spindle(did, repo))
    }
}

pub struct NamedSpindle(ServiceDid, RepoDid);

impl NamedSpindle {
    pub fn admit(index: &Index, proof: RepoProof) -> Resolved<Result<Self, RepoProof>> {
        let repo = proof.repo();
        let named = |slot: &Resolved<Option<ServiceDid>>| match slot {
            Resolved::Ready(Some(spindle)) => spindle.is(proof.did()),
            _ => false,
        };
        match index.spindle_of(repo) {
            Resolved::Warming if named(&index.registry_spindle_of(repo)) => Resolved::Warming,
            spindle if named(&spindle) => {
                Resolved::Ready(Ok(Self(ServiceDid::from(proof.did()), repo.clone())))
            }
            _ => Resolved::Ready(Err(proof)),
        }
    }
}

pub fn knot_indexer(did: &AccountDid, listens: bool, defaults: &Indexers) -> bool {
    listens || defaults.get(did).is_some()
}

pub struct Member(AccountDid, UnixSeconds, Reach);

impl Member {
    pub fn admit(proof: KnotProof, defaults: &Indexers) -> Result<Self, IndexerRefused> {
        if knot_indexer(proof.did(), proof.listens_as_indexer(), defaults) {
            Err(IndexerRefused::Listed)
        } else {
            Ok(Self(proof.did().clone(), proof.verified_at(), Reach::Knot))
        }
    }

    pub fn admit_for_repo(
        proof: RepoProof,
        index: &Index,
        defaults: &Indexers,
    ) -> Result<Self, IndexerRefused> {
        let repo = proof.repo().clone();
        match index.indexer_on(&repo, proof.did()) {
            Resolved::Ready(Some(_)) => {
                let indexer = ServiceDid::from(proof.did());
                if index
                    .lease_expiry(&repo, &indexer, proof.verified_at())
                    .is_some()
                {
                    Err(IndexerRefused::Listed)
                } else {
                    Err(IndexerRefused::Unleased)
                }
            }
            // a missing or warming repo answers like an unleased one, so an indexer can't tell absence apart
            Resolved::Ready(None) | Resolved::Warming
                if knot_indexer(proof.did(), proof.listens_as_indexer(), defaults) =>
            {
                Err(IndexerRefused::Unleased)
            }
            Resolved::Ready(None) | Resolved::Warming => Ok(Self(
                proof.did().clone(),
                proof.verified_at(),
                Reach::Repo(repo),
            )),
        }
    }

    pub fn did(&self) -> &AccountDid {
        &self.0
    }

    pub fn into_did(self) -> AccountDid {
        self.0
    }

    pub fn verified_at(&self) -> UnixSeconds {
        self.1
    }
}

pub struct ListedIndexer {
    did: ServiceDid,
    verified_at: UnixSeconds,
    repo: Option<RepoDid>,
    method_allowed: bool,
}

pub enum Admitted {
    Member(Member),
    Indexer(ListedIndexer),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexerRefused {
    Listed,
    Unleased,
}

impl Admitted {
    // an indexer is never an account: a repo that doesn't list it answers it like a stranger
    pub fn of(
        proof: RepoProof,
        index: &Index,
        defaults: &Indexers,
        method: &Nsid,
    ) -> Result<Self, IndexerRefused> {
        let repo = proof.repo().clone();
        let listed = match index.indexer_on(&repo, proof.did()) {
            Resolved::Ready(Some(indexer)) => Some(indexer),
            Resolved::Ready(None) | Resolved::Warming => None,
        };
        match listed {
            None if knot_indexer(proof.did(), proof.listens_as_indexer(), defaults) => {
                Ok(Self::Indexer(ListedIndexer {
                    did: ServiceDid::from(proof.did()),
                    verified_at: proof.verified_at(),
                    repo: None,
                    method_allowed: false,
                }))
            }
            None => Ok(Self::Member(Member(
                proof.did().clone(),
                proof.verified_at(),
                Reach::Repo(repo),
            ))),
            Some(indexer) => {
                let method_allowed = defaults.allows(&indexer, method);
                if !method_allowed
                    && index
                        .lease_expiry(&repo, &ServiceDid::from(proof.did()), proof.verified_at())
                        .is_some()
                {
                    return Err(IndexerRefused::Listed);
                }
                Ok(Self::Indexer(ListedIndexer {
                    did: ServiceDid::from(proof.did()),
                    verified_at: proof.verified_at(),
                    repo: Some(repo),
                    method_allowed,
                }))
            }
        }
    }
}
