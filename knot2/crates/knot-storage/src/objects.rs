use std::io::{Read, Write};

use knot_types::Oid;

use crate::StorageError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadLimit {
    Entire,
    AtMost(u64),
}

impl ReadLimit {
    pub const ENTIRE: Self = Self::Entire;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectType {
    Commit,
    Tree,
    Blob,
    Tag,
}

impl std::fmt::Display for ObjectType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ObjectType::Commit => "commit",
            ObjectType::Tree => "tree",
            ObjectType::Blob => "blob",
            ObjectType::Tag => "tag",
        })
    }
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
    fn contains(&self, oid: &Oid) -> Result<bool, StorageError> {
        self.header(oid).map(|found| found.is_some())
    }

    fn header(&self, oid: &Oid) -> Result<Option<(ObjectType, u64)>, StorageError>;

    fn read(&self, oid: &Oid, limit: ReadLimit) -> Result<Option<Vec<u8>>, StorageError>;

    fn find(&self, oid: &Oid) -> Result<Option<(ObjectType, Vec<u8>)>, StorageError> {
        let Some((kind, _)) = self.header(oid)? else {
            return Ok(None);
        };
        self.read(oid, ReadLimit::ENTIRE)
            .map(|found| found.map(|bytes| (kind, bytes)))
    }

    fn find_into(
        &self,
        oid: &Oid,
        buffer: &mut Vec<u8>,
    ) -> Result<Option<ObjectType>, StorageError> {
        buffer.clear();
        match self.find(oid)? {
            Some((kind, bytes)) => {
                buffer.extend_from_slice(&bytes);
                Ok(Some(kind))
            }
            None => Ok(None),
        }
    }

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
    use std::collections::HashMap;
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

    #[derive(Default)]
    struct MapState {
        objects: HashMap<Oid, (ObjectType, Vec<u8>)>,
        next: u64,
    }

    struct MapObjects(parking_lot::Mutex<MapState>);

    impl MapObjects {
        fn fresh(&self) -> Oid {
            let mut state = self.0.lock();
            state.next += 1;
            Oid::from_hex(&format!("{:040x}", state.next)).unwrap()
        }
    }

    impl ObjectStore for MapObjects {
        fn header(&self, oid: &Oid) -> Result<Option<(ObjectType, u64)>, StorageError> {
            Ok(self
                .0
                .lock()
                .objects
                .get(oid)
                .map(|(kind, bytes)| (*kind, bytes.len() as u64)))
        }

        fn read(&self, oid: &Oid, _limit: ReadLimit) -> Result<Option<Vec<u8>>, StorageError> {
            Ok(self
                .0
                .lock()
                .objects
                .get(oid)
                .map(|(_, bytes)| bytes.clone()))
        }

        fn reader(&self, oid: &Oid) -> Result<Option<ByteSource>, StorageError> {
            Ok(self
                .0
                .lock()
                .objects
                .get(oid)
                .map(|(_, bytes)| ByteSource::from_vec(bytes.clone())))
        }

        fn put(&self, kind: ObjectType, bytes: &[u8]) -> Result<Oid, StorageError> {
            let oid = self.fresh();
            self.0.lock().objects.insert(oid, (kind, bytes.to_vec()));
            Ok(oid)
        }
    }

    #[test]
    fn default_put_batch_does_every_obj_in_right_order() {
        let store = MapObjects(parking_lot::Mutex::new(MapState::default()));
        let blob = (ObjectType::Blob, b"kelp".to_vec());
        let tree = (ObjectType::Tree, b"tree".to_vec());
        let dyn_store: &dyn ObjectStore = &store;
        let oids = dyn_store.put_batch(&[blob, tree]).unwrap();
        assert_eq!(oids.len(), 2);
        assert_ne!(oids[0], oids[1]);
        assert_eq!(
            dyn_store.read(&oids[0], ReadLimit::ENTIRE).unwrap(),
            Some(b"kelp".to_vec())
        );
        assert_eq!(
            dyn_store.header(&oids[1]).unwrap(),
            Some((ObjectType::Tree, 4))
        );
    }

    #[test]
    fn default_find_joins_header_n_read() {
        let store = MapObjects(parking_lot::Mutex::new(MapState::default()));
        let blob = (ObjectType::Blob, b"wrack line".to_vec());
        let oid = store.put(blob.0, &blob.1).unwrap();
        let dyn_store: &dyn ObjectStore = &store;
        assert_eq!(
            dyn_store.find(&oid).unwrap(),
            Some((ObjectType::Blob, b"wrack line".to_vec()))
        );
        assert_eq!(dyn_store.find(&store.fresh()).unwrap(), None);
        let mut buffer = b"stale bread".to_vec();
        assert_eq!(
            dyn_store.find_into(&oid, &mut buffer).unwrap(),
            Some(ObjectType::Blob)
        );
        assert_eq!(buffer, b"wrack line");
        assert_eq!(
            dyn_store.find_into(&store.fresh(), &mut buffer).unwrap(),
            None
        );
        assert!(buffer.is_empty(), "upon miss we gotta nuke the buffer");
    }

    #[test]
    fn at_most_max_is_still_less_than_entire() {
        assert_ne!(ReadLimit::AtMost(u64::MAX), ReadLimit::ENTIRE);
    }
}
