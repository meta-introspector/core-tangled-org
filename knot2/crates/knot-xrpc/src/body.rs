use serde::de::{self, Deserializer};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

use url::{Position, Url};

#[derive(Clone)]
pub(crate) struct SourceUrl(Url);

impl std::fmt::Debug for SourceUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("SourceUrl").finish_non_exhaustive()
    }
}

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

    pub(crate) fn without_fragment(&self) -> Self {
        let mut url = self.0.clone();
        url.set_fragment(None);
        Self(url)
    }

    pub(crate) fn same_remote(&self, other: &Self) -> bool {
        fn git_path(url: &Url) -> &str {
            let path = url.path();
            path.strip_suffix(".git").unwrap_or(path)
        }

        self.0[..Position::BeforePath] == other.0[..Position::BeforePath]
            && git_path(&self.0) == git_path(&other.0)
            && self.0[Position::AfterPath..] == other.0[Position::AfterPath..]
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

knot_types::text_newtype! {
    pub(crate) struct Patch(String) => verbatim;
    pub(crate) struct CommitMessage(String) => verbatim;
    pub(crate) struct CommitBody(String) => verbatim;
}
