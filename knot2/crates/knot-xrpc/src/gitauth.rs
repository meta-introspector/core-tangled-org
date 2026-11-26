use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::http::{HeaderMap, StatusCode};
use knot_acl::Viewer;
use knot_pack::{PackError, ReadAuthenticator, ReadKind, RepoTarget, SocketPeer};
use knot_runtime::{Clock, HttpTransport};

use crate::{GitTarget, XrpcState};

pub fn read_authenticator<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
) -> Arc<dyn ReadAuthenticator> {
    Arc::new(GitReaders { state })
}

struct GitReaders<H, C> {
    state: Arc<XrpcState<H, C>>,
}

impl<H: HttpTransport, C: Clock> ReadAuthenticator for GitReaders<H, C> {
    fn authenticate<'a>(
        &'a self,
        target: &'a RepoTarget,
        kind: ReadKind,
        peer: SocketPeer,
        headers: &'a HeaderMap,
    ) -> Pin<Box<dyn Future<Output = Result<Viewer, PackError>> + Send + 'a>> {
        Box::pin(async move {
            let target = match target {
                RepoTarget::Did(did) => GitTarget::Did(did.clone()),
                RepoTarget::OwnerPath(owner, path) => self.state.path_target(owner, path),
            };
            self.state
                .git_reader(peer, headers, &target, kind)
                .await
                .map_err(|error| match error.status() {
                    StatusCode::UNAUTHORIZED => PackError::Unauthorized,
                    _ => PackError::Unavailable,
                })
        })
    }
}
