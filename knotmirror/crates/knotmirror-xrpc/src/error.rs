use axum::{
    Json,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use reqwest::StatusCode;
use serde_json::json;
use tracing::error;

#[derive(Clone, Copy)]
pub(crate) struct ErrorKind(pub(crate) &'static str);

#[derive(Clone, Debug)]
pub(crate) enum XrpcError {
    Busy(&'static str),
    InvalidRequest(String),
    NotFound(String),
    RepoNotFound { detail: String },
    RefNotFound { rev: String, detail: String },
    RevisionNotFound { rev: String },
    NotIndexed { commit: String },
    EntryNotFound { path: String },
    PathNotFound { path: String },
    NotATree { path: String },
    NoMergeBase { base: String, head: String },
    CompareError(String),
    FileNotFound { path: String },
    BlameTooLarge,
    BlobTooLarge { limit: u64 },
    ArchiveTooLarge { limit: u64 },
    PatchTooLarge { limit: usize },
    PatchBytesTooLarge { limit: u64 },
    DiffTooLarge { limit: usize },
    ComparisonTooLarge,
    BlameTimeout,
    DiffTimeout,
    ListCommitsTimeout,
    MergeBaseTimeout,
    PatchTimeout,
    MergeConflict(Vec<String>),
    PushRejected(String),
    Unauthorized(String),
    Upstream(String),
    Unavailable(String),
    Internal(String),
}

pub(crate) fn internal(error: impl ToString) -> XrpcError {
    XrpcError::Internal(error.to_string())
}

impl IntoResponse for XrpcError {
    fn into_response(self) -> Response {
        let (status, error, message) = match self {
            Self::Busy(reason) => {
                metrics::counter!("gitmirror_xrpc_rejected_total", "reason" => reason).increment(1);
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    "RateLimitExceeded",
                    "mirror is busy, try again in a moment".to_owned(),
                )
            }
            Self::InvalidRequest(m) => (StatusCode::BAD_REQUEST, "InvalidRequest", m),
            Self::NotFound(m) => (StatusCode::NOT_FOUND, "NotFound", m),
            Self::RepoNotFound { detail } => {
                error!(error = %detail, "repo not found");
                (
                    StatusCode::NOT_FOUND,
                    "RepoNotFound",
                    "repository not found".to_owned(),
                )
            }
            Self::RefNotFound { rev, detail } => {
                error!(error = %detail, rev = %rev, "revision not found");
                (
                    StatusCode::NOT_FOUND,
                    "RefNotFound",
                    format!("revision not found: {rev}"),
                )
            }
            Self::RevisionNotFound { rev } => (
                StatusCode::NOT_FOUND,
                "RevisionNotFound",
                format!("commit not found: {rev}"),
            ),
            Self::NotIndexed { commit } => (
                StatusCode::NOT_FOUND,
                "NotIndexed",
                format!("languages not indexed for {commit}"),
            ),
            Self::EntryNotFound { path } => (
                StatusCode::NOT_FOUND,
                "EntryNotFound",
                format!("entry not found: {path}"),
            ),
            Self::PathNotFound { path } => (
                StatusCode::NOT_FOUND,
                "PathNotFound",
                format!("path not found: {path}"),
            ),
            Self::NotATree { path } => (
                StatusCode::NOT_FOUND,
                "NotATree",
                format!("not a directory: {path}"),
            ),
            Self::NoMergeBase { base, head } => (
                StatusCode::NOT_FOUND,
                "NoMergeBase",
                format!("no common ancestor between {base} and {head}"),
            ),
            Self::CompareError(m) => {
                error!(error = %m, "compare failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "CompareError",
                    "failed to compare revisions".to_owned(),
                )
            }
            Self::FileNotFound { path } => (
                StatusCode::NOT_FOUND,
                "FileNotFound",
                format!("file not found: {path}"),
            ),
            Self::BlobTooLarge { limit } => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "BlobTooLarge",
                format!("file is too large to serve, limit is {limit} bytes"),
            ),
            Self::ArchiveTooLarge { limit } => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "ArchiveTooLarge",
                format!("archive is too large to serve, limit is {limit} bytes"),
            ),
            Self::PatchTooLarge { limit } => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "PatchTooLarge",
                format!("patch is too large to serve, limit is {limit} commits"),
            ),
            Self::PatchBytesTooLarge { limit } => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "PatchTooLarge",
                format!("patch is larger than {limit} bytes"),
            ),
            Self::ComparisonTooLarge => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "DiffTooLarge",
                "diff is too large to compare".into(),
            ),
            Self::DiffTooLarge { limit } => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "DiffTooLarge",
                format!("diff has more than {limit} files, too many to show"),
            ),
            Self::BlameTooLarge => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "BlameTooLarge",
                "blame exceeds resource limits".to_owned(),
            ),
            Self::BlameTimeout => (
                StatusCode::GATEWAY_TIMEOUT,
                "BlameTimeout",
                "blame computation timed out".to_owned(),
            ),
            Self::DiffTimeout => (
                StatusCode::GATEWAY_TIMEOUT,
                "DiffTimeout",
                "diff took too long to compute".to_owned(),
            ),
            Self::ListCommitsTimeout => (
                StatusCode::GATEWAY_TIMEOUT,
                "ListCommitsTimeout",
                "listing commits took too long".to_owned(),
            ),
            Self::MergeBaseTimeout => (
                StatusCode::GATEWAY_TIMEOUT,
                "MergeBaseTimeout",
                "finding the merge base took too long".to_owned(),
            ),
            Self::PatchTimeout => (
                StatusCode::GATEWAY_TIMEOUT,
                "PatchTimeout",
                "creating the patch took too long".to_owned(),
            ),
            Self::MergeConflict(paths) => (
                StatusCode::CONFLICT,
                "MergeConflict",
                format!("merge produced conflicts in {}", paths.join(", ")),
            ),
            Self::PushRejected(detail) => {
                error!(error = %detail, "push rejected");
                (
                    StatusCode::CONFLICT,
                    "PushRejected",
                    "knot rejected the push".to_owned(),
                )
            }
            Self::Unauthorized(detail) => {
                error!(error = %detail, "authentication failed");
                (StatusCode::UNAUTHORIZED, "AuthenticationRequired", detail)
            }
            Self::Upstream(detail) => {
                error!(error = %detail, "upstream failed");
                (StatusCode::BAD_GATEWAY, "UpstreamFailure", detail)
            }
            Self::Unavailable(detail) => (StatusCode::SERVICE_UNAVAILABLE, "Unavailable", detail),
            Self::Internal(m) => {
                error!(error = %m, "xrpc request failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "InternalServerError",
                    "internal error".to_owned(),
                )
            }
        };
        let mut response =
            (status, Json(json!({ "error": error, "message": message }))).into_response();
        if status == StatusCode::TOO_MANY_REQUESTS {
            let headers = response.headers_mut();
            headers.insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        }
        response.extensions_mut().insert(ErrorKind(error));
        response
    }
}

impl From<gix::open::Error> for XrpcError {
    fn from(error: gix::open::Error) -> Self {
        Self::RepoNotFound {
            detail: error.to_string(),
        }
    }
}

impl From<knotmirror_git::layout::Error> for XrpcError {
    fn from(e: knotmirror_git::layout::Error) -> Self {
        match e {
            knotmirror_git::layout::Error::RepoNotFound => Self::RepoNotFound {
                detail: e.to_string(),
            },
            _ => Self::Internal(e.to_string()),
        }
    }
}
