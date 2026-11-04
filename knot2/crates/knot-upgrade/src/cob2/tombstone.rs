use std::sync::LazyLock;

use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::value::{Data, Object};
use knot_types::AccountDid;

pub(crate) const EDITOR: &str = "x-tngl-editor";
/// A soft-deleted record's `$type`. knot-cob2 stores it like any record.
static TOMBSTONE: LazyLock<Nsid> =
    LazyLock::new(|| Nsid::new_static("org.tangled.cob.tombstone").expect("valid NSID"));

/// `{ $type: TOMBSTONE }`, with the editor who erased it if known.
pub(crate) fn tombstone(editor: Option<&AccountDid>) -> Object {
    let mut record = Object(
        editor
            .map(|editor| (EDITOR.into(), Data::from(editor.as_str())))
            .into_iter()
            .collect(),
    );
    record
        .0
        .insert("$type".into(), Data::from(TOMBSTONE.as_str()));
    record
}

pub fn is_tombstone(record: &Object) -> bool {
    record.get("$type").and_then(|t| t.as_str()) == Some(TOMBSTONE.as_str())
}
