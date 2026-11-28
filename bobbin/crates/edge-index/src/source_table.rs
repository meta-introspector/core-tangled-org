use std::mem::size_of;

use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::AtUri;
use lasso::{Key, Spur};

use crate::dense::DenseInterner;
use crate::{
    AuthorId, CollectionId, EdgeStore, Interned, SourceId, SourceTag, source_authority_did,
};

const TID_ALPHABET: &[u8; 32] = b"234567abcdefghijklmnopqrstuvwxyz";
// tid reserves the top bit, leaving room for tags and 32-bit ids
const SELF_KEY: u64 = 1 << 63;
const DID_KEY: u64 = SELF_KEY | (1 << 32);
const TEXT_KEY: u64 = SELF_KEY | (2 << 32);
const KEY_TAG_MASK: u64 = !(u32::MAX as u64);

fn pack_tid(key: &str) -> Option<u64> {
    let [first, rest @ ..] = <&[u8; 13]>::try_from(key.as_bytes()).ok()?;
    let first = tid_digit(*first)?;
    if first >= 8 {
        return None;
    }
    rest.iter()
        .try_fold(first, |tid, &digit| Some((tid << 5) | tid_digit(digit)?))
}

fn tid_digit(digit: u8) -> Option<u64> {
    match digit {
        b'2'..=b'7' => Some(u64::from(digit - b'2')),
        b'a'..=b'z' => Some(u64::from(digit - b'a' + 6)),
        _ => None,
    }
}

