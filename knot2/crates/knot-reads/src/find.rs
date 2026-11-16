use std::sync::Arc;

use gix_object::{Find, FindHeader};
use knot_storage::{ObjectStore, ObjectType};
use knot_types::Oid;

use crate::error::ReadsError;

pub fn object_kind(kind: ObjectType) -> gix_object::Kind {
    match kind {
        ObjectType::Blob => gix_object::Kind::Blob,
        ObjectType::Tree => gix_object::Kind::Tree,
        ObjectType::Commit => gix_object::Kind::Commit,
        ObjectType::Tag => gix_object::Kind::Tag,
    }
}

pub fn object_type(kind: gix_object::Kind) -> ObjectType {
    match kind {
        gix_object::Kind::Blob => ObjectType::Blob,
        gix_object::Kind::Tree => ObjectType::Tree,
        gix_object::Kind::Commit => ObjectType::Commit,
        gix_object::Kind::Tag => ObjectType::Tag,
    }
}

pub struct StorageObjects {
    objects: Arc<dyn ObjectStore>,
}

impl StorageObjects {
    pub fn new(objects: Arc<dyn ObjectStore>) -> Self {
        Self { objects }
    }

    pub(crate) fn data<'a>(
        &self,
        oid: &Oid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<Option<gix_object::Data<'a>>, ReadsError> {
        match self
            .objects
            .find_into(oid, buffer)
            .map_err(ReadsError::from)?
        {
            Some(kind) => Ok(Some(gix_object::Data {
                kind: object_kind(kind),
                data: &buffer[..],
                object_hash: oid.object_id().kind(),
            })),
            None => Ok(None),
        }
    }

    pub(crate) fn header(&self, oid: &Oid) -> Result<Option<gix_object::Header>, ReadsError> {
        self.objects
            .header(oid)
            .map(|found| {
                found.map(|(kind, size)| gix_object::Header {
                    kind: object_kind(kind),
                    size,
                })
            })
            .map_err(ReadsError::from)
    }
}

impl FindHeader for StorageObjects {
    fn try_header(
        &self,
        id: &gix_hash::oid,
    ) -> Result<Option<gix_object::Header>, gix_object::find::Error> {
        self.header(&Oid::from(id.to_owned()))
            .map_err(|error| Box::new(error) as gix_object::find::Error)
    }
}

impl Find for StorageObjects {
    fn try_find<'a>(
        &self,
        id: &gix_hash::oid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<Option<gix_object::Data<'a>>, gix_object::find::Error> {
        self.data(&Oid::from(id.to_owned()), buffer)
            .map_err(|error| Box::new(error) as gix_object::find::Error)
    }
}
