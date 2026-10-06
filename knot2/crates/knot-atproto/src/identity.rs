use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use knot_runtime::{Entropy, PublicKeyBytes, Signer};
use knot_types::{ActorId, KnotId, KnotServiceUrl, OwnerDid, RepoDid, RepoRkey};
use serde::Serialize;
use sha2::{Digest, Sha256};

const PLC_OP_TYPE: &str = "plc_operation";
pub(crate) const ATPROTO_METHOD: &str = "atproto";
pub(crate) const KNOT_HOME_SERVICE: &str = "tangled_knot";
pub(crate) const KNOT_HOME_TYPE: &str = "TangledKnot";
const PDS_SERVICE_ID: &str = crate::plc::ATPROTO_PDS_SERVICE;
const DID_PLC_PREFIX: &str = "did:plc:";
const DID_SUFFIX_LEN: usize = 24;
const MINT_NONCE_LEN: usize = 16;

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("plc operation couldn't be encoded: {0}")]
    Encode(String),
    #[error("plc operation shape unsupported: {0}")]
    Op(String),
    #[error("derived did:plc isn't valid DID: {0}")]
    Did(#[from] knot_types::ParseError),
}

#[derive(Serialize)]
struct PlcService {
    r#type: &'static str,
    endpoint: String,
}

#[derive(Serialize)]
struct PlcOperation {
    #[serde(rename = "type")]
    op_type: &'static str,
    #[serde(rename = "rotationKeys")]
    rotation_keys: Vec<String>,
    #[serde(rename = "verificationMethods")]
    verification_methods: BTreeMap<&'static str, String>,
    #[serde(rename = "alsoKnownAs")]
    also_known_as: Vec<String>,
    services: BTreeMap<&'static str, PlcService>,
    prev: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sig: Option<String>,
}

pub struct PreparedRepoDid {
    pub did: RepoDid,
    operation: serde_json::Value,
}

impl PreparedRepoDid {
    pub fn operation(&self) -> &serde_json::Value {
        &self.operation
    }
}

pub(crate) fn did_key_for(public: &PublicKeyBytes) -> String {
    format!("did:key:{}", multikey_secp256k1(public))
}

fn multikey_secp256k1(public: &PublicKeyBytes) -> ActorId {
    ActorId::from_secp256k1(public.as_bytes())
}

fn encode_cbor(operation: &PlcOperation) -> Result<Vec<u8>, IdentityError> {
    serde_ipld_dagcbor::to_vec(operation).map_err(|error| IdentityError::Encode(error.to_string()))
}

pub struct MintNonce([u8; MINT_NONCE_LEN]);

impl MintNonce {
    pub fn mint(entropy: &dyn Entropy, owner: &OwnerDid, rkey: &RepoRkey) -> Self {
        let mut bytes = [0u8; MINT_NONCE_LEN];
        entropy.derive(mint_label(owner, rkey)).fill(&mut bytes);
        Self(bytes)
    }

    fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

fn mint_label(owner: &OwnerDid, rkey: &RepoRkey) -> u64 {
    [owner.as_str(), rkey.as_str()]
        .iter()
        .flat_map(|part| part.bytes().chain(std::iter::once(0u8)))
        .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}

pub fn prepare_repo_did(
    signer: &dyn Signer,
    knot_service_url: &KnotServiceUrl,
    mint_nonce: &MintNonce,
) -> Result<PreparedRepoDid, IdentityError> {
    let tag = base32::encode(
        base32::Alphabet::Rfc4648 { padding: false },
        mint_nonce.as_bytes(),
    )
    .to_lowercase();
    let base = knot_service_url.as_str();
    let knot_key = did_key_for(&signer.public_key());
    let mut operation = PlcOperation {
        op_type: PLC_OP_TYPE,
        rotation_keys: vec![knot_key.clone()],
        verification_methods: BTreeMap::from([(ATPROTO_METHOD, knot_key)]),
        also_known_as: Vec::new(),
        services: BTreeMap::from([
            (
                KNOT_HOME_SERVICE,
                PlcService {
                    r#type: KNOT_HOME_TYPE,
                    endpoint: format!("{base}/repo/{tag}"),
                },
            ),
            (
                PDS_SERVICE_ID,
                PlcService {
                    r#type: crate::plc::PDS_SERVICE_TYPE,
                    endpoint: base.to_owned(),
                },
            ),
        ]),
        prev: None,
        sig: None,
    };

    let unsigned = encode_cbor(&operation)?;
    operation.sig = Some(URL_SAFE_NO_PAD.encode(signer.sign(&unsigned).as_bytes()));

    let signed = encode_cbor(&operation)?;
    let did = derive_did_plc(&signed)?;
    let operation = serde_json::to_value(operation)
        .map_err(|error| IdentityError::Encode(error.to_string()))?;
    Ok(PreparedRepoDid { did, operation })
}

fn derive_did_plc(signed_cbor: &[u8]) -> Result<RepoDid, IdentityError> {
    let digest = Sha256::digest(signed_cbor);
    let encoded =
        base32::encode(base32::Alphabet::Rfc4648 { padding: false }, &digest).to_lowercase();
    let suffix: String = encoded.chars().take(DID_SUFFIX_LEN).collect();
    Ok(RepoDid::new(format!("{DID_PLC_PREFIX}{suffix}"))?)
}

pub fn knot_did_document(
    knot: &KnotId,
    signing_key: &PublicKeyBytes,
    service_url: &KnotServiceUrl,
) -> serde_json::Value {
    did_web_document(knot, signing_key, service_url)
}

fn did_web_document(
    id: &KnotId,
    signing_key: &PublicKeyBytes,
    service_url: &KnotServiceUrl,
) -> serde_json::Value {
    serde_json::json!({
        "@context": [
            "https://www.w3.org/ns/did/v1",
            "https://w3id.org/security/multikey/v1",
            "https://w3id.org/security/suites/secp256k1-2019/v1"
        ],
        "id": id,
        "verificationMethod": [{
            "id": format!("{id}#{ATPROTO_METHOD}"),
            "type": "Multikey",
            "controller": id,
            "publicKeyMultibase": multikey_secp256k1(signing_key)
        }],
        "service": [{
            "id": format!("#{KNOT_HOME_SERVICE}"),
            "type": KNOT_HOME_TYPE,
            "serviceEndpoint": service_url
        }, {
            "id": format!("#{PDS_SERVICE_ID}"),
            "type": crate::plc::PDS_SERVICE_TYPE,
            "serviceEndpoint": service_url
        }]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use knot_runtime::verify;

    #[test]
    fn did_derivation_is_deterministic_and_nonce_sensitive() {
        let key = runtime_signer(2);
        let first = prepare_repo_did(
            &key,
            &KnotServiceUrl::new("https://nel.pet").unwrap(),
            &repo_nonce(101),
        )
        .unwrap();
        let again = prepare_repo_did(
            &key,
            &KnotServiceUrl::new("https://nel.pet").unwrap(),
            &repo_nonce(101),
        )
        .unwrap();
        assert_eq!(first.did, again.did);
        assert_eq!(first.operation(), again.operation());

        let slashed = prepare_repo_did(
            &key,
            &KnotServiceUrl::new("https://nel.pet/").unwrap(),
            &repo_nonce(101),
        )
        .unwrap();
        assert_eq!(
            first.did, slashed.did,
            "a trailing slash on the knot url changes neither the endpoint nor the did"
        );

        let other_nonce = prepare_repo_did(
            &key,
            &KnotServiceUrl::new("https://nel.pet").unwrap(),
            &repo_nonce(102),
        )
        .unwrap();
        assert_ne!(
            first.did, other_nonce.did,
            "shared knot key no longer distinguishes repos; mint nonce must"
        );
    }

    #[test]
    fn the_derived_did_plc_is_pinned_and_well_formed() {
        let prepared = prepare_repo_did(
            &runtime_signer(1),
            &KnotServiceUrl::new("https://knot.oyster.cafe").unwrap(),
            &repo_nonce(104),
        )
        .unwrap();
        let did = prepared.did.as_str();
        assert_eq!(
            did, "did:plc:uvctvz2ohwroy3n7hdau6tu5",
            "any change to this value means did:plc derivation no longer matches the PLC directory"
        );
        let suffix = did.strip_prefix(DID_PLC_PREFIX).unwrap();
        assert_eq!(suffix.len(), DID_SUFFIX_LEN);
        assert!(
            suffix
                .chars()
                .all(|c| c.is_ascii_lowercase() || ('2'..='7').contains(&c)),
            "the did:plc suffix is lowercase base32"
        );
    }

    #[test]
    fn the_operation_signature_verifies_against_the_repo_key_over_the_unsigned_cbor() {
        let key = runtime_signer(5);
        let prepared = prepare_repo_did(
            &key,
            &KnotServiceUrl::new("https://nel.pet").unwrap(),
            &repo_nonce(106),
        )
        .unwrap();
        let operation = prepared.operation();

        let signature_b64 = operation["sig"].as_str().unwrap();
        let signature =
            knot_runtime::Signature::from_bytes(URL_SAFE_NO_PAD.decode(signature_b64).unwrap());

        let mut unsigned = operation.clone();
        unsigned.as_object_mut().unwrap().remove("sig");
        let unsigned_cbor = serde_ipld_dagcbor::to_vec(&unsigned).unwrap();

        assert!(
            verify(&key.public_key(), &unsigned_cbor, &signature),
            "genesis op is self-signed by repo rotation key over its unsigned dag-cbor"
        );
    }

    #[test]
    fn the_genesis_op_marks_the_home_knot_and_publishes_the_knot_as_pds() {
        let key = runtime_signer(6);
        let prepared = prepare_repo_did(
            &key,
            &KnotServiceUrl::new("https://knot.oyster.cafe").unwrap(),
            &repo_nonce(107),
        )
        .unwrap();
        let operation = prepared.operation();

        assert_eq!(operation["type"], "plc_operation");
        assert_eq!(operation["prev"], serde_json::Value::Null);
        assert_eq!(operation["alsoKnownAs"], serde_json::json!([]));
        assert!(
            operation["services"][KNOT_HOME_SERVICE]["endpoint"]
                .as_str()
                .unwrap()
                .starts_with("https://knot.oyster.cafe/repo/")
        );
        assert_eq!(
            operation["services"][KNOT_HOME_SERVICE]["type"],
            KNOT_HOME_TYPE
        );
        let expected_key = did_key_for(&key.public_key());
        assert_eq!(
            operation["services"]["atproto_pds"],
            serde_json::json!({
                "type": crate::plc::PDS_SERVICE_TYPE,
                "endpoint": "https://knot.oyster.cafe"
            })
        );
        assert_eq!(
            operation["verificationMethods"],
            serde_json::json!({ "atproto": expected_key })
        );
        assert_eq!(operation["rotationKeys"][0], expected_key);
        assert_eq!(operation["rotationKeys"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn the_knot_document_declares_its_signing_key_and_tangled_knot_service() {
        let key = runtime_signer(7);
        let knot = KnotId::new("did:web:knot.oyster.cafe").unwrap();
        let document = knot_did_document(
            &knot,
            &key.public_key(),
            &KnotServiceUrl::new("https://knot.oyster.cafe").unwrap(),
        );

        assert_eq!(
            document["verificationMethod"][0]["id"], "did:web:knot.oyster.cafe#atproto",
            "knot publishes its signing key under the atproto method"
        );
        assert_eq!(
            document["verificationMethod"][0]["publicKeyMultibase"],
            serde_json::json!(multikey_secp256k1(&key.public_key())),
            "published verification method is the knot's own signing key"
        );
        assert_eq!(
            document["service"][0],
            serde_json::json!({
                "id": "#tangled_knot",
                "type": "TangledKnot",
                "serviceEndpoint": "https://knot.oyster.cafe"
            }),
            "knot self-declares its tangled_knot service at the knot root"
        );
        assert_eq!(
            document["service"][1],
            serde_json::json!({
                "id": "#atproto_pds",
                "type": crate::plc::PDS_SERVICE_TYPE,
                "serviceEndpoint": "https://knot.oyster.cafe"
            }),
            "knot publishes itself as its own PDS beside the service entry"
        );
    }

    #[test]
    fn the_update_operation_reaches_the_desired_shape_and_chains_prev() {
        let key = runtime_signer(8);
        let target = crate::plc::RepoTarget::new(
            &key.public_key(),
            &KnotServiceUrl::new("https://knot.oyster.cafe").unwrap(),
        );
        let genesis = prepare_repo_did(
            &key,
            &KnotServiceUrl::new("https://knot.oyster.cafe").unwrap(),
            &repo_nonce(108),
        )
        .unwrap();
        let last = genesis.operation();

        assert!(
            target.satisfied_by(last).unwrap(),
            "a fresh genesis op is already in the desired account shape"
        );
        let update = crate::plc::update_operation(&key, last, &target).unwrap();
        assert_eq!(
            update["rotationKeys"],
            serde_json::json!([did_key_for(&key.public_key())]),
            "the update pins rotation to the knot key"
        );
        assert_eq!(
            update["verificationMethods"]["atproto"],
            did_key_for(&key.public_key())
        );
        let pds = &update["services"]["atproto_pds"];
        assert_eq!(pds["type"], crate::plc::PDS_SERVICE_TYPE);
        assert_eq!(pds["endpoint"], "https://knot.oyster.cafe");
        assert!(
            update["services"][KNOT_HOME_SERVICE]["endpoint"]
                .as_str()
                .unwrap()
                .starts_with("https://knot.oyster.cafe/repo/"),
            "the tangled_knot service survives the snapshot with its repo path"
        );
        assert!(
            update["prev"]
                .as_str()
                .expect("a chained update carries prev")
                .starts_with("bafyre"),
            "prev must be a CIDv1 dag-cbor string the way the directory serves them"
        );
        assert_ne!(update["sig"], serde_json::Value::Null);
        assert!(
            target.satisfied_by(&update).unwrap(),
            "the signed update lands in the desired shape"
        );

        let mut tampered = update.clone();
        tampered["verificationMethods"]["atproto"] =
            serde_json::Value::String(did_key_for(&runtime_signer(9).public_key()));
        assert!(
            !target.satisfied_by(&tampered).unwrap(),
            "a substituted signing key no longer satisfies"
        );
    }

    #[test]
    fn legacy_knot1_document_is_rewritten_to_desired_shape() {
        let per_repo = runtime_signer(10);
        let knot = runtime_signer(11);
        let legacy = serde_json::json!({
            "type": "plc_operation",
            "rotationKeys": [did_key_for(&per_repo.public_key())],
            "verificationMethods": {"atproto": did_key_for(&per_repo.public_key())},
            "alsoKnownAs": [],
            "services": {"atproto_pds": {
                "type": crate::plc::PDS_SERVICE_TYPE,
                "endpoint": "https://old.knot.example"
            }},
            "prev": null,
            "sig": "AAAA"
        });
        let target = crate::plc::RepoTarget::new(
            &knot.public_key(),
            &KnotServiceUrl::new("https://new.knot.example").unwrap(),
        );
        assert!(!target.satisfied_by(&legacy).unwrap());
        let replacement = crate::plc::update_operation(&per_repo, &legacy, &target).unwrap();
        assert_eq!(
            replacement["rotationKeys"],
            serde_json::json!([did_key_for(&knot.public_key())]),
            "the replacement moves rotation to the knot key in the same operation"
        );
        assert_eq!(
            replacement["services"]["tangled_knot"],
            serde_json::json!({
                "type": "TangledKnot",
                "endpoint": "https://new.knot.example",
            }),
            "a knot1 document without a home service gains one pointing here"
        );
        assert!(target.satisfied_by(&replacement).unwrap());
    }
}
