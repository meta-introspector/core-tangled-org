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
    store_upload(&state, contributor.session.repo.clone(), &headers, body).await
}

pub(crate) async fn store_upload<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    upload_repo: RepoDid,
    headers: &HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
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

fn index_refused(shortness: Shortness) -> XrpcError {
    let cause = match shortness {
        Shortness::Windowed => format!(
            "This repo's history is longer than the {INDEX_FRAME_WINDOW}-frame blob index \
             window"
        ),
        Shortness::Untraversable => {
            "This repo's history stopped traversing or a stored frame wouldn't parse".to_owned()
        }
    };
    XrpcError::named(
        StatusCode::SERVICE_UNAVAILABLE,
        "BlobIndexUnavailable",
        format!("{cause}, so `listBlobs` fails and the attachment sweep keeps every blob."),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    Whole,
    Short(Shortness),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortness {
    Windowed,
    Untraversable,
}

impl Coverage {
    fn degrade(&mut self) {
        if *self == Coverage::Whole {
            *self = Coverage::Short(Shortness::Untraversable);
        }
    }
}

type Live = BTreeMap<RecordAddress, (Tid, Vec<BlobCid>)>;

pub struct AttachmentIndex {
    pub listed: Vec<(Tid, LfsOid)>,
    pub referenced: HashSet<LfsOid>,
    pub coverage: Coverage,
    live: Live,
}

impl AttachmentIndex {
    fn derived(live: Live, coverage: Coverage) -> Self {
        let mut newest: BTreeMap<LfsOid, Tid> = BTreeMap::new();
        let mut referenced = HashSet::new();
        live.values().for_each(|(rev, blobs)| {
            blobs.iter().for_each(|blob| {
                let oid = LfsOid::from_digest(blob.digest());
                referenced.insert(oid.clone());
                if newest.get(&oid).is_none_or(|seen| rev.newer_than(seen)) {
                    newest.insert(oid, rev.clone());
                }
            });
        });
        let mut listed: Vec<(Tid, LfsOid)> =
            newest.into_iter().map(|(oid, rev)| (rev, oid)).collect();
        listed.sort_by(|(left, _), (right, _)| left.as_str().cmp(right.as_str()));
        Self {
            listed,
            referenced,
            coverage,
            live,
        }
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
    fields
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
                .and_then(|inner| match inner {
                    Ipld::Map(fields) => match fields.get("ref") {
                        Some(Ipld::Link(cid)) => BlobCid::new(*cid),
                        _ => None,
                    },
                    _ => None,
                }),
            _ => None,
        })
        .collect()
}

fn apply_frame(
    rev: &Tid,
    frame: &Bytes,
    live: &mut Live,
    coverage: &mut Coverage,
) -> Result<(), XrpcError> {
    let Some((_header, message)) = crate::firehose::commit_message(frame) else {
        tracing::warn!(
            %rev,
            "A stored frame wouldn't parse, so the blob index treats the history as untraversable."
        );
        coverage.degrade();
        return Ok(());
    };
    let car = knot_record::car_blocks(&message.blocks).map_err(|error| {
        XrpcError::internal(format!(
            "A stored frame wouldn't read back as a CAR: {error}"
        ))
    })?;
    message.ops.into_iter().for_each(|op| {
        let address = match RecordAddress::parse_path(&op.path) {
            Ok(address) => address,
            Err(_) => {
                tracing::warn!(
                    %rev,
                    path = %op.path,
                    "A stored frame's path doesn't parse as a record address, so the blob index \
                     treats the history as untraversable."
                );
                coverage.degrade();
                return;
            }
        };
        match op.action {
            crate::firehose::RepoAction::Delete => {
                live.remove(&address);
            }
            _ => {
                let Some(cid) = op.cid else {
                    return;
                };
                let blobs = car
                    .blocks
                    .get(&cid)
                    .and_then(|bytes| serde_ipld_dagcbor::from_slice::<Ipld>(bytes).ok())
                    .map(|record| blob_cids_of(&record))
                    .unwrap_or_else(|| {
                        coverage.degrade();
                        Vec::new()
                    });
                live.insert(address, (rev.clone(), blobs));
            }
        }
    });
    Ok(())
}

fn fold_attachments(git: &Repo) -> Result<AttachmentIndex, XrpcError> {
    let tip = chain::tip(git)?
        .ok_or_else(|| XrpcError::internal("A repo serving blobs has a chain tip."))?;
    let traversal = chain::framed_revs(
        git,
        tip.git,
        knot_types::UnixMicros::new(0),
        INDEX_FRAME_WINDOW,
    );
    let mut coverage = match traversal.end {
        chain::TraversalEnd::Exhausted => Coverage::Whole,
        chain::TraversalEnd::Limited => Coverage::Short(Shortness::Windowed),
        chain::TraversalEnd::Broken => Coverage::Short(Shortness::Untraversable),
    };
    let mut live = Live::new();
    traversal
        .found
        .into_iter()
        .rev()
        .try_for_each(|(_, oid)| -> Result<(), XrpcError> {
            match chain::frame_of(git, oid) {
                Ok(Some((rev, frame))) => apply_frame(&rev, &frame, &mut live, &mut coverage),
                Ok(None) => {
                    coverage.degrade();
                    Ok(())
                }
                Err(error) => {
                    tracing::warn!(
                        %error,
                        "A chain wouldn't yield a frame, so the blobs stay unindexed."
                    );
                    coverage.degrade();
                    Ok(())
                }
            }
        })?;
    Ok(AttachmentIndex::derived(live, coverage))
}

fn advance_attachments(
    git: &Repo,
    base_tip: knot_types::Oid,
    base: &AttachmentIndex,
    tip: knot_types::Oid,
) -> Result<Option<AttachmentIndex>, XrpcError> {
    let traversal = chain::frames_to(git, tip, base_tip, INDEX_FRAME_WINDOW);
    if !traversal.reached {
        return Ok(None);
    }
    let mut live = base.live.clone();
    let mut coverage = base.coverage;
    traversal
        .found
        .into_iter()
        .rev()
        .try_for_each(|(rev, frame)| apply_frame(&rev, &frame, &mut live, &mut coverage))?;
    Ok(Some(AttachmentIndex::derived(live, coverage)))
}

#[derive(Default)]
pub struct BlobViews {
    cached: Mutex<HashMap<RepoDid, (knot_types::Oid, Arc<AttachmentIndex>)>>,
}

impl BlobViews {
    pub fn get(&self, git: &Repo, repo: &RepoDid) -> Result<Arc<AttachmentIndex>, XrpcError> {
        let tip = chain::tip(git)?
            .ok_or_else(|| XrpcError::internal("A repo serving blobs has a chain tip."))?
            .git;
        let cached = {
            let guard = self.cached.lock().expect("blob view cache lock poisoned");
            guard
                .get(repo)
                .map(|(seen, index)| (*seen, Arc::clone(index)))
        };
        match cached {
            Some((seen, index)) if seen == tip => Ok(index),
            Some((seen, index)) => {
                let advanced = advance_attachments(git, seen, &index, tip)?;
                let index = match advanced {
                    Some(advanced) => Arc::new(advanced),
                    None => Arc::new(fold_attachments(git)?),
                };
                let mut cached = self.cached.lock().expect("blob view cache lock poisoned");
                let stale = matches!(cached.get(repo), Some((current, _)) if *current != seen);
                if !stale {
                    cached.insert(repo.clone(), (tip, Arc::clone(&index)));
                }
                Ok(index)
            }
            None => {
                let index = Arc::new(fold_attachments(git)?);
                self.cached
                    .lock()
                    .expect("blob view cache lock poisoned")
                    .insert(repo.clone(), (tip, Arc::clone(&index)));
                Ok(index)
            }
        }
    }
    pub fn live_roots(&self, git: &Repo, repo: &RepoDid) -> Result<HashSet<LfsOid>, RootsDenied> {
        let index = self
            .get(git, repo)
            .map_err(|_| RootsDenied::Untraversable)?;
        match index.coverage {
            Coverage::Whole => Ok(index.referenced.clone()),
            Coverage::Short(Shortness::Windowed) => Err(RootsDenied::Windowed),
            Coverage::Short(Shortness::Untraversable) => Err(RootsDenied::Untraversable),
        }
    }
}

pub struct RepoAttachments {
    layout: Layout,
    views: Arc<BlobViews>,
}

impl RepoAttachments {
    pub fn new(layout: Layout, views: Arc<BlobViews>) -> Self {
        Self { layout, views }
    }
}

impl knot_maintenance::AttachmentRoots for RepoAttachments {
    fn referenced(&self, repo: &RepoDid) -> Result<HashSet<LfsOid>, RootsDenied> {
        let git = self.layout.open(repo).map_err(RootsDenied::Unopened)?;
        self.views.live_roots(&git, repo)
    }
}

async fn index_of<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) -> Result<Arc<AttachmentIndex>, XrpcError> {
    let git = state.layout.open(repo)?;
    let wanted = repo.clone();
    let state = Arc::clone(state);
    run_blocking(move || state.blobs.get(&git, &wanted)).await
}

async fn admit_attachments<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    session: &crate::social::Session,
    sent: &[Attachment],
) -> Result<(), XrpcError> {
    if sent.is_empty() {
        return Ok(());
    }
    let lfs = state.lfs.as_ref().ok_or_else(store_absent)?;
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
    let lfs = state.lfs.as_ref().ok_or_else(store_absent)?;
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
