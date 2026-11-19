use crate::error::{Error, Result};

pub(crate) fn decode<T: serde::de::DeserializeOwned>(
    nsid: &'static str,
    value: impl serde::Serialize,
) -> Result<T> {
    serde_json::to_value(value)
        .and_then(serde_json::from_value)
        .map_err(|error| Error::decode(nsid, error.to_string()))
}

pub(crate) fn did_of(
    uri: &jacquard_common::types::string::AtUri,
) -> Result<jacquard_common::types::string::Did> {
    let authority = uri.authority();
    jacquard_common::types::string::Did::new_owned(authority.as_str())
        .map_err(|_| Error::invalid("did", authority.as_str()))
}

pub(crate) fn rkey_of(uri: &jacquard_common::types::string::AtUri) -> Result<String> {
    uri.rkey()
        .map(|rkey| rkey.as_str().to_owned())
        .ok_or_else(|| Error::invalid("record AT-URI", uri.as_str()))
}

pub(crate) fn object_id(what: &'static str, hex: &str) -> Result<gix_hash::ObjectId> {
    gix_hash::ObjectId::from_hex(hex.as_bytes()).map_err(|_| Error::invalid(what, hex))
}
