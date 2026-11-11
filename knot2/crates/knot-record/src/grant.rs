use std::collections::BTreeMap;

use knot_types::{AccountDid, DidRkey, MstKey, UnixSeconds};
use serde::Serialize;

use crate::{CreatedAt, RecordBody, encoded};

pub const MEMBER_COLLECTION: &str = "org.tangled.knot.member";

pub const COLLABORATOR_COLLECTION: &str = "org.tangled.graph.collaborator";

pub const BLOCK_COLLECTION: &str = "org.tangled.knot.block";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantCollection {
    Member,
    Collaborator,
    Block,
}

impl GrantCollection {
    pub fn nsid(&self) -> &'static str {
        match self {
            Self::Member => MEMBER_COLLECTION,
            Self::Collaborator => COLLABORATOR_COLLECTION,
            Self::Block => BLOCK_COLLECTION,
        }
    }

    pub fn records(&self) -> knot_types::RecordCollection {
        knot_types::RecordCollection::new(self.nsid()).expect("A grant collection is a valid nsid")
    }

    pub fn surface(&self) -> &'static str {
        match self {
            Self::Member => "members",
            Self::Collaborator => "collaborators",
            Self::Block => "blocklist",
        }
    }
}

#[derive(Serialize)]
struct GrantEncoding<'a> {
    #[serde(rename = "$type")]
    record_type: &'a str,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(rename = "x-tngl-editor", skip_serializing_if = "Option::is_none")]
    editor: Option<&'a AccountDid>,
}

pub fn record_body(
    collection: GrantCollection,
    created_at: UnixSeconds,
    editor: Option<&AccountDid>,
) -> Result<RecordBody, String> {
    CreatedAt::at(created_at)
        .map_err(|error| error.to_string())
        .and_then(|created_at| {
            encoded(&GrantEncoding {
                record_type: collection.nsid(),
                created_at: &created_at,
                editor,
            })
            .map_err(|error| error.to_string())
        })
}

pub fn record_key(subject: &AccountDid, collection: GrantCollection) -> Result<MstKey, String> {
    DidRkey::new(subject.as_str())
        .map_err(|error| error.to_string())
        .and_then(|rkey| {
            MstKey::new(format!("{}/{}", collection.nsid(), rkey.as_str()))
                .map_err(|error| error.to_string())
        })
}

pub fn bodies<'a>(
    entries: impl IntoIterator<Item = (&'a AccountDid, UnixSeconds)>,
    collection: GrantCollection,
) -> BTreeMap<MstKey, RecordBody> {
    entries
        .into_iter()
        .filter_map(|(subject, offered_at)| {
            let key = record_key(subject, collection);
            let Ok(key) = key else {
                tracing::warn!(
                    subject = subject.as_str(),
                    "a subject that isn't valid as a record key is skipped, and its access \
                         stays on the grant list"
                );
                return None;
            };
            record_body(collection, offered_at, None)
                .map(|body| (key, body))
                .inspect_err(|error| {
                    tracing::warn!(
                        subject = subject.as_str(),
                        %error,
                        "an offer that won't render is skipped, and its access stays on the grant list"
                    )
                })
                .ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {

    use super::*;

    fn subject(did: &str) -> AccountDid {
        AccountDid::new(did).unwrap()
    }

    fn stamped(did: &AccountDid, secs: i64) -> (&AccountDid, UnixSeconds) {
        (did, UnixSeconds::new(secs))
    }

    #[test]
    fn a_grant_list_entry_becomes_one_record_keyed_by_its_subject() {
        let whelk = subject("did:plc:whelk");
        let rendered = bodies(
            [stamped(&whelk, 1_700_000_000)],
            GrantCollection::Collaborator,
        );
        let (key, body) = rendered.iter().next().unwrap();
        assert_eq!(key.as_str(), "org.tangled.graph.collaborator/did:plc:whelk");
        let decoded: BTreeMap<String, String> =
            serde_ipld_dagcbor::from_slice(body.as_bytes()).unwrap();
        assert_eq!(
            decoded,
            BTreeMap::from([
                ("$type".into(), COLLABORATOR_COLLECTION.into()),
                ("createdAt".into(), "2023-11-14T22:13:20Z".into()),
            ])
        );
        assert_eq!(
            bodies([stamped(&whelk, 1_700_000_000)], GrantCollection::Member),
            bodies([stamped(&whelk, 1_700_000_000)], GrantCollection::Member),
            "the same grant list entry renders the same bytes, so a re-sync is a no-op"
        );
        assert_ne!(
            bodies([stamped(&whelk, 1_800_000_000)], GrantCollection::Member),
            bodies([stamped(&whelk, 1_700_000_000)], GrantCollection::Member),
            "a re-offer over a new stamp renders new bytes"
        );
    }

    #[test]
    fn an_entry_that_cant_become_a_record_is_skipped_alone() {
        let whelk = subject("did:plc:whelk");
        let encoded = bodies(
            [
                stamped(
                    &subject(&format!("did:web:{}.oyster.cafe", "a".repeat(300))),
                    1,
                ),
                stamped(&subject("did:web:knot.nel.pet:8080"), 2),
                stamped(&whelk, i64::MIN),
                stamped(&whelk, 1_700_000_000),
            ],
            GrantCollection::Member,
        );
        assert_eq!(
            encoded.len(),
            1,
            "only the entry that can't become a record is skipped, and the rest of the grant \
             list still gets its records"
        );
        assert!(
            encoded
                .keys()
                .all(|key| key.as_str().ends_with(whelk.as_str()))
        );
    }
}
