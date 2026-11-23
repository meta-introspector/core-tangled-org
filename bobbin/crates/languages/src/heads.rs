use std::collections::HashMap;
use std::mem;

use bobbin_types::compact::PlcDid;
use gix_hash::ObjectId;
use jacquard_common::types::did::Did;
use parking_lot::Mutex;
use tokio::sync::Notify;
use tracing::debug;

#[derive(Eq, Hash, PartialEq)]
enum CompactDid {
    Plc(PlcDid),
    Other(Box<Did>),
}

impl From<Did> for CompactDid {
    fn from(did: Did) -> Self {
        match PlcDid::pack(did.as_str()) {
            Some(plc) => Self::Plc(plc),
            None => Self::Other(Box::new(did)),
        }
    }
}

impl From<CompactDid> for Did {
    fn from(did: CompactDid) -> Self {
        match did {
            CompactDid::Plc(plc) => plc.into(),
            CompactDid::Other(did) => *did,
        }
    }
}

enum PendingHead {
    Removed,
    Sha1([u8; 20]),
    Other(Box<ObjectId>),
}

impl From<Option<ObjectId>> for PendingHead {
    fn from(head: Option<ObjectId>) -> Self {
        match head {
            None => Self::Removed,
            Some(ObjectId::Sha1(bytes)) => Self::Sha1(bytes),
            Some(head) => Self::Other(Box::new(head)),
        }
    }
}

impl From<PendingHead> for Option<ObjectId> {
    fn from(head: PendingHead) -> Self {
        match head {
            PendingHead::Removed => None,
            PendingHead::Sha1(bytes) => Some(ObjectId::Sha1(bytes)),
            PendingHead::Other(head) => Some(*head),
        }
    }
}

#[derive(Default)]
pub struct RepoHeads {
    pending: Mutex<HashMap<CompactDid, PendingHead>>,
    notify: Notify,
}

impl RepoHeads {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&self, repo: Did, head: Option<ObjectId>) {
        debug!(%repo, head = ?head.map(|head| head.to_string()), "observed default branch head");
        let (repo, head) = (repo.into(), head.into());
        self.pending.lock().insert(repo, head);
        self.notify.notify_one();
    }

    pub fn take(&self) -> HashMap<Did, Option<ObjectId>> {
        self.drain().collect()
    }

    pub(crate) fn drain(&self) -> impl Iterator<Item = (Did, Option<ObjectId>)> + use<> {
        let pending = mem::take(&mut *self.pending.lock());
        pending
            .into_iter()
            .map(|(repo, head)| (repo.into(), head.into()))
    }

    pub(crate) async fn changed(&self) {
        self.notify.notified().await;
    }
}

pub fn default_branch_head(default_branch: &str, refs: &[u8]) -> Option<ObjectId> {
    refs.split(|b| *b == b'\n').find_map(|line| {
        let line = std::str::from_utf8(line).ok()?.trim_end_matches('\r');
        let (oid, name) = line.split_once(' ')?;
        if name.strip_prefix("refs/heads/") != Some(default_branch) {
            return None;
        }
        ObjectId::from_hex(oid.as_bytes()).ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{did, oid};

    const REFS: &[u8] = b"4a0de78658a52a12568619dc14c64f9556219fa8 refs/heads/add-migrations
81158e200ff7e520a20b5e7505960cee4f35e4b3 refs/heads/master
c8d0d0ca1efa0cb5029cc8ee3ff21fa05ec835db refs/tags/master
";

    #[test]
    fn the_default_branch_head_is_read_from_the_listing() {
        assert_eq!(
            default_branch_head("master", REFS).map(|head| head.to_string()),
            Some("81158e200ff7e520a20b5e7505960cee4f35e4b3".into()),
        );
    }

    #[test]
    fn a_sha256_head_is_read_from_the_listing() {
        let head = "a".repeat(64);
        let refs = format!("{head} refs/heads/main\n");
        assert_eq!(
            default_branch_head("main", refs.as_bytes()).map(|head| head.to_string()),
            Some(head),
        );
    }

    #[test]
    fn a_missing_default_branch_has_no_head() {
        assert_eq!(default_branch_head("main", REFS), None);
        assert_eq!(default_branch_head("main", b""), None);
    }

    #[test]
    fn a_malformed_oid_is_not_a_head() {
        assert_eq!(
            default_branch_head("main", b"nothex refs/heads/main\n"),
            None
        );
    }

    #[test]
    fn compact_dids_and_sha256_heads_survive_the_pending_map() {
        let heads = RepoHeads::new();
        let head = ObjectId::Sha256([42; 32]);
        let repos = [
            "did:plc:abcd234567efghijklmnopqr",
            "did:web:example.com",
            "did:plc:ABCD234567efghijklmnopqr",
        ]
        .map(|raw| Did::new_owned(raw).unwrap());
        for repo in &repos {
            heads.observe(repo.clone(), Some(head));
        }
        let taken = heads.take();
        assert_eq!(taken.len(), repos.len());
        for repo in &repos {
            assert_eq!(taken[repo], Some(head));
        }
    }

    #[test]
    fn the_latest_observation_wins() {
        let heads = RepoHeads::new();
        heads.observe(did("a"), Some(oid('a')));
        heads.observe(did("a"), None);
        let taken = heads.take();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[&did("a")], None);
        assert!(heads.take().is_empty());
    }
}
