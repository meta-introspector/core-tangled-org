use http::{HeaderName, StatusCode};
use knot_wire::WireError;
use knot_wire::reads::RawResponse;
use worker::{Headers, Response, ResponseBuilder};

use crate::error::KnotError;

// a response before it becomes a worker::Response, so handlers stay testable
pub struct Reply {
    pub status: StatusCode,
    pub headers: Vec<(HeaderName, String)>,
    pub body: Vec<u8>,
}

pub fn json_reply(body: Vec<u8>) -> Reply {
    Reply {
        status: StatusCode::OK,
        headers: vec![(http::header::CONTENT_TYPE, "application/json".to_string())],
        body,
    }
}

pub fn raw_reply(raw: RawResponse) -> Reply {
    Reply {
        status: raw.status,
        headers: raw.headers,
        body: raw.body,
    }
}

pub fn text_reply(status: StatusCode, content_type: &str, body: impl Into<Vec<u8>>) -> Reply {
    Reply {
        status,
        headers: vec![(http::header::CONTENT_TYPE, content_type.to_string())],
        body: body.into(),
    }
}

pub fn empty_json() -> Reply {
    json_reply(b"{}".to_vec())
}

pub fn error_reply(error: &WireError) -> Reply {
    Reply {
        status: error.status,
        headers: vec![(http::header::CONTENT_TYPE, "application/json".to_string())],
        body: error.body(),
    }
}

impl Reply {
    pub fn into_response(self) -> worker::Result<Response> {
        let headers = Headers::new();
        for (name, value) in &self.headers {
            headers.append(name.as_str(), value)?;
        }
        Ok(ResponseBuilder::new()
            .with_status(self.status.as_u16())
            .with_headers(headers)
            .fixed(self.body))
    }
}

pub fn respond(result: Result<Reply, KnotError>) -> worker::Result<Response> {
    match result {
        Ok(reply) => reply.into_response(),
        Err(error) => error_reply(&error.into_wire()).into_response(),
    }
}
