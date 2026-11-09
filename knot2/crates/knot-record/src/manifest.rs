use std::fmt;
use std::str::FromStr;

use jacquard_common::deps::codegen::unicode_segmentation::UnicodeSegmentation;
use knot_types::{
    AccountDid, ContributionPolicy, OwnerDid, RecordBody, RecordBodyError, RepoDid, RepoName,
    ServiceDid, UnixSeconds, Visibility,
};
use serde::{Deserialize, Serialize, Serializer};
use url::Url;

use crate::{CreatedAt, RecordError, encoded};

pub const MANIFEST_COLLECTION: &str = "org.tangled.repo.manifest";

pub const MANIFEST_RKEY: &str = "self";

pub const SOURCE_TANGLED: &str = "org.tangled.repo.defs#sourceTangled";

pub const SOURCE_EXTERNAL: &str = "org.tangled.repo.defs#sourceExternal";

collection!(
    manifest_collection,
    MANIFEST_COLLECTION,
    "Manifest collection is valid NSID"
);

pub const MAX_DESCRIPTION_GRAPHEMES: usize = 140;

pub const MAX_TOPIC_BYTES: usize = 50;

pub const MAX_TOPICS: usize = 50;

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("Description is empty")]
    EmptyDescription,
    #[error("Description of {0} graphemes is over the {MAX_DESCRIPTION_GRAPHEMES} grapheme limit")]
    DescriptionTooLong(usize),
    #[error("Topic of {0} bytes is over the {MAX_TOPIC_BYTES} byte limit")]
    TopicTooLong(usize),
    #[error("{0} topics are over the {MAX_TOPICS} limit")]
    TooManyTopics(usize),
}

fn parse_description(description: impl Into<String>) -> Result<RepoDescription, ManifestError> {
    let description = description.into();
    match UnicodeSegmentation::graphemes(description.as_str(), true).count() {
        0 => Err(ManifestError::EmptyDescription),
        many if many > MAX_DESCRIPTION_GRAPHEMES => Err(ManifestError::DescriptionTooLong(many)),
        _ => Ok(RepoDescription(description)),
    }
}

knot_types::string_id!(RepoDescription, try parse_description, err ManifestError);

fn parse_topic(topic: impl Into<String>) -> Result<RepoTopic, ManifestError> {
    let topic = topic.into();
    match topic.len() {
        wide if wide > MAX_TOPIC_BYTES => Err(ManifestError::TopicTooLong(wide)),
        _ => Ok(RepoTopic(topic)),
    }
}

knot_types::string_id!(RepoTopic, try parse_topic, err ManifestError);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct RepoTopics(Vec<RepoTopic>);

impl RepoTopics {
    pub fn new(topics: Vec<RepoTopic>) -> Result<Self, ManifestError> {
        match topics.len() {
            many if many > MAX_TOPICS => Err(ManifestError::TooManyTopics(many)),
            _ => Ok(Self(topics)),
        }
    }

    pub fn as_slice(&self) -> &[RepoTopic] {
        &self.0
    }
}

