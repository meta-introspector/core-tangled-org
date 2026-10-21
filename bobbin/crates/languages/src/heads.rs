use std::collections::HashMap;
use std::mem;

use gix_hash::ObjectId;
use jacquard_common::types::did::Did;
use parking_lot::Mutex;
use tokio::sync::Notify;
use tracing::debug;

#[derive(Default)]
pub struct RepoHeads {
    pending: Mutex<HashMap<Did, Option<ObjectId>>>,
    notify: Notify,
}

impl RepoHeads {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&self, repo: Did, head: Option<ObjectId>) {
        debug!(%repo, head = ?head.map(|head| head.to_string()), "observed default branch head");
        self.pending.lock().insert(repo, head);
        self.notify.notify_one();
    }

    pub fn take(&self) -> HashMap<Did, Option<ObjectId>> {
        mem::take(&mut *self.pending.lock())
    }

    pub(crate) async fn changed(&self) {
        self.notify.notified().await;
    }
}

pub fn default_branch_head(default_branch: &str, refs: &[u8]) -> Option<ObjectId> {
    let wanted = format!("refs/heads/{default_branch}");
    refs.split(|b| *b == b'\n').find_map(|line| {
        let line = std::str::from_utf8(line).ok()?.trim_end_matches('\r');
        let (oid, name) = line.split_once(' ')?;
        if name != wanted {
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
