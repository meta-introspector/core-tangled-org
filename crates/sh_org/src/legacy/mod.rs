//! The `sh.tangled.*` lexicons as the network actually spells them.
//!
//! Copies of the generated records in the `lexicons` crate, loosened where real bodies
//! disagree with their own schema: `createdAt`, and the empty string the old appview wrote
//! wherever a field was meant to be absent. Everything else is still fatal on purpose, so it
//! shows up in `failed` rather than as silence.

pub mod sh_tangled;

use std::borrow::Cow;

use jacquard_common::types::string::Datetime;
use serde::de::IntoDeserializer;
use serde::{Deserialize, Deserializer};

/// `createdAt` however it is written: absent on a thousand records, an empty string on a
/// hundred more, `-00:00` on a few dozen. Anything unreadable is `None`, which leaves the
/// commit tid as the record's only clock — the fallback `ingest()` already makes.
pub fn created_at<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Datetime>, D::Error> {
    let Some(stamp) = Option::<Cow<'de, str>>::deserialize(d)? else {
        return Ok(None);
    };
    Ok(parse_stamp(&stamp))
}

/// A field the old appview wrote as `""` rather than leaving out. Harmless on a free-form
/// string, fatal on a validated one - an empty `preferredHandle` fails `Handle`'s regex and
/// takes the whole profile down with it.
///
/// Only the empty spelling is forgiven: anything else is handed to `T` as usual, so a value
/// that is merely wrong still fails.
pub fn empty_as_none<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let Some(raw) = Option::<Cow<'de, str>>::deserialize(d)? else {
        return Ok(None);
    };
    if raw.is_empty() {
        return Ok(None);
    }
    T::deserialize(raw.into_deserializer()).map(Some)
}

/// Label ops in the wild spell an empty operand list `null`.
pub fn null_as_empty<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
}

/// The same thing inside an array: `links` and `pinnedRepositories` are written at their
/// full lexicon length whatever the user filled in, so `["https://…", "", "", "", ""]`.
/// An array left with nothing in it is as absent as a missing one.
pub fn empty_items<'de, D, T>(d: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let Some(raw) = Option::<Vec<Cow<'de, str>>>::deserialize(d)? else {
        return Ok(None);
    };
    let items = raw
        .into_iter()
        .filter(|item| !item.is_empty())
        .map(|item| T::deserialize(item.into_deserializer()))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((!items.is_empty()).then_some(items))
}

/// The instant a `createdAt` denotes, normalised the way atproto's own `normalizeDatetime`
/// does. `Datetime`'s parser is not used: its ISO8601 regex reads a negative offset as
/// `-[0-9][1-9]`, so it rejects `-10:00` and reports every miss as `premature end of input`.
///
/// The two malformations that actually occur are normalised rather than dropped: `-00:00`,
/// which is RFC 3339 but disallowed by ISO 8601 and so by atproto, and a missing timezone,
/// read as UTC.
pub fn parse_stamp(stamp: &str) -> Option<Datetime> {
    let micros = chrono::DateTime::parse_from_rfc3339(stamp)
        .ok()
        .map(|dt| dt.timestamp_micros())
        .or_else(|| {
            stamp
                .parse::<chrono::NaiveDateTime>()
                .ok()
                .map(|dt| dt.and_utc().timestamp_micros())
        })?;
    datetime(micros)
}

/// atproto datetimes span years 0001 to 9999, and `Datetime` will not accept a year that
/// needs more than four digits. A garbage commit tid lands well outside both.
const CLOCK_MIN: i64 = -62_135_596_800_000_000;
const CLOCK_MAX: i64 = 253_402_300_799_999_999;

/// Canonical UTC, spelled out and re-parsed rather than handed to `Datetime::new`, which
/// rounds through i64 nanoseconds and panics before 1677 or after 2262.
pub fn datetime(micros: i64) -> Option<Datetime> {
    chrono::DateTime::from_timestamp_micros(micros.clamp(CLOCK_MIN, CLOCK_MAX))?
        .to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spellings `Datetime`'s own parser rejects, every one of them as
    /// "premature end of input": `-00:00`, any negative offset ending in zero, no zone.
    #[test]
    fn stamps_the_network_actually_carries() {
        for stamp in [
            "2026-05-05T12:19:15-00:00",
            "2026-05-05T12:19:15-10:00",
            "2026-05-05T12:19:15",
            "2026-05-05T12:19:15Z",
        ] {
            assert!(parse_stamp(stamp).is_some(), "{stamp}");
        }
        assert!(parse_stamp("").is_none());
        assert!(parse_stamp("yesterday").is_none());
    }

    /// the record that failed in production
    #[test]
    fn follow_with_a_negative_zero_offset() {
        let body = r#"{"$type":"sh.tangled.graph.follow","createdAt":"2026-05-05T12:19:15-00:00","subject":"did:plc:aricmhymgc7iucqyvqwshhtl"}"#;
        let follow: super::sh_tangled::GraphFollow = serde_json::from_str(body).unwrap();
        assert_eq!(
            follow.created_at.as_ref().map(|dt| dt.as_str()),
            Some("2026-05-05T12:19:15.000000Z")
        );
    }
}
