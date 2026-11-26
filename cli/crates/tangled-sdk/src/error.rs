//! The error type of the SDK.

use std::borrow::Cow;
use std::time::Duration;

/// A [`Result`](std::result::Result) that uses [`Error`] as the default error type.
pub type Result<T, E = Error> = std::result::Result<T, E>;

fn suffix(message: &Option<String>) -> String {
    message
        .as_deref()
        .map(|message| format!(": {message}"))
        .unwrap_or_default()
}

/// An error from a call to the SDK.
///
/// Most variants keep the NSID of the XRPC method that failed. Use the methods on
/// this type to find the cause, and do not compare the error text.
///
/// # Example
///
/// ```no_run
/// # async fn run() {
/// match tangled::instance().resolve_repo("alice.example.com", "missing").await {
///     Ok(did) => println!("found {did}"),
///     Err(error) if error.is_not_found() => println!("no such repository"),
///     Err(error) => eprintln!("{error}"),
/// }
/// # }
/// ```
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The server sent an XRPC error.
    #[error("{nsid} failed with {status}: {error}{}", suffix(.message))]
    Xrpc {
        /// The NSID of the method.
        nsid: Cow<'static, str>,
        /// The HTTP status.
        status: http::StatusCode,
        /// The XRPC error name, for example `RecordNotFound`.
        error: String,
        /// The message from the server, if it sent one.
        message: Option<String>,
        /// The time that the server tells you to wait before you try again.
        retry_after: Option<Duration>,
    },
    /// The request did not get a response.
    #[error("{nsid} could not reach the server: {source}")]
    Transport {
        /// The NSID of the method.
        nsid: Cow<'static, str>,
        /// `false` if the request did not leave this machine.
        sent: bool,
        /// The transport error.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The SDK cannot read the response.
    #[error("{nsid} sent a response that could not be read: {message}")]
    Decode {
        /// The NSID of the method.
        nsid: Cow<'static, str>,
        /// What the SDK cannot read.
        message: String,
    },
    /// The SDK cannot make the request, or the request is not valid.
    #[error("{nsid} could not be sent: {message}")]
    Request {
        /// The NSID of the method.
        nsid: Cow<'static, str>,
        /// What is wrong with the request.
        message: String,
    },
    /// The call needs authentication, or the account cannot do this.
    #[error("{nsid} needs authentication: {message}")]
    Auth {
        /// The NSID of the method.
        nsid: Cow<'static, str>,
        /// Why the call failed.
        message: String,
    },
    /// The call needs an account, but the client has none.
    ///
    /// Log in with [`Tangled::login`](crate::Tangled::login), or get a
    /// session from the store with [`Tangled::restore`](crate::Tangled::restore).
    #[error("this call needs an account; log in first")]
    Unauthenticated,
    /// An input value is not valid.
    #[error("`{input}` is not a valid {item}")]
    Invalid {
        /// The kind of value, for example `did`.
        item: &'static str,
        /// The value that is not valid.
        input: String,
    },
    /// The thing does not exist.
    #[error("{item} was not found")]
    NotFound {
        /// The thing that does not exist.
        item: String,
    },
    /// The repository has no knot.
    #[error("{repo} has no knot in its did document")]
    NoKnot {
        /// The DID of the repository.
        repo: String,
    },
    /// The repository names no spindle, so it has no CI.
    #[error("{repo} has no spindle in its manifest")]
    NoSpindle {
        /// The DID of the repository.
        repo: String,
    },
    /// A create failed after the knot possibly wrote the record.
    ///
    /// The SDK does not send the create again, because this can make a second record.
    /// Read the repository to find out if the record exists.
    #[error(
        "the knot may have written the record before it failed, so it was not retried: {cause}"
    )]
    MaybeWritten {
        /// The error from the create.
        cause: Box<Error>,
    },
    /// The knot wrote the record, but the attestation failed. The SDK then removed the
    /// record from the knot, or put back the old record.
    #[error("{uri} was written, but attesting it failed, so it was rolled back: {cause}")]
    RolledBack {
        /// The AT URI of the record.
        uri: String,
        /// The error from the attestation.
        cause: Box<Error>,
    },
    /// The knot wrote the record and the attestation failed. The SDK then tried to
    /// undo the write, but this also failed. The record is on the knot with no
    /// attestation.
    #[error(
        "{uri} was written, but attesting it failed ({cause}) and the rollback failed too ({undo}), so the unattested record is still on the knot"
    )]
    RollbackFailed {
        /// The AT URI of the record that is still on the knot.
        uri: String,
        /// The CID of the record that is still on the knot.
        cid: String,
        /// The error from the attestation.
        cause: Box<Error>,
        /// The error from the undo.
        undo: Box<Error>,
    },
    /// The ticket is not the kind that you asked for. For example, you asked for
    /// an issue, but the ticket is a pull request.
    #[error("{uri} is not {expected}")]
    WrongKind {
        /// The AT URI of the ticket.
        uri: String,
        /// The kind that you asked for, for example `an issue`.
        expected: &'static str,
    },
    /// The record changed after the SDK read it. The SDK did not make the edit.
    ///
    /// Read the record again and do the edit again.
    #[error("{uri} changed since it was read, so the edit was not made")]
    Stale {
        /// The AT URI of the record.
        uri: String,
    },
    /// The server merged the pull request, but the SDK could not mark the
    /// ticket as merged. The code is on the target branch and the ticket is
    /// still open.
    ///
    /// Mark it as merged by hand with
    /// [`PullHandler::mark_merged`](crate::pulls::PullHandler#method.mark_merged).
    #[error(
        "{uri} was merged into {branch}, but marking it as merged failed: {cause}. Mark it as merged by hand"
    )]
    MergedNotMarked {
        /// The AT URI of the ticket.
        uri: String,
        /// The branch that the pull request was merged into.
        branch: String,
        /// The error from the write of the ticket.
        cause: Box<Error>,
    },
    /// The edit would not change the record, so the SDK did not send it.
    /// For example, you closed a ticket that is already closed.
    #[error("{uri} already has these values, so the edit was not made")]
    Unchanged {
        /// The AT URI of the record.
        uri: String,
    },
}

