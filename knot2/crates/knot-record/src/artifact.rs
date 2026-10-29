use knot_types::{AccountDid, BlobCid, Oid, RecordBody, RecordBodyError, UnixSeconds};
use serde::{Deserialize, Serialize, Serializer};

use crate::attachment::{AttachmentMime, BlobInput, MimeRefused};
use crate::{CreatedAt, RecordError, encoded};

pub const ARTIFACT_COLLECTION: &str = "org.tangled.repo.artifact";

collection!(
    artifact_collection,
    ARTIFACT_COLLECTION,
    "Artifact collection is valid NSID"
);

pub const MAX_ARTIFACT_BYTES: u64 = 52_428_800;

pub const GIT_OID_TYPE: &str = "org.tangled.git.oid";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactBlob {
    cid: BlobCid,
    mime: AttachmentMime,
    size: u64,
}

impl ArtifactBlob {
    pub const fn cid(&self) -> BlobCid {
        self.cid
    }

    pub fn mime(&self) -> &str {
        self.mime.as_str()
    }

    pub const fn size(&self) -> u64 {
        self.size
    }
}

impl<'de> Deserialize<'de> for ArtifactBlob {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let blob = BlobInput::deserialize(deserializer)?;
        if blob.size > MAX_ARTIFACT_BYTES {
            return Err(serde::de::Error::custom(format!(
                "An artifact of {} bytes is over the {MAX_ARTIFACT_BYTES}-byte limit.",
                blob.size
            )));
        }
        let mime = match AttachmentMime::new(&blob.mime) {
            Ok(mime) => mime,
            Err(MimeRefused::Empty) => {
                return Err(serde::de::Error::custom(
                    "An artifact's `mimeType` is missing.",
                ));
            }
            Err(MimeRefused::Html(mime)) => {
                return Err(serde::de::Error::custom(format!(
                    "An artifact's `mimeType` is never html, and this one is {mime}. Please use \
                     `application/octet-stream` instead."
                )));
            }
        };
        Ok(Self {
            cid: blob.r#ref,
            mime,
            size: blob.size,
        })
    }
}

#[derive(Serialize)]
struct BlobEncoding<'a> {
    #[serde(rename = "$type")]
    kind: &'static str,
    r#ref: BlobCid,
    #[serde(rename = "mimeType")]
    mime: &'a str,
    size: u64,
}

impl Serialize for ArtifactBlob {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        BlobEncoding {
            kind: "blob",
            r#ref: self.cid,
            mime: self.mime.as_str(),
            size: self.size,
        }
        .serialize(serializer)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactRecord {
    oid: Oid,
    name: String,
    artifact: ArtifactBlob,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl ArtifactRecord {
    pub fn new(
        oid: Oid,
        name: String,
        artifact: ArtifactBlob,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            oid,
            name,
            artifact,
            created_at: CreatedAt::at(created_at)?,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
struct OidEncoding<'a> {
    #[serde(rename = "$type")]
    kind: &'static str,
    oid: &'a Oid,
}

#[derive(Serialize)]
struct ArtifactEncoding<'a> {
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    subject: OidEncoding<'a>,
    name: &'a str,
    artifact: &'a ArtifactBlob,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for ArtifactRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ArtifactEncoding {
            record_type: artifact_collection(),
            subject: OidEncoding {
                kind: GIT_OID_TYPE,
                oid: &self.oid,
            },
            name: &self.name,
            artifact: &self.artifact,
            created_at: &self.created_at,
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}
