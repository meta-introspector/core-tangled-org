use std::collections::BTreeMap;

use crate::chain::ChainError;
use knot_git::Repo;
use knot_types::{BranchName, MstKey, RecordBody, RecordBodyError};
use serde::Serialize;

pub const GIT_REFS_COLLECTION: &str = "org.tangled.git.refs";

pub const SELF_RKEY: &str = "self";

const DEFAULT_DEFAULT_BRANCH: &str = "main";

collection!(
    git_refs_collection,
    GIT_REFS_COLLECTION,
    "Git refs collection is valid nsid"
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RefsRecord {
    #[serde(rename = "$type")]
    record_type: &'static str,
    #[serde(rename = "defaultBranch")]
    default_branch: BranchName,
    #[serde(with = "serde_bytes")]
    refs: Vec<u8>,
}

impl RefsRecord {
    pub fn new(default_branch: BranchName, refs: Vec<u8>) -> Self {
        Self {
            record_type: GIT_REFS_COLLECTION,
            default_branch,
            refs,
        }
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        RecordBody::from_cbor(self)
    }
}

pub fn desired_record(repo: &Repo) -> Result<BTreeMap<MstKey, RecordBody>, ChainError> {
    let default_branch = repo
        .default_branch()
        .and_then(|name| {
            name.as_str()
                .strip_prefix("refs/heads/")
                .and_then(|short| BranchName::new(short).ok())
        })
        .unwrap_or_else(|| {
            BranchName::new(DEFAULT_DEFAULT_BRANCH)
                .expect("the default default branch is a valid branch name")
        });
    let mut served = repo.public_refs()?;
    served.sort_by(|left, right| left.name.as_str().cmp(right.name.as_str()));
    let refs = served
        .iter()
        .fold(String::new(), |mut out, record| {
            out.push_str(record.target.to_hex().as_str());
            out.push(' ');
            out.push_str(record.name.as_str());
            out.push('\n');
            out
        })
        .into_bytes();
    let body = match RefsRecord::new(default_branch, refs).body() {
        Ok(body) => body,
        Err(RecordBodyError::Oversized(len)) => {
            tracing::error!(
                bytes = len,
                "the repository's refs are over the record size limit, so it gets no refs record at all"
            );
            return Ok(BTreeMap::new());
        }
        Err(error) => return Err(ChainError::Malformed(error.to_string())),
    };
    let key = MstKey::new(format!("{GIT_REFS_COLLECTION}/{SELF_RKEY}"))
        .expect("the refs self key fits mst");
    Ok(BTreeMap::from([(key, body)]))
}
