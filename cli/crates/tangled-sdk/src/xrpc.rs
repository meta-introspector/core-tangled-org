//! The `com.atproto` XRPC requests that the SDK uses.
//!
//! The SDK sends these requests for you. Use them yourself with
//! [`Tangled::pds_xrpc`](crate::Tangled::pds_xrpc) or
//! [`Tangled::xrpc_at`](crate::Tangled::xrpc_at) if you need a call that the SDK
//! does not have.
//!
//! The documentation of each method is at
//! [atproto.com](https://atproto.com/specs/xrpc). This module does not repeat it.

macro_rules! xrpc {
    ($request:ident, $response:ident, $nsid:literal, $method:expr, $output:ty) => {
        #[doc = concat!("The response type of [`", stringify!($request), "`].")]
        pub struct $response;

        impl jacquard_common::xrpc::XrpcResp for $response {
            const NSID: &'static str = $nsid;
            const ENCODING: &'static str = "application/json";
            type Output<S: jacquard_common::BosStr> = $output;
            type Err = jacquard_common::xrpc::GenericError;
        }

        impl jacquard_common::xrpc::XrpcRequest for $request {
            const NSID: &'static str = $nsid;
            const METHOD: jacquard_common::xrpc::XrpcMethod = $method;
            type Response = $response;
        }
    };
    ($request:ident, $response:ident, $nsid:literal, $method:expr, $output:ty, empty) => {
        #[doc = concat!("The response type of [`", stringify!($request), "`].")]
        pub struct $response;

        impl jacquard_common::xrpc::XrpcResp for $response {
            const NSID: &'static str = $nsid;
            const ENCODING: &'static str = "application/json";
            type Output<S: jacquard_common::BosStr> = $output;
            type Err = jacquard_common::xrpc::GenericError;
        }

        impl jacquard_common::xrpc::XrpcRequest for $request {
            const NSID: &'static str = $nsid;
            const METHOD: jacquard_common::xrpc::XrpcMethod = $method;
            type Response = $response;

            fn encode_body(
                &self,
                _: &mut Vec<u8>,
            ) -> Result<(), jacquard_common::xrpc::EncodeError> {
                Ok(())
            }
        }
    };
}

const QUERY: jacquard_common::xrpc::XrpcMethod = jacquard_common::xrpc::XrpcMethod::Query;
const PROCEDURE: jacquard_common::xrpc::XrpcMethod =
    jacquard_common::xrpc::XrpcMethod::Procedure("application/json");

/// The NSID of `com.atproto.repo.createRecord`.
pub const CREATE_RECORD: &str = "com.atproto.repo.createRecord";
/// The NSID of `com.atproto.repo.putRecord`.
pub const PUT_RECORD: &str = "com.atproto.repo.putRecord";
/// The NSID of `com.atproto.repo.deleteRecord`.
pub const DELETE_RECORD: &str = "com.atproto.repo.deleteRecord";

/// `com.atproto.server.createSession`: log in with a password.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSession {
    /// The handle, the DID or the email address of the account.
    pub identifier: String,
    /// The password.
    pub password: String,
    /// The code for the second factor, if the PDS asks for one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_factor_token: Option<String>,
}

/// The output of [`CreateSession`] and [`RefreshSession`].
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTokens {
    /// The DID of the account.
    pub did: jacquard_common::types::string::Did,
    /// The handle of the account.
    pub handle: String,
    /// The access token.
    pub access_jwt: String,
    /// The refresh token.
    pub refresh_jwt: String,
}

xrpc!(
    CreateSession,
    CreateSessionResponse,
    "com.atproto.server.createSession",
    PROCEDURE,
    SessionTokens
);

/// `com.atproto.server.refreshSession`: get new tokens with the refresh token.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RefreshSession;

xrpc!(
    RefreshSession,
    RefreshSessionResponse,
    "com.atproto.server.refreshSession",
    PROCEDURE,
    SessionTokens,
    empty
);

/// `com.atproto.server.deleteSession`: end the session.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DeleteSession;

xrpc!(
    DeleteSession,
    DeleteSessionResponse,
    "com.atproto.server.deleteSession",
    PROCEDURE,
    serde_json::Value,
    empty
);

/// `com.atproto.server.getSession`: get the account of the session.
#[derive(Debug, Clone, serde::Serialize)]
pub struct GetSession;

/// The output of [`GetSession`].
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    /// The DID of the account.
    pub did: jacquard_common::types::string::Did,
    /// The handle of the account.
    pub handle: String,
    /// `false` if the account is not active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
}

