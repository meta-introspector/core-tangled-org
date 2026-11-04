use std::fmt;
use std::str::FromStr;

use knot_types::{ParseError, RepoDid};

knot_types::scalar_newtype! {
    pub struct RefEpoch(u64);
    pub struct RefGeneration(u64);
}

mod shard_part {
    use std::fmt;

    use knot_types::ParseError;

    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct ShardPart(String);

    impl ShardPart {
        pub fn new(raw: &str) -> Result<Self, ParseError> {
            (!matches!(raw, "." | "..") && !raw.contains(['/', '\\', '\0']))
                .then(|| Self(raw.to_string()))
                .ok_or_else(|| ParseError::Invalid {
                    kind: "shard component",
                    value: raw.to_string(),
                })
        }

        pub(crate) fn as_str(&self) -> &str {
            &self.0
        }
    }

    impl fmt::Debug for ShardPart {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_tuple("ShardPart").field(&self.0.as_str()).finish()
        }
    }
}

use shard_part::ShardPart;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StorableRepoDid {
    method: ShardPart,
    shard: ShardPart,
    remainder: ShardPart,
}

impl StorableRepoDid {
    pub fn from_did(did: &RepoDid) -> Result<Self, ParseError> {
        let (method, shard, remainder) =
            split_shard(did.as_str()).ok_or_else(|| ParseError::Invalid {
                kind: "shardable repo DID",
                value: did.as_str().to_string(),
            })?;
        Ok(Self {
            method: ShardPart::new(method)?,
            shard: ShardPart::new(shard)?,
            remainder: ShardPart::new(remainder)?,
        })
    }

    pub fn did(&self) -> RepoDid {
        RepoDid::new(format!(
            "did:{}:{}{}",
            self.method.as_str(),
            self.shard.as_str(),
            self.remainder.as_str(),
        ))
        .expect("shard components oughtta rebuild into the DID they once were. we can rebuild him.")
    }

    pub fn shard_parts(&self) -> (&str, &str, &str) {
        (
            self.method.as_str(),
            self.shard.as_str(),
            self.remainder.as_str(),
        )
    }
}

fn split_shard(did: &str) -> Option<(&str, &str, &str)> {
    let mut parts = did.splitn(3, ':');
    parts.next()?;
    let method = parts.next()?;
    let msid = parts.next()?;
    let split = msid
        .char_indices()
        .nth(2)
        .map(|(index, _)| index)
        .unwrap_or(msid.len());
    let (shard, remainder) = msid.split_at(split);
    Some((method, shard, remainder))
}

impl From<StorableRepoDid> for RepoDid {
    fn from(repo: StorableRepoDid) -> Self {
        repo.did()
    }
}

impl FromStr for StorableRepoDid {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_did(&RepoDid::new(s)?)
    }
}

impl fmt::Debug for StorableRepoDid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("StorableRepoDid")
            .field(&self.did().as_str())
            .finish()
    }
}

impl fmt::Display for StorableRepoDid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.did().as_str())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn id(raw: &str) -> StorableRepoDid {
        raw.parse().unwrap()
    }

    #[test]
    fn how_i_expect_our_stupid_dids_to_look_when_cut_up() {
        let repo = id("did:plc:squid");
        assert_eq!(repo.shard_parts(), ("plc", "sq", "uid"));
        let repo = id("did:web:oyster.cafe");
        assert_eq!(repo.shard_parts(), ("web", "oy", "ster.cafe"));
    }

    #[test]
    fn bad_did_byebye() {
        [
            "did:plc:....",
            "did:web:..",
            "did:plc:.",
            "did:plc:..anything",
            "did:plc:a/b",
            "did:web:a\\b",
            "did:plc:a\0b",
        ]
        .into_iter()
        .for_each(|raw| {
            assert!(
                raw.parse::<StorableRepoDid>().is_err(),
                "{raw} mustn't become a StorableRepoDid or else we have a security hole"
            );
        });
    }

    #[test]
    fn good_did_goes_in_comes_back_out() {
        let repo = id("did:web:oyster.cafe");
        assert_eq!(repo.did().as_str(), "did:web:oyster.cafe");
        assert_eq!(repo.to_string(), "did:web:oyster.cafe");
        assert_eq!(
            "did:web:oyster.cafe".parse::<StorableRepoDid>().unwrap(),
            repo
        );
        let set = HashSet::from([repo.clone()]);
        assert!(set.contains(&repo));
        assert_eq!(RepoDid::from(repo).as_str(), "did:web:oyster.cafe");
    }

    #[test]
    fn did_web_canonicalizes_before_shard() {
        let repo = id("did:web:OYSTER.cafe");
        assert_eq!(repo.did().as_str(), "did:web:oyster.cafe");
        assert_eq!(repo.shard_parts(), ("web", "oy", "ster.cafe"));
    }

    #[test]
    fn from_did_fn_only_should_run_shard_check() {
        let did = RepoDid::new("did:plc:limpet").unwrap();
        assert_eq!(
            StorableRepoDid::from_did(&did).unwrap().did().as_str(),
            "did:plc:limpet"
        );
        let hostile = RepoDid::new("did:plc:....").unwrap();
        assert!(StorableRepoDid::from_did(&hostile).is_err());
    }

    #[test]
    fn invalid_did_grammar_never_even_makes_it_to_shard_check() {
        assert!("not-a-did".parse::<StorableRepoDid>().is_err());
        assert!("did:plc:".parse::<StorableRepoDid>().is_err());
    }
}
