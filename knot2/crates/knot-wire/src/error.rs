use http::StatusCode;

// the error half of the xrpc wire, minus any server framework;
// knot-xrpc's XrpcError converts from this and renders through `body`
#[derive(Debug, Clone)]
pub struct WireError {
    pub status: StatusCode,
    pub error: &'static str,
    pub message: String,
}

impl WireError {
    pub fn named(status: StatusCode, error: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            error,
            message: message.into(),
        }
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::named(StatusCode::BAD_REQUEST, "InvalidRequest", message)
    }

    pub fn auth_required(message: impl Into<String>) -> Self {
        Self::named(StatusCode::UNAUTHORIZED, "AuthenticationRequired", message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::named(StatusCode::FORBIDDEN, "Forbidden", message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::named(StatusCode::NOT_FOUND, "NotFound", message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::named(StatusCode::CONFLICT, "Conflict", message)
    }

    pub fn request_too_large(message: impl Into<String>) -> Self {
        Self::named(StatusCode::PAYLOAD_TOO_LARGE, "RequestTooLarge", message)
    }

    pub fn warming(message: impl Into<String>) -> Self {
        Self::named(
            StatusCode::SERVICE_UNAVAILABLE,
            "ProjectionWarming",
            message,
        )
    }

    pub fn upstream_unavailable(message: impl Into<String>) -> Self {
        Self::named(
            StatusCode::SERVICE_UNAVAILABLE,
            "UpstreamUnavailable",
            message,
        )
    }

    pub fn overloaded(message: impl Into<String>) -> Self {
        Self::named(StatusCode::SERVICE_UNAVAILABLE, "Overloaded", message)
    }

    pub fn bad_gateway(message: impl Into<String>) -> Self {
        Self::named(StatusCode::BAD_GATEWAY, "UpstreamFailure", message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::named(StatusCode::INTERNAL_SERVER_ERROR, "InternalError", message)
    }

    pub fn body(&self) -> Vec<u8> {
        error_body(self.error, &self.message)
    }
}

pub fn error_body(error: &str, message: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "error": error, "message": message }))
        .expect("a json object of two strings always serializes")
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.error, self.message)
    }
}

// mirrors knot-xrpc's mapping of the GitError variants these share
impl From<knot_gitcore::CoreError> for WireError {
    fn from(error: knot_gitcore::CoreError) -> Self {
        use knot_gitcore::CoreError;
        let message = error.to_string();
        match error {
            CoreError::DepthExceeded(_) => Self::invalid_request(message),
            CoreError::RevWalk(_)
            | CoreError::ObjectNotFound(_)
            | CoreError::Corrupt { .. }
            | CoreError::ObjectType { .. }
            | CoreError::Decode(_)
            | CoreError::Backend(_) => Self::internal(message),
        }
    }
}
