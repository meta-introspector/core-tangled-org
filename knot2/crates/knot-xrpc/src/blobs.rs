use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use http::HeaderMap;
use ipld_core::ipld::Ipld;
use jacquard_common::types::tid::Tid;
use knot_git::Layout;
use knot_index::Index;
use knot_lfs::{ClaimedSize, LfsError, LfsOid, LfsStore, Pool, RootsDenied, UploadAdmission};
use knot_record::attachment::{
    Attachment, AttachmentMime, AttachmentSize, AttachmentTooBig, OCTET_STREAM, SNIFF_BYTES,
};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{BlobCid, Decision, Oid, RepoDid, Sha256Digest};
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
const LIST_BLOBS_DEFAULT: usize = 500;
const LIST_BLOBS_MAX: usize = 1000;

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
    store_upload(&state, contributor.session.repo.clone(), &headers, body).await
}

pub(crate) async fn store_upload<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    upload_repo: RepoDid,
    headers: &HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let lfs = &state.lfs;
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
    crate::reads::json(response, state.byte_limits.response)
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
    let lfs = &state.lfs;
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
    let since = params.since.map(|since| since.tid().clone());
    let index = Arc::clone(&state.index);
    let referenced =
        run_blocking(move || blobs_changed_since(&index, &found.did, &found.repo, since.as_ref()))
            .await?;
    let total = referenced.len();
    let taken = params.cursor.get().saturating_add(params.limit.get());
    let page: Vec<String> = referenced
        .into_iter()
        .skip(params.cursor.get())
        .take(params.limit.get())
        .map(|oid| BlobCid::from_digest(oid.digest()).to_string())
        .collect();
    let response = json!({
        "cids": page,
        "cursor": (taken < total).then(|| taken.to_string()),
    });
    crate::reads::json(response, state.byte_limits.response)
}

fn blobs_changed_since(
    index: &Index,
    did: &RepoDid,
    git: &knot_git::Repo,
    since: Option<&Tid>,
) -> Result<BTreeSet<LfsOid>, XrpcError> {
    let Some(snapshot) = index.tip_snapshot(did)? else {
        return Ok(BTreeSet::new());
    };
    let store = crate::atproto::chain_store(git);
    let mut referenced = BTreeSet::new();
    for (address, oid) in store.record_oids_changed_since(&snapshot, since)? {
        let Some(oid) = oid else { continue };
        let record: Ipld = serde_ipld_dagcbor::from_slice(&git.read_blob(Oid::from(oid))?)
            .map_err(|error| XrpcError::internal(format!("the record {address}: {error}")))?;
        referenced.extend(
            blob_cids_of(&record)
                .into_iter()
                .map(|blob| LfsOid::from_digest(blob.digest())),
        );
    }
    Ok(referenced)
}

fn blob_ref(blob: &Ipld) -> Option<BlobCid> {
    match blob {
        Ipld::Map(fields) => match fields.get("ref") {
            Some(Ipld::Link(cid)) => BlobCid::new(*cid),
            _ => None,
        },
        _ => None,
    }
}

fn blob_cids_of(record: &Ipld) -> Vec<BlobCid> {
    let Ipld::Map(fields) = record else {
        return Vec::new();
    };
    let markup_blobs = fields
        .get("body")
        .and_then(|body| match body {
            Ipld::Map(inner) => inner.get("blobs"),
            _ => None,
        })
        .into_iter();
    let artifact = fields.get("artifact").and_then(blob_ref);
    let listed = fields
        .get("blobs")
        .into_iter()
        .chain(markup_blobs)
        .flat_map(|listed| match listed {
            Ipld::List(items) => items.iter(),
            _ => [].iter(),
        })
        .filter_map(|item| match item {
            Ipld::Map(blob) => blob
                .get("image")
                .or_else(|| blob.get("video"))
                .and_then(blob_ref),
            _ => None,
        });
    artifact.into_iter().chain(listed).collect()
}

pub struct RepoAttachments {
    layout: Layout,
    index: Arc<Index>,
}

impl RepoAttachments {
    pub fn new(layout: Layout, index: Arc<Index>) -> Self {
        Self { layout, index }
    }
}

impl knot_maintenance::AttachmentRoots for RepoAttachments {
    fn referenced(&self, repo: &RepoDid) -> Result<HashSet<LfsOid>, RootsDenied> {
        let git = self.layout.open(repo).map_err(RootsDenied::Unopened)?;
        blobs_changed_since(&self.index, repo, &git, None)
            .map(|referenced| referenced.into_iter().collect())
            .map_err(|error| {
                tracing::warn!(%repo, %error, "the attachment roots wouldn't read, so GC keeps every blob");
                RootsDenied::Untraversable
            })
    }
}

