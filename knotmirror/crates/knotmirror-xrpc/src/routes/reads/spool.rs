use std::io::{BufWriter, Seek};
use std::sync::Arc;

use axum::body::Body;
use knot_git::{ArchiveLimit, BoundedSpool};
use tokio::sync::Semaphore;

use super::internal;
use crate::blocking::{BlockingJob, BlockingPool, blocking};
use crate::error::XrpcError;

const STREAM_CHUNK: usize = 64 * 1024;

pub(super) struct SpooledResponse<'a> {
    slots: &'a Arc<Semaphore>,
    limit: u64,
}

pub(super) async fn spooled<T: Send + 'static>(
    pool: &BlockingPool,
    job: BlockingJob,
    slots: Arc<Semaphore>,
    limit: u64,
    f: impl FnOnce(SpooledResponse<'_>) -> Result<T, XrpcError> + Send + 'static,
) -> Result<T, XrpcError> {
    blocking(pool, job, move || {
        f(SpooledResponse {
            slots: &slots,
            limit,
        })
    })
    .await?
}

impl SpooledResponse<'_> {
    pub(super) fn write(
        self,
        too_large: impl FnOnce(u64) -> XrpcError,
        write: impl FnOnce(&mut BoundedSpool<BufWriter<std::fs::File>>) -> Result<(), XrpcError>,
    ) -> Result<Body, XrpcError> {
        use futures_lite::StreamExt as _;

        let slot = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| XrpcError::Busy("spool"))?;
        let file = BufWriter::with_capacity(STREAM_CHUNK, tempfile::tempfile().map_err(internal)?);
        let mut out = BoundedSpool::new(file, ArchiveLimit::new(self.limit));
        let result = write(&mut out);
        let mut file = out.finish().map_err(|limit| too_large(limit.get()))?;
        result?;
        file.rewind().map_err(internal)?;
        let file = tokio::fs::File::from_std(file.into_inner().map_err(internal)?);
        let chunks = tokio_util::io::ReaderStream::with_capacity(file, STREAM_CHUNK);
        let chunks =
            futures_lite::stream::unfold((chunks, slot), |(mut chunks, slot)| async move {
                chunks.next().await.map(|chunk| (chunk, (chunks, slot)))
            });
        Ok(Body::from_stream(chunks))
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;
    use crate::blocking::{BlockingKey, BlockingOp};
    use jacquard_common::types::did::Did;
    use std::io::Write as _;

    #[tokio::test]
    async fn an_unread_body_keeps_its_spool_but_not_its_git_worker() {
        let pool = BlockingPool::new(2);
        let slots = Arc::new(Semaphore::new(1));
        let make_body = || {
            spooled(
                &pool,
                BlockingOp::GetArchive.on(BlockingKey::Public(
                    Did::new_static("did:web:spool.test").unwrap(),
                )),
                slots.clone(),
                3,
                |spool| {
                    spool.write(
                        |limit| XrpcError::ArchiveTooLarge { limit },
                        |out| out.write_all(b"abc").map_err(internal),
                    )
                },
            )
        };
        let body = make_body().await.unwrap();
        assert!(matches!(make_body().await, Err(XrpcError::Busy("spool"))));
        drop(body);
        let next = make_body().await.unwrap();
        assert_eq!(&axum::body::to_bytes(next, 3).await.unwrap()[..], b"abc");
        assert_eq!(slots.available_permits(), 1);
    }

    #[test]
    fn a_failed_or_oversized_spool_never_becomes_a_response_body() {
        let slots = Arc::new(Semaphore::new(1));
        let make_body = |bytes: &[u8]| {
            SpooledResponse {
                slots: &slots,
                limit: 3,
            }
            .write(
                |limit| XrpcError::PatchBytesTooLarge { limit },
                |out| {
                    out.write_all(bytes).map_err(internal)?;
                    Err(internal("could not finish"))
                },
            )
        };
        assert!(matches!(make_body(b"abc"), Err(XrpcError::Internal(_))));
        assert!(matches!(
            make_body(b"abcd"),
            Err(XrpcError::PatchBytesTooLarge { limit: 3 })
        ));
        assert_eq!(slots.available_permits(), 1);
    }
}
