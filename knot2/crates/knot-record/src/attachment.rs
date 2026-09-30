use knot_types::BlobCid;
use serde::{Deserialize, Serialize, Serializer};

pub const MAX_UPLOAD_BYTES: u64 = 200_000_000;

pub const SNIFF_BYTES: usize = 512;

pub const OCTET_STREAM: &str = "application/octet-stream";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("An attachment of {sent} bytes is over the {max_bytes}-byte limit.")]
pub struct AttachmentTooBig {
    pub sent: u64,
    pub max_bytes: u64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MimeRefused {
    #[error("An attachment's `mimeType` is missing.")]
    Empty,
    #[error(
        "An attachment's `mimeType` is never html, and this one is {0}. Please use `application/octet-stream` instead."
    )]
    Html(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AttachmentMime(String);

impl AttachmentMime {
    pub fn new(mime: &str) -> Result<Self, MimeRefused> {
        match mime {
            "" => Err(MimeRefused::Empty),
            mime if mime.starts_with("text/html") || mime.starts_with("application/xhtml") => {
                Err(MimeRefused::Html(mime.to_owned()))
            }
            other => Ok(Self(other.to_owned())),
        }
    }

    pub fn detected(bytes: &[u8], hint: &str) -> Self {
        Self(
            match sniffed(bytes) {
                Some(mime) => mime,
                None => match hint {
                    "" | "*/*" => OCTET_STREAM,
                    hint if hint.starts_with("text/html")
                        || hint.starts_with("application/xhtml") =>
                    {
                        OCTET_STREAM
                    }
                    other => other,
                },
            }
            .to_owned(),
        )
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for AttachmentMime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

pub fn sniffed(bytes: &[u8]) -> Option<&'static str> {
    let prefix = &bytes[..bytes.len().min(SNIFF_BYTES)];
    match prefix {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        [b'B', b'M', size @ ..] if size.len() >= 4 && size[..4] != [0, 0, 0, 0] => {
            Some("image/bmp")
        }
        [b'%', b'P', b'D', b'F', ..] => Some("application/pdf"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("video/mp4"),
        text if svg(text) => Some("image/svg+xml"),
        _ => None,
    }
}

fn svg(prefix: &[u8]) -> bool {
    let bare = prefix
        .strip_prefix(b"\xEF\xBB\xBF".as_slice())
        .unwrap_or(prefix);
    let bare = bare.trim_ascii_start();
    bare.starts_with(b"<svg")
        || (bare.starts_with(b"<?xml") && bare.windows(4).any(|window| window == b"<svg"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AttachmentSize(u64);

impl AttachmentSize {
    pub const fn new(size: u64) -> Result<Self, AttachmentTooBig> {
        if size <= MAX_UPLOAD_BYTES {
            Ok(Self(size))
        } else {
            Err(AttachmentTooBig {
                sent: size,
                max_bytes: MAX_UPLOAD_BYTES,
            })
        }
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Attachment {
    cid: BlobCid,
    mime: AttachmentMime,
    size: AttachmentSize,
}

impl Attachment {
    pub const fn new(cid: BlobCid, mime: AttachmentMime, size: AttachmentSize) -> Self {
        Self { cid, mime, size }
    }

    pub const fn cid(&self) -> BlobCid {
        self.cid
    }

    pub fn mime(&self) -> &AttachmentMime {
        &self.mime
    }

    pub const fn size(&self) -> AttachmentSize {
        self.size
    }
}

#[derive(Serialize)]
struct AttachmentEncoding {
    #[serde(rename = "$type")]
    kind: &'static str,
    r#ref: BlobCid,
    #[serde(rename = "mimeType")]
    mime: String,
    size: AttachmentSize,
}

#[derive(Deserialize)]
struct AttachmentInput {
    #[serde(rename = "$type", default)]
    kind: Option<String>,
    r#ref: BlobCid,
    #[serde(rename = "mimeType")]
    mime: String,
    size: u64,
}

impl Serialize for Attachment {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        AttachmentEncoding {
            kind: "blob",
            r#ref: self.cid,
            mime: self.mime.as_str().to_owned(),
            size: self.size,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Attachment {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let sent = AttachmentInput::deserialize(deserializer)?;
        match sent.kind.as_deref() {
            Some("blob") | None => (),
            Some(other) => {
                return Err(serde::de::Error::custom(format!(
                    "An attachment's `$type` is `blob`, and this one is `{other}`."
                )));
            }
        }
        let mime = AttachmentMime::new(&sent.mime)
            .map_err(|refused| serde::de::Error::custom(refused.to_string()))?;
        let size = AttachmentSize::new(sent.size).map_err(serde::de::Error::custom)?;
        Ok(Self::new(sent.r#ref, mime, size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_CID: &str = "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku";

    fn sample() -> Attachment {
        let cid = BlobCid::new(cid::Cid::try_from(SAMPLE_CID).expect("the sample blob CID parses"))
            .expect("the sample blob CID is raw sha2-256");
        Attachment::new(
            cid,
            AttachmentMime::new("image/png").unwrap(),
            AttachmentSize::new(1_000_000).unwrap(),
        )
    }

    #[test]
    fn blob_ref_round_trips_through_json_stock_style() {
        let json = serde_json::to_value(sample()).unwrap();
        assert_eq!(json["$type"], "blob");
        assert_eq!(json["mimeType"], "image/png");
        assert_eq!(json["size"], 1_000_000);
        assert_eq!(json["ref"]["$link"], SAMPLE_CID);
        let back: Attachment = serde_json::from_value(json).unwrap();
        assert_eq!(back, sample());

        let custom: Attachment = serde_json::from_value(serde_json::json!({
            "$type": "blob",
            "ref": { "$link": SAMPLE_CID },
            "mimeType": "application/x-whelk-report",
            "size": 9,
        }))
        .unwrap();
        assert_eq!(custom.mime().as_str(), "application/x-whelk-report");

        let refused = serde_json::from_value::<Attachment>(serde_json::json!({
            "$type": "blob",
            "ref": { "$link": SAMPLE_CID },
            "mimeType": "text/html",
            "size": 9,
        }))
        .unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("An attachment's `mimeType` is never html"),
            "{refused}"
        );
    }

    #[test]
    fn blob_ref_round_trips_through_dag_cbor() {
        let bytes = crate::dag_cbor(&sample());
        let back: Attachment = serde_ipld_dagcbor::from_slice(&bytes).unwrap();
        assert_eq!(back, sample());
    }

    #[test]
    fn detection_trusts_the_bytes_then_sanitizes_the_hint() {
        let paper = b"%PDF-1.7\n%an academic paper\n";
        assert_eq!(
            AttachmentMime::detected(paper, "text/html").as_str(),
            "application/pdf",
            "Sniffed bytes win over any hint."
        );
        [
            ("", OCTET_STREAM),
            ("*/*", OCTET_STREAM),
            ("text/html; charset=utf-8", OCTET_STREAM),
            ("application/xhtml+xml", OCTET_STREAM),
            ("application/x-whelk-report", "application/x-whelk-report"),
        ]
        .iter()
        .for_each(|(hint, expected)| {
            assert_eq!(
                AttachmentMime::detected(b"mystery bytes", hint).as_str(),
                *expected,
                "Unsniffable bytes with hint {hint:?} become {expected}."
            );
        });
    }

    #[test]
    fn sniffing_matches_each_signature_and_rejects_every_truncation() {
        let signatures: [(&[u8], &str, usize); 8] = [
            (
                &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a],
                "image/png",
                4,
            ),
            (&[0xFF, 0xD8, 0xFF, 0xE0], "image/jpeg", 3),
            (&b"GIF87a"[..], "image/gif", 4),
            (
                &[b'R', b'I', b'F', b'F', 1, 2, 3, 4, b'W', b'E', b'B', b'P'],
                "image/webp",
                12,
            ),
            (&[b'B', b'M', 1, 2, 3, 4], "image/bmp", 6),
            (b"<svg xmlns=\"sh.tangled\"", "image/svg+xml", 4),
            (b"%PDF-1.7\n%a paper\n", "application/pdf", 4),
            (
                &[0, 0, 0, 32, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm'],
                "video/mp4",
                8,
            ),
        ];
        signatures.iter().for_each(|(signature, mime, needed)| {
            assert_eq!(
                sniffed(signature),
                Some(*mime),
                "{signature:?} reads as {mime}"
            );
            (1..*needed).for_each(|cut| {
                assert_eq!(
                    sniffed(&signature[..cut]),
                    None,
                    "A {cut}-byte prefix of {signature:?} doesn't sniff."
                );
            });
        });
        assert_eq!(
            sniffed(&[0x89, b'P', b'N', b'G', 0x0d]),
            Some("image/png"),
            "Sniffing reads a window of bytes, not the whole body."
        );
        assert_eq!(
            sniffed(b"<?xml version=\"1.0\"?>\n<svg xmlns=\"sh.tangled\""),
            Some("image/svg+xml"),
            "An XML declaration before the root still sniffs as SVG."
        );
    }

    #[test]
    fn size_has_one_bound_for_every_kind() {
        assert!(
            AttachmentSize::new(MAX_UPLOAD_BYTES).is_ok(),
            "An attachment can use the whole byte budget."
        );
        assert!(
            AttachmentSize::new(MAX_UPLOAD_BYTES + 1).is_err(),
            "One byte past the budget fails as `AttachmentTooBig`, whatever the bytes."
        );
    }
}
