use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::Digest;

use knot_runtime::PublicKeyBytes;
use knot_runtime::Signer;
use knot_types::KnotServiceUrl;

use crate::identity::IdentityError;
use crate::identity::KNOT_HOME_SERVICE;
use crate::identity::KNOT_HOME_TYPE;
use crate::identity::did_key_for;

pub const ATPROTO_PDS_SERVICE: &str = "atproto_pds";
pub const PDS_SERVICE_TYPE: &str = "AtprotoPersonalDataServer";

const PLC_OP_TYPE: &str = "plc_operation";
const CID_DAG_CBOR_CODEC: u64 = 0x71;
const MULTIHASH_SHA2_256_CODE: u64 = 0x12;
const PLC_MAX_OPERATION_BYTES: usize = 7500;

pub struct RepoTarget {
    knot_did_key: String,
    pds_endpoint: String,
    home_origin: String,
}

impl RepoTarget {
    pub fn new(knot_public: &PublicKeyBytes, service_url: &KnotServiceUrl) -> Self {
        let pds_endpoint = service_url.as_str().trim_end_matches('/').to_owned();
        let home_origin = url::Url::parse(service_url.as_str())
            .map(|url| url.origin().ascii_serialization())
            .unwrap_or_else(|_| pds_endpoint.clone());
        Self {
            knot_did_key: did_key_for(knot_public),
            pds_endpoint,
            home_origin,
        }
    }

    pub fn knot_did_key(&self) -> &str {
        &self.knot_did_key
    }

    pub fn satisfied_by(&self, last_op: &Value) -> Result<bool, IdentityError> {
        let current = Operation::parse(last_op).ok_or_else(unsupported_shape)?;
        let desired = desired_operation(self, &current);
        Ok(current.rotation_keys == desired.rotation_keys
            && current.verification_methods == desired.verification_methods
            && current.services == desired.services)
    }
}

fn unsupported_shape() -> IdentityError {
    IdentityError::Op("previous operation isn't a supported plc_operation shape".into())
}

#[derive(Serialize, Deserialize)]
struct Operation {
    #[serde(rename = "type")]
    op_type: String,
    #[serde(rename = "rotationKeys")]
    rotation_keys: Vec<String>,
    #[serde(rename = "verificationMethods")]
    verification_methods: Map<String, Value>,
    #[serde(rename = "alsoKnownAs")]
    also_known_as: Vec<Value>,
    services: Map<String, Value>,
}

impl Operation {
    fn parse(op: &Value) -> Option<Self> {
        let parsed: Operation = serde_json::from_value(op.clone()).ok()?;
        (parsed.op_type == PLC_OP_TYPE).then_some(parsed)
    }
}

#[derive(Deserialize)]
struct ServiceEndpoint {
    endpoint: String,
}

fn points_at_origin(endpoint: &str, origin: &str) -> bool {
    url::Url::parse(endpoint).is_ok_and(|parsed| parsed.origin().ascii_serialization() == origin)
}

fn desired_operation(target: &RepoTarget, current: &Operation) -> Operation {
    let home = current
        .services
        .get(KNOT_HOME_SERVICE)
        .and_then(|entry| serde_json::from_value::<ServiceEndpoint>(entry.clone()).ok())
        .map(|home| {
            if points_at_origin(&home.endpoint, &target.home_origin) {
                json!({
                    "type": KNOT_HOME_TYPE,
                    "endpoint": home.endpoint,
                })
            } else {
                fresh_home(target)
            }
        })
        .unwrap_or_else(|| fresh_home(target));
    let mut desired = Operation {
        op_type: PLC_OP_TYPE.to_owned(),
        rotation_keys: vec![target.knot_did_key.clone()],
        verification_methods: current.verification_methods.clone(),
        also_known_as: current.also_known_as.clone(),
        services: current.services.clone(),
    };
    desired.verification_methods.insert(
        crate::identity::ATPROTO_METHOD.to_owned(),
        json!(target.knot_did_key),
    );
    desired.services.insert(
        ATPROTO_PDS_SERVICE.to_owned(),
        json!({ "type": PDS_SERVICE_TYPE, "endpoint": target.pds_endpoint }),
    );
    desired.services.insert(KNOT_HOME_SERVICE.to_owned(), home);
    desired
}

