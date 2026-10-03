use std::collections::HashMap;

use gengo_language::{Category, Language};
use knot_types::LanguageBytes;

use crate::linguist;

pub const READ_LIMIT: usize = 16 * 1024;
pub const SIZE_LIMIT: u64 = 1024 * 1024;

pub use knot_types::LanguageName;

fn looks_binary(content: &[u8]) -> bool {
    content.contains(&0)
}

fn category_of(name: &'static str, fallback: Category) -> Category {
    name.parse::<Language>()
        .map(|language| language.category())
        .unwrap_or(fallback)
}

// whether a walk goes into the tree at `path`
pub fn descends(path: &str) -> bool {
    !linguist::is_vendor_dir(path)
}

// whether a blob at `path` is worth reading at all
pub fn counts(path: &str) -> bool {
    !linguist::is_skipped_path(path)
}

// whether a blob of `size` bytes gets its head read, otherwise it's tallied as empty content
pub fn reads_content(size: u64) -> bool {
    size <= SIZE_LIMIT
}

// `content` is at most the first READ_LIMIT bytes of the blob, or empty past SIZE_LIMIT
pub fn tally(
    path: &str,
    size: u64,
    content: &[u8],
    sizes: &mut HashMap<LanguageName, LanguageBytes>,
) {
    if looks_binary(content) {
        return;
    }
    let Some(language) = Language::pick(path, content, READ_LIMIT) else {
        return;
    };
    let name = LanguageName::new(linguist::group(language.name()));
    if !matches!(
        category_of(name.as_str(), language.category()),
        Category::Programming | Category::Markup
    ) {
        return;
    }
    let slot = sizes.entry(name).or_default();
    *slot = slot.saturating_add_bytes(size);
}
