use std::fmt;
use std::str::FromStr;

use crate::{CreatedAt, RecordError, encoded};
use jacquard_common::deps::codegen::unicode_segmentation::UnicodeSegmentation;
use knot_types::{AccountDid, LabelKey, RecordBody, RecordBodyError, UnixSeconds};
use serde::{Deserialize, Serialize, Serializer};

pub const LABEL_DEF_COLLECTION: &str = "org.tangled.label.definition";

collection!(
    label_def_collection,
    LABEL_DEF_COLLECTION,
    "Label def collection is valid NSID"
);

#[derive(Debug, thiserror::Error)]
pub enum LabelError {
    #[error("Label name is empty")]
    EmptyName,
    #[error("Label name of {0} graphemes is over the {MAX_NAME_GRAPHEMES} grapheme limit")]
    NameTooLong(usize),
    #[error("Label name of {0} bytes is over the {MAX_NAME_BYTES} byte limit")]
    NameTooWide(usize),
    #[error("Color must read as a hex value like #79ffe1, of three, four, six or eight digits")]
    Color,
}

pub const MAX_NAME_GRAPHEMES: usize = 64;

pub const MAX_NAME_BYTES: usize = 640;

fn parse_name(name: impl Into<String>) -> Result<LabelName, LabelError> {
    let name = name.into();
    match (
        UnicodeSegmentation::graphemes(name.as_str(), true).count(),
        name.len(),
    ) {
        (0, _) => Err(LabelError::EmptyName),
        (_, wide) if wide > MAX_NAME_BYTES => Err(LabelError::NameTooWide(wide)),
        (many, _) if many > MAX_NAME_GRAPHEMES => Err(LabelError::NameTooLong(many)),
        _ => Ok(LabelName(name)),
    }
}

knot_types::string_id!(LabelName, try parse_name, err LabelError);

fn parse_color(color: impl Into<String>) -> Result<LabelColor, LabelError> {
    let color = color.into();
    let hex = matches!(color.len(), 4 | 5 | 7 | 9)
        && color.starts_with('#')
        && color[1..].bytes().all(|byte| byte.is_ascii_hexdigit());
    match hex {
        true => Ok(LabelColor(color.to_ascii_uppercase())),
        false => Err(LabelError::Color),
    }
}

knot_types::string_id!(LabelColor, try parse_color, err LabelError);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelDef {
    name: LabelName,
    color: Option<LabelColor>,
}

impl LabelDef {
    pub fn new(name: LabelName, color: Option<LabelColor>) -> Self {
        Self { name, color }
    }

    pub fn name(&self) -> &LabelName {
        &self.name
    }

    pub fn color(&self) -> Option<&LabelColor> {
        self.color.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelDefRecord {
    def: LabelDef,
    created_at: CreatedAt,
    editor: AccountDid,
}

impl LabelDefRecord {
    pub fn new(
        def: LabelDef,
        created_at: UnixSeconds,
        editor: AccountDid,
    ) -> Result<Self, RecordError> {
        Ok(Self {
            def,
            created_at: CreatedAt::at(created_at)?,
            editor,
        })
    }

    pub fn def(&self) -> &LabelDef {
        &self.def
    }

    pub fn body(&self) -> Result<RecordBody, RecordBodyError> {
        encoded(self)
    }
}

#[derive(Serialize)]
struct LabelDefEncoding<'a> {
    name: &'a LabelName,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: &'a Option<LabelColor>,
    #[serde(rename = "$type")]
    record_type: knot_types::RecordCollection,
    #[serde(rename = "createdAt")]
    created_at: &'a CreatedAt,
    #[serde(rename = "x-tngl-editor")]
    editor: &'a AccountDid,
}

impl Serialize for LabelDefRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        LabelDefEncoding {
            name: &self.def.name,
            color: &self.def.color,
            record_type: label_def_collection(),
            created_at: &self.created_at,
            editor: &self.editor,
        }
        .serialize(serializer)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelToken {
    key: LabelKey,
}

impl LabelToken {
    pub fn new(key: LabelKey) -> Self {
        Self { key }
    }

    pub fn key(&self) -> &LabelKey {
        &self.key
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use knot_types::UnixSeconds;

    fn editor() -> AccountDid {
        AccountDid::new("did:plc:3fwecdnvtcscjnrx2p4n7alz").unwrap()
    }

    #[test]
    fn label_def_record_embeds_name_color_and_editor() {
        let record = LabelDefRecord::new(
            LabelDef::new(
                LabelName::new("wontfix").unwrap(),
                Some(LabelColor::new("#79ffe1").unwrap()),
            ),
            UnixSeconds::new(1_755_090_096),
            editor(),
        )
        .unwrap();
        let value: serde_json::Value =
            serde_ipld_dagcbor::from_slice(record.body().unwrap().as_bytes()).unwrap();
        assert_eq!(value["$type"], LABEL_DEF_COLLECTION);
        assert_eq!(value["name"], "wontfix");
        assert_eq!(value["color"], "#79FFE1");
        assert_eq!(value["x-tngl-editor"], editor().as_str());
    }

    #[test]
    fn label_token_serializes_as_a_key() {
        let token = LabelToken::new(LabelKey::new("wont-fix.2").unwrap());
        assert_eq!(
            serde_json::to_value(token).unwrap(),
            serde_json::json!({ "key": "wont-fix.2" })
        );
    }

    #[test]
    fn label_name_must_say_something_and_not_too_much() {
        assert!(matches!(LabelName::new(""), Err(LabelError::EmptyName)));
        assert!(matches!(
            LabelName::new("k".repeat(MAX_NAME_GRAPHEMES + 1)),
            Err(LabelError::NameTooLong(_))
        ));
        assert!(matches!(
            LabelName::new("👨‍👩‍👧‍👦".repeat(MAX_NAME_BYTES / 25 + 1)),
            Err(LabelError::NameTooWide(_))
        ));
    }
}
