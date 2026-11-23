use cid::Cid;
use jacquard_common::types::tid::Tid;

use crate::Address;

#[derive(Debug)]
pub enum Error {
    NoRecord(Address),
    Mismatch { address: Address, at: Option<Cid> },
    NotCanonical(Address),
    Empty,
    Moved,
    StaleRev { rev: Tid, parent: Tid },
    Inconsistent(String),
    Drift(String),
    Internal(Box<dyn std::error::Error + Send + Sync>),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoRecord(address) => write!(f, "no record at {address}"),
            Self::Mismatch { address, at } => match at {
                Some(at) => write!(f, "{address} is at {at}, not the expected CID"),
                None => write!(f, "{address} holds no record, not the expected one"),
            },
            Self::NotCanonical(address) => {
                write!(f, "the record at {address} isn't canonical DAG-CBOR")
            }
            Self::Empty => write!(f, "the write changes nothing"),
            Self::Moved => write!(f, "the chain moved since this write began"),
            Self::StaleRev { rev, parent } => write!(
                f,
                "rev {} isn't newer than the parent's {}",
                rev.as_str(),
                parent.as_str()
            ),
            Self::Inconsistent(why) => write!(f, "inconsistent chain: {why}"),
            Self::Drift(why) => write!(f, "index drifted: {why}"),
            Self::Internal(error) => error.fmt(f),
        }
    }
}

impl<E: std::error::Error + Send + Sync + 'static> From<E> for Error {
    fn from(error: E) -> Self {
        Self::Internal(Box::new(error))
    }
}

impl From<Error> for Box<dyn std::error::Error + Send + Sync> {
    fn from(error: Error) -> Self {
        match error {
            Error::Internal(error) => error,
            error => error.to_string().into(),
        }
    }
}

impl From<crate::git::Error> for Error {
    fn from(error: crate::git::Error) -> Self {
        match error {
            crate::git::Error::RefMoved => Self::Moved,
            crate::git::Error::Internal(error) => Self::Internal(error),
        }
    }
}
