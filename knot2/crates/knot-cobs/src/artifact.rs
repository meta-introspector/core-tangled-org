use knot_types::{BlobCid, RecordBody};
use serde::{Deserialize, Serialize};

use knot_record::artifact::ARTIFACT_COLLECTION;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact;

#[derive(Deserialize)]
struct StoredOid {
    #[serde(rename = "oid")]
    _oid: String,
}

#[derive(Deserialize)]
struct StoredBlob {
    #[serde(rename = "ref")]
    _cid: BlobCid,
}

#[derive(Deserialize)]
struct StoredArtifact {
    #[serde(rename = "subject")]
    _subject: StoredOid,
    #[serde(rename = "name")]
    _name: String,
    #[serde(rename = "artifact")]
    _artifact: StoredBlob,
}

fn decode_stored(body: &RecordBody) -> Result<Artifact, String> {
    serde_ipld_dagcbor::from_slice::<StoredArtifact>(body.as_bytes())
        .map(|_| Artifact)
        .map_err(|error| error.to_string())
}

crate::social_cob! {
    body = Artifact,
    change = ArtifactChange,
    cob = ArtifactCob,
    collection = ARTIFACT_COLLECTION,
    opening = crate::Opening::Triage,
    stored = decode_stored,
}
