use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use http::HeaderMap;
use ipld_core::ipld::Ipld;
use jacquard_common::types::tid::Tid;
use knot_acl::{ContributeGrant, ReadGrant, RepoLfs, RepoLfsWriter, Repos};
use knot_lfs::{ClaimedSize, LfsError, LfsOid, Pool, RootsDenied};
use knot_record::attachment::{
    Attachment, AttachmentMime, AttachmentSize, AttachmentTooBig, OCTET_STREAM, SNIFF_BYTES,
};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{BlobCid, Oid, RepoDid, Sha256Digest};
use serde::Deserialize;
use serde_json::json;

use crate::error::XrpcError;
use crate::lfs::PermitBody;
use crate::query::{Limit, Offset, Since, ValidatedQuery};
use crate::run_blocking;
use crate::{Method, XrpcState};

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

fn sniffed_kind(store: &RepoLfs, oid: &LfsOid) -> Option<&'static str> {
    let mut body = store.read(Pool::Attachments, oid).ok()?;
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
    let store = state.lfs.store().open_for_contribution(&contributor.grant);
    store_upload(&state, store, &headers, body).await
}

pub(crate) async fn store_upload<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    store: RepoLfsWriter,
    headers: &HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let hint = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let uploaded = UploadedAttachment::parse(&body, hint)?;
    let claimed = uploaded.claimed();
    let permit = store.admit(claimed).map_err(|error| match error {
        LfsError::SizeLimitExceeded { declared, limit } => XrpcError::request_too_large(format!(
            "This knot's LFS object limit is {limit} bytes, and this attachment is \
                     {declared}. Please try a smaller upload, thanks."
        )),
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
    run_blocking(move || {
        let outcome = store.put(Pool::Attachments, &oid, claimed, &mut &body[..]);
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
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<GetBlobParams>,
) -> Result<Response, XrpcError> {
    let found = crate::atproto::resolve_for_reader(&state, &params.did, &headers, &method).await?;
    let oid = LfsOid::from_digest(params.cid.digest());
    let store = found
        .grant
        .as_ref()
        .map(|grant| state.lfs.open(grant))
        .ok_or_else(blob_not_found)?;
    let (mime, size, path) = run_blocking(move || {
        let (size, path) = store
            .object_file(Pool::Attachments, &oid)
            .map_err(|error| XrpcError::internal(error.to_string()))?
            .ok_or_else(blob_not_found)?;
        Ok::<_, XrpcError>((
            sniffed_kind(&store, &oid).unwrap_or(OCTET_STREAM),
            size,
            path,
        ))
    })
    .await?;
    let permit = state.lfs.download_permit().await.ok_or_else(|| {
        XrpcError::overloaded("The server is shutting down, so please retry shortly.")
    })?;
    // sweep can delete the file while download_permit waits
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => blob_not_found(),
            _ => XrpcError::internal(error.to_string()),
        })?;
    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_str(mime).expect("a sniffed mime is a header value"),
            ),
            (header::CONTENT_LENGTH, HeaderValue::from(size.get())),
            (
                HeaderName::from_static("x-content-type-options"),
                HeaderValue::from_static("nosniff"),
            ),
            (
                HeaderName::from_static("content-security-policy"),
                HeaderValue::from_static(BLOB_CSP),
            ),
        ],
        PermitBody::wrap(
            Body::from_stream(tokio_util::io::ReaderStream::new(file)),
            permit,
        ),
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
    headers: HeaderMap,
    method: Method,
    ValidatedQuery(params): ValidatedQuery<ListBlobsParams>,
) -> Result<Response, XrpcError> {
    let found = crate::atproto::resolve_for_reader(&state, &params.did, &headers, &method).await?;
    let since = params.since.map(|since| since.tid().clone());
    let repo_indexes = state.repo_indexes.clone();
    let referenced =
        run_blocking(move || blobs_changed_since(&repo_indexes, &found, since.as_ref())).await?;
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
    repo_indexes: &knot_acl::RepoIndexes,
    found: &crate::atproto::AtprotoRepo,
    since: Option<&Tid>,
) -> Result<BTreeSet<LfsOid>, XrpcError> {
    let Some(snapshot) = crate::atproto::tip_snapshot(repo_indexes, found)? else {
        return Ok(BTreeSet::new());
    };
    let git = &found.repo;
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
    repos: Repos,
    repo_indexes: knot_acl::RepoIndexes,
}

impl RepoAttachments {
    pub fn new(repos: Repos, repo_indexes: knot_acl::RepoIndexes) -> Self {
        Self {
            repos,
            repo_indexes,
        }
    }
}

impl knot_maintenance::AttachmentRoots for RepoAttachments {
    fn referenced(&self, repo: &RepoDid) -> Result<HashSet<LfsOid>, RootsDenied> {
        let grant = ReadGrant::internal(repo.clone());
        let found = crate::atproto::AtprotoRepo {
            did: repo.clone(),
            repo: self.repos.open(&grant).map_err(RootsDenied::Unopened)?,
            grant: Some(grant),
        };
        blobs_changed_since(&self.repo_indexes, &found, None)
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
    let contributing = ContributeGrant::of(session.grant(), session.permission());
    let writer = contributing
        .as_ref()
        .map(|grant| lfs.store().open_for_contribution(grant));
    let store = lfs.open(session.grant());
    let blobs = sent.to_vec();
    run_blocking(move || {
        blobs.iter().try_for_each(|blob| {
            let oid = LfsOid::from_digest(blob.cid().digest());
            let probed = store
                .probe(Pool::Attachments, &oid)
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
            match sniffed_kind(&store, &oid) {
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
            if let Some(writer) = &writer {
                writer
                    .touch(Pool::Attachments, &oid)
                    .map_err(|error| XrpcError::internal(error.to_string()))?;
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
    let contributing = ContributeGrant::of(session.grant(), session.permission());
    let writer = contributing
        .as_ref()
        .map(|grant| lfs.store().open_for_contribution(grant));
    let store = lfs.open(session.grant());
    let blob = sent.clone();
    run_blocking(move || {
        let oid = LfsOid::from_digest(blob.cid().digest());
        let probed = store
            .probe(Pool::Attachments, &oid)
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
        match sniffed_kind(&store, &oid) {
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
        if let Some(writer) = &writer {
            writer
                .touch(Pool::Attachments, &oid)
                .map_err(|error| XrpcError::internal(error.to_string()))?;
        }
        Ok(())
    })
    .await?;
    Ok(session)
}
