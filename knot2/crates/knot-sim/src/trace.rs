use knot_types::{AccountDid, HttpStatus, RepoDid, ServiceDid, UnixMicros, UnixSeconds};
use serde::Serialize;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct RoundNumber(u32);

impl RoundNumber {
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct OperationIndex(u32);

impl OperationIndex {
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    Served { status: HttpStatus, body: u64 },
    Killed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    pub round: RoundNumber,
    pub index: OperationIndex,
    pub op: &'static str,
    pub actor: String,
    pub fault: &'static str,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoCollaborators {
    pub repo: RepoDid,
    pub subjects: Vec<AccountDid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Projection {
    pub members: Vec<AccountDid>,
    pub blocked: Vec<AccountDid>,
    pub collaborators: Vec<Vec<AccountDid>>,
    pub private: Vec<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub round: RoundNumber,
    pub clock_micros: UnixMicros,
    pub members: Vec<AccountDid>,
    pub blocked: Vec<AccountDid>,
    pub repos: Vec<RepoDid>,
    pub collaborators: Vec<RepoCollaborators>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub private: Vec<RepoDid>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub covered: Vec<(RepoDid, ServiceDid, UnixSeconds)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Trace {
    pub seed: u64,
    pub steps: Vec<Step>,
    pub snapshots: Vec<Snapshot>,
}

impl Trace {
    pub fn digest(&self) -> u64 {
        fnv1a(&serde_json::to_vec(self).expect("trace is always serializable"))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrivateAudit {
    pub private_repos: usize,
    pub stranger_observations: usize,
    pub indexer_allowed: usize,
    pub indexer_denied: usize,
    pub member_reads: usize,
    pub spaces_checked: usize,
    pub listed_repos: usize,
    pub drained_frames: usize,
    pub private_cids: usize,
    pub lapses: usize,
    pub violations: Vec<String>,
}

impl PrivateAudit {
    pub(crate) fn absorb(&mut self, other: PrivateAudit) {
        self.private_repos += other.private_repos;
        self.stranger_observations += other.stranger_observations;
        self.indexer_allowed += other.indexer_allowed;
        self.indexer_denied += other.indexer_denied;
        self.member_reads += other.member_reads;
        self.spaces_checked += other.spaces_checked;
        self.listed_repos += other.listed_repos;
        self.drained_frames += other.drained_frames;
        self.private_cids += other.private_cids;
        self.lapses += other.lapses;
        self.violations.extend(other.violations);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivateRun {
    pub trace: Trace,
    pub audit: PrivateAudit,
}