fn unpack_tid(mut tid: u64) -> [u8; 13] {
    let mut key = [0; 13];
    for digit in key.iter_mut().rev() {
        *digit = TID_ALPHABET[(tid & 31) as usize];
        tid >>= 5;
    }
    key
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum PackedSource {
    Record {
        author: AuthorId,
        collection: CollectionId,
        key: u64,
    },
    Verbatim {
        author: Option<AuthorId>,
        uri: TextId,
    },
}

impl PackedSource {
    fn author(&self) -> Option<AuthorId> {
        match *self {
            Self::Record { author, .. } => Some(author),
            Self::Verbatim { author, .. } => author,
        }
    }
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<PackedSource>() == 16);

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum TextTag {}

type TextId = Interned<TextTag>;

pub(super) struct SourceTable {
    sources: DenseInterner<PackedSource, SourceTag>,
    text: DenseInterner<Box<str>, TextTag>,
}

impl SourceTable {
    pub(super) fn new() -> Self {
        Self {
            sources: DenseInterner::new(),
            text: DenseInterner::new(),
        }
    }

    pub(super) fn heap_bytes(&self) -> u64 {
        (self.sources.heap_bytes()
            + self.text.heap_bytes()
            + self.text.iter().map(|text| text.len()).sum::<usize>()) as u64
    }
}

fn pack_source(
    source: &AtUri<DefaultStr>,
    author: Option<AuthorId>,
    collection_id: impl FnOnce(&str) -> Option<CollectionId>,
    did_id: impl FnOnce(&Did<&str>) -> Option<AuthorId>,
    text_id: impl FnOnce(&str) -> Option<TextId>,
) -> Option<PackedSource> {
    let (Some(author), Some(collection), Some(rkey), None) = (
        author,
        source.collection(),
        source.rkey(),
        source.fragment(),
    ) else {
        return Some(PackedSource::Verbatim {
            author,
            uri: text_id(source.as_str())?,
        });
    };
    let collection = collection_id(collection.as_str())?;
    let rkey = rkey.as_str();
    let key = if rkey == "self" {
        SELF_KEY
    } else if let Some(tid) = pack_tid(rkey) {
        tid
    } else if rkey.starts_with("did:")
        && let Ok(did) = Did::new(rkey)
    {
        DID_KEY | did_id(&did)?.0.into_usize() as u64
    } else {
        TEXT_KEY | u64::from(text_id(rkey)?.index())
    };
    Some(PackedSource::Record {
        author,
        collection,
        key,
    })
}

impl EdgeStore {
    pub fn intern_source(&self, source: &AtUri<DefaultStr>) -> SourceId {
        self.intern_source_with_author(source).0
    }

    pub(super) fn intern_source_with_author(
        &self,
        source: &AtUri<DefaultStr>,
    ) -> (SourceId, Option<AuthorId>) {
        let author = source_authority_did(source).map(|did| self.intern_did(&did));
        let mut table = self.sources.write();
        let packed = pack_source(
            source,
            author,
            |collection| Some(self.intern_collection(collection)),
            |did| Some(self.intern_did(did)),
            |text| Some(table.text.intern(text, &self.hasher, |text| text.into())),
        )
        .expect("source is internable");
        (table.sources.intern(&packed, &self.hasher, |p| *p), author)
    }

    pub fn lookup_source(&self, source: &AtUri<DefaultStr>) -> Option<SourceId> {
        let author = match source_authority_did(source) {
            Some(did) => Some(self.lookup_did(&did)?),
            None => None,
        };
        let table = self.sources.read();
        let packed = pack_source(
            source,
            author,
            |collection| self.lookup_collection(collection),
            |did| self.lookup_did(did),
            |text| table.text.find(text, &self.hasher),
        )?;
        table.sources.find(&packed, &self.hasher)
    }

    pub fn sources_by_did(&self, did: &Did<DefaultStr>) -> Vec<AtUri<DefaultStr>> {
        let Some(author) = self.lookup_did(did) else {
            return Vec::new();
        };
        let ids: Vec<_> = self
            .sources
            .read()
            .sources
            .iter()
            .enumerate()
            .filter(|(_, source)| source.author() == Some(author))
            .map(|(i, _)| SourceId::from_raw(i as u32))
            .collect();
        ids.into_iter()
            .filter_map(|id| self.resolve_source(id))
            .collect()
    }

    pub(super) fn author_of(&self, source: SourceId) -> Option<AuthorId> {
        self.sources.read().sources.get(source)?.author()
    }

    pub(super) fn resolve_source(&self, source: SourceId) -> Option<AtUri<DefaultStr>> {
        let table = self.sources.read();
        let (author, collection, key) = match *table.sources.get(source)? {
            PackedSource::Record {
                author,
                collection,
                key,
            } => (author, collection, key),
            PackedSource::Verbatim { uri, .. } => {
                return AtUri::new_owned(table.text.get(uri)?.as_ref()).ok();
            }
        };
        let payload = key as u32;
        let did = self.did_interner.resolve(&author.0);
        let collection = self.resolve_collection(collection);
        let tid;
        let key = match key & KEY_TAG_MASK {
            SELF_KEY => "self",
            DID_KEY => self
                .did_interner
                .resolve(&Spur::try_from_usize(payload as usize)?),
            TEXT_KEY => table.text.get(TextId::from_raw(payload))?.as_ref(),
            _ => {
                tid = unpack_tid(key);
                str::from_utf8(&tid).expect("TID alphabet is ASCII")
            }
        };
        AtUri::from_parts_owned(did, collection, key).ok()
    }
}

#[cfg(test)]
mod tests {
    use bobbin_runtime::RuntimeHasher;
    use bobbin_testkit::at;

    use super::*;

    #[test]
    fn source_forms_round_trip_with_monotonic_ids() {
        let store = EdgeStore::new(RuntimeHasher::default());
        let records = [
            ("2222222222222", 0),
            ("bzzzzzzzzzzzz", i64::MAX as u64),
            ("c222222222222", TEXT_KEY),
            ("222222222222Z", TEXT_KEY),
            ("some_key", TEXT_KEY),
            ("did:invalid", TEXT_KEY),
            ("did:plc:teq", DID_KEY),
            ("self", SELF_KEY),
        ]
        .map(|(key, tag)| {
            (
                format!("at://did:plc:nel/org.tangled.feed.star/{key}"),
                Some(tag),
            )
        });
        let verbatim = [
            "at://did:plc:nel/org.tangled.actor.profile/self#/displayName",
            "at://did:plc:nel/org.tangled.actor.profile",
            "at://did:plc:nel",
            "at://witchcraft.systems/org.tangled.actor.profile/self",
        ]
        .map(|uri| (uri.to_owned(), None));
        for (index, (uri, expected_key)) in records.into_iter().chain(verbatim).enumerate() {
            let source = at(&uri);
            let id = store.intern_source(&source);
            assert_eq!(id.index() as usize, index);
            assert_eq!(store.intern_source(&source), id);
            assert_eq!(store.lookup_source(&source), Some(id));
            assert_eq!(store.resolve_source(id).unwrap().as_str(), uri);
            let table = store.sources.read();
            let packed = table.sources.get(id).unwrap();
            match (packed, expected_key) {
                (PackedSource::Record { key, .. }, Some(expected)) => {
                    let mask = if matches!(expected, TEXT_KEY | DID_KEY) {
                        KEY_TAG_MASK
                    } else {
                        u64::MAX
                    };
                    assert_eq!(key & mask, expected);
                }
                (PackedSource::Verbatim { .. }, None) => {}
                _ => panic!("unexpected source representation: {uri}"),
            }
        }
    }

    #[test]
    fn missing_source_lookup_does_not_intern_any_components() {
        let store = EdgeStore::new(RuntimeHasher::default());
        let existing = at("at://did:plc:nel/org.tangled.graph.follow/self");
        store.intern_source(&existing);
        let before = store.sources.read().heap_bytes();
        for uri in [
            "at://did:plc:unseen/org.tangled.graph.follow/self",
            "at://did:plc:nel/org.tangled.unseen/self",
            "at://did:plc:nel/org.tangled.graph.follow/did:plc:unseen",
            "at://did:plc:nel/org.tangled.graph.follow/other",
            "at://witchcraft.systems/org.tangled.graph.follow/self",
        ] {
            assert_eq!(store.lookup_source(&at(uri)), None);
        }
        assert_eq!(store.did_interner.len(), 1);
        assert_eq!(store.collection_interner.len(), 1);
        let table = store.sources.read();
        assert_eq!(table.sources.iter().len(), 1);
        assert_eq!(table.text.iter().len(), 0);
        assert_eq!(table.heap_bytes(), before);
    }
}
