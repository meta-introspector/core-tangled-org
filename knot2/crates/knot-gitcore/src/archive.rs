use knot_types::ParseError;

knot_types::scalar_newtype! {
    pub struct ArchiveLimit(u64);
}

impl Default for ArchiveLimit {
    fn default() -> Self {
        Self::new(1024 * 1024 * 1024)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Tar,
    TarGz,
    Zip,
}

fn inside_root(value: String, kind: &'static str, limit: usize) -> Result<String, ParseError> {
    let safe = value.len() <= limit
        && !value.contains('\0')
        && !value.starts_with(['/', '\\'])
        && value.split(['/', '\\']).all(|component| component != "..");
    match safe {
        true => Ok(value),
        false => Err(ParseError::Invalid { kind, value }),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivePrefix(String);

impl ArchivePrefix {
    pub const MAX_BYTES: usize = 255;

    pub fn new(value: impl Into<String>) -> Result<Self, ParseError> {
        inside_root(value.into(), "archive prefix", Self::MAX_BYTES).map(Self)
    }

    pub fn stem(repo_name: &str, safe_ref: &str) -> Self {
        let joined = format!("{repo_name}-{safe_ref}").replace(['/', '\\', '\0'], "-");
        Self(
            joined
                .char_indices()
                .take_while(|(offset, character)| offset + character.len_utf8() <= Self::MAX_BYTES)
                .map(|(_, character)| character)
                .collect(),
        )
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_tree_prefix(self) -> TreePrefix {
        TreePrefix(format!("{}/", self.0))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreePrefix(String);

impl TreePrefix {
    pub const MAX_BYTES: usize = ArchivePrefix::MAX_BYTES + 1;

    pub fn new(value: impl Into<String>) -> Result<Self, ParseError> {
        inside_root(value.into(), "archive tree prefix", Self::MAX_BYTES).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