fn fresh_home(target: &RepoTarget) -> Value {
    json!({ "type": KNOT_HOME_TYPE, "endpoint": target.pds_endpoint })
}

fn encode_unsigned_cbor(op: &Value) -> Result<Vec<u8>, IdentityError> {
    let mut unsigned = op.clone();
    if let Some(object) = unsigned.as_object_mut() {
        object.remove("sig");
    }
    serde_ipld_dagcbor::to_vec(&unsigned).map_err(|error| IdentityError::Encode(error.to_string()))
}

fn operation_cid(op: &Value) -> Result<String, IdentityError> {
    let bytes =
        serde_ipld_dagcbor::to_vec(op).map_err(|error| IdentityError::Encode(error.to_string()))?;
    let digest = sha2::Sha256::digest(&bytes);
    let multihash = cid::multihash::Multihash::wrap(MULTIHASH_SHA2_256_CODE, &digest)
        .map_err(|error| IdentityError::Encode(error.to_string()))?;
    Ok(cid::Cid::new_v1(CID_DAG_CBOR_CODEC, multihash).to_string())
}

fn signed(mut op: Value, signer: &dyn Signer) -> Result<Value, IdentityError> {
    let unsigned = encode_unsigned_cbor(&op)?;
    let sig = URL_SAFE_NO_PAD.encode(signer.sign(&unsigned).as_bytes());
    match op.as_object_mut() {
        Some(object) => {
            object.insert("sig".into(), Value::String(sig));
        }
        None => return Err(IdentityError::Op("operation isn't a JSON object".into())),
    }
    let bytes = serde_ipld_dagcbor::to_vec(&op)
        .map_err(|error| IdentityError::Encode(error.to_string()))?;
    if bytes.len() > PLC_MAX_OPERATION_BYTES {
        return Err(IdentityError::Op(format!(
            "encoded operation is {} bytes over the {PLC_MAX_OPERATION_BYTES}-byte limit",
            bytes.len()
        )));
    }
    Ok(op)
}

