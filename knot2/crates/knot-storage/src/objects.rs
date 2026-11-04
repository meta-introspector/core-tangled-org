use std::io::{Read, Write};

use knot_types::Oid;

use crate::StorageError;

knot_types::scalar_newtype! {
    pub struct ReadLimit(u64);
}

impl ReadLimit {
    pub const ENTIRE: Self = Self(u64::MAX);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectType {
    Commit,
    Tree,
    Blob,
    Tag,
}

pub struct ByteSource(Box<dyn Read + Send>);

impl ByteSource {
    pub fn new(inner: Box<dyn Read + Send>) -> Self {
        Self(inner)
    }

    pub fn from_vec(bytes: Vec<u8>) -> Self {
        Self(Box::new(std::io::Cursor::new(bytes)))
    }
}

impl Read for ByteSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl std::fmt::Debug for ByteSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ByteSource").finish_non_exhaustive()
    }
}

pub struct ByteSink(Box<dyn Write + Send>);

impl ByteSink {
    pub fn new(inner: Box<dyn Write + Send>) -> Self {
        Self(inner)
    }
}

impl Write for ByteSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl std::fmt::Debug for ByteSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ByteSink").finish_non_exhaustive()
    }
}

pub trait ObjectStore: Send + Sync {
    fn contains(&self, oid: &Oid) -> Result<bool, StorageError>;

    fn header(&self, oid: &Oid) -> Result<Option<(ObjectType, u64)>, StorageError>;

    fn read(&self, oid: &Oid, limit: ReadLimit) -> Result<Option<Vec<u8>>, StorageError>;

    fn reader(&self, oid: &Oid) -> Result<Option<ByteSource>, StorageError>;

    fn put(&self, kind: ObjectType, bytes: &[u8]) -> Result<Oid, StorageError>;

    fn put_batch(&self, objects: &[(ObjectType, Vec<u8>)]) -> Result<Vec<Oid>, StorageError> {
        objects
            .iter()
            .map(|(kind, bytes)| self.put(*kind, bytes))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    struct SharedBuf(Arc<parking_lot::Mutex<Vec<u8>>>);

    impl Write for SharedBuf {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn byte_source_returns_vec_bytes() {
        let mut source = ByteSource::from_vec(b"kelp forest".to_vec());
        let mut out = String::new();
        source.read_to_string(&mut out).unwrap();
        assert_eq!(out, "kelp forest");
    }

    #[test]
    fn bytesink_correctly_collects() {
        let buffer = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let mut sink = ByteSink::new(Box::new(SharedBuf(Arc::clone(&buffer))));
        sink.write_all(b"reef").unwrap();
        sink.write_all(b" and lagoon").unwrap();
        sink.flush().unwrap();
        drop(sink);
        assert_eq!(*buffer.lock(), b"reef and lagoon");
    }

    #[test]
    fn entire_is_same_as_upper_max_of_read_limit() {
        assert_eq!(ReadLimit::ENTIRE.get(), u64::MAX);
    }
}
