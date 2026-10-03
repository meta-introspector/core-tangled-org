use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use futures::future::LocalBoxFuture;
use gix_hash::{ObjectId, oid};
use gix_object::{Data, Kind};

use crate::error::KnotError;

// how many fetch-and-retry rounds one read may take before it gives up
const MAX_ROUNDS: usize = 4096;
// commits fetched past the ones a walk asked for, so walks don't pay a round per commit
const PARENT_LOOKAHEAD: usize = 64;

pub struct Fetched {
    pub id: ObjectId,
    pub kind: Kind,
    pub data: Vec<u8>,
}

// where raw objects come from; the artifacts repo in production
pub trait ObjectSource {
    fn fetch<'a>(&'a self, ids: Vec<ObjectId>) -> LocalBoxFuture<'a, Result<Vec<Fetched>, KnotError>>;

    // size of a blob without pulling its bytes, when the source can tell;
    // None means "fetch the blob and measure it"
    fn blob_size<'a>(&'a self, id: ObjectId) -> LocalBoxFuture<'a, Result<Option<u64>, KnotError>>;
}

#[derive(Default)]
struct Store {
    objects: HashMap<ObjectId, (Kind, Rc<[u8]>)>,
    absent: HashSet<ObjectId>,
    missing: BTreeSet<ObjectId>,
}

// a synchronous object database over what has been fetched so far; a lookup of
// something not yet fetched answers "not found" and is remembered, so the caller
// can fetch it and run the read again
#[derive(Clone, Default)]
pub struct Objects {
    store: Rc<RefCell<Store>>,
}

impl Objects {
    pub fn insert(&self, id: ObjectId, kind: Kind, data: Vec<u8>) {
        self.store
            .borrow_mut()
            .objects
            .insert(id, (kind, Rc::from(data)));
    }

    pub fn get(&self, id: &oid) -> Option<(Kind, Rc<[u8]>)> {
        let mut store = self.store.borrow_mut();
        match store.objects.get(id) {
            Some((kind, data)) => Some((*kind, data.clone())),
            None => {
                if !store.absent.contains(id) {
                    store.missing.insert(id.to_owned());
                }
                None
            }
        }
    }

    pub fn has(&self, id: &oid) -> bool {
        self.get(id).is_some()
    }

    fn take_missing(&self) -> BTreeSet<ObjectId> {
        std::mem::take(&mut self.store.borrow_mut().missing)
    }

    fn mark_absent(&self, id: ObjectId) {
        self.store.borrow_mut().absent.insert(id);
    }

    fn knows(&self, id: &oid) -> bool {
        let store = self.store.borrow();
        store.objects.contains_key(id) || store.absent.contains(id)
    }
}

impl gix_object::Find for Objects {
    fn try_find<'a>(
        &self,
        id: &oid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<Option<Data<'a>>, gix_object::find::Error> {
        Ok(self.get(id).map(|(kind, data)| {
            buffer.clear();
            buffer.extend_from_slice(&data);
            Data {
                kind,
                object_hash: id.kind(),
                data: buffer.as_slice(),
            }
        }))
    }
}

impl gix_object::FindHeader for Objects {
    fn try_header(&self, id: &oid) -> Result<Option<gix_object::Header>, gix_object::find::Error> {
        Ok(self.get(id).map(|(kind, data)| gix_object::Header {
            kind,
            size: data.len() as u64,
        }))
    }
}

pub struct Odb<S> {
    source: S,
    objects: Objects,
    sizes: RefCell<HashMap<ObjectId, Option<u64>>>,
}

impl<S: ObjectSource> Odb<S> {
    pub fn with_objects(source: S, objects: Objects) -> Self {
        Self {
            source,
            objects,
            sizes: RefCell::new(HashMap::new()),
        }
    }

    // run `read` until it completes without touching an object we don't have.
    // `read` must be deterministic given the objects it can see.
    pub async fn settle<T>(&self, mut read: impl FnMut(&Objects) -> T) -> Result<T, KnotError> {
        for _ in 0..MAX_ROUNDS {
            let out = read(&self.objects);
            let missing = self.objects.take_missing();
            if missing.is_empty() {
                return Ok(out);
            }
            self.fetch(missing.into_iter().collect()).await?;
        }
        Err(KnotError::internal("object reads didn't settle"))
    }

    pub async fn fetch(&self, ids: Vec<ObjectId>) -> Result<(), KnotError> {
        let mut wanted: Vec<ObjectId> = ids
            .into_iter()
            .filter(|id| !self.objects.knows(id))
            .collect();
        if wanted.is_empty() {
            return Ok(());
        }
        let asked: HashSet<ObjectId> = wanted.iter().copied().collect();
        let mut extra = 0usize;
        let mut received = HashSet::new();
        while !wanted.is_empty() {
            let batch = std::mem::take(&mut wanted);
            let fetched = self.source.fetch(batch).await?;
            let mut parents = Vec::new();
            fetched.into_iter().for_each(|object| {
                if object.kind == Kind::Commit && extra < PARENT_LOOKAHEAD {
                    gix_object::CommitRefIter::from_bytes(&object.data, object.id.kind())
                        .parent_ids()
                        .filter(|parent| !self.objects.knows(parent))
                        .for_each(|parent| parents.push(parent));
                }
                received.insert(object.id);
                self.objects.insert(object.id, object.kind, object.data);
            });
            parents.sort();
            parents.dedup();
            parents.truncate(PARENT_LOOKAHEAD.saturating_sub(extra));
            extra += parents.len();
            wanted = parents;
        }
        asked
            .into_iter()
            .filter(|id| !received.contains(id))
            .for_each(|id| self.objects.mark_absent(id));
        Ok(())
    }

    pub async fn object(&self, id: ObjectId) -> Result<Option<(Kind, Rc<[u8]>)>, KnotError> {
        self.settle(|objects| objects.get(&id)).await
    }

    // None when the object is missing or isn't a blob
    pub async fn blob_size(&self, id: ObjectId) -> Result<Option<u64>, KnotError> {
        if let Some(known) = self.sizes.borrow().get(&id) {
            return Ok(*known);
        }
        let held = self
            .objects
            .store
            .borrow()
            .objects
            .get(&id)
            .map(|(kind, data)| (*kind == Kind::Blob).then_some(data.len() as u64));
        let size = match held {
            Some(size) => size,
            None => match self.source.blob_size(id).await? {
                Some(size) => Some(size),
                None => self
                    .object(id)
                    .await?
                    .and_then(|(kind, data)| (kind == Kind::Blob).then_some(data.len() as u64)),
            },
        };
        self.sizes.borrow_mut().insert(id, size);
        Ok(size)
    }

    pub async fn blob_sizes(&self, ids: Vec<ObjectId>) -> Result<HashMap<ObjectId, Option<u64>>, KnotError> {
        let lookups = ids.into_iter().map(|id| async move { (id, self.blob_size(id).await) });
        futures::future::join_all(lookups)
            .await
            .into_iter()
            .map(|(id, size)| size.map(|size| (id, size)))
            .collect()
    }
}
