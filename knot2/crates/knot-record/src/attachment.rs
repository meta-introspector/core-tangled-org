use knot_types::BlobCid;
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};

pub const IMAGE_EMBED: &str = "org.tangled.markup.embed.image";

pub const VIDEO_EMBED: &str = "org.tangled.markup.embed.video";

pub const MAX_IMAGE_BYTES: u64 = 1_000_000;

pub const MAX_VIDEO_BYTES: u64 = 5_000_000;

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
            mime if html(mime) => Err(MimeRefused::Html(mime.to_owned())),
            other => Ok(Self(other.to_owned())),
        }
    }

    pub fn detected(bytes: &[u8], hint: &str) -> Self {
        Self(
            match sniffed(bytes) {
                Some(mime) => mime,
                None => match hint {
                    "" | "*/*" => OCTET_STREAM,
                    hint if html(hint) => OCTET_STREAM,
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

fn html(mime: &str) -> bool {
    mime.starts_with("text/html") || mime.starts_with("application/xhtml")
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
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => bmff(prefix),
        text if svg(text) => Some("image/svg+xml"),
        _ => None,
    }
}

fn bmff(prefix: &[u8]) -> Option<&'static str> {
    let (header, size) = match u32::from_be_bytes(*prefix.first_chunk()?) {
        0 => (8, prefix.len()),
        1 => {
            let size = u64::from_be_bytes(*prefix.get(8..)?.first_chunk()?);
            (16, usize::try_from(size).unwrap_or(usize::MAX))
        }
        size => (8, size as usize),
    };
    let payload = prefix.get(header..size.min(prefix.len()))?;
    let major = payload.first_chunk()?;
    let (compatible, _) = payload.get(8..)?.as_chunks::<4>();
    let mut heif = None;
    let mut mp4 = false;
    for brand in std::iter::once(major).chain(compatible.iter()) {
        match brand {
            b"avif" | b"avis" => return Some("image/avif"),
            b"heic" | b"heix" => return Some("image/heic"),
            b"hevc" | b"hevx" => return Some("image/heic-sequence"),
            b"mif1" => {
                heif.get_or_insert("image/heif");
            }
            b"msf1" => {
                heif.get_or_insert("image/heif-sequence");
            }
            b"isom" | [b'i', b's', b'o', b'2'..=b'9'] | b"mp41" | b"mp42" | b"avc1" | b"M4V " => {
                mp4 = true
            }
            _ => {}
        }
    }
    heif.or(mp4.then_some("video/mp4"))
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

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EmbedRefused {
    #[error("A markup embed's `mimeType` is image/* or video/mp4, and this one is {0}.")]
    Mime(String),
    #[error(
        "A {kind} markup embed takes {takes} attachments, and this one's `mimeType` is {mime}."
    )]
    Wrapped {
        kind: &'static str,
        takes: &'static str,
        mime: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbedKind {
    Image,
    Video,
}

#[derive(Clone, Copy)]
struct EmbedSpec {
    kind: EmbedKind,
    r#type: &'static str,
    field: &'static str,
    takes: &'static str,
    max_bytes: u64,
}

const EMBED_SPECS: [EmbedSpec; 2] = [
    EmbedSpec {
        kind: EmbedKind::Image,
        r#type: IMAGE_EMBED,
        field: "image",
        takes: "image/*",
        max_bytes: MAX_IMAGE_BYTES,
    },
    EmbedSpec {
        kind: EmbedKind::Video,
        r#type: VIDEO_EMBED,
        field: "video",
        takes: "video/mp4",
        max_bytes: MAX_VIDEO_BYTES,
    },
];

impl EmbedKind {
    const fn spec(self) -> EmbedSpec {
        EMBED_SPECS[self as usize]
    }

    pub const fn r#type(self) -> &'static str {
        self.spec().r#type
    }

    const fn field(self) -> &'static str {
        self.spec().field
    }

    pub const fn max_bytes(self) -> u64 {
        self.spec().max_bytes
    }

    pub fn takes(self) -> &'static str {
        self.spec().takes
    }

    pub fn accepts(self, mime: &str) -> bool {
        let takes = self.spec().takes;
        match takes.strip_suffix('*') {
            Some(prefix) => mime.starts_with(prefix),
            None => mime == takes,
        }
    }

    fn of(mime: &str) -> Result<Self, EmbedRefused> {
        EMBED_SPECS
            .iter()
            .find(|spec| spec.kind.accepts(mime))
            .map(|spec| spec.kind)
            .ok_or_else(|| EmbedRefused::Mime(mime.to_owned()))
    }
}

#[derive(Deserialize)]
struct EmbedInput {
    #[serde(rename = "$type")]
    kind: String,
    image: Option<BlobInput>,
    video: Option<BlobInput>,
}

#[derive(Deserialize)]
pub(crate) struct BlobInput {
    pub(crate) r#ref: BlobCid,
    #[serde(rename = "mimeType")]
    pub(crate) mime: String,
    pub(crate) size: u64,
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

pub struct EmbedRef<'a>(pub &'a Attachment);

impl Serialize for EmbedRef<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let kind = EmbedKind::of(self.0.mime.as_str())
            .map_err(|refused| serde::ser::Error::custom(refused.to_string()))?;
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("$type", kind.r#type())?;
        map.serialize_entry(
            kind.field(),
            &AttachmentEncoding {
                kind: "blob",
                r#ref: self.0.cid,
                mime: self.0.mime.as_str().to_owned(),
                size: self.0.size,
            },
        )?;
        map.end()
    }
}

