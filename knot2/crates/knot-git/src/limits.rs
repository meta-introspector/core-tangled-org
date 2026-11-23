use std::cell::Cell;
use std::time::Instant;

#[derive(Debug, thiserror::Error)]
#[error("git deadline exceeded")]
pub struct DeadlineExceeded;

#[derive(Clone, Copy)]
pub struct Deadline(pub Instant);

impl Deadline {
    pub fn expired(self) -> bool {
        Instant::now() >= self.0
    }

    pub fn check(self) -> Result<(), DeadlineExceeded> {
        if self.expired() {
            Err(DeadlineExceeded)
        } else {
            Ok(())
        }
    }

    pub fn checkpoint(self, i: usize) -> Result<(), DeadlineExceeded> {
        if i.is_multiple_of(64) {
            self.check()
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("diff exceeds its comparison budget")]
pub struct ComparisonBudgetExceeded;

// transparent gix errors skip the outer error when reporting their source
#[derive(Debug, thiserror::Error)]
enum ObjectLimit {
    #[error("{0}")]
    Deadline(#[from] DeadlineExceeded),
    #[error("{0}")]
    Budget(#[from] ComparisonBudgetExceeded),
}

pub struct DeadlineObjects<'a> {
    git: &'a gix::Repository,
    deadline: Deadline,
    budget: Option<(u64, Cell<u64>)>,
}

impl<'a> DeadlineObjects<'a> {
    pub fn new(git: &'a gix::Repository, deadline: Deadline) -> Self {
        Self {
            git,
            deadline,
            budget: None,
        }
    }

    pub fn with_budget(mut self, blob_bytes: u64, total_bytes: u64) -> Self {
        self.budget = Some((blob_bytes, Cell::new(total_bytes)));
        self
    }
}

impl gix::objs::FindHeader for DeadlineObjects<'_> {
    fn try_header(
        &self,
        id: &gix::hash::oid,
    ) -> Result<Option<gix::objs::Header>, gix::objs::find::Error> {
        self.deadline.check().map_err(ObjectLimit::from)?;
        gix::objs::FindHeader::try_header(self.git, id)
    }
}

impl gix::objs::Find for DeadlineObjects<'_> {
    fn try_find<'a>(
        &self,
        id: &gix::hash::oid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<Option<gix::objs::Data<'a>>, gix::objs::find::Error> {
        self.deadline.check().map_err(ObjectLimit::from)?;
        if let Some((blob_bytes, left)) = &self.budget
            && let Some(header) = gix::objs::FindHeader::try_header(self.git, id)?
        {
            if (header.kind == gix::objs::Kind::Blob && header.size > *blob_bytes)
                || header.size > left.get()
            {
                return Err(ObjectLimit::Budget(ComparisonBudgetExceeded).into());
            }
            left.set(left.get() - header.size);
        }
        gix::objs::Find::try_find(self.git, id, buffer)
    }
}

fn caused_by<T: std::error::Error + 'static>(
    error: &(dyn std::error::Error + 'static),
    predicate: fn(&T) -> bool,
) -> bool {
    error.downcast_ref::<T>().is_some_and(predicate)
        || error
            .source()
            .is_some_and(|source| caused_by(source, predicate))
}

pub fn allocation_limited(error: &(dyn std::error::Error + 'static)) -> bool {
    caused_by::<gix_odb::loose::find::Error>(error, |error| {
        matches!(error, gix_odb::loose::find::Error::OutOfMemory { .. })
    }) || caused_by::<gix_odb::pack::data::decode::Error>(error, |error| {
        matches!(error, gix_odb::pack::data::decode::Error::OutOfMemory)
    })
}

pub fn deadline_exceeded(error: &(dyn std::error::Error + 'static)) -> bool {
    caused_by::<DeadlineExceeded>(error, |_| true)
}
