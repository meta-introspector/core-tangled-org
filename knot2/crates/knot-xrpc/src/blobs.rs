use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use http::HeaderMap;
use ipld_core::ipld::Ipld;
use jacquard_common::types::tid::Tid;
use knot_git::{Layout, Repo};
use knot_lfs::{ClaimedSize, LfsError, LfsOid, LfsStore, Pool, RootsDenied, UploadAdmission};
use knot_record::attachment::{
    Attachment, AttachmentMime, AttachmentSize, AttachmentTooBig, OCTET_STREAM, SNIFF_BYTES,
};
use knot_record::chain;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{BlobCid, Decision, RecordAddress, RepoDid, Sha256Digest};
use serde::Deserialize;
use serde_json::json;

use crate::XrpcState;
use crate::error::XrpcError;
use crate::query::{Limit, Offset, Since, ValidatedQuery};
use crate::run_blocking;

pub(crate) const UPLOAD_BLOB_ROUTE: &str = "/xrpc/com.atproto.repo.uploadBlob";
pub(crate) const GET_BLOB_ROUTE: &str = "/xrpc/com.atproto.sync.getBlob";
pub(crate) const LIST_BLOBS_ROUTE: &str = "/xrpc/com.atproto.sync.listBlobs";

const BLOB_CSP: &str = "default-src 'none'; sandbox";
const INDEX_FRAME_WINDOW: usize = 50_000;
const LIST_BLOBS_DEFAULT: usize = 500;
const LIST_BLOBS_MAX: usize = 1000;

pub(crate) fn store_absent() -> XrpcError {
    XrpcError::named(
        StatusCode::SERVICE_UNAVAILABLE,
        "BlobStoreUnavailable",
        "This knot has no blob store; please set `lfs.store_path` to enable one, thanks.",
    )
}

fn blob_not_found() -> XrpcError {
    XrpcError::named(
        StatusCode::NOT_FOUND,
        "BlobNotFound",
        "No such blob for this repo.",
    )
}

struct UploadedAttachment {
    digest: Sha256Digest,
    mime: AttachmentMime,
    size: AttachmentSize,
}

impl UploadedAttachment {
    fn parse(body: &Bytes, hint: &str) -> Result<Self, XrpcError> {
        if body.is_empty() {
            return Err(XrpcError::invalid_request(
                "This upload's body is empty; please send the attachment bytes as the body.",
            ));
        }
        let size = AttachmentSize::new(body.len() as u64).map_err(
            |AttachmentTooBig { sent, max_bytes }| {
                XrpcError::request_too_large(format!(
                    "An attachment is at most {max_bytes} bytes, and this upload sends {sent}."
                ))
            },
        )?;
        Ok(Self {
            digest: Sha256Digest::hash(body),
            mime: AttachmentMime::detected(body, hint),
            size,
        })
    }

    fn attachment(&self) -> Attachment {
        Attachment::new(
            BlobCid::from_digest(self.digest),
            self.mime.clone(),
            self.size,
        )
    }

    fn oid(&self) -> LfsOid {
        LfsOid::from_digest(self.digest)
    }

    fn claimed(&self) -> ClaimedSize {
        ClaimedSize::new(self.size.get())
    }
}

fn sniffed_kind(store: &knot_lfs::DiskStore, repo: &RepoDid, oid: &LfsOid) -> Option<&'static str> {
    let mut body = store.read(Pool::Attachments, repo, oid).ok()?;
    let mut prefix = Vec::new();
    let mut limited = std::io::Read::take(&mut body, SNIFF_BYTES as u64);
    std::io::Read::read_to_end(&mut limited, &mut prefix).ok()?;
    knot_record::attachment::sniffed(&prefix)
}

