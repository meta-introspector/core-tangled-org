use std::sync::Arc;

use knot_types::{AccountDid, OwnerDid, RecordCollection, RecordRkey, RepoDid, RepoName, RepoRkey};
use lasso::{Spur, ThreadedRodeo};

#[derive(Debug, Clone, Default)]
pub(crate) struct Interner(Arc<ThreadedRodeo>);

impl Interner {
    pub(crate) fn new() -> Self {
        Self(Arc::new(ThreadedRodeo::new()))
    }
}

macro_rules! interned {
    (@lookup $key:ident of $value:ty { $intern:ident, $get:ident }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub(crate) struct $key(Spur);

        impl Interner {
            pub(crate) fn $intern(&self, value: &$value) -> $key {
                $key(self.0.get_or_intern(value.as_str()))
            }

            pub(crate) fn $get(&self, value: &$value) -> Option<$key> {
                self.0.get(value.as_str()).map($key)
            }
        }
    };
    ($(
        $key:ident of $value:ty {
            $intern:ident, $get:ident $(, $resolve:ident, $label:literal)?
        }
    )+) => {$(
        interned!(@lookup $key of $value { $intern, $get });

        $(
            impl Interner {
                pub(crate) fn $resolve(&self, key: $key) -> $value {
                    <$value>::new(self.0.resolve(&key.0))
                        .expect(concat!("Interned ", $label, " is valid ", $label))
                }
            }
        )?
    )+};
}

interned! {
    AccountKey of AccountDid { intern_account, account, resolve_account, "account DID" }
    RepoKey of RepoDid { intern_repo, repo, resolve_repo, "repo DID" }
    OwnerKey of OwnerDid { intern_owner, owner, resolve_owner, "owner DID" }
    RkeyKey of RepoRkey { intern_rkey, rkey, resolve_rkey, "rkey" }
    NameKey of RepoName { intern_name, name }
    CollectionKey of RecordCollection { intern_collection, collection, resolve_collection, "record collection" }
}

const TID_BYTES: usize = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum RecordKey {
    Tid([u8; TID_BYTES]),
    Slug(Spur),
}

fn tid_bytes(value: &RecordRkey) -> Option<[u8; TID_BYTES]> {
    let tid_shaped = match value {
        RecordRkey::Minted(_) => true,
        RecordRkey::Composed(key) => {
            matches!(RecordRkey::new(key.as_str()), Ok(RecordRkey::Minted(_)))
        }
        RecordRkey::Subject(_) => false,
    };
    tid_shaped.then(|| {
        <[u8; TID_BYTES]>::try_from(value.as_str().as_bytes())
            .expect("A TID-shaped record key is thirteen bytes")
    })
}

impl Interner {
    pub(crate) fn key_of(&self, value: &RecordRkey) -> RecordKey {
        match tid_bytes(value) {
            Some(bytes) => RecordKey::Tid(bytes),
            None => RecordKey::Slug(self.0.get_or_intern(value.as_str())),
        }
    }

    pub(crate) fn known_key(&self, value: &RecordRkey) -> Option<RecordKey> {
        match tid_bytes(value) {
            Some(bytes) => Some(RecordKey::Tid(bytes)),
            None => self.0.get(value.as_str()).map(RecordKey::Slug),
        }
    }

    pub(crate) fn key_str(&self, key: RecordKey) -> String {
        match key {
            RecordKey::Tid(bytes) => std::str::from_utf8(&bytes)
                .expect("Record key bytes are TID ASCII")
                .to_owned(),
            RecordKey::Slug(spur) => self.0.resolve(&spur).to_owned(),
        }
    }
}
