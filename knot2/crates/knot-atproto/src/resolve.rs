use std::borrow::Cow;

use knot_runtime::PublicKeyBytes;
use knot_types::crypto::{KeyCodec, PublicKey as CryptoKey};
use knot_types::did_doc::DidDocument;
use knot_types::{AccountDid, Handle, HttpStatus, RepoDid, ServiceDid};
use url::{Host, Url};

const INDEXER_SERVICE_ID: &str = "#tangled_indexer";

const LEGACY_K256_KIND: &str = "EcdsaSecp256k1VerificationKey2019";
const LEGACY_P256_KIND: &str = "EcdsaSecp256r1VerificationKey2019";
const SPINDLE_SERVICE_ID: &str = "#tangled_spindle";
const SPINDLE_SERVICE_TYPE: &str = "TangledSpindle";
const KNOT_SERVICE_ID: &str = "#tangled_knot";
const KNOT_SERVICE_TYPE: &str = "TangledKnot";

#[derive(Debug, Clone, thiserror::Error)]
pub enum ResolveError {
    #[error("unsupported DID method in {value:?}")]
    UnsupportedMethod { value: String },
    #[error("DID {value:?} doesn't form a resolvable document location")]
    Unresolvable { value: String },
    #[error("DID document fetch returned HTTP {status}")]
    Status { status: HttpStatus },
    #[error("network failure resolving DID document: {0}")]
    Network(#[from] knot_runtime::NetworkError),
    #[error("DID document isn't valid JSON: {0}")]
    Malformed(String),
    #[error("DID document for {requested:?} claims to describe {document:?}")]
    IdMismatch { requested: String, document: String },
    #[error("refusing to resolve over non-https endpoint: {url}")]
    InsecureScheme { url: String },
    #[error("refusing to resolve non-public address {host}")]
    BlockedHost { host: String },
    #[error("DID document declares no atproto signing key")]
    MissingSigningKey,
    #[error("DID document signing key is unusable: {0}")]
    BadSigningKey(String),
    #[error("DID document declares no atproto_pds service endpoint")]
    MissingPds,
    #[error("atproto_pds endpoint {value:?} isn't valid URL")]
    BadPds { value: String },
    #[error("DID document declares no tangled_spindle service endpoint")]
    MissingSpindle,
    #[error("tangled_spindle endpoint {value:?} isn't valid URL")]
    BadSpindle { value: String },
    #[error("DID document declares no tangled_knot service endpoint")]
    MissingKnot,
    #[error("tangled_knot endpoint {value:?} isn't valid URL")]
    BadKnot { value: String },
    #[error("PLC directory {value:?} isn't valid http(s) base URL")]
    BadPlcDirectory { value: String },
    #[error("slingshot {value:?} isn't valid http(s) base URL")]
    BadSlingshot { value: String },
    #[error("identity {did} recently failed to resolve and is negatively cached")]
    RecentlyFailed { did: AccountDid },
    #[error("{did} doesn't have a DID document, the directory answered HTTP {status}")]
    Gone { did: AccountDid, status: HttpStatus },
    #[error("did:web document for {did} doesn't publish expected signing key")]
    ExpectedKeyAbsent { did: RepoDid },
    #[error("handle {handle} has no atproto DNS or well-known record")]
    HandleUnresolvable { handle: Handle },
    #[error("handle {handle} resolves to more than one distinct DID")]
    HandleAmbiguous { handle: Handle },
    #[error("handle {handle} points at {value:?}, which isn't a valid DID")]
    HandleForwardMalformed { handle: Handle, value: String },
    #[error("handle {handle} resolved to {resolved} but that document claims {claimed:?}")]
    HandleMismatch {
        handle: Handle,
        resolved: AccountDid,
        claimed: Option<Handle>,
    },
    #[error("handle {handle} recently failed to resolve and is negatively cached")]
    HandleRecentlyFailed { handle: Handle },
}

impl ResolveError {
    pub fn is_transient(&self) -> bool {
        match self {
            ResolveError::Network(_) => true,
            ResolveError::Status { status } => status.is_transient(),
            _ => false,
        }
    }