pub(crate) async fn upload_blob<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let repo = state.audience_repo(&headers).await?;
    let session = crate::social::session(&state, &headers, &method, repo).await?;
    let contributor = session.require_contribution("uploads")?;
    let lfs = state.lfs.as_ref().ok_or_else(store_absent)?;
    let hint = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let uploaded = UploadedAttachment::parse(&body, hint)?;
    let claimed = uploaded.claimed();
    let permit = lfs
        .handle
        .admission
        .admit(claimed)
        .map_err(|error| match error {
            LfsError::SizeLimitExceeded { declared, limit } => {
                XrpcError::request_too_large(format!(
                    "This knot's LFS object limit is {limit} bytes, and this attachment is \
                     {declared}. Please try a smaller upload, thanks."
                ))
            }
            LfsError::FreeSpaceDenied { free, floor } => XrpcError::named(
                StatusCode::SERVICE_UNAVAILABLE,
                "BlobStoreFull",
                format!(
                    "The blob store's disk is down to {free} bytes, under the {floor}-byte \
                     floor. Please try again once there's room, thanks."
                ),
            ),
            other => XrpcError::internal(other.to_string()),
        })?;
    let oid = uploaded.oid();
    let stored = Arc::clone(&lfs.handle.store);
    let upload_repo = contributor.session.repo.clone();
    run_blocking(move || {
        let outcome = stored.put(
            Pool::Attachments,
            &upload_repo,
            &oid,
            claimed,
            &mut &body[..],
        );
        drop(permit);
        outcome.map_err(|error| XrpcError::internal(error.to_string()))
    })
    .await?;
    let response = json!({
        "blob": serde_json::to_value(uploaded.attachment()).expect("an attachment serializes")
    });
    crate::reads::json(response, state.byte_limits.response.get())
}

#[derive(Deserialize)]
pub(crate) struct GetBlobParams {
    did: crate::atproto::RepoSubject,
    cid: BlobCid,
}

pub(crate) async fn get_blob<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<GetBlobParams>,
) -> Result<Response, XrpcError> {
    let found = crate::atproto::resolve(&state, &params.did)?;
    let lfs = state.lfs.as_ref().ok_or_else(store_absent)?;
    let oid = LfsOid::from_digest(params.cid.digest());
    let stored = Arc::clone(&lfs.handle.store);
    let repo = found.did.clone();
    let bytes = run_blocking(move || {
        let read = stored
            .read(Pool::Attachments, &repo, &oid)
            .map_err(|error| match error {
                LfsError::NotFound { .. } => blob_not_found(),
                other => XrpcError::internal(other.to_string()),
            })?;
        let mut body = read;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut body, &mut bytes)
            .map_err(|error| XrpcError::internal(error.to_string()))?;
        Ok::<_, XrpcError>(bytes)
    })
    .await?;
    let mime = knot_record::attachment::sniffed(&bytes).unwrap_or(OCTET_STREAM);
    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_str(mime).expect("a sniffed mime is a header value"),
            ),
            (header::CONTENT_LENGTH, HeaderValue::from(bytes.len())),
            (
                HeaderName::from_static("x-content-type-options"),
                HeaderValue::from_static("nosniff"),
            ),
            (
                HeaderName::from_static("content-security-policy"),
                HeaderValue::from_static(BLOB_CSP),
            ),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Deserialize)]
pub(crate) struct ListBlobsParams {
    did: crate::atproto::RepoSubject,
    #[serde(default)]
    since: Option<Since>,
    #[serde(default)]
    limit: Limit<LIST_BLOBS_DEFAULT, LIST_BLOBS_MAX>,
    #[serde(default)]
    cursor: Offset,
}

pub(crate) async fn list_blobs<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(params): ValidatedQuery<ListBlobsParams>,
) -> Result<Response, XrpcError> {
    let found = crate::atproto::resolve(&state, &params.did)?;
    let index = index_of(&state, &found.did).await?;
    match index.coverage {
        Coverage::Whole => (),
        Coverage::Short(shortness) => return Err(index_refused(shortness)),
    }
    let eligible: Vec<&(Tid, LfsOid)> = index
        .listed
        .iter()
        .filter(|(rev, _)| {
            params
                .since
                .as_ref()
                .is_none_or(|since| rev.newer_than(since.tid()))
        })
        .collect();
    let total = eligible.len();
    let taken = params.cursor.get().saturating_add(params.limit.get());
    let page: Vec<String> = eligible
        .into_iter()
        .skip(params.cursor.get())
        .take(params.limit.get())
        .map(|(_, oid)| BlobCid::from_digest(oid.digest()).to_string())
        .collect();
    let response = json!({
        "cids": page,
        "cursor": (taken < total).then(|| taken.to_string()),
    });
    crate::reads::json(response, state.byte_limits.response.get())
}

