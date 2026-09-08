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
                        .expect(concat!("interned ", $label, " is valid ", $label))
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
pub(crate) struct RecordKey([u8; TID_BYTES]);

impl RecordKey {
    pub(crate) fn of(value: &RecordRkey) -> Self {
        Self(
            <[u8; TID_BYTES]>::try_from(value.as_str().as_bytes())
                .expect("a record key is a TID of thirteen bytes"),
        )
    }

    pub(crate) fn rkey(self) -> RecordRkey {
        RecordRkey::new(std::str::from_utf8(&self.0).expect("record key bytes are TID ASCII"))
            .expect("record key bytes spell a TID")
    }
}
