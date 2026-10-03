use knot_types::{OwnerDid, RepoDid, RepoPath, RepoRkey};
use serde::de::{self, Deserialize, DeserializeOwned, Deserializer};

use crate::error::WireError;

// same path axum's Query takes, so a malformed query reads the same on either knot
pub fn parse_query<T: DeserializeOwned>(query: &str) -> Result<T, WireError> {
    let deserializer =
        serde_urlencoded::Deserializer::new(form_urlencoded::parse(query.as_bytes()));
    serde_path_to_error::deserialize(deserializer).map_err(|error| {
        WireError::invalid_request(format!("Failed to deserialize query string: {error}"))
    })
}

// Each route's default and its limit are included in the type,
// such that a limit that is ok on one endpoint
// can't be spent on another one with a lower roof.
#[derive(Clone, Copy)]
pub struct Limit<const DEFAULT: usize, const MAX: usize>(usize);

impl<const DEFAULT: usize, const MAX: usize> Limit<DEFAULT, MAX> {
    pub fn get(self) -> usize {
        self.0
    }
}

impl<const DEFAULT: usize, const MAX: usize> Default for Limit<DEFAULT, MAX> {
    fn default() -> Self {
        Limit(DEFAULT)
    }
}

impl<'de, const DEFAULT: usize, const MAX: usize> Deserialize<'de> for Limit<DEFAULT, MAX> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        if raw.is_empty() {
            return Ok(Limit(DEFAULT));
        }
        let value = raw
            .parse::<i64>()
            .map_err(|_| de::Error::custom("limit must be an integer"))?;
        Ok(Limit(usize::try_from(value).unwrap_or(0).min(MAX).max(1)))
    }
}

knot_types::scalar_newtype! {
    #[derive(Default)]
    pub struct Offset(usize);
}

impl<'de> Deserialize<'de> for Offset {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        if raw.is_empty() {
            return Ok(Offset::new(0));
        }
        raw.parse::<usize>()
            .map(Offset::new)
            .map_err(|_| de::Error::custom("cursor must be an integer"))
    }
}

knot_types::scalar_newtype! {
    pub struct Total(usize);
}

pub fn next_cursor<const DEFAULT: usize, const MAX: usize>(
    offset: Offset,
    limit: Limit<DEFAULT, MAX>,
    total: Total,
) -> Option<String> {
    offset
        .get()
        .checked_add(limit.get())
        .filter(|&end| end < total.get())
        .map(|end| end.to_string())
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Desc,
    Asc,
}

impl Order {
    pub fn descending(self) -> bool {
        matches!(self, Order::Desc)
    }
}

impl<'de> Deserialize<'de> for Order {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)?.as_str() {
            "" | "desc" => Ok(Order::Desc),
            "asc" => Ok(Order::Asc),
            _ => Err(de::Error::custom("order must be 'asc' or 'desc'")),
        }
    }
}

pub enum RepoArg {
    Did(RepoDid),
    OwnerRkey { owner: OwnerDid, rkey: RepoRkey },
}

impl RepoArg {
    pub fn basename(&self) -> &str {
        match self {
            RepoArg::Did(did) => did.as_str(),
            RepoArg::OwnerRkey { rkey, .. } => rkey.as_str(),
        }
    }

    pub fn to_param(&self) -> String {
        match self {
            RepoArg::Did(did) => did.as_str().to_string(),
            RepoArg::OwnerRkey { owner, rkey } => format!("{}/{}", owner.as_str(), rkey.as_str()),
        }
    }
}

impl<'de> Deserialize<'de> for RepoArg {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        if !raw.starts_with("did:") {
            return Err(de::Error::custom(
                "missing or invalid repo parameter, expected repo DID",
            ));
        }
        Ok(match raw.split_once('/') {
            None => RepoArg::Did(RepoDid::new(raw).map_err(de::Error::custom)?),
            Some((owner, rkey)) => RepoArg::OwnerRkey {
                owner: OwnerDid::new(owner).map_err(de::Error::custom)?,
                rkey: RepoRkey::new(rkey).map_err(de::Error::custom)?,
            },
        })
    }
}

const MAX_REVSPEC_BYTES: usize = 4096;

#[derive(Clone, Default)]
pub struct Revspec(String);

impl Revspec {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Revspec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        match raw.len() <= MAX_REVSPEC_BYTES && !raw.chars().any(char::is_control) {
            true => Ok(Self(raw)),
            false => Err(de::Error::custom("invalid revision")),
        }
    }
}

#[derive(Default)]
pub struct BranchArg(Option<knot_types::BranchName>);

impl BranchArg {
    pub fn get(&self) -> Option<&knot_types::BranchName> {
        self.0.as_ref()
    }
}

impl<'de> serde::Deserialize<'de> for BranchArg {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)? {
            raw if raw.is_empty() => Ok(Self(None)),
            raw => knot_types::BranchName::new(raw)
                .map(|name| Self(Some(name)))
                .map_err(de::Error::custom),
        }
    }
}

#[derive(Default)]
pub struct TagArg(Option<knot_types::TagName>);

impl TagArg {
    pub fn get(&self) -> Option<&knot_types::TagName> {
        self.0.as_ref()
    }
}

impl<'de> serde::Deserialize<'de> for TagArg {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)? {
            raw if raw.is_empty() => Ok(Self(None)),
            raw => {
                let short = raw.strip_prefix("refs/tags/").unwrap_or(&raw);
                knot_types::TagName::new(short)
                    .map(|name| Self(Some(name)))
                    .map_err(de::Error::custom)
            }
        }
    }
}

#[derive(Default)]
pub enum TreePath {
    #[default]
    Root,
    At(RepoPath),
    Outside(String),
}

impl TreePath {
    pub fn as_str(&self) -> &str {
        match self {
            TreePath::Root => "",
            TreePath::At(path) => path.as_str(),
            TreePath::Outside(raw) => raw,
        }
    }

    pub fn dir(&self) -> Option<Option<&RepoPath>> {
        match self {
            TreePath::Root => Some(None),
            TreePath::At(path) => Some(Some(path)),
            TreePath::Outside(_) => None,
        }
    }

    pub fn file(&self) -> Option<&RepoPath> {
        match self {
            TreePath::At(path) => Some(path),
            TreePath::Root | TreePath::Outside(_) => None,
        }
    }
}

impl<'de> Deserialize<'de> for TreePath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(match raw.is_empty() {
            true => TreePath::Root,
            false => match RepoPath::new(&raw) {
                Ok(path) => TreePath::At(path),
                Err(_) => TreePath::Outside(raw),
            },
        })
    }
}

#[derive(Default)]
pub struct RawFlag(bool);

impl RawFlag {
    pub fn requested(&self) -> bool {
        self.0
    }
}

impl<'de> Deserialize<'de> for RawFlag {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(RawFlag(String::deserialize(deserializer)? == "true"))
    }
}
