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

#[derive(Debug, thiserror::Error)]
enum ObjectLimit {
    #[error("{0}")]
    Deadline(#[from] DeadlineExceeded),
    #[error("{0}")]
    Budget(#[from] ComparisonBudgetExceeded),
}

fn object_limit(error: impl Into<ObjectLimit>) -> gix_error::Error {
    match error.into() {
        ObjectLimit::Deadline(error) => gix_error::cancelled(error.to_string()).cancelled_error(),
        ObjectLimit::Budget(error) => gix_error::Message::new(error.to_string())
            .resource_exhaustion_error(gix_error::ResourceExhaustionKind::AllocationLimit),
    }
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
    ) -> Result<Option<gix::objs::Header>, gix_error::Error> {
        self.deadline.check().map_err(object_limit)?;
        gix::objs::FindHeader::try_header(self.git, id)
    }
}

impl gix::objs::Find for DeadlineObjects<'_> {
    fn try_find<'a>(
        &self,
        id: &gix::hash::oid,
        buffer: &'a mut Vec<u8>,
    ) -> Result<Option<gix::objs::Data<'a>>, gix_error::Error> {
        self.deadline.check().map_err(object_limit)?;
        if let Some((blob_bytes, left)) = &self.budget
            && let Some(header) = gix::objs::FindHeader::try_header(self.git, id)?
        {
            if (header.kind == gix::objs::Kind::Blob && header.size > *blob_bytes)
                || header.size > left.get()
            {
                return Err(object_limit(ObjectLimit::Budget(ComparisonBudgetExceeded)));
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
    gix_error::classify(error).any(|classification| {
        matches!(
            classification.class(),
            gix_error::Class::ResourceExhaustion(_)
        )
    })
}

pub fn deadline_exceeded(error: &(dyn std::error::Error + 'static)) -> bool {
    caused_by::<DeadlineExceeded>(error, |_| true)
        || gix_error::classify(error)
            .any(|classification| classification.class() == gix_error::Class::Cancelled)
}