async fn admit_attachments<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    session: &crate::social::Session,
    sent: &[Attachment],
) -> Result<(), XrpcError> {
    if sent.is_empty() {
        return Ok(());
    }
    let lfs = &state.lfs;
    let can_contribute = session.permission().contributes();
    let store = Arc::clone(&lfs.handle.store);
    let repo = session.repo.clone();
    let blobs = sent.to_vec();
    run_blocking(move || {
        blobs.iter().try_for_each(|blob| {
            let oid = LfsOid::from_digest(blob.cid().digest());
            let probed = store
                .probe(Pool::Attachments, &repo, &oid)
                .map_err(|error| XrpcError::internal(error.to_string()))?;
            match probed {
                Some(size) if size.get() == blob.size().get() => (),
                Some(size) => {
                    return Err(XrpcError::invalid_request(format!(
                        "The blob {} is stored as {} bytes, but the record claims {}. Please \
                         re-upload it and copy the size `uploadBlob` returned, thanks.",
                        blob.cid(),
                        size.get(),
                        blob.size().get()
                    )));
                }
                None => {
                    return Err(XrpcError::invalid_request(format!(
                        "The blob {} isn't in this repo's blob store. Please upload it \
                         with `com.atproto.repo.uploadBlob` before the record that references \
                         it, thanks.",
                        blob.cid()
                    )));
                }
            }
            match sniffed_kind(&store, &repo, &oid) {
                Some(reads) if reads == blob.mime().as_str() => (),
                Some(reads) => {
                    return Err(XrpcError::invalid_request(format!(
                        "The blob {} reads as {reads} on this knot, but the record claims {}. \
                         Please use the `mimeType` from the upload, thanks.",
                        blob.cid(),
                        blob.mime().as_str()
                    )));
                }
                None => (),
            }
            match can_contribute {
                Decision::Allow => {
                    store
                        .touch(Pool::Attachments, &repo, &oid)
                        .map_err(|error| XrpcError::internal(error.to_string()))?;
                }
                Decision::Deny => (),
            }
            Ok(())
        })
    })
    .await
}

pub(crate) async fn session_admitting<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    sent: &[Attachment],
) -> Result<crate::social::Session, XrpcError> {
    let session = crate::social::session(state, headers, method, repo).await?;
    admit_attachments(state, &session, sent).await?;
    Ok(session)
}

pub(crate) async fn session_admitting_artifact<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    sent: &knot_record::artifact::ArtifactBlob,
) -> Result<crate::social::Session, XrpcError> {
    let session = crate::social::session(state, headers, method, repo).await?;
    let lfs = &state.lfs;
    let can_contribute = session.permission().contributes();
    let store = Arc::clone(&lfs.handle.store);
    let repo = session.repo.clone();
    let blob = sent.clone();
    run_blocking(move || {
        let oid = LfsOid::from_digest(blob.cid().digest());
        let probed = store
            .probe(Pool::Attachments, &repo, &oid)
            .map_err(|error| XrpcError::internal(error.to_string()))?;
        match probed {
            Some(size) if size.get() == blob.size() => (),
            Some(size) => {
                return Err(XrpcError::invalid_request(format!(
                    "The blob {} is stored as {} bytes, but the record claims {}. Please \
                     re-upload it and copy the size `uploadBlob` returned, thanks.",
                    blob.cid(),
                    size.get(),
                    blob.size()
                )));
            }
            None => {
                return Err(XrpcError::invalid_request(format!(
                    "The blob {} isn't in this repo's blob store. Please upload it \
                     with `com.atproto.repo.uploadBlob` before the record that references \
                     it, thanks.",
                    blob.cid()
                )));
            }
        }
        match sniffed_kind(&store, &repo, &oid) {
            Some(reads) if reads == blob.mime() => (),
            Some(reads) => {
                return Err(XrpcError::invalid_request(format!(
                    "The blob {} reads as {reads} on this knot, but the record claims {}. \
                     Please use the `mimeType` from the upload, thanks.",
                    blob.cid(),
                    blob.mime()
                )));
            }
            None => (),
        }
        match can_contribute {
            Decision::Allow => {
                store
                    .touch(Pool::Attachments, &repo, &oid)
                    .map_err(|error| XrpcError::internal(error.to_string()))?;
            }
            Decision::Deny => (),
        }
        Ok(())
    })
    .await?;
    Ok(session)
}
