use bobbin_types::edges::{ExtractError, Record};
use jacquard_common::BosStr;
use jacquard_common::types::nsid::Nsid;

pub fn decode_record<S: BosStr + AsRef<str>>(
    nsid: &Nsid<S>,
    bytes: &[u8],
) -> Result<Record, ExtractError> {
    Record::from_json_bytes(nsid, bytes).or_else(|canon_err| {
        if matches!(canon_err, ExtractError::UnknownCollection(_)) {
            return Err(canon_err);
        }
        normalize_record_fields(bytes)
            .and_then(|normalized| Record::from_json_bytes(nsid, &normalized).ok())
            .ok_or(canon_err)
    })
}

pub fn normalize_record_fields(bytes: &[u8]) -> Option<alloc::vec::Vec<u8>> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let reserialized = serde_json::to_vec(&value).ok()?;
    (reserialized.as_slice() != bytes).then_some(reserialized)
}

#[derive(serde::Deserialize)]
struct CreatedAt<'a> {
    #[serde(rename = "createdAt", borrow)]
    created_at: Option<&'a serde_json::value::RawValue>,
}

pub fn synthesize_created_at(bytes: &[u8], fallback_rfc3339: &str) -> Option<alloc::vec::Vec<u8>> {
    synthesize_created_at_with(bytes, || Some(fallback_rfc3339))
}

pub fn synthesize_created_at_with<T: Into<alloc::string::String>>(
    bytes: &[u8],
    fallback: impl FnOnce() -> Option<T>,
) -> Option<alloc::vec::Vec<u8>> {
    // a repeated or absent createdAt falls through to the full parse
    if let Ok(CreatedAt {
        created_at: Some(raw),
    }) = serde_json::from_slice(bytes)
        && raw.get() != "\"\""
    {
        return None;
    }
    let mut value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let obj = value.as_object_mut()?;
    let needs_fill = match obj.get("createdAt") {
        None => true,
        Some(serde_json::Value::String(s)) if s.is_empty() => true,
        _ => false,
    };
    if !needs_fill {
        return None;
    }
    obj.insert(
        "createdAt".to_owned(),
        serde_json::Value::String(fallback()?.into()),
    );
    let mut patched = alloc::vec::Vec::with_capacity(bytes.len() + 48);
    serde_json::to_writer(&mut patched, &value).ok()?;
    Some(patched)
}

