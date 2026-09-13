use std::collections::BTreeMap;

use crate::chain::ChainError;
use knot_git::Repo;
use knot_types::{MstKey, RecordBody, RecordBodyError, RecordCollection};
use serde::Serialize;

pub const GIT_REFS_COLLECTION: &str = "org.tangled.git.refs";

pub const SELF_RKEY: &str = "self";

const HEADS_PREFIX: &str = "refs/heads/";
const DEFAULT_DEFAULT_BRANCH: &str = "main";

pub fn git_refs_collection() -> RecordCollection {
    RecordCollection::new(GIT_REFS_COLLECTION).expect("Git refs collection is valid nsid")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RefsRecord {
    #[serde(rename = "$type")]
    record_type: &'static str,
    #[serde(rename = "defaultBranch")]
    default_branch: String,
    #[serde(with = "serde_bytes")]
    refs: Vec<u8>,
}

impl RefsRecord {
    pub fn new(default_branch: String, refs: Vec<u8>) -> Self {
        Self {
            record_type: GIT_REFS_COLLECTION,
            default_branch,
            refs,
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        serde_ipld_dagcbor::to_vec(self).expect("a name and a ref blob always encode as dag-cbor")
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        RecordBody::new(self.bytes())
    }
}

pub fn desired_record(repo: &Repo) -> Result<BTreeMap<MstKey, RecordBody>, ChainError> {
    let default_branch = repo
        .default_branch()
        .and_then(|name| name.as_str().strip_prefix(HEADS_PREFIX).map(str::to_owned))
        .unwrap_or_else(|| DEFAULT_DEFAULT_BRANCH.to_string());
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
