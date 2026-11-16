use knot_cob::CobError;
use knot_git::GitError;
use knot_types::{ChangeId, TypeName};

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error(transparent)]
    Cob(#[from] CobError),
    #[error("chain: {0}")]
    Chain(String),
    #[error(transparent)]
    Git(#[from] GitError),
    #[error("the repo directories wouldn't list: {0}")]
    Listing(std::io::Error),
    #[error("expected at most one {type_name} object, found {count}")]
    Ambiguous { type_name: TypeName, count: usize },
    #[error("change {change} in {type_name} projection does not decode: {reason}")]
    Decode {
        change: ChangeId,
        type_name: TypeName,
        reason: String,
    },
    #[error("change {change} is {found} change in {expected} projection")]
    UnexpectedType {
        change: ChangeId,
        expected: TypeName,
        found: TypeName,
    },
}

impl From<knot_cob2::Error> for IndexError {
    fn from(error: knot_cob2::Error) -> Self {
        Self::Chain(error.to_string())
    }
}