impl Error {
    pub(crate) fn request(nsid: impl Into<Cow<'static, str>>, message: impl Into<String>) -> Self {
        Self::Request {
            nsid: nsid.into(),
            message: message.into(),
        }
    }

    pub(crate) fn decode(nsid: impl Into<Cow<'static, str>>, message: impl Into<String>) -> Self {
        Self::Decode {
            nsid: nsid.into(),
            message: message.into(),
        }
    }

    pub(crate) fn invalid(item: &'static str, input: impl Into<String>) -> Self {
        Self::Invalid {
            item,
            input: input.into(),
        }
    }

    pub(crate) fn from_client(
        nsid: impl Into<Cow<'static, str>>,
        error: jacquard_common::error::ClientError,
    ) -> Self {
        let nsid = nsid.into();
        let message = error.to_string();
        match error.kind() {
            jacquard_common::error::ClientErrorKind::Transport => Self::Transport {
                nsid,
                sent: true,
                source: message.into(),
            },
            jacquard_common::error::ClientErrorKind::Http { status } => Self::Xrpc {
                nsid,
                status: *status,
                error: status.canonical_reason().unwrap_or("HttpError").to_owned(),
                message: None,
                retry_after: None,
            },
            jacquard_common::error::ClientErrorKind::Auth(_) => Self::Auth { nsid, message },
            jacquard_common::error::ClientErrorKind::Decode(_) => Self::Decode { nsid, message },
            _ => Self::Request { nsid, message },
        }
    }

    pub(crate) fn from_xrpc<E>(
        nsid: impl Into<Cow<'static, str>>,
        status: http::StatusCode,
        error: jacquard_common::xrpc::XrpcError<E>,
    ) -> Self
    where
        E: std::error::Error + serde::Serialize,
    {
        let nsid = nsid.into();
        match error {
            jacquard_common::xrpc::XrpcError::Xrpc(typed) => {
                let body = serde_json::to_value(&typed).unwrap_or_default();
                let field = |key: &str| body.get(key).and_then(|v| v.as_str()).map(str::to_owned);
                Self::Xrpc {
                    nsid,
                    status,
                    error: field("error").unwrap_or_else(|| typed.to_string()),
                    message: field("message"),
                    retry_after: None,
                }
            }
            jacquard_common::xrpc::XrpcError::Generic(generic) => Self::Xrpc {
                nsid,
                status,
                error: generic.error.to_string(),
                message: generic.message.map(|m| m.to_string()),
                retry_after: None,
            },
            jacquard_common::xrpc::XrpcError::Auth(auth) => Self::Auth {
                nsid,
                message: auth.to_string(),
            },
            jacquard_common::xrpc::XrpcError::Decode(decode) => Self::Decode {
                nsid,
                message: decode.to_string(),
            },
            other => Self::Request {
                nsid,
                message: other.to_string(),
            },
        }
    }