    pub fn is_gone(&self) -> bool {
        match self {
            ResolveError::Gone { .. } | ResolveError::Unresolvable { .. } => true,
            ResolveError::UnsupportedMethod { .. }
            | ResolveError::Status { .. }
            | ResolveError::Network(_)
            | ResolveError::Malformed(_)
            | ResolveError::IdMismatch { .. }
            | ResolveError::InsecureScheme { .. }
            | ResolveError::BlockedHost { .. }
            | ResolveError::MissingSigningKey
            | ResolveError::BadSigningKey(_)
            | ResolveError::MissingPds
            | ResolveError::BadPds { .. }
            | ResolveError::MissingSpindle
            | ResolveError::BadSpindle { .. }
            | ResolveError::MissingKnot
            | ResolveError::BadKnot { .. }
            | ResolveError::BadPlcDirectory { .. }
            | ResolveError::BadSlingshot { .. }
            | ResolveError::RecentlyFailed { .. }
            | ResolveError::ExpectedKeyAbsent { .. }
            | ResolveError::HandleUnresolvable { .. }
            | ResolveError::HandleAmbiguous { .. }
            | ResolveError::HandleForwardMalformed { .. }
            | ResolveError::HandleMismatch { .. }
            | ResolveError::HandleRecentlyFailed { .. } => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdsEndpoint(Url);

impl PdsEndpoint {
    pub fn new(url: Url) -> Result<Self, ResolveError> {
        match http_base(&url) {
            true => Ok(Self(url)),
            false => Err(ResolveError::BadPds {
                value: url.as_str().to_string(),
            }),
        }
    }

    pub fn url(&self) -> &Url {
        &self.0
    }
}

#[derive(Debug, Clone)]
pub struct PlcDirectory(Url);

impl PlcDirectory {
    pub fn new(url: Url) -> Result<Self, ResolveError> {
        match http_base(&url) {
            true => Ok(Self(url)),
            false => Err(ResolveError::BadPlcDirectory {
                value: url.as_str().to_string(),
            }),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Slingshot(Url);

impl Slingshot {
    pub fn new(url: Url) -> Result<Self, ResolveError> {
        match http_base(&url) {
            true => Ok(Self(url)),
            false => Err(ResolveError::BadSlingshot {
                value: url.as_str().to_string(),
            }),
        }
    }

    pub fn url(&self) -> &Url {
        &self.0
    }
}

fn http_base(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}

#[derive(Debug, Clone)]
pub struct Identity {
    pub did: AccountDid,
    pub handles: Vec<Handle>,
    pub signing_key: CryptoKey<'static>,
    // indexers publish a key and no pds and a jwt check only needs the key
    pds: Option<PdsEndpoint>,
    pub(crate) indexer: Option<Url>,
}

impl Identity {
    pub fn pds(&self) -> Result<&PdsEndpoint, ResolveError> {
        self.pds.as_ref().ok_or(ResolveError::MissingPds)
    }

    pub fn primary_handle(&self) -> Option<&Handle> {
        self.handles.first()
    }

    pub fn listens_as_indexer(&self) -> bool {
        self.indexer.is_some()
    }

    pub fn claims_handle(&self, handle: &Handle) -> bool {
        self.handles.iter().any(|known| known == handle)
    }
}

pub(crate) fn document_url(
    did: &AccountDid,
    plc_directory: &PlcDirectory,
) -> Result<Url, ResolveError> {
    let value = did.as_str();
    if value.strip_prefix("did:plc:").is_some() {
        let base = plc_directory.0.as_str().trim_end_matches('/');
        Url::parse(&format!("{base}/{value}")).map_err(|_| ResolveError::Unresolvable {
            value: value.to_string(),
        })
    } else if let Some(rest) = value.strip_prefix("did:web:") {
        web_document_url(rest).ok_or(ResolveError::Unresolvable {
            value: value.to_string(),
        })
    } else {
        Err(ResolveError::UnsupportedMethod {
            value: value.to_string(),
        })
    }
}

pub(crate) fn guard_fetch_url(url: &Url) -> Result<(), ResolveError> {
    if url.scheme() != "https" {
        return Err(ResolveError::InsecureScheme {
            url: url.as_str().to_string(),
        });
    }
    let blocked = match url.host() {
        Some(Host::Ipv4(ip)) => knot_runtime::is_blocked_ip(ip.into()).then(|| ip.to_string()),
        Some(Host::Ipv6(ip)) => knot_runtime::is_blocked_ip(ip.into()).then(|| ip.to_string()),
        _ => None,
    };
    match blocked {
        Some(host) => Err(ResolveError::BlockedHost { host }),
        None => Ok(()),
    }
}

fn web_document_url(rest: &str) -> Option<Url> {
    let mut segments = rest.split(':');
    let authority = segments.next().filter(|head| !head.is_empty())?;
    let host = authority.replace("%3A", ":").replace("%3a", ":");
    let path: Vec<&str> = segments.collect();
    let tail = if path.is_empty() {
        ".well-known/did.json".to_string()
    } else if path.iter().any(|segment| segment.is_empty()) {
        return None;
    } else {
        format!("{}/did.json", path.join("/"))
    };
    Url::parse(&format!("https://{host}/{tail}")).ok()
}

fn account_document(did: &AccountDid, body: &[u8]) -> Result<DidDocument, ResolveError> {
    let document: DidDocument =
        serde_json::from_slice(body).map_err(|error| ResolveError::Malformed(error.to_string()))?;
    if AccountDid::new(document.id.as_str()).ok().as_ref() != Some(did) {
        return Err(ResolveError::IdMismatch {
            requested: did.as_str().to_string(),
            document: document.id.as_str().to_string(),
        });
    }
    Ok(document)
}

pub(crate) fn identity_from_document(
    did: &AccountDid,
    body: &[u8],
) -> Result<Identity, ResolveError> {
    let document = account_document(did, body)?;
    let signing_key = atproto_signing_key(&document)?;
    let pds = document
        .pds_endpoint()
        .map(|endpoint| {
            Url::parse(endpoint.as_str())
                .map_err(|_| ResolveError::BadPds {
                    value: endpoint.as_str().to_string(),
                })
                .and_then(PdsEndpoint::new)
        })
        .transpose()?;
    let indexer = document
        .service
        .iter()
        .flatten()
        .find(|service| {
            let id: &str = service.id.as_ref();
            id.ends_with(INDEXER_SERVICE_ID)
        })
        .and_then(|service| service.service_endpoint.as_ref())
        .and_then(|endpoint| serde_json::to_value(endpoint).ok())
        .and_then(|endpoint| endpoint.as_str().and_then(|raw| Url::parse(raw).ok()))
        .filter(http_base);
    let handles = document
        .handles()
        .iter()
        .filter_map(|found| Handle::new_owned(found.as_str()).ok())
        .collect();
    Ok(Identity {
        did: did.clone(),
        handles,
        signing_key,
        pds,
        indexer,
    })
}

/// The `#tangled_spindle` service endpoint of a spindle's DID document.
pub(crate) fn spindle_endpoint(did: &ServiceDid, body: &[u8]) -> Result<Url, ResolveError> {
    let document: DidDocument =
        serde_json::from_slice(body).map_err(|error| ResolveError::Malformed(error.to_string()))?;
    if document.id.as_str() != did.as_str() {
        return Err(ResolveError::IdMismatch {
            requested: did.as_str().to_string(),
            document: document.id.as_str().to_string(),
        });
    }
    let endpoint = document
        .service
        .iter()
        .flatten()
        .find(|service| {
            service.id.as_str().ends_with(SPINDLE_SERVICE_ID)
                && service.r#type.as_str() == SPINDLE_SERVICE_TYPE
        })
        .and_then(|service| service.service_endpoint.as_ref()?.as_str())
        .ok_or(ResolveError::MissingSpindle)?;
    Url::parse(endpoint).map_err(|_| ResolveError::BadSpindle {
        value: endpoint.to_string(),
    })
}

pub(crate) fn knot_endpoint(did: &RepoDid, body: &[u8]) -> Result<Url, ResolveError> {
    let document: DidDocument =
        serde_json::from_slice(body).map_err(|error| ResolveError::Malformed(error.to_string()))?;
    if document.id.as_str() != did.as_str() {
        return Err(ResolveError::IdMismatch {
            requested: did.as_str().to_string(),
            document: document.id.as_str().to_string(),
        });
    }
    let absolute = format!("{}{KNOT_SERVICE_ID}", did.as_str());
    let endpoint = document
        .service
        .iter()
        .flatten()
        .find(|service| {
            let id = service.id.as_str();
            (id == KNOT_SERVICE_ID || id == absolute)
                && service.r#type.as_str() == KNOT_SERVICE_TYPE
        })
        .and_then(|service| service.service_endpoint.as_ref()?.as_str())
        .ok_or(ResolveError::MissingKnot)?;
    Url::parse(endpoint).map_err(|_| ResolveError::BadKnot {
        value: endpoint.to_string(),
    })
}

pub(crate) fn document_publishes_account_shape(
    did: &RepoDid,
    body: &[u8],
    expected: &PublicKeyBytes,
    expected_pds: &knot_types::KnotServiceUrl,
) -> Result<(), ResolveError> {
    let document: DidDocument =
        serde_json::from_slice(body).map_err(|error| ResolveError::Malformed(error.to_string()))?;
    if document.id.as_str() != did.as_str() {
        return Err(ResolveError::IdMismatch {
            requested: did.as_str().to_string(),
            document: document.id.as_str().to_string(),
        });
    }
    let methods = document
        .verification_method
        .as_ref()
        .ok_or(ResolveError::MissingSigningKey)?;
    let published = methods.iter().any(|method| {
        method.id.as_str().ends_with("#atproto")
            && method_key(method).is_ok_and(|key| {
                matches!(key.codec, KeyCodec::Secp256k1)
                    && key.bytes.as_ref() == expected.as_bytes()
            })
    });
    if !published {
        return Err(ResolveError::ExpectedKeyAbsent { did: did.clone() });
    }
    let sent = document
        .pds_endpoint()
        .ok_or(ResolveError::MissingPds)?
        .as_str();
    if knot_types::KnotServiceUrl::new(sent).is_ok_and(|endpoint| endpoint == *expected_pds) {
        Ok(())
    } else {
        Err(ResolveError::BadPds {
            value: sent.to_string(),
        })
    }
}

fn supported_kind(kind: &str) -> bool {
    matches!(kind, "Multikey" | LEGACY_K256_KIND | LEGACY_P256_KIND)
}

fn method_key(
    method: &knot_types::did_doc::VerificationMethod<knot_types::DefaultStr>,
) -> Result<CryptoKey<'static>, String> {
    let multibase = method
        .public_key_multibase
        .as_ref()
        .ok_or_else(|| "verification method lacks publicKeyMultibase".to_string())?
        .as_ref();
    match method.r#type.as_ref() {
        "Multikey" => CryptoKey::decode_owned(multibase).map_err(|error| error.to_string()),
        LEGACY_K256_KIND => legacy_key(KeyCodec::Secp256k1, multibase),
        LEGACY_P256_KIND => legacy_key(KeyCodec::P256, multibase),
        other => Err(format!("unsupported verification method type {other:?}")),
    }
}

fn legacy_key(codec: KeyCodec, multibase: &str) -> Result<CryptoKey<'static>, String> {
    let encoded = multibase
        .strip_prefix('z')
        .ok_or_else(|| format!("legacy key {multibase:?} isn't base58btc multibase"))?;
    let bytes = bs58::decode(encoded)
        .into_vec()
        .map_err(|error| error.to_string())?;
    Ok(CryptoKey {
        codec,
        bytes: Cow::Owned(bytes),
    })
}

fn atproto_signing_key(document: &DidDocument) -> Result<CryptoKey<'static>, ResolveError> {
    let method = document
        .verification_method
        .as_ref()
        .and_then(|methods| {
            methods.iter().find(|method| {
                let id: &str = method.id.as_ref();
                id.ends_with("#atproto")
                    && supported_kind(method.r#type.as_ref())
                    && method.public_key_multibase.is_some()
            })
        })
        .ok_or(ResolveError::MissingSigningKey)?;
    method_key(method).map_err(ResolveError::BadSigningKey)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use bytes::Bytes;

    struct UrlCase {
        did: &'static str,
        expect: fn(&Result<Url, ResolveError>) -> bool,
    }

    const URL_CASES: &[UrlCase] = &[
        UrlCase {
            did: "did:plc:squid",
            expect: |r| matches!(r, Ok(u) if u.as_str() == "https://plc.directory/did:plc:squid"),
        },
        UrlCase {
            did: "did:web:nel.pet",
            expect: |r| matches!(r, Ok(u) if u.as_str() == "https://nel.pet/.well-known/did.json"),
        },
        UrlCase {
            did: "did:web:nel.pet:repos:squid",
            expect: |r| matches!(r, Ok(u) if u.as_str() == "https://nel.pet/repos/squid/did.json"),
        },
        UrlCase {
            did: "did:web:nel.pet%3A8443",
            expect: |r| matches!(r, Ok(u) if u.as_str() == "https://nel.pet:8443/.well-known/did.json"),
        },
        UrlCase {
            did: "did:key:zabc",
            expect: |r| matches!(r, Err(ResolveError::UnsupportedMethod { .. })),
        },
    ];

    #[test]
    fn document_url_maps_each_did_method_to_its_document_location() {
        URL_CASES.iter().for_each(|case| {
            let result = document_url(&did(case.did), &plc());
            assert!((case.expect)(&result), "case {:?} got {result:?}", case.did);
        });
    }

    fn body(value: serde_json::Value) -> Bytes {
        Bytes::from(serde_json::to_vec(&value).unwrap())
    }

    fn sample_key() -> String {
        knot_types::crypto::multikey(0xe7, &sec1(&signer(5)))
    }

    fn legacy_document(kind: &str, multibase: &str) -> Bytes {
        body(serde_json::json!({
            "id": SQUID,
            "alsoKnownAs": ["at://nel.pet"],
            "verificationMethod": [{
                "id": format!("{SQUID}#atproto"),
                "type": kind,
                "controller": SQUID,
                "publicKeyMultibase": multibase
            }],
            "service": [{
                "id": "#atproto_pds",
                "type": "AtprotoPersonalDataServer",
                "serviceEndpoint": "https://pds.oyster.cafe"
            }]
        }))
    }

    #[test]
    fn a_complete_document_yields_a_full_identity() {
        let body = did_doc(DocSpec {
            id: SQUID,
            signing: &signer(5),
            handle: "nel.pet",
            pds: "https://pds.oyster.cafe",
            method: MethodKind::Multikey,
        });
        let identity = identity_from_document(&did(SQUID), &body).unwrap();
        assert_eq!(
            identity.pds().unwrap().url().as_str(),
            "https://pds.oyster.cafe/"
        );
        assert_eq!(identity.primary_handle().unwrap().as_str(), "nel.pet");
    }

    #[test]
    fn the_atproto_verification_method_wins_over_a_decoy_first_key() {
        let decoy = sec1(&signer(3));
        let real = sec1(&signer(5));
        let document = body(serde_json::json!({
            "id": SQUID,
            "alsoKnownAs": ["at://nel.pet"],
            "verificationMethod": [
                {
                    "id": format!("{SQUID}#extra"),
                    "type": "Multikey",
                    "controller": SQUID,
                    "publicKeyMultibase": knot_types::crypto::multikey(0xe7, &decoy)
                },
                {
                    "id": format!("{SQUID}#atproto"),
                    "type": "Multikey",
                    "controller": SQUID,
                    "publicKeyMultibase": knot_types::crypto::multikey(0xe7, &real)
                }
            ],
            "service": [{
                "id": "#atproto_pds",
                "type": "AtprotoPersonalDataServer",
                "serviceEndpoint": "https://pds.oyster.cafe"
            }]
        }));
        let identity = identity_from_document(&did(SQUID), &document).unwrap();
        assert_eq!(identity.signing_key.bytes.as_ref(), real.as_slice());
        assert_ne!(identity.signing_key.bytes.as_ref(), decoy.as_slice());
    }

    #[test]
    fn a_legacy_secp256k1_verification_method_resolves() {
        let body = did_doc(DocSpec {
            id: SQUID,
            signing: &signer(5),
            handle: "nel.pet",
            pds: "https://pds.oyster.cafe",
            method: MethodKind::LegacyK256,
        });
        let identity = identity_from_document(&did(SQUID), &body).unwrap();
        assert_eq!(
            identity.signing_key.bytes.as_ref(),
            sec1(&signer(5)).as_slice()
        );
        assert!(matches!(identity.signing_key.codec, KeyCodec::Secp256k1));
    }

    #[test]
    fn an_account_shape_rejects_the_same_bytes_under_a_foreign_codec() {
        let published = did_doc(DocSpec {
            id: SQUID,
            signing: &signer(5),
            handle: "nel.pet",
            pds: "https://pds.oyster.cafe",
            method: MethodKind::LegacyP256,
        });
        let error = crate::resolve::document_publishes_account_shape(
            &RepoDid::new(SQUID).unwrap(),
            &published,
            &PublicKeyBytes::from_bytes(sec1(&signer(5))),
            &knot_types::KnotServiceUrl::new("https://pds.oyster.cafe").unwrap(),
        )
        .unwrap_err();
        assert!(
            matches!(error, ResolveError::ExpectedKeyAbsent { .. }),
            "the same bytes under a P-256 codec mustn't satisfy the account shape, got {error:?}"
        );
    }

    struct DocCase {
        name: &'static str,
        requested: &'static str,
        body: fn() -> Bytes,
        expect: fn(&Result<Identity, ResolveError>) -> bool,
    }

    const DOC_CASES: &[DocCase] = &[
        DocCase {
            name: "document declares no signing key",
            requested: SQUID,
            body: || {
                body(serde_json::json!({
                    "id": SQUID,
                    "service": [{
                        "id": "#atproto_pds",
                        "type": "AtprotoPersonalDataServer",
                        "serviceEndpoint": "https://pds.oyster.cafe"
                    }]
                }))
            },
            expect: |r| matches!(r, Err(ResolveError::MissingSigningKey)),
        },
        DocCase {
            name: "body isn't valid json",
            requested: SQUID,
            body: || Bytes::from_static(b"not json"),
            expect: |r| matches!(r, Err(ResolveError::Malformed(_))),
        },
        DocCase {
            name: "legacy key without a multibase prefix",
            requested: SQUID,
            body: || {
                legacy_document(
                    "EcdsaSecp256k1VerificationKey2019",
                    &bs58::encode(sec1(&signer(5))).into_string(),
                )
            },
            expect: |r| matches!(r, Err(ResolveError::BadSigningKey(_))),
        },
        DocCase {
            name: "unsupported verification method type",
            requested: SQUID,
            body: || {
                legacy_document(
                    "JsonWebKey2020",
                    &format!("z{}", bs58::encode(sec1(&signer(5))).into_string()),
                )
            },
            expect: |r| matches!(r, Err(ResolveError::MissingSigningKey)),
        },
        DocCase {
            name: "document has only a non-atproto method",
            requested: SQUID,
            body: || {
                body(serde_json::json!({
                    "id": SQUID,
                    "verificationMethod": [{
                        "id": format!("{SQUID}#extra"),
                        "type": "Multikey",
                        "controller": SQUID,
                        "publicKeyMultibase": knot_types::crypto::multikey(0xe7, &sec1(&signer(3)))
                    }],
                    "service": [{
                        "id": "#atproto_pds",
                        "type": "AtprotoPersonalDataServer",
                        "serviceEndpoint": "https://pds.oyster.cafe"
                    }]
                }))
            },
            expect: |r| matches!(r, Err(ResolveError::MissingSigningKey)),
        },
        DocCase {
            name: "knot repo did:plc isn't resolvable as an account",
            requested: "did:plc:anemone",
            body: || {
                did_doc(DocSpec {
                    id: "did:plc:anemone",
                    signing: &signer(5),
                    handle: "nel.pet",
                    pds: "https://knot.oyster.cafe/repo/anemone",
                    method: MethodKind::None,
                })
            },
            expect: |r| matches!(r, Err(ResolveError::MissingSigningKey)),
        },
    ];

    #[test]
    fn identity_from_document_rejects_every_underspecified_document() {
        DOC_CASES.iter().for_each(|case| {
            let result = identity_from_document(&did(case.requested), &(case.body)());
            assert!(
                (case.expect)(&result),
                "case {:?} got {result:?}",
                case.name
            );
        });
    }

    #[test]
    fn a_document_with_a_key_and_no_pds_still_resolves() {
        let document = body(serde_json::json!({
            "id": SQUID,
            "verificationMethod": [{
                "id": format!("{SQUID}#atproto"),
                "type": "Multikey",
                "controller": SQUID,
                "publicKeyMultibase": sample_key()
            }]
        }));
        let identity = identity_from_document(&did(SQUID), &document).unwrap();
        assert!(matches!(identity.pds(), Err(ResolveError::MissingPds)));
    }

    #[test]
    fn only_a_missing_document_reads_as_an_account_that_no_longer_exists() {
        assert!(
            ResolveError::Gone {
                did: did("did:plc:squid"),
                status: HttpStatus::new(404)
            }
            .is_gone()
        );
        assert!(
            ResolveError::Unresolvable {
                value: "did:web:nel.pet/../..".to_string()
            }
            .is_gone(),
            "a DID that doesn't form a document location can never have published a key"
        );
        assert!(
            !ResolveError::Malformed("{".to_string()).is_gone(),
            "a knot that read a broken document as proof the account stopped publishing keys \
             would delete the keys of everyone behind one bad PDS migration"
        );
        assert!(
            !ResolveError::RecentlyFailed {
                did: did("did:plc:squid")
            }
            .is_gone(),
            "the negative cache stores broken documents as well as missing documents, so \
             reading it back mustn't stand in for either"
        );
        assert!(
            !ResolveError::Status {
                status: HttpStatus::new(404)
            }
            .is_gone(),
            "the handle and pubkey fetches answer 404 too, so the knot can't read a bare 404 \
             as an account that stopped existing"
        );
    }

    #[test]
    fn a_spindle_answers_at_its_tangled_spindle_service() {
        let did = ServiceDid::new("did:web:crow.tngl.boltless.dev").unwrap();
        let crow = br##"{"@context":["https://www.w3.org/ns/did/v1"],"id":"did:web:crow.tngl.boltless.dev","service":[{"id":"#tangled_spindle","serviceEndpoint":"https://crow.tngl.boltless.dev","type":"TangledSpindle"}]}"##;
        assert_eq!(
            spindle_endpoint(&did, crow).unwrap().as_str(),
            "https://crow.tngl.boltless.dev/"
        );
        let knot = br##"{"id":"did:web:crow.tngl.boltless.dev","service":[{"id":"#tangled_knot","serviceEndpoint":"https://crow.tngl.boltless.dev","type":"TangledKnot"}]}"##;
        assert!(matches!(
            spindle_endpoint(&did, knot),
            Err(ResolveError::MissingSpindle)
        ));
    }

    #[test]
    fn a_service_document_names_its_indexer_endpoint() {
        const BOBBIN: &str = "did:web:bobbin.example";
        let listed = |services: serde_json::Value| {
            let document = body(serde_json::json!({
                "id": BOBBIN,
                "verificationMethod": [{
                    "id": format!("{BOBBIN}#atproto"),
                    "type": "Multikey",
                    "controller": BOBBIN,
                    "publicKeyMultibase": sample_key()
                }],
                "service": services
            }));
            identity_from_document(&did(BOBBIN), &document)
                .unwrap()
                .indexer
        };
        let service = |id: &str, endpoint: &str| serde_json::json!({ "id": id, "type": "TangledIndexer", "serviceEndpoint": endpoint });

        let found = listed(serde_json::json!([service(
            "#tangled_indexer",
            "https://bobbin.example"
        )]));
        assert_eq!(found.unwrap().as_str(), "https://bobbin.example/");
        let qualified = listed(serde_json::json!([service(
            "did:web:bobbin.example#tangled_indexer",
            "https://b.example"
        )]));
        assert!(qualified.is_some());
        let absent = listed(serde_json::json!([service(
            "#atproto_pds",
            "https://pds.example"
        )]));
        assert!(absent.is_none());
        let insecure = listed(serde_json::json!([service(
            "#tangled_indexer",
            "ftp://bobbin.example"
        )]));
        assert!(
            insecure.is_none(),
            "an indexer endpoint that isn't http(s) counts as none"
        );
    }
}