pub fn update_operation(
    signer: &dyn Signer,
    last_op: &Value,
    target: &RepoTarget,
) -> Result<Value, IdentityError> {
    let current = Operation::parse(last_op).ok_or_else(unsupported_shape)?;
    let desired = desired_operation(target, &current);
    let mut op =
        serde_json::to_value(desired).map_err(|error| IdentityError::Encode(error.to_string()))?;
    op["prev"] = json!(operation_cid(last_op)?);
    signed(op, signer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn test_signer(seed: u8) -> knot_runtime::K256Signer {
        knot_runtime::K256Signer::from_slice(&[seed; 32]).expect("a fixed scalar signs")
    }

    fn cafe_url() -> KnotServiceUrl {
        KnotServiceUrl::new("https://knot.oyster.cafe").expect("constant test url is valid")
    }

    #[test]
    fn a_second_rotation_key_defeats_satisfaction_until_collapsed() {
        let knot = test_signer(3);
        let stranger = test_signer(4);
        let target = RepoTarget::new(&knot.public_key(), &cafe_url());
        let last = json!({
            "type": PLC_OP_TYPE,
            "rotationKeys": [did_key_for(&knot.public_key()), did_key_for(&stranger.public_key())],
            "verificationMethods": {"atproto": did_key_for(&knot.public_key())},
            "alsoKnownAs": [],
            "services": {},
        });
        assert!(
            !target.satisfied_by(&last).unwrap(),
            "a document keeping a second rotation authority isn't converged"
        );
        let collapsed = update_operation(&stranger, &last, &target).unwrap();
        assert_eq!(
            collapsed["rotationKeys"],
            json!([did_key_for(&knot.public_key())]),
            "the update collapses rotation onto the knot key alone"
        );
        assert!(target.satisfied_by(&collapsed).unwrap());
    }

    #[test]
    fn an_oversized_operation_refuses_to_encode() {
        let signer = test_signer(6);
        let target = RepoTarget::new(&signer.public_key(), &cafe_url());
        let filler = "p".repeat(9000);
        let last = json!({
            "type": PLC_OP_TYPE,
            "rotationKeys": [did_key_for(&signer.public_key())],
            "verificationMethods": {"atproto": did_key_for(&signer.public_key())},
            "alsoKnownAs": [format!("at://{filler}")],
            "services": {"atproto_pds": {
                "type": PDS_SERVICE_TYPE,
                "endpoint": format!("https://pad.example/{filler}"),
            }},
        });
        let error = update_operation(&signer, &last, &target).unwrap_err();
        assert!(matches!(&error, IdentityError::Op(message) if message.contains("byte limit")));
    }

    #[test]
    fn operation_cids_reproduce_the_directory_over_a_captured_operation() {
        let captured = json!({
            "sig": "ZznbxHinpBI3NgEYWzXUXLA65s2U1ezJooreZlscHYQRfd4EMlijqhpikGMabs-81Tsy4Mt9Iscpmk7Uz13aAg",
            "prev": null,
            "type": PLC_OP_TYPE,
            "services": {},
            "alsoKnownAs": ["at://op0"],
            "rotationKeys": [
                "did:key:zQ3shmWf4f6ZwzNyjUDYw4oFQjgHWZoYZDjJYtz75YfYYrphB",
                "did:key:zQ3shr2PwdoF6kbuYYymyZq6YbGWShiTXAkdMioCPdSdPL9NV"
            ],
            "verificationMethods": {},
        });
        let stored_cid = "bafyreihqa4o4gsyai22ydms6j4cua6yr6tuc7trq2temvnycadk2daniru";
        assert_eq!(
            operation_cid(&captured).unwrap(),
            stored_cid,
            "the directory hashes signed operations including sig"
        );
    }

    #[test]
    fn a_foreign_tangled_knot_origin_is_replaced_instead_of_kept() {
        let knot = test_signer(7);
        let target = RepoTarget::new(&knot.public_key(), &cafe_url());
        let last = json!({
            "type": PLC_OP_TYPE,
            "rotationKeys": [did_key_for(&knot.public_key())],
            "verificationMethods": {"atproto": did_key_for(&knot.public_key())},
            "alsoKnownAs": [],
            "services": {"tangled_knot": {
                "type": KNOT_HOME_TYPE,
                "endpoint": "https://knot.oyster.cafe.evil.example/repo/lure",
            }},
        });
        assert!(
            !target.satisfied_by(&last).unwrap(),
            "a home service pointing at a stranger's origin isn't converged"
        );
        let replaced = update_operation(&knot, &last, &target).unwrap();
        assert_eq!(
            replaced["services"]["tangled_knot"]["endpoint"],
            "https://knot.oyster.cafe"
        );
        assert!(target.satisfied_by(&replaced).unwrap());
    }

    #[test]
    fn a_same_origin_home_keeps_its_path_and_gains_the_canonical_type() {
        let knot = test_signer(8);
        let target = RepoTarget::new(&knot.public_key(), &cafe_url());
        let last = json!({
            "type": PLC_OP_TYPE,
            "rotationKeys": [did_key_for(&knot.public_key())],
            "verificationMethods": {"atproto": did_key_for(&knot.public_key())},
            "alsoKnownAs": [],
            "services": {"tangled_knot": {
                "type": "TangledKnotV1",
                "endpoint": "https://knot.oyster.cafe/repo/tagged",
            }},
        });
        let update = update_operation(&knot, &last, &target).unwrap();
        assert_eq!(
            update["services"]["tangled_knot"],
            json!({
                "type": "TangledKnot",
                "endpoint": "https://knot.oyster.cafe/repo/tagged",
            }),
            "same-origin paths survive; only the type moves to the canonical one"
        );
        assert!(target.satisfied_by(&update).unwrap());
    }
}
