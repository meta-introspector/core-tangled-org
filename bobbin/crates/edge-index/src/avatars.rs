use std::sync::Arc;

use bobbin_runtime::RuntimeHasher;
use jacquard_common::DefaultStr;
use jacquard_common::types::cid::IpldCid;
use jacquard_common::types::did::Did;
use lasso::{Spur, ThreadedRodeo};
use scc::HashMap as SccMap;

use crate::{AuthorId, EdgeStore};

/// a cidv1 with a sha-256 multihash in binary form, which atproto requires of blobs
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AvatarCid([u8; 36]);

impl AvatarCid {
    pub fn from_ipld(cid: &IpldCid) -> Option<Self> {
        cid.to_bytes().try_into().ok().map(Self)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

pub struct AvatarIndex {
    dids: Arc<ThreadedRodeo<Spur, RuntimeHasher>>,
    cids: SccMap<AuthorId, AvatarCid, RuntimeHasher>,
}

impl AvatarIndex {
    pub fn new(edges: &EdgeStore) -> Self {
        Self {
            dids: Arc::clone(&edges.did_interner),
            cids: SccMap::with_hasher(edges.hasher.clone()),
        }
    }

    pub fn apply(&self, did: &Did<DefaultStr>, cid: AvatarCid) {
        let author = AuthorId::from_spur(self.dids.get_or_intern(did.as_str()));
        self.cids.upsert_sync(author, cid);
    }

    pub fn remove(&self, did: &Did<DefaultStr>) -> bool {
        self.author(did)
            .is_some_and(|author| self.cids.remove_sync(&author).is_some())
    }

    pub fn get(&self, did: &Did<DefaultStr>) -> Option<AvatarCid> {
        self.cids.read_sync(&self.author(did)?, |_, cid| *cid)
    }

    pub fn len(&self) -> usize {
        self.cids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cids.is_empty()
    }

    fn author(&self, did: &Did<DefaultStr>) -> Option<AuthorId> {
        self.dids.get(did.as_str()).map(AuthorId::from_spur)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &str = "bafkreigh2akiscaildc7gnvtklbsfhdgwz72eolmpckbqr5ej26byp3uli";
    const JPEG: &str = "bafkreiedx5qqvn3xuvybdystmk5mgjvfokzfwvz7syhmtjmrb27opaotym";

    fn did(s: &str) -> Did<DefaultStr> {
        Did::new_owned(s).unwrap()
    }

    fn cid(s: &str) -> AvatarCid {
        AvatarCid::from_ipld(&s.parse().unwrap()).unwrap()
    }

    fn index() -> (EdgeStore, AvatarIndex) {
        let edges = EdgeStore::new(RuntimeHasher::default());
        let avatars = AvatarIndex::new(&edges);
        (edges, avatars)
    }

    #[test]
    fn an_avatar_is_kept_by_account() {
        let (_edges, avatars) = index();
        avatars.apply(&did("did:plc:pic"), cid(PNG));
        assert_eq!(avatars.get(&did("did:plc:pic")), Some(cid(PNG)));
        assert_eq!(avatars.get(&did("did:plc:other")), None);
        assert_eq!(avatars.len(), 1);
    }

    #[test]
    fn applying_again_replaces_the_previous_avatar() {
        let (_edges, avatars) = index();
        avatars.apply(&did("did:plc:pic"), cid(PNG));
        avatars.apply(&did("did:plc:pic"), cid(JPEG));
        assert_eq!(avatars.get(&did("did:plc:pic")), Some(cid(JPEG)));
        assert_eq!(avatars.len(), 1);
    }

    #[test]
    fn a_removed_avatar_is_gone() {
        let (_edges, avatars) = index();
        avatars.apply(&did("did:plc:pic"), cid(PNG));
        assert!(avatars.remove(&did("did:plc:pic")));
        assert_eq!(avatars.get(&did("did:plc:pic")), None);
        assert!(!avatars.remove(&did("did:plc:pic")));
        assert!(!avatars.remove(&did("did:plc:never")));
        assert!(avatars.is_empty());
    }

    #[test]
    fn the_cid_is_stored_as_its_binary_form() {
        let parsed: IpldCid = PNG.parse().unwrap();
        let stored = cid(PNG);
        assert_eq!(stored.as_bytes(), parsed.to_bytes().as_slice());
        assert_eq!(stored.as_bytes().len(), 36);
        let back = IpldCid::try_from(stored.as_bytes()).unwrap();
        assert_eq!(back.to_string(), PNG);
    }

    #[test]
    fn a_cid_of_another_shape_is_not_stored() {
        let v0: IpldCid = "QmdfTbBqBPQ7VNxZEYEj14VmRuZBkqFbiwReogJgS1zR1n"
            .parse()
            .unwrap();
        assert_eq!(AvatarCid::from_ipld(&v0), None);
    }

    #[test]
    fn accounts_share_the_edge_store_did_ids() {
        let (edges, avatars) = index();
        let author = edges.intern_did("did:plc:pic");
        avatars.apply(&did("did:plc:pic"), cid(PNG));
        assert_eq!(edges.lookup_did("did:plc:pic"), Some(author));
    }
}
