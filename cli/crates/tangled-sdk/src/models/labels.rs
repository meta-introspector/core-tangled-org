//! The label model.
//!
//! A repository defines its labels as `org.tangled.label.definition`
//! records on its knot. A ticket refers to a label by the record key of its
//! definition. See [`labels`](crate::labels) for the calls.

/// The `org.tangled.label.definition` record, as the lexicon generates it.
pub use lexicons::org_tangled::label::definition::Definition as LabelRecord;

/// The NSID of the label definition collection.
pub const LABEL_COLLECTION: &str =
    <LabelRecord as jacquard_common::types::collection::Collection>::NSID;

/// The maximum length of a label name, in graphemes.
pub const MAX_NAME_GRAPHEMES: usize = 64;

/// Makes the AT URI of a label definition from the repository DID and the
/// label key.
///
/// # Errors
///
/// Returns [`Error::Invalid`](crate::Error::Invalid) if `key` is not a valid
/// record key.
pub fn label_uri(
    repo: &jacquard_common::types::string::Did,
    key: &str,
) -> crate::Result<jacquard_common::types::string::AtUri> {
    jacquard_common::types::string::AtUri::from_parts_owned(repo.as_str(), LABEL_COLLECTION, key)
        .map_err(|_| crate::Error::invalid("label key", key))
}

/// A label that a repository defines.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LabelDefinition {
    /// The AT URI of the definition record.
    pub uri: jacquard_common::types::string::AtUri,
    /// The record key of the definition. A ticket refers to the label by
    /// this key.
    pub key: String,
    /// The display name of the label.
    pub name: String,
    /// The color of the label as a hex value, for example `#a855f7`.
    pub color: Option<String>,
}

impl LabelDefinition {
    /// Returns the color as red, green and blue, if the color is a valid
    /// hex value.
    ///
    /// ```
    /// let label = tangled::models::LabelDefinition {
    ///     uri: tangled::AtUri::new_owned("at://did:plc:repo/org.tangled.label.definition/bug").unwrap(),
    ///     key: "bug".into(),
    ///     name: "bug".into(),
    ///     color: Some("#a855f7".into()),
    /// };
    /// assert_eq!(label.rgb(), Some((0xa8, 0x55, 0xf7)));
    /// ```
    pub fn rgb(&self) -> Option<(u8, u8, u8)> {
        let hex = self.color.as_deref()?.trim().trim_start_matches('#');
        let channel = |index: usize| u8::from_str_radix(hex.get(index..index + 2)?, 16).ok();
        match hex.len() {
            6 => Some((channel(0)?, channel(2)?, channel(4)?)),
            3 => {
                let short = |index: usize| {
                    u8::from_str_radix(hex.get(index..=index)?, 16)
                        .ok()
                        .map(|value| value * 17)
                };
                Some((short(0)?, short(1)?, short(2)?))
            }
            _ => None,
        }
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct ListOutput {
    #[serde(default)]
    pub(crate) items: Vec<ListItem>,
    #[serde(default)]
    pub(crate) cursor: Option<String>,
    #[serde(default)]
    pub(crate) total: Option<u64>,
}

#[derive(serde::Deserialize)]
pub(crate) struct ListItem {
    pub(crate) uri: jacquard_common::types::string::AtUri,
    #[serde(default)]
    pub(crate) value: DefinitionRecord,
}

#[derive(Default, serde::Deserialize)]
pub(crate) struct DefinitionRecord {
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) color: Option<String>,
}

impl ListItem {
    pub(crate) fn into_definition(self) -> Option<LabelDefinition> {
        let key = crate::util::rkey_of(&self.uri).ok()?;
        let name = if self.value.name.is_empty() {
            key.clone()
        } else {
            self.value.name
        };
        Some(LabelDefinition {
            uri: self.uri,
            key,
            name,
            color: self.value.color.filter(|color| !color.is_empty()),
        })
    }
}
