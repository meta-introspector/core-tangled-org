use std::borrow::Borrow;
use std::hash::{BuildHasher, Hash};
use std::marker::PhantomData;
use std::mem::size_of;

use bobbin_runtime::RuntimeHasher;
use hashbrown::HashTable;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Interned<Tag>(u32, PhantomData<Tag>);

impl<Tag> Interned<Tag> {
    pub(super) fn from_raw(raw: u32) -> Self {
        Self(raw, PhantomData)
    }

    pub(super) fn index(self) -> u32 {
        self.0
    }
}

pub(super) struct DenseInterner<T, Tag, V = ()> {
    values: Vec<(T, V)>,
    index: HashTable<Interned<Tag>>,
}

impl<T, Tag: Copy, V: Default> DenseInterner<T, Tag, V> {
    pub(super) fn new() -> Self {
        Self {
            values: Vec::new(),
            index: HashTable::new(),
        }
    }

    pub(super) fn find<Q: Eq + Hash + ?Sized>(
        &self,
        value: &Q,
        hasher: &RuntimeHasher,
    ) -> Option<Interned<Tag>>
    where
        T: Borrow<Q>,
    {
        self.index
            .find(hasher.hash_one(value), |&id| {
                let existing: &Q = self.values[id.index() as usize].0.borrow();
                existing == value
            })
            .copied()
    }

    pub(super) fn intern<Q: Eq + Hash + ?Sized>(
        &mut self,
        value: &Q,
        hasher: &RuntimeHasher,
        own: impl FnOnce(&Q) -> T,
    ) -> Interned<Tag>
    where
        T: Borrow<Q>,
    {
        let hash = hasher.hash_one(value);
        if let Some(&id) = self.index.find(hash, |&id| {
            let existing: &Q = self.values[id.index() as usize].0.borrow();
            existing == value
        }) {
            return id;
        }
        let id = Interned::from_raw(u32::try_from(self.values.len()).expect("interner is full"));
        self.values.push((own(value), V::default()));
        self.index.insert_unique(hash, id, |id| {
            let value: &Q = self.values[id.index() as usize].0.borrow();
            hasher.hash_one(value)
        });
        id
    }

    pub(super) fn get(&self, id: Interned<Tag>) -> Option<&T> {
        self.values.get(id.index() as usize).map(|(key, _)| key)
    }

    pub(super) fn value_mut(&mut self, id: Interned<Tag>) -> &mut V {
        &mut self.values[id.index() as usize].1
    }

    pub(super) fn value(&self, id: Interned<Tag>) -> &V {
        &self.values[id.index() as usize].1
    }

    pub(super) fn entries(&self) -> &[(T, V)] {
        &self.values
    }

    pub(super) fn iter(&self) -> impl ExactSizeIterator<Item = &T> {
        self.values.iter().map(|(key, _)| key)
    }

    pub(super) fn value_heap_bytes(&self) -> usize {
        self.values.capacity() * size_of::<V>()
    }

    pub(super) fn heap_bytes(&self) -> usize {
        self.values.capacity() * size_of::<(T, V)>() + self.index.allocation_size()
    }
}