pub fn embeds<S: Serializer>(
    list: &Option<Vec<Attachment>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(list.iter().flatten().map(EmbedRef))
}

impl<'de> Deserialize<'de> for Attachment {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let sent = EmbedInput::deserialize(deserializer)?;
        let (kind, blob) = match (sent.kind.as_str(), sent.image, sent.video) {
            (IMAGE_EMBED, Some(blob), None) => Ok((EmbedKind::Image, blob)),
            (VIDEO_EMBED, None, Some(blob)) => Ok((EmbedKind::Video, blob)),
            (other, _, _) => Err(serde::de::Error::custom(format!(
                "A markup embed's `$type` is {IMAGE_EMBED} or {VIDEO_EMBED}, and this one is \
                 `{other}`."
            ))),
        }?;
        let mime = AttachmentMime::new(&blob.mime)
            .map_err(|refused| serde::de::Error::custom(refused.to_string()))?;
        if !kind.accepts(mime.as_str()) {
            return Err(serde::de::Error::custom(
                EmbedRefused::Wrapped {
                    kind: kind.r#type(),
                    takes: kind.takes(),
                    mime: mime.as_str().to_owned(),
                }
                .to_string(),
            ));
        }
        if blob.size > kind.max_bytes() {
            return Err(serde::de::Error::custom(
                AttachmentTooBig {
                    sent: blob.size,
                    max_bytes: kind.max_bytes(),
                }
                .to_string(),
            ));
        }
        let size = AttachmentSize::new(blob.size).map_err(serde::de::Error::custom)?;
        Ok(Self::new(blob.r#ref, mime, size))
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
    fn embeds_round_trip_through_json_stock_style() {
        let json = serde_json::to_value(EmbedRef(&sample())).unwrap();
        assert_eq!(json["$type"], IMAGE_EMBED);
        assert_eq!(json["image"]["mimeType"], "image/png");
        assert_eq!(json["image"]["size"], 1_000_000);
        assert_eq!(json["image"]["ref"]["$link"], SAMPLE_CID);
        let back: Attachment = serde_json::from_value(json).unwrap();
        assert_eq!(back, sample());
        assert_eq!(
            serde_json::to_value(&back).unwrap()["$type"],
            "blob",
            "An attachment on its own stays the flat upload receipt."
        );

        let video = serde_json::from_value::<Attachment>(serde_json::json!({
            "$type": VIDEO_EMBED,
            "video": {
                "ref": { "$link": SAMPLE_CID },
                "mimeType": "video/mp4",
                "size": MAX_VIDEO_BYTES
            }
        }))
        .unwrap();
        assert_eq!(video.mime().as_str(), "video/mp4");
        assert_eq!(
            serde_json::to_value(EmbedRef(&video)).unwrap()["$type"],
            VIDEO_EMBED
        );

        let bad_embeds: [(serde_json::Value, &str); 5] = [
            (
                serde_json::json!({
                    "$type": IMAGE_EMBED,
                    "image": {
                        "ref": { "$link": SAMPLE_CID },
                        "mimeType": "application/pdf",
                        "size": 9
                    }
                }),
                "takes image/* attachments",
            ),
            (
                serde_json::json!({
                    "$type": IMAGE_EMBED,
                    "image": {
                        "ref": { "$link": SAMPLE_CID },
                        "mimeType": "image/png",
                        "size": MAX_IMAGE_BYTES + 1
                    }
                }),
                "over the 1000000-byte limit",
            ),
            (
                serde_json::json!({
                    "$type": VIDEO_EMBED,
                    "video": {
                        "ref": { "$link": SAMPLE_CID },
                        "mimeType": "video/mp4",
                        "size": MAX_VIDEO_BYTES + 1
                    }
                }),
                "over the 5000000-byte limit",
            ),
            (
                serde_json::json!({
                    "$type": "blob",
                    "ref": { "$link": SAMPLE_CID },
                    "mimeType": "image/png",
                    "size": 9
                }),
                "A markup embed's `$type` is",
            ),
            (
                serde_json::json!({
                    "$type": IMAGE_EMBED,
                    "image": {
                        "ref": { "$link": SAMPLE_CID },
                        "mimeType": "text/html",
                        "size": 9
                    }
                }),
                "An attachment's `mimeType` is never html",
            ),
        ];
        bad_embeds.into_iter().for_each(|(sent, message)| {
            let refused = serde_json::from_value::<Attachment>(sent)
                .expect_err("Each of these embeds is refused");
            assert!(refused.to_string().contains(message), "{refused}");
        });
    }

    #[test]
    fn embed_round_trips_through_dag_cbor() {
        let bytes = crate::dag_cbor(&EmbedRef(&sample()));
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
            (b"<svg xmlns=\"org.tangled\"", "image/svg+xml", 4),
            (b"%PDF-1.7\n%a paper\n", "application/pdf", 4),
            (b"\0\0\0\x10ftypisom\0\0\0\0", "video/mp4", 16),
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
            sniffed(b"<?xml version=\"1.0\"?>\n<svg xmlns=\"org.tangled\""),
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

    #[test]
    fn an_embed_kind_accepts_by_prefix_and_rejects_what_it_never_takes() {
        assert_eq!(EmbedKind::of("image/svg+xml"), Ok(EmbedKind::Image));
        assert_eq!(
            EmbedKind::of("application/pdf"),
            Err(EmbedRefused::Mime("application/pdf".to_owned())),
            "The lexicon has no embed a pdf can ride."
        );
    }
}
