use knot_types::{AccountDid, BlobCid, RecordBody, RecordBodyError, UnixSeconds};
use serde::{Deserialize, Serialize, Serializer};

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
    mime: String,
    size: u64,
}

impl ArtifactBlob {
    pub const fn cid(&self) -> BlobCid {
        self.cid
    }

    pub fn mime(&self) -> &str {
        &self.mime
    }

    pub const fn size(&self) -> u64 {
        self.size
    }
}

#[derive(Deserialize)]
struct BlobInput {
    r#ref: BlobCid,
    #[serde(rename = "mimeType")]
    mime: String,
    size: u64,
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
        if blob.mime.is_empty() {
            return Err(serde::de::Error::custom("An artifact's `mimeType` is missing."));
        }
        if blob.mime.starts_with("text/html") || blob.mime.starts_with("application/xhtml") {
            return Err(serde::de::Error::custom(format!(
                "An artifact's `mimeType` is never html, and this one is {}. Please use \
                 `application/octet-stream` instead.",
                blob.mime
            )));
        }
        Ok(Self {
            cid: blob.r#ref,
            mime: blob.mime,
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
            mime: &self.mime,
            size: self.size,
        }
        .serialize(serializer)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactRecord {
    oid: String,
    name: String,
    artifact: ArtifactBlob,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl ArtifactRecord {
    pub fn new(
        oid: String,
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
    oid: &'a str,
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