    pub(crate) fn from_body(
        nsid: impl Into<Cow<'static, str>>,
        status: http::StatusCode,
        body: &[u8],
    ) -> Self {
        let nsid = nsid.into();
        let parsed: Option<serde_json::Value> = serde_json::from_slice(body).ok();
        let field = |key: &str| {
            parsed
                .as_ref()
                .and_then(|value| value.get(key))
                .and_then(|value| value.as_str())
                .map(str::to_owned)
        };
        let fallback = || {
            let text = String::from_utf8_lossy(body).trim().to_owned();
            (!text.is_empty() && text.len() <= 200).then_some(text)
        };
        Self::Xrpc {
            nsid,
            status,
            error: field("error")
                .unwrap_or_else(|| status.canonical_reason().unwrap_or("HttpError").to_owned()),
            message: field("message").or_else(|| parsed.is_none().then(fallback).flatten()),
            retry_after: None,
        }
    }

    /// Returns the NSID of the XRPC method that failed, if the error has one.
    pub fn nsid(&self) -> Option<&str> {
        match self {
            Self::Xrpc { nsid, .. }
            | Self::Transport { nsid, .. }
            | Self::Decode { nsid, .. }
            | Self::Request { nsid, .. }
            | Self::Auth { nsid, .. } => Some(nsid),
            _ => None,
        }
    }

    /// Returns `true` if the server says that the access token expired.
    pub fn is_expired_token(&self) -> bool {
        matches!(self.code(), Some("ExpiredToken"))
    }

    pub(crate) fn with_retry_after(mut self, wait: Option<Duration>) -> Self {
        if let Self::Xrpc { retry_after, .. } = &mut self {
            *retry_after = wait;
        }
        self
    }

    /// Returns the HTTP status of an [`Error::Xrpc`].
    pub fn status(&self) -> Option<http::StatusCode> {
        match self {
            Self::Xrpc { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// Returns the XRPC error name of an [`Error::Xrpc`], for example `InvalidSwap`.
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Xrpc { error, .. } => Some(error),
            _ => None,
        }
    }

    /// Returns the `Retry-After` time of an [`Error::Xrpc`], if the server sent one.
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::Xrpc { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    /// Returns `true` if the thing does not exist.
    ///
    /// This is `true` for [`Error::NotFound`], for HTTP status 404, and for the XRPC
    /// errors `RecordNotFound`, `RepoNotFound`, `NotFound`, `PipelineNotFound`,
    /// `WorkflowNotFound` and `RefNotFound`.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound { .. })
            || self.status() == Some(http::StatusCode::NOT_FOUND)
            || matches!(
                self.code(),
                Some(
                    "RecordNotFound"
                        | "RepoNotFound"
                        | "NotFound"
                        | "PipelineNotFound"
                        | "WorkflowNotFound"
                        | "RefNotFound"
                )
            )
    }

    /// Returns `true` if the same call can work when you try again.
    ///
    /// This is `true` for a transport failure, for HTTP status 429, and for HTTP
    /// status 5xx.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Transport { .. } => true,
            Self::Xrpc { status, .. } => {
                *status == http::StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
            }
            _ => false,
        }
    }

    /// Returns `true` if the server did not do the request.
    ///
    /// This is `true` for HTTP status 429 and 503, and for a request that did not
    /// leave this machine. A write with this error is safe to send again.
    pub fn never_reached_server(&self) -> bool {
        match self {
            Self::Xrpc { status, .. } => matches!(
                *status,
                http::StatusCode::TOO_MANY_REQUESTS | http::StatusCode::SERVICE_UNAVAILABLE
            ),
            Self::Transport { sent, .. } => !sent,
            _ => false,
        }
    }
}