extern crate alloc;

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::nsid;

    #[test]
    fn decode_passes_through_for_unaffected_nsids() {
        let json = br#"{"$type":"org.tangled.graph.follow","createdAt":"2026-05-01T00:00:00Z"}"#;
        let decoded = decode_record(&nsid("org.tangled.graph.follow"), json)
            .expect("follow must decode canon");
        assert!(matches!(decoded, Record::Follow(_)));
    }

    #[test]
    fn normalize_returns_none_for_invalid_json() {
        assert!(normalize_record_fields(b"{not json").is_none());
    }

    #[test]
    fn normalize_drops_repeated_dollar_type_key() {
        let json =
            br#"{"$type":"sh.tangled.repo.pull","title":"t","$type":"sh.tangled.repo.pull"}"#;
        let normalized =
            normalize_record_fields(json).expect("duplicate key must produce normalized output");
        let value: serde_json::Value = serde_json::from_slice(&normalized).expect("valid json");
        let obj = value.as_object().expect("object");
        assert_eq!(obj.len(), 2);
        assert_eq!(
            obj.get("$type"),
            Some(&serde_json::json!("sh.tangled.repo.pull"))
        );
        assert_eq!(obj.get("title"), Some(&serde_json::json!("t")));
    }

    #[test]
    fn normalize_keeps_last_value_for_repeated_keys() {
        let json = br#"{"$type":"sh.tangled.repo.issue","$type":"sh.tangled.repo.pull"}"#;
        let normalized =
            normalize_record_fields(json).expect("duplicate key must produce normalized output");
        let value: serde_json::Value = serde_json::from_slice(&normalized).expect("valid json");
        assert_eq!(
            value.get("$type"),
            Some(&serde_json::json!("sh.tangled.repo.pull")),
        );
    }

    #[test]
    fn synthesize_fills_empty_created_at_with_fallback() {
        let json = br#"{"$type":"sh.tangled.repo.issue","title":"meow","createdAt":""}"#;
        let patched = synthesize_created_at(json, "2026-05-01T00:00:00.000000Z")
            .expect("empty createdAt must be filled");
        let value: serde_json::Value = serde_json::from_slice(&patched).expect("valid json");
        assert_eq!(
            value.get("createdAt"),
            Some(&serde_json::json!("2026-05-01T00:00:00.000000Z")),
        );
    }

    #[test]
    fn synthesize_fills_missing_created_at_with_fallback() {
        let json = br#"{"$type":"sh.tangled.repo.issue","title":"meow"}"#;
        let patched = synthesize_created_at(json, "2026-05-01T00:00:00.000000Z")
            .expect("missing createdAt must be filled");
        let value: serde_json::Value = serde_json::from_slice(&patched).expect("valid json");
        assert_eq!(
            value.get("createdAt"),
            Some(&serde_json::json!("2026-05-01T00:00:00.000000Z")),
        );
    }

    #[test]
    fn synthesize_returns_none_when_created_at_already_set() {
        let json = br#"{"$type":"sh.tangled.repo.issue","createdAt":"2026-05-01T00:00:00Z"}"#;
        assert!(synthesize_created_at(json, "2026-04-01T00:00:00Z").is_none());
        assert!(
            synthesize_created_at_with::<String>(json, || panic!("timestamp already set"))
                .is_none()
        );
        assert!(synthesize_created_at_with::<String>(b"{}", || None).is_none());
    }

    #[test]
    fn synthesize_returns_none_for_non_string_created_at() {
        let json = br#"{"$type":"sh.tangled.repo.issue","createdAt":null}"#;
        assert!(synthesize_created_at(json, "2026-04-01T00:00:00Z").is_none());
    }

    #[test]
    fn synthesize_keeps_the_last_of_repeated_created_at() {
        let json = br#"{"createdAt":"2026-05-01T00:00:00Z","createdAt":""}"#;
        let patched = synthesize_created_at(json, "2026-04-01T00:00:00Z")
            .expect("the last createdAt is empty");
        assert_eq!(patched, br#"{"createdAt":"2026-04-01T00:00:00Z"}"#);
        let json = br#"{"createdAt":"","createdAt":"2026-05-01T00:00:00Z"}"#;
        assert!(synthesize_created_at(json, "2026-04-01T00:00:00Z").is_none());
    }

    #[test]
    fn synthesize_returns_none_for_a_non_object() {
        assert!(synthesize_created_at(b"[1]", "2026-04-01T00:00:00Z").is_none());
        assert!(synthesize_created_at(b"{not json", "2026-04-01T00:00:00Z").is_none());
    }

    #[test]
    fn an_unknown_collection_is_unknown_after_normalizing_too() {
        let json = br#"{"$type":"sh.tangled.repo","$type":"sh.tangled.repo"}"#;
        assert!(matches!(
            decode_record(&nsid("sh.tangled.repo"), json),
            Err(ExtractError::UnknownCollection(_))
        ));
    }

    #[test]
    fn try_decode_recovers_canon_ticket_with_duplicate_dollar_type() {
        use bobbin_types::org_tangled::track::ticket::TicketTitle;
        let json = br#"{"$type":"org.tangled.track.ticket","createdAt":"2026-05-01T00:00:00Z","title":{"$type":"org.tangled.markup.markdown#inline","text":"meow"},"state":"open","$type":"org.tangled.track.ticket"}"#;
        let decoded = decode_record(&nsid("org.tangled.track.ticket"), json)
            .expect("duplicate $type ticket must normalize-recover");
        match decoded {
            Record::Ticket(t) => assert!(
                matches!(&t.title, TicketTitle::MarkdownInline(title) if title.text.as_str() == "meow")
            ),
            other => panic!("expected ticket, got {other:?}"),
        }
    }
}
