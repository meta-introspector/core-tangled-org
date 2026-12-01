use std::sync::Arc;

use axum::extract::{MatchedPath, Request, State};
use axum::http::{HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use knot_atproto::LinkedRead;
use knot_runtime::{Clock, HttpTransport, SignatureScheme};
use knot_types::Nsid;
use service_jwt::link::{self, Opened, Pinned};

use crate::XrpcState;
use crate::reads::content_disposition;

// only list routes that use `XrpcState::reader` and answer every member alike
pub const LINKABLE: &[&str] = &[
    "org.tangled.git.getArchive",
    "org.tangled.git.getBlame",
    "org.tangled.git.getBlob",
    "org.tangled.git.getBranch",
    "org.tangled.git.getDiff",
    "org.tangled.git.getEntry",
    "org.tangled.git.getTag",
    "org.tangled.git.getTree",
    "org.tangled.git.listBranches",
    "org.tangled.git.listCommits",
    "org.tangled.git.listLanguages",
    "org.tangled.git.listRefs",
    "org.tangled.git.listTags",
    "com.atproto.repo.describeRepo",
    "com.atproto.repo.getRecord",
    "com.atproto.repo.listRecords",
    "com.atproto.sync.getBlob",
    "com.atproto.sync.getBlocks",
    "com.atproto.sync.getLatestCommit",
    "com.atproto.sync.getRecord",
    "com.atproto.sync.getRepo",
    "com.atproto.sync.getRepoStatus",
    "com.atproto.sync.listBlobs",
    "org.tangled.repo.listRecordVersions",
    "org.tangled.space.listRepoOps",
];

// the handler gets the pinned query even when the token is bad, so it never reads another spelling
pub async fn redeem<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    mut request: Request,
    next: Next,
) -> Response {
    let Opened::Carried { uri, pinned } = link::open(request.uri()) else {
        return next.run(request).await;
    };
    *request.uri_mut() = uri;
    let route = request.extensions().get::<MatchedPath>();
    let linked = pinned.and_then(|pinned| linked_read(&state, route, &pinned));
    let download = linked.as_ref().and_then(|linked| linked.download.clone());
    if let Some(linked) = linked {
        request.extensions_mut().insert(linked);
    }
    let mut response = next.run(request).await;
    let saved_as = download
        .filter(|_| response.status().is_success())
        .and_then(|name| HeaderValue::from_str(&content_disposition(&name)).ok());
    let headers = response.headers_mut();
    if let Some(disposition) = saved_as {
        headers.insert(header::CONTENT_DISPOSITION, disposition);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

fn linked_read<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    route: Option<&MatchedPath>,
    pinned: &Pinned,
) -> Option<LinkedRead> {
    let nsid = route?.as_str().strip_prefix("/xrpc/")?;
    LINKABLE.contains(&nsid).then_some(())?;
    let key = state.secrets.public_key(&state.knot_did).ok()?;
    knot_atproto::verify_link(
        &key,
        SignatureScheme::Secp256k1,
        pinned,
        &state.knot_did,
        &Nsid::new_owned(nsid).ok()?,
        state.now(),
    )
}