xrpc!(
    GetSession,
    GetSessionResponse,
    "com.atproto.server.getSession",
    QUERY,
    SessionInfo
);

/// `com.atproto.server.getServiceAuth`: get a service auth token.
#[derive(Debug, Clone, serde::Serialize)]
pub struct GetServiceAuth {
    /// The DID of the service that gets the token.
    pub aud: String,
    /// The NSID of the method that the token is for.
    pub lxm: String,
    /// The time when the token expires, in seconds since the Unix epoch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exp: Option<i64>,
}

/// The output of [`GetServiceAuth`].
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ServiceToken {
    /// The token.
    pub token: String,
}

xrpc!(
    GetServiceAuth,
    GetServiceAuthResponse,
    "com.atproto.server.getServiceAuth",
    QUERY,
    ServiceToken
);

/// `com.atproto.repo.createRecord`: make a record.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CreateRecord {
    /// The DID of the repository.
    pub repo: jacquard_common::types::string::Did,
    /// The NSID of the collection.
    pub collection: jacquard_common::types::string::Nsid,
    /// The record key. The server picks one if this is not set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rkey: Option<
        jacquard_common::types::recordkey::RecordKey<jacquard_common::types::recordkey::Rkey>,
    >,
    /// The record.
    pub record: serde_json::Value,
}

/// The output of a record write.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct RecordWritten {
    /// The AT URI of the record.
    pub uri: jacquard_common::types::string::AtUri,
    /// The CID of the record.
    pub cid: jacquard_common::types::cid::Cid,
    /// The Git object ID of the change that made the record. Only a knot sends this.
    #[serde(
        rename = "x-tngl-change",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub change: Option<String>,
}

xrpc!(
    CreateRecord,
    CreateRecordResponse,
    "com.atproto.repo.createRecord",
    PROCEDURE,
    RecordWritten
);

/// `com.atproto.repo.putRecord`: write a record with a known record key.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PutRecord {
    /// The DID of the repository.
    pub repo: jacquard_common::types::string::Did,
    /// The NSID of the collection.
    pub collection: jacquard_common::types::string::Nsid,
    /// The record key.
    pub rkey: jacquard_common::types::recordkey::RecordKey<jacquard_common::types::recordkey::Rkey>,
    /// The new record.
    pub record: serde_json::Value,
    /// If this is set, the write fails when the CID of the current record is different.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swap_record: Option<String>,
}

xrpc!(
    PutRecord,
    PutRecordResponse,
    "com.atproto.repo.putRecord",
    PROCEDURE,
    RecordWritten
);

/// `com.atproto.repo.deleteRecord`: remove a record.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRecord {
    /// The DID of the repository.
    pub repo: jacquard_common::types::string::Did,
    /// The NSID of the collection.
    pub collection: jacquard_common::types::string::Nsid,
    /// The record key.
    pub rkey: jacquard_common::types::recordkey::RecordKey<jacquard_common::types::recordkey::Rkey>,
    /// If this is set, the delete fails when the CID of the current record is different.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swap_record: Option<String>,
}

xrpc!(
    DeleteRecord,
    DeleteRecordResponse,
    "com.atproto.repo.deleteRecord",
    PROCEDURE,
    serde_json::Value
);

/// `sh.tangled.git.mergeCommit`: merge a commit into a branch.
///
/// The SDK reads any JSON response as success, because the lexicon has no
/// output.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(transparent)]
pub struct MergeCommit(pub lexicons::sh_tangled::git::merge_commit::MergeCommit);

xrpc!(
    MergeCommit,
    MergeCommitResponse,
    "sh.tangled.git.mergeCommit",
    PROCEDURE,
    serde_json::Value
);

/// `com.atproto.repo.getRecord`: read a record.
#[derive(Debug, Clone, serde::Serialize)]
pub struct GetRecord {
    /// The DID of the repository.
    pub repo: jacquard_common::types::string::Did,
    /// The NSID of the collection.
    pub collection: jacquard_common::types::string::Nsid,
    /// The record key.
    pub rkey: jacquard_common::types::recordkey::RecordKey<jacquard_common::types::recordkey::Rkey>,
}

/// The output of [`GetRecord`].
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RecordView {
    /// The AT URI of the record.
    pub uri: jacquard_common::types::string::AtUri,
    /// The CID of the record.
    #[serde(default)]
    pub cid: Option<jacquard_common::types::cid::Cid>,
    /// The record.
    pub value: serde_json::Value,
}

xrpc!(
    GetRecord,
    GetRecordResponse,
    "com.atproto.repo.getRecord",
    QUERY,
    RecordView
);