impl<'de> Deserialize<'de> for RepoTopics {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(Vec::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "$type")]
pub enum ManifestSource {
    #[serde(rename = "org.tangled.repo.defs#sourceTangled")]
    Tangled { did: RepoDid },
    #[serde(rename = "org.tangled.repo.defs#sourceExternal")]
    External { uri: Url },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManifestMeta {
    pub spindle: Option<ServiceDid>,
    pub description: Option<RepoDescription>,
    pub website: Option<Url>,
    pub topics: Option<RepoTopics>,
    pub source: Option<ManifestSource>,
    pub contribution_policy: Option<ContributionPolicy>,
    pub visibility: Option<Visibility>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestRecord {
    owner: OwnerDid,
    name: RepoName,
    meta: ManifestMeta,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl ManifestRecord {
    pub fn new(
        owner: OwnerDid,
        name: RepoName,
        meta: ManifestMeta,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            owner,
            name,
            meta,
            created_at: CreatedAt::at(created_at)?,
            editor,
        })
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
#[serde(tag = "$type", rename = "org.tangled.repo.manifest#declaration")]
struct DeclarationEncoding<'a> {
    owner: &'a OwnerDid,
    name: &'a RepoName,
}

#[derive(Serialize)]
struct ManifestEncoding<'a> {
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    declaration: DeclarationEncoding<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    spindle: &'a Option<ServiceDid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: &'a Option<RepoDescription>,
    #[serde(skip_serializing_if = "Option::is_none")]
    website: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    topics: &'a Option<RepoTopics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: &'a Option<ManifestSource>,
    #[serde(rename = "contributionPolicy", skip_serializing_if = "Option::is_none")]
    contribution_policy: Option<&'a ContributionPolicy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    visibility: Option<Visibility>,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for ManifestRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ManifestEncoding {
            record_type: manifest_collection(),
            declaration: DeclarationEncoding {
                owner: &self.owner,
                name: &self.name,
            },
            spindle: &self.meta.spindle,
            description: &self.meta.description,
            website: self.meta.website.as_ref().map(Url::as_str),
            topics: &self.meta.topics,
            source: &self.meta.source,
            contribution_policy: self.meta.contribution_policy.as_ref(),
            visibility: self.meta.visibility,
            created_at: &self.created_at,
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner() -> AccountDid {
        AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap()
    }

    fn decoded(record: &ManifestRecord) -> serde_json::Value {
        serde_ipld_dagcbor::from_slice(record.body().unwrap().as_bytes()).unwrap()
    }

    #[test]
    fn manifest_record_embeds_declaration_meta_and_editor() {
        let record = ManifestRecord::new(
            OwnerDid::new(owner().as_str()).unwrap(),
            RepoName::new("Anemone").unwrap(),
            ManifestMeta {
                description: Some(RepoDescription::new("tidepool").unwrap()),
                website: Some(Url::parse("https://tangled.org").unwrap()),
                topics: Some(RepoTopics::new(vec![RepoTopic::new("git").unwrap()]).unwrap()),
                source: Some(ManifestSource::Tangled {
                    did: RepoDid::new("did:plc:aaaaaaaaaaaaaaaaaaaaaaaa").unwrap(),
                }),
                ..ManifestMeta::default()
            },
            UnixSeconds::new(1_755_090_096),
            owner(),
        )
        .unwrap();
        let value = decoded(&record);
        assert_eq!(value["$type"], MANIFEST_COLLECTION);
        assert_eq!(value["declaration"]["owner"], owner().as_str());
        assert_eq!(value["declaration"]["name"], "Anemone");
        assert_eq!(value["description"], "tidepool");
        assert_eq!(value["website"], "https://tangled.org/");
        assert_eq!(value["topics"], serde_json::json!(["git"]));
        assert_eq!(value["source"]["$type"], SOURCE_TANGLED);
        assert_eq!(value["source"]["did"], "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa");
        assert_eq!(value["createdAt"], "2025-08-13T13:01:36Z");
        assert_eq!(value["x-tngl-editor"], owner().as_str());
        assert!(value.get("spindle").is_none());
    }

    #[test]
    fn manifest_meta_holds_to_lexicon_limits() {
        assert!(matches!(
            RepoDescription::new(""),
            Err(ManifestError::EmptyDescription)
        ));
        assert!(RepoDescription::new("e\u{301}".repeat(MAX_DESCRIPTION_GRAPHEMES)).is_ok());
        assert!(matches!(
            RepoDescription::new("e\u{301}".repeat(MAX_DESCRIPTION_GRAPHEMES + 1)),
            Err(ManifestError::DescriptionTooLong(_))
        ));
        assert!(RepoTopic::new("").is_ok());
        assert!(matches!(
            RepoTopic::new("é".repeat(MAX_TOPIC_BYTES / 2 + 1)),
            Err(ManifestError::TopicTooLong(_))
        ));
        assert!(
            serde_json::from_value::<RepoTopics>(serde_json::json!(vec!["git"; MAX_TOPICS + 1]))
                .is_err()
        );
    }

    #[test]
    fn external_source_round_trips_by_type() {
        let source: ManifestSource = serde_json::from_value(serde_json::json!({
            "$type": SOURCE_EXTERNAL,
            "uri": "https://github.com/tangled/core",
        }))
        .unwrap();
        assert_eq!(
            source,
            ManifestSource::External {
                uri: Url::parse("https://github.com/tangled/core").unwrap()
            }
        );
    }
}
