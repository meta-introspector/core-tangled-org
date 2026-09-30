use knot_types::{
    AccountDid, AtUri, BranchName, Oid, RecordAddress, RecordBody, RecordBodyError, RefName,
    RepoDid, UnixSeconds,
};
use serde::{Deserialize, Serialize, Serializer};

use crate::issue::{IssueTitle, MarkdownBody};
use crate::{CreatedAt, Prose, RecordError, encoded};

pub const PULL_COLLECTION: &str = "sh.tangled.repo.pull";

pub const MAX_VERSIONS: usize = 256;

pub const PULL_STATUS_COLLECTION: &str = "sh.tangled.repo.pull.status";

pub fn pull_collection() -> knot_types::RecordCollection {
    knot_types::RecordCollection::new(PULL_COLLECTION).expect("Pull collection is valid nsid")
}

pub fn pull_status_collection() -> knot_types::RecordCollection {
    knot_types::RecordCollection::new(PULL_STATUS_COLLECTION)
        .expect("Pull status collection is valid nsid")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullVersions {
    pub base: Oid,
    pub head: Oid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullSource {
    pub branch: BranchName,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<RepoDid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeMove {
    pub branch: RefName,
    pub old: Oid,
    pub new: Oid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullStatus {
    #[serde(rename = "sh.tangled.repo.pull.status.open")]
    Open,
    #[serde(rename = "sh.tangled.repo.pull.status.closed")]
    Closed,
    #[serde(rename = "sh.tangled.repo.pull.status.merged")]
    Merged(MergeMove),
}

impl PullStatus {
    pub const MERGED_TOKEN: &'static str = "sh.tangled.repo.pull.status.merged";

    pub fn token(&self) -> &'static str {
        match self {
            Self::Open => "sh.tangled.repo.pull.status.open",
            Self::Closed => "sh.tangled.repo.pull.status.closed",
            Self::Merged(_) => Self::MERGED_TOKEN,
        }
    }

    pub fn open_or_closed(token: &str) -> Option<Self> {
        match token {
            "sh.tangled.repo.pull.status.open" => Some(Self::Open),
            "sh.tangled.repo.pull.status.closed" => Some(Self::Closed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullVersion {
    base: Oid,
    head: Oid,
    #[serde(rename = "createdAt")]
    created_at: CreatedAt,
}

impl PullVersion {
    pub fn stamped(versions: PullVersions, at: UnixSeconds) -> Result<Self, RecordError> {
        Ok(Self {
            base: versions.base,
            head: versions.head,
            created_at: CreatedAt::at(at)?,
        })
    }

    pub const fn pair(&self) -> PullVersions {
        PullVersions {
            base: self.base,
            head: self.head,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRecord {
    repo: RepoDid,
    prose: Prose,
    target: BranchName,
    source: Option<PullSource>,
    dependent_on: Option<AtUri<String>>,
    versions: Vec<PullVersion>,
    attachments: Option<Vec<crate::attachment::Attachment>>,
    created_at: CreatedAt,
    editor: AccountDid,
}
impl PullRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        repo: RepoDid,
        prose: Prose,
        target: BranchName,
        source: Option<PullSource>,
        dependent_on: Option<AtUri<String>>,
        versions: Vec<PullVersion>,
        attachments: Option<Vec<crate::attachment::Attachment>>,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        match versions.len() {
            0 => Err(RecordError::Malformed(
                "This pull record has no versions. Please send at least one.".to_string(),
            )),
            count if count > MAX_VERSIONS => Err(RecordError::Malformed(format!(
                "A pull stops at {MAX_VERSIONS} versions, and this one has {count}."
            ))),
            _ => Ok(Self {
                repo,
                prose,
                target,
                source,
                dependent_on,
                versions,
                attachments,
                created_at: CreatedAt::at(created_at)?,
                editor,
            }),
        }
    }
    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StandingPull {
    target: BranchRead,
    #[serde(default)]
    source: Option<PullSource>,
    versions: Vec<PullVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct BranchRead {
    branch: BranchName,
}

impl StandingPull {
    pub fn decode(bytes: &[u8]) -> Result<Self, RecordError> {
        serde_ipld_dagcbor::from_slice(bytes)
            .map_err(|error| RecordError::Malformed(error.to_string()))
    }

    pub fn target(&self) -> &BranchName {
        &self.target.branch
    }

    pub fn source(&self) -> Option<&PullSource> {
        self.source.as_ref()
    }

    pub fn versions(&self) -> &[PullVersion] {
        &self.versions
    }

    pub fn pairs(&self) -> Vec<PullVersions> {
        self.versions.iter().map(PullVersion::pair).collect()
    }
}

#[derive(Serialize)]
struct Round;

const NO_ROUNDS: [Round; 0] = [];

#[derive(Serialize)]
struct TargetEncoding<'a> {
    repo: &'a RepoDid,
    branch: &'a BranchName,
}

#[derive(Serialize)]
struct PullEncoding<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<MarkdownBody>,
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    title: IssueTitle,
    rounds: &'a [Round],
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<&'a PullSource>,
    target: TargetEncoding<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mentions: Option<Vec<AccountDid>>,
    versions: &'a [PullVersion],
    #[serde(skip_serializing_if = "Option::is_none")]
    blobs: &'a Option<Vec<crate::attachment::Attachment>>,
    #[serde(rename = "createdAt")]
    created_at: CreatedAt,
    #[serde(skip_serializing_if = "Option::is_none")]
    references: Option<Vec<AtUri<String>>>,
    #[serde(rename = "dependentOn", skip_serializing_if = "Option::is_none")]
    dependent_on: Option<AtUri<String>>,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for PullRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        PullEncoding {
            body: self.prose.body.clone(),
            record_type: pull_collection(),
            title: self.prose.title.clone(),
            rounds: &NO_ROUNDS,
            source: self.source.as_ref(),
            target: TargetEncoding {
                repo: &self.repo,
                branch: &self.target,
            },
            mentions: self.prose.mentions.clone(),
            versions: &self.versions,
            blobs: &self.attachments,
            created_at: self.created_at.clone(),
            references: self.prose.references.clone(),
            dependent_on: self.dependent_on.clone(),
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullStatusRecord {
    repo: RepoDid,
    pull: RecordAddress,
    status: PullStatus,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl PullStatusRecord {
    pub fn new(
        repo: RepoDid,
        pull: RecordAddress,
        status: PullStatus,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        if pull.collection() != &pull_collection() {
            return Err(RecordError::Malformed(format!(
                "A pull status belongs to a pull in {}, not {}.",
                pull_collection(),
                pull.collection()
            )));
        }
        Ok(Self {
            repo,
            pull,
            status,
            created_at: CreatedAt::at(created_at)?,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
struct PullStatusEncoding<'a> {
    pull: AtUri<String>,
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    status: &'static str,
    #[serde(rename = "createdAt")]
    created_at: CreatedAt,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for PullStatusRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        PullStatusEncoding {
            pull: self.pull.at_uri(&self.repo),
            record_type: pull_status_collection(),
            status: self.status.token(),
            created_at: self.created_at.clone(),
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use knot_types::RecordRkey;

    fn editor() -> AccountDid {
        AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap()
    }

    fn squid() -> RepoDid {
        RepoDid::new("did:plc:squid").unwrap()
    }

    fn prose(body: Option<&str>) -> Prose {
        Prose::new(
            IssueTitle::new("kelp").unwrap(),
            body.map(|text| MarkdownBody::new(text).unwrap()),
            None,
            None,
        )
        .unwrap()
    }

    const BASE: &str = "5d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e";
    const SAMPLE_CID: &str = "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku";

    fn attachment() -> crate::attachment::Attachment {
        crate::attachment::Attachment::new(
            knot_types::BlobCid::new(cid::Cid::try_from(SAMPLE_CID).unwrap()).unwrap(),
            crate::attachment::AttachmentMime::new("image/png").unwrap(),
            crate::attachment::AttachmentSize::new(1_000_000).unwrap(),
        )
    }
    const HEAD: &str = "7c3e9f1a2b3c4d5e6f708192a3b4c5d6e7f80912";
    const OTHER: &str = "9e8d7c6b5a4938271605f4e3d2c1b0a998877665";

    fn version(head: &str, at: i64) -> PullVersion {
        PullVersion::stamped(
            PullVersions {
                base: Oid::from_hex(BASE).unwrap(),
                head: Oid::from_hex(head).unwrap(),
            },
            UnixSeconds::new(at),
        )
        .unwrap()
    }

    fn pull(versions: Vec<PullVersion>) -> Result<PullRecord, RecordError> {
        PullRecord::new(
            squid(),
            prose(None),
            BranchName::new("main").unwrap(),
            None,
            None,
            versions,
            None,
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
    }

    fn wired(record: &PullRecord) -> serde_json::Value {
        serde_ipld_dagcbor::from_slice(record.body().unwrap().as_bytes()).unwrap()
    }

    #[test]
    fn pull_record_rejects_an_empty_or_overlong_version_list() {
        assert!(pull(Vec::new()).is_err());
        let beyond: Vec<PullVersion> = (0..=MAX_VERSIONS)
            .map(|at| version(HEAD, 1_755_090_096 + at as i64))
            .collect();
        assert!(pull(beyond).is_err());
    }

    #[test]
    fn encoded_pull_omits_absent_fields() {
        let full = PullRecord::new(
            squid(),
            prose(Some("forest")),
            BranchName::new("main").unwrap(),
            Some(PullSource {
                branch: BranchName::new("kelp-forest").unwrap(),
                repo: Some(squid()),
            }),
            Some(
                AtUri::new("at://did:plc:squid/sh.tangled.repo.pull/3lubrptx57d22".to_string())
                    .unwrap(),
            ),
            vec![version(HEAD, 1_755_090_096), version(OTHER, 1_755_090_100)],
            None,
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
        .unwrap();
        let value = wired(&full);
        assert_eq!(value["$type"], PULL_COLLECTION);
        assert_eq!(value["rounds"], serde_json::json!([]));
        assert_eq!(value["target"]["repo"], squid().as_str());
        assert_eq!(value["target"]["branch"], "main");
        assert_eq!(value["source"]["branch"], "kelp-forest");
        assert_eq!(value["source"]["repo"], squid().as_str());
        assert_eq!(
            value["dependentOn"],
            "at://did:plc:squid/sh.tangled.repo.pull/3lubrptx57d22"
        );
        assert_eq!(value["versions"].as_array().unwrap().len(), 2);
        assert_eq!(value["versions"][0]["base"], BASE);
        assert_eq!(value["versions"][1]["head"], OTHER);
        assert_eq!(value["x-tngl-editor"], editor().as_str());
        assert_eq!(value.get("blobs"), None);

        let value = wired(&pull(vec![version(HEAD, 1_755_090_096)]).unwrap());
        assert_eq!(value.get("body"), None);
        assert_eq!(value.get("source"), None);
        assert_eq!(value.get("dependentOn"), None);
        assert_eq!(value.get("mentions"), None);
        assert_eq!(value.get("blobs"), None);
    }

    #[derive(Deserialize)]
    struct BlobsOnly {
        #[serde(default)]
        blobs: Option<Vec<crate::attachment::Attachment>>,
    }

    #[test]
    fn encoded_pull_lists_blobs_as_stock_blob_refs() {
        let record = PullRecord::new(
            squid(),
            prose(Some("forest")),
            BranchName::new("main").unwrap(),
            None,
            None,
            vec![version(HEAD, 1_755_090_096)],
            Some(vec![attachment()]),
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
        .unwrap();
        let read: BlobsOnly =
            serde_ipld_dagcbor::from_slice(record.body().unwrap().as_bytes()).unwrap();
        let blobs = read.blobs.expect("the encoded pull lists the blobs");
        assert_eq!(blobs.len(), 1);
        assert_eq!(blobs[0].cid().cid().to_string(), SAMPLE_CID);
        assert_eq!(blobs[0].mime().as_str(), "image/png");
        assert_eq!(blobs[0].size().get(), 1_000_000);
    }

    #[test]
    fn encoded_status_has_token_and_pull_uri() {
        let record = PullStatusRecord::new(
            squid(),
            RecordAddress::new(pull_collection(), RecordRkey::new("3lubrptx57d22").unwrap()),
            PullStatus::Merged(MergeMove {
                branch: RefName::new("refs/heads/main").unwrap(),
                old: Oid::from_hex(BASE).unwrap(),
                new: Oid::from_hex(HEAD).unwrap(),
            }),
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
        .unwrap();
        let value: serde_json::Value =
            serde_ipld_dagcbor::from_slice(record.body().unwrap().as_bytes()).unwrap();
        assert_eq!(value["$type"], PULL_STATUS_COLLECTION);
        assert_eq!(value["status"], PullStatus::MERGED_TOKEN);
        assert_eq!(
            value["pull"],
            "at://did:plc:squid/sh.tangled.repo.pull/3lubrptx57d22"
        );
        assert_eq!(value["x-tngl-editor"], editor().as_str());
    }

    #[test]
    fn status_record_rejects_a_non_pull_subject() {
        let rejected = PullStatusRecord::new(
            squid(),
            RecordAddress::new(
                knot_types::RecordCollection::new("sh.tangled.repo.issue").unwrap(),
                RecordRkey::new("3lubrptx57d22").unwrap(),
            ),
            PullStatus::Open,
            UnixSeconds::new(1_755_090_096),
            editor(),
        );
        assert!(rejected.is_err());
    }
}
