use bytes::Bytes;
use jacquard_common::DefaultStr;
use jacquard_common::types::string::{AtUri, Cid};

#[derive(Clone, Debug)]
pub struct RecordBody {
    pub uri: AtUri<DefaultStr>,
    pub cid: Cid<DefaultStr>,
    pub value: Bytes,
}

impl RecordBody {
    const FIXED_OVERHEAD: u64 = 128;

    pub fn weight(&self) -> u64 {
        Self::FIXED_OVERHEAD
            + self.value.len() as u64
            + self.uri.as_ref().len() as u64
            + self.cid.as_ref().len() as u64
    }
}

const TOMBSTONE_NSID: &str = "org.tangled.cob.tombstone";

#[derive(serde::Deserialize)]
struct TypeTag<'a> {
    #[serde(rename = "$type", borrow)]
    ty: Option<std::borrow::Cow<'a, str>>,
}

pub fn is_tombstone(value: &[u8]) -> bool {
    serde_json::from_slice::<TypeTag>(value)
        .is_ok_and(|tag| tag.ty.as_deref() == Some(TOMBSTONE_NSID))
}
