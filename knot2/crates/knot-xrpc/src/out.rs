use knot_types::{Datetime, RecordCid, UnixSeconds};
use serde::{Deserialize, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

fn zoned(seconds: i64, offset_seconds: i32) -> chrono::DateTime<chrono::FixedOffset> {
    let offset = chrono::FixedOffset::east_opt(offset_seconds)
        .unwrap_or_else(|| chrono::FixedOffset::east_opt(0).expect("Zero offset is valid"));
    chrono::DateTime::from_timestamp(seconds, 0)
        .unwrap_or_default()
        .with_timezone(&offset)
}

pub(crate) fn rfc3339(at: UnixSeconds, offset_seconds: i32) -> String {
    zoned(at.get(), offset_seconds).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub(crate) fn datetime_of(at: UnixSeconds) -> Datetime {
    Datetime::new(
        chrono::DateTime::from_timestamp(at.get(), 0)
            .unwrap_or_default()
            .fixed_offset(),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CidString(cid::Cid);

impl CidString {
    #[cfg(test)]
    pub(crate) fn cid(&self) -> cid::Cid {
        self.0
    }

    pub(crate) fn record(self) -> Option<RecordCid> {
        RecordCid::new(self.0)
    }
}
impl From<cid::Cid> for CidString {
    fn from(cid: cid::Cid) -> Self {
        Self(cid)
    }
}

impl From<RecordCid> for CidString {
    fn from(cid: RecordCid) -> Self {
        Self(cid.cid())
    }
}

impl Serialize for CidString {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}

impl fmt::Display for CidString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0.to_string())
    }
}
impl<'de> Deserialize<'de> for CidString {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        cid::Cid::from_str(&raw)
            .map(Self)
            .map_err(serde::de::Error::custom)
    }
}

pub(crate) fn fold_subject(message: &str) -> String {
    message
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::rfc3339;
    use knot_types::UnixSeconds;

    const A_JUNE_INSTANT: UnixSeconds = UnixSeconds::new(1_717_236_600);

    #[test]
    fn rfc3339_renders_the_commits_own_offset_independent_of_the_host_zone() {
        assert!(rfc3339(A_JUNE_INSTANT, 7200).ends_with("+02:00"));
        assert!(rfc3339(A_JUNE_INSTANT, -18000).ends_with("-05:00"));
        assert!(rfc3339(A_JUNE_INSTANT, 0).ends_with('Z'));
    }
}
