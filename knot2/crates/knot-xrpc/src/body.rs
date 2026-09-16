use serde::de::{self, Deserializer};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

use knot_types::RefName;
use url::Url;

#[derive(Clone, Debug)]
pub(crate) struct SourceUrl(Url);

impl SourceUrl {
    pub(crate) fn from_url(url: Url) -> Result<Self, &'static str> {
        match url.scheme() == "https" && url.has_host() {
            true => Ok(Self(url)),
            false => Err("source must be an https url"),
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub(crate) fn as_url(&self) -> &Url {
        &self.0
    }
}

impl<'de> Deserialize<'de> for SourceUrl {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        parse_source_url(&raw).map_err(de::Error::custom)
    }
}

impl Serialize for SourceUrl {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.as_str())
    }
}

fn parse_source_url(raw: &str) -> Result<SourceUrl, &'static str> {
    let url = Url::parse(raw).map_err(|_| "source must be a valid url")?;
    SourceUrl::from_url(url)
}

#[derive(Clone)]
pub(crate) struct Source {
    pub(crate) url: SourceUrl,
    pub(crate) kind: crate::forks::SourceKind,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawSource {
    Url(String),
    Detailed {
        url: String,
        kind: crate::forks::SourceKind,
    },
}

// A sourceless repo is a plain repo not a bad request necessarily,
// so empty string / missing field both have to make `None`.
// bare url predates kinds and meant fork
pub(crate) fn optional_source<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Source>, D::Error> {
    Option::<RawSource>::deserialize(deserializer)?
        .map(|raw| match raw {
            RawSource::Url(url) => (url, crate::forks::SourceKind::Fork),
            RawSource::Detailed { url, kind } => (url, kind),
        })
        .filter(|(url, _)| !url.is_empty())
        .map(|(url, kind)| {
            parse_source_url(&url)
                .map(|url| Source { url, kind })
                .map_err(de::Error::custom)
        })
        .transpose()
}

knot_types::text_newtype! {
    pub(crate) struct Patch(String) => verbatim;
    pub(crate) struct CommitMessage(String) => verbatim;
    pub(crate) struct CommitBody(String) => verbatim;
}

pub(crate) struct ForkRef(RefName);

impl ForkRef {
    pub(crate) fn hidden_ref(&self, remote: &RemoteRef) -> Option<RefName> {
        RefName::new(format!("{}/{}", self.0.as_str(), remote.as_str())).ok()
    }
}

// Comes as a bare name,
// and `refs/hidden/` is the only place a fork staging ref is allowed to exist,
// so `Deserialize` prepends the prefix & `RefName::new` validates the whole string,
// therefore there's nothing to append after check.
impl<'de> Deserialize<'de> for ForkRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        RefName::new(format!("refs/hidden/{raw}"))
            .map(ForkRef)
            .map_err(|_| de::Error::custom("invalid fork ref"))
    }
}

pub(crate) struct RemoteRef(knot_types::BranchName);

impl RemoteRef {
    pub(crate) fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub(crate) fn head_ref(&self) -> RefName {
        self.0.head_ref()
    }
}

impl<'de> Deserialize<'de> for RemoteRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        knot_types::BranchName::new(raw)
            .map(RemoteRef)
            .map_err(|_| de::Error::custom("invalid remote ref"))
    }
}
