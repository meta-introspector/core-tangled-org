use http::StatusCode;

use knot_types::{Oid, RefName, RepoDid};

use crate::error::XrpcError;

pub(crate) fn encode_ref_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        match c {
            '%' => out.push_str("%25"),
            ':' => out.push_str("%3a"),
            '~' => out.push_str("%7e"),
            other => out.push(other),
        }
    }
    out
}

pub(crate) const KEEP_PREFIX: &str = "refs/tngl/keep/";

pub(crate) fn keep_ref(
    record_did: &RepoDid,
    address: &knot_types::RecordAddress,
    commit: Oid,
) -> Result<RefName, XrpcError> {
    RefName::new(format!(
        "{KEEP_PREFIX}{}/{}/{}/{}",
        encode_ref_component(record_did.as_str()),
        address.collection().as_str(),
        encode_ref_component(address.rkey().as_str()),
        commit,
    ))
    .map_err(|_e| {
        XrpcError::from_status(
            StatusCode::BAD_REQUEST,
            "record doesn't map to a usable ref name",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{encode_ref_component, keep_ref};
    use knot_types::{RefName, RepoDid};

    const OID: &str = "81158e200ff7e520a20b5e7505960cee4f35e4b3";

    fn keep_ref_for(
        did: &RepoDid,
        collection: &str,
        rkey: &str,
    ) -> Result<String, crate::error::XrpcError> {
        let address = knot_types::RecordAddress::new(
            knot_types::RecordCollection::new(collection).unwrap(),
            knot_types::RecordRkey::new(rkey).unwrap(),
        );
        keep_ref(did, &address, knot_types::Oid::from_hex(OID).unwrap())
            .map(|name| name.as_str().to_string())
    }

    #[test]
    fn keep_ref_for_a_did_and_tid_rkey_is_a_valid_ref_name() {
        assert_eq!(
            keep_ref_for(
                &RepoDid::new("did:plc:squid").unwrap(),
                "org.tangled.review.patch",
                "3jzfcijpj2z2a"
            )
            .unwrap(),
            "refs/tngl/keep/did%3aplc%3asquid/org.tangled.review.patch/3jzfcijpj2z2a/81158e200ff7e520a20b5e7505960cee4f35e4b3"
        );
    }

    #[test]
    fn keep_ref_for_a_rkey_that_is_itself_a_did_is_valid() {
        let name = keep_ref_for(
            &RepoDid::new("did:plc:squid").unwrap(),
            "org.tangled.snippet.string",
            "3jzfcijpj2z2a",
        )
        .unwrap();
        assert!(RefName::new(name).is_ok());
    }

    #[test]
    fn every_reserved_byte_in_a_component_is_percent_encoded() {
        assert_eq!(encode_ref_component("a:b~c%d"), "a%3ab%7ec%25d");
    }
    #[test]
    fn encoding_is_injective() {
        assert_ne!(
            encode_ref_component("did:web:knot:conch"),
            encode_ref_component("did:web:knot-conch")
        );
        assert_ne!(encode_ref_component("a%3ab"), encode_ref_component("a:b"));
        assert_eq!(encode_ref_component("a%3ab"), "a%253ab");
    }
}
