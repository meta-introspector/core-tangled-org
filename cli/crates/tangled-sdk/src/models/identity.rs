//! The identity model.

/// The NSID of the resolve method.
pub const RESOLVE_IDENTITY: &str = "blue.microcosm.identity.resolveMiniDoc";

/// The request that resolves a handle or a DID.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ResolveIdentity {
    /// The handle or the DID.
    pub identifier: String,
}

/// The identity data of an account.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    /// The DID.
    pub did: jacquard_common::types::string::Did,
    /// The handle.
    pub handle: String,
    /// The URL of the PDS.
    pub pds: String,
    /// The atproto signing key, if the account has one.
    #[serde(default)]
    pub signing_key: Option<String>,
}

/// The response type of [`ResolveIdentity`].
pub struct ResolveIdentityResponse;

impl jacquard_common::xrpc::XrpcResp for ResolveIdentityResponse {
    const NSID: &'static str = RESOLVE_IDENTITY;
    const ENCODING: &'static str = "application/json";
    type Output<S: jacquard_common::BosStr> = Identity;
    type Err = jacquard_common::xrpc::GenericError;
}

impl jacquard_common::xrpc::XrpcRequest for ResolveIdentity {
    const NSID: &'static str = RESOLVE_IDENTITY;
    const METHOD: jacquard_common::xrpc::XrpcMethod = jacquard_common::xrpc::XrpcMethod::Query;
    type Response = ResolveIdentityResponse;
}
